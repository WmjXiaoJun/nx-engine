//! Provider selection and the review-gated planning loop for `/api/prompt`
//! (Studio v2).
//!
//! The loop is adapted from `nx_demo::runner::execute_tool_loop` but never
//! commits the real store: it validates the model's `apply` batch on a private
//! `SceneStore` clone (dry-run / revision + generation CAS / validation / undo
//! stack), feeding structured errors back to the model and retrying (at most
//! [`MAX_ATTEMPTS`] provider calls). The accepted batch is returned to the
//! caller as a *pending* tool call for human review; `/api/prompt` does not
//! modify the scene, revision, generation, log, undo/redo or checkpoints (the
//! HTTP layer only increments the `/api/usage` counters).
//!
//! Normalisation: the returned batch always has `dry_run: false`,
//! `expected_revision: Some(<snapshot revision>)` and
//! `expected_generation: Some(<snapshot generation>)`, and only the four
//! Studio-contract batch fields are kept. The frontend echoes
//! `tool_call.arguments.batch` verbatim to `/api/apply`, so stale review
//! batches are rejected with `C_REVISION` or `C_GENERATION` — including after
//! an undo/redo that made the numeric revision valid again.

use std::time::Instant;

use nx_commands::{ApplyOutcome, CommandBatch, CommandError, SceneStore};
use nx_llm_api::{
    assistant_message_from, collect_chat, ChatRequest, LlmError, Message, ProviderAdapter, Sampling,
    ToolCall, ToolChoice, Usage,
};
use nx_llm_provider_openai::OpenAiCompatProvider;
use nx_scene::{Scene, SceneDiff};
use serde_json::{json, Value};

use crate::config::ProviderMode;
use crate::error::StudioError;
use crate::mock_provider::MockProvider;
use crate::prompt::{apply_tool_spec, build_system_prompt, APPLY_TOOL_NAME};
use crate::usage::UsageTotals;

/// Result of a successful planning loop: a batch that passed the pre-check
/// against the snapshot revision + generation.
#[derive(Debug)]
pub struct PlannerOutput {
    /// Normalised batch (`dry_run == false`, `expected_revision == Some(rev)`,
    /// `expected_generation == Some(gen)`).
    pub batch: CommandBatch,
    /// JSON form of [`Self::batch`] placed in `tool_call.arguments.batch`.
    pub batch_json: Value,
    /// Scene that would result from applying the batch (used for rendering).
    pub preview_scene: Scene,
    /// Semantic diff from the snapshot scene to the preview scene.
    pub changed: SceneDiff,
    /// Number of provider calls used (1 = first try passed the pre-check).
    pub attempts: usize,
    /// Time spent waiting on the provider (sum over attempts), in milliseconds.
    pub provider_ms: f64,
    /// Assistant text accompanying the committed tool call.
    pub assistant_text: String,
    /// Id of the `apply` tool call.
    pub tool_call_id: String,
    /// Provider usage of the final attempt, when reported.
    pub usage: Option<Usage>,
    /// Token totals summed over **all** attempts (requests/attempts stay 0 —
    /// the HTTP layer records those via [`UsageTotals::record_request`]).
    pub usage_totals: UsageTotals,
    /// Store generation the batch was planned against.
    pub generation_before: u64,
    /// Generation after the batch would commit (dry-run outcome).
    pub generation_after: u64,
}

/// Why the planning loop did not produce a reviewable batch.
#[derive(Debug)]
pub enum PlanError {
    /// The provider failed before/while streaming. No retry is attempted, so a
    /// paid request is never silently repeated.
    Provider {
        /// Normalized provider error.
        error: LlmError,
        /// Provider call index (1-based) that failed.
        attempts: usize,
        /// Token totals from any earlier successful attempts.
        usage_totals: UsageTotals,
    },
    /// Every attempt failed the pre-check; `last_error` is the last structured
    /// feedback sent to the model.
    Exhausted {
        /// Number of provider calls made.
        attempts: usize,
        /// Last structured tool result / feedback payload (JSON text).
        last_error: String,
        /// Token totals summed over all attempts.
        usage_totals: UsageTotals,
    },
    /// Provider could not be constructed (bad config, missing runtime, ...).
    Setup(String),
}

