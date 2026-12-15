//! Provider selection and the tool-call retry loop.
//!
//! [`execute_tool_loop`] is the core of the demo: it builds a chat request from
//! the system prompt and the user request, streams a response through a
//! [`ProviderAdapter`], collects it with `collect_chat`, extracts the `apply`
//! tool call, parses it as an `nx_commands::CommandBatch` and applies it to a
//! [`SceneStore`]. Any parse, validation, apply or `dry_run` outcome is sent
//! back to the model as a structured JSON tool message and the loop retries
//! (at most [`MAX_ATTEMPTS`] attempts). Nothing is committed unless a batch
//! applies successfully with `dry_run == false`.

use std::fmt;

use nx_commands::{ApplyOutcome, CommandBatch, CommandError, SceneStore};
use nx_llm_api::{
    assistant_message_from, collect_chat, ChatRequest, LlmError, Message, ProviderAdapter, Sampling,
    ToolCall, ToolChoice,
};
use nx_llm_provider_openai::OpenAiCompatProvider;
use serde_json::json;

use crate::mock::{MockProvider, MOCK_MODEL_ID};
use crate::prompt::{apply_tool_spec, build_system_prompt, APPLY_TOOL_NAME};

/// Maximum number of provider calls for one prompt (1 initial + 2 retries).
pub const MAX_ATTEMPTS: usize = 3;

/// Default user request, aligned with the mock's warm-light batch.
pub const DEFAULT_REQUEST: &str = "Make the scene feel warm: warm the sunlight, warm the ground, \
    and rename the hero cube to \"Ember Cube\".";

/// Per-channel delta threshold for counting a pixel as changed. Rendered PNGs
/// are deterministic here, but a small threshold keeps the metric robust to
/// sub-perceptual GPU rounding noise while still counting any real edit.
pub const DIFF_THRESHOLD: u8 = 8;

/// A ready-to-use provider: label/model for reporting plus the adapter.
pub struct ActiveProvider {
    /// Human-facing provider label (`mock` or `deepseek`).
    pub label: String,
    /// Model id sent in `ChatRequest::model`.
    pub model: String,
    /// The adapter that actually streams the chat response.
    pub adapter: Box<dyn ProviderAdapter>,
}

/// Selects the provider from explicit inputs.
///
/// A non-empty `api_key` selects the real DeepSeek endpoint
/// (`OpenAiCompatProvider::deepseek`, model `deepseek-flash` unless overridden);
/// otherwise the offline [`MockProvider`] is used. Taking the key and model as
/// arguments (instead of reading the environment here) keeps the selection
/// testable without mutating process-wide environment variables.
pub fn resolve_provider(
    api_key: Option<String>,
    model_override: Option<String>,
) -> Result<ActiveProvider, String> {
    let key = api_key
        .as_deref()
        .map(str::trim)
        .filter(|key| !key.is_empty());
    match key {
        Some(key) => {
            let model = model_override
                .as_deref()
                .map(str::trim)
                .filter(|model| !model.is_empty())
                .unwrap_or("deepseek-flash")
                .to_string();
            let adapter = OpenAiCompatProvider::deepseek(key)
                .map_err(|error| format!("failed to initialise the DeepSeek provider: {error}"))?;
            Ok(ActiveProvider {
                label: "deepseek".to_string(),
                model,
                adapter: Box::new(adapter),
            })
        }
        None => Ok(ActiveProvider {
            label: "mock".to_string(),
            model: MOCK_MODEL_ID.to_string(),
            adapter: Box::new(MockProvider::new()),
        }),
    }
}

/// Why the tool loop stopped without committing a batch.
#[derive(Debug)]
pub enum LoopError {
    /// The provider failed before/while streaming (no retry is attempted, so a
    /// paid request is never silently repeated).
    Provider(LlmError),
    /// All attempts were rejected; `last_error` is the structured tool result
    /// (or user-turn feedback) that was sent to the model last.
    Exhausted { attempts: usize, last_error: String },
}

impl fmt::Display for LoopError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoopError::Provider(error) => write!(f, "provider error: {error}"),
            LoopError::Exhausted {
                attempts,
                last_error,
            } => write!(
                f,
                "the model produced no committable `apply` batch within {attempts} attempt(s); \
                 last tool result: {last_error}"
            ),
        }
    }
}

impl std::error::Error for LoopError {}

