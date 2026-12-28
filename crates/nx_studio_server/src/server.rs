//! Minimal std-only HTTP/1.1 server for NX Studio v2.
//!
//! No web framework is added to the Bevy workspace: one thread per connection
//! reads a single request (`Content-Length` bodies only, 64 KiB cap), routes it
//! through the handlers below, writes one response and closes the connection.
//! The route table, status codes, headers and JSON shapes follow
//! `apps/studio/README.md` §6 plus the v2 endpoints:
//!
//! * v0/P1: `GET /api/state`, `POST /api/prompt`, `POST /api/apply`,
//!   `POST /api/undo`, `GET /files/{before,after,diff}.png`, static files;
//! * v2: `GET /api/scene`, `POST /api/redo`, `POST /api/checkpoint`,
//!   `POST /api/restore`, `GET /api/models`, `POST /api/model`, `GET /api/usage`.
//!
//! Every state-returning mutating endpoint returns the P1 top-level state
//! fields **and** an identical nested `state` object, so both the P1 frontend
//! (`applyServerState(payload)`) and the v2 contract (`{ state, outcome }` /
//! `{ state, checkpoint }`) work unchanged.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use nx_commands::code;
use nx_llm_api::Usage;
use nx_scene::Scene;
use serde_json::{json, Value};

use crate::body::{
    parse_apply_body, parse_checkpoint_body, parse_checkpoint_delete_body,
    parse_checkpoint_rename_body, parse_model_body, parse_pick_body, parse_pick_box_body,
    parse_project_name_body, parse_project_rename_body,
    parse_open_scene_body, parse_prompt_body, parse_restore_body, parse_runtime_control_body,
    parse_runtime_preview_body,
};
use crate::config::{
    Config, MAX_ATTEMPTS, MAX_BODY_BYTES, MAX_HEADER_BYTES, SERVER_VERSION, WARM_BATCH_LABEL,
};
use crate::error::StudioError;
use crate::models::{self, ModelInfo};
use crate::planner::{run_prompt_loop, PlannerOutput};
use crate::prompt::{
    describe_op, diff_brief, op_name, short_op_label, truncate_chars, APPLY_TOOL_NAME,
};
use crate::state::{round_ms, StudioState};

/// Shared server state: resolved config + the mutex-protected live Studio state.
pub struct Shared {
    /// Resolved configuration.
    pub config: Arc<Config>,
    /// Live state (scene store, log, metrics, usage, checkpoints, model selection).
    pub state: Mutex<StudioState>,
}

fn lock_state(state: &Mutex<StudioState>) -> MutexGuard<'_, StudioState> {
    // A panic in one connection handler must not take the whole server down;
    // recover the state from a poisoned lock and keep serving.
    state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

// ── HTTP request parsing ─────────────────────────────────────────────────────

struct HttpRequest {
    method: String,
    path: String,
    query: String,
    body: Vec<u8>,
}

enum ReadOutcome {
    Request(HttpRequest),
    Reject(StudioError),
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|window| window == needle)
}

/// Splits a request target into `(path, query)` (strips scheme/authority for
/// absolute-form targets, plus the fragment).
fn split_target(target: &str) -> (String, String) {
    let mut rest = target;
    if let Some(index) = rest.find("://") {
        let after = &rest[index + 3..];
        rest = match after.find('/') {
            Some(slash) => &after[slash..],
            None => "/",
        };
    }
    let (path_part, query_part) = match rest.split_once('?') {
        Some((path, query)) => (path, query),
        None => (rest, ""),
    };
    let path = path_part.split('#').next().unwrap_or("/");
    let query = query_part.split('#').next().unwrap_or("");
    let path = if path.is_empty() {
        "/".to_string()
    } else {
        path.to_string()
    };
    (path, query.to_string())
}

/// Whether `query` contains `name` with a truthy value (`?probe`, `?probe=1`,
/// `?probe=true`).
fn query_flag(query: &str, name: &str) -> bool {
    query.split('&').any(|pair| {
        let mut parts = pair.splitn(2, '=');
        let key = parts.next().unwrap_or("");
        if key != name {
            return false;
        }
        match parts.next() {
            None => true,
            Some(value) => value == "1" || value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("yes"),
        }
    })
}

fn read_request(stream: &mut TcpStream) -> ReadOutcome {
    let mut buffer: Vec<u8> = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];

    // 1) Read until the end of the header block.
    let header_end = loop {
        if let Some(position) = find_subslice(&buffer, b"\r\n\r\n") {
            break position;
        }
        if buffer.len() > MAX_HEADER_BYTES {
            return ReadOutcome::Reject(StudioError::bad_request("请求头过大"));
        }
        match stream.read(&mut chunk) {
            Ok(0) => {
                if buffer.is_empty() {
                    return ReadOutcome::Reject(StudioError::bad_request("请求为空"));
                }
                return ReadOutcome::Reject(StudioError::bad_request("请求头不完整"));
            }
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            Err(error) => {
                return ReadOutcome::Reject(StudioError::bad_request(format!("读取请求失败：{error}")));
            }
        }
    };
    if header_end > MAX_HEADER_BYTES {
        return ReadOutcome::Reject(StudioError::bad_request("请求头过大"));
    }
    let head = match std::str::from_utf8(&buffer[..header_end]) {
        Ok(head) => head,
        Err(_) => return ReadOutcome::Reject(StudioError::bad_request("请求头不是合法 UTF-8")),
    };
    let mut lines = head.split("\r\n");
    let Some(request_line) = lines.next() else {
        return ReadOutcome::Reject(StudioError::bad_request("请求行缺失"));
    };
    let mut parts = request_line.split_whitespace();
    let Some(method) = parts.next() else {
        return ReadOutcome::Reject(StudioError::bad_request("请求行缺少方法"));
    };
    let Some(target) = parts.next() else {
        return ReadOutcome::Reject(StudioError::bad_request("请求行缺少路径"));
    };
    let method = method.to_ascii_uppercase();
    let (path, query) = split_target(target);

    let mut headers: Vec<(String, String)> = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return ReadOutcome::Reject(StudioError::bad_request("请求头格式非法"));
        };
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }
    let header_value = |key: &str| {
        headers
            .iter()
            .rev()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    };

    if header_value("transfer-encoding").is_some_and(|value| !value.eq_ignore_ascii_case("identity")) {
        return ReadOutcome::Reject(StudioError::bad_request(
            "不支持 chunked 传输编码；请使用 Content-Length 发送请求体",
        ));
    }
    let content_length = match header_value("content-length") {
        None => 0usize,
        Some(raw) => match raw.trim().parse::<usize>() {
            Ok(length) => length,
            Err(_) => return ReadOutcome::Reject(StudioError::bad_request("Content-Length 非法")),
        },
    };
    if content_length > MAX_BODY_BYTES {
        // Drain a moderately oversized body before replying so clients
        // (browser fetch / curl) can actually read the 413 response instead of
        // hitting a connection reset. Huge declared bodies are not drained.
        const MAX_DRAIN_BYTES: usize = 1_048_576;
        if content_length <= MAX_DRAIN_BYTES {
            let already = buffer.len().saturating_sub(header_end + 4);
            let mut remaining = content_length.saturating_sub(already);
            while remaining > 0 {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => remaining = remaining.saturating_sub(read),
                }
            }
        }
        return ReadOutcome::Reject(StudioError::body_too_large(MAX_BODY_BYTES));
    }

    // 2) Read the body (bytes already buffered after the header block count).
    let mut body: Vec<u8> = buffer[header_end + 4..].to_vec();
    if body.len() > content_length {
        body.truncate(content_length);
    }
    while body.len() < content_length {
        match stream.read(&mut chunk) {
            Ok(0) => return ReadOutcome::Reject(StudioError::bad_request("请求体不完整")),
            Ok(read) => {
                let remaining = content_length - body.len();
                body.extend_from_slice(&chunk[..read.min(remaining)]);
            }
            Err(error) => {
                return ReadOutcome::Reject(StudioError::bad_request(format!("读取请求体失败：{error}")));
            }
        }
    }

    ReadOutcome::Request(HttpRequest {
        method,
        path,
        query,
        body,
    })
}

// ── HTTP response writing ────────────────────────────────────────────────────

struct HttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    fn json(status: u16, payload: &Value) -> Self {
        let mut body = serde_json::to_string_pretty(payload)
            .unwrap_or_else(|_| "{\"error\":\"serialization failed\",\"code\":\"E_INTERNAL\"}".to_string());
        body.push('\n');
        Self {
            status,
            headers: vec![("Content-Type".to_string(), "application/json; charset=utf-8".to_string())],
            body: body.into_bytes(),
        }
    }

    fn bytes(status: u16, content_type: &str, body: Vec<u8>, mut extra: Vec<(String, String)>) -> Self {
        extra.insert(0, ("Content-Type".to_string(), content_type.to_string()));
        Self {
            status,
            headers: extra,
            body,
        }
    }

    fn from_error(error: &StudioError) -> Self {
        let payload = error.to_json();
        let mut response = Self::json(error.status, &payload);
        if let Some(allow) = &error.allow {
            response.headers.push(("Allow".to_string(), allow.clone()));
        }
        response
    }
}

fn status_reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        422 => "Unprocessable Entity",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        _ => "Unknown",
    }
}

fn write_response(stream: &mut TcpStream, response: &HttpResponse) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {} {}\r\n", response.status, status_reason(response.status));
    head.push_str("Cache-Control: no-store\r\n");
    head.push_str("X-Content-Type-Options: nosniff\r\n");
    head.push_str("Referrer-Policy: no-referrer\r\n");
    let mut has_content_type = false;
    for (name, value) in &response.headers {
        if name.eq_ignore_ascii_case("content-type") {
            has_content_type = true;
        }
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if !has_content_type {
        head.push_str("Content-Type: application/json; charset=utf-8\r\n");
    }
    head.push_str(&format!("Content-Length: {}\r\n", response.body.len()));
    head.push_str("Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(&response.body)?;
    stream.flush()
}

// ── handlers ─────────────────────────────────────────────────────────────────

fn parse_json_body(body: &[u8]) -> Result<Option<Value>, StudioError> {
    let text = std::str::from_utf8(body).map_err(|_| StudioError::bad_json("请求体不是合法 UTF-8"))?;
    if text.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str::<Value>(text)
        .map(Some)
        .map_err(|error| StudioError::bad_json(format!("请求体不是合法 JSON：{error}")))
}

fn require_method(method: &str, expected: &str) -> Result<(), StudioError> {
    if method == expected {
        Ok(())
    } else {
        Err(StudioError::method_not_allowed(
            expected,
            format!("方法不允许；该路由只支持 {expected}"),
        ))
    }
}

const API_ENDPOINTS_HINT: &str = "可用端点：GET /api/state · GET /api/scene · GET /api/models · GET /api/usage · GET /api/persistence · GET /api/diagnostics · GET /api/runtime · POST /api/runtime/preview · POST /api/prompt · POST /api/apply · POST /api/undo · POST /api/redo · POST /api/checkpoint · POST /api/checkpoint-rename · POST /api/checkpoint-delete · POST /api/restore · POST /api/model";

fn route(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let path = req.path.as_str();
    if path == "/api" || path.starts_with("/api/") {
        return route_api(req, shared);
    }
    if path.starts_with("/files/") {
        return route_files(req, shared);
    }
    route_static(req, shared)
}

fn route_api(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let method = req.method.as_str();
    let path = req.path.as_str();
    match path {
        "/api/state" => {
            require_method(method, "GET")?;
            let payload = {
                let guard = lock_state(&shared.state);
                guard.state_json()
            };
            Ok(HttpResponse::json(200, &payload))
        }
        "/api/scene" => {
            require_method(method, "GET")?;
            let payload = {
                let guard = lock_state(&shared.state);
                guard.scene_json()
            };
            Ok(HttpResponse::json(200, &payload))
        }
        "/api/usage" => {
            require_method(method, "GET")?;
            let payload = {
                let guard = lock_state(&shared.state);
                guard.usage_json()
            };
            Ok(HttpResponse::json(200, &payload))
        }
        "/api/persistence" => {
            require_method(method, "GET")?;
            let payload = {
                let guard = lock_state(&shared.state);
                guard.persistence_json()
            };
            Ok(HttpResponse::json(200, &payload))
        }
        "/api/diagnostics" => {
            require_method(method, "GET")?;
            let payload = {
                let guard = lock_state(&shared.state);
                guard.diagnostics_json()
            };
            Ok(HttpResponse::json(200, &payload))
        }
        "/api/runtime" => {
            require_method(method, "GET")?;
            let payload = {
                let guard = lock_state(&shared.state);
                guard.runtime_json()
            };
            Ok(HttpResponse::json(200, &payload))
        }
        "/api/runtime/preview" => {
            require_method(method, "POST")?;
            handle_runtime_preview(req, shared)
        }
        "/api/runtime/control" => {
            require_method(method, "POST")?;
            handle_runtime_control(req, shared)
        }
        "/api/runtime/query" => {
            require_method(method, "GET")?;
            let payload = {
                let mut guard = lock_state(&shared.state);
                guard.runtime_query()
            };
            Ok(HttpResponse::json(200, &payload))
        }
        "/api/runtime/measure" => {
            require_method(method, "GET")?;
            let payload = {
                let mut guard = lock_state(&shared.state);
                guard.runtime_measure()
            };
            Ok(HttpResponse::json(200, &payload))
        }
        "/api/prompt" => {
            require_method(method, "POST")?;
            handle_prompt(req, shared)
        }
        "/api/apply" => {
            require_method(method, "POST")?;
            handle_apply(req, shared)
        }
        "/api/undo" => {
            require_method(method, "POST")?;
            handle_undo(shared)
        }
        "/api/redo" => {
            require_method(method, "POST")?;
            handle_redo(shared)
        }
        "/api/checkpoint" => {
            require_method(method, "POST")?;
            handle_checkpoint(req, shared)
        }
        "/api/checkpoint-rename" => {
            require_method(method, "POST")?;
            handle_checkpoint_rename(req, shared)
        }
        "/api/checkpoint-delete" => {
            require_method(method, "POST")?;
            handle_checkpoint_delete(req, shared)
        }
        "/api/restore" => {
            require_method(method, "POST")?;
            handle_restore(req, shared)
        }
        "/api/models" => {
            require_method(method, "GET")?;
            handle_models(req, shared)
        }
        "/api/model" => {
            require_method(method, "POST")?;
            handle_model(req, shared)
        }
        "/api/assets" => {
            require_method(method, "GET")?;
            Ok(handle_assets(shared))
        }
        "/api/asset-file" => {
            require_method(method, "GET")?;
            handle_asset_file(req, shared)
        }
        "/api/pick" => {
            require_method(method, "POST")?;
            handle_pick(req, shared)
        }
        "/api/pick-box" => {
            require_method(method, "POST")?;
            handle_pick_box(req, shared)
        }
        "/api/bounds" => {
            require_method(method, "GET")?;
            handle_bounds(shared)
        }
        "/api/scenes" => {
            require_method(method, "GET")?;
            handle_scenes(shared)
        }
        "/api/open-scene" => {
            require_method(method, "POST")?;
            handle_open_scene(req, shared)
        }
        "/api/projects" => {
            require_method(method, "GET")?;
            handle_projects(shared)
        }
        "/api/save-project" => {
            require_method(method, "POST")?;
            handle_save_project(req, shared)
        }
        "/api/open-project" => {
            require_method(method, "POST")?;
            handle_open_project(req, shared)
        }
        "/api/rename-project" => {
            require_method(method, "POST")?;
            handle_rename_project(req, shared)
        }
        "/api/delete-project" => {
            require_method(method, "POST")?;
            handle_delete_project(req, shared)
        }
        "/api/trash-projects" => {
            require_method(method, "GET")?;
            handle_trash_projects(shared)
        }
        "/api/project-thumb" => {
            require_method(method, "GET")?;
            handle_project_thumb(req, shared)
        }
        "/api/restore-project" => {
            require_method(method, "POST")?;
            handle_restore_project(req, shared)
        }
        "/api/new-project" => {
            require_method(method, "POST")?;
            handle_new_project(req, shared)
        }
        "/api/purge-project" => {
            require_method(method, "POST")?;
            handle_purge_project(req, shared)
        }
        "/api/empty-trash" => {
            require_method(method, "POST")?;
            handle_empty_trash(shared)
        }
        _ => Err(StudioError::not_found(format!("未知 API 路由：{method} {path}")).hint(API_ENDPOINTS_HINT)),
    }
}

fn handle_prompt(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?.ok_or_else(|| {
        StudioError::bad_request("缺少请求体；期望 {\"text\": \"...\"}").hint(r#"{"text": "把主光调暖一点"}"#)
    })?;
    let text = parse_prompt_body(&value)?;
    let config = shared.config.clone();
    // Snapshot the store + current model selection under the lock, then release
    // it before calling the provider: the model call can take seconds, and
    // `/api/prompt` must never block `/api/state` or mutate scene state.
    let (store_snapshot, model_id, selection) = {
        let guard = lock_state(&shared.state);
        let selection = guard.provider_selection()?;
        (guard.store.clone(), guard.selected_model_id.clone(), selection)
    };
    let (mode, model) = selection;
    let provider_label = models::provider_label(&mode);
    let model_info = models::model_info(&config, &model_id);

    let started = Instant::now();
    let outcome = run_prompt_loop(&mode, &model, &store_snapshot, &text, MAX_ATTEMPTS);
    let plan_ms = round_ms(started.elapsed());

    // Usage accounting: every `/api/prompt` that reached the planner counts
    // (+1 request, +attempts, +tokens) — including provider errors / exhausted
    // plans. This is the only state `/api/prompt` changes.
    {
        let mut guard = lock_state(&shared.state);
        match &outcome {
            Ok(output) => guard.record_prompt_usage(output.attempts, &output.usage_totals),
            Err(error) => {
                let (attempts, totals) = error.usage();
                guard.record_prompt_usage(attempts, &totals);
            }
        }
    }

    let output = outcome.map_err(|error| error.to_studio_error(provider_label))?;
    let payload = build_prompt_response(
        &config,
        store_snapshot.scene(),
        &text,
        output,
        plan_ms,
        &model_info,
    );
    Ok(HttpResponse::json(200, &payload))
}

fn handle_apply(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?.ok_or_else(|| {
        StudioError::new(
            400,
            code::PARSE,
            "缺少请求体；期望 {\"batch\": {...}} 或 {\"ops\": [...]}",
        )
        .hint("从 /api/prompt 的 tool_call.arguments.batch 取得批次。")
    })?;
    let request = parse_apply_body(&value)?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.apply_batch(request)?
    };
    Ok(HttpResponse::json(200, &payload))
}

fn handle_undo(shared: &Shared) -> Result<HttpResponse, StudioError> {
    // Body is optional and ignored (the frontend sends `{}`).
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.undo()?
    };
    Ok(HttpResponse::json(200, &payload))
}

