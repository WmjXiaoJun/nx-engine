//! OpenAI-compatible chat-completions provider adapter.
//!
//! This one adapter covers the DeepSeek official API (the launch Tier-1
//! provider) and any other OpenAI-compatible endpoint (vLLM, Ollama, LM Studio,
//! many cloud aggregators). Provider-specific quirks are expressed through
//! [`OpenAiCompatConfig`]; unsupported requested capabilities produce an
//! explicit [`ErrorCode::UnsupportedCapability`] instead of being dropped.

use std::collections::VecDeque;
use std::pin::Pin;
use std::time::Duration;

use async_trait::async_trait;
use bytes::{Bytes, BytesMut};
use futures_util::stream::{self, StreamExt};
use futures_util::Stream;
use nx_llm_api::*;
use reqwest::header::{CONTENT_TYPE, RETRY_AFTER};
use serde_json::{json, Value};

/// How the API key is attached to requests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AuthStyle {
    #[default]
    Bearer,
    Header(String),
    None,
}

/// Configuration for one OpenAI-compatible endpoint.
#[derive(Clone, Debug)]
pub struct OpenAiCompatConfig {
    /// Provider identifier, e.g. `deepseek` or `openai-compatible`.
    pub id: String,
    /// Base URL, e.g. `https://api.deepseek.com` or `https://api.openai.com/v1`.
    pub base_url: String,
    /// Path appended to `base_url`, default `/chat/completions`.
    pub chat_path: String,
    pub api_key: Option<String>,
    pub auth: AuthStyle,
    pub extra_headers: Vec<(String, String)>,
    /// Whether the endpoint accepts `response_format: {type: json_schema, ...}`.
    pub supports_json_schema: bool,
    /// Whether the endpoint accepts the OpenAI `reasoning_effort` parameter.
    pub supports_reasoning_effort: bool,
    /// Whether the endpoint accepts `top_k` (not part of the OpenAI schema).
    pub supports_top_k: bool,
    /// Whether the endpoint accepts `seed`.
    pub supports_seed: bool,
    /// Send `stream_options: {"include_usage": true}` (OpenAI requires it to
    /// report usage on streams; many compatible endpoints do not understand it).
    pub include_usage_in_stream: bool,
    /// Request field used for the output token limit (`max_tokens` or
    /// `max_completion_tokens`).
    pub max_tokens_field: String,
    /// Overall request timeout (including streaming). `None` disables it.
    pub request_timeout_ms: Option<u64>,
    /// Connect timeout. `None` disables it.
    pub connect_timeout_ms: Option<u64>,
}

impl Default for OpenAiCompatConfig {
    fn default() -> Self {
        Self {
            id: "openai-compatible".to_string(),
            base_url: "https://api.openai.com/v1".to_string(),
            chat_path: "/chat/completions".to_string(),
            api_key: None,
            auth: AuthStyle::Bearer,
            extra_headers: Vec::new(),
            supports_json_schema: true,
            supports_reasoning_effort: true,
            supports_top_k: false,
            supports_seed: true,
            include_usage_in_stream: false,
            max_tokens_field: "max_tokens".to_string(),
            request_timeout_ms: Some(300_000),
            connect_timeout_ms: Some(15_000),
        }
    }
}

pub struct OpenAiCompatProvider {
    config: OpenAiCompatConfig,
    client: reqwest::Client,
}

impl OpenAiCompatProvider {
    pub fn new(config: OpenAiCompatConfig) -> Result<Self, LlmError> {
        let id = config.id.clone();
        let mut builder = reqwest::Client::builder();
        if let Some(ms) = config.request_timeout_ms {
            builder = builder.timeout(Duration::from_millis(ms));
        }
        if let Some(ms) = config.connect_timeout_ms {
            builder = builder.connect_timeout(Duration::from_millis(ms));
        }
        let client = builder.build().map_err(|e| {
            LlmError::new(
                ErrorCode::ProviderUnavailable,
                format!("failed to build HTTP client for provider '{id}': {e}"),
            )
            .with_provider(id.clone())
            .with_retryable(true)
        })?;
        Ok(Self { config, client })
    }

    /// OpenAI official endpoint.
    pub fn openai(api_key: impl Into<String>) -> Result<Self, LlmError> {
        Self::new(OpenAiCompatConfig {
            id: "openai".to_string(),
            base_url: "https://api.openai.com/v1".to_string(),
            api_key: Some(api_key.into()),
            ..Default::default()
        })
    }

