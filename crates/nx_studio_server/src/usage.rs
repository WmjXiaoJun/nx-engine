//! Session usage accounting for `GET /api/usage` (Studio v2).
//!
//! Counters are in-memory for the current server process and cumulative across
//! model switches (mock ↔ DeepSeek):
//!
//! * `requests` — `/api/prompt` requests that reached the planner (a request
//!   counts even if planning fails / exhausts; body-validation failures do not);
//! * `attempts` — provider calls actually made (1 initial + retries; a provider
//!   transport error counts the attempt that failed);
//! * `prompt_tokens` / `completion_tokens` / `reasoning_tokens` / `cached_tokens`
//!   — summed from `nx_llm_api::Usage` reported by provider responses (mock
//!   emits no usage → 0; a failed/stream-interrupted attempt may report nothing).
//!
//! `/api/prompt` therefore does not leave *all* state untouched in v2: it
//! never modifies the scene, revision, generation, log, undo/redo or
//! checkpoints, but it does increment these usage counters (and
//! `/api/state.usage` exposes the same summary).

use nx_llm_api::Usage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Cumulative usage counters for one server session.
///
/// Serialized into the persisted project state (`state_version` 1) so usage
/// survives a restart; missing fields in older/hand-written files default to 0.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageTotals {
    /// `/api/prompt` requests that reached the planner.
    pub requests: u64,
    /// Provider calls made across those requests.
    pub attempts: u64,
    /// Prompt/input tokens (`Usage::input_tokens`).
    pub prompt_tokens: u64,
    /// Completion/output tokens (`Usage::output_tokens`).
    pub completion_tokens: u64,
    /// Reasoning tokens (`Usage::reasoning_tokens`).
    pub reasoning_tokens: u64,
    /// Cached input tokens (`Usage::cached_input_tokens`).
    pub cached_tokens: u64,
}

impl UsageTotals {
    /// Adds the token counts of one provider response (does not touch request/attempt counters).
    pub fn record_usage(&mut self, usage: &Usage) {
        self.prompt_tokens += u64::from(usage.input_tokens.unwrap_or(0));
        self.completion_tokens += u64::from(usage.output_tokens.unwrap_or(0));
        self.reasoning_tokens += u64::from(usage.reasoning_tokens.unwrap_or(0));
        self.cached_tokens += u64::from(usage.cached_input_tokens.unwrap_or(0));
    }

    /// Adds only the token counters of another accumulator.
    pub fn merge_tokens(&mut self, other: &UsageTotals) {
        self.prompt_tokens += other.prompt_tokens;
        self.completion_tokens += other.completion_tokens;
        self.reasoning_tokens += other.reasoning_tokens;
        self.cached_tokens += other.cached_tokens;
    }

    /// Accounts for one `/api/prompt` request: +1 request, +`attempts`, plus tokens.
    pub fn record_request(&mut self, attempts: usize, tokens: &UsageTotals) {
        self.requests += 1;
        self.attempts += attempts as u64;
        self.merge_tokens(tokens);
    }

    /// The exact `GET /api/usage` shape (also embedded as `state.usage`).
    pub fn to_json(&self) -> Value {
        json!({
            "requests": self.requests,
            "attempts": self.attempts,
            "prompt_tokens": self.prompt_tokens,
            "completion_tokens": self.completion_tokens,
            "reasoning_tokens": self.reasoning_tokens,
            "cached_tokens": self.cached_tokens,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(input: Option<u32>, output: Option<u32>, reasoning: Option<u32>, cached: Option<u32>) -> Usage {
        Usage {
            input_tokens: input,
            output_tokens: output,
            reasoning_tokens: reasoning,
            cached_input_tokens: cached,
        }
    }

    #[test]
    fn fresh_totals_are_all_zero() {
        let totals = UsageTotals::default();
        assert_eq!(
            totals.to_json(),
            json!({
                "requests": 0,
                "attempts": 0,
                "prompt_tokens": 0,
                "completion_tokens": 0,
                "reasoning_tokens": 0,
                "cached_tokens": 0,
            })
        );
    }

    #[test]
    fn record_usage_accumulates_token_fields_and_ignores_none() {
        let mut totals = UsageTotals::default();
        totals.record_usage(&usage(Some(100), Some(20), Some(7), Some(30)));
        totals.record_usage(&usage(Some(5), None, None, None));
        assert_eq!(totals.prompt_tokens, 105);
        assert_eq!(totals.completion_tokens, 20);
        assert_eq!(totals.reasoning_tokens, 7);
        assert_eq!(totals.cached_tokens, 30);
        assert_eq!(totals.requests, 0);
        assert_eq!(totals.attempts, 0);
    }

    #[test]
    fn record_request_counts_requests_and_attempts_and_merges_tokens() {
        let mut totals = UsageTotals::default();
        let mut attempt_tokens = UsageTotals::default();
        attempt_tokens.record_usage(&usage(Some(10), Some(2), None, None));
        attempt_tokens.record_usage(&usage(Some(20), Some(3), Some(1), None));
        totals.record_request(2, &attempt_tokens);
        assert_eq!(totals.requests, 1);
        assert_eq!(totals.attempts, 2);
        assert_eq!(totals.prompt_tokens, 30);
        assert_eq!(totals.completion_tokens, 5);
        assert_eq!(totals.reasoning_tokens, 1);
        assert_eq!(totals.cached_tokens, 0);

        // An exhausted request with 3 attempts and no token info still counts.
        totals.record_request(3, &UsageTotals::default());
        assert_eq!(totals.requests, 2);
        assert_eq!(totals.attempts, 5);
        assert_eq!(totals.prompt_tokens, 30);
    }

    #[test]
    fn mock_requests_count_with_zero_tokens() {
        let mut totals = UsageTotals::default();
        totals.record_request(1, &UsageTotals::default());
        let json = totals.to_json();
        assert_eq!(json["requests"], 1);
        assert_eq!(json["attempts"], 1);
        assert_eq!(json["prompt_tokens"], 0);
        assert_eq!(json["completion_tokens"], 0);
        assert_eq!(json["reasoning_tokens"], 0);
        assert_eq!(json["cached_tokens"], 0);
    }
}