impl PlanError {
    /// Attempts actually made and tokens consumed (for `/api/usage` accounting).
    pub fn usage(&self) -> (usize, UsageTotals) {
        match self {
            PlanError::Provider {
                attempts,
                usage_totals,
                ..
            }
            | PlanError::Exhausted {
                attempts,
                usage_totals,
                ..
            } => (*attempts, usage_totals.clone()),
            PlanError::Setup(_) => (0, UsageTotals::default()),
        }
    }

    /// Maps a planning failure to the Studio HTTP error shape.
    pub fn to_studio_error(&self, provider_label: &str) -> StudioError {
        match self {
            PlanError::Provider { error, attempts, .. } => {
                let code = serde_json::to_value(error.code)
                    .ok()
                    .and_then(|value| value.as_str().map(str::to_string))
                    .unwrap_or_else(|| "other".to_string());
                let mut message = format!("provider `{provider_label}` 调用失败：{}", error.message);
                if let Some(status) = error.status {
                    message.push_str(&format!("（HTTP {status}）"));
                }
                let mut out = StudioError::new(502, "E_PROVIDER", message).hint(
                    "检查模型是否 ready（GET /api/models）、DEEPSEEK_API_KEY 是否有效、网络与模型名；可 POST /api/model 切回 mock 模型后重试。",
                );
                out.extra.push(("provider".to_string(), json!(provider_label)));
                out.extra.push(("provider_code".to_string(), json!(code)));
                out.extra.push(("attempts".to_string(), json!(attempts)));
                out.extra.push(("retryable".to_string(), json!(error.retryable)));
                if let Some(status) = error.status {
                    out.extra.push(("provider_status".to_string(), json!(status)));
                }
                out
            }
            PlanError::Exhausted {
                attempts,
                last_error,
                ..
            } => {
                let parsed: Option<Value> = serde_json::from_str(last_error).ok();
                let detail = parsed
                    .as_ref()
                    .and_then(|payload| payload.pointer("/error/message"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        "模型始终没有返回可应用的 apply 批；请重试或把提示写得更具体。".to_string()
                    });
                let mut out = StudioError::new(
                    422,
                    "E_PLAN_FAILED",
                    format!("模型未能在 {attempts} 次尝试内给出可通过预检的 apply 批"),
                )
                .hint(format!("最后一次预检反馈：{detail}"));
                out.extra.push(("attempts".to_string(), json!(attempts)));
                if let Some(payload) = parsed {
                    out.extra.push(("last_tool_result".to_string(), payload.clone()));
                    out.details = Some(Value::Array(vec![payload]));
                }
                out
            }
            PlanError::Setup(message) => {
                StudioError::internal(format!("无法初始化 provider：{message}"))
            }
        }
    }
}

fn build_adapter(mode: &ProviderMode, revision: u64) -> Result<Box<dyn ProviderAdapter>, String> {
    match mode {
        ProviderMode::Mock => Ok(Box::new(MockProvider::for_revision(revision))),
        ProviderMode::DeepSeek { api_key } => {
            let provider = OpenAiCompatProvider::deepseek(api_key.expose())
                .map_err(|error| format!("failed to initialise the DeepSeek provider: {error}"))?;
            let boxed: Box<dyn ProviderAdapter> = Box::new(provider);
            Ok(boxed)
        }
    }
}

/// Runs the provider/tool loop against a snapshot of `store`.
///
/// `store` is never mutated; validation happens on a private clone (which
/// carries the same revision, generation and history). The returned batch is
/// guaranteed to pass `SceneStore::apply` against the snapshot revision and
/// generation (unless the real store advanced in the meantime, in which case
/// `/api/apply` rejects it with `409 C_REVISION` / `409 C_GENERATION`).
pub fn run_prompt_loop(
    mode: &ProviderMode,
    model: &str,
    store: &SceneStore,
    request: &str,
    max_attempts: usize,
) -> Result<PlannerOutput, PlanError> {
    run_loop_with(
        |revision| build_adapter(mode, revision),
        model,
        store,
        request,
        max_attempts,
    )
}

