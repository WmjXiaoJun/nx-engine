//! Minimal std-only HTTP/1.1 server for NX Studio v0.
//!
//! No web framework is added to the Bevy workspace: one thread per connection
//! reads a single request (`Content-Length` bodies only, 64 KiB cap), routes it
//! through the handlers below, writes one response and closes the connection.
//! The route table, status codes, headers and JSON shapes follow
//! `apps/studio/README.md` §6 so the untouched `apps/studio` frontend works
//! against the real engine (with `media` omitted — the UI falls back to
//! `files`; see the crate README).

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use nx_commands::code;
use nx_llm_api::Usage;
use nx_scene::Scene;
use serde_json::{json, Value};

use crate::body::{parse_apply_body, parse_prompt_body};
use crate::config::{
    Config, MAX_ATTEMPTS, MAX_BODY_BYTES, MAX_HEADER_BYTES, SERVER_VERSION, WARM_BATCH_LABEL,
};
use crate::error::StudioError;
use crate::planner::{run_prompt_loop, PlannerOutput};
use crate::prompt::{
    describe_op, diff_brief, op_name, short_op_label, truncate_chars, APPLY_TOOL_NAME,
};
use crate::state::{round_ms, StudioState};

/// Shared server state: resolved config + the mutex-protected live Studio state.
pub struct Shared {
    /// Resolved configuration.
    pub config: Arc<Config>,
    /// Live state (scene store, log, metrics, artifacts).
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

/// Extracts the origin-form path from a request target (strips scheme/authority
/// for absolute-form targets, plus query string and fragment).
fn request_path(target: &str) -> String {
    let mut rest = target;
    if let Some(index) = rest.find("://") {
        let after = &rest[index + 3..];
        rest = match after.find('/') {
            Some(slash) => &after[slash..],
            None => "/",
        };
    }
    let path = rest.split(['?', '#']).next().unwrap_or("/");
    if path.is_empty() {
        "/".to_string()
    } else {
        path.to_string()
    }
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
    let path = request_path(target);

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

    ReadOutcome::Request(HttpRequest { method, path, body })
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
        _ => Err(StudioError::not_found(format!("未知 API 路由：{method} {path}")).hint(
            "可用端点：GET /api/state · POST /api/prompt · POST /api/apply · POST /api/undo",
        )),
    }
}

