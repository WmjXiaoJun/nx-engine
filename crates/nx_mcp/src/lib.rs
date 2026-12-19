//! NX Studio MCP bridge.
//!
//! A small stdio JSON-RPC 2.0 / MCP server that talks to a running
//! `nx-studio-server` over loopback HTTP. External AI assistants (Claude Code,
//! Codex, Cursor, ...) can read a scene, apply command batches with the same
//! revision/generation CAS the editor uses, undo/redo, checkpoint/restore,
//! bake runtime previews and inspect PNG results as MCP image content.
//!
//! The bridge is deliberately thin: Studio remains the source of truth for
//! validation, rendering, history and atomicity. No credentials are read or
//! forwarded; only a local HTTP URL is accepted.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub const PROTOCOL_VERSION: &str = "2025-06-18";
pub const SERVER_NAME: &str = "nx-studio-mcp";
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// A raw HTTP response from Studio. Non-2xx statuses are returned as normal
/// values so tool results can include the error body for the agent to fix.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> Option<Value> {
        serde_json::from_slice::<Value>(&self.body).ok()
    }
}

/// Transport used by the MCP tools. Production uses [`HttpStudio`]; tests use
/// an in-memory fake that records calls and returns pre-written responses.
pub trait StudioApi {
    fn request(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<HttpResponse, String>;
}

/// Minimal blocking HTTP/1.1 client for a local `nx-studio-server`.
/// Only `http://host:port[/prefix]` is accepted (loopback in practice).
pub struct HttpStudio {
    address: String,
    prefix: String,
}

impl HttpStudio {
    pub fn new(base: &str) -> Result<Self, String> {
        let base = base.trim().trim_end_matches('/');
        let rest = base
            .strip_prefix("http://")
            .ok_or_else(|| format!("unsupported Studio URL `{base}`: only http://host:port is supported"))?;
        let (host, prefix) = match rest.find('/') {
            Some(index) => (&rest[..index], rest[index..].to_string()),
            None => (rest, String::new()),
        };
        if host.is_empty() {
            return Err("empty Studio host".to_string());
        }
        let address = if host.contains(':') {
            host.to_string()
        } else {
            format!("{host}:80")
        };
        Ok(Self { address, prefix })
    }

    fn parse_response(raw: &[u8]) -> Result<HttpResponse, String> {
        let split = raw
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .ok_or_else(|| "malformed HTTP response (no header terminator)".to_string())?;
        let head = String::from_utf8_lossy(&raw[..split]);
        let mut lines = head.split("\r\n");
        let status_line = lines
            .next()
            .ok_or_else(|| "empty HTTP response".to_string())?;
        let status = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|value| value.parse::<u16>().ok())
            .ok_or_else(|| format!("malformed HTTP status line `{status_line}`"))?;
        let mut headers = BTreeMap::new();
        for line in lines {
            if let Some((name, value)) = line.split_once(':') {
                headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
            }
        }
        let mut body = raw[split + 4..].to_vec();
        if let Some(length) = headers
            .get("content-length")
            .and_then(|value| value.parse::<usize>().ok())
        {
            if body.len() > length {
                body.truncate(length);
            }
        }
        Ok(HttpResponse {
            status,
            content_type: headers.get("content-type").cloned(),
            body,
        })
    }
}

impl StudioApi for HttpStudio {
    fn request(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<HttpResponse, String> {
        let full_path = format!("{}{}", self.prefix, path);
        let body_bytes = match body {
            Some(value) => serde_json::to_vec(value)
                .map_err(|error| format!("cannot serialize request body: {error}"))?,
            None => Vec::new(),
        };
        let mut stream = TcpStream::connect(&self.address)
            .map_err(|error| format!("cannot connect to Studio at {}: {error}", self.address))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(240)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
        let mut request = format!(
            "{method} {full_path} HTTP/1.1\r\nHost: {}\r\nAccept: application/json, image/png\r\nConnection: close\r\n",
            self.address
        );
        if body.is_some() {
            request.push_str("Content-Type: application/json\r\n");
        }
        request.push_str(&format!("Content-Length: {}\r\n\r\n", body_bytes.len()));
        stream
            .write_all(request.as_bytes())
            .and_then(|_| stream.write_all(&body_bytes))
            .and_then(|_| stream.flush())
            .map_err(|error| format!("cannot send request to Studio: {error}"))?;
        let mut raw = Vec::new();
        stream
            .read_to_end(&mut raw)
            .map_err(|error| format!("cannot read response from Studio: {error}"))?;
        Self::parse_response(&raw)
    }
}

#[derive(Debug, Clone)]
struct ToolOutcome {
    content: Vec<Value>,
    structured: Option<Value>,
    is_error: bool,
}

impl ToolOutcome {
    fn error(message: impl Into<String>) -> Self {
        Self {
            content: vec![json!({"type": "text", "text": message.into()})],
            structured: None,
            is_error: true,
        }
    }