fn run_loop_with<F>(
    factory: F,
    model: &str,
    store: &SceneStore,
    request: &str,
    max_attempts: usize,
) -> Result<PlannerOutput, PlanError>
where
    F: Fn(u64) -> Result<Box<dyn ProviderAdapter>, String>,
{
    let max_attempts = max_attempts.max(1);
    let revision = store.revision();
    let generation = store.generation();
    let snapshot = store.scene().clone();
    let mut messages = vec![
        Message::system(build_system_prompt(&snapshot, generation)),
        Message::user(request),
    ];
    let mut last_error = String::new();
    let mut provider_ms = 0.0_f64;
    let mut usage_totals = UsageTotals::default();

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| PlanError::Setup(format!("failed to build the Tokio runtime: {error}")))?;

    for attempt in 1..=max_attempts {
        let adapter = factory(revision).map_err(PlanError::Setup)?;
        let chat_request = ChatRequest {
            model: model.to_string(),
            messages: messages.clone(),
            tools: vec![apply_tool_spec()],
            tool_choice: Some(ToolChoice::Auto),
            sampling: Sampling::default(),
            ..Default::default()
        };
        let provider_started = Instant::now();
        let response = runtime.block_on(async {
            let stream = adapter.chat_stream(chat_request).await?;
            collect_chat(stream).await
        });
        provider_ms += provider_started.elapsed().as_secs_f64() * 1000.0;
        let response = match response {
            Ok(response) => response,
            Err(error) => {
                return Err(PlanError::Provider {
                    error,
                    attempts: attempt,
                    usage_totals,
                });
            }
        };
        if let Some(usage) = &response.usage {
            usage_totals.record_usage(usage);
        }
        let assistant = assistant_message_from(&response);
        let apply_call = response
            .tool_calls
            .iter()
            .find(|call| call.name == APPLY_TOOL_NAME)
            .cloned();
        let Some(call) = apply_call else {
            let payload = no_tool_call_payload(&response.content, revision, generation);
            messages.push(assistant);
            for other in &response.tool_calls {
                messages.push(Message::tool(
                    other.id.clone(),
                    unknown_tool_payload(&other.name, revision, generation),
                ));
            }
            messages.push(Message::user(payload.clone()));
            last_error = payload;
            continue;
        };

        let batch = match CommandBatch::parse(&call.arguments) {
            Ok(batch) => batch,
            Err(error) => {
                let payload = tool_error_payload(&error, revision, generation);
                append_tool_failure_turn(
                    &mut messages,
                    assistant,
                    &response.tool_calls,
                    &call.id,
                    &payload,
                    revision,
                    generation,
                );
                last_error = payload;
                continue;
            }
        };

        // Studio review flow: normalise to a committing batch guarded by the
        // snapshot revision + generation, keeping only the four Studio-contract
        // batch fields. The frontend posts `tool_call.arguments.batch` back
        // verbatim to `/api/apply`, whose batch shape is strictly
        // expected_revision/expected_generation/dry_run/ops; any extra field a
        // model or a newer `CommandBatch` may carry is stripped here. Re-parsing
        // through `CommandBatch::parse` keeps that function the single source of
        // truth.
        // Serialize through the string serializer (not `to_value`) so f32 op
        // values keep their short `f32` form (`0.74`, not `0.7400000095367432`)
        // in the batch the UI displays and posts back.
        let batch_text = serde_json::to_string(&batch).map_err(|error| {
            PlanError::Setup(format!("failed to serialise the pending batch: {error}"))
        })?;
        let mut normalized_value: Value = serde_json::from_str(&batch_text).map_err(|error| {
            PlanError::Setup(format!("failed to normalise the pending batch: {error}"))
        })?;
        let Some(object) = normalized_value.as_object_mut() else {
            return Err(PlanError::Setup(
                "serialised command batch is not a JSON object".to_string(),
            ));
        };
        object.retain(|key, _| {
            matches!(
                key.as_str(),
                "expected_revision" | "expected_generation" | "dry_run" | "ops"
            )
        });
        object.insert("expected_revision".to_string(), json!(revision));
        object.insert("expected_generation".to_string(), json!(generation));
        object.insert("dry_run".to_string(), json!(false));
        let normalized = CommandBatch::parse(&normalized_value.to_string()).map_err(|error| {
            PlanError::Setup(format!("failed to re-parse the normalised batch: {error}"))
        })?;

        let mut probe = store.clone();
        match probe.apply(&normalized) {
            Ok(ApplyOutcome {
                changed,
                generation: generation_after,
                revision: revision_after,
                ..
            }) => {
                let preview_scene = probe.scene().clone();
                debug_assert_eq!(preview_scene.revision, revision_after);
                let batch_json = normalized_value;
                return Ok(PlannerOutput {
                    batch: normalized,
                    batch_json,
                    preview_scene,
                    changed,
                    attempts: attempt,
                    provider_ms,
                    assistant_text: response.content,
                    tool_call_id: call.id,
                    usage: response.usage,
                    usage_totals,
                    generation_before: generation,
                    generation_after,
                });
            }
            Err(error) => {
                let payload = tool_error_payload(&error, revision, generation);
                append_tool_failure_turn(
                    &mut messages,
                    assistant,
                    &response.tool_calls,
                    &call.id,
                    &payload,
                    revision,
                    generation,
                );
                last_error = payload;
                continue;
            }
        }
    }

    Err(PlanError::Exhausted {
        attempts: max_attempts,
        last_error,
        usage_totals,
    })
}

