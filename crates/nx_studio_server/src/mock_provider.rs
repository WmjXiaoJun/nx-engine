//! Deterministic offline mock provider for the Studio server.
//!
//! Used when `DEEPSEEK_API_KEY` is unset/empty. It implements the same
//! `nx_llm_api::ProviderAdapter` trait as the real DeepSeek adapter and streams
//! a single `apply` tool call whose arguments are the canonical
//! `examples/nx/warm_light_batch.json` batch, with `expected_revision` patched
//! to the revision of the scene snapshot the planner handed in (the embedded
//! fixture says `0`). The batch is compiled in with `include_str!`, so the
//! mock path is fully offline and independent of the working directory.
//!
//! The streamed events mirror an OpenAI-style stream: reasoning delta, text
//! delta, several `ToolCallDelta` argument fragments, then `Finish(ToolCalls)`.

use std::cell::RefCell;
use std::collections::VecDeque;

use async_trait::async_trait;
use futures_util::stream;
use nx_llm_api::{
    ChatRequest, ChatStream, ErrorCode, FinishReason, LlmError, Message, ProviderAdapter, Role,
    StreamEvent,
};
use serde_json::Value;

use crate::prompt::APPLY_TOOL_NAME;

/// The command batch the mock model "plans" (compiled in from the example).
pub const MOCK_BATCH_JSON: &str = include_str!("../../../examples/nx/warm_light_batch.json");

/// Model id reported for the mock path.
pub const MOCK_MODEL_ID: &str = "nx-studio-mock";

/// Tool-call id streamed by the mock provider.
pub const MOCK_TOOL_CALL_ID: &str = "call_mock_1";

/// Offline streaming [`ProviderAdapter`] for Studio's mock path.
pub struct MockProvider {
    id: String,
    revision: u64,
    script: RefCell<VecDeque<MockBehavior>>,
}

/// One scripted mock reply (tests). The default always answers with the warm batch.
#[derive(Clone, Debug)]
pub enum MockBehavior {
    /// Stream a tool call to `apply` with the given raw arguments JSON.
    Apply { arguments: String },
    /// Stream only text (no tool call); exercises the "missing apply call" retry path.
    TextOnly { text: String },
    /// Stream an `apply` tool call with invalid JSON arguments; exercises the parse-error retry path.
    MalformedApply { arguments: String },
}

impl MockProvider {
    /// Default mock for a scene snapshot at `revision`: streams the warm-light batch.
    pub fn for_revision(revision: u64) -> Self {
        Self {
            id: "mock".to_string(),
            revision,
            script: RefCell::new(VecDeque::new()),
        }
    }

    /// Test-only: answers with the given behaviors in order, then falls back to the default.
    pub fn scripted(revision: u64, behaviors: Vec<MockBehavior>) -> Self {
        Self {
            id: "mock".to_string(),
            revision,
            script: RefCell::new(behaviors.into()),
        }
    }

    fn next_behavior(&self, request: &ChatRequest) -> MockBehavior {
        if let Some(behavior) = self.script.borrow_mut().pop_front() {
            return behavior;
        }
        let mut arguments = MOCK_BATCH_JSON.trim().to_string();
        let revision = revision_conflict_feedback(&request.messages).unwrap_or(self.revision);
        if let Ok(mut batch) = serde_json::from_str::<Value>(&arguments) {
            batch["expected_revision"] = serde_json::json!(revision);
            batch["dry_run"] = serde_json::json!(false);
            if let Ok(patched) = serde_json::to_string(&batch) {
                arguments = patched;
            }
        }
        MockBehavior::Apply { arguments }
    }
}

#[async_trait(?Send)]
impl ProviderAdapter for MockProvider {
    fn id(&self) -> &str {
        &self.id
    }

    async fn chat_stream(&self, request: ChatRequest) -> Result<ChatStream, LlmError> {
        if !request.tools.iter().any(|tool| tool.name == APPLY_TOOL_NAME) {
            return Err(LlmError::new(
                ErrorCode::InvalidRequest,
                "mock provider expects the `apply` tool in request.tools",
            )
            .with_provider(self.id.clone()));
        }
        let behavior = self.next_behavior(&request);
        Ok(Box::pin(stream::iter(mock_events(&behavior))))
    }
}

