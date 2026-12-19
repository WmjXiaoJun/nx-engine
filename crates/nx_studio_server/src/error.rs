//! Structured errors for the Studio HTTP API (v2).
//!
//! Every failure is rendered as `{ "error", "code", ... }`. The shape matches
//! `apps/studio/README.md` §6.1/§6.7 and preserves `nx_commands::CommandError`
//! fields (`path`, `hint`, `op_index`, `details`). Command errors additionally
//! carry `current_revision` and `current_generation` so a client can refresh
//! and retry after `C_REVISION` / `C_GENERATION` conflicts.

use nx_commands::{code, CommandError};
use serde_json::{json, Value};

/// HTTP-facing error with the Studio v0/v2 JSON error shape.
#[derive(Clone, Debug)]
pub struct StudioError {
    /// HTTP status code.
    pub status: u16,
    /// Stable machine-readable error code (`C_*` for command errors, `E_*` otherwise).
    pub code: String,
    /// Human-readable message (the frontend displays this as `error`).
    pub message: String,
    /// Optional remediation hint.
    pub hint: Option<String>,
    /// Optional JSON path / field name the error refers to.
    pub path: Option<String>,
    /// Index of the failing op in the submitted batch, when known.
    pub op_index: Option<usize>,
    /// Structured details (e.g. the `E00x` scene-error list for `C_VALIDATION`).
    pub details: Option<Value>,
    /// Extra top-level fields merged into the error body.
    pub extra: Vec<(String, Value)>,
    /// `Allow` response header for `405`.
    pub allow: Option<String>,
}