fn handle_redo(shared: &Shared) -> Result<HttpResponse, StudioError> {
    // Same as undo: body optional and ignored.
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.redo()?
    };
    Ok(HttpResponse::json(200, &payload))
}

fn handle_checkpoint(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?;
    let request = parse_checkpoint_body(value.as_ref())?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.create_checkpoint(request)
    };
    Ok(HttpResponse::json(201, &payload))
}

fn handle_checkpoint_rename(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?;
    let (id, label) = parse_checkpoint_rename_body(value.as_ref())?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.rename_checkpoint(&id, label)?
    };
    Ok(HttpResponse::json(200, &payload))
}

fn handle_checkpoint_delete(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?.ok_or_else(|| {
        StudioError::bad_request("缺少请求体；期望 {\"id\": \"cp-1\"}")
            .hint(r#"{"id": "cp-1"}（id 来自 GET /api/scene 的 checkpoints）"#)
    })?;
    let id = parse_checkpoint_delete_body(&value)?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.delete_checkpoint(&id)?
    };
    Ok(HttpResponse::json(200, &payload))
}

fn handle_restore(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?.ok_or_else(|| {
        StudioError::bad_request("缺少请求体；期望 {\"id\": \"cp-1\"}")
            .hint(r#"{"id": "cp-1"}（id 来自 GET /api/scene 的 checkpoints）"#)
    })?;
    let id = parse_restore_body(&value)?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.restore(&id)?
    };
    Ok(HttpResponse::json(200, &payload))
}

fn handle_models(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let config = shared.config.clone();
    let current_id = {
        let guard = lock_state(&shared.state);
        guard.selected_model_id.clone()
    };
    let mut entries = models::catalog(&config);
    let mut probe_payload: Option<Value> = None;
    if query_flag(&req.query, "probe") {
        match models::probe(&config) {
            Ok(discovered) => {
                let ids = models::merge_discovered(&mut entries, discovered);
                probe_payload = Some(json!({
                    "ok": true,
                    "provider": "deepseek",
                    "discovered": ids,
                }));
            }
            Err(message) => {
                probe_payload = Some(json!({"ok": false, "error": message}));
            }
        }
    }
    let mut payload = models::response_from(&config, &current_id, &entries);
    if let Some(probe) = probe_payload {
        if let Value::Object(map) = &mut payload {
            map.insert("probe".to_string(), probe);
        }
    }
    Ok(HttpResponse::json(200, &payload))
}

fn handle_model(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?.ok_or_else(|| {
        StudioError::bad_request("缺少请求体；期望 {\"id\": \"...\"}")
            .hint(r#"{"id": "mock"} 或 {"id": "deepseek/deepseek-flash"}（id 来自 GET /api/models）"#)
    })?;
    let id = parse_model_body(&value)?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.switch_model(&id)?
    };
    Ok(HttpResponse::json(200, &payload))
}

/// `POST /api/runtime/control`: fixed-step play/pause/step/reset/seek for the
/// P2-5 simulation clock. Does not touch scene/revision/preview/persistence.
fn handle_runtime_control(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?;
    let action = parse_runtime_control_body(value.as_ref())?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.runtime_control(action)
    };
    Ok(HttpResponse::json(200, &payload))
}

/// `POST /api/runtime/preview`: body must be absent/empty or `{}`; the current
/// scene's runtime/motion drives the render. Holds the state lock across the
/// sequence render; scene/revision/generation/undo/checkpoints are untouched.
fn handle_runtime_preview(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?;
    parse_runtime_preview_body(value.as_ref())?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.runtime_preview()?
    };
    Ok(HttpResponse::json(200, &payload))
}

fn route_files(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    require_method(&req.method, "GET")?;
    if req.path.starts_with("/files/preview/") {
        return route_preview_frame(req, shared);
    }
    let key = match req.path.as_str() {
        "/files/before.png" => "before",
        "/files/after.png" => "after",
        "/files/diff.png" => "diff",
        other => {
            return Err(StudioError::not_found(format!("未知图像资源：{other}"))
                .hint("可用：/files/before.png · /files/after.png · /files/diff.png（缺失时返回 404 JSON）"));
        }
    };
    let config = &shared.config;
    let path = config.out_path(&format!("{key}.png"));
    let display = config.engine_relative(&path);
    match std::fs::read(&path) {
        Ok(bytes) if !bytes.is_empty() => Ok(HttpResponse::bytes(
            200,
            "image/png",
            bytes,
            vec![
                ("X-Studio-Media-Key".to_string(), key.to_string()),
                ("X-Studio-Media-Source".to_string(), "nx_bevy_render".to_string()),
                ("X-Studio-Media-File".to_string(), display),
            ],
        )),
        _ => Err(StudioError::not_found(format!("渲染图尚未生成：{display}"))
            .hint("先执行 apply（或确认启动日志里的 render.initial 成功）；/files/* 只在渲染成功后存在。")),
    }
}

/// Parses the exact runtime-preview frame whitelist:
/// `/files/preview/frame-NNN.png` where `NNN` is exactly three ASCII digits.
/// Anything else (wrong width, non-digits, `..`, backslashes, extra segments,
/// query-less names, other extensions) returns `None` → 404 JSON.
fn preview_frame_index(path: &str) -> Option<u32> {
    let name = path.strip_prefix("/files/preview/")?;
    let digits = name.strip_prefix("frame-")?.strip_suffix(".png")?;
    if digits.len() != 3 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u32>().ok()
}

/// `GET /files/preview/frame-NNN.png`: serves one frame of the *currently
/// valid* baked preview (whitelist only; GET-only; 404 JSON when unknown,
/// invalidated, or missing on disk). After any scene change or restart the
/// preview is invalid, so every frame returns 404 until a new
/// `POST /api/runtime/preview` succeeds.
fn route_preview_frame(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let Some(index) = preview_frame_index(&req.path) else {
        return Err(StudioError::not_found(format!("未知预览帧路径：{}", req.path)).hint(
            "预览帧路径为 /files/preview/frame-NNN.png（NNN 为 3 位帧号，000..frame_count-1）；先用 GET /api/runtime 查看 frames 列表，并 POST /api/runtime/preview 生成。",
        ));
    };
    let (valid, frame_count) = {
        let guard = lock_state(&shared.state);
        guard.runtime_frame_state()
    };
    if !valid || index >= frame_count {
        return Err(StudioError::not_found(format!(
            "预览帧 {index} 不存在或预览已失效（available=false / dirty=true / frames=[]）"
        ))
        .hint("先 POST /api/runtime/preview 重新生成；任何场景变更（apply/undo/redo/restore）或重启后旧帧都会失效。")
        .with_extra("index", json!(index))
        .with_extra("valid_frame_count", json!(if valid { frame_count } else { 0 })));
    }
    // `index` is a validated 3-digit number and `name` is derived from it (the
    // raw request path is never joined to the filesystem).
    let name = format!("frame-{index:03}.png");
    let path = shared.config.out_path("preview").join(&name);
    match std::fs::read(&path) {
        Ok(bytes) if !bytes.is_empty() => Ok(HttpResponse::bytes(
            200,
            "image/png",
            bytes,
            vec![
                ("X-Studio-Media-Key".to_string(), format!("preview-{index:03}")),
                ("X-Studio-Media-Source".to_string(), "nx_bevy_render".to_string()),
                ("X-Studio-Media-File".to_string(), shared.config.engine_relative(&path)),
            ],
        )),
        _ => Err(StudioError::not_found(format!("预览帧文件缺失：{name}（请重新 POST /api/runtime/preview）"))
            .hint("GET /api/runtime 查看 dirty/rendered；预览帧不持久化，重启或场景变更后需重新生成。")),
    }
}

// ── P2-4 asset browser: read-only index + image/file bytes ─────────────────

/// `GET /api/assets`: read-only inventory of `assets/**` models and textures.
/// Paths are engine-root-relative (`assets/...`), exactly what scene fields and
/// the material texture inputs expect. No file contents are returned here;
/// textures are served on demand by `/api/asset-file?path=...`.
/// `POST /api/pick`: CPU raycast through the active camera (P2-6). Returns the
/// nearest drawn mesh/model entity hit under normalized image coordinates.
fn handle_pick(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?;
    let pick = parse_pick_body(value.as_ref())?;
    let (scene, engine_root) = {
        let guard = lock_state(&shared.state);
        (
            guard.store.scene().clone(),
            guard.config.engine_root.clone(),
        )
    };
  let payload = crate::pick::pick_scene_excluding(&scene, pick.x, pick.y, pick.time_s, &engine_root, &pick.exclude);
    Ok(HttpResponse::json(200, &payload))
}

/// `GET /api/bounds` (P2-35): world-space AABB min/max/centre for every
/// drawable entity (mesh primitive or model asset). Read-only; used by the
/// Studio AABB-centre pivot mode (single = its box centre, multi = union box).
fn handle_bounds(shared: &Shared) -> Result<HttpResponse, StudioError> {
    let (scene, engine_root) = {
        let guard = lock_state(&shared.state);
        (
            guard.store.scene().clone(),
            guard.config.engine_root.clone(),
        )
    };
    let payload = crate::pick::scene_bounds_json(&scene, &engine_root, 0.0);
    Ok(HttpResponse::json(200, &payload))
}

/// `GET /api/scenes`: the built-in demo scenes directly under `demos/scenes/`.
/// Featured digital-twin / showcase scenes sort first; each entry carries its
/// file name, title, entity/material counts and size. Read-only.
/// `POST /api/pick-box`: screen-rectangle selection over projected entity AABBs
/// (P2-11). Read-only; returns `{hits:[ids], tested, x0, y0, x1, y1, time_s}`.
fn handle_pick_box(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?;
    let request = parse_pick_box_body(value.as_ref())?;
    let (scene, engine_root) = {
        let guard = lock_state(&shared.state);
        (
            guard.store.scene().clone(),
            guard.config.engine_root.clone(),
        )
    };
    let payload = crate::pick::pick_box_scene(
        &scene,
        request.x0,
        request.y0,
        request.x1,
        request.y1,
        request.time_s,
        &engine_root,
    );
    Ok(HttpResponse::json(200, &payload))
}

fn handle_scenes(shared: &Shared) -> Result<HttpResponse, StudioError> {
    let root = shared.config.engine_root.join("demos").join("scenes");
    let mut items: Vec<Value> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let Some(file) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let (entities, materials) = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| Scene::from_json_str(&text).ok())
                .map(|scene| (scene.entities.len(), scene.materials.len()))
                .unwrap_or((0, 0));
            let relative = format!("demos/scenes/{file}");
            items.push(json!({
                "path": relative,
                "file": file,
                "title": crate::state::scene_title(&relative),
                "entities": entities,
                "materials": materials,
                "bytes": entry.metadata().map(|meta| meta.len()).unwrap_or(0),
            }));
        }
    }
    let order = [
        "digital-twin-pump-hall.json",
        "digital-twin-showcase.json",
        "orbit-showcase.json",
        "animation-showcase.json",
        "daylight-study.json",
        "neon-tidal.json",
        "amber-atelier.json",
        "pattern-gallery.json",
    ];
    items.sort_by_key(|item| {
        let file = item["file"].as_str().unwrap_or("");
        order
            .iter()
            .position(|candidate| *candidate == file)
            .unwrap_or(order.len())
    });
    Ok(HttpResponse::json(
        200,
        &json!({ "directory": "demos/scenes", "scenes": items }),
    ))
}

/// `POST /api/open-scene`: open a built-in demo scene as a new Studio session
/// (validates/parses, renders initial before/after/diff, resets history).
fn handle_open_scene(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?;
    let path = parse_open_scene_body(value.as_ref())?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.open_scene_file(&path)?
    };
    Ok(HttpResponse::json(200, &payload))
}

/// `GET /api/projects`: saved scenes in `projects/*.json` (P2-16 workspace).
/// Read-only; each entry carries name/path/title/counts/bytes/modified_unix.
/// Invalid JSON files are skipped rather than breaking the listing.
fn handle_projects(shared: &Shared) -> Result<HttpResponse, StudioError> {
    let root = shared.config.engine_root.join("projects");
    let mut items: Vec<Value> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(scene) = Scene::from_json_str(&text) else {
                continue;
            };
            let metadata = entry.metadata().ok();
            let bytes = metadata.as_ref().map(|meta| meta.len()).unwrap_or(text.len() as u64);
            let modified_unix = metadata
                .and_then(|meta| meta.modified().ok())
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs())
                .unwrap_or(0);
            let thumb_path = root.join(format!("{stem}.thumb.png"));
            let has_thumbnail = std::fs::metadata(&thumb_path).map(|meta| meta.len() > 0).unwrap_or(false);
            items.push(json!({
                "name": stem,
                "file": format!("{stem}.json"),
                "path": format!("projects/{stem}.json"),
                "title": crate::state::scene_title(&format!("projects/{stem}.json")),
                "entities": scene.entities.len(),
                "materials": scene.materials.len(),
                "bytes": bytes,
                "modified_unix": modified_unix,
                "thumbnail": if has_thumbnail {
                    Value::String(format!("/api/project-thumb?name={}", encode_query_component(stem)))
                } else {
                    Value::Null
                },
                "has_thumbnail": has_thumbnail,
            }));
        }
    }
    items.sort_by(|a, b| {
        b["modified_unix"].as_u64().cmp(&a["modified_unix"].as_u64())
            .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
    });
    Ok(HttpResponse::json(200, &json!({ "directory": "projects", "projects": items })))
}

/// `GET /api/project-thumb?name=<project>` (P2-46): PNG snapshot saved with a
/// project (`projects/<name>.thumb.png`, copied from `after.png` at Save As).
fn handle_project_thumb(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let raw = query_param(&req.query, "name")
        .ok_or_else(|| StudioError::bad_request("缺少查询参数 name").hint("/api/project-thumb?name=<project>"))?;
    let decoded = percent_decode(&raw)
        .ok_or_else(|| StudioError::bad_request("name 含非法的百分号编码"))?;
    let name = crate::body::parse_project_name_body(Some(&json!({ "name": decoded })))?;
    let path = shared.config.engine_root.join("projects").join(format!("{name}.thumb.png"));
    match std::fs::read(&path) {
        Ok(bytes) if !bytes.is_empty() => Ok(HttpResponse::bytes(
            200,
            "image/png",
            bytes,
            vec![("Cache-Control".to_string(), "no-store".to_string())],
        )),
        _ => Err(StudioError::not_found(format!("项目缩略图不存在：projects/{name}.thumb.png"))
            .hint("缩略图在另存为项目时由当前 after.png 生成；先保存项目并确认已有渲染")),
    }
}

/// `POST /api/save-project`: write the current scene to `projects/<name>.json`
/// (Save As; independent copy, does not change revision/history).
fn handle_save_project(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?;
    let name = parse_project_name_body(value.as_ref())?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.save_project_file(&name)?
    };
    Ok(HttpResponse::json(200, &payload))
}