// ── structured feedback payloads (same vocabulary as nx_demo, + generation) ─

fn tool_error_payload(error: &CommandError, current_revision: u64, current_generation: u64) -> String {
    json!({
        "ok": false,
        "tool": APPLY_TOOL_NAME,
        "error": error,
        "current_revision": current_revision,
        "current_generation": current_generation,
        "hint": "Nothing was changed. Fix the batch using the error details and call `apply` again. \
                 If the error is C_REVISION or C_GENERATION, re-read the current revision/generation \
                 shown in the system prompt and retry with them in `expected_revision` / \
                 `expected_generation`."
    })
    .to_string()
}

fn no_tool_call_payload(response_content: &str, current_revision: u64, current_generation: u64) -> String {
    let excerpt: String = response_content.chars().take(300).collect();
    json!({
        "ok": false,
        "tool": APPLY_TOOL_NAME,
        "error": {
            "code": "NO_APPLY_TOOL_CALL",
            "message": "Your response did not contain a tool call to `apply`.",
            "hint": "Reply with a tool call to `apply` whose arguments are a command batch \
                     ({\"expected_revision\": <n>, \"expected_generation\": <g>, \"dry_run\": false, \"ops\": [...]})."
        },
        "assistant_text_excerpt": excerpt,
        "current_revision": current_revision,
        "current_generation": current_generation
    })
    .to_string()
}

fn unknown_tool_payload(name: &str, current_revision: u64, current_generation: u64) -> String {
    json!({
        "ok": false,
        "tool": name,
        "error": {
            "code": "UNKNOWN_TOOL",
            "message": format!("tool `{name}` does not exist; the only available tool is `apply`."),
            "hint": "Call `apply` with a command batch."
        },
        "current_revision": current_revision,
        "current_generation": current_generation
    })
    .to_string()
}

