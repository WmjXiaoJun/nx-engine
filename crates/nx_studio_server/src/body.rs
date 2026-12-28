//! Request body validation for the Studio v2 API.
//!
//! Mirrors the contract in `apps/studio/README.md` §6 plus the v2 endpoints:
//!
//! * `POST /api/prompt` — exactly `{"text": "..."}`;
//! * `POST /api/apply` — `{"batch": {...}, "prompt"?}` or
//!   `{"ops": [...], "expected_revision"?, "expected_generation"?, "dry_run"?, "prompt"?}`;
//! * `POST /api/checkpoint` — optional `{"label": "..."}`;
//! * `POST /api/restore` — `{"id": "cp-..."}`;
//! * `POST /api/model` — `{"id": "mock" | "deepseek/..." | ...}`.
//!
//! `CommandBatch::parse` stays the single source of truth for op shapes;
//! `expected_revision` / `expected_generation` are validated here for friendly
//! 400s with a `path`, and integral floats (`3.0`, which JS treats as an
//! integer but serde's `u64` rejects) are normalised before parsing.

use nx_commands::{code, Command, CommandBatch};
use serde_json::{json, Value};

use crate::config::{
    MAX_CHECKPOINT_LABEL_CHARS, MAX_MODEL_ID_CHARS, MAX_OPS, MAX_PROMPT_CHARS,
};
use crate::error::StudioError;

const BATCH_HINT: &str = r#"expected {"expected_revision": <n?>, "expected_generation": <n?>, "dry_run": <bool?>, "ops": [{"op": "..."}]}"#;

/// A validated `/api/apply` submission.
#[derive(Clone, Debug)]
pub struct ApplyRequest {
    /// Parsed command batch (with `dry_run == false`; `expected_generation` preserved when given).
    pub batch: CommandBatch,
    /// Optional source prompt recorded in the audit log.
    pub prompt: Option<String>,
}

/// A validated `/api/checkpoint` request.
#[derive(Clone, Debug, Default)]
pub struct CheckpointRequest {
    /// Optional human label (trimmed; `None` → server default label).
    pub label: Option<String>,
}

/// Parses an unsigned integer that may arrive as `1` or `1.0` (JSON number).
fn json_u64(value: &Value) -> Option<u64> {
    if let Some(number) = value.as_u64() {
        return Some(number);
    }
    let number = value.as_f64()?;
    if number.is_finite() && number >= 0.0 && number.fract() == 0.0 && number <= u64::MAX as f64 {
        Some(number as u64)
    } else {
        None
    }
}