/// `POST /api/open-project`: open `projects/<name>.json` as a new Studio
/// session (fresh revision 0, cleared history/checkpoints/preview, bootstrap).
fn handle_open_project(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?;
    let name = parse_project_name_body(value.as_ref())?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.open_project_file(&name)?
    };
    Ok(HttpResponse::json(200, &payload))
}

/// `POST /api/rename-project {name,newName}`: rename a saved project; updates
/// the live scene label/title if it is the currently open project.
fn handle_rename_project(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?;
    let (name, new_name) = parse_project_rename_body(value.as_ref())?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.rename_project_file(&name, &new_name)?
    };
    Ok(HttpResponse::json(200, &payload))
}

/// `POST /api/delete-project {name}`: delete a saved project (the current
/// project is protected; returns 400 with a hint).
fn handle_delete_project(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?;
    let name = parse_project_name_body(value.as_ref())?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.delete_project_file(&name)?
    };
    Ok(HttpResponse::json(200, &payload))
}

/// `GET /api/trash-projects`: projects in `projects/.trash/*.json` (P2-24).
fn handle_trash_projects(shared: &Shared) -> Result<HttpResponse, StudioError> {
    let root = shared.config.engine_root.join("projects").join(".trash");
    let mut items: Vec<Value> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(scene) = Scene::from_json_str(&text) else {
                continue;
            };
            let metadata = entry.metadata().ok();
            let bytes = metadata.as_ref().map(|meta| meta.len()).unwrap_or(text.len() as u64);
            let deleted_unix = metadata
                .and_then(|meta| meta.modified().ok())
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs())
                .unwrap_or(0);
            items.push(json!({
                "name": stem,
                "file": format!("{stem}.json"),
                "path": format!("projects/.trash/{stem}.json"),
                "title": crate::state::scene_title(&format!("projects/{stem}.json")),
                "entities": scene.entities.len(),
                "materials": scene.materials.len(),
                "bytes": bytes,
                "deleted_unix": deleted_unix,
            }));
        }
    }
    items.sort_by(|a, b| {
        b["deleted_unix"].as_u64().cmp(&a["deleted_unix"].as_u64())
            .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
    });
    Ok(HttpResponse::json(200, &json!({ "directory": "projects/.trash", "projects": items })))
}

/// `POST /api/restore-project {name}`: move a trashed project back.
fn handle_restore_project(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?;
    let name = parse_project_name_body(value.as_ref())?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.restore_project_file(&name)?
    };
    Ok(HttpResponse::json(200, &payload))
}

/// `POST /api/new-project {name}`: write a blank project from the template.
fn handle_new_project(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?;
    let name = parse_project_name_body(value.as_ref())?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.new_project_file(&name)?
    };
    Ok(HttpResponse::json(200, &payload))
}

/// `POST /api/purge-project {name}`: permanently delete one trash entry.
fn handle_purge_project(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?;
    let name = parse_project_name_body(value.as_ref())?;
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.purge_project_file(&name)?
    };
    Ok(HttpResponse::json(200, &payload))
}

/// `POST /api/empty-trash`: permanently delete all trash entries (no body needed).
fn handle_empty_trash(shared: &Shared) -> Result<HttpResponse, StudioError> {
    let payload = {
        let mut guard = lock_state(&shared.state);
        guard.empty_project_trash()?
    };
    Ok(HttpResponse::json(200, &payload))
}

fn handle_assets(shared: &Shared) -> HttpResponse {
    let root = shared.config.engine_root.clone();
    let assets_dir = root.join("assets");
    let mut assets: Vec<Value> = Vec::new();
    collect_asset_entries(&root, &assets_dir, &mut assets, 0);
    // Show NX-owned assets first, then alphabetical.
    assets.sort_by(|a, b| {
        let a_nx = a["is_nx"].as_bool().unwrap_or(false);
        let b_nx = b["is_nx"].as_bool().unwrap_or(false);
        b_nx.cmp(&a_nx)
            .then_with(|| a["path"].as_str().cmp(&b["path"].as_str()))
    });
    let models = assets
        .iter()
        .filter(|item| item["kind"] == "model")
        .count();
    let textures = assets
        .iter()
        .filter(|item| item["kind"] == "texture")
        .count();
    let payload = json!({
        "root": "assets",
        "counts": {"models": models, "textures": textures, "total": assets.len()},
        "assets": assets,
    });
    HttpResponse::json(200, &payload)
}

fn collect_asset_entries(root: &Path, dir: &Path, out: &mut Vec<Value>, depth: u8) {
    if depth > 16 || out.len() >= 2000 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_asset_entries(root, &path, out, depth + 1);
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let kind = match extension.as_str() {
            "glb" | "gltf" => "model",
            "png" | "jpg" | "jpeg" | "webp" => "texture",
            _ => continue,
        };
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        let bytes = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
        let mut item = json!({
            "path": relative,
            "kind": kind,
            "bytes": bytes,
            "is_nx": relative.contains("/nx/"),
            "file_name": path.file_name().and_then(|value| value.to_str()).unwrap_or(""),
        });
        if kind == "texture" {
            if let Ok((width, height)) = image::image_dimensions(&path) {
                item["width"] = json!(width);
                item["height"] = json!(height);
            }
        } else if let Some((nodes, meshes, materials)) = model_counts(&path, &extension) {
            item["nodes"] = json!(nodes);
            item["meshes"] = json!(meshes);
            item["materials"] = json!(materials);
        }
        out.push(item);
    }
}

fn model_counts(path: &Path, extension: &str) -> Option<(usize, usize, usize)> {
    let bytes = std::fs::read(path).ok()?;
    let json: Value = if extension == "gltf" {
        serde_json::from_slice(&bytes).ok()?
    } else {
        if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
            return None;
        }
        let json_len = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
        let end = 20usize.checked_add(json_len)?;
        if end > bytes.len() || &bytes[16..20] != b"JSON" {
            return None;
        }
        serde_json::from_slice(&bytes[20..end]).ok()?
    };
    Some((
        json.get("nodes").and_then(Value::as_array).map_or(0, Vec::len),
        json.get("meshes").and_then(Value::as_array).map_or(0, Vec::len),
        json.get("materials").and_then(Value::as_array).map_or(0, Vec::len),
    ))
}

fn encode_query_component(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~') {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

fn query_param(query: &str, name: &str) -> Option<String> {
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        if key == name {
            return Some(value.to_string());
        }
    }
    None
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                let high = *bytes.get(index + 1)?;
                let low = *bytes.get(index + 2)?;
                let hex = |byte: u8| -> Option<u8> {
                    match byte {
                        b'0'..=b'9' => Some(byte - b'0'),
                        b'a'..=b'f' => Some(byte - b'a' + 10),
                        b'A'..=b'F' => Some(byte - b'A' + 10),
                        _ => None,
                    }
                };
                out.push((hex(high)? << 4) | hex(low)?);
                index += 3;
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// `GET /api/asset-file?path=assets/...` — serve a texture (or other allowed
/// asset) read-only. Only resolved paths under `<engine_root>/assets` are
/// readable; `..`, absolute paths and other extensions are rejected.
fn handle_asset_file(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let raw = query_param(&req.query, "path")
        .ok_or_else(|| StudioError::bad_request("缺少查询参数 path").hint("/api/asset-file?path=assets/textures/..."))?;
    let path_text = percent_decode(&raw)
        .ok_or_else(|| StudioError::bad_request("path 不是合法的 URL 编码"))?;
    let extension = PathBuf::from(&path_text)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let content_type = match extension.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "glb" | "gltf" => Some("model/gltf-binary"),
        _ => None,
    };
    let Some(content_type) = content_type else {
        return Err(StudioError::bad_request("不支持的资产类型（仅图片/glTF）").hint("path 例：assets/textures/nx/facility/hud_unit_a.png"));
    };
    if !path_text.starts_with("assets/")
        || path_text
            .split('/')
            .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(StudioError::bad_request("path 必须是以 assets/ 开头的引擎相对路径"));
    }
    let root = shared.config.engine_root.clone();
    let assets_root = std::fs::canonicalize(root.join("assets")).map_err(|error| {
        StudioError::asset_missing(format!("assets 目录不可用：{error}"))
    })?;
    let full = root.join(&path_text);
    let canonical = std::fs::canonicalize(&full).map_err(|error| {
        StudioError::asset_missing(format!("找不到资产 {path_text}：{error}"))
    })?;
    if !canonical.starts_with(&assets_root) {
        return Err(StudioError::bad_request("path 逃逸出 assets/ 目录"));
    }
    let bytes = std::fs::read(&canonical)
        .map_err(|error| StudioError::asset_missing(format!("读取资产失败 {path_text}：{error}")))?;
    Ok(HttpResponse::bytes(200, content_type, bytes, Vec::new()))
}

fn route_static(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    require_method(&req.method, "GET")?;
    let (file, content_type) = match req.path.as_str() {
        "/" | "/index.html" => ("index.html", "text/html; charset=utf-8"),
        "/style.css" => ("style.css", "text/css; charset=utf-8"),
        "/app.js" => ("app.js", "text/javascript; charset=utf-8"),
        _ => {
            return Err(StudioError::not_found(format!("未找到资源：{}", req.path))
                .hint("Studio 页面位于 /；API 见 README.md。"));
        }
    };
    // Path traversal is impossible: only the four whitelisted names above are
    // ever joined to the static directory.
    let full = shared.config.static_dir.join(file);
    match std::fs::read(&full) {
        Ok(bytes) => Ok(HttpResponse::bytes(200, content_type, bytes, Vec::new())),
        Err(error) => Err(StudioError::asset_missing(format!("静态资源缺失：{file}（{error}）"))),
    }
}

// ── prompt response ──────────────────────────────────────────────────────────

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Builds the `POST /api/prompt` response from a validated [`PlannerOutput`].
fn build_prompt_response(
    config: &Config,
    snapshot: &Scene,
    prompt_text: &str,
    output: PlannerOutput,
    plan_ms: f64,
    model_info: &ModelInfo,
) -> Value {
    let PlannerOutput {
        batch,
        batch_json,
        preview_scene: _,
        changed,
        attempts,
        provider_ms,
        assistant_text,
        tool_call_id,
        usage,
        usage_totals: _,
        generation_before,
        generation_after,
    } = output;

    let revision_before = snapshot.revision;
    let revision_after = changed.revision_after;
    let ops_count = batch.ops.len();
    let labels: Vec<String> = batch.ops.iter().map(short_op_label).collect();
    let ops_label = labels.join("、");
    let ops_text = if ops_count == 0 {
        "空 ops 批（仅推进 revision/generation）".to_string()
    } else {
        format!("{ops_count} 个操作：{ops_label}")
    };
    let op_summaries: Vec<Value> = batch
        .ops
        .iter()
        .enumerate()
        .map(|(index, op)| {
            json!({
                "index": index,
                "op": op_name(op),
                "summary": describe_op(op),
            })
        })
        .collect();

    let live = model_info.provider == "deepseek";
    let provider_label = model_info.provider.as_str();
    let model = model_info.model.as_str();

    let mut plan = vec![
        format!(
            "读取场景 {}：revision {revision_before} · generation {generation_before}，{} 实体 / {} 材质。",
            config.scene_label,
            snapshot.entities.len(),
            snapshot.materials.len()
        ),
        if live {
            format!(
                "{provider_label}（{model}）第 {attempts} 次尝试返回 apply 工具调用（{ops_text}）。"
            )
        } else {
            format!(
                "离线 mock 规划器收到提示「{}」→ 流式发出 apply 工具调用（{ops_text}）。",
                truncate_chars(prompt_text, 48)
            )
        },
    ];
    if attempts > 1 {
        plan.push(format!(
            "已自动修正 {} 次未通过预检的批（结构化错误回喂后重试，最多 {MAX_ATTEMPTS} 次）。",
            attempts - 1
        ));
    }
    plan.push(format!(
        "dry-run 预检通过：{}；目标 revision {revision_before} → {revision_after}，generation {generation_before} → {generation_after}。",
        diff_brief(&changed)
    ));
    plan.push(format!(
        "调用 apply 工具（expected_revision={revision_before}，expected_generation={generation_before}，dry_run=false）并等待人工审核；接受后提交，可随时撤销。"
    ));

    let model_text = assistant_text.trim();
    let assistant_message = if model_text.is_empty() {
        if ops_count == 0 {
            "模型返回了空 ops 批（仅推进 revision/generation，无字段变化）。请核对后接受或拒绝。"
                .to_string()
        } else {
            format!("已生成 {ops_count} 个操作的变更批：{ops_label}。请核对 diff 与画面后接受或拒绝。")
        }
    } else {
        model_text.to_string()
    };

    let summary = if ops_count == 0 {
        "空操作批（仅推进 revision/generation，无字段变化）".to_string()
    } else {
        format!("{ops_count} 个操作：{ops_label}")
    };

    let note = if live {
        format!(
            "live：由 DeepSeek provider（{model}）生成；模型输出已通过 nx_commands dry-run 预检；/api/prompt 不修改 scene/revision/generation/log/undo，仅累计 usage 计数。"
        )
    } else {
        format!(
            "mock：未设置 DEEPSEEK_API_KEY（或已切到 mock 模型），提示不会驱动真实 LLM；本次流式发出内置 warm_light 演示批（{WARM_BATCH_LABEL}）；/api/prompt 不修改 scene/revision/generation/log/undo，仅累计 usage 计数。"
        )
    };

    let mut payload = json!({
        "plan": plan,
        "tool_call": {
            "name": APPLY_TOOL_NAME,
            "arguments": {"batch": batch_json},
        },
        "requires_review": true,
        "assistant_message": assistant_message,
        "preview": {
            "revision_before": revision_before,
            "revision_after": revision_after,
            "generation_before": generation_before,
            "generation_after": generation_after,
            "diff": changed,
            "ops": op_summaries,
            "summary": summary,
            "files": Config::files_info(),
        },
        "model": model_info,
        "note": note,
        "attempts": attempts,
        "tool_call_id": tool_call_id,
        "timing": {
            "plan_ms": plan_ms,
            "provider_ms": round2(provider_ms),
        },
    });
    if let Some(usage) = usage {
        payload["usage"] = usage_to_json(&usage);
    }
    payload
}

fn usage_to_json(usage: &Usage) -> Value {
    json!({
        "input_tokens": usage.input_tokens,
        "output_tokens": usage.output_tokens,
        "reasoning_tokens": usage.reasoning_tokens,
        "cached_input_tokens": usage.cached_input_tokens,
    })
}

// ── connection lifecycle ─────────────────────────────────────────────────────

fn handle_connection(mut stream: TcpStream, shared: &Arc<Shared>) {
    let started = Instant::now();
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(300)));

    let (method, path, result) = match read_request(&mut stream) {
        ReadOutcome::Request(request) => {
            let method = request.method.clone();
            let path = request.path.clone();
            let routed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| route(&request, shared)));
            let result = match routed {
                Ok(result) => result,
                Err(_) => Err(StudioError::internal("服务器内部错误").hint("查看服务器控制台日志。")),
            };
            (method, path, result)
        }
        ReadOutcome::Reject(error) => {
            {
                let mut guard = lock_state(&shared.state);
                guard.record_error(error.status, &error.code, &error.message, error.path.as_deref());
            }
            let response = HttpResponse::from_error(&error);
            if let Err(write_error) = write_response(&mut stream, &response) {
                eprintln!("[studio] 写响应失败：{write_error}");
            }
            println!(
                "[studio] <malformed request> → {} ({:.2}ms)",
                response.status,
                round_ms(started.elapsed())
            );
            return;
        }
    };

    let response = match result {
        Ok(response) => response,
        Err(error) => {
            // Diagnostics only: count error responses + remember the last one
            // (in memory, never persisted, never appended to the audit log).
            {
                let mut guard = lock_state(&shared.state);
                guard.record_error(error.status, &error.code, &error.message, error.path.as_deref());
            }
            HttpResponse::from_error(&error)
        }
    };
    if let Err(write_error) = write_response(&mut stream, &response) {
        eprintln!("[studio] 写响应失败：{write_error}");
    }
    println!(
        "[studio] {method} {path} → {} ({:.2}ms)",
        response.status,
        round_ms(started.elapsed())
    );
}

/// Binds the loopback listener (fixed `127.0.0.1`, port from config).
pub fn bind(config: &Config) -> Result<TcpListener, String> {
    let address = (Ipv4Addr::LOCALHOST, config.port);
    match TcpListener::bind(address) {
        Ok(listener) => Ok(listener),
        Err(error) if error.kind() == ErrorKind::AddrInUse => Err(format!(
            "无法监听 http://{}:{}：端口已被占用（EADDRINUSE）。请换一个端口，例如：--port {} 或 $env:PORT={}",
            config.host,
            config.port,
            config.port.saturating_add(1),
            config.port.saturating_add(1)
        )),
        Err(error) => Err(format!("无法监听 http://{}:{}：{error}", config.host, config.port)),
    }
}