/// Reads the latest tool result; returns `current_revision` only when it is a
/// structured `C_REVISION` conflict, so the default mock can repair the batch.
fn revision_conflict_feedback(messages: &[Message]) -> Option<u64> {
    let last_tool = messages.iter().rev().find(|message| message.role == Role::Tool)?;
    let payload: Value = serde_json::from_str(&last_tool.text_content()).ok()?;
    if payload.get("error")?.get("code")?.as_str()? != nx_commands::code::REVISION {
        return None;
    }
    payload.get("current_revision")?.as_u64()
}

fn mock_events(behavior: &MockBehavior) -> Vec<Result<StreamEvent, LlmError>> {
    use StreamEvent::*;
    let mut events = Vec::new();
    match behavior {
        MockBehavior::Apply { arguments } => {
            events.push(Ok(ReasoningDelta {
                text: "Mock 计划：使用内置 warm_light 演示批（set_light sun、set_material ground、\
                    rename hero_cube），以当前 revision 作为 expected_revision 一次性提交。"
                    .to_string(),
            }));
            events.push(Ok(TextDelta {
                text: "我将提交一个原子暖光命令批：把主光调暖、地面调暖，并把主角重命名为 \
                    \"Ember Cube\"。请核对 diff 与画面后决定是否接受。"
                    .to_string(),
            }));
            push_tool_call(&mut events, arguments);
            events.push(Ok(Finish {
                reason: FinishReason::ToolCalls,
            }));
        }
        MockBehavior::MalformedApply { arguments } => {
            events.push(Ok(TextDelta {
                text: "Applying the batch.".to_string(),
            }));
            push_tool_call(&mut events, arguments);
            events.push(Ok(Finish {
                reason: FinishReason::ToolCalls,
            }));
        }
        MockBehavior::TextOnly { text } => {
            events.push(Ok(TextDelta { text: text.clone() }));
            events.push(Ok(Finish {
                reason: FinishReason::Stop,
            }));
        }
    }
    events
}

fn push_tool_call(events: &mut Vec<Result<StreamEvent, LlmError>>, arguments: &str) {
    let chunks = split_chunks(arguments, 3);
    for (index, chunk) in chunks.into_iter().enumerate() {
        events.push(Ok(StreamEvent::ToolCallDelta {
            index: 0,
            id: (index == 0).then(|| MOCK_TOOL_CALL_ID.to_string()),
            name: (index == 0).then(|| APPLY_TOOL_NAME.to_string()),
            arguments_delta: chunk,
        }));
    }
}