    fn into_value(self) -> Value {
        let mut result = json!({"content": self.content});
        if let Some(structured) = self.structured {
            result["structuredContent"] = structured;
        }
        if self.is_error {
            result["isError"] = json!(true);
        }
        result
    }
}

fn text_content(text: impl Into<String>) -> Value {
    json!({"type": "text", "text": text.into()})
}

fn tool(name: &str, description: &str, input_schema: Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema,
    })
}

fn empty_object_schema() -> Value {
    json!({"type": "object", "properties": {}, "additionalProperties": false})
}

/// The MCP tool catalogue. Kept in one place so README/tests can compare.
pub fn tool_definitions() -> Vec<Value> {
    vec![
        tool(
            "nx_get_scene",
            "Read the current NX scene JSON plus revision, generation, undo/redo availability and checkpoints. Use revision/generation as the CAS inputs to nx_apply.",
            empty_object_schema(),
        ),
        tool(
            "nx_get_state",
            "Read the Studio state (revision/generation, history, model, usage, recent log, persistence and links).",
            empty_object_schema(),
        ),
        tool(
            "nx_apply",
            "Apply an NX command batch through the Studio CAS transaction (validate → render → diff → commit; failure rolls back). `ops` is an array like {\"op\":\"set\",\"path\":\"entities.x.name\",\"value\":\"Y\"}. If expected_revision/expected_generation are omitted the tool snapshots them from GET /api/scene first; pass them explicitly when you already read the scene to avoid races.",
            json!({
                "type": "object",
                "properties": {
                    "ops": {
                        "type": "array",
                        "items": {"type": "object"},
                        "description": "NX command ops: set, set_material, set_light, set_transform, spawn, delete, rename, ... (see docs/rfcs/0002-command-transactions.md)."
                    },
                    "expected_revision": {"type": "integer", "minimum": 0, "description": "CAS guard; omit to use the current revision at call time."},
                    "expected_generation": {"type": "integer", "minimum": 0, "description": "CAS guard; omit to use the current generation at call time."}
                },
                "required": ["ops"],
                "additionalProperties": false
            }),
        ),
        tool(
            "nx_undo",
            "Undo the last committed change in Studio. The result includes the new state and undo/redo availability.",
            empty_object_schema(),
        ),
        tool(
            "nx_redo",
            "Redo the last undone change in Studio.",
            empty_object_schema(),
        ),
        tool(
            "nx_checkpoint",
            "Create a named in-memory checkpoint of the current scene. Checkpoints do not change revision, generation or undo history.",
            json!({
                "type": "object",
                "properties": {
                    "label": {"type": "string", "maxLength": 80, "description": "Optional human-readable label (max 80 chars)."}
                },
                "additionalProperties": false
            }),
        ),
        tool(
            "nx_restore",
            "Restore a checkpoint by id (ids come from nx_get_scene's `checkpoints`). Restore creates a new revision and is undoable.",
            json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string", "minLength": 1, "description": "Checkpoint id, e.g. cp-1."}
                },
                "required": ["id"],
                "additionalProperties": false
            }),
        ),
        tool(
            "nx_get_runtime",
            "Read the baked runtime descriptor: available, dirty, rendered, frame_count, fps/duration and frame URLs. A scene is available when it has runtime, motion, animator, telemetry or bindings.",
            empty_object_schema(),
        ),
        tool(
            "nx_runtime_preview",
            "Bake the current scene's runtime preview frames into Studio's preview directory. May take several seconds (longer for large scenes). Does not change revision/generation/undo; returns the runtime descriptor with frame URLs.",
            empty_object_schema(),
        ),
        tool(
            "nx_get_screenshot",
            "Return a rendered PNG as MCP image content (base64) plus its Studio file path. `which` defaults to after; use preview with `frame` after nx_runtime_preview. If the image is not available the tool returns an error explaining what to do.",
            json!({
                "type": "object",
                "properties": {
                    "which": {"type": "string", "enum": ["before", "after", "diff", "preview"], "default": "after", "description": "Which Studio image to read."},
                    "frame": {"type": "integer", "minimum": 0, "maximum": 999, "default": 0, "description": "Preview frame index when which=preview."}
                },
                "additionalProperties": false
            }),
        ),
        tool(
            "nx_list_models",
            "List configured LLM models, their readiness and the currently selected model id. Use nx_select_model to switch (only ready models are accepted).",
            empty_object_schema(),
        ),
        tool(
            "nx_select_model",
            "Select a ready LLM model for the Studio prompt loop (id from nx_list_models, e.g. `mock` or `deepseek/deepseek-flash`). Does not change scene/revision/generation.",
            json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string", "minLength": 1, "description": "Model id from nx_list_models."}
                },
                "required": ["id"],
                "additionalProperties": false
            }),
        ),
        tool(
            "nx_get_diagnostics",
            "Read Studio diagnostics: version, uptime, scene/model, timings, history, usage and error counters.",
            empty_object_schema(),
        ),
        tool(
            "nx_get_usage",
            "Read session usage counters (prompt requests/attempts/tokens) for the current Studio process.",
            empty_object_schema(),
        ),
        tool(
            "nx_list_assets",
            "List the read-only Studio asset inventory (`assets/**` models and textures) with path, kind, bytes, image dimensions or glTF node/mesh/material counts. Paths are the refs to use in scene fields; writing an asset still needs nx_apply.",
            empty_object_schema(),
        ),
        tool(
            "nx_play_query",
            "Query the fixed-step 60 Hz simulation clock: tick, sim_time_s, wrapped time_s, frame/frame_count, preview_rendered/frame_url, telemetry channel values at time_s, and transforms of motion/animator-driven entities. Does not touch the scene.",
            empty_object_schema(),
        ),
        tool(
            "nx_play_control",
            "Control the fixed-step 60 Hz simulation clock: action play | pause | step | reset | seek. `step` first pauses then advances exactly `ticks` (1..=600, default 1); `seek` takes time_s (0..=86400). Returns the same shape as nx_play_query. This is a simulation clock, NOT a real-time 60 fps renderer; preview frames are separate.",
            json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["play", "pause", "step", "reset", "seek"]},
                    "ticks": {"type": "integer", "minimum": 1, "maximum": 600, "description": "For action=step: whole 60 Hz ticks to advance."},
                    "time_s": {"type": "number", "minimum": 0, "maximum": 86400, "description": "For action=seek: target simulation time in seconds."}
                },
                "required": ["action"],
                "additionalProperties": false
            }),
        ),
        tool(
            "nx_play_tick",
            "Shortcut for nx_play_control action=step: pause and advance exactly `ticks` fixed 60 Hz ticks (default 1), then return the query state (telemetry + animated transforms).",
            json!({
                "type": "object",
                "properties": {
                    "ticks": {"type": "integer", "minimum": 1, "maximum": 600, "default": 1}
                },
                "additionalProperties": false
            }),
        ),
        tool(
            "nx_play_measure",
            "Measure the runtime stack: tick budget (1000/60), last preview bake ms and average ms per baked preview frame, resolution/fps/frame_count, preview rendered/dirty state, and recent apply/render/undo/redo/restore timings. Clearly separates simulation budget from preview render cost.",
            empty_object_schema(),
        ),
        tool(
            "nx_pick",
            "CPU viewport pick: cast a ray through the active scene camera at normalized image coordinates (x right, y down, 0..=1) and return the nearest drawn mesh/model entity (id, name, kind, distance). Optional time_s evaluates animated camera/entity transforms. Bounds-based (AABB), not triangle exact; camera/light-only entities are not pickable.",
            json!({
                "type": "object",
                "properties": {
                    "x": {"type": "number", "minimum": 0, "maximum": 1, "description": "Normalized image x (0 left .. 1 right)."},
                    "y": {"type": "number", "minimum": 0, "maximum": 1, "description": "Normalized image y (0 top .. 1 bottom)."},
                    "time_s": {"type": "number", "minimum": 0, "maximum": 86400, "description": "Optional sample time for camera/motion (default 0)."}
                },
                "required": ["x", "y"],
                "additionalProperties": false
            }),
        ),
    ]
}

