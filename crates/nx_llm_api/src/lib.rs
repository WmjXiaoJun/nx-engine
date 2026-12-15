//! Unified LLM provider API.
//!
//! Every access channel (built-in local runtime, local inference servers, remote
//! APIs, self-hosted gateways) is expected to implement the same vocabulary:
//! chat messages, tools, structured output, reasoning/thinking content,
//! streaming events, usage, cancellation and normalized errors.
//!
//! The API deliberately keeps streaming streams local (`!Send`) so the same
//! trait can be used from browser/WASM and native hosts.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use async_trait::async_trait;
use futures_core::Stream;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};

/// A local (non-`Send`) stream of normalized provider events.
pub type ChatStream = std::pin::Pin<Box<dyn Stream<Item = Result<StreamEvent, LlmError>>>>;

/// Conversation role. Kept aligned with the wire vocabulary used by most
/// providers so adapters stay simple.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

/// A piece of message content.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ContentPart {
    Text { text: String },
    ImageUrl {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
}

impl ContentPart {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }
}

/// A model-produced call to a tool/function. `arguments` is the raw JSON text
/// produced by the model; callers must validate it before use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// A message in a chat request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub role: Role,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub content: Vec<ContentPart>,
    /// Set on `Tool` messages: the id of the tool call this message answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// Set on `Assistant` messages that requested tools.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
}

impl Message {
    pub fn system(text: impl Into<String>) -> Self {
        Self::text(Role::System, text)
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self::text(Role::User, text)
    }

    pub fn assistant(text: impl Into<String>) -> Self {
        Self::text(Role::Assistant, text)
    }

    pub fn tool(tool_call_id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            role: Role::Tool,
            name: None,
            content: vec![ContentPart::text(text)],
            tool_call_id: Some(tool_call_id.into()),
            tool_calls: Vec::new(),
        }
    }

    fn text(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            name: None,
            content: vec![ContentPart::text(text)],
            tool_call_id: None,
            tool_calls: Vec::new(),
        }
    }

    /// Concatenates all text parts. Useful for simple callers and tests.
    pub fn text_content(&self) -> String {
        let mut out = String::new();
        for part in &self.content {
            if let ContentPart::Text { text } = part {
                out.push_str(text);
            }
        }
        out
    }
}

/// JSON Schema based tool definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolSpec {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub parameters: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolChoice {
    Auto,
    None,
    Required,
    Tool(String),
}

/// Requested structured output.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ResponseFormat {
    Text,
    JsonObject,
    JsonSchema {
        name: String,
        schema: serde_json::Value,
        #[serde(default)]
        strict: Option<bool>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    Low,
    Medium,
    High,
}

impl ReasoningEffort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// Provider-independent reasoning controls. Providers that do not expose these
/// knobs must reject the request rather than silently ignoring them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReasoningConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<ReasoningEffort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sampling {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_k: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stop: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence_penalty: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency_penalty: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<Message>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_choice: Option<ToolChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_format: Option<ResponseFormat>,
    #[serde(default)]
    pub sampling: Sampling,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<ReasoningConfig>,
    /// Opaque caller metadata for tracing/audit; adapters must not forward it
    /// to providers unless explicitly documented.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Usage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    Stop,
    Length,
    ToolCalls,
    ContentFilter,
    Other(String),
}

/// Normalized streaming events.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum StreamEvent {
    TextDelta { text: String },
    /// Reasoning / thinking content, kept separate from the final answer.
    ReasoningDelta { text: String },
    /// Incremental tool-call argument fragments (OpenAI-style streaming).
    ToolCallDelta {
        index: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        arguments_delta: String,
    },
    /// Emitted when an adapter can finalize a complete tool call.
    ToolCallDone { index: u32, call: ToolCall },
    Usage(Usage),
    Finish { reason: FinishReason },
}

/// Normalized error codes. Provider-native payloads are preserved in `raw`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Auth,
    Quota,
    RateLimit,
    ContextLength,
    ContentFilter,
    InvalidRequest,
    UnsupportedCapability,
    ProviderUnavailable,
    Timeout,
    Cancelled,
    StreamInterrupted,
    ToolParse,
    SchemaValidation,
    NotFound,
    Other,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LlmError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default)]
    pub retryable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<serde_json::Value>,
}

