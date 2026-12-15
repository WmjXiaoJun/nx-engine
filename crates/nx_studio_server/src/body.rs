//! Request body validation for `/api/prompt` and `/api/apply`.
//!
//! Mirrors the contract in `apps/studio/README.md` §6.3/§6.4: friendly 400s for
//! request-shape problems, `CommandBatch::parse` as the single source of truth
//! for op shapes, and `E_DRY_RUN` for `dry_run: true` on `/api/apply`.

use nx_commands::{code, Command, CommandBatch};
use serde_json::{json, Value};

use crate::config::{MAX_OPS, MAX_PROMPT_CHARS};
use crate::error::StudioError;

const BATCH_HINT: &str = r#"expected {"expected_revision": <n?>, "dry_run": <bool?>, "ops": [{"op": "..."}]}"#;

/// A validated `/api/apply` submission.
#[derive(Clone, Debug)]
pub struct ApplyRequest {
    /// Parsed command batch (with `dry_run == false`).
    pub batch: CommandBatch,
    /// Optional source prompt recorded in the audit log.
    pub prompt: Option<String>,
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
/// * `{"batch": {"expected_revision"?, "dry_run"?, "ops": [...]}, "prompt"?}`
/// * `{"ops": [...], "expected_revision"?, "dry_run"?, "prompt"?}`
///
/// The returned [`CommandBatch`] always has `dry_run == false`; a `dry_run:
/// true` request is rejected with `400 E_DRY_RUN` (preview lives in
/// `/api/prompt`).
pub fn parse_apply_body(value: &Value) -> Result<ApplyRequest, StudioError> {
    let object = value.as_object().ok_or_else(|| {
        StudioError::bad_request("请求体必须是 JSON 对象")
            .hint(r#"{"batch": {"expected_revision": 0, "dry_run": false, "ops": [...]}} 或 {"ops": [...]}"#)
    })?;
    for key in object.keys() {
        if !matches!(key.as_str(), "batch" | "ops" | "expected_revision" | "dry_run" | "prompt") {
            return Err(StudioError::new(400, code::PARSE, format!("未知字段 '{key}'"))
                .hint("允许的顶层字段：batch / ops / expected_revision / dry_run / prompt"));
        }
    }

    let mut raw_batch: Value;
    if let Some(batch) = object.get("batch") {
        if object.contains_key("ops") || object.contains_key("expected_revision") || object.contains_key("dry_run") {
            return Err(StudioError::bad_request("不能同时提供 batch 与 ops / expected_revision / dry_run")
                .hint(r#"二选一：{"batch": {...}} 或 {"ops": [...], "expected_revision": 0}"#));
        }
        raw_batch = batch.clone();
    } else {
        let mut map = serde_json::Map::new();
        for key in ["ops", "expected_revision", "dry_run"] {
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
        if !matches!(key.as_str(), "expected_revision" | "dry_run" | "ops") {
            return Err(StudioError::new(400, code::PARSE, format!("批次包含未知字段 '{key}'"))
                .hint("批次字段：expected_revision / dry_run / ops"));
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
    // performs the authoritative parse of the same field. JS treats `3.0` as
    // an integer, while serde's `u64` does not, so an integral float is
    // normalised to an integer before parsing.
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

    if expected_revision_was_float {
        if let (Some(revision), Value::Object(map)) = (expected_revision, &mut raw_batch) {
            map.insert("expected_revision".to_string(), json!(revision));
        }
    }

    let raw_text = serde_json::to_string(&raw_batch)
        .map_err(|error| StudioError::new(400, code::PARSE, format!("无法序列化批次：{error}")))?;
    let batch = CommandBatch::parse(&raw_text).map_err(|error| StudioError::from_command(&error, 0))?;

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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(wrapped.batch.ops.len(), 1);
        assert_eq!(wrapped.prompt.as_deref(), Some("warm"));

        let flat = apply(json!({"ops": ops, "expected_revision": 2})).expect("flat batch");
        assert_eq!(flat.batch.expected_revision, Some(2));
        assert!(!flat.batch.dry_run);
        assert_eq!(flat.prompt, None);

        let empty = apply(json!({"ops": []})).expect("empty ops batch is allowed");
        assert!(empty.batch.ops.is_empty());
        assert_eq!(empty.batch.expected_revision, None);

        let float_revision = apply(json!({"ops": ops, "expected_revision": 3.0})).expect("integral float");
        assert_eq!(float_revision.batch.expected_revision, Some(3));
    }

    #[test]
    fn apply_rejects_unknown_fields_and_mixed_shapes() {
        let ops = json!([]);
        let error = apply(json!({"batch": {"ops": ops}, "ops": []})).unwrap_err();
        assert_eq!(error.code, "E_BAD_REQUEST");
        assert_eq!(error.status, 400);

        let error = apply(json!({"batch": {"ops": []}, "expected_revision": 0})).unwrap_err();
        assert_eq!(error.code, "E_BAD_REQUEST");

        let error = apply(json!({"batch": {"ops": []}, "nope": 1})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert_eq!(error.status, 400);

        let error = apply(json!({"batch": {"ops": [], "nope": true}})).unwrap_err();
        assert_eq!(error.code, "C_PARSE");
        assert_eq!(error.status, 400);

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
}