    /// DeepSeek official endpoint (launch Tier-1 provider).
    ///
    /// DeepSeek's API is OpenAI-compatible but does not expose every OpenAI
    /// request knob (no `json_schema`, no `reasoning_effort`, model selection
    /// chooses thinking vs. non-thinking). Those requests are rejected
    /// explicitly by this adapter.
    pub fn deepseek(api_key: impl Into<String>) -> Result<Self, LlmError> {
        Self::new(OpenAiCompatConfig {
            id: "deepseek".to_string(),
            base_url: "https://api.deepseek.com".to_string(),
            api_key: Some(api_key.into()),
            supports_json_schema: false,
            supports_reasoning_effort: false,
            supports_top_k: false,
            supports_seed: false,
            ..Default::default()
        })
    }

    pub fn config(&self) -> &OpenAiCompatConfig {
        &self.config
    }

    pub fn chat_url(&self) -> String {
        format!(
            "{}/{}",
            self.config.base_url.trim_end_matches('/'),
            self.config.chat_path.trim_start_matches('/')
        )
    }

    fn apply_auth(&self, mut rb: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if let Some(key) = &self.config.api_key {
            match &self.config.auth {
                AuthStyle::Bearer => rb = rb.bearer_auth(key),
                AuthStyle::Header(name) => rb = rb.header(name, key),
                AuthStyle::None => {}
            }
        }
        for (name, value) in &self.config.extra_headers {
            rb = rb.header(name, value);
        }
        rb
    }

    fn cap_error(&self, capability: &str) -> LlmError {
        LlmError::unsupported(capability).with_provider(self.config.id.clone())
    }

    fn transport_error(&self, e: reqwest::Error) -> LlmError {
        let (code, retryable) = if e.is_timeout() {
            (ErrorCode::Timeout, true)
        } else if e.is_decode() {
            (ErrorCode::StreamInterrupted, false)
        } else {
            (ErrorCode::ProviderUnavailable, true)
        };
        LlmError::new(code, format!("HTTP transport error: {e}"))
            .with_provider(self.config.id.clone())
            .with_retryable(retryable)
    }

    /// Builds the OpenAI-compatible chat-completions request body.
    ///
    /// Public so tests and the provider conformance suite can assert the
    /// exact wire mapping without a network.
    pub fn build_chat_request_body(&self, request: &ChatRequest) -> Result<Value, LlmError> {
        let mut body = serde_json::Map::new();
        body.insert("model".into(), json!(request.model));
        body.insert(
            "messages".into(),
            Value::Array(request.messages.iter().map(message_to_json).collect()),
        );
        body.insert("stream".into(), json!(true));
        if self.config.include_usage_in_stream {
            body.insert("stream_options".into(), json!({"include_usage": true}));
        }

        if !request.tools.is_empty() {
            let tools: Vec<Value> = request
                .tools
                .iter()
                .map(|tool| {
                    let mut function = serde_json::Map::new();
                    function.insert("name".into(), json!(tool.name));
                    if !tool.description.is_empty() {
                        function.insert("description".into(), json!(tool.description));
                    }
                    function.insert("parameters".into(), tool.parameters.clone());
                    json!({"type": "function", "function": Value::Object(function)})
                })
                .collect();
            body.insert("tools".into(), Value::Array(tools));
        }

        if let Some(choice) = &request.tool_choice {
            body.insert(
                "tool_choice".into(),
                match choice {
                    ToolChoice::Auto => json!("auto"),
                    ToolChoice::None => json!("none"),
                    ToolChoice::Required => json!("required"),
                    ToolChoice::Tool(name) => json!({"type": "function", "function": {"name": name}}),
                },
            );
        }

        if let Some(format) = &request.response_format {
            match format {
                ResponseFormat::Text => {}
                ResponseFormat::JsonObject => {
                    body.insert("response_format".into(), json!({"type": "json_object"}));
                }
                ResponseFormat::JsonSchema { name, schema, strict } => {
                    if !self.config.supports_json_schema {
                        return Err(self.cap_error("response_format=json_schema"));
                    }
                    body.insert(
                        "response_format".into(),
                        json!({
                            "type": "json_schema",
                            "json_schema": {
                                "name": name,
                                "schema": schema,
                                "strict": strict.unwrap_or(true),
                            },
                        }),
                    );
                }
            }
        }

        let sampling = &request.sampling;
        if let Some(temperature) = sampling.temperature {
            body.insert("temperature".into(), json!(temperature));
        }
        if let Some(top_p) = sampling.top_p {
            body.insert("top_p".into(), json!(top_p));
        }
        if let Some(top_k) = sampling.top_k {
            if !self.config.supports_top_k {
                return Err(self.cap_error("top_k"));
            }
            body.insert("top_k".into(), json!(top_k));
        }
        if let Some(max_tokens) = sampling.max_tokens {
            body.insert(self.config.max_tokens_field.clone(), json!(max_tokens));
        }
        if !sampling.stop.is_empty() {
            body.insert("stop".into(), json!(sampling.stop));
        }
        if let Some(seed) = sampling.seed {
            if !self.config.supports_seed {
                return Err(self.cap_error("seed"));
            }
            body.insert("seed".into(), json!(seed));
        }
        if let Some(penalty) = sampling.presence_penalty {
            body.insert("presence_penalty".into(), json!(penalty));
        }
        if let Some(penalty) = sampling.frequency_penalty {
            body.insert("frequency_penalty".into(), json!(penalty));
        }

        if let Some(reasoning) = &request.reasoning {
            if let Some(effort) = reasoning.effort {
                if !self.config.supports_reasoning_effort {
                    return Err(self.cap_error("reasoning.effort"));
                }
                body.insert("reasoning_effort".into(), json!(effort.as_str()));
            }
            if reasoning.max_tokens.is_some() {
                return Err(self.cap_error("reasoning.max_tokens"));
            }
        }

        Ok(Value::Object(body))
    }
}