fn print_banner(shared: &Shared) {
    let config = &shared.config;
    let (revision, generation, entities, materials, current_id, persistence_line) = {
        let guard = lock_state(&shared.state);
        let p = &guard.persistence;
        let line = format!(
            "{}（{}；{}；saved_at {}）",
            p.path_label,
            if p.enabled { "自动保存开启" } else { "--no-persist 禁用" },
            if p.resumed_on_start { "启动已恢复" } else { "启动未恢复" },
            p.saved_at.clone().unwrap_or_else(|| "—".to_string())
        );
        (
            guard.store.revision(),
            guard.store.generation(),
            guard.store.scene().entities.len(),
            guard.store.scene().materials.len(),
            guard.selected_model_id.clone(),
            line,
        )
    };
    let entries = models::catalog(config);
    let catalog_line = entries
        .iter()
        .map(|entry| format!("{}({})", entry.id, entry.status))
        .collect::<Vec<_>>()
        .join(" · ");
    let mode_line = if config.is_live() {
        format!("live — 当前模型 {current_id}（DEEPSEEK_API_KEY 已设置，不打印）")
    } else {
        format!(
            "mock — 当前模型 {current_id}（未设置 DEEPSEEK_API_KEY，离线 mock 规划器）"
        )
    };
    println!();
    println!("  NX Studio · engine server (nx-studio-server {SERVER_VERSION}, api v2)");
    println!("  ────────────────────────────────────────────────────────────");
    println!("  URL      http://{}:{}", config.host, config.port);
    println!("  Mode     {mode_line}");
    println!("  Models   {catalog_line}");
    println!(
        "  Scene    {}（revision {revision} · generation {generation}，{entities} 实体 / {materials} 材质）",
        config.scene_label
    );
    println!("  Static   {}", config.engine_relative(&config.static_dir));
    println!(
        "  Out      {}（before.png / after.png / diff.png / scene_after.json）",
        config.engine_relative(&config.out_dir)
    );
    println!("  State    {persistence_line}");
    println!("           （state v1：scene/checkpoints/审计日志≤200/usage/模型 id；不存 generation 与 undo/redo 栈）");
    println!("  Render   nx_bevy_render 子进程（--render-only）+ nx_image_diff；history/checkpoint = SceneStore + 内存快照");
    println!("  Routes   GET  /                  Studio 四区页面（apps/studio）");
    println!("           GET  /api/state          state + generation + 日志 + 指标 + usage + model + checkpoints + persistence");
    println!("           GET  /api/scene          完整场景 JSON + history(can_undo/can_redo/undo_depth) + checkpoints");
    println!("           GET  /api/persistence    state 文件 enabled/path/exists/resumed_on_start/saved_at/note");
    println!("           GET  /api/diagnostics    version/pid/uptime/build/scene/model/timings/history/usage/errors");
    println!("           GET  /api/runtime        运行时预览描述符（available/reason/dirty/rendered/frames/fps/duration/frame_count）");
    println!("           POST /api/runtime/preview  烘焙帧序列 → out-dir/preview/frame-NNN.png（不改 scene/rev/gen/undo；不持久化）");
    println!("           POST /api/prompt         provider/mock → apply 批（expected_revision + expected_generation；仅累计 usage）");
    println!("           POST /api/apply          CAS(rev+gen) → 渲染 + diff（分辨率变化自动按新尺寸重渲染 before）→ 提交");
    println!("           POST /api/undo|redo      SceneStore::undo/redo → 重渲染当前场景 → 返回 state + outcome");
    println!("           POST /api/checkpoint     内存快照（FIFO 64，不改 revision/generation/undo）");
    println!("           POST /api/checkpoint-rename  重命名检查点（仅 label；不改快照/顺序/revision/generation/undo；持久化）");
    println!("           POST /api/checkpoint-delete  删除检查点（移除快照，不可恢复；不改 scene/revision/generation/undo；持久化）");
    println!("           POST /api/restore        恢复检查点（SceneStore::restore：revision+1、可 undo）+ 重渲染/diff");
    println!("           GET  /api/models         模型目录/readiness；POST /api/model 切换（仅 ready；不改 scene/history）");
    println!("           GET  /api/usage          会话累计 requests/attempts/tokens");
    println!("           GET  /files/{{before,after,diff}}.png  最新渲染产物（缺失 404 JSON）");
    println!("           GET  /files/preview/frame-NNN.png  运行时预览帧（3 位数字白名单；失效/缺失 404 JSON）");
    println!("  Stop     Ctrl+C");
    println!();
    if !config.static_dir.join("index.html").is_file() {
        eprintln!(
            "[studio] 警告：{} 下没有 index.html；GET / 将返回 E_ASSET_MISSING。用 --static-dir 指定目录。",
            config.static_dir.display()
        );
    }
}

/// Runs the accept loop: one detached thread per connection.
pub fn serve(shared: Arc<Shared>, listener: TcpListener) -> std::io::Result<()> {
    print_banner(&shared);
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                let shared = Arc::clone(&shared);
                let spawned = std::thread::Builder::new()
                    .name("studio-conn".to_string())
                    .spawn(move || handle_connection(stream, &shared));
                if let Err(error) = spawned {
                    eprintln!("[studio] 无法创建连接线程：{error}");
                }
            }
            Err(error) => {
                if error.kind() == ErrorKind::Interrupted {
                    continue;
                }
                eprintln!("[studio] accept 失败：{error}");
            }
        }
    }
    Ok(())
}