impl StudioError {
    /// Creates an error with the given status, stable code and message.
    pub fn new(status: u16, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
            hint: None,
            path: None,
            op_index: None,
            details: None,
            extra: Vec::new(),
            allow: None,
        }
    }

    /// Sets the remediation hint.
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Sets the JSON path this error refers to.
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Sets the failing op index.
    pub fn op_index(mut self, index: usize) -> Self {
        self.op_index = Some(index);
        self
    }

    /// Sets structured details.
    pub fn details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    /// Adds an extra top-level field to the error body.
    pub fn with_extra(mut self, key: &str, value: Value) -> Self {
        self.extra.push((key.to_string(), value));
        self
    }

    /// `400 E_BAD_JSON`: the request body is not valid JSON.
    pub fn bad_json(message: impl Into<String>) -> Self {
        Self::new(400, "E_BAD_JSON", message).hint("发送 Content-Type: application/json 的 JSON 对象。")
    }

    /// `400 E_BAD_REQUEST`: shape problems in request bodies.
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(400, "E_BAD_REQUEST", message)
    }

    /// `404 E_NOT_FOUND`: unknown API, static path or media name.
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(404, "E_NOT_FOUND", message)
    }

    /// `404 E_MODEL_NOT_FOUND`: `POST /api/model` with an unknown id.
    pub fn model_not_found(id: &str, available: &[String]) -> Self {
        Self::new(404, "E_MODEL_NOT_FOUND", format!("模型 '{id}' 不存在"))
            .hint(format!(
                "可用模型：{}；用 GET /api/models 查看状态与 readiness",
                available.join(" · ")
            ))
            .with_extra("model", json!(id))
    }

    /// `409 E_MODEL_NOT_READY`: the model exists but is not selectable now
    /// (`not_configured` / `interface_only`).
    pub fn model_not_ready(id: &str, status: &str, reason: Option<&str>) -> Self {
        let mut error = Self::new(
            409,
            "E_MODEL_NOT_READY",
            format!("模型 '{id}' 当前不可用（status: {status}）"),
        );
        error.hint = Some(
            reason
                .map(str::to_string)
                .unwrap_or_else(|| "仅 status=ready 的模型可切换；用 GET /api/models 查看原因。".to_string()),
        );
        error.extra.push(("model".to_string(), json!(id)));
        error.extra.push(("status".to_string(), json!(status)));
        if let Some(reason) = reason {
            error.extra.push(("reason".to_string(), json!(reason)));
        }
        error
    }

    /// `404 E_CHECKPOINT_NOT_FOUND`: `POST /api/restore` with an unknown id.
    pub fn checkpoint_not_found(id: &str) -> Self {
        Self::new(404, "E_CHECKPOINT_NOT_FOUND", format!("checkpoint '{id}' 不存在"))
            .hint("用 GET /api/scene 的 checkpoints 列表查看可用 id；检查点只存在于当前服务器进程内存中。")
            .with_extra("checkpoint", json!(id))
    }

    /// `405 E_METHOD_NOT_ALLOWED` with an `Allow` header.
    pub fn method_not_allowed(allow: &str, message: impl Into<String>) -> Self {
        let mut error = Self::new(405, "E_METHOD_NOT_ALLOWED", message);
        error.hint = Some(format!("Allow: {allow}"));
        error.allow = Some(allow.to_string());
        error
    }

    /// `413 E_BODY_TOO_LARGE`: request body exceeds the 64 KiB limit.
    pub fn body_too_large(limit: usize) -> Self {
        Self::new(413, "E_BODY_TOO_LARGE", format!("请求体超过 {limit} 字节上限"))
            .hint("请缩小提示或命令批。")
    }

    /// `400 E_DRY_RUN`: `/api/apply` only accepts reviewed, committing batches.
    pub fn dry_run() -> Self {
        Self::new(400, "E_DRY_RUN", "/api/apply 只接受已审核的提交批（dry_run 必须为 false）")
            .hint("预览由 POST /api/prompt 的 preview 给出；真实引擎可在 /api/apply 支持 dry_run 无副作用预检。")
    }

    /// `500 E_INTERNAL`: unexpected server failure.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(500, "E_INTERNAL", message).hint("查看服务器控制台日志。")
    }

    /// `500 E_ASSET_MISSING`: a whitelisted static file does not exist on disk.
    pub fn asset_missing(message: impl Into<String>) -> Self {
        Self::new(500, "E_ASSET_MISSING", message)
            .hint("确认 engine/apps/studio/ 下有 index.html / style.css / app.js，或用 --static-dir 指定目录。")
    }

    /// `500 E_RENDER`: the headless render helper process failed.
    pub fn render_failed(message: impl Into<String>) -> Self {
        Self::new(500, "E_RENDER", format!("渲染失败：{}", message.into()))
            .hint("无头渲染子进程（nx_bevy_render）失败；场景、revision、generation、undo 与已有渲染图均未改变。检查 GPU/驱动后重试。")
    }

    /// `500 E_IMAGE_DIFF`: `nx_image_diff` failed on the rendered pair.
    pub fn image_diff_failed(message: impl Into<String>) -> Self {
        Self::new(500, "E_IMAGE_DIFF", format!("图像差异计算失败：{}", message.into()))
            .hint("nx_image_diff 计算 before/after 差异失败；场景、revision、generation、undo 与已有渲染图均未改变。")
    }

    /// `422 E_NO_RUNTIME`: the current scene has no `runtime` block, no entity
    /// `motion` and no entity `animator`, so there is nothing to preview.
    pub fn runtime_unavailable(reason: &str) -> Self {
        Self::new(422, "E_NO_RUNTIME", format!("当前场景不支持运行时预览：{reason}"))
            .hint("为场景添加 runtime 块，或给实体添加 motion / animator（例如 demos/scenes/orbit-showcase.json、demos/scenes/animation-showcase.json）后重试 POST /api/runtime/preview。")
            .with_extra("reason", json!(reason))
    }

    /// `500 E_RUNTIME_RENDER`: the preview frame-sequence render failed (child
    /// process error, timeout, or incomplete frame set). Scene, revision,
    /// generation, undo/redo and checkpoints are unchanged; old preview frames
    /// are no longer valid (dirty=true, frames=[]).
    pub fn runtime_render_failed(summary: &str, detail: &str) -> Self {
        Self::new(500, "E_RUNTIME_RENDER", format!("运行时预览渲染失败：{summary}"))
            .hint("检查 GPU/渲染环境、场景可渲染性与服务器 stderr 日志；旧预览帧已清除（dirty=true），修复后可重试 POST /api/runtime/preview。")
            .with_extra("detail", json!(detail))
    }

    /// Maps an `nx_commands::CommandError` to the documented HTTP status.
    ///
    /// * `C_PARSE` → 400 (`batch`/op shape errors)
    /// * `C_REVISION`, `C_GENERATION`, `C_NO_UNDO`, `C_NO_REDO`, `C_REVISION_OVERFLOW` → 409
    /// * other `C_*` (execution / validation) → 422
    /// * anything unknown → 500
    pub fn from_command(error: &CommandError, current_revision: u64, current_generation: u64) -> Self {
        let known = error.code.starts_with("C_");
        let status = if !known {
            500
        } else if error.code == code::PARSE {
            400
        } else if matches!(
            error.code.as_str(),
            "C_REVISION" | "C_GENERATION" | "C_NO_UNDO" | "C_NO_REDO" | "C_REVISION_OVERFLOW"
        ) {
            409
        } else {
            422
        };
        let code = if error.code.is_empty() {
            "E_INTERNAL".to_string()
        } else {
            error.code.clone()
        };
        let mut out = Self::new(status, code, error.message.clone());
        out.hint = error.hint.clone();
        out.path = error.path.clone();
        out.op_index = error.op_index;
        out.details = error.details.clone();
        out.extra
            .push(("current_revision".to_string(), json!(current_revision)));
        out.extra
            .push(("current_generation".to_string(), json!(current_generation)));
        out
    }

    /// Renders the JSON error body documented in `apps/studio/README.md` §6.7.
    pub fn to_json(&self) -> Value {
        let mut map = serde_json::Map::new();
        map.insert("error".to_string(), json!(self.message));
        map.insert("code".to_string(), json!(self.code));
        if let Some(hint) = &self.hint {
            map.insert("hint".to_string(), json!(hint));
        }
        if let Some(path) = &self.path {
            map.insert("path".to_string(), json!(path));
        }
        if let Some(op_index) = self.op_index {
            map.insert("op_index".to_string(), json!(op_index));
        }
        if let Some(details) = &self.details {
            map.insert("details".to_string(), details.clone());
        }
        for (key, value) in &self.extra {
            map.insert(key.clone(), value.clone());
        }
        Value::Object(map)
    }
}