fn content_to_json(content: &[ContentPart], role: Role, has_tool_calls: bool) -> Value {
    if content.is_empty() {
        return if has_tool_calls && role == Role::Assistant {
            Value::Null
        } else {
            json!("")
        };
    }
    if content.len() == 1 {
        if let ContentPart::Text { text } = &content[0] {
            return json!(text);
        }
    }
    if role == Role::Tool {
        // Tool results are plain strings in the OpenAI schema.
        let mut text = String::new();
        for part in content {
            if let ContentPart::Text { text: t } = part {
                text.push_str(t);
            }
        }
        return json!(text);
    }
    let parts: Vec<Value> = content
        .iter()
        .map(|part| match part {
            ContentPart::Text { text } => json!({"type": "text", "text": text}),
            ContentPart::ImageUrl { url, detail } => {
                let mut image = serde_json::Map::new();
                image.insert("url".into(), json!(url));
                if let Some(detail) = detail {
                    image.insert("detail".into(), json!(detail));
                }
                json!({"type": "image_url", "image_url": Value::Object(image)})
            }
        })
        .collect();
    Value::Array(parts)
}

fn message_to_json(message: &Message) -> Value {
    let mut object = serde_json::Map::new();
    let role = match message.role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
    };
    object.insert("role".into(), json!(role));
    if let Some(name) = &message.name {
        object.insert("name".into(), json!(name));
    }
    object.insert(
        "content".into(),
        content_to_json(&message.content, message.role, !message.tool_calls.is_empty()),
    );
    if let Some(tool_call_id) = &message.tool_call_id {
        object.insert("tool_call_id".into(), json!(tool_call_id));
    }
    if !message.tool_calls.is_empty() {
        let calls: Vec<Value> = message
            .tool_calls
            .iter()
            .map(|call| {
                json!({
                    "id": call.id,
                    "type": "function",
                    "function": {"name": call.name, "arguments": call.arguments},
                })
            })
            .collect();
        object.insert("tool_calls".into(), Value::Array(calls));
    }
    Value::Object(object)
}

/// Maps an HTTP error response into the normalized error vocabulary.
pub fn map_http_error(
    status: u16,
    body: &str,
    retry_after_ms: Option<u64>,
    provider: &str,
) -> LlmError {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let message = parsed
        .as_ref()
        .and_then(|value| value.pointer("/error/message"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            let trimmed = body.trim();
            if trimmed.is_empty() {
                format!("HTTP {status}")
            } else {
                trimmed.chars().take(500).collect()
            }
        });
    let lower = message.to_lowercase();
    let code = match status {
        401 | 403 => ErrorCode::Auth,
        402 => ErrorCode::Quota,
        404 => ErrorCode::NotFound,
        408 => ErrorCode::Timeout,
        413 => ErrorCode::ContextLength,
        429 => {
            if lower.contains("insufficient_quota") || lower.contains("balance") {
                ErrorCode::Quota
            } else {
                ErrorCode::RateLimit
            }
        }
        400 => {
            if lower.contains("context")
                && (lower.contains("length") || lower.contains("maximum") || lower.contains("token"))
            {
                ErrorCode::ContextLength
            } else if lower.contains("content") && lower.contains("filter") {
                ErrorCode::ContentFilter
            } else {
                ErrorCode::InvalidRequest
            }
        }
        500..=599 => ErrorCode::ProviderUnavailable,
        _ => ErrorCode::Other,
    };
    let retryable = matches!(status, 408 | 409 | 425 | 429 | 500 | 502 | 503 | 504);
    let mut error = LlmError::new(code, message)
        .with_provider(provider)
        .with_status(status)
        .with_retryable(retryable)
        .with_retry_after_ms(retry_after_ms);
    if let Some(raw) = parsed {
        error = error.with_raw(raw);
    }
    error
}