#[allow(clippy::too_many_arguments)]
fn append_tool_failure_turn(
    messages: &mut Vec<Message>,
    assistant: Message,
    calls: &[ToolCall],
    apply_call_id: &str,
    payload: &str,
    current_revision: u64,
    current_generation: u64,
) {
    messages.push(assistant);
    for call in calls {
        let text = if call.id == apply_call_id {
            payload.to_string()
        } else {
            unknown_tool_payload(&call.name, current_revision, current_generation)
        };
        messages.push(Message::tool(call.id.clone(), text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProviderMode;
    use crate::mock_provider::{MockBehavior, MockProvider, MOCK_BATCH_JSON, MOCK_MODEL_ID};
    use crate::prompt::short_op_label;
    use nx_commands::code;
    use nx_llm_api::{ErrorCode, FinishReason, StreamEvent, ToolSpec};
    use std::cell::RefCell;
    use std::collections::VecDeque;

    const MINIMAL_SCENE_JSON: &str = include_str!("../../../examples/nx/minimal_scene.json");

    fn snapshot() -> Scene {
        Scene::from_json_str(MINIMAL_SCENE_JSON).expect("embedded minimal scene is valid")
    }

    fn store() -> SceneStore {
        SceneStore::new(snapshot())
    }

    fn store_with(scene: Scene) -> SceneStore {
        SceneStore::new(scene)
    }

    fn warm_args(expected_revision: u64, dry_run: bool) -> String {
        let mut value: Value = serde_json::from_str(MOCK_BATCH_JSON.trim()).expect("warm batch");
        value["expected_revision"] = json!(expected_revision);
        value["dry_run"] = json!(dry_run);
        value.to_string()
    }

    fn warm_args_with_generation(expected_revision: u64, expected_generation: u64, dry_run: bool) -> String {
        let mut value: Value = serde_json::from_str(MOCK_BATCH_JSON.trim()).expect("warm batch");
        value["expected_revision"] = json!(expected_revision);
        value["expected_generation"] = json!(expected_generation);
        value["dry_run"] = json!(dry_run);
        value.to_string()
    }

    fn mock_loop(store: &SceneStore) -> Result<PlannerOutput, PlanError> {
        run_prompt_loop(&ProviderMode::Mock, MOCK_MODEL_ID, store, "make it warm", 3)
    }

    fn scripted_loop(store: &SceneStore, behaviors: Vec<MockBehavior>) -> Result<PlannerOutput, PlanError> {
        let script = RefCell::new(VecDeque::from(behaviors));
        run_loop_with(
            |revision| {
                let behavior = script.borrow_mut().pop_front();
                let provider = match behavior {
                    Some(behavior) => MockProvider::scripted(revision, vec![behavior]),
                    None => MockProvider::for_revision(revision),
                };
                Ok(Box::new(provider) as Box<dyn ProviderAdapter>)
            },
            MOCK_MODEL_ID,
            store,
            "make it warm",
            3,
        )
    }

    /// Test adapter that replays fixed stream events (used for usage accounting).
    struct EventsProvider {
        events: Vec<Result<StreamEvent, LlmError>>,
    }

    #[async_trait::async_trait(?Send)]
    impl ProviderAdapter for EventsProvider {
        fn id(&self) -> &str {
            "events-test"
        }

        async fn chat_stream(&self, _request: ChatRequest) -> Result<nx_llm_api::ChatStream, LlmError> {
            Ok(Box::pin(futures_util::stream::iter(self.events.clone())))
        }
    }

    fn response_events(arguments: &str, input: u32, output: u32) -> Vec<Result<StreamEvent, LlmError>> {
        vec![
            Ok(StreamEvent::Usage(Usage {
                input_tokens: Some(input),
                output_tokens: Some(output),
                reasoning_tokens: None,
                cached_input_tokens: None,
            })),
            Ok(StreamEvent::ToolCallDelta {
                index: 0,
                id: Some("call_events".to_string()),
                name: Some("apply".to_string()),
                arguments_delta: arguments.to_string(),
            }),
            Ok(StreamEvent::Finish {
                reason: FinishReason::ToolCalls,
            }),
        ]
    }

    #[test]
    fn mock_planner_returns_a_reviewable_batch_without_mutating_the_store() {
        let store = store();
        let output = mock_loop(&store).expect("mock loop succeeds");

        assert_eq!(output.attempts, 1);
        assert_eq!(output.batch.expected_revision, Some(0));
        assert_eq!(output.batch.expected_generation, Some(0));
        assert!(!output.batch.dry_run);
        assert_eq!(output.batch.ops.len(), 3);
        assert_eq!(output.batch.ops.iter().map(short_op_label).collect::<Vec<_>>(), vec![
            "set_light sun",
            "set_material ground",
            "rename hero_cube"
        ]);
        assert_eq!(output.changed.revision_before, 0);
        assert_eq!(output.changed.revision_after, 1);
        assert_eq!(output.generation_before, 0);
        assert_eq!(output.generation_after, 1);
        assert!(output.changed.changed_entities.contains(&"sun".to_string()));
        assert!(output.changed.changed_entities.contains(&"hero_cube".to_string()));
        assert!(output.changed.changed_materials.contains(&"ground".to_string()));
        assert_eq!(output.preview_scene.revision, 1);
        assert_eq!(
            output.preview_scene.entities["hero_cube"].name.as_deref(),
            Some("Ember Cube")
        );
        assert!(!output.assistant_text.is_empty());
        assert_eq!(output.tool_call_id, "call_mock_1");

        assert_eq!(output.batch_json["expected_revision"], 0);
        assert_eq!(output.batch_json["expected_generation"], 0);
        assert_eq!(output.batch_json["dry_run"], false);
        assert_eq!(output.batch_json["ops"].as_array().map(Vec::len), Some(3));
        assert_eq!(output.batch_json["ops"][2]["op"], "rename");
        let keys: Vec<&String> = output.batch_json.as_object().expect("batch object").keys().collect();
        assert_eq!(keys.len(), 4, "only the 4 Studio batch fields are kept: {keys:?}");

        // The store is untouched (revision, generation and scene).
        assert_eq!(store.revision(), 0);
        assert_eq!(store.generation(), 0);
        assert_eq!(store.scene().entities["hero_cube"].name.as_deref(), Some("Hero Cube"));
    }

    #[test]
    fn mock_planner_patches_cas_to_the_nonzero_revision_and_generation() {
        // Store at revision 5, generation 0.
        let mut scene = snapshot();
        scene.revision = 5;
        let mut store = store_with(scene);
        let output = mock_loop(&store).expect("mock loop succeeds at rev 5");
        assert_eq!(output.attempts, 1);
        assert_eq!(output.batch.expected_revision, Some(5));
        assert_eq!(output.batch.expected_generation, Some(0));
        assert_eq!(output.batch_json["expected_revision"], 5);
        assert_eq!(output.batch_json["expected_generation"], 0);
        assert_eq!(output.changed.revision_before, 5);
        assert_eq!(output.changed.revision_after, 6);
        assert_eq!(output.preview_scene.revision, 6);
        assert_eq!(output.generation_before, 0);
        assert_eq!(output.generation_after, 1);

        // Bump the store to revision 6, generation 1 with a no-op batch.
        let bump = CommandBatch::parse(r#"{"expected_revision": 5, "ops": []}"#).expect("empty batch");
        store.apply(&bump).expect("empty apply commits");
        assert_eq!(store.revision(), 6);
        assert_eq!(store.generation(), 1);

        let output = mock_loop(&store).expect("mock loop succeeds at rev 6 / gen 1");
        assert_eq!(output.batch.expected_revision, Some(6));
        assert_eq!(output.batch.expected_generation, Some(1));
        assert_eq!(output.generation_before, 1);
        assert_eq!(output.generation_after, 2);
        assert_eq!(output.changed.revision_before, 6);
        assert_eq!(output.changed.revision_after, 7);
    }

    #[test]
    fn warm_batch_invalid_for_a_custom_scene_exhausts_and_leaves_the_store_untouched() {
        let mut scene = snapshot();
        scene.entities.remove("sun");
        let original = scene.clone();
        let store = store_with(scene);
        let error = mock_loop(&store).expect_err("warm batch cannot apply without `sun`");
        match &error {
            PlanError::Exhausted {
                attempts,
                last_error,
                usage_totals,
            } => {
                assert_eq!(*attempts, 3);
                let payload: Value = serde_json::from_str(last_error).expect("structured feedback");
                assert_eq!(payload["ok"], false);
                assert_eq!(payload["error"]["code"], "C_MISSING");
                assert_eq!(payload["current_revision"], 0);
                assert_eq!(payload["current_generation"], 0);
                assert_eq!(*usage_totals, UsageTotals::default());
                assert_eq!(error.usage().0, 3);
            }
            other => panic!("unexpected plan error: {other:?}"),
        }
        assert_eq!(store.scene(), &original);
        assert_eq!(store.revision(), 0);
        assert_eq!(store.generation(), 0);
    }

    #[test]
    fn malformed_arguments_are_fed_back_and_retried() {
        let store = store();
        let output = scripted_loop(
            &store,
            vec![MockBehavior::MalformedApply {
                arguments: "{\"ops\": [".to_string(),
            }],
        )
        .expect("second attempt commits");
        assert_eq!(output.attempts, 2);
        assert_eq!(output.batch.expected_revision, Some(0));
        assert_eq!(output.batch.expected_generation, Some(0));
        assert_eq!(output.batch.ops.len(), 3);
        assert_eq!(store.revision(), 0, "the real store is still untouched");
    }

    #[test]
    fn text_only_reply_is_fed_back_and_retried() {
        let store = store();
        let output = scripted_loop(
            &store,
            vec![MockBehavior::TextOnly {
                text: "I would warm the light.".to_string(),
            }],
        )
        .expect("second attempt succeeds");
        assert_eq!(output.attempts, 2);
    }

    #[test]
    fn model_supplied_expected_revision_is_replaced_by_the_snapshot_revision() {
        // A model that hallucinates `expected_revision: 9` must not poison the
        // pending batch: the planner plans against the snapshot it showed the
        // model, so the review batch is guarded by that revision (if the real
        // store moved on, `/api/apply` rejects it with C_REVISION).
        let store = store();
        let output = scripted_loop(
            &store,
            vec![MockBehavior::Apply {
                arguments: warm_args(9, false),
            }],
        )
        .expect("batch is normalised to the snapshot revision");
        assert_eq!(output.attempts, 1);
        assert_eq!(output.batch.expected_revision, Some(0));
        assert_eq!(output.batch.expected_generation, Some(0));
        assert_eq!(output.batch_json["expected_revision"], 0);
        assert_eq!(output.changed.changed_entities.len(), 2);
    }

    #[test]
    fn model_supplied_expected_generation_is_replaced_by_the_snapshot_generation() {
        let store = store();
        let output = scripted_loop(
            &store,
            vec![MockBehavior::Apply {
                arguments: warm_args_with_generation(0, 99, false),
            }],
        )
        .expect("batch is normalised to the snapshot generation");
        assert_eq!(output.attempts, 1);
        assert_eq!(output.batch.expected_generation, Some(0));
        assert_eq!(output.batch_json["expected_generation"], 0);
        assert_eq!(output.batch_json["expected_revision"], 0);
        assert_eq!(output.generation_before, 0);
        assert_eq!(output.generation_after, 1);
    }

    #[test]
    fn dry_run_from_the_model_is_normalised_to_a_committing_batch() {
        let store = store();
        let output = scripted_loop(
            &store,
            vec![MockBehavior::Apply {
                arguments: warm_args(0, true),
            }],
        )
        .expect("dry_run batch is normalised");
        assert_eq!(output.attempts, 1);
        assert!(!output.batch.dry_run);
        assert_eq!(output.batch_json["dry_run"], false);
        assert_eq!(output.batch_json["expected_generation"], 0);
        assert_eq!(output.preview_scene.entities["hero_cube"].name.as_deref(), Some("Ember Cube"));
    }

    #[test]
    fn invalid_apply_is_fed_back_and_retried_without_partial_state() {
        let store = store();
        let bad = json!({"expected_revision": 0, "dry_run": false, "ops": [{"op": "delete", "id": "ghost"}]}).to_string();
        let output = scripted_loop(&store, vec![MockBehavior::Apply { arguments: bad }]).expect("retry succeeds");
        assert_eq!(output.attempts, 2);
        assert_eq!(output.changed.revision_before, 0);
        assert_eq!(store.generation(), 0);
    }

    #[test]
    fn repeated_malformed_batches_exhaust_after_three_attempts() {
        let store = store();
        let error = scripted_loop(
            &store,
            vec![
                MockBehavior::MalformedApply { arguments: "{".to_string() },
                MockBehavior::MalformedApply { arguments: "{\"ops\": 1}".to_string() },
                MockBehavior::MalformedApply { arguments: "[]".to_string() },
            ],
        )
        .expect_err("three malformed batches must exhaust the loop");
        match error {
            PlanError::Exhausted { attempts, last_error, .. } => {
                assert_eq!(attempts, 3);
                let payload: Value = serde_json::from_str(&last_error).expect("structured feedback");
                assert_eq!(payload["error"]["code"], code::PARSE);
            }
            other => panic!("unexpected plan error: {other:?}"),
        }
        assert_eq!(store.revision(), 0);
        assert_eq!(store.generation(), 0);
    }

    #[test]
    fn token_usage_is_summed_over_all_attempts() {
        let store = store();
        let bad = json!({"expected_revision": 0, "dry_run": false, "ops": [{"op": "delete", "id": "ghost"}]}).to_string();
        let queue = RefCell::new(VecDeque::from(vec![
            response_events(&bad, 10, 1),
            response_events(&warm_args(0, false), 20, 2),
        ]));
        let output = run_loop_with(
            |_revision| {
                let events = queue.borrow_mut().pop_front().unwrap_or_default();
                let boxed: Box<dyn ProviderAdapter> = Box::new(EventsProvider { events });
                Ok(boxed)
            },
            "usage-model",
            &store,
            "make it warm",
            3,
        )
        .expect("second attempt succeeds");
        assert_eq!(output.attempts, 2);
        assert_eq!(output.usage_totals.requests, 0, "requests/attempts are recorded by the HTTP layer");
        assert_eq!(output.usage_totals.attempts, 0);
        assert_eq!(output.usage_totals.prompt_tokens, 30);
        assert_eq!(output.usage_totals.completion_tokens, 3);
        // `usage` is the final attempt only.
        let usage = output.usage.expect("final usage");
        assert_eq!(usage.input_tokens, Some(20));
        assert_eq!(usage.output_tokens, Some(2));
        assert_eq!(output.generation_before, 0);
        assert_eq!(output.generation_after, 1);
    }

    #[test]
    fn provider_errors_abort_without_retrying_or_mutating() {
        struct FailingProvider;

        #[async_trait::async_trait(?Send)]
        impl ProviderAdapter for FailingProvider {
            fn id(&self) -> &str {
                "failing"
            }

            async fn chat_stream(&self, _request: ChatRequest) -> Result<nx_llm_api::ChatStream, LlmError> {
                Err(LlmError::new(ErrorCode::ProviderUnavailable, "offline")
                    .with_provider("failing")
                    .with_retryable(true))
            }
        }

        let store = store();
        let error = run_loop_with(
            |_revision| {
                let boxed: Box<dyn ProviderAdapter> = Box::new(FailingProvider);
                Ok(boxed)
            },
            "deepseek-flash",
            &store,
            "make it warm",
            3,
        )
        .expect_err("transport failure surfaces as a provider error");
        match &error {
            PlanError::Provider { error, attempts, usage_totals } => {
                assert_eq!(*attempts, 1);
                assert_eq!(error.code, ErrorCode::ProviderUnavailable);
                assert!(error.retryable);
                assert_eq!(*usage_totals, UsageTotals::default());
            }
            other => panic!("unexpected plan error: {other:?}"),
        }
        let (attempts, totals) = error.usage();
        assert_eq!(attempts, 1);
        assert_eq!(totals, UsageTotals::default());
        let mapped = error.to_studio_error("deepseek");
        assert_eq!(mapped.status, 502);
        assert_eq!(mapped.code, "E_PROVIDER");
        let body = mapped.to_json();
        assert_eq!(body["provider"], "deepseek");
        assert_eq!(body["provider_code"], "provider_unavailable");
        assert_eq!(body["attempts"], 1);
    }

    #[test]
    fn exhausted_error_is_structured_and_maps_to_422() {
        let mut missing = snapshot();
        missing.entities.remove("sun");
        let store = store_with(missing);
        let error = mock_loop(&store).expect_err("exhausted");
        let mapped = error.to_studio_error("mock");
        assert_eq!(mapped.status, 422);
        assert_eq!(mapped.code, "E_PLAN_FAILED");
        let body = mapped.to_json();
        assert_eq!(body["attempts"], 3);
        assert_eq!(body["last_tool_result"]["error"]["code"], "C_MISSING");
        assert_eq!(body["details"][0]["error"]["code"], "C_MISSING");
        assert!(body["hint"].as_str().unwrap_or("").contains("sun"));
    }

    #[test]
    fn setup_errors_map_to_internal() {
        let error = PlanError::Setup("nope".to_string());
        let mapped = error.to_studio_error("deepseek");
        assert_eq!(mapped.status, 500);
        assert_eq!(mapped.code, "E_INTERNAL");
        assert_eq!(error.usage().0, 0);
    }

    /// Ensures the tool schema advertised to a real provider is still the apply one.
    #[test]
    fn tool_spec_name_is_apply() {
        let tools: Vec<ToolSpec> = vec![apply_tool_spec()];
        assert_eq!(tools[0].name, "apply");
        assert!(tools[0].parameters["properties"]["expected_generation"].is_object());
    }
}