impl LlmError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retryable: false,
            retry_after_ms: None,
            provider: None,
            status: None,
            raw: None,
        }
    }

    pub fn with_provider(mut self, provider: impl Into<String>) -> Self {
        self.provider = Some(provider.into());
        self
    }

    pub fn with_status(mut self, status: u16) -> Self {
        self.status = Some(status);
        self
    }

    pub fn with_retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    pub fn with_retry_after_ms(mut self, ms: Option<u64>) -> Self {
        self.retry_after_ms = ms;
        self
    }

    pub fn with_raw(mut self, raw: serde_json::Value) -> Self {
        self.raw = Some(raw);
        self
    }

    pub fn unsupported(capability: &str) -> Self {
        Self::new(
            ErrorCode::UnsupportedCapability,
            format!("provider does not support capability: {capability}"),
        )
    }
}

impl fmt::Display for LlmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)?;
        if let Some(provider) = &self.provider {
            write!(f, " (provider: {provider})")?;
        }
        if let Some(status) = self.status {
            write!(f, " [status {status}]")?;
        }
        Ok(())
    }
}

impl std::error::Error for LlmError {}

// --- Capabilities ---------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolSupport {
    #[default]
    None,
    /// Native function/tool calling in the provider protocol.
    Native,
    /// Provider can only be driven via prompted JSON + local validation.
    PromptedFallback,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructuredSupport {
    #[default]
    None,
    JsonSchema,
    JsonObject,
    /// Local grammar-constrained decoding.
    Grammar,
    PromptedFallback,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningSupport {
    #[default]
    None,
    /// Provider streams thinking content as a distinct field.
    ExposedThinking,
    /// Provider only returns a summary of the reasoning.
    Summary,
    /// Provider accepts a reasoning effort/budget setting.
    Budget,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pricing {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_per_million: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_per_million: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_per_million: Option<f64>,
    #[serde(default = "default_currency")]
    pub currency: String,
}

impl Default for Pricing {
    fn default() -> Self {
        Self {
            input_per_million: None,
            output_per_million: None,
            cached_input_per_million: None,
            currency: default_currency(),
        }
    }
}

fn default_currency() -> String {
    "USD".to_string()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelCapabilities {
    #[serde(default)]
    pub context_window: Option<u32>,
    #[serde(default)]
    pub max_output_tokens: Option<u32>,
    #[serde(default)]
    pub streaming: bool,
    #[serde(default)]
    pub tools: ToolSupport,
    #[serde(default)]
    pub structured_output: StructuredSupport,
    #[serde(default)]
    pub reasoning: ReasoningSupport,
    #[serde(default)]
    pub vision: bool,
    #[serde(default)]
    pub audio_in: bool,
    #[serde(default)]
    pub audio_out: bool,
    #[serde(default)]
    pub embeddings: Option<u32>,
    #[serde(default)]
    pub rerank: bool,
    #[serde(default)]
    pub logprobs: bool,
    #[serde(default)]
    pub seed: bool,
    #[serde(default)]
    pub prefix_cache: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelInfo {
    pub id: String,
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default)]
    pub capabilities: ModelCapabilities,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pricing: Option<Pricing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<serde_json::Value>,
}

/// Aggregated non-streaming result.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatResponse {
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub reasoning: String,
    #[serde(default)]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish_reason: Option<FinishReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

/// One provider access channel.
#[async_trait(?Send)]
pub trait ProviderAdapter {
    fn id(&self) -> &str;

    /// Starts a streaming chat request. Implementations must map provider
    /// errors into [`LlmError`] and must never silently drop requested
    /// capabilities they cannot honor.
    async fn chat_stream(&self, request: ChatRequest) -> Result<ChatStream, LlmError>;

    async fn list_models(&self) -> Result<Vec<ModelInfo>, LlmError> {
        Err(LlmError::unsupported("list_models"))
    }

    /// Returns declared/probed capabilities for a model.
    async fn probe(&self, model: &str) -> Result<ModelCapabilities, LlmError> {
        Err(LlmError::new(
            ErrorCode::UnsupportedCapability,
            format!("provider does not support capability probing for model: {model}"),
        ))
    }
}

#[derive(Default)]
struct PartialToolCall {
    id: String,
    name: String,
    arguments: String,
}

/// Collects a stream into a [`ChatResponse`], assembling streamed tool-call
/// argument fragments and keeping reasoning content separate from the answer.
pub async fn collect_chat(mut stream: ChatStream) -> Result<ChatResponse, LlmError> {
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut tool_calls: BTreeMap<u32, PartialToolCall> = BTreeMap::new();
    let mut finalized: BTreeSet<u32> = BTreeSet::new();
    let mut finish_reason = None;
    let mut usage = None;

    while let Some(item) = stream.next().await {
        match item? {
            StreamEvent::TextDelta { text } => content.push_str(&text),
            StreamEvent::ReasoningDelta { text } => reasoning.push_str(&text),
            StreamEvent::ToolCallDelta {
                index,
                id,
                name,
                arguments_delta,
            } => {
                // A finalized (ToolCallDone) call is immutable; late deltas are ignored.
                if finalized.contains(&index) {
                    continue;
                }
                let entry = tool_calls.entry(index).or_default();
                if let Some(id) = id {
                    entry.id = id;
                }
                if let Some(name) = name {
                    entry.name = name;
                }
                entry.arguments.push_str(&arguments_delta);
            }
            StreamEvent::ToolCallDone { index, call } => {
                if finalized.contains(&index) {
                    continue;
                }
                finalized.insert(index);
                tool_calls.insert(
                    index,
                    PartialToolCall {
                        id: call.id,
                        name: call.name,
                        arguments: call.arguments,
                    },
                );
            }
            StreamEvent::Usage(u) => usage = Some(u),
            StreamEvent::Finish { reason } => finish_reason = Some(reason),
        }
    }

    let tool_calls = tool_calls
        .into_iter()
        .map(|(index, call)| ToolCall {
            id: if call.id.is_empty() {
                format!("call_{index}")
            } else {
                call.id
            },
            name: call.name,
            arguments: call.arguments,
        })
        .collect();

    Ok(ChatResponse {
        content,
        reasoning,
        tool_calls,
        finish_reason,
        usage,
    })
}

/// Builds an assistant history message from the final answer text and tool
/// calls. Reasoning content is intentionally not included: providers such as
/// DeepSeek reject prior `reasoning_content` being sent back in history. The
/// caller is responsible for tool execution / validation.
pub fn assistant_message_from(response: &ChatResponse) -> Message {
    Message {
        role: Role::Assistant,
        name: None,
        content: if response.content.is_empty() {
            Vec::new()
        } else {
            vec![ContentPart::text(response.content.clone())]
        },
        tool_call_id: None,
        tool_calls: response.tool_calls.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::stream;

    fn stream_of(events: Vec<Result<StreamEvent, LlmError>>) -> ChatStream {
        Box::pin(stream::iter(events))
    }

    #[tokio::test]
    async fn collects_text_reasoning_tools_and_usage() {
        let events = vec![
            Ok(StreamEvent::ReasoningDelta { text: "think ".into() }),
            Ok(StreamEvent::TextDelta { text: "Hello".into() }),
            Ok(StreamEvent::ToolCallDelta {
                index: 0,
                id: Some("call_1".into()),
                name: Some("apply".into()),
                arguments_delta: "{\"a\":".into(),
            }),
            Ok(StreamEvent::ToolCallDelta {
                index: 0,
                id: None,
                name: None,
                arguments_delta: "1}".into(),
            }),
            Ok(StreamEvent::Usage(Usage {
                input_tokens: Some(10),
                output_tokens: Some(2),
                reasoning_tokens: Some(1),
                cached_input_tokens: None,
            })),
            Ok(StreamEvent::Finish { reason: FinishReason::ToolCalls }),
        ];
        let response = collect_chat(stream_of(events)).await.unwrap();
        assert_eq!(response.content, "Hello");
        assert_eq!(response.reasoning, "think ");
        assert_eq!(response.tool_calls.len(), 1);
        assert_eq!(response.tool_calls[0].id, "call_1");
        assert_eq!(response.tool_calls[0].name, "apply");
        assert_eq!(response.tool_calls[0].arguments, "{\"a\":1}");
        assert_eq!(response.finish_reason, Some(FinishReason::ToolCalls));
        assert_eq!(response.usage.unwrap().input_tokens, Some(10));
    }

    #[tokio::test]
    async fn propagates_stream_errors() {
        let events = vec![
            Ok(StreamEvent::TextDelta { text: "x".into() }),
            Err(LlmError::new(ErrorCode::StreamInterrupted, "boom")),
        ];
        let err = collect_chat(stream_of(events)).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::StreamInterrupted);
    }

    #[test]
    fn role_serialization_is_snake_case() {
        assert_eq!(serde_json::to_string(&Role::Tool).unwrap(), "\"tool\"");
        assert_eq!(serde_json::to_string(&Role::Assistant).unwrap(), "\"assistant\"");
    }

    #[test]
    fn message_constructors_build_text_content() {
        let m = Message::user("hello");
        assert_eq!(m.role, Role::User);
        assert_eq!(m.text_content(), "hello");
        let t = Message::tool("call_1", "{}");
        assert_eq!(t.tool_call_id.as_deref(), Some("call_1"));
    }
}