struct SseStreamState {
    inner: Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>>>>,
    buf: BytesMut,
    pending: VecDeque<Result<StreamEvent, LlmError>>,
    done: bool,
    finish_seen: bool,
    finished: bool,
    provider: String,
}

impl SseStreamState {
    fn new(inner: Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>>>>, provider: String) -> Self {
        Self {
            inner,
            buf: BytesMut::new(),
            pending: VecDeque::new(),
            done: false,
            finish_seen: false,
            finished: false,
            provider,
        }
    }

    fn stream_error(&self, message: impl Into<String>, retryable: bool) -> LlmError {
        LlmError::new(ErrorCode::StreamInterrupted, message)
            .with_provider(self.provider.clone())
            .with_retryable(retryable)
    }

    fn process_line(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() || line.starts_with(':') {
            return;
        }
        let Some(data) = line.strip_prefix("data:") else {
            return;
        };
        let data = data.trim();
        if data.is_empty() {
            return;
        }
        if data == "[DONE]" {
            self.done = true;
            return;
        }
        match serde_json::from_str::<Value>(data) {
            Ok(value) => self.process_chunk(&value),
            Err(e) => {
                self.pending.push_back(Err(self
                    .stream_error(format!("invalid SSE JSON payload: {e}"), false)
                    .with_raw(json!({"data": data}))));
                self.done = true;
            }
        }
    }

    fn process_chunk(&mut self, value: &Value) {
        if let Some(error) = value.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("provider reported a stream error")
                .to_string();
            let code = match error.get("code").and_then(Value::as_str) {
                Some("rate_limit_exceeded") => ErrorCode::RateLimit,
                Some("context_length_exceeded") => ErrorCode::ContextLength,
                Some("insufficient_quota") => ErrorCode::Quota,
                Some("invalid_api_key") => ErrorCode::Auth,
                _ => ErrorCode::ProviderUnavailable,
            };
            let retryable = matches!(code, ErrorCode::RateLimit | ErrorCode::ProviderUnavailable);
            self.pending.push_back(Err(LlmError::new(code, message)
                .with_provider(self.provider.clone())
                .with_retryable(retryable)
                .with_raw(value.clone())));
            self.done = true;
            return;
        }

        if let Some(usage) = value.get("usage").and_then(Value::as_object) {
            let input = usage
                .get("prompt_tokens")
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            let output = usage
                .get("completion_tokens")
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            let reasoning = usage
                .get("completion_tokens_details")
                .and_then(|details| details.get("reasoning_tokens"))
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            let cached = usage
                .get("prompt_tokens_details")
                .and_then(|details| details.get("cached_tokens"))
                .and_then(Value::as_u64)
                // DeepSeek reports cache hits at the top level of `usage`.
                .or_else(|| usage.get("prompt_cache_hit_tokens").and_then(Value::as_u64))
                .map(|v| v as u32);
            if input.is_some() || output.is_some() {
                self.pending.push_back(Ok(StreamEvent::Usage(Usage {
                    input_tokens: input,
                    output_tokens: output,
                    reasoning_tokens: reasoning,
                    cached_input_tokens: cached,
                })));
            }
        }