/// A committed result of the tool loop.
#[derive(Debug)]
pub struct LoopSuccess {
    /// Outcome of the committed batch (revision, applied ops, semantic diff).
    pub outcome: ApplyOutcome,
    /// Number of provider calls used (1 = first try succeeded).
    pub attempts: usize,
    /// Id of the `apply` tool call that was committed.
    pub tool_call_id: String,
    /// Assistant text that accompanied the committed tool call.
    pub assistant_text: String,
    /// Message history up to the committed tool call: every failed assistant
    /// tool-call turn and every structured error fed back to it, followed by
    /// the assistant turn that requested the committed batch.
    pub transcript: Vec<Message>,
}

/// Builds the chat request for one attempt.
fn build_request(model: &str, messages: &[Message]) -> ChatRequest {
    ChatRequest {
        model: model.to_string(),
        messages: messages.to_vec(),
        tools: vec![apply_tool_spec()],
        tool_choice: Some(ToolChoice::Auto),
        sampling: Sampling::default(),
        ..Default::default()
    }
}

/// Structured tool error fed back to the model after a rejected batch.
fn tool_error_payload(error: &CommandError, current_revision: u64) -> String {
    json!({
        "ok": false,
        "tool": APPLY_TOOL_NAME,
        "error": error,
        "current_revision": current_revision,
        "hint": "Nothing was changed. Fix the batch using the error details and call `apply` again. \
                 If the error is C_REVISION, re-read the current revision and retry with it in \
                 `expected_revision`."
    })
    .to_string()
}

/// Feedback when the response contained no `apply` tool call at all.
fn no_tool_call_payload(response_content: &str, current_revision: u64) -> String {
    let excerpt: String = response_content.chars().take(300).collect();
    json!({
        "ok": false,
        "tool": APPLY_TOOL_NAME,
        "error": {
            "code": "NO_APPLY_TOOL_CALL",
            "message": "Your response did not contain a tool call to `apply`.",
            "hint": "Reply with a tool call to `apply` whose arguments are a command batch \
                     ({\"expected_revision\": <n>, \"dry_run\": false, \"ops\": [...]})."
        },
        "assistant_text_excerpt": excerpt,
        "current_revision": current_revision
    })
    .to_string()
}

/// Feedback for a tool call to a tool other than `apply`.
fn unknown_tool_payload(name: &str, current_revision: u64) -> String {
    json!({
        "ok": false,
        "tool": name,
        "error": {
            "code": "UNKNOWN_TOOL",
            "message": format!("tool `{name}` does not exist; the only available tool is `apply`."),
            "hint": "Call `apply` with a command batch."
        },
        "current_revision": current_revision
    })
    .to_string()
}

/// Feedback for a successful `dry_run`: validated, but nothing was committed.
fn dry_run_payload(outcome: &ApplyOutcome, current_revision: u64) -> String {
    json!({
        "ok": true,
        "tool": APPLY_TOOL_NAME,
        "dry_run": true,
        "revision": current_revision,
        "applied_ops": outcome.applied_ops,
        "changed": outcome.changed,
        "hint": "dry_run validated the batch but did NOT modify the scene. Call `apply` again \
                 with dry_run=false (or omit dry_run) to commit the change."
    })
    .to_string()
}

/// Appends the assistant tool-call turn plus one tool result per tool call so
/// the history stays valid for OpenAI-compatible providers. The apply call gets
/// `payload`; any unexpected extra call gets an `UNKNOWN_TOOL` result.
fn append_tool_failure_turn(
    messages: &mut Vec<Message>,
    assistant: Message,
    calls: &[ToolCall],
    apply_call_id: &str,
    payload: &str,
    current_revision: u64,
) {
    messages.push(assistant);
    for call in calls {
        let text = if call.id == apply_call_id {
            payload.to_string()
        } else {
            unknown_tool_payload(&call.name, current_revision)
        };
        messages.push(Message::tool(call.id.clone(), text));
    }
}