/// Splits `text` into at most `parts` char-boundary chunks.
fn split_chunks(text: &str, parts: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return vec![String::new()];
    }
    let chunk_len = chars.len().div_ceil(parts.max(1));
    chars
        .chunks(chunk_len)
        .map(|chunk| chunk.iter().collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::apply_tool_spec;
    use futures_util::StreamExt;
    use nx_commands::CommandBatch;
    use nx_llm_api::{collect_chat, ToolChoice};

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("current_thread runtime")
    }

    fn request(tools: Vec<nx_llm_api::ToolSpec>) -> ChatRequest {
        ChatRequest {
            model: MOCK_MODEL_ID.to_string(),
            messages: vec![Message::user("make the scene warm")],
            tools,
            tool_choice: Some(ToolChoice::Auto),
            ..Default::default()
        }
    }

    #[test]
    fn default_mock_streams_a_valid_apply_call_at_the_snapshot_revision() {
        let provider = MockProvider::for_revision(0);
        let runtime = runtime();
        let events = runtime.block_on(async {
            let stream = provider
                .chat_stream(request(vec![apply_tool_spec()]))
                .await
                .expect("mock stream starts");
            stream.collect::<Vec<_>>().await
        });
        let delta_count = events
            .iter()
            .filter(|event| matches!(event, Ok(StreamEvent::ToolCallDelta { .. })))
            .count();
        assert!(delta_count >= 2, "arguments should stream as several fragments, got {delta_count}");
        let response = runtime
            .block_on(collect_chat(Box::pin(stream::iter(events))))
            .expect("collect mock stream");
        assert_eq!(response.tool_calls.len(), 1);
        let call = &response.tool_calls[0];
        assert_eq!(call.name, "apply");
        assert_eq!(call.id, MOCK_TOOL_CALL_ID);
        assert_eq!(response.finish_reason, Some(FinishReason::ToolCalls));
        assert!(!response.content.is_empty());
        assert!(!response.reasoning.is_empty());

        let batch = CommandBatch::parse(&call.arguments).expect("mock arguments are a valid batch");
        assert_eq!(batch, CommandBatch::parse(MOCK_BATCH_JSON).expect("example batch"));
        assert_eq!(batch.expected_revision, Some(0));
        assert!(!batch.dry_run);
        assert_eq!(batch.ops.len(), 3);
    }

    #[test]
    fn mock_patches_expected_revision_to_the_current_snapshot() {
        let provider = MockProvider::for_revision(7);
        let runtime = runtime();
        let response = runtime.block_on(async {
            let stream = provider
                .chat_stream(request(vec![apply_tool_spec()]))
                .await
                .expect("stream");
            collect_chat(stream).await.expect("collect")
        });
        let batch = CommandBatch::parse(&response.tool_calls[0].arguments).expect("valid batch");
        assert_eq!(batch.expected_revision, Some(7));
        assert_eq!(batch.ops.len(), 3);
        assert!(!batch.dry_run);
    }

    #[test]
    fn adaptive_mock_repairs_expected_revision_from_conflict_feedback() {
        let provider = MockProvider::for_revision(0);
        let runtime = runtime();
        let messages = vec![
            Message::user("make the scene warm"),
            Message::tool(
                MOCK_TOOL_CALL_ID,
                r#"{"ok":false,"tool":"apply","error":{"code":"C_REVISION","message":"expected revision 0, but the scene is at revision 5"},"current_revision":5}"#,
            ),
        ];
        let request = ChatRequest {
            model: MOCK_MODEL_ID.to_string(),
            messages,
            tools: vec![apply_tool_spec()],
            tool_choice: Some(ToolChoice::Auto),
            ..Default::default()
        };
        let response = runtime.block_on(async {
            let stream = provider.chat_stream(request).await.expect("stream");
            collect_chat(stream).await.expect("collect")
        });
        let batch = CommandBatch::parse(&response.tool_calls[0].arguments).expect("repaired batch parses");
        assert_eq!(batch.expected_revision, Some(5));
        assert_eq!(batch.ops.len(), 3);
    }

    #[test]
    fn mock_rejects_a_request_without_the_apply_tool() {
        let provider = MockProvider::for_revision(0);
        let runtime = runtime();
        let error = runtime
            .block_on(async { provider.chat_stream(request(Vec::new())).await.map(|_| ()) })
            .expect_err("mock must reject a request that does not advertise `apply`");
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert_eq!(error.provider.as_deref(), Some("mock"));
    }

    #[test]
    fn scripted_mock_emits_behaviors_in_order_then_falls_back() {
        let provider = MockProvider::scripted(
            3,
            vec![
                MockBehavior::TextOnly {
                    text: "no call".to_string(),
                },
                MockBehavior::MalformedApply {
                    arguments: "{".to_string(),
                },
            ],
        );
        let runtime = runtime();
        let collect = |messages: Vec<Message>| {
            let provider = &provider;
            let request = ChatRequest {
                model: MOCK_MODEL_ID.to_string(),
                messages,
                tools: vec![apply_tool_spec()],
                tool_choice: Some(ToolChoice::Auto),
                ..Default::default()
            };
            runtime.block_on(async {
                let stream = provider.chat_stream(request).await.expect("stream");
                collect_chat(stream).await.expect("collect")
            })
        };

        let first = collect(vec![Message::user("hi")]);
        assert!(first.tool_calls.is_empty());
        assert_eq!(first.content, "no call");

        let second = collect(vec![Message::user("hi")]);
        assert_eq!(second.tool_calls.len(), 1);
        assert_eq!(second.tool_calls[0].arguments, "{");

        let third = collect(vec![Message::user("hi")]);
        let batch = CommandBatch::parse(&third.tool_calls[0].arguments).expect("fallback batch");
        assert_eq!(batch.expected_revision, Some(3));
    }

    #[test]
    fn split_chunks_never_breaks_utf8() {
        let chunks = split_chunks("{\"name\":\"暖光\"}", 3);
        assert_eq!(chunks.concat(), "{\"name\":\"暖光\"}");
        assert!(chunks.len() >= 2);
    }
}