        let Some(choice) = value.get("choices").and_then(|choices| choices.get(0)) else {
            return;
        };
        if let Some(delta) = choice.get("delta") {
            if let Some(text) = delta.get("content").and_then(Value::as_str) {
                if !text.is_empty() {
                    self.pending
                        .push_back(Ok(StreamEvent::TextDelta { text: text.to_string() }));
                }
            }
            // DeepSeek uses `reasoning_content`; some compatible providers use `reasoning`.
            let reasoning = delta
                .get("reasoning_content")
                .and_then(Value::as_str)
                .or_else(|| delta.get("reasoning").and_then(Value::as_str));
            if let Some(text) = reasoning {
                if !text.is_empty() {
                    self.pending
                        .push_back(Ok(StreamEvent::ReasoningDelta { text: text.to_string() }));
                }
            }
            if let Some(tool_calls) = delta.get("tool_calls").and_then(Value::as_array) {
                for (position, tool_call) in tool_calls.iter().enumerate() {
                    let index = tool_call
                        .get("index")
                        .and_then(Value::as_u64)
                        .map(|v| v as u32)
                        .unwrap_or(position as u32);
                    let id = tool_call
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let function = tool_call.get("function");
                    let name = function
                        .and_then(|f| f.get("name"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let arguments_delta = function
                        .and_then(|f| f.get("arguments"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    self.pending.push_back(Ok(StreamEvent::ToolCallDelta {
                        index,
                        id,
                        name,
                        arguments_delta,
                    }));
                }
            }
        }
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            let reason = match reason {
                "stop" => FinishReason::Stop,
                "length" => FinishReason::Length,
                "tool_calls" => FinishReason::ToolCalls,
                "content_filter" => FinishReason::ContentFilter,
                other => FinishReason::Other(other.to_string()),
            };
            self.finish_seen = true;
            self.pending.push_back(Ok(StreamEvent::Finish { reason }));
        }
    }
}

#[async_trait(?Send)]
impl ProviderAdapter for OpenAiCompatProvider {
    fn id(&self) -> &str {
        &self.config.id
    }

    async fn chat_stream(&self, request: ChatRequest) -> Result<ChatStream, LlmError> {
        let body = self.build_chat_request_body(&request)?;
        let url = self.chat_url();
        let builder = self
            .client
            .post(&url)
            .header(CONTENT_TYPE, "application/json")
            .json(&body);
        let response = self
            .apply_auth(builder)
            .send()
            .await
            .map_err(|e| self.transport_error(e))?;

        let status = response.status();
        if !status.is_success() {
            let retry_after_ms = response
                .headers()
                .get(RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.trim().parse::<u64>().ok())
                .map(|seconds| seconds.saturating_mul(1000));
            let text = response.text().await.unwrap_or_default();
            return Err(map_http_error(
                status.as_u16(),
                &text,
                retry_after_ms,
                &self.config.id,
            ));
        }

        let inner: Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>>>> =
            Box::pin(response.bytes_stream());
        let state = SseStreamState::new(inner, self.config.id.clone());
        let stream = stream::unfold(state, |mut state| async move {
            loop {
                if let Some(item) = state.pending.pop_front() {
                    return Some((item, state));
                }
                if state.finished {
                    return None;
                }
                if state.done {
                    state.finished = true;
                    continue;
                }
                match state.inner.next().await {
                    Some(Ok(chunk)) => {
                        state.buf.extend_from_slice(&chunk);
                        loop {
                            let Some(position) =
                                state.buf.iter().position(|byte| *byte == b'\n')
                            else {
                                break;
                            };
                            let mut line = state.buf.split_to(position + 1);
                            line.truncate(position);
                            let line = String::from_utf8_lossy(&line)
                                .trim_end_matches('\r')
                                .to_string();
                            state.process_line(&line);
                            if state.done {
                                break;
                            }
                        }
                        if state.done {
                            state.buf.clear();
                        }
                    }
                    Some(Err(e)) => {
                        if !(state.finish_seen || state.done) {
                            let error = state.stream_error(format!("stream error: {e}"), true);
                            state.pending.push_back(Err(error));
                        }
                        state.finished = true;
                    }
                    None => {
                        if !state.buf.is_empty() {
                            let rest = std::mem::take(&mut state.buf);
                            let line = String::from_utf8_lossy(&rest)
                                .trim_end_matches('\r')
                                .to_string();
                            state.process_line(&line);
                        }
                        if !(state.finish_seen || state.done) {
                            let error = state
                                .stream_error("stream ended before completion", true);
                            state.pending.push_back(Err(error));
                        }
                        state.finished = true;
                    }
                }
            }
        });
        Ok(Box::pin(stream))
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, LlmError> {
        let url = format!("{}/models", self.config.base_url.trim_end_matches('/'));
        let response = self
            .apply_auth(self.client.get(&url))
            .send()
            .await
            .map_err(|e| self.transport_error(e))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(map_http_error(status.as_u16(), &text, None, &self.config.id));
        }
        let value: Value = serde_json::from_str(&text).map_err(|e| {
            LlmError::new(ErrorCode::Other, format!("invalid /models response: {e}"))
                .with_provider(self.config.id.clone())
        })?;
        let models = value
            .get("data")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let id = item.get("id")?.as_str()?.to_string();
                        Some(ModelInfo {
                            id,
                            provider: self.config.id.clone(),
                            display_name: None,
                            capabilities: ModelCapabilities {
                                streaming: true,
                                ..Default::default()
                            },
                            pricing: None,
                            raw: Some(item.clone()),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(models)
    }
}