impl std::fmt::Display for StudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{} {}] {}", self.status, self.code, self.message)?;
        if let Some(hint) = &self.hint {
            write!(f, " (hint: {hint})")?;
        }
        Ok(())
    }
}

impl std::error::Error for StudioError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_error_status_mapping_matches_the_contract() {
        let cases = [
            (code::PARSE, 400),
            (code::REVISION, 409),
            (code::GENERATION, 409),
            (code::NO_UNDO, 409),
            (code::NO_REDO, 409),
            (code::REVISION_OVERFLOW, 409),
            (code::MISSING, 422),
            (code::EXISTS, 422),
            (code::ID, 422),
            (code::FORBIDDEN_PATH, 422),
            (code::PATH_NOT_FOUND, 422),
            (code::VALIDATION, 422),
            (code::NO_COMPONENT, 422),
            (code::NO_CHANGES, 422),
            (code::DESERIALIZE, 422),
        ];
        for (command_code, expected_status) in cases {
            let error = CommandError::new(command_code, "boom").with_path("entities.x");
            let mapped = StudioError::from_command(&error, 3, 7);
            assert_eq!(mapped.status, expected_status, "code {command_code}");
            assert_eq!(mapped.code, command_code);
            let body = mapped.to_json();
            assert_eq!(body["error"], "boom");
            assert_eq!(body["code"], command_code);
            assert_eq!(body["path"], "entities.x");
            assert_eq!(body["current_revision"], 3);
            assert_eq!(body["current_generation"], 7);
        }
    }

    #[test]
    fn generation_conflict_carries_expected_fields() {
        let error = CommandError::new(code::GENERATION, "expected generation 2, but the store is at generation 4")
            .with_path("expected_generation")
            .with_hint("re-read the store state and retry");
        let mapped = StudioError::from_command(&error, 0, 4);
        assert_eq!(mapped.status, 409);
        let body = mapped.to_json();
        assert_eq!(body["code"], "C_GENERATION");
        assert_eq!(body["path"], "expected_generation");
        assert_eq!(body["current_revision"], 0);
        assert_eq!(body["current_generation"], 4);
        assert_eq!(body["hint"], "re-read the store state and retry");
    }

    #[test]
    fn validation_details_and_op_index_are_preserved() {
        let error = CommandError::new(code::VALIDATION, "invalid")
            .with_hint("fix it")
            .with_details(json!([{"code": "E004", "message": "missing material"}]));
        let mapped = StudioError::from_command(&error, 0, 0);
        let body = mapped.to_json();
        assert_eq!(body["hint"], "fix it");
        assert_eq!(body["details"][0]["code"], "E004");
        assert_eq!(mapped.op_index, None);

        let with_index = CommandError::new(code::MISSING, "entity 'ghost' does not exist").with_op_index(2);
        let body = StudioError::from_command(&with_index, 1, 1).to_json();
        assert_eq!(body["op_index"], 2);
        assert_eq!(body["code"], "C_MISSING");
    }

    #[test]
    fn method_not_allowed_carries_allow_and_hint() {
        let error = StudioError::method_not_allowed("POST", "方法不允许；该路由只支持 POST");
        assert_eq!(error.status, 405);
        assert_eq!(error.allow.as_deref(), Some("POST"));
        let body = error.to_json();
        assert_eq!(body["code"], "E_METHOD_NOT_ALLOWED");
        assert_eq!(body["hint"], "Allow: POST");
    }

    #[test]
    fn unknown_command_codes_become_internal_errors() {
        let error = CommandError::new("SOMETHING_ELSE", "weird");
        let mapped = StudioError::from_command(&error, 0, 0);
        assert_eq!(mapped.status, 500);
        assert_eq!(mapped.code, "SOMETHING_ELSE");
    }

    #[test]
    fn model_and_checkpoint_errors_are_structured() {
        let error = StudioError::model_not_found("nope/x", &["mock".to_string(), "deepseek/deepseek-flash".to_string()]);
        assert_eq!(error.status, 404);
        let body = error.to_json();
        assert_eq!(body["code"], "E_MODEL_NOT_FOUND");
        assert_eq!(body["model"], "nope/x");
        assert!(body["hint"].as_str().unwrap_or("").contains("mock"));

        let error = StudioError::model_not_ready("local/qwen2.5-0.5b-instruct", "interface_only", Some("本地仅接口占位"));
        assert_eq!(error.status, 409);
        let body = error.to_json();
        assert_eq!(body["code"], "E_MODEL_NOT_READY");
        assert_eq!(body["model"], "local/qwen2.5-0.5b-instruct");
        assert_eq!(body["status"], "interface_only");
        assert_eq!(body["reason"], "本地仅接口占位");
        assert_eq!(body["hint"], "本地仅接口占位");

        let error = StudioError::model_not_ready("deepseek/deepseek-flash", "not_configured", None);
        let body = error.to_json();
        assert!(body.get("reason").is_none());
        assert!(body["hint"].as_str().unwrap_or("").contains("ready"));

        let error = StudioError::checkpoint_not_found("cp-9");
        assert_eq!(error.status, 404);
        let body = error.to_json();
        assert_eq!(body["code"], "E_CHECKPOINT_NOT_FOUND");
        assert_eq!(body["checkpoint"], "cp-9");
    }
}