/// Runs the provider/tool loop until one batch commits or attempts run out.
///
/// `store` is mutated only by a committed `apply` (`dry_run == false`); on
/// failure it is left exactly as it was. On success the batch is committed and
/// the store's undo stack holds the previous scene, so the caller can call
/// `store.undo()` to revert.
pub async fn execute_tool_loop(
    provider: &dyn ProviderAdapter,
    model: &str,
    store: &mut SceneStore,
    request: &str,
    max_attempts: usize,
) -> Result<LoopSuccess, LoopError> {
    let max_attempts = max_attempts.max(1);
    let mut messages = vec![
        Message::system(build_system_prompt(store.scene())),
        Message::user(request),
    ];
    let mut last_tool_result = String::new();

    for attempt in 1..=max_attempts {
        let stream = provider
            .chat_stream(build_request(model, &messages))
            .await
            .map_err(LoopError::Provider)?;
        let response = collect_chat(stream).await.map_err(LoopError::Provider)?;
        let assistant = assistant_message_from(&response);

        let apply_call = response
            .tool_calls
            .iter()
            .find(|call| call.name == APPLY_TOOL_NAME)
            .cloned();

        let Some(call) = apply_call else {
            // No `apply` call: answer every unexpected tool call, then ask again
            // in a user turn with the structured feedback.
            let payload = no_tool_call_payload(&response.content, store.revision());
            messages.push(assistant);
            for other in &response.tool_calls {
                messages.push(Message::tool(
                    other.id.clone(),
                    unknown_tool_payload(&other.name, store.revision()),
                ));
            }
            messages.push(Message::user(payload.clone()));
            eprintln!(
                "[nx_demo] attempt {attempt}/{max_attempts}: response had no `apply` tool call; feeding structured error back and retrying"
            );
            last_tool_result = payload;
            continue;
        };

        let batch = match CommandBatch::parse(&call.arguments) {
            Ok(batch) => batch,
            Err(error) => {
                let payload = tool_error_payload(&error, store.revision());
                append_tool_failure_turn(
                    &mut messages,
                    assistant,
                    &response.tool_calls,
                    &call.id,
                    &payload,
                    store.revision(),
                );
                eprintln!(
                    "[nx_demo] attempt {attempt}/{max_attempts}: `apply` arguments failed to parse ({}); feeding structured error back and retrying",
                    error.code
                );
                last_tool_result = payload;
                continue;
            }
        };

        match store.apply(&batch) {
            Ok(outcome) if outcome.dry_run => {
                let payload = dry_run_payload(&outcome, store.revision());
                append_tool_failure_turn(
                    &mut messages,
                    assistant,
                    &response.tool_calls,
                    &call.id,
                    &payload,
                    store.revision(),
                );
                eprintln!(
                    "[nx_demo] attempt {attempt}/{max_attempts}: `apply` was a dry_run; feeding the preview back and retrying for a real commit"
                );
                last_tool_result = payload;
                continue;
            }
            Ok(outcome) => {
                // Keep the committed assistant turn in the transcript; the
                // transcript mirrors what the provider saw plus the commit.
                let mut transcript = messages;
                transcript.push(assistant);
                return Ok(LoopSuccess {
                    outcome,
                    attempts: attempt,
                    tool_call_id: call.id,
                    assistant_text: response.content,
                    transcript,
                });
            }
            Err(error) => {
                let payload = tool_error_payload(&error, store.revision());
                append_tool_failure_turn(
                    &mut messages,
                    assistant,
                    &response.tool_calls,
                    &call.id,
                    &payload,
                    store.revision(),
                );
                eprintln!(
                    "[nx_demo] attempt {attempt}/{max_attempts}: `apply` rejected with {}; feeding structured error back and retrying",
                    error.code
                );
                last_tool_result = payload;
                continue;
            }
        }
    }

    Err(LoopError::Exhausted {
        attempts: max_attempts,
        last_error: last_tool_result,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::{MockBehavior, MOCK_BATCH_JSON};
    use nx_commands::code;
    use nx_llm_api::{ErrorCode, Role};
    use nx_scene::Scene;
    use serde_json::Value;

    const MINIMAL_SCENE_JSON: &str = include_str!("../../../examples/nx/minimal_scene.json");

    fn original_scene() -> Scene {
        Scene::from_json_str(MINIMAL_SCENE_JSON).expect("embedded minimal scene is valid")
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("current_thread runtime")
    }

    fn apply_batch() -> String {
        MOCK_BATCH_JSON.trim().to_string()
    }

    fn run_with(
        provider: &MockProvider,
        store: &mut SceneStore,
        request: &str,
        max_attempts: usize,
    ) -> Result<LoopSuccess, LoopError> {
        let runtime = runtime();
        runtime.block_on(execute_tool_loop(
            provider,
            MOCK_MODEL_ID,
            store,
            request,
            max_attempts,
        ))
    }

    fn tool_messages(success: &LoopSuccess) -> Vec<&Message> {
        success
            .transcript
            .iter()
            .filter(|message| message.role == Role::Tool)
            .collect()
    }

    #[test]
    fn default_mock_commits_the_warm_batch_in_one_attempt_and_undo_restores_it() {
        let provider = MockProvider::new();
        let mut store = SceneStore::new(original_scene());

        let success = run_with(&provider, &mut store, "make the scene warm", MAX_ATTEMPTS)
            .expect("default mock loop should commit");

        assert_eq!(success.attempts, 1);
        assert_eq!(success.outcome.revision, 1);
        assert_eq!(success.outcome.applied_ops, 3);
        assert_eq!(success.tool_call_id, "call_mock_1");
        assert!(!success.assistant_text.is_empty());
        assert_eq!(store.revision(), 1);
        assert_eq!(store.undo_depth(), 1);

        let changed = &success.outcome.changed;
        assert_eq!(changed.revision_before, 0);
        assert_eq!(changed.revision_after, 1);
        assert!(changed.changed_entities.contains(&"sun".to_string()));
        assert!(changed.changed_entities.contains(&"hero_cube".to_string()));
        assert!(changed.changed_materials.contains(&"ground".to_string()));
        assert!(!changed.settings_changed);

        let after = store.scene();
        assert_eq!(
            after.entities["hero_cube"].name.as_deref(),
            Some("Ember Cube")
        );
        let sun = after.entities["sun"].light.as_ref().expect("sun keeps its light");
        match sun {
            nx_scene::Light::Directional { color, intensity } => {
                assert!((color[0] - 1.0).abs() < 1e-6);
                assert!((color[1] - 0.62).abs() < 1e-6);
                assert!((color[2] - 0.3).abs() < 1e-6);
                assert!((*intensity - 12000.0).abs() < 1e-3);
            }
            other => panic!("expected directional sun light, got {other:?}"),
        }
        let ground = &after.materials["ground"];
        assert!((ground.base_color[0] - 0.3).abs() < 1e-6);
        assert!((ground.base_color[1] - 0.22).abs() < 1e-6);
        assert!((ground.base_color[2] - 0.12).abs() < 1e-6);

        // Undo demonstrates the transaction history: revision 1 -> 0 and the
        // restored scene is exactly the original.
        let undo_diff = store.undo().expect("undo reverts the committed batch");
        assert_eq!(store.revision(), 0);
        assert_eq!(store.scene(), &original_scene());
        assert_eq!(undo_diff.revision_before, 1);
        assert_eq!(undo_diff.revision_after, 0);
        assert!(!store.can_undo());
        assert!(store.can_redo());
    }

    #[test]
    fn malformed_arguments_are_fed_back_as_a_structured_tool_error_and_retried() {
        let provider = MockProvider::scripted(vec![
            MockBehavior::MalformedApply {
                arguments: "{\"ops\": [".to_string(),
            },
            MockBehavior::Apply {
                arguments: apply_batch(),
            },
        ]);
        let mut store = SceneStore::new(original_scene());

        let success = run_with(&provider, &mut store, "make the scene warm", MAX_ATTEMPTS)
            .expect("second attempt should commit");

        assert_eq!(success.attempts, 2);
        assert_eq!(store.revision(), 1);
        let tools = tool_messages(&success);
        assert_eq!(tools.len(), 1, "one failed apply, then the commit");
        let payload: Value =
            serde_json::from_str(&tools[0].text_content()).expect("tool error is structured JSON");
        assert_eq!(payload["ok"], false);
        assert_eq!(payload["error"]["code"].as_str(), Some(code::PARSE));
        assert_eq!(payload["current_revision"], 0);
        assert_eq!(payload["tool"], "apply");
        assert_eq!(tools[0].tool_call_id.as_deref(), Some("call_mock_1"));
        // Both the failed call turn and the successful call turn are in history.
        let assistant_tool_turns = success
            .transcript
            .iter()
            .filter(|message| message.role == Role::Assistant && !message.tool_calls.is_empty())
            .count();
        assert_eq!(assistant_tool_turns, 2);
    }

    #[test]
    fn apply_errors_are_fed_back_and_retried_without_partial_commits() {
        let stale = r#"{"expected_revision": 99, "dry_run": false, "ops": [{"op": "rename", "id": "hero_cube", "name": "Stale Name"}]}"#;
        let provider = MockProvider::scripted(vec![
            MockBehavior::Apply {
                arguments: stale.to_string(),
            },
            MockBehavior::Apply {
                arguments: apply_batch(),
            },
        ]);
        let mut store = SceneStore::new(original_scene());

        let success = run_with(&provider, &mut store, "make the scene warm", MAX_ATTEMPTS)
            .expect("second attempt should commit");

        assert_eq!(success.attempts, 2);
        assert_eq!(store.revision(), 1);
        assert_eq!(
            store.undo_depth(),
            1,
            "the rejected attempt must not push an undo entry"
        );
        let tools = tool_messages(&success);
        let payload: Value = serde_json::from_str(&tools[0].text_content()).unwrap();
        assert_eq!(payload["error"]["code"].as_str(), Some(code::REVISION));
        assert_eq!(payload["current_revision"], 0);
        assert_eq!(payload["error"]["path"].as_str(), Some("expected_revision"));
        // The stale rename never became visible.
        assert_eq!(
            store.scene().entities["hero_cube"].name.as_deref(),
            Some("Ember Cube")
        );
    }

    #[test]
    fn missing_apply_tool_call_is_fed_back_as_a_user_turn_and_retried() {
        let provider = MockProvider::scripted(vec![
            MockBehavior::TextOnly {
                text: "I would warm the light and the ground.".to_string(),
            },
            MockBehavior::Apply {
                arguments: apply_batch(),
            },
        ]);
        let mut store = SceneStore::new(original_scene());

        let success = run_with(&provider, &mut store, "make the scene warm", MAX_ATTEMPTS)
            .expect("second attempt should commit");

        assert_eq!(success.attempts, 2);
        let user_messages: Vec<&Message> = success
            .transcript
            .iter()
            .filter(|message| message.role == Role::User)
            .collect();
        assert_eq!(user_messages.len(), 2, "initial request + feedback turn");
        let payload: Value =
            serde_json::from_str(&user_messages[1].text_content()).expect("feedback is JSON");
        assert_eq!(payload["ok"], false);
        assert_eq!(payload["error"]["code"].as_str(), Some("NO_APPLY_TOOL_CALL"));
        assert_eq!(payload["current_revision"], 0);
        assert!(payload["assistant_text_excerpt"]
            .as_str()
            .unwrap_or("")
            .contains("warm the light"));
    }

    #[test]
    fn dry_run_is_fed_back_without_committing_and_retried() {
        let dry = r#"{"expected_revision": 0, "dry_run": true, "ops": [{"op": "rename", "id": "hero_cube", "name": "Preview Only"}]}"#;
        let provider = MockProvider::scripted(vec![
            MockBehavior::Apply {
                arguments: dry.to_string(),
            },
            MockBehavior::Apply {
                arguments: apply_batch(),
            },
        ]);
        let mut store = SceneStore::new(original_scene());

        let success = run_with(&provider, &mut store, "make the scene warm", MAX_ATTEMPTS)
            .expect("second attempt should commit");

        assert_eq!(success.attempts, 2);
        assert_eq!(store.revision(), 1);
        assert_eq!(
            store.undo_depth(),
            1,
            "a dry run must not create an undo entry"
        );
        let tools = tool_messages(&success);
        let payload: Value = serde_json::from_str(&tools[0].text_content()).unwrap();
        assert_eq!(payload["ok"], true);
        assert_eq!(payload["dry_run"], true);
        assert_eq!(payload["revision"], 0);
        assert_eq!(
            store.scene().entities["hero_cube"].name.as_deref(),
            Some("Ember Cube")
        );
    }

    #[test]
    fn loop_stops_after_max_attempts_and_leaves_the_store_untouched() {
        let provider = MockProvider::scripted(vec![
            MockBehavior::MalformedApply {
                arguments: "{".to_string(),
            },
            MockBehavior::MalformedApply {
                arguments: "{\"ops\": 1}".to_string(),
            },
            MockBehavior::MalformedApply {
                arguments: "[]".to_string(),
            },
        ]);
        let mut store = SceneStore::new(original_scene());

        let error = run_with(&provider, &mut store, "make the scene warm", MAX_ATTEMPTS)
            .expect_err("three malformed batches must exhaust the loop");

        match error {
            LoopError::Exhausted {
                attempts,
                last_error,
            } => {
                assert_eq!(attempts, MAX_ATTEMPTS);
                let payload: Value =
                    serde_json::from_str(&last_error).expect("last error is structured JSON");
                assert_eq!(payload["ok"], false);
                assert_eq!(payload["error"]["code"].as_str(), Some(code::PARSE));
            }
            other => panic!("unexpected loop error: {other:?}"),
        }
        assert_eq!(store.revision(), 0);
        assert_eq!(store.undo_depth(), 0);
        assert_eq!(store.scene(), &original_scene());
    }

    #[test]
    fn default_mock_repairs_expected_revision_after_a_conflict() {
        // A scene that is already at revision 5: the baked-in batch says
        // expected_revision 0, gets C_REVISION, and the default mock repairs it
        // from `current_revision` on the second attempt.
        let mut scene = original_scene();
        scene.revision = 5;
        let mut store = SceneStore::new(scene);
        let provider = MockProvider::new();

        let success = run_with(&provider, &mut store, "make the scene warm", MAX_ATTEMPTS)
            .expect("adaptive mock should recover from C_REVISION");

        assert_eq!(success.attempts, 2);
        assert_eq!(store.revision(), 6);
        assert_eq!(success.outcome.changed.revision_before, 5);
        let tools = tool_messages(&success);
        let payload: Value = serde_json::from_str(&tools[0].text_content()).unwrap();
        assert_eq!(payload["error"]["code"].as_str(), Some(code::REVISION));
        assert_eq!(payload["current_revision"], 5);
        store.undo().expect("undo restores revision 5");
        assert_eq!(store.revision(), 5);
    }

    #[test]
    fn provider_errors_abort_without_retrying_or_mutating() {
        /// Adapter that always fails at the transport level.
        struct FailingProvider;

        #[async_trait::async_trait(?Send)]
        impl ProviderAdapter for FailingProvider {
            fn id(&self) -> &str {
                "failing"
            }

            async fn chat_stream(&self, _request: ChatRequest) -> Result<nx_llm_api::ChatStream, LlmError> {
                Err(LlmError::new(ErrorCode::ProviderUnavailable, "offline").with_retryable(true))
            }
        }

        let runtime = runtime();
        let mut store = SceneStore::new(original_scene());
        let error = runtime
            .block_on(execute_tool_loop(
                &FailingProvider,
                "deepseek-chat",
                &mut store,
                "make the scene warm",
                MAX_ATTEMPTS,
            ))
            .expect_err("transport failure surfaces as a provider error");
        match error {
            LoopError::Provider(inner) => {
                assert_eq!(inner.code, ErrorCode::ProviderUnavailable);
                assert!(inner.retryable);
            }
            other => panic!("unexpected loop error: {other:?}"),
        }
        assert_eq!(store.revision(), 0);
        assert_eq!(store.undo_depth(), 0);
    }

    #[test]
    fn provider_selection_prefers_deepseek_when_a_key_is_present() {
        let runtime = runtime();
        let deepseek = runtime
            .block_on(async { resolve_provider(Some("sk-test-key".to_string()), None) })
            .expect("deepseek provider constructs offline");
        assert_eq!(deepseek.label, "deepseek");
        assert_eq!(deepseek.model, "deepseek-flash");
        assert_eq!(deepseek.adapter.id(), "deepseek");

        let custom = runtime
            .block_on(async {
                resolve_provider(
                    Some("sk-test-key".to_string()),
                    Some("deepseek-reasoner".to_string()),
                )
            })
            .expect("deepseek provider with model override");
        assert_eq!(custom.model, "deepseek-reasoner");

        let mock = runtime
            .block_on(async { resolve_provider(None, None) })
            .expect("mock provider");
        assert_eq!(mock.label, "mock");
        assert_eq!(mock.model, MOCK_MODEL_ID);
        assert_eq!(mock.adapter.id(), "mock");

        let blank_key = runtime
            .block_on(async {
                resolve_provider(Some("   ".to_string()), Some("ignored".to_string()))
            })
            .expect("blank key falls back to mock");
        assert_eq!(blank_key.label, "mock");
        assert_eq!(blank_key.model, MOCK_MODEL_ID);
    }
}