/// Validates a `/api/prompt` body: exactly `{"text": "..."}` with 1–2000
/// characters after trimming. Returns the trimmed prompt text.
pub fn parse_prompt_body(value: &Value) -> Result<String, StudioError> {
    let object = value
        .as_object()
        .ok_or_else(|| StudioError::bad_request("请求体必须是 JSON 对象").hint(r#"{"text": "把主光调暖一点"}"#))?;
    for key in object.keys() {
        if key != "text" {
            return Err(
                StudioError::bad_request(format!("未知字段 '{key}'")).hint(r#"只接受 {"text": "..."}"#)
            );
        }
    }
    let raw = object
        .get("text")
        .ok_or_else(|| StudioError::bad_request("缺少必填字段 'text'").hint(r#"{"text": "把主光调暖一点"}"#))?;
    let text = raw
        .as_str()
        .ok_or_else(|| StudioError::bad_request("text 必须是字符串").hint(r#"{"text": "把主光调暖一点"}"#))?;
    let text = text.trim();
    if text.is_empty() {
        return Err(StudioError::bad_request("提示文本不能为空").hint("请输入 1–2000 字符的场景修改描述。"));
    }
    let length = text.chars().count();
    if length > MAX_PROMPT_CHARS {
        return Err(StudioError::bad_request(format!(
            "提示过长：{length} > {MAX_PROMPT_CHARS} 字符"
        )));
    }
    Ok(text.to_string())
}

/// Validates a `/api/apply` body.
///
/// Accepted shapes (never mixed):
/// * `{"batch": {"expected_revision"?, "expected_generation"?, "dry_run"?, "ops": [...]}, "prompt"?}`
/// * `{"ops": [...], "expected_revision"?, "expected_generation"?, "dry_run"?, "prompt"?}`
///
/// The returned [`CommandBatch`] always has `dry_run == false`; a `dry_run:
/// true` request is rejected with `400 E_DRY_RUN` (preview lives in
/// `/api/prompt`). `expected_generation` is optional and passed through to
/// `CommandBatch`; when present it is a strict, monotonic CAS guard in
/// `SceneStore::apply` (`C_GENERATION`, 409).
pub fn parse_apply_body(value: &Value) -> Result<ApplyRequest, StudioError> {
    let object = value.as_object().ok_or_else(|| {
        StudioError::bad_request("请求体必须是 JSON 对象")
            .hint(r#"{"batch": {"expected_revision": 0, "dry_run": false, "ops": [...]}} 或 {"ops": [...]}"#)
    })?;
    const TOP_KEYS: [&str; 6] = [
        "batch",
        "ops",
        "expected_revision",
        "expected_generation",
        "dry_run",
        "prompt",
    ];
    for key in object.keys() {
        if !TOP_KEYS.contains(&key.as_str()) {
            return Err(StudioError::new(400, code::PARSE, format!("未知字段 '{key}'"))
                .hint("允许的顶层字段：batch / ops / expected_revision / expected_generation / dry_run / prompt"));
        }
    }

    let mut raw_batch: Value;
    if let Some(batch) = object.get("batch") {
        if object.contains_key("ops")
            || object.contains_key("expected_revision")
            || object.contains_key("expected_generation")
            || object.contains_key("dry_run")
        {
            return Err(StudioError::bad_request(
                "不能同时提供 batch 与 ops / expected_revision / expected_generation / dry_run",
            )
            .hint(r#"二选一：{"batch": {...}} 或 {"ops": [...], "expected_revision": 0, "expected_generation": 0}"#));
        }
        raw_batch = batch.clone();
    } else {
        let mut map = serde_json::Map::new();
        for key in ["ops", "expected_revision", "expected_generation", "dry_run"] {
            if let Some(field) = object.get(key) {
                map.insert(key.to_string(), field.clone());
            }
        }
        raw_batch = Value::Object(map);
    }

    let batch_object = raw_batch.as_object().ok_or_else(|| {
        StudioError::new(400, code::PARSE, "batch 必须是 JSON 对象").hint(BATCH_HINT)
    })?;
    for key in batch_object.keys() {
        if !matches!(
            key.as_str(),
            "expected_revision" | "expected_generation" | "dry_run" | "ops"
        ) {
            return Err(StudioError::new(400, code::PARSE, format!("批次包含未知字段 '{key}'"))
                .hint("批次字段：expected_revision / expected_generation / dry_run / ops"));
        }
    }

    let ops_value = batch_object.get("ops").ok_or_else(|| {
        StudioError::new(400, code::PARSE, "缺少必填字段 'ops'").hint(BATCH_HINT)
    })?;
    let ops_array = ops_value
        .as_array()
        .ok_or_else(|| StudioError::new(400, code::PARSE, "ops 必须是数组").hint(BATCH_HINT))?;
    if ops_array.len() > MAX_OPS {
        return Err(StudioError::new(
            400,
            code::PARSE,
            format!("ops 数量 {} 超过上限 {MAX_OPS}", ops_array.len()),
        ));
    }

    // Validated here for a friendly 400 + `path`; `CommandBatch::parse` below
    // performs the authoritative parse of the same fields. JS treats `3.0` as
    // an integer, while serde's `u64` does not, so integral floats are
    // normalised to integers before parsing.
    let expected_revision = match batch_object.get("expected_revision") {
        None | Some(Value::Null) => None,
        Some(value) => Some(json_u64(value).ok_or_else(|| {
            StudioError::new(400, code::PARSE, "expected_revision 必须是非负整数").path("expected_revision")
        })?),
    };
    let expected_revision_was_float = matches!(
        batch_object.get("expected_revision"),
        Some(Value::Number(number)) if number.as_u64().is_none()
    );
    let expected_generation = match batch_object.get("expected_generation") {
        None | Some(Value::Null) => None,
        Some(value) => Some(json_u64(value).ok_or_else(|| {
            StudioError::new(400, code::PARSE, "expected_generation 必须是非负整数").path("expected_generation")
        })?),
    };
    let expected_generation_was_float = matches!(
        batch_object.get("expected_generation"),
        Some(Value::Number(number)) if number.as_u64().is_none()
    );
    let dry_run = match batch_object.get("dry_run") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => {
            return Err(StudioError::new(400, code::PARSE, "dry_run 必须是布尔值").path("dry_run"));
        }
    };

    // Pre-validate each op for a precise `op_index`; `CommandBatch::parse` below
    // remains the authoritative parser/serde contract.
    for (index, op) in ops_array.iter().enumerate() {
        if let Err(error) = serde_json::from_value::<Command>(op.clone()) {
            return Err(
                StudioError::new(400, code::PARSE, format!("ops[{index}] 不是合法的操作：{error}"))
                    .op_index(index)
                    .hint("每条形如 {\"op\": \"set_light\", ...}；可用 op：spawn, delete, set, set_transform, set_light, set_material, rename"),
            );
        }
    }

    if dry_run {
        return Err(StudioError::dry_run());
    }

    if let Value::Object(map) = &mut raw_batch {
        if expected_revision_was_float {
            if let Some(revision) = expected_revision {
                map.insert("expected_revision".to_string(), json!(revision));
            }
        }
        if expected_generation_was_float {
            if let Some(generation) = expected_generation {
                map.insert("expected_generation".to_string(), json!(generation));
            }
        }
    }

    let raw_text = serde_json::to_string(&raw_batch)
        .map_err(|error| StudioError::new(400, code::PARSE, format!("无法序列化批次：{error}")))?;
    let batch = CommandBatch::parse(&raw_text).map_err(|error| StudioError::from_command(&error, 0, 0))?;

    let prompt = match object.get("prompt") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => {
            let length = text.chars().count();
            if length > MAX_PROMPT_CHARS {
                return Err(StudioError::bad_request(format!(
                    "prompt 超过 {MAX_PROMPT_CHARS} 字符上限"
                )));
            }
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Some(_) => return Err(StudioError::bad_request("prompt 必须是字符串")),
    };

    Ok(ApplyRequest { batch, prompt })
}

/// Validates `POST /api/checkpoint`: body optional; `{"label": "..."}` only.
pub fn parse_checkpoint_body(value: Option<&Value>) -> Result<CheckpointRequest, StudioError> {
    let Some(value) = value else {
        return Ok(CheckpointRequest::default());
    };
    let object = value.as_object().ok_or_else(|| {
        StudioError::bad_request("请求体必须是 JSON 对象")
            .hint(r#"{"label": "可选标签"} 或留空/{}"#)
    })?;
    for key in object.keys() {
        if key != "label" {
            return Err(StudioError::bad_request(format!("未知字段 '{key}'"))
                .hint(r#"只接受 {"label": "..."}（label 可省略）"#));
        }
    }
    let label = match object.get("label") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => {
            let length = text.chars().count();
            if length > MAX_CHECKPOINT_LABEL_CHARS {
                return Err(StudioError::bad_request(format!(
                    "label 过长：{length} > {MAX_CHECKPOINT_LABEL_CHARS} 字符"
                )));
            }
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Some(_) => return Err(StudioError::bad_request("label 必须是字符串")),
    };
    Ok(CheckpointRequest { label })
}

/// Shared validation for `{"id": "..."}` bodies (`/api/restore`, `/api/model`).
fn parse_id_body(value: &Value, what: &str, example: &str) -> Result<String, StudioError> {
    let object = value
        .as_object()
        .ok_or_else(|| StudioError::bad_request("请求体必须是 JSON 对象").hint(example))?;
    for key in object.keys() {
        if key != "id" {
            return Err(StudioError::bad_request(format!("未知字段 '{key}'"))
                .hint(format!("{what} 只接受 {{\"id\": \"...\"}}")));
        }
    }
    let raw = object
        .get("id")
        .ok_or_else(|| StudioError::bad_request("缺少必填字段 'id'").hint(example))?;
    let id = raw
        .as_str()
        .ok_or_else(|| StudioError::bad_request("id 必须是字符串").hint(example))?;
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err(StudioError::bad_request("id 不能为空").hint(example));
    }
    let length = trimmed.chars().count();
    if length > MAX_MODEL_ID_CHARS {
        return Err(StudioError::bad_request(format!(
            "id 过长：{length} > {MAX_MODEL_ID_CHARS} 字符"
        )));
    }
    Ok(trimmed.to_string())
}

/// Validates `POST /api/checkpoint-rename` (P2-49):
/// `{"id": "cp-1", "label": "new label"}`. The id follows the same trimmed /
/// 1..=MAX_MODEL_ID_CHARS rule as `/api/restore`; the label is required, is
/// trimmed and must be 1..=MAX_CHECKPOINT_LABEL_CHARS characters (an empty or
/// whitespace-only label is rejected, unlike the optional create label).
pub fn parse_checkpoint_rename_body(value: Option<&Value>) -> Result<(String, String), StudioError> {
    let example = r#"{"id": "cp-1", "label": "新标签"}（id 来自 GET /api/scene 的 checkpoints）"#;
    let Some(value) = value else {
        return Err(StudioError::bad_request("缺少请求体；期望 {\"id\": \"cp-1\", \"label\": \"新标签\"}")
            .hint(example));
    };
    let object = value
        .as_object()
        .ok_or_else(|| StudioError::bad_request("checkpoint-rename 请求体必须是 JSON 对象").hint(example))?;
    for key in object.keys() {
        if key != "id" && key != "label" {
            return Err(StudioError::bad_request(format!("未知字段 '{key}'"))
                .hint(r#"只接受 {"id": "...", "label": "..."}"#));
        }
    }
    let raw_id = object
        .get("id")
        .ok_or_else(|| StudioError::bad_request("缺少必填字段 'id'").hint(example))?;
    let id = raw_id
        .as_str()
        .ok_or_else(|| StudioError::bad_request("id 必须是字符串").hint(example))?;
    let id = id.trim();
    if id.is_empty() {
        return Err(StudioError::bad_request("id 不能为空").hint(example));
    }
    let id_length = id.chars().count();
    if id_length > MAX_MODEL_ID_CHARS {
        return Err(StudioError::bad_request(format!(
            "id 过长：{id_length} > {MAX_MODEL_ID_CHARS} 字符"
        ))
        .hint(example));
    }
    let raw_label = object
        .get("label")
        .ok_or_else(|| StudioError::bad_request("缺少必填字段 'label'").hint(example))?;
    let label = raw_label
        .as_str()
        .ok_or_else(|| StudioError::bad_request("label 必须是字符串").hint(example))?;
    let length = label.chars().count();
    if length > MAX_CHECKPOINT_LABEL_CHARS {
        return Err(StudioError::bad_request(format!(
            "label 过长：{length} > {MAX_CHECKPOINT_LABEL_CHARS} 字符"
        )));
    }
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err(StudioError::bad_request("label 不能为空（重命名需要 1..=120 个字符）")
            .hint(r#"{"id": "cp-1", "label": "新标签"}"#));
    }
    Ok((id.to_string(), trimmed.to_string()))
}

/// Validates `POST /api/checkpoint-delete`: `{"id": "cp-1"}`.
pub fn parse_checkpoint_delete_body(value: &Value) -> Result<String, StudioError> {
    parse_id_body(
        value,
        "checkpoint-delete",
        r#"{"id": "cp-1"}（id 来自 GET /api/scene 的 checkpoints）"#,
    )
}

/// Validates `POST /api/restore`: `{"id": "cp-..."}`.
pub fn parse_restore_body(value: &Value) -> Result<String, StudioError> {
    parse_id_body(value, "restore", r#"{"id": "cp-1"}（id 来自 GET /api/scene 的 checkpoints）"#)
}

/// Validates `POST /api/model`: `{"id": "..."}`.
pub fn parse_model_body(value: &Value) -> Result<String, StudioError> {
    parse_id_body(value, "model", r#"{"id": "mock"} 或 {"id": "deepseek/deepseek-flash"}（id 来自 GET /api/models）"#)
}

/// Validates `POST /api/runtime/preview`: the body is optional and must be
/// either absent/empty, `{}` (an empty object), or whitespace only. The
/// preview needs no parameters — the current scene's runtime/motion blocks
/// drive everything. Anything else (unknown fields, arrays, null, scalars) is
/// rejected with `400 E_BAD_REQUEST`.
pub fn parse_runtime_preview_body(value: Option<&Value>) -> Result<(), StudioError> {
    match value {
        None => Ok(()),
        Some(Value::Object(map)) if map.is_empty() => Ok(()),
        Some(other) => Err(StudioError::bad_request(
            "运行时预览不需要参数：请求体应为空或 {}（帧数/fps/时长来自当前场景的 runtime/motion）",
        )
        .hint(r#"POST /api/runtime/preview  Body: {} （或空 body）"#)
        .with_extra("received", serde_json::json!(other))),
    }
}

/// P2-9 strict parser for `POST /api/open-scene`: `{"path":"demos/scenes/<name>.json"}`.
/// Only direct children of `demos/scenes/` with a safe file stem are accepted.
pub fn parse_open_scene_body(value: Option<&Value>) -> Result<String, StudioError> {
    let Some(value) = value else {
        return Err(StudioError::bad_request("缺少请求体；期望 {\"path\":\"demos/scenes/...json\"}")
            .hint("GET /api/scenes 列出可打开的内置场景"));
    };
    let object = value.as_object().ok_or_else(|| {
        StudioError::bad_request("open-scene 请求体必须是 JSON 对象")
            .hint("{\"path\":\"demos/scenes/digital-twin-pump-hall.json\"}")
    })?;
    if let Some(key) = object.keys().find(|key| key.as_str() != "path") {
        return Err(StudioError::bad_request(format!(
            "open-scene 不接受字段 '{key}'"
        ))
        .hint("只接受 path"));
    }
    let path = object
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| StudioError::bad_request("缺少字符串字段 path"))?;
    let path = path.trim();
    if path.is_empty() || path.len() > 240 {
        return Err(StudioError::bad_request("path 必须为 1..=240 字符"));
    }
    let Some(file) = path.strip_prefix("demos/scenes/") else {
        return Err(StudioError::bad_request("只能打开 demos/scenes/ 下的内置场景")
            .hint("GET /api/scenes 列出可打开的场景"));
    };
    let Some(stem) = file.strip_suffix(".json") else {
        return Err(StudioError::bad_request("内置场景必须是 .json 文件"));
    };
    if stem.is_empty()
        || stem.starts_with('.')
        || !stem
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(StudioError::bad_request("场景文件名只允许字母/数字/-/_，且必须直接位于 demos/scenes/ 下")
            .hint("例如 demos/scenes/digital-twin-pump-hall.json"));
    }
    Ok(path.to_string())
}

/// P2-16 project name for `POST /api/save-project` / `POST /api/open-project`:
/// `{name}` only. Names are trimmed, 1..=48 chars, may contain spaces / CJK but
/// never path separators, Windows-reserved filename characters, control chars,
/// leading/trailing dots or `..`. The file is always `projects/<name>.json`.
fn validate_project_name(raw: &str) -> Result<String, StudioError> {
    let raw = raw.trim();
    let count = raw.chars().count();
    if count == 0 || count > 48 {
        return Err(StudioError::bad_request("name 必须为 1..=48 个字符"));
    }
    if raw.starts_with('.') || raw.ends_with('.') || raw.contains("..") {
        return Err(StudioError::bad_request("name 不能以点开头/结尾，也不能包含 .."));
    }
    if raw.chars().any(|ch| {
        ch.is_control()
            || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) {
        return Err(StudioError::bad_request("name 不能包含路径分隔符或文件名保留字符 / \\ : * ? \" < > |"));
    }
    if raw.ends_with(' ') {
        return Err(StudioError::bad_request("name 不能以空格结尾"));
    }
    Ok(raw.to_string())
}

/// P2-16 project name for `POST /api/save-project` / `POST /api/open-project`:
/// `{name}` only. Names are trimmed, 1..=48 chars, may contain spaces / CJK but
/// never path separators, Windows-reserved filename characters, control chars,
/// leading/trailing dots or `..`. The file is always `projects/<name>.json`.
pub fn parse_project_name_body(value: Option<&Value>) -> Result<String, StudioError> {
    let Some(value) = value else {
        return Err(StudioError::bad_request("缺少请求体；期望 {\"name\":\"my-project\"}")
            .hint("项目会保存为 projects/<name>.json"));
    };
    let object = value.as_object().ok_or_else(|| {
        StudioError::bad_request("project 请求体必须是 JSON 对象")
            .hint("{\"name\":\"my-project\"}")
    })?;
    if let Some(key) = object.keys().find(|key| key.as_str() != "name") {
        return Err(StudioError::bad_request(format!(
            "project 不接受字段 '{key}'"
        ))
        .hint("只接受 name"));
    }
    let raw = object
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| StudioError::bad_request("缺少字符串字段 name"))?;
    validate_project_name(raw)
}

/// P2-19 project rename body: `{name, newName}` only; both pass the same name
/// rules and must differ. Returns `(old_name, new_name)`.
pub fn parse_project_rename_body(value: Option<&Value>) -> Result<(String, String), StudioError> {
    let Some(value) = value else {
        return Err(StudioError::bad_request("缺少请求体；期望 {\"name\":\"old\",\"newName\":\"new\"}"));
    };
    let object = value.as_object().ok_or_else(|| {
        StudioError::bad_request("rename-project 请求体必须是 JSON 对象")
            .hint("{\"name\":\"old\",\"newName\":\"new\"}")
    })?;
    if let Some(key) = object.keys().find(|key| !matches!(key.as_str(), "name" | "newName")) {
        return Err(StudioError::bad_request(format!(
            "rename-project 不接受字段 '{key}'"
        ))
        .hint("只接受 name 与 newName"));
    }
    let name_raw = object
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| StudioError::bad_request("缺少字符串字段 name"))?;
    let new_raw = object
        .get("newName")
        .and_then(Value::as_str)
        .ok_or_else(|| StudioError::bad_request("缺少字符串字段 newName"))?;
    let name = validate_project_name(name_raw)?;
    let new_name = validate_project_name(new_raw)?;
    if name == new_name {
        return Err(StudioError::bad_request("新旧项目名相同"));
    }
    Ok((name, new_name))
}

/// P2-11 box-selection request: normalized image rectangle corners + optional time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickBoxRequest {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub time_s: f32,
}

/// Strict parser for `POST /api/pick-box`: `{x0,y0,x1,y1,time_s?}` only.
pub fn parse_pick_box_body(value: Option<&Value>) -> Result<PickBoxRequest, StudioError> {
    let Some(value) = value else {
        return Err(StudioError::bad_request("缺少请求体；期望 {\"x0\":0.2,\"y0\":0.2,\"x1\":0.8,\"y1\":0.8}")
            .hint("x/y 是渲染图像内的归一化坐标（左上 0,0 右下 1,1）"));
    };
    let object = value.as_object().ok_or_else(|| {
        StudioError::bad_request("pick-box 请求体必须是 JSON 对象")
            .hint("{\"x0\":0.2,\"y0\":0.2,\"x1\":0.8,\"y1\":0.8}")
    })?;
    if let Some(key) = object
        .keys()
        .find(|key| !matches!(key.as_str(), "x0" | "y0" | "x1" | "y1" | "time_s"))
    {
        return Err(StudioError::bad_request(format!(
            "pick-box 不接受字段 '{key}'"
        ))
        .hint("只接受 x0, y0, x1, y1, time_s"));
    }
    let number = |name: &str| -> Result<f32, StudioError> {
        let raw = object.get(name).ok_or_else(|| {
            StudioError::bad_request(format!("缺少必填字段 {name}"))
        })?;
        let value = raw
            .as_f64()
            .ok_or_else(|| StudioError::bad_request(format!("{name} 必须是数字")))?;
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return Err(StudioError::bad_request(format!(
                "{name} 必须是 0..=1 的有限数"
            )));
        }
        Ok(value as f32)
    };
    let x0 = number("x0")?;
    let y0 = number("y0")?;
    let x1 = number("x1")?;
    let y1 = number("y1")?;
    let time_s = match object.get("time_s") {
        None | Some(Value::Null) => 0.0,
        Some(Value::Number(number)) => {
            let value = number
                .as_f64()
                .filter(|value| value.is_finite() && (0.0..=86400.0).contains(value))
                .ok_or_else(|| StudioError::bad_request("time_s 必须是 0..=86400 的有限秒数"))?;
            value as f32
        }
        Some(_) => return Err(StudioError::bad_request("time_s 必须是数字")),
    };
    Ok(PickBoxRequest {
        x0,
        y0,
        x1,
        y1,
        time_s,
    })
}

/// P2-6 viewport pick request: normalized image coordinates (`x` right, `y`
/// down, both 0..=1 across the rendered image) and an optional sample time.
#[derive(Clone, Debug, PartialEq)]
pub struct PickRequest {
    pub x: f32,
    pub y: f32,
    pub time_s: f32,
    /// P2-15: entity ids skipped by the pick (used by surface snapping so the
    /// dragged selection does not snap onto itself).
    pub exclude: Vec<String>,
}

/// Strict parser for `POST /api/pick`: `{x, y, time_s?, exclude?}` only.
pub fn parse_pick_body(value: Option<&Value>) -> Result<PickRequest, StudioError> {
    let Some(value) = value else {
        return Err(StudioError::bad_request("缺少请求体；期望 {\"x\":0.5,\"y\":0.5}")
            .hint("x/y 是渲染图像内的归一化坐标（左上 0,0 右下 1,1）"));
    };
    let object = value.as_object().ok_or_else(|| {
        StudioError::bad_request("pick 请求体必须是 JSON 对象")
            .hint("{\"x\":0.5,\"y\":0.5,\"time_s\":0.0}")
    })?;
    if let Some(key) = object
        .keys()
        .find(|key| !matches!(key.as_str(), "x" | "y" | "time_s" | "exclude"))
    {
        return Err(StudioError::bad_request(format!(
            "pick 不接受字段 '{key}'"
        ))
        .hint("只接受 x, y, time_s, exclude"));
    }
    let number = |name: &str| -> Result<f32, StudioError> {
        let raw = object.get(name).ok_or_else(|| {
            StudioError::bad_request(format!("缺少必填字段 {name}"))
                .hint("{\"x\":0.5,\"y\":0.5}")
        })?;
        let value = raw
            .as_f64()
            .ok_or_else(|| StudioError::bad_request(format!("{name} 必须是数字")))?;
        if !value.is_finite() {
            return Err(StudioError::bad_request(format!("{name} 必须是有限数字")));
        }
        Ok(value as f32)
    };
    let x = number("x")?;
    let y = number("y")?;
    if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
        return Err(StudioError::bad_request("x 与 y 必须在 0..=1 之间")
            .hint("x/y 是渲染图像内的归一化坐标，不是像素"));
    }
    let time_s = match object.get("time_s") {
        None | Some(Value::Null) => 0.0,
        Some(Value::Number(number)) => {
            let value = number
                .as_f64()
                .filter(|value| value.is_finite() && (0.0..=86400.0).contains(value))
                .ok_or_else(|| StudioError::bad_request("time_s 必须是 0..=86400 的有限秒数"))?;
            value as f32
        }
        Some(_) => return Err(StudioError::bad_request("time_s 必须是数字")),
    };
    let exclude = match object.get("exclude") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => {
            if items.len() > 256 {
                return Err(StudioError::bad_request("exclude 最多 256 个实体 id"));
            }
            let mut ids = Vec::new();
            for item in items {
                let Some(id) = item.as_str() else {
                    return Err(StudioError::bad_request("exclude 必须是实体 id 字符串数组"));
                };
                if id.is_empty() || id.len() > 128 {
                    return Err(StudioError::bad_request("exclude 中的实体 id 长度必须在 1..=128"));
                }
                if !ids.iter().any(|existing: &String| existing == id) {
                    ids.push(id.to_string());
                }
            }
            ids
        }
        Some(_) => return Err(StudioError::bad_request("exclude 必须是字符串数组")),
    };
    Ok(PickRequest { x, y, time_s, exclude })
}

/// One P2-5 fixed-step runtime control action (`POST /api/runtime/control`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RuntimeControlAction {
    Play,
    Pause,
    Step { ticks: u32 },
    Reset,
    Seek { time_s: f64 },
}

/// Strict parser for `POST /api/runtime/control`.
///
/// ```json
/// {"action":"play"} | {"action":"pause"} | {"action":"reset"}
/// {"action":"step","ticks":1}        // ticks 1..=600, default 1
/// {"action":"seek","time_s":1.0}     // finite 0..=86400
/// ```
pub fn parse_runtime_control_body(
    value: Option<&Value>,
) -> Result<RuntimeControlAction, StudioError> {
    let Some(value) = value else {
        return Err(StudioError::bad_request("缺少请求体；期望 {\"action\":\"play\"}")
            .hint("action = play | pause | step | reset | seek"));
    };
    let object = value.as_object().ok_or_else(|| {
        StudioError::bad_request("runtime control 请求体必须是 JSON 对象")
            .hint("action = play | pause | step | reset | seek")
    })?;
    let action = object
        .get("action")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            StudioError::bad_request("缺少字符串字段 action")
                .hint("action = play | pause | step | reset | seek")
        })?;
    let allowed: &[&str] = match action {
        "play" | "pause" | "reset" => &["action"],
        "step" => &["action", "ticks"],
        "seek" => &["action", "time_s"],
        other => {
            return Err(StudioError::bad_request(format!(
                "未知 runtime control action '{other}'"
            ))
            .hint("action = play | pause | step | reset | seek"));
        }
    };
    if let Some(key) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(StudioError::bad_request(format!(
            "action '{action}' 不接受字段 '{key}'"
        ))
        .hint(format!("允许字段：{}", allowed.join(", "))));
    }
    match action {
        "play" => Ok(RuntimeControlAction::Play),
        "pause" => Ok(RuntimeControlAction::Pause),
        "reset" => Ok(RuntimeControlAction::Reset),
        "step" => match object.get("ticks") {
            None | Some(Value::Null) => Ok(RuntimeControlAction::Step { ticks: 1 }),
            Some(Value::Number(number)) => {
                let Some(ticks) = number.as_u64() else {
                    return Err(StudioError::bad_request("ticks 必须是 1..=600 的整数"));
                };
                if !(1..=600).contains(&ticks) {
                    return Err(StudioError::bad_request(format!(
                        "ticks 必须在 1..=600 之间，实际为 {ticks}"
                    )));
                }
                Ok(RuntimeControlAction::Step {
                    ticks: ticks as u32,
                })
            }
            Some(_) => Err(StudioError::bad_request("ticks 必须是 1..=600 的整数")),
        },
        "seek" => match object.get("time_s") {
            Some(Value::Number(number)) => {
                let Some(time_s) = number.as_f64() else {
                    return Err(StudioError::bad_request("time_s 必须是有限非负数字"));
                };
                if !time_s.is_finite() || !(0.0..=86400.0).contains(&time_s) {
                    return Err(StudioError::bad_request(
                        "time_s 必须是 0..=86400 的有限秒数",
                    ));
                }
                Ok(RuntimeControlAction::Seek { time_s })
            }
            _ => Err(StudioError::bad_request("seek 需要有限非负数字 time_s")),
        },
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn apply(value: Value) -> Result<ApplyRequest, StudioError> {
        parse_apply_body(&value)
    }

    #[test]
    fn prompt_body_requires_only_text() {
        assert_eq!(parse_prompt_body(&json!({"text": "  warm it up  "})).unwrap(), "warm it up");
        assert_eq!(parse_prompt_body(&json!({"text": "暖光"})).unwrap(), "暖光");
        assert_eq!(parse_prompt_body(&json!({"text": "x"})).unwrap(), "x");
        assert_eq!(parse_prompt_body(&json!({"text": "   "})).unwrap_err().code, "E_BAD_REQUEST");
        assert_eq!(parse_prompt_body(&json!({"text": 1})).unwrap_err().code, "E_BAD_REQUEST");
        assert_eq!(parse_prompt_body(&json!({"text": "x", "extra": 1})).unwrap_err().code, "E_BAD_REQUEST");
        assert_eq!(parse_prompt_body(&json!({})).unwrap_err().code, "E_BAD_REQUEST");
        assert_eq!(parse_prompt_body(&json!([])).unwrap_err().code, "E_BAD_REQUEST");
        let long = "a".repeat(MAX_PROMPT_CHARS + 1);
        let error = parse_prompt_body(&json!({"text": long})).unwrap_err();
        assert_eq!(error.status, 400);
        assert!(error.message.contains("提示过长"));
        let max = "a".repeat(MAX_PROMPT_CHARS);
        assert_eq!(parse_prompt_body(&json!({"text": max})).unwrap().len(), MAX_PROMPT_CHARS);
    }

    #[test]
    fn apply_accepts_batch_and_flat_shapes() {
        let ops = json!([{"op": "rename", "id": "hero_cube", "name": "Ember Cube"}]);
        let wrapped = apply(json!({"batch": {"expected_revision": 0, "dry_run": false, "ops": ops}, "prompt": "warm"}))
            .expect("wrapped batch");
        assert_eq!(wrapped.batch.expected_revision, Some(0));
        assert_eq!(wrapped.batch.expected_generation, None);
        assert_eq!(wrapped.batch.ops.len(), 1);
        assert_eq!(wrapped.prompt.as_deref(), Some("warm"));

        let flat = apply(json!({"ops": ops, "expected_revision": 2})).expect("flat batch");
        assert_eq!(flat.batch.expected_revision, Some(2));
        assert_eq!(flat.batch.expected_generation, None);
        assert!(!flat.batch.dry_run);
        assert_eq!(flat.prompt, None);

        let empty = apply(json!({"ops": []})).expect("empty ops batch is allowed");
        assert!(empty.batch.ops.is_empty());
        assert_eq!(empty.batch.expected_revision, None);
        assert_eq!(empty.batch.expected_generation, None);

        let float_revision = apply(json!({"ops": ops, "expected_revision": 3.0})).expect("integral float");
        assert_eq!(float_revision.batch.expected_revision, Some(3));
    }

    #[test]
    fn apply_accepts_expected_generation_in_both_shapes() {
        let ops = json!([{"op": "rename", "id": "hero_cube", "name": "Ember Cube"}]);
        let flat = apply(json!({"ops": ops, "expected_revision": 1, "expected_generation": 4}))
            .expect("flat with generation");
        assert_eq!(flat.batch.expected_revision, Some(1));
        assert_eq!(flat.batch.expected_generation, Some(4));

        let wrapped = apply(json!({"batch": {"expected_revision": 1, "expected_generation": 4, "ops": ops}}))
            .expect("wrapped with generation");
        assert_eq!(wrapped.batch.expected_revision, Some(1));
        assert_eq!(wrapped.batch.expected_generation, Some(4));

        // Integral floats are normalised for both CAS fields.
        let floats = apply(json!({"ops": ops, "expected_revision": 2.0, "expected_generation": 5.0}))
            .expect("integral floats");
        assert_eq!(floats.batch.expected_revision, Some(2));
        assert_eq!(floats.batch.expected_generation, Some(5));

        // Only generation is allowed without revision.
        let only_generation = apply(json!({"ops": ops, "expected_generation": 0})).expect("generation only");
        assert_eq!(only_generation.batch.expected_revision, None);
        assert_eq!(only_generation.batch.expected_generation, Some(0));

        // null is treated as absent for both guards.
        let nulls = apply(json!({"ops": [], "expected_revision": null, "expected_generation": null}))
            .expect("nulls are absent");
        assert_eq!(nulls.batch.expected_revision, None);
        assert_eq!(nulls.batch.expected_generation, None);
    }

    #[test]
    fn apply_rejects_bad_expected_generation_with_parse_errors() {
        let error = apply(json!({"ops": [], "expected_generation": -1})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert_eq!(error.status, 400);
        assert_eq!(error.path.as_deref(), Some("expected_generation"));

        let error = apply(json!({"ops": [], "expected_generation": "0"})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert_eq!(error.path.as_deref(), Some("expected_generation"));

        let error = apply(json!({"ops": [], "expected_generation": 1.5})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert_eq!(error.path.as_deref(), Some("expected_generation"));

        let error = apply(json!({"ops": [], "expected_generation": true})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert_eq!(error.path.as_deref(), Some("expected_generation"));
    }

    #[test]
    fn apply_rejects_unknown_fields_and_mixed_shapes() {
        let ops = json!([]);
        let error = apply(json!({"batch": {"ops": ops}, "ops": []})).unwrap_err();
        assert_eq!(error.code, "E_BAD_REQUEST");
        assert_eq!(error.status, 400);

        let error = apply(json!({"batch": {"ops": []}, "expected_revision": 0})).unwrap_err();
        assert_eq!(error.code, "E_BAD_REQUEST");

        let error = apply(json!({"batch": {"ops": []}, "expected_generation": 0})).unwrap_err();
        assert_eq!(error.code, "E_BAD_REQUEST");

        let error = apply(json!({"batch": {"ops": []}, "nope": 1})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert_eq!(error.status, 400);

        let error = apply(json!({"batch": {"ops": [], "nope": true}})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert_eq!(error.status, 400);

        let error = apply(json!({"ops": [], "expected_generation": 1, "nope": 2})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");

        let error = apply(json!({"batch": []})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");

        let error = apply(json!({"batch": {}})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert!(error.message.contains("ops"));
    }

    #[test]
    fn apply_rejects_bad_ops_shapes_with_parse_errors() {
        let error = apply(json!({"ops": "nope"})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert_eq!(error.status, 400);

        let error = apply(json!({"ops": [{"op": "explode", "id": "x"}]})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert_eq!(error.op_index, Some(0));
        assert!(error.message.contains("ops[0]"));

        let error = apply(json!({
            "ops": [
                {"op": "rename", "id": "hero_cube", "name": "ok"},
                {"op": "rename", "id": "hero_cube", "name": "ok", "extra": 1}
            ]
        }))
        .unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert_eq!(error.op_index, Some(1));

        let error = apply(json!({"ops": [{"op": "set_light", "id": "sun", "color": [1, 2]}]})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert_eq!(error.op_index, Some(0));

        let too_many: Vec<Value> = (0..=MAX_OPS).map(|_| json!({"op": "rename", "id": "hero_cube", "name": "x"})).collect();
        let error = apply(json!({"ops": too_many})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert!(error.message.contains("超过上限"));
    }

    #[test]
    fn apply_rejects_bad_revision_dry_run_and_prompt_types() {
        let error = apply(json!({"ops": [], "expected_revision": -1})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert_eq!(error.path.as_deref(), Some("expected_revision"));

        let error = apply(json!({"ops": [], "expected_revision": "0"})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");

        let error = apply(json!({"ops": [], "expected_revision": 1.5})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");

        let error = apply(json!({"ops": [], "dry_run": "false"})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert_eq!(error.path.as_deref(), Some("dry_run"));

        let error = apply(json!({"ops": [], "dry_run": true})).unwrap_err();
        assert_eq!(error.code, "E_DRY_RUN");
        assert_eq!(error.status, 400);

        // Shape errors win over E_DRY_RUN (ops are validated first), like the mock.
        let error = apply(json!({"ops": [{"op": "nope"}], "dry_run": true})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");

        let error = apply(json!({"ops": [], "prompt": 1})).unwrap_err();
        assert_eq!(error.code, "E_BAD_REQUEST");

        let prompt = apply(json!({"ops": [], "prompt": "   "})).unwrap();
        assert_eq!(prompt.prompt, None);

        let null_revision = apply(json!({"ops": [], "expected_revision": null})).unwrap();
        assert_eq!(null_revision.batch.expected_revision, None);
    }

    #[test]
    fn checkpoint_body_is_optional_with_optional_label() {
        assert_eq!(parse_checkpoint_body(None).unwrap().label, None);
        assert_eq!(parse_checkpoint_body(Some(&json!({}))).unwrap().label, None);
        assert_eq!(parse_checkpoint_body(Some(&json!({"label": null}))).unwrap().label, None);
        assert_eq!(parse_checkpoint_body(Some(&json!({"label": "  before edit  "}))).unwrap().label.as_deref(), Some("before edit"));
        assert_eq!(parse_checkpoint_body(Some(&json!({"label": "   "}))).unwrap().label, None);

        let error = parse_checkpoint_body(Some(&json!({"label": 3}))).unwrap_err();
        assert_eq!(error.code, "E_BAD_REQUEST");
        let error = parse_checkpoint_body(Some(&json!({"label": "x", "extra": 1}))).unwrap_err();
        assert_eq!(error.code, "E_BAD_REQUEST");
        let error = parse_checkpoint_body(Some(&json!([]))).unwrap_err();
        assert_eq!(error.code, "E_BAD_REQUEST");
        let long = "a".repeat(MAX_CHECKPOINT_LABEL_CHARS + 1);
        let error = parse_checkpoint_body(Some(&json!({"label": long}))).unwrap_err();
        assert_eq!(error.code, "E_BAD_REQUEST");
        assert!(error.message.contains("label 过长"));
        let max = "a".repeat(MAX_CHECKPOINT_LABEL_CHARS);
        assert_eq!(parse_checkpoint_body(Some(&json!({"label": max}))).unwrap().label.unwrap().len(), MAX_CHECKPOINT_LABEL_CHARS);
    }

    #[test]
    fn restore_and_model_bodies_require_a_single_id() {
        assert_eq!(parse_restore_body(&json!({"id": "cp-1"})).unwrap(), "cp-1");
        assert_eq!(parse_restore_body(&json!({"id": "  cp-2  "})).unwrap(), "cp-2");
        assert_eq!(parse_model_body(&json!({"id": "deepseek/deepseek-v4-pro"})).unwrap(), "deepseek/deepseek-v4-pro");

        for (value, expected) in [
            (json!({}), "E_BAD_REQUEST"),
            (json!({"id": ""}), "E_BAD_REQUEST"),
            (json!({"id": "   "}), "E_BAD_REQUEST"),
            (json!({"id": 3}), "E_BAD_REQUEST"),
            (json!({"id": "cp-1", "extra": 1}), "E_BAD_REQUEST"),
            (json!([]), "E_BAD_REQUEST"),
            (json!({"id": "a".repeat(MAX_MODEL_ID_CHARS + 1)}), "E_BAD_REQUEST"),
        ] {
            let error = parse_restore_body(&value).unwrap_err();
            assert_eq!(error.code, expected, "value: {value}");
            let error = parse_model_body(&value).unwrap_err();
            assert_eq!(error.code, expected, "value: {value}");
        }
    }

    #[test]
    fn checkpoint_rename_requires_id_and_non_empty_label() {
        assert_eq!(
            parse_checkpoint_rename_body(Some(&json!({"id": " cp-2 ", "label": "  before edit  "}))).unwrap(),
            ("cp-2".to_string(), "before edit".to_string())
        );
        let max_label = "a".repeat(MAX_CHECKPOINT_LABEL_CHARS);
        assert_eq!(
            parse_checkpoint_rename_body(Some(&json!({"id": "cp-1", "label": max_label}))).unwrap().1.len(),
            MAX_CHECKPOINT_LABEL_CHARS
        );
        for value in [
            json!({}),
            json!({"id": "cp-1"}),
            json!({"label": "x"}),
            json!({"id": "", "label": "x"}),
            json!({"id": "   ", "label": "x"}),
            json!({"id": 3, "label": "x"}),
            json!({"id": "cp-1", "label": ""}),
            json!({"id": "cp-1", "label": "   "}),
            json!({"id": "cp-1", "label": null}),
            json!({"id": "cp-1", "label": 3}),
            json!({"id": "cp-1", "label": "x", "extra": 1}),
            json!({"id": "a".repeat(MAX_MODEL_ID_CHARS + 1), "label": "x"}),
            json!({"id": "cp-1", "label": "a".repeat(MAX_CHECKPOINT_LABEL_CHARS + 1)}),
            json!([]),
        ] {
            let error = parse_checkpoint_rename_body(Some(&value)).unwrap_err();
            assert_eq!(error.code, "E_BAD_REQUEST", "value: {value}");
        }
        let error = parse_checkpoint_rename_body(None).unwrap_err();
        assert_eq!(error.code, "E_BAD_REQUEST");
        assert!(error.message.contains("缺少请求体"));
    }

    #[test]
    fn checkpoint_delete_requires_a_single_id() {
        assert_eq!(parse_checkpoint_delete_body(&json!({"id": "cp-1"})).unwrap(), "cp-1");
        assert_eq!(parse_checkpoint_delete_body(&json!({"id": "  cp-2  "})).unwrap(), "cp-2");
        for value in [
            json!({}),
            json!({"id": ""}),
            json!({"id": "   "}),
            json!({"id": 3}),
            json!({"id": "cp-1", "label": "x"}),
            json!({"id": "a".repeat(MAX_MODEL_ID_CHARS + 1)}),
            json!([]),
        ] {
            let error = parse_checkpoint_delete_body(&value).unwrap_err();
            assert_eq!(error.code, "E_BAD_REQUEST", "value: {value}");
        }
    }

    #[test]
    fn runtime_preview_body_is_optional_empty_or_empty_object_only() {
        // Empty body (None) and `{}` are both accepted: the preview takes no parameters.
        assert!(parse_runtime_preview_body(None).is_ok());
        assert!(parse_runtime_preview_body(Some(&json!({}))).is_ok());

        for value in [
            json!({"fps": 12}),
            json!({"frames": 16}),
            json!({"x": 1, "y": 2}),
            json!(null),
            json!([]),
            json!([1]),
            json!("frames"),
            json!(16),
            json!(true),
        ] {
            let error = parse_runtime_preview_body(Some(&value)).unwrap_err();
            assert_eq!(error.status, 400, "value: {value}");
            assert_eq!(error.code, "E_BAD_REQUEST", "value: {value}");
        }
    }

    #[test]
    fn open_scene_body_only_accepts_direct_builtin_json_files() {
        assert_eq!(
            parse_open_scene_body(Some(&json!({"path":"demos/scenes/digital-twin-pump-hall.json"}))).unwrap(),
            "demos/scenes/digital-twin-pump-hall.json"
        );
        for bad in [
            json!({}),
            json!({"path": ""}),
            json!({"path": "demos/scenes/../secrets.json"}),
            json!({"path": "demos/scenes/sub/scene.json"}),
            json!({"path": "demos/scenes/ouroboros.txt"}),
            json!({"path": "examples/nx/minimal_scene.json"}),
            json!({"path": "/abs/demos/scenes/x.json"}),
            json!({"path": "demos\\scenes\\x.json"}),
            json!({"path": "demos/scenes/.hidden.json"}),
            json!({"path": "demos/scenes/bad name.json"}),
            json!({"path": "demos/scenes/x.json", "extra": 1}),
            json!({"path": 3}),
            json!(null),
            json!([]),
        ] {
            let error = parse_open_scene_body(Some(&bad)).unwrap_err();
            assert_eq!(error.status, 400, "value: {bad}");
        }
        assert!(parse_open_scene_body(None).is_err());
    }

    #[test]
    fn project_name_accepts_safe_names_and_rejects_paths() {
        assert_eq!(parse_project_name_body(Some(&json!({"name":"  My Demo_1  "}))).unwrap(), "My Demo_1");
        assert_eq!(parse_project_name_body(Some(&json!({"name":"泵房 项目-01"}))).unwrap(), "泵房 项目-01");
        for bad in [
            json!({}),
            json!({"name": ""}),
            json!({"name": "   "}),
            json!({"name": "a/b"}),
            json!({"name": "a\\b"}),
            json!({"name": ".."}),
            json!({"name": ".hidden"}),
            json!({"name": "name."}),
            json!({"name": "a..b"}),
            json!({"name": "a:b"}),
            json!({"name": "a?b"}),
            json!({"name": "a\nb"}),
            json!({"name": 3}),
            json!({"name": "ok", "extra": 1}),
            json!(null),
            json!([]),
            json!({"name": "x".repeat(49)}),
        ] {
            let error = parse_project_name_body(Some(&bad)).unwrap_err();
            assert_eq!(error.status, 400, "value: {bad}");
        }
        assert!(parse_project_name_body(None).is_err());
    }

    #[test]
    fn project_rename_body_validates_both_names_and_difference() {
        assert_eq!(
            parse_project_rename_body(Some(&json!({"name":"old name","newName":"新 名称"}))).unwrap(),
            ("old name".to_string(), "新 名称".to_string())
        );
        for bad in [
            json!({"name":"old"}),
            json!({"newName":"new"}),
            json!({"name":"same","newName":"same"}),
            json!({"name":"old","newName":"bad/name"}),
            json!({"name":"../old","newName":"new"}),
            json!({"name":"old","newName":""}),
            json!({"name":"old","newName":"new","extra":1}),
            json!({"name":1,"newName":"new"}),
            json!(null),
            json!([]),
        ] {
            let error = parse_project_rename_body(Some(&bad)).unwrap_err();
            assert_eq!(error.status, 400, "value: {bad}");
        }
        assert!(parse_project_rename_body(None).is_err());
    }

    #[test]
    fn pick_box_body_requires_four_normalized_corners() {
        let parsed = parse_pick_box_body(Some(&json!({"x0":0.2,"y0":0.3,"x1":0.7,"y1":0.8,"time_s":0.5}))).unwrap();
        assert_eq!(parsed, PickBoxRequest { x0: 0.2, y0: 0.3, x1: 0.7, y1: 0.8, time_s: 0.5 });
        for bad in [
            json!({"x0":0.2,"y0":0.3,"x1":0.7}),
            json!({"x0":1.2,"y0":0.3,"x1":0.7,"y1":0.8}),
            json!({"x0":0.2,"y0":-0.1,"x1":0.7,"y1":0.8}),
            json!({"x0":0.2,"y0":0.3,"x1":"0.7","y1":0.8}),
            json!({"x0":0.2,"y0":0.3,"x1":0.7,"y1":0.8,"extra":1}),
            json!({"x0":0.2,"y0":0.3,"x1":0.7,"y1":0.8,"time_s":-1}),
            json!(null),
            json!([]),
        ] {
            let error = parse_pick_box_body(Some(&bad)).unwrap_err();
            assert_eq!(error.status, 400, "value: {bad}");
        }
        assert!(parse_pick_box_body(None).is_err());
    }

    #[test]
    fn pick_body_accepts_normalized_xy_and_rejects_bad_ranges() {
        let parsed = parse_pick_body(Some(&json!({"x": 0.5, "y": 0.25}))).unwrap();
        assert_eq!(parsed, PickRequest { x: 0.5, y: 0.25, time_s: 0.0, exclude: vec![] });
        let excluded = parse_pick_body(Some(&json!({"x": 0.5, "y": 0.25, "exclude": ["hero", "hero", "back_cube"]}))).unwrap();
        assert_eq!(excluded.exclude, vec!["hero".to_string(), "back_cube".to_string()]);
        let timed = parse_pick_body(Some(&json!({"x": 0, "y": 1, "time_s": 1.5}))).unwrap();
        assert_eq!(timed.time_s, 1.5);
        for bad in [
            json!({"x": 1.1, "y": 0.5}),
            json!({"x": -0.1, "y": 0.5}),
            json!({"x": "0.5", "y": 0.5}),
            json!({"x": 0.5}),
            json!({"x": 0.5, "y": 0.5, "extra": 1}),
            json!({"x": 0.5, "y": 0.5, "exclude": "hero"}),
            json!({"x": 0.5, "y": 0.5, "exclude": [1]}),
            json!({"x": 0.5, "y": 0.5, "exclude": [""]}),
            json!({"x": 0.5, "y": 0.5, "time_s": -1}),
            json!(null),
            json!([]),
        ] {
            let error = parse_pick_body(Some(&bad)).unwrap_err();
            assert_eq!(error.status, 400, "value: {bad}");
        }
        assert!(parse_pick_body(None).is_err());
    }

    #[test]
    fn runtime_control_body_parses_the_five_actions_strictly() {
        assert_eq!(
            parse_runtime_control_body(Some(&json!({"action":"play"}))).unwrap(),
            RuntimeControlAction::Play
        );
        assert_eq!(
            parse_runtime_control_body(Some(&json!({"action":"pause"}))).unwrap(),
            RuntimeControlAction::Pause
        );
        assert_eq!(
            parse_runtime_control_body(Some(&json!({"action":"reset"}))).unwrap(),
            RuntimeControlAction::Reset
        );
        assert_eq!(
            parse_runtime_control_body(Some(&json!({"action":"step"}))).unwrap(),
            RuntimeControlAction::Step { ticks: 1 }
        );
        assert_eq!(
            parse_runtime_control_body(Some(&json!({"action":"step","ticks":60}))).unwrap(),
            RuntimeControlAction::Step { ticks: 60 }
        );
        assert_eq!(
            parse_runtime_control_body(Some(&json!({"action":"seek","time_s":1.0}))).unwrap(),
            RuntimeControlAction::Seek { time_s: 1.0 }
        );
        for bad in [
            json!({}),
            json!({"action":"warp"}),
            json!({"action":"play","ticks":1}),
            json!({"action":"step","ticks":0}),
            json!({"action":"step","ticks":601}),
            json!({"action":"step","ticks":1.5}),
            json!({"action":"seek","time_s":-1}),
            json!({"action":"seek"}),
            json!(null),
            json!([]),
        ] {
            let error = parse_runtime_control_body(Some(&bad)).unwrap_err();
            assert_eq!(error.status, 400, "value: {bad}");
        }
        assert!(parse_runtime_control_body(None).is_err());
    }
}