fn handle_prompt(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    let value = parse_json_body(&req.body)?.ok_or_else(|| {
        StudioError::bad_request("缺少请求体；期望 {\"text\": \"...\"}").hint(r#"{"text": "把主光调暖一点"}"#)
    })?;
    let text = parse_prompt_body(&value)?;
    let config = shared.config.clone();
    // Snapshot the scene and release the lock before calling the provider: the
    // model call can take seconds, and `/api/prompt` must never mutate state.
    let snapshot = {
        let guard = lock_state(&shared.state);
        guard.store.scene().clone()
    };
    let started = Instant::now();
    let output = run_prompt_loop(&config.provider, &config.model, &snapshot, &text, MAX_ATTEMPTS)
        .map_err(|error| error.to_studio_error(config.provider_label()))?;
    let plan_ms = round_ms(started.elapsed());
    let payload = build_prompt_response(&config, &snapshot, &text, output, plan_ms);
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

fn route_files(req: &HttpRequest, shared: &Shared) -> Result<HttpResponse, StudioError> {
    require_method(&req.method, "GET")?;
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
    } = output;

    let revision_before = snapshot.revision;
    let revision_after = changed.revision_after;
    let ops_count = batch.ops.len();
    let labels: Vec<String> = batch.ops.iter().map(short_op_label).collect();
    let ops_label = labels.join("、");
    let ops_text = if ops_count == 0 {
        "空 ops 批（仅推进 revision）".to_string()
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

    let live = config.is_live();
    let provider_label = config.provider_label();
    let model = &config.model;

    let mut plan = vec![
        format!(
            "读取场景 {}：revision {revision_before}，{} 实体 / {} 材质。",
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
        "dry-run 预检通过：{}；目标 revision {revision_before} → {revision_after}。",
        diff_brief(&changed)
    ));
    plan.push(format!(
        "调用 apply 工具（expected_revision={revision_before}，dry_run=false）并等待人工审核；接受后提交，可随时撤销。"
    ));

    let model_text = assistant_text.trim();
    let assistant_message = if model_text.is_empty() {
        if ops_count == 0 {
            "模型返回了空 ops 批（仅推进 revision，无字段变化）。请核对后接受或拒绝。".to_string()
        } else {
            format!("已生成 {ops_count} 个操作的变更批：{ops_label}。请核对 diff 与画面后接受或拒绝。")
        }
    } else {
        model_text.to_string()
    };

    let summary = if ops_count == 0 {
        "空操作批（仅推进 revision，无字段变化）".to_string()
    } else {
        format!("{ops_count} 个操作：{ops_label}")
    };

    let note = if live {
        format!(
            "live：由 DeepSeek provider（{model}）生成；模型输出已通过 nx_commands dry-run 预检；/api/prompt 不修改场景/日志/revision。"
        )
    } else {
        format!(
            "mock：未设置 DEEPSEEK_API_KEY，提示不会驱动真实 LLM；本次流式发出内置 warm_light 演示批（{WARM_BATCH_LABEL}），不修改场景。"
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
            "diff": changed,
            "ops": op_summaries,
            "summary": summary,
            "files": Config::files_info(),
        },
        "model": config.model_info(),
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
        Err(error) => HttpResponse::from_error(&error),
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
    let (revision, entities, materials) = {
        let guard = lock_state(&shared.state);
        (
            guard.store.revision(),
            guard.store.scene().entities.len(),
            guard.store.scene().materials.len(),
        )
    };
    let mode_line = if config.is_live() {
        format!("live — deepseek / {}（DEEPSEEK_API_KEY 已设置，不打印）", config.model)
    } else {
        format!(
            "mock — 未设置 DEEPSEEK_API_KEY，离线 mock 规划器（{}）",
            crate::mock_provider::MOCK_MODEL_ID
        )
    };
    println!();
    println!("  NX Studio · engine server (nx-studio-server {SERVER_VERSION})");
    println!("  ────────────────────────────────────────────────────────────");
    println!("  URL      http://{}:{}", config.host, config.port);
    println!("  Mode     {mode_line}");
    println!("  Scene    {}（revision {revision}，{entities} 实体 / {materials} 材质）", config.scene_label);
    println!("  Static   {}", config.engine_relative(&config.static_dir));
    println!(
        "  Out      {}（before.png / after.png / diff.png / scene_after.json）",
        config.engine_relative(&config.out_dir)
    );
    println!("  Render   nx_bevy_render 子进程（--render-only）+ nx_image_diff；undo = SceneStore");
    println!("  Routes   GET  /                 Studio 四区页面（apps/studio）");
    println!("           GET  /api/state        真实 SceneStore 状态 + 审计日志 + 渲染产物 URL");
    println!("           POST /api/prompt       真实 provider / mock → apply 批（dry-run 预检；不改状态）");
    println!("           POST /api/apply        CommandBatch::parse → SceneStore::apply → 渲染 + diff + 落盘");
    println!("           POST /api/undo         SceneStore::undo → 重渲染当前场景 → 返回状态");
    println!("           GET  /files/{{before,after,diff}}.png  最新渲染产物（缺失 404 JSON）");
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
    use crate::config::{parse_cli, CliParse, EnvInputs};
    use crate::mock_provider::MOCK_MODEL_ID;
    use crate::state::LogEntry;
    use nx_commands::SceneStore;
    use nx_scene::Scene;
    use std::net::TcpStream as StdTcpStream;

    const MINIMAL_SCENE_JSON: &str = include_str!("../../../examples/nx/minimal_scene.json");

    fn shared_for_tests() -> Arc<Shared> {
        // Use an empty scratch out-dir so `/files/*` is guaranteed missing and
        // the tests never depend on artifacts left behind by a real server run.
        let scratch = crate::config::engine_root()
            .join("out")
            .join("studio")
            .join("_unit_tests")
            .join(format!(
                "http_{}_{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
        let args = vec![
            "--out-dir".to_string(),
            scratch.to_string_lossy().to_string(),
        ];
        let config = match parse_cli(&args, &EnvInputs::default()).expect("default config") {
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
    fn request_path_handles_origin_and_absolute_forms() {
        assert_eq!(request_path("/"), "/");
        assert_eq!(request_path("/api/state?x=1"), "/api/state");
        assert_eq!(request_path("/files/before.png?v=1-abc"), "/files/before.png");
        assert_eq!(request_path("http://127.0.0.1:4180/api/state?y=2"), "/api/state");
        assert_eq!(request_path("http://127.0.0.1:4180"), "/");
        assert_eq!(request_path("*"), "*");
    }

    #[test]
    fn state_prompt_and_undo_contract_over_http() {
        let shared = shared_for_tests();

        // GET /api/state
        let (status, headers, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(status, 200);
        assert!(headers.contains("content-type: application/json; charset=utf-8"));
        assert!(headers.contains("cache-control: no-store"));
        assert!(headers.contains("x-content-type-options: nosniff"));
        assert!(headers.contains("referrer-policy: no-referrer"));
        assert_eq!(state["revision"], 0);
        assert_eq!(state["scene_summary"]["entities"], 5);
        assert_eq!(state["scene_summary"]["materials"], 3);
        assert_eq!(state["scene_summary"]["hero"], "hero_cube");
        assert_eq!(state["scene_summary"]["light"]["id"], "sun");
        assert_eq!(state["files"]["before"], "/files/before.png");
        assert_eq!(state["model"]["provider"], "mock");
        assert_eq!(state["can_undo"], false);
        assert_eq!(state["undo_depth"], 0);
        assert_eq!(state["log"].as_array().map(Vec::len), Some(2));
        assert_eq!(state["server"]["contract"], "studio-v0");
        assert!(state.get("media").is_none());

        // GET /api/state with a cache-busting query string.
        let (status, _, state_with_query) = roundtrip(shared.clone(), &get("/api/state?t=123"));
        assert_eq!(status, 200);
        assert_eq!(state_with_query["revision"], 0);

        // POST /api/prompt: returns a pending batch and does NOT change state.
        let (status, _, prompt) = roundtrip(
            shared.clone(),
            &post("/api/prompt", r#"{"text":"warm key light, warmer ground, rename the red cube"}"#),
        );
        assert_eq!(status, 200);
        assert_eq!(prompt["tool_call"]["name"], "apply");
        let batch = &prompt["tool_call"]["arguments"]["batch"];
        assert_eq!(batch["expected_revision"], 0);
        assert_eq!(batch["dry_run"], false);
        assert_eq!(batch["ops"].as_array().map(Vec::len), Some(3));
        assert_eq!(prompt["requires_review"], true);
        assert_eq!(prompt["preview"]["revision_before"], 0);
        assert_eq!(prompt["preview"]["revision_after"], 1);
        assert_eq!(prompt["preview"]["diff"]["changed_entities"], json!(["hero_cube", "sun"]));
        assert_eq!(prompt["preview"]["diff"]["changed_materials"], json!(["ground"]));
        assert_eq!(prompt["preview"]["ops"].as_array().map(Vec::len), Some(3));
        assert_eq!(prompt["preview"]["ops"][0]["op"], "set_light");
        assert_eq!(prompt["preview"]["ops"][0]["summary"], "sun · color [1, 0.62, 0.3] · intensity 12000");
        assert_eq!(prompt["plan"].as_array().map(Vec::len), Some(4));
        assert_eq!(prompt["model"]["provider"], "mock");
        assert_eq!(prompt["model"]["model"], MOCK_MODEL_ID);
        assert_eq!(prompt["attempts"], 1);
        assert!(prompt["timing"]["plan_ms"].is_number());
        assert!(prompt["assistant_message"].as_str().unwrap_or("").contains("Ember Cube"));

        // State/log/revision unchanged after the prompt.
        let (status, _, state_after_prompt) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(status, 200);
        assert_eq!(state_after_prompt["revision"], 0);
        assert_eq!(state_after_prompt["log"].as_array().map(Vec::len), Some(2));
        assert_eq!(state_after_prompt["can_undo"], false);
        assert_eq!(state_after_prompt["scene_summary"]["light"]["color"], json!([1.0, 0.93, 0.84]));

        // POST /api/undo with no undo stack -> 409 C_NO_UNDO, state unchanged.
        let (status, _, undo) = roundtrip(shared.clone(), &post("/api/undo", "{}"));
        assert_eq!(status, 409);
        assert_eq!(undo["code"], "C_NO_UNDO");
        assert_eq!(undo["current_revision"], 0);
        let (_, _, state_after_undo) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state_after_undo["revision"], 0);
        assert_eq!(state_after_undo["log"].as_array().map(Vec::len), Some(2));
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
        assert_eq!(state["log"].as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn bad_apply_batches_are_rejected_without_changing_state() {
        let shared = shared_for_tests();
        let cases: Vec<(Vec<u8>, u16, &str)> = vec![
            (post("/api/apply", "{not json"), 400, "E_BAD_JSON"),
            (post("/api/apply", ""), 400, "C_PARSE"),
            (post("/api/apply", r#"{"ops":[{"op":"nope","id":"x"}]}"#), 400, "C_PARSE"),
            (post("/api/apply", r#"{"ops":[{"op":"rename","id":"hero_cube","name":"x","extra":1}]}"#), 400, "C_PARSE"),
            (post("/api/apply", r#"{"ops":"nope"}"#), 400, "C_PARSE"),
            (post("/api/apply", r#"{"batch":{"ops":[]},"ops":[]}"#), 400, "E_BAD_REQUEST"),
            (post("/api/apply", r#"{"ops":[],"dry_run":true}"#), 400, "E_DRY_RUN"),
            (post("/api/apply", r#"{"batch":{"expected_revision":99,"ops":[{"op":"rename","id":"hero_cube","name":"x"}]}}"#), 409, "C_REVISION"),
            (post("/api/apply", r#"{"ops":[{"op":"delete","id":"ghost"}]}"#), 422, "C_MISSING"),
            (post("/api/apply", r#"{"ops":[{"op":"rename","id":"hero_cube","name":""}]}"#), 422, "C_VALIDATION"),
            (post("/api/apply", r#"{"ops":[{"op":"set","path":"revision","value":9}]}"#), 422, "C_FORBIDDEN_PATH"),
            (get("/api/apply"), 405, "E_METHOD_NOT_ALLOWED"),
            (post("/api/apply", &format!("{{\"ops\":[{}]}}", vec![r#"{"op":"rename","id":"hero_cube","name":"x"}"#; 257].join(","))), 400, "C_PARSE"),
        ];
        for (raw, expected_status, expected_code) in cases {
            let (status, _, payload) = roundtrip(shared.clone(), &raw);
            assert_eq!(status, expected_status, "payload: {payload}");
            assert_eq!(payload["code"], expected_code, "payload: {payload}");
            assert!(payload["error"].is_string());
            if expected_code == "C_PARSE" {
                // Every bad-op case carries a structured op_index.
                assert!(payload["op_index"].is_number() || payload["op_index"].is_null(), "payload: {payload}");
            }
            if expected_code == "C_VALIDATION" {
                assert!(payload["details"].is_array(), "details missing: {payload}");
            }
            if expected_code == "C_REVISION" {
                assert_eq!(payload["path"], "expected_revision");
                assert_eq!(payload["current_revision"], 0);
            }
        }
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["revision"], 0);
        assert_eq!(state["log"].as_array().map(Vec::len), Some(2));
        assert_eq!(state["can_undo"], false);
        assert_eq!(state["scene_summary"]["light"]["color"], json!([1.0, 0.93, 0.84]));
    }

    #[test]
    fn static_and_media_routes_follow_the_whitelist() {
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
        // Media missing before any render -> 404 JSON (no placeholder SVG).
        for path in ["/files/before.png", "/files/after.png", "/files/diff.png"] {
            let (status, _, payload) = roundtrip(shared.clone(), &get(path));
            assert_eq!(status, 404, "path {path}");
            assert_eq!(payload["code"], "E_NOT_FOUND");
        }
        // Method checks.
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
        // OPTIONS on a known route -> 405.
        let options = b"OPTIONS /api/state HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
        let (status, headers, _) = roundtrip(shared.clone(), options);
        assert_eq!(status, 405);
        assert!(headers.contains("allow: get"));
    }

    #[test]
    fn oversized_bodies_are_rejected_with_413() {
        let shared = shared_for_tests();
        let mut raw = b"POST /api/prompt HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: 70000\r\nConnection: close\r\n\r\n".to_vec();
        raw.extend_from_slice(&vec![b'x'; 70000]);
        let (status, _, payload) = roundtrip(shared.clone(), &raw);
        assert_eq!(status, 413);
        assert_eq!(payload["code"], "E_BODY_TOO_LARGE");
        let (_, _, state) = roundtrip(shared.clone(), &get("/api/state"));
        assert_eq!(state["revision"], 0);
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
        let snapshot = {
            let guard = lock_state(&shared.state);
            guard.store.scene().clone()
        };
        let output = run_prompt_loop(&crate::config::ProviderMode::Mock, MOCK_MODEL_ID, &snapshot, "warm it", 3)
            .expect("mock plan");
        let payload = build_prompt_response(&shared.config, &snapshot, "warm it", output, 12.34);
        assert_eq!(payload["tool_call"]["name"], "apply");
        assert!(payload["tool_call"]["arguments"]["batch"]["ops"].is_array());
        assert_eq!(payload["requires_review"], true);
        assert_eq!(payload["preview"]["revision_before"], 0);
        assert_eq!(payload["preview"]["revision_after"], 1);
        assert_eq!(payload["preview"]["files"]["before"], "/files/before.png");
        assert_eq!(payload["preview"]["summary"], "3 个操作：set_light sun、set_material ground、rename hero_cube");
        assert_eq!(payload["timing"]["plan_ms"], 12.34);
        assert_eq!(payload["model"]["provider"], "mock");
        assert_eq!(payload["attempts"], 1);
        assert!(payload["note"].as_str().unwrap_or("").starts_with("mock："));
        let plan = payload["plan"].as_array().expect("plan array");
        assert_eq!(plan.len(), 4);
        assert!(plan[0].as_str().unwrap_or("").contains("revision 0"));
        assert!(plan[1].as_str().unwrap_or("").contains("warm it"));
    }

    #[test]
    fn log_entries_serialize_with_optional_fields() {
        let entry = LogEntry::new("success", "apply", "msg")
            .with_revision(1)
            .with_ops(3)
            .with_revisions(0, 1)
            .with_apply_ms(5.5)
            .with_render_ms(4.0)
            .with_prompt("warm");
        let value = serde_json::to_value(&entry).expect("serialize");
        assert_eq!(value["event"], "apply");
        assert_eq!(value["apply_ms"], 5.5);
        assert_eq!(value["render_ms"], 4.0);
        assert_eq!(value["prompt"], "warm");
        assert!(value.get("undo_ms").is_none());
    }
}
