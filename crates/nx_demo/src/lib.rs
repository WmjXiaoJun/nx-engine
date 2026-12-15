//! `nx_demo` — minimal LLM tool loop over the nx engine.
//!
//! The crate wires the P0 pieces together end to end:
//!
//! 1. [`prompt`] turns a validated [`nx_scene::Scene`] into a system prompt and
//!    describes the single `apply` tool (a transactional command batch).
//! 2. [`mock`] and [`runner::resolve_provider`] select a provider: the offline
//!    [`MockProvider`] when `DEEPSEEK_API_KEY` is unset, or the real
//!    `OpenAiCompatProvider::deepseek` adapter when it is set.
//! 3. [`runner::execute_tool_loop`] streams a chat request, collects the
//!    response with `nx_llm_api::collect_chat`, parses the `apply` tool call
//!    into an `nx_commands::CommandBatch`, and applies it through
//!    `SceneStore::apply`. Parse/validation/apply failures and missing tool
//!    calls are fed back to the model as structured JSON and retried (at most
//!    [`MAX_ATTEMPTS`] attempts).
//! 4. The `nx_llm_loop_demo` binary writes `scene_after.json`, renders
//!    before/after images in child processes (`--render-only`), measures the
//!    visual difference with `nx_image_diff`, prints a JSON summary, and then
//!    demonstrates `SceneStore::undo()`.
//!
//! The crate deliberately keeps the loop synchronous with respect to the
//! filesystem and rendering: only the provider call is async, driven by a
//! single-threaded Tokio runtime.

pub mod mock;
pub mod prompt;
pub mod runner;

pub use mock::{MockBehavior, MockProvider, MOCK_BATCH_JSON, MOCK_MODEL_ID};
pub use prompt::{apply_tool_spec, build_system_prompt, APPLY_TOOL_NAME};
pub use runner::{
    execute_tool_loop, resolve_provider, ActiveProvider, LoopError, LoopSuccess, DEFAULT_REQUEST,
    DIFF_THRESHOLD, MAX_ATTEMPTS,
};