/// Local address helper for tests and callers.
pub fn local_addr(listener: &TcpListener) -> std::io::Result<SocketAddr> {
    listener.local_addr()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{parse_cli, CliParse, EnvInputs, ProviderMode};
    use crate::mock_provider::MOCK_MODEL_ID;
    use crate::state::LogEntry;
    use nx_commands::{CommandBatch, SceneStore};
    use nx_scene::Scene;
    use std::net::TcpStream as StdTcpStream;

    const MINIMAL_SCENE_JSON: &str = include_str!("../../../examples/nx/minimal_scene.json");

    fn scratch_out_dir(tag: &str) -> String {
        crate::config::engine_root()
            .join("out")
            .join("studio")
            .join("_unit_tests")
            .join(format!(
                "{tag}_{}_{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ))
            .to_string_lossy()
            .to_string()
    }

    fn shared_with(env: EnvInputs, tag: &str) -> Arc<Shared> {
        // Use an empty scratch out-dir so `/files/*` is guaranteed missing and
        // the tests never depend on artifacts left behind by a real server run.
        // --no-persist: the tests must never read or write the workspace state file;
        // persistence is exercised explicitly by the dedicated tests below.
        let args = vec![
            "--out-dir".to_string(),
            scratch_out_dir(tag),
            "--no-persist".to_string(),
        ];
        let config = match parse_cli(&args, &env).expect("default config") {
            CliParse::Run(config) => config,
            CliParse::Help => panic!("unexpected help"),
        };
        let config = Arc::new(config);
        let scene = Scene::from_json_str(MINIMAL_SCENE_JSON).expect("minimal scene");
        let state = StudioState::new(config.clone(), SceneStore::new(scene));
        Arc::new(Shared {
            config,
            state: Mutex::new(state),
        })
    }

    /// Shared state with persistence enabled against an isolated state file and
    /// out-dir under `out/studio/_unit_tests` (never the workspace state file).
    /// Runs `init_persistence` and (unless `--fresh` is passed) a startup save.
    fn shared_with_persistence(env: EnvInputs, tag: &str, extra_args: &[&str]) -> Arc<Shared> {
        let out = scratch_out_dir(&format!("{tag}_out"));
        let state_dir = scratch_out_dir(&format!("{tag}_state"));
        let state_file = std::path::Path::new(&state_dir).join("project_state.json");
        let mut args = vec![
            "--out-dir".to_string(),
            out,
            "--state-file".to_string(),
            state_file.to_string_lossy().to_string(),
        ];
        for arg in extra_args {
            args.push((*arg).to_string());
        }
        let config = match parse_cli(&args, &env).expect("persistence test config") {
            CliParse::Run(config) => config,
            CliParse::Help => panic!("unexpected help"),
        };
        let config = Arc::new(config);
        let scene = Scene::from_json_str(MINIMAL_SCENE_JSON).expect("minimal scene");
        let mut state = StudioState::new(config.clone(), SceneStore::new(scene));
        state.init_persistence();
        state.persist_now("startup");
        Arc::new(Shared {
            config,
            state: Mutex::new(state),
        })
    }

    /// Shared state at an explicit (deterministic) out-dir/state-file pair —
    /// used by the HTTP restart/resume tests. Runs `init_persistence` and one
    /// startup save, mirroring `main`.
    fn shared_at(env: EnvInputs, out: &str, state_file: &str, extra_args: &[&str]) -> Arc<Shared> {
        let mut args = vec![
            "--out-dir".to_string(),
            out.to_string(),
            "--state-file".to_string(),
            state_file.to_string(),
        ];
        for arg in extra_args {
            args.push((*arg).to_string());
        }
        let config = match parse_cli(&args, &env).expect("shared_at config") {
            CliParse::Run(config) => config,
            CliParse::Help => panic!("unexpected help"),
        };
        let config = Arc::new(config);
        let scene = Scene::from_json_str(MINIMAL_SCENE_JSON).expect("minimal scene");
        let mut state = StudioState::new(config.clone(), SceneStore::new(scene));
        state.init_persistence();
        state.persist_now("startup");
        Arc::new(Shared {
            config,
            state: Mutex::new(state),
        })
    }

    fn shared_for_tests() -> Arc<Shared> {
        shared_with(EnvInputs::default(), "http")
    }

    fn shared_for_live_tests() -> Arc<Shared> {
        shared_with(
            EnvInputs {
                deepseek_api_key: Some("sk-test-only".to_string()),
                ..Default::default()
            },
            "http_live",
        )
    }

    fn parse_response(raw: &[u8]) -> (u16, String, Value) {
        let text = String::from_utf8_lossy(raw);
        let (head, body) = text.split_once("\r\n\r\n").expect("response has head and body");
        let mut lines = head.split("\r\n");
        let status_line = lines.next().expect("status line");
        let status: u16 = status_line.split_whitespace().nth(1).expect("status code").parse().expect("numeric status");
        let headers = head.to_ascii_lowercase();
        let payload: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        (status, headers, payload)
    }

    /// Sends one raw HTTP request to a throwaway listener running a single
    /// connection through the real `handle_connection` path.
    fn roundtrip(shared: Arc<Shared>, raw: &[u8]) -> (u16, String, Value) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral port");
        let address = listener.local_addr().expect("local addr");
        let worker = std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                handle_connection(stream, &shared);
            }
        });
        let mut stream = StdTcpStream::connect(address).expect("connect to test listener");
        stream.set_read_timeout(Some(Duration::from_secs(20))).expect("read timeout");
        stream.write_all(raw).expect("write request");
        stream.flush().expect("flush request");
        let mut response = Vec::new();
        stream.read_to_end(&mut response).expect("read response");
        worker.join().expect("worker thread");
        parse_response(&response)
    }

    fn get(path: &str) -> Vec<u8> {
        format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: application/json\r\nConnection: close\r\n\r\n").into_bytes()
    }

    fn post(path: &str, body: &str) -> Vec<u8> {
        format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nAccept: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    #[test]
    fn split_target_handles_origin_absolute_and_query_forms() {
        assert_eq!(split_target("/"), ("/".to_string(), String::new()));
        assert_eq!(split_target("/api/state?x=1"), ("/api/state".to_string(), "x=1".to_string()));
        assert_eq!(
            split_target("/api/models?probe=1&t=2"),
            ("/api/models".to_string(), "probe=1&t=2".to_string())
        );
        assert_eq!(
            split_target("/files/before.png?v=1-abc"),
            ("/files/before.png".to_string(), "v=1-abc".to_string())
        );
        assert_eq!(
            split_target("http://127.0.0.1:4180/api/state?y=2"),
            ("/api/state".to_string(), "y=2".to_string())
        );
        assert_eq!(split_target("http://127.0.0.1:4180"), ("/".to_string(), String::new()));
        assert_eq!(split_target("*"), ("*".to_string(), String::new()));
        assert_eq!(split_target("/api/state#frag"), ("/api/state".to_string(), String::new()));
    }

    #[test]
    fn query_flag_parses_truthy_probe_values() {
        assert!(query_flag("probe", "probe"));
        assert!(query_flag("probe=1", "probe"));
        assert!(query_flag("a=1&probe=true", "probe"));
        assert!(query_flag("probe=yes", "probe"));
        assert!(!query_flag("probe=0", "probe"));
        assert!(!query_flag("probe=false", "probe"));
        assert!(!query_flag("xprobe=1", "probe"));
        assert!(!query_flag("", "probe"));
    }

    #[test]
    fn state_scene_prompt_and_usage_contract_over_http() {
        let shared = shared_for_tests();

        // GET /api/state
        let (status, headers, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(status, 200);
        assert!(headers.contains("content-type: application/json; charset=utf-8"));
        assert!(headers.contains("cache-control: no-store"));
        assert!(headers.contains("x-content-type-options: nosniff"));
        assert!(headers.contains("referrer-policy: no-referrer"));
        assert_eq!(state["revision"], 0);
        assert_eq!(state["generation"], 0);
        assert_eq!(state["scene_summary"]["entities"], 5);
        assert_eq!(state["scene_summary"]["materials"], 3);
        assert_eq!(state["scene_summary"]["hero"], "hero_cube");
        assert_eq!(state["scene_summary"]["light"]["id"], "sun");
        assert_eq!(state["files"]["before"], "/files/before.png");
        assert_eq!(state["model"]["id"], "mock");
        assert_eq!(state["model"]["provider"], "mock");
        assert_eq!(state["can_undo"], false);
        assert_eq!(state["can_redo"], false);
        assert_eq!(state["undo_depth"], 0);
        assert_eq!(state["checkpoints"], json!([]));
        assert_eq!(state["checkpoint_limit"], 64);
        assert_eq!(state["usage"]["requests"], 0);
        assert_eq!(state["log"].as_array().map(Vec::len), Some(3));
        assert_eq!(state["server"]["contract"], "studio-v0");
        assert_eq!(state["server"]["api_version"], 2);
        assert!(state.get("media").is_none());

        // GET /api/state with a cache-busting query string.
        let (status, _, state_with_query) = roundtrip(shared.clone(), &get("/api/state?t=123"));
        assert_eq!(status, 200);
        assert_eq!(state_with_query["revision"], 0);

        // GET /api/scene: full scene + history + checkpoints.
        let (status, _, scene) = roundtrip(shared.clone(), &get("/api/scene"));
        assert_eq!(status, 200);
        assert_eq!(scene["revision"], 0);
        assert_eq!(scene["generation"], 0);
        assert_eq!(scene["scene"]["entities"].as_object().map(|map| map.len()), Some(5));
        assert_eq!(scene["scene"]["materials"].as_object().map(|map| map.len()), Some(3));
        assert_eq!(scene["scene"]["settings"]["width"], 640);
        assert_eq!(scene["scene"]["settings"]["height"], 360);
        assert_eq!(scene["scene"]["entities"]["hero_cube"]["name"], "Hero Cube");
        assert_eq!(scene["scene"]["revision"], 0);
        assert_eq!(scene["history"], json!({"can_undo": false, "can_redo": false, "undo_depth": 0}));
        assert_eq!(scene["checkpoints"], json!([]));
        let (status, _, scene_with_query) = roundtrip(shared.clone(), &get("/api/scene?t=1"));
        assert_eq!(status, 200);
        assert_eq!(scene_with_query["revision"], 0);

        // POST /api/prompt returns a pending batch and does NOT change scene state.
        let (status, _, prompt) = roundtrip(
            shared.clone(),
            &post("/api/prompt", r#"{"text":"warm key light, warmer ground, rename the red cube"}"#),
        );
        assert_eq!(status, 200);
        assert_eq!(prompt["tool_call"]["name"], "apply");
        let batch = &prompt["tool_call"]["arguments"]["batch"];
        assert_eq!(batch["expected_revision"], 0);
        assert_eq!(batch["expected_generation"], 0);
        assert_eq!(batch["dry_run"], false);
        assert_eq!(batch["ops"].as_array().map(Vec::len), Some(3));
        assert_eq!(prompt["requires_review"], true);
        assert_eq!(prompt["preview"]["revision_before"], 0);
        assert_eq!(prompt["preview"]["revision_after"], 1);
        assert_eq!(prompt["preview"]["generation_before"], 0);
        assert_eq!(prompt["preview"]["generation_after"], 1);
        assert_eq!(prompt["preview"]["diff"]["changed_entities"], json!(["hero_cube", "sun"]));
        assert_eq!(prompt["preview"]["diff"]["changed_materials"], json!(["ground"]));
        assert_eq!(prompt["preview"]["ops"].as_array().map(Vec::len), Some(3));
        assert_eq!(prompt["preview"]["ops"][0]["op"], "set_light");
        assert_eq!(prompt["preview"]["ops"][0]["summary"], "sun · color [1, 0.62, 0.3] · intensity 12000");
        assert_eq!(prompt["plan"].as_array().map(Vec::len), Some(4));
        assert_eq!(prompt["model"]["id"], "mock");
        assert_eq!(prompt["model"]["provider"], "mock");
        assert_eq!(prompt["model"]["model"], MOCK_MODEL_ID);
        assert_eq!(prompt["attempts"], 1);
        assert!(prompt["timing"]["plan_ms"].is_number());
        assert!(prompt["assistant_message"].as_str().unwrap_or("").contains("Ember Cube"));

        // Scene/revision/generation/log unchanged after the prompt; only usage grew.
        let (status, _, state_after_prompt) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(status, 200);
        assert_eq!(state_after_prompt["revision"], 0);
        assert_eq!(state_after_prompt["generation"], 0);
        assert_eq!(state_after_prompt["log"].as_array().map(Vec::len), Some(3));
        assert_eq!(state_after_prompt["can_undo"], false);
        assert_eq!(state_after_prompt["scene_summary"]["light"]["color"], json!([1.0, 0.93, 0.84]));
        assert_eq!(state_after_prompt["usage"]["requests"], 1);
        assert_eq!(state_after_prompt["usage"]["attempts"], 1);
        assert_eq!(state_after_prompt["usage"]["prompt_tokens"], 0);

        // GET /api/usage: mock requests count, tokens are 0.
        let (status, _, usage) = roundtrip(shared.clone(), &get("/api/usage"));
        assert_eq!(status, 200);
        assert_eq!(usage["requests"], 1);
        assert_eq!(usage["attempts"], 1);
        assert_eq!(usage["prompt_tokens"], 0);
        assert_eq!(usage["completion_tokens"], 0);
        assert_eq!(usage["reasoning_tokens"], 0);
        assert_eq!(usage["cached_tokens"], 0);
        let (status, _, usage_query) = roundtrip(shared.clone(), &get("/api/usage?t=9"));
        assert_eq!(status, 200);
        assert_eq!(usage_query["requests"], 1);

        // Empty history stacks -> structured 409s.
        let (status, _, undo) = roundtrip(shared.clone(), &post("/api/undo", "{}"));
        assert_eq!(status, 409);
        assert_eq!(undo["code"], "C_NO_UNDO");
        assert_eq!(undo["current_revision"], 0);
        assert_eq!(undo["current_generation"], 0);

        let (status, _, redo) = roundtrip(shared.clone(), &post("/api/redo", "{}"));
        assert_eq!(status, 409);
        assert_eq!(redo["code"], "C_NO_REDO");
        assert_eq!(redo["current_revision"], 0);
        assert_eq!(redo["current_generation"], 0);

        let (_, _, state_after_undo) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state_after_undo["revision"], 0);
        assert_eq!(state_after_undo["log"].as_array().map(Vec::len), Some(3));
    }

    #[test]
    fn prompt_errors_are_structured_and_do_not_change_state() {
        let shared = shared_for_tests();
        let cases: Vec<(Vec<u8>, u16, &str)> = vec![
            (post("/api/prompt", "{bad json"), 400, "E_BAD_JSON"),
            (post("/api/prompt", ""), 400, "E_BAD_REQUEST"),
            (post("/api/prompt", r#"{"text":"   "}"#), 400, "E_BAD_REQUEST"),
            (post("/api/prompt", r#"{"text":"hi","extra":1}"#), 400, "E_BAD_REQUEST"),
            (post("/api/prompt", r#"{"txt":"hi"}"#), 400, "E_BAD_REQUEST"),
            (get("/api/prompt"), 405, "E_METHOD_NOT_ALLOWED"),
        ];
        for (raw, expected_status, expected_code) in cases {
            let (status, headers, payload) = roundtrip(shared.clone(), &raw);
            assert_eq!(status, expected_status, "payload: {payload}");
            assert_eq!(payload["code"], expected_code);
            assert!(payload["error"].is_string());
            if expected_status == 405 {
                assert!(headers.contains("allow: post"), "missing Allow header: {headers}");
            }
        }
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["revision"], 0);
        assert_eq!(state["generation"], 0);
        assert_eq!(state["log"].as_array().map(Vec::len), Some(3));
        // Body-validation failures never reach the planner -> no usage counted.
        assert_eq!(state["usage"]["requests"], 0);
        assert_eq!(state["usage"]["attempts"], 0);
    }

    #[test]
    fn bad_apply_batches_are_rejected_without_changing_state() {
        let shared = shared_for_tests();
        let big_ops = format!(
            "{{\"ops\":[{}]}}",
            vec![r#"{"op":"rename","id":"hero_cube","name":"x"}"#; 257].join(",")
        );
        let cases: Vec<(Vec<u8>, u16, &str)> = vec![
            (post("/api/apply", "{not json"), 400, "E_BAD_JSON"),
            (post("/api/apply", ""), 400, "C_PARSE"),
            (post("/api/apply", r#"{"ops":[{"op":"nope","id":"x"}]}"#), 400, "C_PARSE"),
            (post("/api/apply", r#"{"ops":[{"op":"rename","id":"hero_cube","name":"x","extra":1}]}"#), 400, "C_PARSE"),
            (post("/api/apply", r#"{"ops":"nope"}"#), 400, "C_PARSE"),
            (post("/api/apply", r#"{"batch":{"ops":[]},"ops":[]}"#), 400, "E_BAD_REQUEST"),
            (post("/api/apply", r#"{"batch":{"ops":[]},"expected_generation":0}"#), 400, "E_BAD_REQUEST"),
            (post("/api/apply", r#"{"ops":[],"expected_generation":"0"}"#), 400, "C_PARSE"),
            (post("/api/apply", r#"{"ops":[],"expected_generation":-1}"#), 400, "C_PARSE"),
            (post("/api/apply", r#"{"ops":[],"dry_run":true}"#), 400, "E_DRY_RUN"),
            (post("/api/apply", r#"{"batch":{"expected_revision":99,"expected_generation":0,"ops":[{"op":"rename","id":"hero_cube","name":"x"}]}}"#), 409, "C_REVISION"),
            (post("/api/apply", r#"{"ops":[{"op":"rename","id":"hero_cube","name":"x"}],"expected_revision":0,"expected_generation":99}"#), 409, "C_GENERATION"),
            (post("/api/apply", r#"{"ops":[{"op":"delete","id":"ghost"}]}"#), 422, "C_MISSING"),
            (post("/api/apply", r#"{"ops":[{"op":"rename","id":"hero_cube","name":""}]}"#), 422, "C_VALIDATION"),
            (post("/api/apply", r#"{"ops":[{"op":"set","path":"revision","value":9}]}"#), 422, "C_FORBIDDEN_PATH"),
            (get("/api/apply"), 405, "E_METHOD_NOT_ALLOWED"),
            (post("/api/apply", &big_ops), 400, "C_PARSE"),
        ];
        for (raw, expected_status, expected_code) in cases {
            let (status, _, payload) = roundtrip(shared.clone(), &raw);
            assert_eq!(status, expected_status, "payload: {payload}");
            assert_eq!(payload["code"], expected_code, "payload: {payload}");
            assert!(payload["error"].is_string());
            if expected_code == "C_PARSE" {
                assert!(payload["op_index"].is_number() || payload["op_index"].is_null(), "payload: {payload}");
            }
            if expected_code == "C_VALIDATION" {
                assert!(payload["details"].is_array(), "details missing: {payload}");
            }
            if expected_code == "C_REVISION" || expected_code == "C_GENERATION" {
                assert_eq!(payload["current_revision"], 0);
                assert_eq!(payload["current_generation"], 0);
            }
            if expected_code == "C_REVISION" {
                assert_eq!(payload["path"], "expected_revision");
            }
            if expected_code == "C_GENERATION" {
                assert_eq!(payload["path"], "expected_generation");
            }
        }
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["revision"], 0);
        assert_eq!(state["generation"], 0);
        assert_eq!(state["log"].as_array().map(Vec::len), Some(3));
        assert_eq!(state["can_undo"], false);
        assert_eq!(state["scene_summary"]["light"]["color"], json!([1.0, 0.93, 0.84]));
    }

    #[test]
    fn checkpoint_restore_and_scene_endpoints_contract() {
        let shared = shared_for_tests();

        // POST /api/checkpoint with an empty body -> 201, default label.
        let (status, _, checkpoint) = roundtrip(shared.clone(), &post("/api/checkpoint", ""));
        assert_eq!(status, 201, "payload: {checkpoint}");
        assert_eq!(checkpoint["checkpoint"]["id"], "cp-1");
        assert_eq!(checkpoint["checkpoint"]["label"], "rev 0 · gen 0");
        assert_eq!(checkpoint["checkpoint"]["revision"], 0);
        assert_eq!(checkpoint["checkpoint"]["generation"], 0);
        // Both top-level state fields and a nested `state` copy are present.
        assert_eq!(checkpoint["revision"], 0);
        assert_eq!(checkpoint["generation"], 0);
        assert_eq!(checkpoint["state"]["revision"], 0);
        assert_eq!(checkpoint["state"]["checkpoints"].as_array().map(Vec::len), Some(1));
        assert_eq!(checkpoint["log"].as_array().map(Vec::len), Some(4));
        assert_eq!(checkpoint["log"][3]["event"], "checkpoint");
        assert_eq!(checkpoint["log"][3]["checkpoint"], "cp-1");

        // POST /api/checkpoint with a label -> 201 cp-2.
        let (status, _, checkpoint) = roundtrip(shared.clone(), &post("/api/checkpoint", r#"{"label":"before edit"}"#));
        assert_eq!(status, 201);
        assert_eq!(checkpoint["checkpoint"]["id"], "cp-2");
        assert_eq!(checkpoint["checkpoint"]["label"], "before edit");
        assert_eq!(checkpoint["state"]["checkpoints"].as_array().map(Vec::len), Some(2));
        assert_eq!(checkpoint["revision"], 0, "checkpoint never moves revision");
        assert_eq!(checkpoint["generation"], 0, "checkpoint never moves generation");
        assert_eq!(checkpoint["can_undo"], false);

        // GET /api/scene lists both checkpoints (oldest -> newest) and the history.
        let (status, _, scene) = roundtrip(shared.clone(), &get("/api/scene"));
        assert_eq!(status, 200);
        assert_eq!(scene["checkpoints"].as_array().map(Vec::len), Some(2));
        assert_eq!(scene["checkpoints"][0], json!({"id": "cp-1", "label": "rev 0 · gen 0", "revision": 0, "generation": 0}));
        assert_eq!(scene["checkpoints"][1], json!({"id": "cp-2", "label": "before edit", "revision": 0, "generation": 0}));
        assert_eq!(scene["history"], json!({"can_undo": false, "can_redo": false, "undo_depth": 0}));

        // Bad checkpoint bodies -> 400, state unchanged.
        let long = "a".repeat(121);
        for body in [
            r#"{"label":123}"#.to_string(),
            r#"{"note":"x"}"#.to_string(),
            "[]".to_string(),
            format!("{{\"label\":\"{long}\"}}"),
            "{bad json".to_string(),
        ] {
            let (status, _, payload) = roundtrip(shared.clone(), &post("/api/checkpoint", &body));
            assert_eq!(status, 400, "body: {body} payload: {payload}");
            assert!(payload["error"].is_string());
        }
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["log"].as_array().map(Vec::len), Some(5));
        assert_eq!(state["checkpoints"].as_array().map(Vec::len), Some(2));

        // POST /api/restore with unknown id -> 404, structured, state unchanged.
        let (status, _, restore) = roundtrip(shared.clone(), &post("/api/restore", r#"{"id":"cp-999"}"#));
        assert_eq!(status, 404);
        assert_eq!(restore["code"], "E_CHECKPOINT_NOT_FOUND");
        assert_eq!(restore["checkpoint"], "cp-999");
        assert_eq!(restore["current_revision"], 0);
        assert_eq!(restore["current_generation"], 0);
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["revision"], 0);
        assert_eq!(state["generation"], 0);
        assert_eq!(state["log"].as_array().map(Vec::len), Some(5));

        // Bad restore bodies -> 400.
        for body in ["", "{}", r#"{"id":""}"#, r#"{"id":3}"#, r#"{"id":"cp-1","x":1}"#, "[]"] {
            let (status, _, payload) = roundtrip(shared.clone(), &post("/api/restore", body));
            assert_eq!(status, 400, "body: {body} payload: {payload}");
            assert_eq!(payload["code"], "E_BAD_REQUEST", "body: {body}");
        }
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["revision"], 0);
        assert_eq!(state["checkpoints"].as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn checkpoint_rename_and_delete_over_http() {
        let shared = shared_with_persistence(EnvInputs::default(), "checkpoint_manage_http", &["--fresh"]);
        for label in ["one", "two", "three"] {
            let (status, _, _) = roundtrip(
                shared.clone(),
                &post("/api/checkpoint", &format!(r#"{{"label":"{label}"}}"#)),
            );
            assert_eq!(status, 201);
        }
        let (_, _, scene) = roundtrip(shared.clone(), &get("/api/scene"));
        assert_eq!(scene["checkpoints"].as_array().map(Vec::len), Some(3));

        // Rename cp-2 (label trimmed): response carries the updated summary,
        // top-level state + nested state copy; scene/revision/generation/undo
        // and checkpoint order are unchanged.
        let (status, _, renamed) = roundtrip(
            shared.clone(),
            &post("/api/checkpoint-rename", r#"{"id":"cp-2","label":"  renamed two  "}"#),
        );
        assert_eq!(status, 200, "payload: {renamed}");
        assert_eq!(
            renamed["checkpoint"],
            json!({"id": "cp-2", "label": "renamed two", "revision": 0, "generation": 0})
        );
        assert_eq!(renamed["revision"], 0);
        assert_eq!(renamed["generation"], 0);
        assert_eq!(renamed["state"]["checkpoints"].as_array().map(Vec::len), Some(3));
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["revision"], 0);
        assert_eq!(state["generation"], 0);
        assert_eq!(state["can_undo"], false, "rename must not push undo");
        assert_eq!(state["checkpoints"][1]["label"], "renamed two");
        let log = state["log"].as_array().expect("log");
        let last = log.last().expect("log entry");
        assert_eq!(last["event"], "checkpoint.rename");
        assert_eq!(last["checkpoint"], "cp-2");
        assert_eq!(last["revision"], 0);
        assert_eq!(last["generation"], 0);
        assert!(
            last["message"].as_str().unwrap_or("").contains("已重命名检查点 cp-2"),
            "log: {last}"
        );
        let saved = crate::persistence::load_state(&shared.config.state_file)
            .expect("saved state after rename");
        assert_eq!(
            saved.checkpoints.iter().find(|checkpoint| checkpoint.id == "cp-2").map(|checkpoint| checkpoint.label.as_str()),
            Some("renamed two")
        );
        let (_, _, scene) = roundtrip(shared.clone(), &get("/api/scene"));
        let ids: Vec<&str> = scene["checkpoints"].as_array().expect("checkpoints").iter().filter_map(|cp| cp["id"].as_str()).collect();
        assert_eq!(ids, vec!["cp-1", "cp-2", "cp-3"], "rename keeps order");

        // Unknown id + bad bodies for rename: no state change.
        let (status, _, missing) = roundtrip(
            shared.clone(),
            &post("/api/checkpoint-rename", r#"{"id":"cp-999","label":"x"}"#),
        );
        assert_eq!(status, 404);
        assert_eq!(missing["code"], "E_CHECKPOINT_NOT_FOUND");
        assert_eq!(missing["checkpoint"], "cp-999");
        for body in [
            "",
            "{}",
            r#"{"id":"cp-2"}"#,
            r#"{"id":"cp-2","label":""}"#,
            r#"{"id":"cp-2","label":"   "}"#,
            r#"{"id":"cp-2","label":3}"#,
            r#"{"id":"cp-2","label":"x","extra":1}"#,
            "[]",
            "{bad json",
        ] {
            let (status, _, payload) = roundtrip(shared.clone(), &post("/api/checkpoint-rename", body));
            assert_eq!(status, 400, "body: {body} payload: {payload}");
            assert!(payload["error"].is_string(), "body: {body} payload: {payload}");
        }
        let (_, _, scene) = roundtrip(shared.clone(), &get("/api/scene"));
        assert_eq!(scene["checkpoints"][1]["label"], "renamed two");

        // Delete cp-2: removed from state/file, order of the rest preserved,
        // scope untouched; the deleted id can no longer be restored.
        let (status, _, deleted) = roundtrip(
            shared.clone(),
            &post("/api/checkpoint-delete", r#"{"id":"cp-2"}"#),
        );
        assert_eq!(status, 200, "payload: {deleted}");
        assert_eq!(
            deleted["deleted"],
            json!({"id": "cp-2", "label": "renamed two", "revision": 0, "generation": 0})
        );
        assert_eq!(deleted["revision"], 0);
        assert_eq!(deleted["generation"], 0);
        assert_eq!(deleted["state"]["checkpoints"].as_array().map(Vec::len), Some(2));
        let (_, _, scene) = roundtrip(shared.clone(), &get("/api/scene"));
        let ids: Vec<&str> = scene["checkpoints"].as_array().expect("checkpoints").iter().filter_map(|cp| cp["id"].as_str()).collect();
        assert_eq!(ids, vec!["cp-1", "cp-3"], "remaining order preserved");
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["revision"], 0);
        assert_eq!(state["can_undo"], false, "delete must not push undo");
        let last = state["log"].as_array().expect("log").last().expect("log entry").clone();
        assert_eq!(last["event"], "checkpoint.delete");
        assert_eq!(last["checkpoint"], "cp-2");
        assert!(last["message"].as_str().unwrap_or("").contains("已删除检查点 cp-2"));
        let saved = crate::persistence::load_state(&shared.config.state_file)
            .expect("saved state after delete");
        assert_eq!(saved.checkpoints.len(), 2);
        assert!(saved.checkpoints.iter().all(|checkpoint| checkpoint.id != "cp-2"));

        let (status, _, restore) = roundtrip(shared.clone(), &post("/api/restore", r#"{"id":"cp-2"}"#));
        assert_eq!(status, 404);
        assert_eq!(restore["code"], "E_CHECKPOINT_NOT_FOUND");
        let (_, _, scene) = roundtrip(shared.clone(), &get("/api/scene"));
        assert_eq!(scene["revision"], 0, "rename/delete never advance the revision");
        let ids: Vec<&str> = scene["checkpoints"].as_array().expect("checkpoints").iter().filter_map(|cp| cp["id"].as_str()).collect();
        assert_eq!(ids, vec!["cp-1", "cp-3"], "remaining checkpoints stay available");

        // Unknown id + bad bodies for delete: no state change.
        let (status, _, missing) = roundtrip(
            shared.clone(),
            &post("/api/checkpoint-delete", r#"{"id":"cp-999"}"#),
        );
        assert_eq!(status, 404);
        assert_eq!(missing["code"], "E_CHECKPOINT_NOT_FOUND");
        for body in ["", "{}", r#"{"id":""}"#, r#"{"id":"cp-1","x":1}"#, "[]", "{bad json"] {
            let (status, _, payload) = roundtrip(shared.clone(), &post("/api/checkpoint-delete", body));
            assert_eq!(status, 400, "body: {body} payload: {payload}");
            assert!(payload["error"].is_string(), "body: {body} payload: {payload}");
        }
        let (_, _, scene) = roundtrip(shared.clone(), &get("/api/scene"));
        let ids: Vec<&str> = scene["checkpoints"].as_array().expect("checkpoints").iter().filter_map(|cp| cp["id"].as_str()).collect();
        assert_eq!(ids, vec!["cp-1", "cp-3"], "bad delete bodies change nothing");
    }

    #[test]
    fn models_and_model_switch_over_http() {
        let shared = shared_for_tests();

        // GET /api/models: mock default; DeepSeek not_configured; local interface_only.
        let (status, _, models) = roundtrip(shared.clone(), &get("/api/models"));
        assert_eq!(status, 200);
        assert_eq!(models["current"]["id"], "mock");
        assert_eq!(models["current"]["provider"], "mock");
        assert_eq!(models["current"]["model"], MOCK_MODEL_ID);
        assert_eq!(models["current"]["status"], "ready");
        let entries = models["models"].as_array().expect("models array");
        let ids: Vec<&str> = entries.iter().filter_map(|entry| entry["id"].as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "mock",
                "deepseek/deepseek-flash",
                "deepseek/deepseek-v4-pro",
                "local/qwen2.5-0.5b-instruct",
                "local/deepseek-r1-distill-qwen-1.5b",
            ]
        );
        for id in ["deepseek/deepseek-flash", "deepseek/deepseek-v4-pro"] {
            let entry = entries.iter().find(|entry| entry["id"] == id).expect("deepseek entry");
            assert_eq!(entry["provider"], "deepseek");
            assert_eq!(entry["status"], "not_configured");
            assert!(entry["reason"].as_str().unwrap_or("").contains("DEEPSEEK_API_KEY"));
            assert!(entry["capabilities"]["streaming"].is_boolean());
            assert!(entry["capabilities"]["tools"].is_boolean());
        }
        for id in ["local/qwen2.5-0.5b-instruct", "local/deepseek-r1-distill-qwen-1.5b"] {
            let entry = entries.iter().find(|entry| entry["id"] == id).expect("local entry");
            assert_eq!(entry["provider"], "local-wgpu");
            assert_eq!(entry["status"], "interface_only");
            let reason = entry["reason"].as_str().unwrap_or("");
            assert!(reason.contains("接口占位"), "reason: {reason}");
            assert!(reason.contains("未测试"), "reason: {reason}");
        }

        // ?probe=1 without a key is skipped cleanly (no network) and keeps the list.
        let (status, _, probed) = roundtrip(shared.clone(), &get("/api/models?probe=1"));
        assert_eq!(status, 200);
        assert_eq!(probed["probe"]["ok"], false);
        assert!(probed["probe"]["error"].as_str().unwrap_or("").contains("DEEPSEEK_API_KEY"));
        assert_eq!(probed["models"].as_array().map(Vec::len), Some(5));
        assert_eq!(probed["current"]["id"], "mock");

        // Switching to a not_configured DeepSeek model -> 409 E_MODEL_NOT_READY.
        let (status, _, payload) = roundtrip(shared.clone(), &post("/api/model", r#"{"id":"deepseek/deepseek-flash"}"#));
        assert_eq!(status, 409);
        assert_eq!(payload["code"], "E_MODEL_NOT_READY");
        assert_eq!(payload["model"], "deepseek/deepseek-flash");
        assert_eq!(payload["status"], "not_configured");
        assert!(payload["reason"].as_str().unwrap_or("").contains("DEEPSEEK_API_KEY"));
        assert!(payload["hint"].is_string());

        // Local placeholder -> 409 E_MODEL_NOT_READY (interface_only).
        let (status, _, payload) = roundtrip(shared.clone(), &post("/api/model", r#"{"id":"local/qwen2.5-0.5b-instruct"}"#));
        assert_eq!(status, 409);
        assert_eq!(payload["code"], "E_MODEL_NOT_READY");
        assert_eq!(payload["status"], "interface_only");

        // Unknown model -> 404.
        let (status, _, payload) = roundtrip(shared.clone(), &post("/api/model", r#"{"id":"nope/nothing"}"#));
        assert_eq!(status, 404);
        assert_eq!(payload["code"], "E_MODEL_NOT_FOUND");
        assert_eq!(payload["model"], "nope/nothing");

        // Bad model bodies -> 400.
        for body in ["", "{}", r#"{"id":""}"#, r#"{"id":3}"#, r#"{"id":"mock","x":1}"#, "[]"] {
            let (status, _, payload) = roundtrip(shared.clone(), &post("/api/model", body));
            assert_eq!(status, 400, "body: {body} payload: {payload}");
            assert_eq!(payload["code"], "E_BAD_REQUEST", "body: {body}");
        }

        // Failed switches never changed the selection, scene, revision or log.
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["model"]["id"], "mock");
        assert_eq!(state["revision"], 0);
        assert_eq!(state["generation"], 0);
        assert_eq!(state["log"].as_array().map(Vec::len), Some(3));

        // No-op switch to the current mock -> 200, same shape as /api/models, no log.
        let (status, _, payload) = roundtrip(shared.clone(), &post("/api/model", r#"{"id":"mock"}"#));
        assert_eq!(status, 200);
        assert_eq!(payload["current"]["id"], "mock");
        assert_eq!(payload["models"].as_array().map(Vec::len), Some(5));
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["log"].as_array().map(Vec::len), Some(3));
        assert_eq!(state["revision"], 0);
    }

    #[test]
    fn live_models_are_ready_and_can_switch_over_http() {
        let shared = shared_for_live_tests();
        let (status, _, models) = roundtrip(shared.clone(), &get("/api/models"));
        assert_eq!(status, 200);
        assert_eq!(models["current"]["id"], "deepseek/deepseek-flash");
        assert_eq!(models["current"]["provider"], "deepseek");
        assert_eq!(models["current"]["status"], "ready");
        let entries = models["models"].as_array().expect("models array");
        let flash = entries.iter().find(|entry| entry["id"] == "deepseek/deepseek-flash").expect("flash");
        assert_eq!(flash["status"], "ready");
        assert!(flash.get("reason").is_none());
        let v4 = entries.iter().find(|entry| entry["id"] == "deepseek/deepseek-v4-pro").expect("v4");
        assert_eq!(v4["status"], "ready");
        assert_eq!(v4["capabilities"]["reasoning"], true);
        let mock = entries.iter().find(|entry| entry["id"] == "mock").expect("mock");
        assert_eq!(mock["status"], "ready");
        let local = entries.iter().find(|entry| entry["id"] == "local/qwen2.5-0.5b-instruct").expect("local");
        assert_eq!(local["status"], "interface_only");

        // Switch to deepseek/deepseek-v4-pro -> 200, current updated, log gains model.switch.
        let (status, _, switched) = roundtrip(shared.clone(), &post("/api/model", r#"{"id":"deepseek/deepseek-v4-pro"}"#));
        assert_eq!(status, 200, "payload: {switched}");
        assert_eq!(switched["current"]["id"], "deepseek/deepseek-v4-pro");
        assert_eq!(switched["current"]["model"], "deepseek-v4-pro");
        assert_eq!(switched["current"]["status"], "ready");
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["model"]["id"], "deepseek/deepseek-v4-pro");
        assert_eq!(state["model"]["provider"], "deepseek");
        assert_eq!(state["model"]["mode"], "live");
        assert_eq!(state["revision"], 0, "model switch never moves revision");
        assert_eq!(state["generation"], 0, "model switch never moves generation");
        assert_eq!(state["log"].as_array().map(Vec::len), Some(4));
        assert_eq!(state["log"][3]["event"], "model.switch");
        assert_eq!(state["log"][3]["provider"], "deepseek");
        // The note never contains the key.
        assert!(!state["model"]["note"].as_str().unwrap_or("").contains("sk-test-only"));
        assert!(!state["log"][3]["message"].as_str().unwrap_or("").contains("sk-test-only"));

        // Switch to mock -> prompt would now use the mock provider.
        let (status, _, switched) = roundtrip(shared.clone(), &post("/api/model", r#"{"id":"mock"}"#));
        assert_eq!(status, 200);
        assert_eq!(switched["current"]["id"], "mock");
        assert_eq!(switched["current"]["provider"], "mock");
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["model"]["mode"], "mock");
        assert_eq!(state["log"].as_array().map(Vec::len), Some(5));

        // Switch back to DeepSeek flash.
        let (status, _, switched) = roundtrip(shared.clone(), &post("/api/model", r#"{"id":"deepseek/deepseek-flash"}"#));
        assert_eq!(status, 200);
        assert_eq!(switched["current"]["id"], "deepseek/deepseek-flash");
        assert_eq!(state["revision"], 0);
    }

    #[test]
    fn static_and_media_routes_and_method_guards() {
        let shared = shared_for_tests();

        let (status, headers, _) = roundtrip(shared.clone(), &get("/"));
        assert_eq!(status, 200);
        assert!(headers.contains("content-type: text/html; charset=utf-8"));
        let (status, _, _) = roundtrip(shared.clone(), &get("/index.html"));
        assert_eq!(status, 200);
        let (status, headers, _) = roundtrip(shared.clone(), &get("/style.css"));
        assert_eq!(status, 200);
        assert!(headers.contains("content-type: text/css; charset=utf-8"));
        let (status, headers, _) = roundtrip(shared.clone(), &get("/app.js"));
        assert_eq!(status, 200);
        assert!(headers.contains("content-type: text/javascript; charset=utf-8"));

        // Non-whitelisted static paths and traversal attempts -> 404 JSON.
        for path in ["/server.mjs", "/smoke-test.mjs", "/../server.mjs", "/files/../server.mjs", "/api", "/api/unknown", "/files/nope.png", "/files/"] {
            let (status, _, payload) = roundtrip(shared.clone(), &get(path));
            assert_eq!(status, 404, "path {path}");
            assert_eq!(payload["code"], "E_NOT_FOUND", "path {path}");
        }
        // The unknown-API hint lists the v2 endpoints.
        let (_, _, unknown) = roundtrip(shared.clone(), &get("/api/unknown"));
        assert!(unknown["hint"].as_str().unwrap_or("").contains("/api/scene"));
        // Media missing before any render -> 404 JSON (no placeholder SVG).
        for path in ["/files/before.png", "/files/after.png", "/files/diff.png"] {
            let (status, _, payload) = roundtrip(shared.clone(), &get(path));
            assert_eq!(status, 404, "path {path}");
            assert_eq!(payload["code"], "E_NOT_FOUND");
        }
        // Method checks: existing routes.
        let (status, headers, payload) = roundtrip(shared.clone(), &post("/", "{}"));
        assert_eq!(status, 405);
        assert_eq!(payload["code"], "E_METHOD_NOT_ALLOWED");
        assert!(headers.contains("allow: get"));
        let (status, headers, _) = roundtrip(shared.clone(), &post("/files/before.png", "{}"));
        assert_eq!(status, 405);
        assert!(headers.contains("allow: get"));
        let (status, headers, _) = roundtrip(shared.clone(), &get("/api/undo"));
        assert_eq!(status, 405);
        assert!(headers.contains("allow: post"));
        // Method checks: v2 routes.
        for (raw, allow) in [
            (get("/api/redo"), "post"),
            (get("/api/checkpoint"), "post"),
            (get("/api/checkpoint-rename"), "post"),
            (get("/api/checkpoint-delete"), "post"),
            (get("/api/restore"), "post"),
            (get("/api/model"), "post"),
            (post("/api/scene", "{}"), "get"),
            (post("/api/models", "{}"), "get"),
            (post("/api/usage", "{}"), "get"),
            (post("/api/state", "{}"), "get"),
        ] {
            let (status, headers, payload) = roundtrip(shared.clone(), &raw);
            assert_eq!(status, 405, "allow {allow}");
            assert_eq!(payload["code"], "E_METHOD_NOT_ALLOWED");
            assert!(headers.contains(&format!("allow: {allow}")), "headers: {headers}");
        }
        // OPTIONS on a known route -> 405.
        let options = b"OPTIONS /api/state HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
        let (status, headers, _) = roundtrip(shared.clone(), options);
        assert_eq!(status, 405);
        assert!(headers.contains("allow: get"));
    }

    #[test]
    fn oversized_bodies_are_rejected_with_413() {
        let shared = shared_for_tests();
        for path in ["/api/prompt", "/api/model", "/api/checkpoint"] {
            let mut raw = format!(
                "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: 70000\r\nConnection: close\r\n\r\n"
            )
            .into_bytes();
            raw.extend_from_slice(&vec![b'x'; 70000]);
            let (status, _, payload) = roundtrip(shared.clone(), &raw);
            assert_eq!(status, 413, "path {path}");
            assert_eq!(payload["code"], "E_BODY_TOO_LARGE");
        }
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["revision"], 0);
        assert_eq!(state["log"].as_array().map(Vec::len), Some(3));
    }

    #[test]
    fn chunked_requests_are_rejected_cleanly() {
        let shared = shared_for_tests();
        let raw = b"POST /api/prompt HTTP/1.1\r\nHost: 127.0.0.1\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n0\r\n\r\n";
        let (status, _, payload) = roundtrip(shared.clone(), raw);
        assert_eq!(status, 400);
        assert_eq!(payload["code"], "E_BAD_REQUEST");
    }

    #[test]
    fn prompt_response_shape_matches_the_frontend_contract() {
        let shared = shared_for_tests();
        let store = {
            let guard = lock_state(&shared.state);
            guard.store.clone()
        };
        let output = run_prompt_loop(&ProviderMode::Mock, MOCK_MODEL_ID, &store, "warm it", 3)
            .expect("mock plan");
        let model_info = models::model_info(&shared.config, "mock");
        let payload = build_prompt_response(&shared.config, store.scene(), "warm it", output, 12.34, &model_info);
        assert_eq!(payload["tool_call"]["name"], "apply");
        let batch = &payload["tool_call"]["arguments"]["batch"];
        assert!(batch["ops"].is_array());
        assert_eq!(batch["expected_revision"], 0);
        assert_eq!(batch["expected_generation"], 0);
        assert_eq!(batch["dry_run"], false);
        assert_eq!(payload["requires_review"], true);
        assert_eq!(payload["preview"]["revision_before"], 0);
        assert_eq!(payload["preview"]["revision_after"], 1);
        assert_eq!(payload["preview"]["generation_before"], 0);
        assert_eq!(payload["preview"]["generation_after"], 1);
        assert_eq!(payload["preview"]["files"]["before"], "/files/before.png");
        assert_eq!(payload["preview"]["summary"], "3 个操作：set_light sun、set_material ground、rename hero_cube");
        assert_eq!(payload["timing"]["plan_ms"], 12.34);
        assert_eq!(payload["model"]["id"], "mock");
        assert_eq!(payload["model"]["provider"], "mock");
        assert_eq!(payload["attempts"], 1);
        assert!(payload["note"].as_str().unwrap_or("").starts_with("mock："));
        let plan = payload["plan"].as_array().expect("plan array");
        assert_eq!(plan.len(), 4);
        assert!(plan[0].as_str().unwrap_or("").contains("revision 0"));
        assert!(plan[0].as_str().unwrap_or("").contains("generation 0"));
        assert!(plan[1].as_str().unwrap_or("").contains("warm it"));
        assert!(plan[3].as_str().unwrap_or("").contains("expected_generation=0"));
    }

    #[test]
    fn log_entries_serialize_with_optional_fields() {
        let entry = LogEntry::new("success", "apply", "msg")
            .with_revision(1)
            .with_generation(2)
            .with_ops(3)
            .with_revisions(0, 1)
            .with_generations(1, 2)
            .with_apply_ms(5.5)
            .with_render_ms(4.0)
            .with_prompt("warm");
        let value = serde_json::to_value(&entry).expect("serialize");
        assert_eq!(value["event"], "apply");
        assert_eq!(value["generation"], 2);
        assert_eq!(value["generation_before"], 1);
        assert_eq!(value["generation_after"], 2);
        assert_eq!(value["apply_ms"], 5.5);
        assert_eq!(value["render_ms"], 4.0);
        assert_eq!(value["prompt"], "warm");
        assert!(value.get("undo_ms").is_none());
        assert!(value.get("redo_ms").is_none());
        assert!(value.get("restore_ms").is_none());
    }

    /// Keeps the unused `CommandBatch` import meaningful across refactors.
    #[test]
    fn apply_request_parses_expected_generation_into_the_batch() {
        let batch = CommandBatch::parse(
            r#"{"expected_revision": 1, "expected_generation": 4, "dry_run": false, "ops": [{"op": "rename", "id": "hero_cube", "name": "X"}]}"#,
        )
        .expect("batch parses");
        assert_eq!(batch.expected_revision, Some(1));
        assert_eq!(batch.expected_generation, Some(4));
    }

    // ── P2-1 persistence + diagnostics over HTTP ─────────────────────────────

    fn json_keys(value: &Value) -> Vec<String> {
        value
            .as_object()
            .expect("object")
            .keys()
            .cloned()
            .collect()
    }

    #[test]
    fn persistence_and_diagnostics_endpoints_over_http() {
        let shared = shared_with_persistence(EnvInputs::default(), "persist_http", &[]);

        // /api/state: exact 5-field persistence summary + links; existing fields kept.
        let (status, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(status, 200);
        let mut keys = json_keys(&state["persistence"]);
        keys.sort();
        assert_eq!(keys, vec!["enabled", "note", "path", "resumed_on_start", "saved_at"]);
        assert_eq!(state["persistence"]["enabled"], true);
        assert!(state["persistence"]["path"].as_str().expect("path").ends_with("project_state.json"));
        assert_eq!(state["persistence"]["resumed_on_start"], false);
        assert!(state["persistence"]["saved_at"].as_str().expect("saved_at").ends_with('Z'));
        assert!(state["persistence"]["note"].as_str().expect("note").contains("自动保存"));
        assert_eq!(state["links"]["persistence"], "/api/persistence");
        assert_eq!(state["links"]["diagnostics"], "/api/diagnostics");
        // Existing v2 fields are untouched.
        assert_eq!(state["revision"], 0);
        assert_eq!(state["generation"], 0);
        assert_eq!(state["checkpoints"].as_array().expect("checkpoints").len(), 0);
        assert_eq!(state["model"]["id"], "mock");

        // Startup save exists on disk and matches the summary.
        let saved_at = state["persistence"]["saved_at"].as_str().expect("saved_at").to_string();
        let saved = crate::persistence::load_state(&shared.config.state_file).expect("startup state file");
        assert_eq!(saved.state_version, 1);
        assert_eq!(saved.saved_at, saved_at);
        assert_eq!(saved.model_id, "mock");
        assert_eq!(saved.scene.revision, 0);
        assert!(saved.checkpoints.is_empty());
        assert_eq!(saved.usage.requests, 0);
        let events: Vec<&str> = saved.log.iter().map(|entry| entry.event.as_str()).collect();
        assert!(events.contains(&"studio.start"));
        assert!(events.contains(&"persistence.start"));

        // GET /api/persistence: summary + exists + diagnostic extras.
        let (status, _, persistence) = roundtrip(shared.clone(), &get("/api/persistence"));
        assert_eq!(status, 200);
        for key in [
            "enabled", "path", "exists", "resumed_on_start", "saved_at", "note",
            "state_version", "save_count", "last_save_error", "last_load_error",
        ] {
            assert!(persistence.get(key).is_some(), "/api/persistence missing {key}");
        }
        assert_eq!(persistence["enabled"], true);
        assert_eq!(persistence["exists"], true);
        assert_eq!(persistence["resumed_on_start"], false);
        assert_eq!(persistence["saved_at"], saved_at);
        assert_eq!(persistence["state_version"], 1);
        assert_eq!(persistence["save_count"], 1);
        assert_eq!(persistence["last_save_error"], Value::Null);
        assert_eq!(persistence["last_load_error"], Value::Null);
        assert_eq!(persistence["path"], state["persistence"]["path"]);

        // GET /api/diagnostics: minimal, secret-free runtime diagnostics.
        let (status, _, diag) = roundtrip(shared.clone(), &get("/api/diagnostics"));
        assert_eq!(status, 200);
        assert_eq!(diag["server_version"], crate::config::SERVER_VERSION);
        assert_eq!(diag["api_version"], crate::config::API_VERSION);
        assert_eq!(diag["contract"], "studio-v0");
        assert_eq!(diag["pid"], std::process::id());
        assert!(diag["uptime_ms"].as_u64().is_some());
        assert_eq!(diag["build"]["debug_assertions"], cfg!(debug_assertions));
        assert!(diag["build"]["profile"].as_str().is_some());
        assert_eq!(diag["scene"]["path"], "examples/nx/minimal_scene.json");
        assert_eq!(diag["scene"]["revision"], 0);
        assert_eq!(diag["scene"]["generation"], 0);
        assert_eq!(diag["scene"]["entities"], 5);
        assert_eq!(diag["scene"]["materials"], 3);
        assert_eq!(diag["scene"]["resolution"]["width"], 640);
        assert_eq!(diag["state_file"]["path"], state["persistence"]["path"]);
        assert_eq!(diag["state_file"]["enabled"], true);
        assert_eq!(diag["state_file"]["exists"], true);
        assert_eq!(diag["state_file"]["resumed_on_start"], false);
        assert_eq!(diag["state_file"]["save_count"], 1);
        assert_eq!(diag["resumed_on_start"], false);
        assert_eq!(diag["model"]["id"], "mock");
        assert_eq!(diag["model"]["provider"], "mock");
        assert_eq!(diag["model"]["status"], "ready");
        assert_eq!(diag["model"]["ready"], true);
        assert_eq!(diag["history"]["can_undo"], false);
        assert_eq!(diag["history"]["can_redo"], false);
        assert_eq!(diag["history"]["undo_depth"], 0);
        assert_eq!(diag["history"]["redo_depth"], 0);
        assert_eq!(diag["history"]["undo_limit"], crate::config::UNDO_LIMIT);
        assert_eq!(diag["checkpoint_count"], 0);
        assert_eq!(diag["checkpoint_limit"], crate::config::CHECKPOINT_LIMIT);
        assert_eq!(diag["usage"]["requests"], 0);
        assert_eq!(diag["usage"]["attempts"], 0);
        for key in ["last_apply_ms", "last_undo_ms", "last_redo_ms", "last_restore_ms", "last_render_ms"] {
            assert!(diag["timings"].get(key).is_some(), "timings missing {key}");
        }
        assert_eq!(diag["errors"]["total"], 0);
        assert_eq!(diag["errors"]["last"], Value::Null);
        assert_eq!(diag["persistence"]["enabled"], true);
        assert_eq!(diag["persistence"]["exists"], true);
        assert!(diag["notes"].as_array().expect("notes").len() >= 3);
        let diag_text = diag.to_string();
        assert!(!diag_text.contains("sk-"), "diagnostics must never leak a key");
        assert!(!diag_text.contains("DEEPSEEK_API_KEY="));

        // Method guards for the new read-only endpoints.
        let (status, headers, body) = roundtrip(shared.clone(), &post("/api/persistence", "{}"));
        assert_eq!(status, 405);
        assert!(headers.contains("allow: get"));
        assert_eq!(body["code"], "E_METHOD_NOT_ALLOWED");
        let (status, headers, body) = roundtrip(shared.clone(), &post("/api/diagnostics", "{}"));
        assert_eq!(status, 405);
        assert!(headers.contains("allow: get"));
        assert_eq!(body["code"], "E_METHOD_NOT_ALLOWED");

        // Error counters: the two 405s are recorded (diagnostics only, no audit log entry).
        let (_, _, state_after_guards) = roundtrip(shared.clone(), &get("/api/state"));
        let log_len_after_guards = state_after_guards["log"].as_array().expect("log").len();
        let (_, _, diag) = roundtrip(shared.clone(), &get("/api/diagnostics"));
        assert_eq!(diag["errors"]["total"], 2);
        assert_eq!(diag["errors"]["last"]["code"], "E_METHOD_NOT_ALLOWED");
        assert_eq!(diag["errors"]["last"]["status"], 405);

        // A checkpoint auto-saves: save_count grows, the state file has cp-1.
        let (status, _, cp) = roundtrip(shared.clone(), &post("/api/checkpoint", r#"{"label":"http-persist"}"#));
        assert_eq!(status, 201);
        assert_eq!(cp["checkpoint"]["id"], "cp-1");
        let (_, _, persistence) = roundtrip(shared.clone(), &get("/api/persistence"));
        assert_eq!(persistence["save_count"], 2);
        assert_ne!(persistence["saved_at"], saved_at);
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["persistence"]["saved_at"], persistence["saved_at"]);
        assert_eq!(state["persistence"]["resumed_on_start"], false);
        let saved = crate::persistence::load_state(&shared.config.state_file).expect("state after checkpoint");
        assert_eq!(saved.checkpoints.len(), 1);
        assert_eq!(saved.checkpoints[0].id, "cp-1");
        assert_eq!(saved.checkpoints[0].label, "http-persist");
        assert_eq!(saved.saved_at, persistence["saved_at"]);
        assert_eq!(saved.log.last().expect("last log").event, "checkpoint");

        // A 409 records the last error and leaves the log/state unchanged.
        let (status, _, body) = roundtrip(shared.clone(), &post("/api/undo", "{}"));
        assert_eq!(status, 409);
        assert_eq!(body["code"], "C_NO_UNDO");
        let (_, _, diag) = roundtrip(shared.clone(), &get("/api/diagnostics"));
        assert_eq!(diag["errors"]["total"], 3);
        assert_eq!(diag["errors"]["last"]["code"], "C_NO_UNDO");
        assert_eq!(diag["errors"]["last"]["status"], 409);
        assert_eq!(diag["checkpoint_count"], 1);
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["log"].as_array().expect("log").len(), log_len_after_guards + 1);

        // A no-op model switch does not save; a real switch auto-saves `model_id`.
        let (_, _, _) = roundtrip(shared.clone(), &post("/api/model", r#"{"id":"mock"}"#));
        let (_, _, persistence) = roundtrip(shared.clone(), &get("/api/persistence"));
        assert_eq!(persistence["save_count"], 2);

        // Unknown API hint lists the two new endpoints.
        let (status, _, body) = roundtrip(shared.clone(), &get("/api/nope"));
        assert_eq!(status, 404);
        let hint = body["hint"].as_str().expect("hint");
        assert!(hint.contains("/api/persistence"));
        assert!(hint.contains("/api/diagnostics"));
        assert!(hint.contains("/api/scene"));
    }

    #[test]
    fn persistence_resumes_and_fresh_over_http() {
        let root = scratch_out_dir("resume_http");
        let out = std::path::Path::new(&root).join("out").to_string_lossy().to_string();
        let state_file = std::path::Path::new(&root).join("project_state.json").to_string_lossy().to_string();

        // Run 1: fresh state, checkpoint + one mock prompt (usage) -> auto-saved.
        let shared1 = shared_at(EnvInputs::default(), &out, &state_file, &[]);
        let (status, _, state) = roundtrip(shared1.clone(), &get("/api/state"));
        assert_eq!(status, 200);
        assert_eq!(state["persistence"]["resumed_on_start"], false);
        assert_eq!(state["persistence"]["enabled"], true);
        let (status, _, cp) = roundtrip(shared1.clone(), &post("/api/checkpoint", r#"{"label":"http-resume"}"#));
        assert_eq!(status, 201);
        assert_eq!(cp["checkpoint"]["id"], "cp-1");
        let (status, _, prompt) = roundtrip(shared1.clone(), &post("/api/prompt", r#"{"text":"warm"}"#));
        assert_eq!(status, 200);
        assert_eq!(prompt["requires_review"], true);
        let (_, _, state) = roundtrip(shared1.clone(), &get("/api/state"));
        assert_eq!(state["usage"]["requests"], 1);
        assert_eq!(state["usage"]["attempts"], 1);
        let saved = crate::persistence::load_state(std::path::Path::new(&state_file)).expect("state after run 1");
        assert_eq!(saved.checkpoints.len(), 1);
        assert_eq!(saved.usage.requests, 1);
        drop(shared1);

        // Run 2: same state file -> resume scene (revision), checkpoints, usage,
        // model and log; generation stays 0 and history is empty.
        let shared2 = shared_at(EnvInputs::default(), &out, &state_file, &[]);
        let (status, _, state) = roundtrip(shared2.clone(), &get("/api/state"));
        assert_eq!(status, 200);
        assert_eq!(state["revision"], 0);
        assert_eq!(state["generation"], 0);
        assert_eq!(state["persistence"]["resumed_on_start"], true);
        assert!(state["persistence"]["note"].as_str().expect("note").contains("从 state 文件恢复"));
        assert_eq!(state["checkpoints"].as_array().expect("checkpoints").len(), 1);
        assert_eq!(state["checkpoints"][0]["id"], "cp-1");
        assert_eq!(state["checkpoints"][0]["label"], "http-resume");
        assert_eq!(state["usage"]["requests"], 1);
        assert_eq!(state["usage"]["attempts"], 1);
        assert_eq!(state["can_undo"], false);
        assert_eq!(state["can_redo"], false);
        assert_eq!(state["undo_depth"], 0);
        assert_eq!(state["model"]["id"], "mock");
        let log_events: Vec<&str> = state["log"].as_array().expect("log").iter().filter_map(|e| e["event"].as_str()).collect();
        assert!(log_events.contains(&"checkpoint"), "old audit log must be restored: {log_events:?}");
        assert!(log_events.contains(&"persistence.resumed"));
        assert!(log_events.contains(&"persistence.start"));

        let (status, _, scene) = roundtrip(shared2.clone(), &get("/api/scene"));
        assert_eq!(status, 200);
        assert_eq!(scene["checkpoints"].as_array().expect("checkpoints").len(), 1);
        assert_eq!(scene["history"]["can_undo"], false);
        assert_eq!(scene["history"]["can_redo"], false);
        let (_, _, diag) = roundtrip(shared2.clone(), &get("/api/diagnostics"));
        assert_eq!(diag["resumed_on_start"], true);
        assert_eq!(diag["state_file"]["resumed_on_start"], true);
        assert_eq!(diag["checkpoint_count"], 1);
        assert_eq!(diag["scene"]["generation"], 0);
        assert_eq!(diag["usage"]["requests"], 1);

        // Restored checkpoints keep their ids; the next one continues without collision.
        let (status, _, cp) = roundtrip(shared2.clone(), &post("/api/checkpoint", r#"{"label":"after-resume"}"#));
        assert_eq!(status, 201);
        assert_eq!(cp["checkpoint"]["id"], "cp-2");
        assert_eq!(cp["checkpoints"].as_array().expect("checkpoints").len(), 2);
        let saved = crate::persistence::load_state(std::path::Path::new(&state_file)).expect("state after resume");
        let ids: Vec<&str> = saved.checkpoints.iter().map(|cp| cp.id.as_str()).collect();
        assert_eq!(ids, vec!["cp-1", "cp-2"]);
        assert_eq!(saved.scene.revision, 0);
        assert_eq!(saved.usage.requests, 1);
        assert!(saved.log.iter().any(|entry| entry.event == "persistence.resumed"));
        drop(shared2);

        // Run 3: --fresh ignores the state and overwrites it on startup save.
        let shared3 = shared_at(EnvInputs::default(), &out, &state_file, &["--fresh"]);
        let (_, _, state) = roundtrip(shared3.clone(), &get("/api/state"));
        assert_eq!(state["revision"], 0);
        assert_eq!(state["generation"], 0);
        assert_eq!(state["persistence"]["resumed_on_start"], false);
        assert!(state["persistence"]["note"].as_str().expect("note").contains("--fresh"));
        assert_eq!(state["checkpoints"].as_array().expect("checkpoints").len(), 0);
        assert_eq!(state["usage"]["requests"], 0);
        let log_events: Vec<&str> = state["log"].as_array().expect("log").iter().filter_map(|e| e["event"].as_str()).collect();
        assert!(log_events.contains(&"persistence.fresh"));
        assert!(!log_events.contains(&"checkpoint"));
        assert!(!log_events.contains(&"persistence.resumed"));
        let saved = crate::persistence::load_state(std::path::Path::new(&state_file)).expect("state after --fresh");
        assert_eq!(saved.checkpoints.len(), 0);
        assert_eq!(saved.usage.requests, 0);
        assert_eq!(saved.scene.revision, 0);
        assert!(saved.log.iter().any(|entry| entry.event == "persistence.fresh"));
        assert!(!saved.log.iter().any(|entry| entry.event == "checkpoint"));
        drop(shared3);

        let _ = std::fs::remove_dir_all(&root);
    }

    // ── P2-1 runtime preview over HTTP ───────────────────────────────────────

    fn orbit_scene() -> Scene {
        Scene::from_json_str(include_str!("../../../demos/scenes/orbit-showcase.json"))
            .expect("orbit-showcase scene")
    }

    /// Shared state around an arbitrary scene with a scratch out-dir and
    /// `--no-persist` (never touches the workspace state file).
    fn shared_with_scene(scene: Scene, tag: &str) -> Arc<Shared> {
        let args = vec![
            "--out-dir".to_string(),
            scratch_out_dir(tag),
            "--no-persist".to_string(),
        ];
        let config = match parse_cli(&args, &EnvInputs::default()).expect("scene shared config") {
            CliParse::Run(config) => config,
            CliParse::Help => panic!("unexpected help"),
        };
        let config = Arc::new(config);
        let state = StudioState::new(config.clone(), SceneStore::new(scene));
        Arc::new(Shared {
            config,
            state: Mutex::new(state),
        })
    }

    #[test]
    fn runtime_minimal_scene_http_contract_and_frame_whitelist_rejections() {
        let shared = shared_for_tests(); // minimal scene: no runtime, no motion
        let (status, _, before_state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(status, 200);
        let log_len = before_state["log"].as_array().expect("log").len();

        // GET /api/runtime: frozen 15-field descriptor; unavailable minimal scene.
        let (status, _, runtime) = roundtrip(shared.clone(), &get("/api/runtime"));
        assert_eq!(status, 200);
        let mut keys: Vec<String> = runtime.as_object().expect("descriptor").keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            vec![
                "available", "dirty", "duration_s", "fps", "frame_count", "frames", "loop",
                "preview_ms", "reason", "rendered", "rendered_at", "rendered_generation",
                "rendered_revision", "scene_generation", "scene_revision",
            ]
        );
        assert_eq!(runtime["available"], false);
        assert_eq!(
            runtime["reason"],
            "scene has no runtime, motion, animation or telemetry"
        );
        assert_eq!(runtime["frames"], json!([]));
        assert_eq!(runtime["rendered"], false);
        assert_eq!(runtime["dirty"], false);
        assert_eq!(runtime["rendered_revision"], Value::Null);
        assert_eq!(runtime["rendered_generation"], Value::Null);
        assert_eq!(runtime["rendered_at"], Value::Null);
        assert_eq!(runtime["preview_ms"], Value::Null);
        assert_eq!(runtime["fps"], 8);
        assert_eq!(runtime["duration_s"].as_f64(), Some(2.0));
        assert_eq!(runtime["loop"], true);
        assert_eq!(runtime["frame_count"], 16);
        assert_eq!(runtime["scene_revision"], 0);
        assert_eq!(runtime["scene_generation"], 0);

        // /api/state embeds the same descriptor and links to the endpoint.
        assert_eq!(before_state["runtime"], runtime);
        assert_eq!(before_state["links"]["runtime"], "/api/runtime");

        // Method guards.
        let (status, headers, body) = roundtrip(shared.clone(), &post("/api/runtime", "{}"));
        assert_eq!(status, 405);
        assert!(headers.contains("allow: get"));
        assert_eq!(body["code"], "E_METHOD_NOT_ALLOWED");
        let (status, headers, body) = roundtrip(shared.clone(), &get("/api/runtime/preview"));
        assert_eq!(status, 405);
        assert!(headers.contains("allow: post"));
        assert_eq!(body["code"], "E_METHOD_NOT_ALLOWED");

        // POST preview on a scene without runtime/motion → 422 E_NO_RUNTIME.
        for body in ["", "{}", "  {}  "] {
            let (status, _, error) = roundtrip(shared.clone(), &post("/api/runtime/preview", body));
            assert_eq!(status, 422, "body: {body:?}");
            assert_eq!(error["code"], "E_NO_RUNTIME");
        assert_eq!(
            error["reason"],
            "scene has no runtime, motion, animation or telemetry"
        );
        assert!(error["error"].as_str().expect("error message").contains("scene has no runtime, motion, animation or telemetry"));
            assert!(error["hint"].as_str().expect("hint").contains("/api/runtime/preview"));
        }
        // Non-empty / non-object bodies → 400; malformed JSON → 400 E_BAD_JSON; oversized → 413.
        for body in ["{\"fps\":12}", "{\"x\":1}", "null", "[]", "42", "\"frames\""] {
            let (status, _, error) = roundtrip(shared.clone(), &post("/api/runtime/preview", body));
            assert_eq!(status, 400, "body: {body}");
            assert_eq!(error["code"], "E_BAD_REQUEST", "body: {body}");
        }
        let (status, _, error) = roundtrip(shared.clone(), &post("/api/runtime/preview", "{not json"));
        assert_eq!(status, 400);
        assert_eq!(error["code"], "E_BAD_JSON");
        let huge = format!("{{\"pad\":\"{}\"}}", "a".repeat(70_000));
        let (status, _, error) = roundtrip(shared.clone(), &post("/api/runtime/preview", &huge));
        assert_eq!(status, 413);
        assert_eq!(error["code"], "E_BODY_TOO_LARGE");

        // None of the above changed scene/revision/generation/undo/log/usage.
        let (_, _, after_state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(after_state["revision"], 0);
        assert_eq!(after_state["generation"], 0);
        assert_eq!(after_state["undo_depth"], 0);
        assert_eq!(after_state["can_undo"], false);
        assert_eq!(after_state["checkpoints"], json!([]));
        assert_eq!(after_state["usage"]["requests"], 0);
        assert_eq!(after_state["log"].as_array().expect("log").len(), log_len);
        assert_eq!(after_state["runtime"]["available"], false);
        // Errors were counted for diagnostics only.
        let (_, _, diag) = roundtrip(shared.clone(), &get("/api/diagnostics"));
        assert!(diag["errors"]["total"].as_u64().expect("errors.total") >= 1);
        assert_eq!(diag["runtime"]["available"], false);

        // Frame whitelist: everything is 404 JSON on an unavailable/unrendered scene.
        for path in [
            "/files/preview/frame-000.png",
            "/files/preview/frame-015.png",
            "/files/preview/frame-999.png",
            "/files/preview/frame-abc.png",
            "/files/preview/frame-0000.png",
            "/files/preview/frame-16.png",
            "/files/preview/frame-000.PNG",
            "/files/preview/frame-000.png/extra",
            "/files/preview/",
            "/files/preview",
            "/files/preview/../before.png",
            "/files/preview/%2e%2e/../server.mjs",
            "/files/preview/frame-000.png%00.jpg",
        ] {
            let (status, _, error) = roundtrip(shared.clone(), &get(path));
            assert_eq!(status, 404, "path: {path}");
            assert_eq!(error["code"], "E_NOT_FOUND", "path: {path}");
        }
        // GET-only: POST and HEAD are rejected with 405 + Allow: GET.
        let (status, headers, body) = roundtrip(shared.clone(), &post("/files/preview/frame-000.png", "{}"));
        assert_eq!(status, 405);
        assert!(headers.contains("allow: get"));
        assert_eq!(body["code"], "E_METHOD_NOT_ALLOWED");
        let head = b"HEAD /files/preview/frame-000.png HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
        let (status, headers, _) = roundtrip(shared.clone(), head);
        assert_eq!(status, 405, "HEAD is not GET: frame route is GET-only");
        assert!(headers.contains("allow: get"));

        // Unknown API hint lists the runtime endpoints.
        let (status, _, body) = roundtrip(shared.clone(), &get("/api/nope"));
        assert_eq!(status, 404);
        let hint = body["hint"].as_str().expect("hint");
        assert!(hint.contains("/api/runtime"));
        assert!(hint.contains("/api/runtime/preview"));
    }

    #[test]
    fn runtime_orbit_scene_simulated_preview_serves_only_valid_current_frames() {
        let shared = shared_with_scene(orbit_scene(), "runtime_http_orbit");
        let (status, _, runtime) = roundtrip(shared.clone(), &get("/api/runtime"));
        assert_eq!(status, 200);
        assert_eq!(runtime["available"], true);
        assert_eq!(runtime["reason"], Value::Null);
        assert_eq!(runtime["fps"], 8);
        assert_eq!(runtime["duration_s"].as_f64(), Some(2.0));
        assert_eq!(runtime["loop"], true);
        assert_eq!(runtime["frame_count"], 16);
        assert_eq!(runtime["frames"], json!([]));
        assert_eq!(runtime["rendered"], false);
        assert_eq!(runtime["dirty"], true);
        assert_eq!(runtime["rendered_revision"], Value::Null);
        assert_eq!(runtime["preview_ms"], Value::Null);

        // Simulate a successful bake for the current revision/generation:
        // two files on disk, but only frame-000 is covered by frame_count=1.
        let preview_dir = shared.config.out_dir.join("preview");
        std::fs::create_dir_all(&preview_dir).expect("preview dir");
        let fake_png: Vec<u8> = b"\x89PNG\r\n\x1a\nfake-preview-frame-0".to_vec();
        std::fs::write(preview_dir.join("frame-000.png"), &fake_png).expect("write frame 0");
        std::fs::write(preview_dir.join("frame-001.png"), b"not-counted").expect("write frame 1");
        {
            let mut guard = lock_state(&shared.state);
            let revision = guard.store.revision();
            let generation = guard.store.generation();
            guard.runtime_preview.active = true;
            guard.runtime_preview.frame_count = 1;
            guard.runtime_preview.rendered_revision = Some(revision);
            guard.runtime_preview.rendered_generation = Some(generation);
            guard.runtime_preview.rendered_at = Some("2026-12-17T14:00:00.000Z".to_string());
            guard.runtime_preview.preview_ms = Some(50.0);
        }

        let (_, _, runtime) = roundtrip(shared.clone(), &get("/api/runtime"));
        assert_eq!(runtime["rendered"], true);
        assert_eq!(runtime["dirty"], false);
        assert_eq!(runtime["frames"], json!(["/files/preview/frame-000.png"]));
        assert_eq!(runtime["rendered_revision"], 0);
        assert_eq!(runtime["rendered_generation"], 0);
        assert_eq!(runtime["rendered_at"], "2026-12-17T14:00:00.000Z");
        assert_eq!(runtime["preview_ms"], 50.0);
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["runtime"]["rendered"], true);
        assert_eq!(state["runtime"]["frames"], json!(["/files/preview/frame-000.png"]));
        let (_, _, diag) = roundtrip(shared.clone(), &get("/api/diagnostics"));
        assert_eq!(diag["runtime"]["rendered"], true);
        assert_eq!(diag["runtime"]["frame_urls"], 1);
        assert_eq!(diag["runtime"]["dirty"], false);

        // Valid frame → 200 image/png with the exact bytes + media headers.
        let (status, headers, _) = roundtrip(shared.clone(), &get("/files/preview/frame-000.png"));
        assert_eq!(status, 200);
        assert!(headers.contains("content-type: image/png"));
        assert!(headers.contains("x-studio-media-key: preview-000"));
        assert!(headers.contains("x-studio-media-source: nx_bevy_render"));
        // frame-001 exists on disk but is beyond frame_count → 404 (only valid frames are served).
        let (status, _, error) = roundtrip(shared.clone(), &get("/files/preview/frame-001.png"));
        assert_eq!(status, 404);
        assert_eq!(error["code"], "E_NOT_FOUND");
        // Out-of-range / malformed names stay 404.
        for path in ["/files/preview/frame-002.png", "/files/preview/frame-999.png", "/files/preview/../before.png"] {
            let (status, _, error) = roundtrip(shared.clone(), &get(path));
            assert_eq!(status, 404, "path: {path}");
            assert_eq!(error["code"], "E_NOT_FOUND", "path: {path}");
        }

        // Invalidate (what apply/undo/redo/restore do): frames are removed and
        // both the descriptor and the frame route become invalid immediately.
        {
            let mut guard = lock_state(&shared.state);
            guard.invalidate_runtime_preview();
        }
        assert!(!preview_dir.join("frame-000.png").exists(), "invalidation removes frames");
        let (_, _, runtime) = roundtrip(shared.clone(), &get("/api/runtime"));
        assert_eq!(runtime["available"], true);
        assert_eq!(runtime["rendered"], false);
        assert_eq!(runtime["dirty"], true);
        assert_eq!(runtime["frames"], json!([]));
        assert_eq!(runtime["rendered_revision"], 0, "last successful render metadata kept for diagnostics");
        assert_eq!(runtime["rendered_generation"], 0);
        assert_eq!(runtime["rendered_at"], "2026-12-17T14:00:00.000Z");
        assert_eq!(runtime["preview_ms"], 50.0);
        for path in ["/files/preview/frame-000.png", "/files/preview/frame-001.png"] {
            let (status, _, error) = roundtrip(shared.clone(), &get(path));
            assert_eq!(status, 404, "invalidated path: {path}");
            assert_eq!(error["code"], "E_NOT_FOUND");
        }
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["runtime"]["dirty"], true);
        assert_eq!(state["runtime"]["frames"], json!([]));
    }

    #[test]
    fn runtime_animator_only_scene_is_available_with_reason_null_over_http() {
        // Animation showcase with the `runtime` block removed: only the entity
        // animators make it previewable (no runtime block, no `motion`).
        let mut scene = Scene::from_json_str(include_str!("../../../demos/scenes/animation-showcase.json"))
            .expect("animation-showcase scene");
        scene.runtime = None;
        assert!(scene.has_animation());
        assert!(!scene.has_motion());
        assert!(scene.supports_runtime_preview(), "an animator alone enables runtime preview");
        let shared = shared_with_scene(scene, "runtime_http_animator_only");

        // GET /api/runtime: available=true, reason=null, default timing
        // (8 fps, 2.0 s, loop, 16 frames) because there is no runtime block.
        let (status, _, runtime) = roundtrip(shared.clone(), &get("/api/runtime"));
        assert_eq!(status, 200);
        assert_eq!(runtime["available"], true);
        assert_eq!(runtime["reason"], Value::Null);
        assert_eq!(runtime["fps"], 8);
        assert_eq!(runtime["duration_s"].as_f64(), Some(2.0));
        assert_eq!(runtime["loop"], true);
        assert_eq!(runtime["frame_count"], 16);
        assert_eq!(runtime["frames"], json!([]));
        assert_eq!(runtime["rendered"], false);
        assert_eq!(runtime["dirty"], true);
        assert_eq!(runtime["scene_revision"], 0);
        assert_eq!(runtime["scene_generation"], 0);

        // /api/state embeds the same descriptor; /api/diagnostics agrees.
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["runtime"], runtime);
        let (_, _, diag) = roundtrip(shared.clone(), &get("/api/diagnostics"));
        assert_eq!(diag["runtime"]["available"], true);
        assert_eq!(diag["runtime"]["reason"], Value::Null);
        assert_eq!(diag["runtime"]["frame_count"], 16);
        assert_eq!(diag["runtime"]["frame_urls"], 0);
        assert_eq!(diag["runtime"]["dirty"], true);
    }
}
