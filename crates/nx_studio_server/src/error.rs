//! Structured errors for the Studio HTTP API.
//!
//! Every failure is rendered as `{ "error", "code", ... }`. The shape matches
//! `apps/studio/README.md` §6.1/§6.7 and preserves `nx_commands::CommandError`
//! fields (`path`, `hint`, `op_index`, `details`).

use nx_commands::{code, CommandError};
use serde_json::{json, Value};

/// HTTP-facing error with the Studio v0 JSON error shape.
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

    /// `400 E_BAD_REQUEST`: shape problems in `/api/prompt` (or mixed apply shapes).
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(400, "E_BAD_REQUEST", message)
    }

    /// `404 E_NOT_FOUND`: unknown API, static path or media name.
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(404, "E_NOT_FOUND", message)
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
            .hint("无头渲染子进程（nx_bevy_render）失败；场景、revision 与已有渲染图均未改变。检查 GPU/驱动后重试。")
    }

    /// `500 E_IMAGE_DIFF`: `nx_image_diff` failed on the rendered pair.
    pub fn image_diff_failed(message: impl Into<String>) -> Self {
        Self::new(500, "E_IMAGE_DIFF", format!("图像差异计算失败：{}", message.into()))
            .hint("nx_image_diff 计算 before/after 差异失败；场景、revision 与已有渲染图均未改变。")
    }

    /// Maps an `nx_commands::CommandError` to the documented HTTP status.
    ///
    /// * `C_PARSE` → 400 (`batch`/op shape errors)
    /// * `C_REVISION`, `C_NO_UNDO` → 409
    /// * other `C_*` (execution / validation) → 422
    /// * anything unknown → 500
    pub fn from_command(error: &CommandError, current_revision: u64) -> Self {
        let known = error.code.starts_with("C_");
        // CAS / history conflicts (including the newer C_GENERATION and
        // C_REVISION_OVERFLOW codes) map to 409; shape errors to 400; other
        // command/validation failures to 422. Matched as strings so this crate
        // does not depend on code constants that are still being added.
        let status = if !known {
            500
        } else if error.code == code::PARSE {
            400
        } else if matches!(
            error.code.as_str(),
            "C_REVISION" | "C_NO_UNDO" | "C_GENERATION" | "C_REVISION_OVERFLOW"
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
            (code::NO_UNDO, 409),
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
            let mapped = StudioError::from_command(&error, 3);
            assert_eq!(mapped.status, expected_status, "code {command_code}");
            assert_eq!(mapped.code, command_code);
            let body = mapped.to_json();
            assert_eq!(body["error"], "boom");
            assert_eq!(body["code"], command_code);
            assert_eq!(body["path"], "entities.x");
            assert_eq!(body["current_revision"], 3);
        }
    }

    #[test]
    fn validation_details_and_op_index_are_preserved() {
        let error = CommandError::new(code::VALIDATION, "invalid")
            .with_hint("fix it")
            .with_details(json!([{"code": "E004", "message": "missing material"}]));
        let mapped = StudioError::from_command(&error, 0);
        let body = mapped.to_json();
        assert_eq!(body["hint"], "fix it");
        assert_eq!(body["details"][0]["code"], "E004");
        assert_eq!(mapped.op_index, None);

        let with_index = CommandError::new(code::MISSING, "entity 'ghost' does not exist").with_op_index(2);
        let body = StudioError::from_command(&with_index, 1).to_json();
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
        let mapped = StudioError::from_command(&error, 0);
        assert_eq!(mapped.status, 500);
        assert_eq!(mapped.code, "SOMETHING_ELSE");
    }
}