/// MCP JSON-RPC server. Generic over the Studio transport so protocol and tool
/// behaviour can be tested without a running server.
pub struct McpServer<C: StudioApi> {
    pub(crate) client: C,
}

impl<C: StudioApi> McpServer<C> {
    pub fn new(client: C) -> Self {
        Self { client }
    }

    /// Handle one JSON-RPC message. `None` means it was a notification and no
    /// response should be written.
    pub fn handle_message(&mut self, message: &Value) -> Option<Value> {
        if !message.is_object() {
            return Some(rpc_error(Value::Null, -32600, "Invalid Request"));
        }
        let id = message.get("id").cloned();
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            if id.is_none() {
                return None;
            }
            return Some(rpc_error(id.unwrap_or(Value::Null), -32600, "Invalid Request"));
        };
        if method.starts_with("notifications/") || id.is_none() {
            return None;
        }
        let id = id.unwrap_or(Value::Null);
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        match method {
            "initialize" => {
                let requested = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or(PROTOCOL_VERSION);
                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "protocolVersion": requested,
                        "capabilities": {"tools": {"listChanged": false}},
                        "serverInfo": {"name": SERVER_NAME, "version": SERVER_VERSION},
                        "instructions": "NX Studio MCP bridge. Read with nx_get_scene; make changes only with nx_apply using the scene's revision/generation (or explicit CAS values); verify with nx_get_state and nx_get_screenshot; use nx_undo / nx_checkpoint / nx_restore for recovery. All edits go through Studio's validation, render/diff and atomic transaction layer. Start by calling nx_get_scene and nx_get_state."
                    }
                }))
            }
            "ping" => Some(json!({"jsonrpc": "2.0", "id": id, "result": {}})),
            "tools/list" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {"tools": tool_definitions()}
            })),
            "resources/list" => Some(json!({"jsonrpc": "2.0", "id": id, "result": {"resources": []}})),
            "resources/templates/list" => Some(json!({"jsonrpc": "2.0", "id": id, "result": {"resourceTemplates": []}})),
            "prompts/list" => Some(json!({"jsonrpc": "2.0", "id": id, "result": {"prompts": []}})),
            "tools/call" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return Some(rpc_error(id, -32602, "tools/call requires params.name"));
                };
                let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                match self.call_tool(name, &arguments) {
                    Ok(outcome) => Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": outcome.into_value()
                    })),
                    Err(message) => Some(rpc_error(id, -32602, &message)),
                }
            }
            other => Some(rpc_error(
                id,
                -32601,
                &format!("Method not found: {other}"),
            )),
        }
    }

    fn call_tool(&mut self, name: &str, arguments: &Value) -> Result<ToolOutcome, String> {
        match name {
            "nx_get_scene" => Ok(self.get_json("/api/scene")),
            "nx_get_state" => Ok(self.get_json("/api/state")),
            "nx_apply" => Ok(self.tool_apply(arguments)),
            "nx_undo" => Ok(self.post_json("/api/undo", None)),
            "nx_redo" => Ok(self.post_json("/api/redo", None)),
            "nx_checkpoint" => {
                let body = match arguments.get("label").and_then(Value::as_str) {
                    Some(label) => json!({"label": label}),
                    None => json!({}),
                };
                Ok(self.post_json("/api/checkpoint", Some(&body)))
            }
            "nx_restore" => {
                let Some(id) = arguments.get("id").and_then(Value::as_str) else {
                    return Err("nx_restore requires a string `id`".to_string());
                };
                let body = json!({"id": id});
                Ok(self.post_json("/api/restore", Some(&body)))
            }
            "nx_get_runtime" => Ok(self.get_json("/api/runtime")),
            "nx_runtime_preview" => Ok(self.post_json("/api/runtime/preview", Some(&json!({})))),
            "nx_get_screenshot" => Ok(self.tool_screenshot(arguments)),
            "nx_list_models" => Ok(self.get_json("/api/models")),
            "nx_select_model" => {
                let Some(id) = arguments.get("id").and_then(Value::as_str) else {
                    return Err("nx_select_model requires a string `id`".to_string());
                };
                let body = json!({"id": id});
                Ok(self.post_json("/api/model", Some(&body)))
            }
            "nx_get_diagnostics" => Ok(self.get_json("/api/diagnostics")),
            "nx_get_usage" => Ok(self.get_json("/api/usage")),
            "nx_list_assets" => Ok(self.get_json("/api/assets")),
            "nx_play_query" => Ok(self.get_json("/api/runtime/query")),
            "nx_play_measure" => Ok(self.get_json("/api/runtime/measure")),
            "nx_play_control" => {
                let mut body = serde_json::Map::new();
                if let Some(action) = arguments.get("action") {
                    body.insert("action".to_string(), action.clone());
                }
                for key in ["ticks", "time_s"] {
                    if let Some(value) = arguments.get(key) {
                        body.insert(key.to_string(), value.clone());
                    }
                }
                Ok(self.post_json(
                    "/api/runtime/control",
                    Some(&Value::Object(body)),
                ))
            }
            "nx_play_tick" => {
                let ticks = arguments.get("ticks").cloned().unwrap_or(json!(1));
                let body = json!({"action": "step", "ticks": ticks});
                Ok(self.post_json("/api/runtime/control", Some(&body)))
            }
            "nx_pick" => {
                let mut body = serde_json::Map::new();
                for key in ["x", "y", "time_s"] {
                    if let Some(value) = arguments.get(key) {
                        body.insert(key.to_string(), value.clone());
                    }
                }
                Ok(self.post_json("/api/pick", Some(&Value::Object(body))))
            }
            other => Err(format!("Unknown tool: {other}")),
        }
    }

    fn get_json(&mut self, path: &str) -> ToolOutcome {
        match self.client.request("GET", path, None) {
            Ok(response) => json_outcome(response),
            Err(error) => ToolOutcome::error(error),
        }
    }

    fn post_json(&mut self, path: &str, body: Option<&Value>) -> ToolOutcome {
        match self.client.request("POST", path, body) {
            Ok(response) => json_outcome(response),
            Err(error) => ToolOutcome::error(error),
        }
    }

    fn tool_apply(&mut self, arguments: &Value) -> ToolOutcome {
        let Some(ops) = arguments.get("ops").filter(|value| value.is_array()) else {
            return ToolOutcome::error("nx_apply requires `ops` to be an array of command objects");
        };
        let mut body = serde_json::Map::new();
        body.insert("ops".to_string(), ops.clone());
        let revision = arguments.get("expected_revision").and_then(Value::as_i64);
        let generation = arguments.get("expected_generation").and_then(Value::as_i64);
        if revision.is_none() || generation.is_none() {
            let scene_response = match self.client.request("GET", "/api/scene", None) {
                Ok(response) => response,
                Err(error) => return ToolOutcome::error(error),
            };
            if !(200..300).contains(&scene_response.status) {
                return json_outcome(scene_response);
            }
            let Some(scene) = scene_response.json() else {
                return ToolOutcome::error("Studio returned a non-JSON /api/scene response");
            };
            if revision.is_none() {
                if let Some(value) = scene.get("revision").and_then(Value::as_i64) {
                    body.insert("expected_revision".to_string(), json!(value));
                }
            }
            if generation.is_none() {
                if let Some(value) = scene.get("generation").and_then(Value::as_i64) {
                    body.insert("expected_generation".to_string(), json!(value));
                }
            }
        }
        if let Some(value) = revision {
            body.insert("expected_revision".to_string(), json!(value));
        }
        if let Some(value) = generation {
            body.insert("expected_generation".to_string(), json!(value));
        }
        let request_body = Value::Object(body);
        self.post_json("/api/apply", Some(&request_body))
    }

    fn tool_screenshot(&mut self, arguments: &Value) -> ToolOutcome {
        let which = arguments.get("which").and_then(Value::as_str).unwrap_or("after");
        let path = match which {
            "before" | "after" | "diff" => format!("/files/{which}.png"),
            "preview" => {
                let frame = arguments
                    .get("frame")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    .min(999);
                format!("/files/preview/frame-{frame:03}.png")
            }
            other => return ToolOutcome::error(format!("unknown screenshot kind `{other}`; use before|after|diff|preview")),
        };
        let response = match self.client.request("GET", &path, None) {
            Ok(response) => response,
            Err(error) => return ToolOutcome::error(error),
        };
        if !(200..300).contains(&response.status) {
            return json_outcome(response);
        }
        let mime = response
            .content_type
            .clone()
            .filter(|value| value.starts_with("image/"))
            .unwrap_or_else(|| "image/png".to_string());
        let data = base64_encode(&response.body);
        ToolOutcome {
            content: vec![
                json!({"type": "image", "data": data, "mimeType": mime}),
                text_content(format!("Studio image path: {path} ({} bytes)", response.body.len())),
            ],
            structured: None,
            is_error: false,
        }
    }
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message}
    })
}

fn json_outcome(response: HttpResponse) -> ToolOutcome {
    let text = response.text();
    let parsed = response.json();
    if (200..300).contains(&response.status) {
        ToolOutcome {
            content: vec![text_content(if text.is_empty() { "{}".to_string() } else { text })],
            structured: parsed,
            is_error: false,
        }
    } else {
        ToolOutcome {
            content: vec![text_content(format!("HTTP {}: {text}", response.status))],
            structured: parsed.map(|body| json!({"status": response.status, "body": body})),
            is_error: true,
        }
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        out.push(ALPHABET[(first >> 2) as usize] as char);
        out.push(ALPHABET[(((first & 0b11) << 4) | (second >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(((second & 0b1111) << 2) | (third >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(third & 0b111111) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Run a newline-delimited JSON-RPC stdio loop. Responses are written one JSON
/// object per line; diagnostics/logs go to stderr (never stdout).
pub fn run_stdio<C: StudioApi, R: std::io::BufRead, W: Write>(
    server: &mut McpServer<C>,
    input: R,
    mut output: W,
) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(message) => server.handle_message(&message),
            Err(error) => Some(rpc_error(
                Value::Null,
                -32700,
                &format!("Parse error: {error}"),
            )),
        };
        if let Some(reply) = reply {
            serde_json::to_writer(&mut output, &reply)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct FakeStudio {
        calls: Vec<(String, String, Option<Value>)>,
        responses: VecDeque<HttpResponse>,
    }

    impl FakeStudio {
        fn new(responses: Vec<HttpResponse>) -> Self {
            Self {
                calls: Vec::new(),
                responses: responses.into(),
            }
        }
    }

    impl StudioApi for FakeStudio {
        fn request(
            &mut self,
            method: &str,
            path: &str,
            body: Option<&Value>,
        ) -> Result<HttpResponse, String> {
            self.calls
                .push((method.to_string(), path.to_string(), body.cloned()));
            self.responses
                .pop_front()
                .ok_or_else(|| format!("unexpected request {method} {path}"))
        }
    }

    fn json_response(status: u16, value: Value) -> HttpResponse {
        HttpResponse {
            status,
            content_type: Some("application/json".to_string()),
            body: serde_json::to_vec(&value).unwrap(),
        }
    }

    fn call(server: &mut McpServer<FakeStudio>, id: i64, name: &str, args: Value) -> Value {
        server
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": {"name": name, "arguments": args}
            }))
            .expect("tools/call response")
    }

    #[test]
    fn initialize_echoes_protocol_and_advertises_tools() {
        let mut server = McpServer::new(FakeStudio::new(vec![]));
        let reply = server
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}
            }))
            .unwrap();
        assert_eq!(reply["id"], 1);
        assert_eq!(reply["result"]["protocolVersion"], "2025-06-18");
        assert!(reply["result"]["capabilities"]["tools"].is_object());
        assert_eq!(reply["result"]["serverInfo"]["name"], SERVER_NAME);
        assert!(reply["result"]["instructions"].as_str().unwrap().contains("nx_apply"));
        assert!(server
            .handle_message(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .is_none());
    }

    #[test]
    fn tools_list_exposes_editor_read_write_render_and_image_tools() {
        let mut server = McpServer::new(FakeStudio::new(vec![]));
        let reply = server
            .handle_message(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}))
            .unwrap();
        let tools = reply["result"]["tools"].as_array().unwrap();
        let names: Vec<&str> = tools.iter().filter_map(|tool| tool["name"].as_str()).collect();
        for expected in [
            "nx_get_scene", "nx_get_state", "nx_apply", "nx_undo", "nx_redo",
            "nx_checkpoint", "nx_restore", "nx_get_runtime", "nx_runtime_preview",
            "nx_get_screenshot", "nx_list_models", "nx_select_model",
            "nx_get_diagnostics", "nx_get_usage", "nx_list_assets",
            "nx_play_query", "nx_play_control", "nx_play_tick", "nx_play_measure",
            "nx_pick",
        ] {
            assert!(names.contains(&expected), "missing tool {expected}");
        }
        for tool in tools {
            assert_eq!(tool["inputSchema"]["type"], "object", "{}", tool["name"]);
            assert!(tool["description"].as_str().unwrap().len() > 20);
        }
    }

    #[test]
    fn get_scene_returns_json_and_structured_content() {
        let scene = json!({"revision": 2, "generation": 5, "scene": {"version": 1}, "history": {"can_undo": true}});
        let mut server = McpServer::new(FakeStudio::new(vec![json_response(200, scene)]));
        let result = call(&mut server, 3, "nx_get_scene", json!({}));
        assert!(result["result"].get("isError").is_none());
        assert!(result["result"]["content"][0]["text"].as_str().unwrap().contains("\"revision\":2"));
        assert_eq!(result["result"]["structuredContent"]["generation"], 5);
        assert_eq!(server.client.calls[0], ("GET".to_string(), "/api/scene".to_string(), None));
    }

    #[test]
    fn apply_snapshots_cas_when_omitted_and_preserves_explicit_values() {
        let mut server = McpServer::new(FakeStudio::new(vec![
            json_response(200, json!({"revision": 3, "generation": 7})),
            json_response(200, json!({"ok": true, "revision": 4, "generation": 8})),
        ]));
        let ops = json!([{"op": "rename", "id": "hero_cube", "name": "New"}]);
        let result = call(&mut server, 4, "nx_apply", json!({"ops": ops}));
        assert!(result["result"].get("isError").is_none());
        assert_eq!(server.client.calls.len(), 2);
        assert_eq!(server.client.calls[0].1, "/api/scene");
        let (method, path, body) = &server.client.calls[1];
        assert_eq!(method, "POST");
        assert_eq!(path, "/api/apply");
        let body = body.as_ref().unwrap();
        assert_eq!(body["expected_revision"], 3);
        assert_eq!(body["expected_generation"], 7);
        assert_eq!(body["ops"], ops);

        let mut explicit = McpServer::new(FakeStudio::new(vec![json_response(200, json!({"ok": true}))]));
        call(
            &mut explicit,
            5,
            "nx_apply",
            json!({"ops": [], "expected_revision": 10, "expected_generation": 11}),
        );
        assert_eq!(explicit.client.calls.len(), 1);
        let body = explicit.client.calls[0].2.as_ref().unwrap();
        assert_eq!(body["expected_revision"], 10);
        assert_eq!(body["expected_generation"], 11);
    }

    #[test]
    fn apply_http_failure_is_a_tool_error_with_status_and_body() {
        let mut server = McpServer::new(FakeStudio::new(vec![json_response(
            409,
            json!({"error": "C_REVISION", "current_revision": 9}),
        )]));
        let result = call(&mut server, 6, "nx_apply", json!({"ops": [], "expected_revision": 8, "expected_generation": 1}));
        assert_eq!(result["result"]["isError"], true);
        let text = result["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("HTTP 409"), "{text}");
        assert!(text.contains("C_REVISION"), "{text}");
        assert_eq!(result["result"]["structuredContent"]["status"], 409);
    }

    #[test]
    fn undo_checkpoint_restore_and_model_use_expected_shapes() {
        let mut server = McpServer::new(FakeStudio::new(vec![
            json_response(200, json!({"ok": true})),
            json_response(201, json!({"checkpoint": {"id": "cp-1"}})),
            json_response(200, json!({"ok": true})),
            json_response(200, json!({"selected_model_id": "mock"})),
        ]));
        call(&mut server, 7, "nx_undo", json!({}));
        call(&mut server, 8, "nx_checkpoint", json!({"label": "before edit"}));
        call(&mut server, 9, "nx_restore", json!({"id": "cp-1"}));
        call(&mut server, 10, "nx_select_model", json!({"id": "mock"}));
        assert_eq!(server.client.calls[0], ("POST".to_string(), "/api/undo".to_string(), None));
        assert_eq!(server.client.calls[1].2, Some(json!({"label": "before edit"})));
        assert_eq!(server.client.calls[2].2, Some(json!({"id": "cp-1"})));
        assert_eq!(server.client.calls[3].2, Some(json!({"id": "mock"})));
    }

    #[test]
    fn screenshot_returns_mcp_image_content_and_preview_path() {
        let png = vec![137, 80, 78, 71, 13, 10, 26, 10, 1, 2, 3];
        let mut server = McpServer::new(FakeStudio::new(vec![
            HttpResponse { status: 200, content_type: Some("image/png".to_string()), body: png.clone() },
            HttpResponse { status: 200, content_type: Some("image/png".to_string()), body: png.clone() },
        ]));
        let result = call(&mut server, 11, "nx_get_screenshot", json!({}));
        assert!(result["result"].get("isError").is_none());
        assert_eq!(result["result"]["content"][0]["type"], "image");
        assert_eq!(result["result"]["content"][0]["mimeType"], "image/png");
        assert_eq!(result["result"]["content"][0]["data"], base64_encode(&png));
        assert_eq!(base64_encode(b"abc"), "YWJj");
        assert_eq!(server.client.calls[0].1, "/files/after.png");

        let preview = call(&mut server, 12, "nx_get_screenshot", json!({"which": "preview", "frame": 7}));
        assert!(preview["result"].get("isError").is_none());
        assert_eq!(server.client.calls[1].1, "/files/preview/frame-007.png");
    }

    #[test]
    fn unknown_tool_and_method_are_jsonrpc_errors() {
        let mut server = McpServer::new(FakeStudio::new(vec![]));
        let tool_error = call(&mut server, 13, "nx_does_not_exist", json!({}));
        assert_eq!(tool_error["error"]["code"], -32602);
        let method_error = server
            .handle_message(&json!({"jsonrpc": "2.0", "id": 14, "method": "bogus/method"}))
            .unwrap();
        assert_eq!(method_error["error"]["code"], -32601);
        let ping = server
            .handle_message(&json!({"jsonrpc": "2.0", "id": 15, "method": "ping"}))
            .unwrap();
        assert_eq!(ping["result"], json!({}));
    }

    #[test]
    fn play_tools_proxy_the_fixed_step_clock_endpoints() {
        let mut server = McpServer::new(FakeStudio::new(vec![
            json_response(200, json!({"ok": true, "tick": 60, "time_s": 1.0})),
            json_response(200, json!({"tick": 60, "time_s": 1.0, "channels": {}})),
            json_response(200, json!({"tick_budget_ms": 16.667})),
            json_response(200, json!({"ok": true, "tick": 61})),
            json_response(200, json!({"hit": "hero_cube", "kind": "mesh"})),
        ]));
        let control = call(
            &mut server,
            20,
            "nx_play_control",
            json!({"action": "step", "ticks": 60}),
        );
        assert!(control["result"].get("isError").is_none());
        assert_eq!(server.client.calls[0].0, "POST");
        assert_eq!(server.client.calls[0].1, "/api/runtime/control");
        assert_eq!(
            server.client.calls[0].2,
            Some(json!({"action": "step", "ticks": 60}))
        );

        call(&mut server, 21, "nx_play_query", json!({}));
        assert_eq!(server.client.calls[1].1, "/api/runtime/query");
        call(&mut server, 22, "nx_play_measure", json!({}));
        assert_eq!(server.client.calls[2].1, "/api/runtime/measure");
        call(&mut server, 23, "nx_play_tick", json!({"ticks": 1}));
        assert_eq!(server.client.calls[3].1, "/api/runtime/control");
        assert_eq!(
            server.client.calls[3].2,
            Some(json!({"action": "step", "ticks": 1}))
        );
        call(&mut server, 24, "nx_pick", json!({"x": 0.5, "y": 0.5}));
        assert_eq!(server.client.calls[4].1, "/api/pick");
        assert_eq!(
            server.client.calls[4].2,
            Some(json!({"x": 0.5, "y": 0.5}))
        );
    }

    #[test]
    fn stdio_loop_writes_one_json_line_per_request_and_survives_parse_errors() {
        let server = McpServer::new(FakeStudio::new(vec![json_response(200, json!({"revision": 0}))]));
        let mut server = server;
        let input = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\nnot json\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"nx_get_scene\",\"arguments\":{}}}\n";
        let mut output = Vec::new();
        run_stdio(&mut server, &input[..], &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("\"result\":{}"));
        assert!(lines[1].contains("-32700"));
        assert!(lines[2].contains("\"revision\":0"));
    }
}
