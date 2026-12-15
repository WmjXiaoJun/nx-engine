//! Boundary and robustness tests for `nx_llm_api`.
//!
//! Covers serde round-trips and wire shapes for every public enum/struct,
//! defaults, `LlmError` formatting, streaming aggregation edge cases
//! (`ToolCallDone` overriding deltas, synthesized ids, empty streams, late
//! deltas, errors) and the `ProviderAdapter` default methods.
//!
//! Tests annotated `OBSERVATION:` / `BUG:` lock down surprising current
//! behavior; see the task report for follow-up suggestions.

use async_trait::async_trait;
use futures_util::stream;
use nx_llm_api::*;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};

fn roundtrip<T>(value: &T) -> T
where
    T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let text = serde_json::to_string(value).unwrap();
    let back: T = serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("failed to deserialize {text}: {error}"));
    assert_eq!(&back, value, "round-trip mismatch for {text}");
    back
}

fn value_of<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap()
}

fn stream_of(events: Vec<Result<StreamEvent, LlmError>>) -> ChatStream {
    Box::pin(stream::iter(events))
}

/// Compares two `LlmError`s field by field (`LlmError` does not implement `PartialEq`).
fn assert_same_error(left: &LlmError, right: &LlmError) {
    assert_eq!(left.code, right.code);
    assert_eq!(left.message, right.message);
    assert_eq!(left.retryable, right.retryable);
    assert_eq!(left.retry_after_ms, right.retry_after_ms);
    assert_eq!(left.provider, right.provider);
    assert_eq!(left.status, right.status);
    assert_eq!(left.raw, right.raw);
    assert_eq!(value_of(left), value_of(right));
}

// ---------------------------------------------------------------------------
// Wire vocabulary / serde round-trips
// ---------------------------------------------------------------------------

#[test]
fn role_roundtrip_and_wire_names() {
    let cases = [
        (Role::System, "system"),
        (Role::User, "user"),
        (Role::Assistant, "assistant"),
        (Role::Tool, "tool"),
    ];
    for (role, wire) in cases {
        assert_eq!(serde_json::to_string(&role).unwrap(), format!("\"{wire}\""));
        assert_eq!(value_of(&role), json!(wire));
        let from_wire: Role = serde_json::from_str(&format!("\"{wire}\"")).unwrap();
        assert_eq!(from_wire, role);
        assert_eq!(roundtrip(&role), role);
    }
    // Unknown role names are rejected (no catch-all variant).
    for bad in ["\"developer\"", "\"System\"", "\"assistant \"", "1", "null"] {
        assert!(serde_json::from_str::<Role>(bad).is_err(), "input {bad}");
    }
}

#[test]
fn content_part_roundtrip_and_wire_shape() {
    let text = ContentPart::text("hi");
    assert_eq!(text, ContentPart::Text { text: "hi".into() });
    assert_eq!(value_of(&text), json!({"type":"text","text":"hi"}));
    assert_eq!(
        serde_json::to_string(&text).unwrap(),
        r#"{"type":"text","text":"hi"}"#
    );
    roundtrip(&text);

    // detail is skipped when None, present when Some.
    let image = ContentPart::ImageUrl {
        url: "https://example.com/a.png".into(),
        detail: None,
    };
    assert_eq!(
        value_of(&image),
        json!({"type":"image_url","url":"https://example.com/a.png"})
    );
    assert_eq!(
        serde_json::to_string(&image).unwrap(),
        r#"{"type":"image_url","url":"https://example.com/a.png"}"#
    );
    roundtrip(&image);

    let image_with_detail = ContentPart::ImageUrl {
        url: "https://example.com/a.png".into(),
        detail: Some("high".into()),
    };
    assert_eq!(
        value_of(&image_with_detail),
        json!({"type":"image_url","url":"https://example.com/a.png","detail":"high"})
    );
    roundtrip(&image_with_detail);

    // detail accepts arbitrary strings (no enum validation).
    let odd_detail = ContentPart::ImageUrl {
        url: "u".into(),
        detail: Some("ultra-hd".into()),
    };
    roundtrip(&odd_detail);

    // `detail: null` is accepted and means "no detail".
    let null_detail: ContentPart =
        serde_json::from_str(r#"{"type":"image_url","url":"u","detail":null}"#).unwrap();
    assert_eq!(
        null_detail,
        ContentPart::ImageUrl {
            url: "u".into(),
            detail: None
        }
    );

    // Missing/unknown tags and missing fields are rejected.
    for bad in [
        r#"{"type":"text"}"#,
        r#"{"type":"image_url"}"#,
        r#"{"type":"audio","data":"x"}"#,
        r#"{"text":"no tag"}"#,
        r#"{"type":"text","text":1}"#,
    ] {
        assert!(
            serde_json::from_str::<ContentPart>(bad).is_err(),
            "input {bad} should fail"
        );
    }
}

#[test]
fn tool_choice_roundtrip_and_wire_shape() {
    for (choice, expected) in [
        (ToolChoice::Auto, json!("auto")),
        (ToolChoice::None, json!("none")),
        (ToolChoice::Required, json!("required")),
        (ToolChoice::Tool("apply".into()), json!({"tool":"apply"})),
    ] {
        assert_eq!(value_of(&choice), expected);
        roundtrip(&choice);
    }
    // `ToolChoice::None` is the string "none", not JSON null.
    assert_ne!(value_of(&ToolChoice::None), Value::Null);
    // An empty tool name is accepted; there is no validation here.
    assert_eq!(value_of(&ToolChoice::Tool(String::new())), json!({"tool":""}));

    for bad in [
        r#""always""#,
        r#""Auto""#,
        r#"{"tool":1}"#,
        r#"{"function":"apply"}"#,
    ] {
        assert!(
            serde_json::from_str::<ToolChoice>(bad).is_err(),
            "input {bad} should fail"
        );
    }
}

#[test]
fn response_format_roundtrip_and_wire_shape() {
    assert_eq!(value_of(&ResponseFormat::Text), json!({"type":"text"}));
    assert_eq!(
        value_of(&ResponseFormat::JsonObject),
        json!({"type":"json_object"})
    );
    roundtrip(&ResponseFormat::Text);
    roundtrip(&ResponseFormat::JsonObject);

    let schema = json!({"type":"object","properties":{"answer":{"type":"string"}}});
    let no_strict = ResponseFormat::JsonSchema {
        name: "out".into(),
        schema: schema.clone(),
        strict: None,
    };
    // `strict` has no skip_serializing_if, so None is serialized as null.
    // OBSERVATION: every other optional field in this crate is skipped when
    // None; `ResponseFormat::JsonSchema.strict` is the exception.
    assert_eq!(
        value_of(&no_strict),
        json!({"type":"json_schema","name":"out","schema":schema,"strict":null})
    );
    roundtrip(&no_strict);

    for strict in [Some(true), Some(false)] {
        let format = ResponseFormat::JsonSchema {
            name: "out".into(),
            schema: schema.clone(),
            strict,
        };
        assert_eq!(
            value_of(&format),
            json!({"type":"json_schema","name":"out","schema":schema,"strict":strict})
        );
        roundtrip(&format);
    }

    for bad in [
        r#"{"type":"json_schema","name":"out"}"#,
        r#"{"type":"json_schema","schema":{}}"#,
        r#"{"type":"json_schema","name":"out","schema":{},"strict":"yes"}"#,
        r#"{"type":"yaml"}"#,
        r#""text""#,
    ] {
        assert!(
            serde_json::from_str::<ResponseFormat>(bad).is_err(),
            "input {bad} should fail"
        );
    }
}

#[test]
fn finish_reason_roundtrip_and_wire_shape() {
    for (reason, expected) in [
        (FinishReason::Stop, json!("stop")),
        (FinishReason::Length, json!("length")),
        (FinishReason::ToolCalls, json!("tool_calls")),
        (FinishReason::ContentFilter, json!("content_filter")),
        (FinishReason::Other("custom".into()), json!({"other":"custom"})),
        (FinishReason::Other(String::new()), json!({"other":""})),
    ] {
        assert_eq!(value_of(&reason), expected);
        roundtrip(&reason);
    }
    // Other("stop") is distinct from Stop on the wire and in memory.
    assert_ne!(FinishReason::Other("stop".into()), FinishReason::Stop);
    assert_eq!(
        value_of(&FinishReason::Other("stop".into())),
        json!({"other":"stop"})
    );

    // There is no catch-all for unknown string reasons; they fail to deserialize.
    for bad in [r#""eos""#, r#""tool_call""#, r#"{"other":1}"#, r#"{"mystery":"x"}"#, "null"] {
        assert!(
            serde_json::from_str::<FinishReason>(bad).is_err(),
            "input {bad} should fail"
        );
    }
}

#[test]
fn stream_event_roundtrip_and_wire_shape() {
    let call = ToolCall {
        id: "call_1".into(),
        name: "apply".into(),
        arguments: "{\"a\":1}".into(),
    };
    let events = [
        (
            StreamEvent::TextDelta { text: "hi".into() },
            json!({"event":"text_delta","text":"hi"}),
        ),
        (
            StreamEvent::ReasoningDelta { text: "hm".into() },
            json!({"event":"reasoning_delta","text":"hm"}),
        ),
        (
            StreamEvent::ToolCallDelta {
                index: 0,
                id: None,
                name: None,
                arguments_delta: "{\"a\":".into(),
            },
            json!({"event":"tool_call_delta","index":0,"arguments_delta":"{\"a\":"}),
        ),
        (
            StreamEvent::ToolCallDelta {
                index: 1,
                id: Some("call_1".into()),
                name: Some("apply".into()),
                arguments_delta: "{}".into(),
            },
            json!({"event":"tool_call_delta","index":1,"id":"call_1","name":"apply","arguments_delta":"{}"}),
        ),
        (
            StreamEvent::ToolCallDone {
                index: 1,
                call: call.clone(),
            },
            json!({"event":"tool_call_done","index":1,"call":{"id":"call_1","name":"apply","arguments":"{\"a\":1}"}}),
        ),
        (
            StreamEvent::Usage(Usage {
                input_tokens: Some(1),
                output_tokens: Some(2),
                reasoning_tokens: None,
                cached_input_tokens: Some(4),
            }),
            json!({"event":"usage","input_tokens":1,"output_tokens":2,"cached_input_tokens":4}),
        ),
        (
            StreamEvent::Finish {
                reason: FinishReason::ToolCalls,
            },
            json!({"event":"finish","reason":"tool_calls"}),
        ),
        (
            StreamEvent::Finish {
                reason: FinishReason::Other("custom".into()),
            },
            json!({"event":"finish","reason":{"other":"custom"}}),
        ),
    ];
    for (event, expected) in &events {
        assert_eq!(&value_of(event), expected);
        roundtrip(event);
    }

    // Empty Usage serializes as just the tag.
    assert_eq!(
        value_of(&StreamEvent::Usage(Usage::default())),
        json!({"event":"usage"})
    );

    // Missing fields / unknown events are rejected.
    for bad in [
        r#"{"event":"text_delta"}"#,
        r#"{"event":"reasoning_delta"}"#,
        r#"{"event":"tool_call_delta","index":0}"#,
        r#"{"event":"tool_call_delta","arguments_delta":"x"}"#,
        r#"{"event":"tool_call_done","index":0}"#,
        r#"{"event":"tool_call_done","call":{"id":"c","name":"n","arguments":"{}"}}"#,
        r#"{"event":"finish","reason":"eos"}"#,
        r#"{"event":"mystery"}"#,
        r#"{"text":"no tag"}"#,
    ] {
        assert!(
            serde_json::from_str::<StreamEvent>(bad).is_err(),
            "input {bad} should fail"
        );
    }
}

#[test]
fn error_code_roundtrip_and_wire_names() {
    let cases = [
        ("auth", ErrorCode::Auth),
        ("quota", ErrorCode::Quota),
        ("rate_limit", ErrorCode::RateLimit),
        ("context_length", ErrorCode::ContextLength),
        ("content_filter", ErrorCode::ContentFilter),
        ("invalid_request", ErrorCode::InvalidRequest),
        ("unsupported_capability", ErrorCode::UnsupportedCapability),
        ("provider_unavailable", ErrorCode::ProviderUnavailable),
        ("timeout", ErrorCode::Timeout),
        ("cancelled", ErrorCode::Cancelled),
        ("stream_interrupted", ErrorCode::StreamInterrupted),
        ("tool_parse", ErrorCode::ToolParse),
        ("schema_validation", ErrorCode::SchemaValidation),
        ("not_found", ErrorCode::NotFound),
        ("other", ErrorCode::Other),
    ];
    for (wire, code) in cases {
        assert_eq!(serde_json::to_string(&code).unwrap(), format!("\"{wire}\""));
        assert_eq!(value_of(&code), json!(wire));
        let back: ErrorCode = serde_json::from_str(&format!("\"{wire}\"")).unwrap();
        assert_eq!(back, code);
        assert_eq!(roundtrip(&code), code);
    }
    // All 15 variants are covered above; unknown names are rejected.
    for bad in [r#""teapot""#, r#""RateLimit""#, r#""rate-limit""#, "0", "null"] {
        assert!(
            serde_json::from_str::<ErrorCode>(bad).is_err(),
            "input {bad} should fail"
        );
    }
}

#[test]
fn llm_error_roundtrip_defaults_and_builders() {
    // Constructor defaults.
    let err = LlmError::new(ErrorCode::RateLimit, "slow");
    assert_eq!(err.code, ErrorCode::RateLimit);
    assert_eq!(err.message, "slow");
    assert!(!err.retryable);
    assert_eq!(err.retry_after_ms, None);
    assert_eq!(err.provider, None);
    assert_eq!(err.status, None);
    assert_eq!(err.raw, None);
    assert_eq!(
        value_of(&err),
        json!({"code":"rate_limit","message":"slow","retryable":false})
    );

    // Minimal JSON: retryable defaults to false, optional fields to None.
    let minimal: LlmError = serde_json::from_str(r#"{"code":"timeout","message":"t"}"#).unwrap();
    assert_eq!(minimal.code, ErrorCode::Timeout);
    assert_eq!(minimal.message, "t");
    assert!(!minimal.retryable);
    assert_eq!(minimal.retry_after_ms, None);
    assert_eq!(minimal.provider, None);
    assert_eq!(minimal.status, None);
    assert_eq!(minimal.raw, None);
    assert_same_error(&minimal, &LlmError::new(ErrorCode::Timeout, "t"));

    // Missing required fields and unknown codes fail.
    for bad in [
        r#"{"code":"timeout"}"#,
        r#"{"message":"t"}"#,
        r#"{"code":"teapot","message":"t"}"#,
        r#"{"message":"t","code":"timeout","retryable":"yes"}"#,
        r#"{"code":"timeout","message":"t","status":-1}"#,
        r#"{"code":"timeout","message":"t","retry_after_ms":-5}"#,
    ] {
        assert!(
            serde_json::from_str::<LlmError>(bad).is_err(),
            "input {bad} should fail"
        );
    }

    // Builders and full round-trip.
    let full = LlmError::new(ErrorCode::ProviderUnavailable, "down")
        .with_provider("local")
        .with_status(503)
        .with_retryable(true)
        .with_retry_after_ms(Some(2500))
        .with_raw(json!({"upstream":{"code":"E_DOWN"}}));
    let value = value_of(&full);
    assert_eq!(value["code"], "provider_unavailable");
    assert_eq!(value["message"], "down");
    assert_eq!(value["retryable"], true);
    assert_eq!(value["retry_after_ms"], 2500);
    assert_eq!(value["provider"], "local");
    assert_eq!(value["status"], 503);
    assert_eq!(value["raw"]["upstream"]["code"], "E_DOWN");
    let back: LlmError = serde_json::from_value(value).unwrap();
    assert_same_error(&back, &full);

    // `None` optionals are omitted from JSON.
    let sparse = LlmError::new(ErrorCode::Auth, "bad key");
    let value = value_of(&sparse);
    for key in ["retry_after_ms", "provider", "status", "raw"] {
        assert!(value.get(key).is_none(), "{key} should be omitted");
    }

    // Large numbers round-trip; status is not range-checked as an HTTP status.
    let weird = LlmError::new(ErrorCode::Other, "x")
        .with_retry_after_ms(Some(u64::MAX))
        .with_status(0);
    let back: LlmError = serde_json::from_value(value_of(&weird)).unwrap();
    assert_eq!(back.retry_after_ms, Some(u64::MAX));
    assert_eq!(back.status, Some(0));
    // OBSERVATION: `status` is a bare u16; values like 0 or 999 are accepted and
    // round-trip even though they are not valid HTTP status codes.
    let weird = LlmError::new(ErrorCode::Other, "x").with_status(999);
    let back: LlmError = serde_json::from_value(value_of(&weird)).unwrap();
    assert_eq!(back.status, Some(999));

    // `unsupported` is the canonical helper used by default trait methods.
    let err = LlmError::unsupported("vision");
    assert_eq!(err.code, ErrorCode::UnsupportedCapability);
    assert_eq!(err.message, "provider does not support capability: vision");
    assert!(!err.retryable);
    assert_eq!(err.provider, None);
    assert_eq!(err.status, None);
    assert_eq!(err.raw, None);
}

#[test]
fn llm_error_display_contains_code_provider_and_status() {
    // Format: "<Debug code>: <message> (provider: ...) [status ...]".
    assert_eq!(
        LlmError::new(ErrorCode::RateLimit, "slow down").to_string(),
        "RateLimit: slow down"
    );
    assert_eq!(
        LlmError::new(ErrorCode::RateLimit, "slow down")
            .with_provider("openai")
            .to_string(),
        "RateLimit: slow down (provider: openai)"
    );
    assert_eq!(
        LlmError::new(ErrorCode::RateLimit, "slow down")
            .with_status(429)
            .to_string(),
        "RateLimit: slow down [status 429]"
    );
    assert_eq!(
        LlmError::new(ErrorCode::RateLimit, "slow down")
            .with_provider("openai")
            .with_status(429)
            .to_string(),
        "RateLimit: slow down (provider: openai) [status 429]"
    );
    assert_eq!(
        LlmError::new(ErrorCode::Timeout, "timed out").with_status(504).to_string(),
        "Timeout: timed out [status 504]"
    );
    assert_eq!(
        LlmError::unsupported("tools").to_string(),
        "UnsupportedCapability: provider does not support capability: tools"
    );

    // retryable / retry_after_ms / raw are not rendered.
    let err = LlmError::new(ErrorCode::ProviderUnavailable, "down")
        .with_provider("gw")
        .with_status(503)
        .with_retryable(true)
        .with_retry_after_ms(Some(1000))
        .with_raw(json!({"secret":"not shown"}));
    let rendered = err.to_string();
    assert_eq!(rendered, "ProviderUnavailable: down (provider: gw) [status 503]");
    assert!(!rendered.contains("1000"));
    assert!(!rendered.contains("not shown"));

    // OBSERVATION: the code is rendered with Debug (CamelCase variant name), not
    // the snake_case wire value used by serde.
    assert_eq!(
        LlmError::new(ErrorCode::InvalidRequest, "bad").to_string(),
        "InvalidRequest: bad"
    );
    assert!(!LlmError::new(ErrorCode::InvalidRequest, "bad")
        .to_string()
        .contains("invalid_request"));

    // Empty message / empty provider are rendered verbatim.
    assert_eq!(LlmError::new(ErrorCode::Other, "").to_string(), "Other: ");
    assert_eq!(
        LlmError::new(ErrorCode::Other, "m").with_provider("").to_string(),
        "Other: m (provider: )"
    );

    // The type implements std::error::Error.
    let boxed: Box<dyn std::error::Error> = Box::new(LlmError::new(ErrorCode::Other, "x"));
    assert_eq!(boxed.to_string(), "Other: x");
}

// ---------------------------------------------------------------------------
// Capabilities, pricing, sampling, reasoning, messages, requests/responses
// ---------------------------------------------------------------------------

#[test]
fn capability_enums_roundtrip_and_defaults() {
    // Defaults are the `None` variants.
    assert_eq!(ToolSupport::default(), ToolSupport::None);
    assert_eq!(StructuredSupport::default(), StructuredSupport::None);
    assert_eq!(ReasoningSupport::default(), ReasoningSupport::None);

    for (support, wire) in [
        (ToolSupport::None, "none"),
        (ToolSupport::Native, "native"),
        (ToolSupport::PromptedFallback, "prompted_fallback"),
    ] {
        assert_eq!(value_of(&support), json!(wire));
        assert_eq!(serde_json::to_string(&support).unwrap(), format!("\"{wire}\""));
        let back: ToolSupport = serde_json::from_str(&format!("\"{wire}\"")).unwrap();
        assert_eq!(back, support);
        roundtrip(&support);
    }
    for (support, wire) in [
        (StructuredSupport::None, "none"),
        (StructuredSupport::JsonSchema, "json_schema"),
        (StructuredSupport::JsonObject, "json_object"),
        (StructuredSupport::Grammar, "grammar"),
        (StructuredSupport::PromptedFallback, "prompted_fallback"),
    ] {
        assert_eq!(value_of(&support), json!(wire));
        let back: StructuredSupport = serde_json::from_str(&format!("\"{wire}\"")).unwrap();
        assert_eq!(back, support);
        roundtrip(&support);
    }
    for (support, wire) in [
        (ReasoningSupport::None, "none"),
        (ReasoningSupport::ExposedThinking, "exposed_thinking"),
        (ReasoningSupport::Summary, "summary"),
        (ReasoningSupport::Budget, "budget"),
    ] {
        assert_eq!(value_of(&support), json!(wire));
        let back: ReasoningSupport = serde_json::from_str(&format!("\"{wire}\"")).unwrap();
        assert_eq!(back, support);
        roundtrip(&support);
    }

    for bad in [r#""PromptedFallback""#, r#""json-schema""#, "false", "0"] {
        assert!(serde_json::from_str::<ToolSupport>(bad).is_err(), "ToolSupport {bad}");
        assert!(serde_json::from_str::<StructuredSupport>(bad).is_err(), "StructuredSupport {bad}");
        assert!(serde_json::from_str::<ReasoningSupport>(bad).is_err(), "ReasoningSupport {bad}");
    }
}

#[test]
fn model_capabilities_defaults_and_roundtrip() {
    let default = ModelCapabilities::default();
    assert_eq!(default.context_window, None);
    assert_eq!(default.max_output_tokens, None);
    assert!(!default.streaming);
    assert_eq!(default.tools, ToolSupport::None);
    assert_eq!(default.structured_output, StructuredSupport::None);
    assert_eq!(default.reasoning, ReasoningSupport::None);
    assert!(!default.vision);
    assert!(!default.audio_in);
    assert!(!default.audio_out);
    assert_eq!(default.embeddings, None);
    assert!(!default.rerank);
    assert!(!default.logprobs);
    assert!(!default.seed);
    assert!(!default.prefix_cache);

    // Every field is serialized (no skip_serializing_if): the default document is
    // a complete object. OBSERVATION: this makes capability JSON verbose but
    // explicit; `capabilities: {}` still deserializes to the same defaults.
    assert_eq!(
        value_of(&default),
        json!({
            "context_window": null,
            "max_output_tokens": null,
            "streaming": false,
            "tools": "none",
            "structured_output": "none",
            "reasoning": "none",
            "vision": false,
            "audio_in": false,
            "audio_out": false,
            "embeddings": null,
            "rerank": false,
            "logprobs": false,
            "seed": false,
            "prefix_cache": false
        })
    );
    let from_empty: ModelCapabilities = serde_json::from_str("{}").unwrap();
    assert_eq!(from_empty, default);
    roundtrip(&default);

    // Partial documents fill the remaining fields with defaults.
    let partial: ModelCapabilities = serde_json::from_value(json!({
        "context_window": 128000,
        "streaming": true,
        "tools": "native",
        "structured_output": "json_schema",
        "reasoning": "exposed_thinking",
        "vision": true
    }))
    .unwrap();
    assert_eq!(partial.context_window, Some(128000));
    assert_eq!(partial.max_output_tokens, None);
    assert!(partial.streaming);
    assert_eq!(partial.tools, ToolSupport::Native);
    assert_eq!(partial.structured_output, StructuredSupport::JsonSchema);
    assert_eq!(partial.reasoning, ReasoningSupport::ExposedThinking);
    assert!(partial.vision);
    assert!(!partial.audio_in);
    assert!(!partial.seed);

    // Full round-trip.
    let full = ModelCapabilities {
        context_window: Some(1_000_000),
        max_output_tokens: Some(65_536),
        streaming: true,
        tools: ToolSupport::PromptedFallback,
        structured_output: StructuredSupport::Grammar,
        reasoning: ReasoningSupport::Budget,
        vision: true,
        audio_in: true,
        audio_out: true,
        embeddings: Some(4096),
        rerank: true,
        logprobs: true,
        seed: true,
        prefix_cache: true,
    };
    roundtrip(&full);

    // Wrong types for known fields still fail.
    for bad in [
        json!({"streaming": 1}),
        json!({"tools": "function_calling"}),
        json!({"context_window": -1}),
        json!({"embeddings": "4096"}),
    ] {
        assert!(
            serde_json::from_value::<ModelCapabilities>(bad.clone()).is_err(),
            "input {bad} should fail"
        );
    }
}

#[test]
fn pricing_and_model_info_roundtrip() {
    // `Pricing::default()` and `{}` deserialization agree on the USD currency.
    let default_pricing = Pricing::default();
    assert_eq!(default_pricing.currency, "USD");
    assert_eq!(default_pricing.input_per_million, None);
    assert_eq!(default_pricing.output_per_million, None);
    assert_eq!(default_pricing.cached_input_per_million, None);
    assert_eq!(value_of(&default_pricing), json!({"currency": "USD"}));
    assert_eq!(roundtrip(&default_pricing), default_pricing);

    let from_empty: Pricing = serde_json::from_str("{}").unwrap();
    assert_eq!(from_empty.currency, "USD");
    assert_eq!(from_empty.input_per_million, None);
    assert_eq!(from_empty, default_pricing);

    // Currency defaults to USD when omitted; explicit values round-trip.
    let partial: Pricing = serde_json::from_value(json!({"input_per_million": 1.5})).unwrap();
    assert_eq!(partial.currency, "USD");
    assert_eq!(partial.input_per_million, Some(1.5));
    roundtrip(&partial);

    let full_pricing = Pricing {
        input_per_million: Some(3.0),
        output_per_million: Some(15.0),
        cached_input_per_million: Some(0.3),
        currency: "CNY".into(),
    };
    assert_eq!(
        value_of(&full_pricing),
        json!({
            "input_per_million": 3.0,
            "output_per_million": 15.0,
            "cached_input_per_million": 0.3,
            "currency": "CNY"
        })
    );
    roundtrip(&full_pricing);

    // ModelInfo: id and provider are required; everything else has defaults.
    let minimal: ModelInfo = serde_json::from_str(r#"{"id":"m","provider":"p"}"#).unwrap();
    assert_eq!(minimal.id, "m");
    assert_eq!(minimal.provider, "p");
    assert_eq!(minimal.display_name, None);
    assert_eq!(minimal.capabilities, ModelCapabilities::default());
    assert_eq!(minimal.pricing, None);
    assert_eq!(minimal.raw, None);
    // Minimal serialization includes the full default capabilities object and
    // omits the absent optional fields.
    assert_eq!(
        value_of(&minimal),
        json!({
            "id": "m",
            "provider": "p",
            "capabilities": value_of(&ModelCapabilities::default())
        })
    );
    roundtrip(&minimal);

    let full = ModelInfo {
        id: "m".into(),
        provider: "p".into(),
        display_name: Some("Model M".into()),
        capabilities: ModelCapabilities {
            streaming: true,
            tools: ToolSupport::Native,
            ..ModelCapabilities::default()
        },
        pricing: Some(full_pricing.clone()),
        raw: Some(json!({"upstream_id":"m-2026","context":"1m"})),
    };
    let value = value_of(&full);
    assert_eq!(value["display_name"], "Model M");
    assert_eq!(value["pricing"]["currency"], "CNY");
    assert_eq!(value["raw"]["upstream_id"], "m-2026");
    assert_eq!(value["capabilities"]["tools"], "native");
    roundtrip(&full);

    // Missing required fields fail.
    for bad in [r#"{"id":"m"}"#, r#"{"provider":"p"}"#, r#"{"id":1,"provider":"p"}"#] {
        assert!(serde_json::from_str::<ModelInfo>(bad).is_err(), "input {bad}");
    }
}

#[test]
fn sampling_defaults_and_roundtrip() {
    let default = Sampling::default();
    assert_eq!(default.temperature, None);
    assert_eq!(default.top_p, None);
    assert_eq!(default.top_k, None);
    assert_eq!(default.max_tokens, None);
    assert!(default.stop.is_empty());
    assert_eq!(default.seed, None);
    assert_eq!(default.presence_penalty, None);
    assert_eq!(default.frequency_penalty, None);

    // Default sampling is the empty object; every field is skipped when default.
    assert_eq!(value_of(&default), json!({}));
    let from_empty: Sampling = serde_json::from_str("{}").unwrap();
    assert_eq!(from_empty, default);
    roundtrip(&default);

    let full = Sampling {
        temperature: Some(0.7),
        top_p: Some(0.9),
        top_k: Some(40),
        max_tokens: Some(256),
        stop: vec!["END".into(), "STOP".into()],
        seed: Some(u64::MAX),
        presence_penalty: Some(-0.5),
        frequency_penalty: Some(0.25),
    };
    let value = value_of(&full);
    // f32 values serialize through f64, so 0.7 becomes 0.699999988079071; compare
    // against the f32 rendering rather than the decimal literal.
    assert_eq!(value["temperature"], json!(0.7_f32));
    assert_eq!(value["top_p"], json!(0.9_f32));
    assert_eq!(value["top_k"], 40);
    assert_eq!(value["max_tokens"], 256);
    assert_eq!(value["stop"], json!(["END", "STOP"]));
    assert_eq!(value["seed"], u64::MAX);
    assert_eq!(value["presence_penalty"], json!(-0.5_f32));
    assert_eq!(value["frequency_penalty"], json!(0.25_f32));
    roundtrip(&full);

    // Explicit zero values are preserved (not treated as unset).
    let zeros = Sampling {
        temperature: Some(0.0),
        top_p: Some(0.0),
        top_k: Some(0),
        max_tokens: Some(0),
        stop: Vec::new(),
        seed: Some(0),
        presence_penalty: Some(0.0),
        frequency_penalty: Some(0.0),
    };
    let value = value_of(&zeros);
    assert_eq!(value["temperature"], 0.0);
    assert_eq!(value["top_k"], 0);
    assert_eq!(value["seed"], 0);
    assert!(value.get("stop").is_none(), "empty stop is skipped");
    roundtrip(&zeros);

    // null optionals (Option<T> fields) are accepted as None. `stop` is a
    // plain Vec, so `null` is NOT accepted for it (only omission defaults it).
    let nulls: Sampling = serde_json::from_value(json!({
        "temperature": null,
        "top_p": null,
        "top_k": null,
        "max_tokens": null,
        "seed": null,
        "presence_penalty": null,
        "frequency_penalty": null
    }))
    .unwrap();
    assert_eq!(nulls, default);

    // Wrong types fail.
    for bad in [
        json!({"temperature": "0.7"}),
        json!({"top_k": -1}),
        json!({"seed": -1}),
        json!({"stop": "END"}),
        json!({"stop": null}),
        json!({"stop": [1, 2]}),
        json!({"max_tokens": 1.5}),
    ] {
        assert!(
            serde_json::from_value::<Sampling>(bad.clone()).is_err(),
            "input {bad} should fail"
        );
    }
}

#[test]
fn reasoning_config_roundtrip_and_effort_names() {
    // Default config is empty and skipped from request JSON as a whole.
    let default = ReasoningConfig::default();
    assert_eq!(default.effort, None);
    assert_eq!(default.max_tokens, None);
    assert_eq!(value_of(&default), json!({}));
    let from_empty: ReasoningConfig = serde_json::from_str("{}").unwrap();
    assert_eq!(from_empty, default);
    roundtrip(&default);

    // ReasoningEffort wire names match `as_str`.
    for (effort, wire) in [
        (ReasoningEffort::Low, "low"),
        (ReasoningEffort::Medium, "medium"),
        (ReasoningEffort::High, "high"),
    ] {
        assert_eq!(effort.as_str(), wire);
        assert_eq!(value_of(&effort), json!(wire));
        assert_eq!(serde_json::to_string(&effort).unwrap(), format!("\"{wire}\""));
        let back: ReasoningEffort = serde_json::from_str(&format!("\"{wire}\"")).unwrap();
        assert_eq!(back, effort);
        roundtrip(&effort);
    }
    for bad in [r#""minimal""#, r#""HIGH""#, "1", "null"] {
        assert!(
            serde_json::from_str::<ReasoningEffort>(bad).is_err(),
            "input {bad} should fail"
        );
    }

    let full = ReasoningConfig {
        effort: Some(ReasoningEffort::High),
        max_tokens: Some(2048),
    };
    assert_eq!(
        value_of(&full),
        json!({"effort":"high","max_tokens":2048})
    );
    roundtrip(&full);

    // null effort means "unset"; max_tokens 0 is preserved.
    let partial: ReasoningConfig =
        serde_json::from_value(json!({"effort": null, "max_tokens": 0})).unwrap();
    assert_eq!(partial.effort, None);
    assert_eq!(partial.max_tokens, Some(0));
    let bad = serde_json::from_value::<ReasoningConfig>(json!({"effort": "extreme"}));
    assert!(bad.is_err());
}

#[test]
fn usage_and_chat_response_roundtrip() {
    // Usage default is the empty object.
    let default_usage = Usage::default();
    assert_eq!(default_usage.input_tokens, None);
    assert_eq!(default_usage.output_tokens, None);
    assert_eq!(default_usage.reasoning_tokens, None);
    assert_eq!(default_usage.cached_input_tokens, None);
    assert_eq!(value_of(&default_usage), json!({}));
    let from_empty: Usage = serde_json::from_str("{}").unwrap();
    assert_eq!(from_empty, default_usage);
    roundtrip(&default_usage);

    let full_usage = Usage {
        input_tokens: Some(10),
        output_tokens: Some(20),
        reasoning_tokens: Some(5),
        cached_input_tokens: Some(3),
    };
    assert_eq!(
        value_of(&full_usage),
        json!({"input_tokens":10,"output_tokens":20,"reasoning_tokens":5,"cached_input_tokens":3})
    );
    roundtrip(&full_usage);

    // ChatResponse default: content/reasoning/tool_calls always serialized;
    // finish_reason/usage skipped when None.
    let default = ChatResponse::default();
    assert_eq!(default.content, "");
    assert_eq!(default.reasoning, "");
    assert!(default.tool_calls.is_empty());
    assert_eq!(default.finish_reason, None);
    assert_eq!(default.usage, None);
    assert_eq!(
        value_of(&default),
        json!({"content":"","reasoning":"","tool_calls":[]})
    );
    let from_empty: ChatResponse = serde_json::from_str("{}").unwrap();
    assert_eq!(from_empty, default);
    roundtrip(&default);

    let full = ChatResponse {
        content: "Hello".into(),
        reasoning: "think".into(),
        tool_calls: vec![ToolCall {
            id: "call_1".into(),
            name: "apply".into(),
            arguments: "{}".into(),
        }],
        finish_reason: Some(FinishReason::Other("custom".into())),
        usage: Some(full_usage),
    };
    let value = value_of(&full);
    assert_eq!(value["finish_reason"], json!({"other":"custom"}));
    assert_eq!(value["usage"]["input_tokens"], 10);
    roundtrip(&full);
}

#[test]
fn chat_request_roundtrip_and_defaults() {
    let default = ChatRequest::default();
    assert_eq!(default.model, "");
    assert!(default.messages.is_empty());
    assert!(default.tools.is_empty());
    assert_eq!(default.tool_choice, None);
    assert_eq!(default.response_format, None);
    assert_eq!(default.sampling, Sampling::default());
    assert_eq!(default.reasoning, None);
    assert_eq!(default.metadata, None);

    // Default request serializes model/messages/sampling; the rest is skipped.
    assert_eq!(
        value_of(&default),
        json!({"model":"","messages":[],"sampling":{}})
    );

    // `model` and `messages` are required on the wire even though Default exists.
    assert!(serde_json::from_str::<ChatRequest>("{}").is_err());
    assert!(serde_json::from_str::<ChatRequest>(r#"{"model":"m"}"#).is_err());
    let minimal: ChatRequest =
        serde_json::from_str(r#"{"model":"m","messages":[]}"#).unwrap();
    assert_eq!(
        minimal,
        ChatRequest {
            model: "m".into(),
            ..ChatRequest::default()
        }
    );

    let full = ChatRequest {
        model: "gpt-x".into(),
        messages: vec![
            Message::system("sys"),
            Message::user("hi"),
            Message::tool("call_1", "{}"),
        ],
        tools: vec![ToolSpec {
            name: "apply".into(),
            description: "apply a command".into(),
            parameters: json!({"type":"object","properties":{"cmd":{"type":"object"}}}),
        }],
        tool_choice: Some(ToolChoice::Tool("apply".into())),
        response_format: Some(ResponseFormat::JsonSchema {
            name: "out".into(),
            schema: json!({"type":"object"}),
            strict: Some(true),
        }),
        sampling: Sampling {
            temperature: Some(0.2),
            top_p: Some(0.9),
            top_k: Some(40),
            max_tokens: Some(1024),
            stop: vec!["END".into()],
            seed: Some(42),
            presence_penalty: Some(0.1),
            frequency_penalty: Some(-0.1),
        },
        reasoning: Some(ReasoningConfig {
            effort: Some(ReasoningEffort::High),
            max_tokens: Some(2048),
        }),
        metadata: Some(json!({"trace_id":"abc","user":"u1"})),
    };
    let value = value_of(&full);
    for key in [
        "model",
        "messages",
        "tools",
        "tool_choice",
        "response_format",
        "sampling",
        "reasoning",
        "metadata",
    ] {
        assert!(value.get(key).is_some(), "{key} should be serialized");
    }
    assert_eq!(value["tool_choice"], json!({"tool":"apply"}));
    assert_eq!(value["response_format"]["type"], "json_schema");
    assert_eq!(value["metadata"]["trace_id"], "abc");
    roundtrip(&full);

    // Empty tool list and empty sampling are skipped / serialized as empty as
    // appropriate; a request with only required fields has no optional keys.
    let value = value_of(&minimal);
    assert!(value.get("tools").is_none());
    assert!(value.get("tool_choice").is_none());
    assert!(value.get("response_format").is_none());
    assert!(value.get("reasoning").is_none());
    assert!(value.get("metadata").is_none());
    assert_eq!(value["sampling"], json!({}));

    // Wrong types fail.
    for bad in [
        r#"{"model":1,"messages":[]}"#,
        r#"{"model":"m","messages":"hi"}"#,
        r#"{"model":"m","messages":[],"tools":{}}"#,
        r#"{"model":"m","messages":[],"sampling":5}"#,
        r#"{"model":"m","messages":{},"tools":[]}"#,
    ] {
        assert!(
            serde_json::from_str::<ChatRequest>(bad).is_err(),
            "input {bad} should fail"
        );
    }

    // `metadata` is an opaque `Option<Value>`: any JSON value (including a bare
    // string) is accepted, and null means None.
    let scalar_meta: ChatRequest =
        serde_json::from_str(r#"{"model":"m","messages":[],"metadata":"x"}"#).unwrap();
    assert_eq!(scalar_meta.metadata, Some(json!("x")));
    let null_meta: ChatRequest =
        serde_json::from_str(r#"{"model":"m","messages":[],"metadata":null}"#).unwrap();
    assert_eq!(null_meta.metadata, None);

    // OBSERVATION: like other structs, `Sampling` accepts a positional array;
    // `[]` silently means "all defaults" and `[0.5, 0.9]` sets temperature/top_p.
    let empty_array: ChatRequest =
        serde_json::from_str(r#"{"model":"m","messages":[],"sampling":[]}"#).unwrap();
    assert_eq!(empty_array.sampling, Sampling::default());
    let positional: ChatRequest =
        serde_json::from_str(r#"{"model":"m","messages":[],"sampling":[0.5, 0.9]}"#).unwrap();
    assert_eq!(positional.sampling.temperature, Some(0.5));
    assert_eq!(positional.sampling.top_p, Some(0.9));
    assert_eq!(positional.sampling.max_tokens, None);
}

#[test]
fn message_constructors_text_content_and_wire_shape() {
    // Constructors.
    let system = Message::system("s");
    assert_eq!(system.role, Role::System);
    assert_eq!(system.name, None);
    assert_eq!(system.content, vec![ContentPart::text("s")]);
    assert_eq!(system.tool_call_id, None);
    assert!(system.tool_calls.is_empty());

    let user = Message::user("hi");
    assert_eq!(user.role, Role::User);
    assert_eq!(user.text_content(), "hi");
    assert_eq!(
        serde_json::to_string(&user).unwrap(),
        r#"{"role":"user","content":[{"type":"text","text":"hi"}]}"#
    );

    let assistant = Message::assistant("yo");
    assert_eq!(assistant.role, Role::Assistant);
    assert_eq!(assistant.text_content(), "yo");

    let tool = Message::tool("call_1", "{}");
    assert_eq!(tool.role, Role::Tool);
    assert_eq!(tool.tool_call_id.as_deref(), Some("call_1"));
    assert_eq!(tool.text_content(), "{}");
    assert_eq!(tool.name, None);
    assert!(tool.tool_calls.is_empty());

    // text_content concatenates only Text parts, in order, and ignores images.
    let mixed = Message {
        role: Role::User,
        name: None,
        content: vec![
            ContentPart::text("a"),
            ContentPart::ImageUrl {
                url: "u1".into(),
                detail: None,
            },
            ContentPart::text("b"),
            ContentPart::ImageUrl {
                url: "u2".into(),
                detail: Some("high".into()),
            },
        ],
        tool_call_id: None,
        tool_calls: Vec::new(),
    };
    assert_eq!(mixed.text_content(), "ab");
    let images_only = Message {
        content: vec![ContentPart::ImageUrl {
            url: "u".into(),
            detail: None,
        }],
        ..Message::user("")
    };
    assert_eq!(images_only.text_content(), "");
    assert_eq!(Message::user("").text_content(), "");

    // Full message wire shape and round-trip.
    let full = Message {
        role: Role::Assistant,
        name: Some("bot".into()),
        content: vec![
            ContentPart::text("a"),
            ContentPart::ImageUrl {
                url: "u".into(),
                detail: Some("low".into()),
            },
        ],
        tool_call_id: Some("call_1".into()),
        tool_calls: vec![ToolCall {
            id: "call_1".into(),
            name: "f".into(),
            arguments: "{}".into(),
        }],
    };
    assert_eq!(
        value_of(&full),
        json!({
            "role": "assistant",
            "name": "bot",
            "content": [
                {"type":"text","text":"a"},
                {"type":"image_url","url":"u","detail":"low"}
            ],
            "tool_call_id": "call_1",
            "tool_calls": [{"id":"call_1","name":"f","arguments":"{}"}]
        })
    );
    roundtrip(&full);
    roundtrip(&mixed);

    // Missing optional fields default: `{"role":"user"}` is a valid message with
    // empty content/tool_calls.
    let bare: Message = serde_json::from_str(r#"{"role":"user"}"#).unwrap();
    assert_eq!(bare.role, Role::User);
    assert!(bare.content.is_empty());
    assert!(bare.name.is_none());
    assert!(bare.tool_call_id.is_none());
    assert!(bare.tool_calls.is_empty());
    assert_eq!(bare.text_content(), "");

    // Missing/invalid role fails.
    for bad in [
        r#"{"content":[]}"#,
        r#"{"role":"developer","content":[]}"#,
        r#"{"role":"user","content":"hi"}"#,
        r#"{"role":"user","content":[{"type":"text"}]}"#,
        r#"{"role":"user","tool_calls":{}}"#,
    ] {
        assert!(
            serde_json::from_str::<Message>(bad).is_err(),
            "input {bad} should fail"
        );
    }

    // OBSERVATION: there is no cross-field validation: a Tool message without
    // tool_call_id and a User message with a tool_call_id both deserialize.
    let tool_without_id: Message = serde_json::from_str(r#"{"role":"tool","content":[]}"#).unwrap();
    assert_eq!(tool_without_id.tool_call_id, None);
    let user_with_id: Message =
        serde_json::from_str(r#"{"role":"user","content":[],"tool_call_id":"call_1"}"#).unwrap();
    assert_eq!(user_with_id.tool_call_id.as_deref(), Some("call_1"));
}

#[test]
fn tool_call_and_spec_roundtrip() {
    let call = ToolCall {
        id: "call_1".into(),
        name: "apply".into(),
        arguments: "{\"a\":1}".into(),
    };
    roundtrip(&call);
    assert_eq!(
        value_of(&call),
        json!({"id":"call_1","name":"apply","arguments":"{\"a\":1}"})
    );
    // `arguments` is opaque text: invalid JSON and empty strings round-trip
    // unchanged (callers are responsible for validating it).
    let malformed = ToolCall {
        id: String::new(),
        name: String::new(),
        arguments: "{not json".into(),
    };
    roundtrip(&malformed);
    let empty = ToolCall {
        id: "c".into(),
        name: "n".into(),
        arguments: String::new(),
    };
    roundtrip(&empty);
    // Missing fields fail; wrong types fail.
    for bad in [
        r#"{"id":"c","name":"n"}"#,
        r#"{"id":"c","arguments":"{}"}"#,
        r#"{"name":"n","arguments":"{}"}"#,
        r#"{"id":"c","name":"n","arguments":{}}"#,
    ] {
        assert!(serde_json::from_str::<ToolCall>(bad).is_err(), "input {bad}");
    }

    // ToolSpec: description defaults to "" and is always serialized.
    let minimal: ToolSpec =
        serde_json::from_str(r#"{"name":"f","parameters":{"type":"object"}}"#).unwrap();
    assert_eq!(minimal.name, "f");
    assert_eq!(minimal.description, "");
    assert_eq!(minimal.parameters, json!({"type":"object"}));
    assert_eq!(
        value_of(&minimal),
        json!({"name":"f","description":"","parameters":{"type":"object"}})
    );
    roundtrip(&minimal);

    let full = ToolSpec {
        name: "apply".into(),
        description: "apply a command".into(),
        parameters: json!({"type":"object","properties":{},"required":[]}),
    };
    roundtrip(&full);

    // OBSERVATION: `parameters` is an unvalidated `serde_json::Value`. Strings,
    // numbers, null and arrays are all accepted even though the field is
    // documented as a JSON Schema; no validation happens here.
    for weird in [json!("object"), json!(null), json!([]), json!(5)] {
        let spec: ToolSpec =
            serde_json::from_value(json!({"name":"f","parameters": weird.clone()})).unwrap();
        assert_eq!(spec.parameters, weird);
        roundtrip(&spec);
    }

    for bad in [
        r#"{"name":"f"}"#,
        r#"{"parameters":{}}"#,
        r#"{"name":1,"parameters":{}}"#,
    ] {
        assert!(serde_json::from_str::<ToolSpec>(bad).is_err(), "input {bad}");
    }
}

#[test]
fn unknown_fields_are_silently_ignored() {
    // OBSERVATION: unlike `nx_scene`/`nx_commands` (which use
    // `deny_unknown_fields`), the LLM API types accept and ignore unknown
    // fields. A typo in a hand-written request is silently dropped, which is
    // especially risky for config-like structures such as `sampling`.
    let part: ContentPart =
        serde_json::from_str(r#"{"type":"text","text":"a","typo":1}"#).unwrap();
    assert_eq!(part, ContentPart::text("a"));

    let event: StreamEvent =
        serde_json::from_str(r#"{"event":"text_delta","text":"a","typo":1}"#).unwrap();
    assert_eq!(event, StreamEvent::TextDelta { text: "a".into() });

    let format: ResponseFormat = serde_json::from_str(
        r#"{"type":"json_schema","name":"n","schema":{},"typo":1}"#,
    )
    .unwrap();
    assert_eq!(
        format,
        ResponseFormat::JsonSchema {
            name: "n".into(),
            schema: json!({}),
            strict: None
        }
    );

    let message: Message =
        serde_json::from_str(r#"{"role":"user","content":[],"typo":1}"#).unwrap();
    assert_eq!(message.role, Role::User);

    let call: ToolCall =
        serde_json::from_str(r#"{"id":"c","name":"n","arguments":"{}","typo":1}"#).unwrap();
    assert_eq!(call.id, "c");

    let spec: ToolSpec =
        serde_json::from_str(r#"{"name":"f","parameters":{},"typo":1}"#).unwrap();
    assert_eq!(spec.description, "");

    let error: LlmError =
        serde_json::from_str(r#"{"code":"other","message":"x","severity":"fatal"}"#).unwrap();
    assert_eq!(error.code, ErrorCode::Other);
    assert_eq!(error.retryable, false);

    let capabilities: ModelCapabilities =
        serde_json::from_str(r#"{"vision":true,"typo":1}"#).unwrap();
    assert!(capabilities.vision);

    let info: ModelInfo =
        serde_json::from_str(r#"{"id":"m","provider":"p","typo":1}"#).unwrap();
    assert_eq!(info.provider, "p");

    let usage: Usage = serde_json::from_str(r#"{"input_tokens":1,"typo":1}"#).unwrap();
    assert_eq!(usage.input_tokens, Some(1));

    let response: ChatResponse =
        serde_json::from_str(r#"{"content":"hi","typo":1}"#).unwrap();
    assert_eq!(response.content, "hi");

    // The dangerous case: a misspelled `sampling` key is dropped and the request
    // silently falls back to default sampling.
    let request: ChatRequest = serde_json::from_str(
        r#"{"model":"m","messages":[],"samplng":{"temperature":0.0,"max_tokens":7}}"#,
    )
    .unwrap();
    assert_eq!(request.sampling, Sampling::default());
    assert_eq!(request.sampling.temperature, None);
    assert_eq!(request.sampling.max_tokens, None);

    // Unknown fields inside `sampling` are dropped while known ones survive.
    let sampling: Sampling = serde_json::from_str(
        r#"{"temperature":0.5,"temprature":0.9,"max_token":7}"#,
    )
    .unwrap();
    assert_eq!(sampling.temperature, Some(0.5));
    assert_eq!(sampling.max_tokens, None);
}

// ---------------------------------------------------------------------------
// collect_chat streaming aggregation
// ---------------------------------------------------------------------------

#[tokio::test]
async fn collect_chat_empty_stream_returns_default_response() {
    let response = collect_chat(stream_of(vec![])).await.unwrap();
    // An empty stream is not an error: it yields the default response with no
    // finish_reason. OBSERVATION: callers cannot distinguish "provider sent
    // nothing" from a stream that was cut before any event; no error is raised.
    assert_eq!(response, ChatResponse::default());
    assert_eq!(response.content, "");
    assert_eq!(response.reasoning, "");
    assert!(response.tool_calls.is_empty());
    assert_eq!(response.finish_reason, None);
    assert_eq!(response.usage, None);
}

#[tokio::test]
async fn collect_chat_tool_call_done_overrides_prior_deltas() {
    let events = vec![
        Ok(StreamEvent::ToolCallDelta {
            index: 0,
            id: Some("call_a".into()),
            name: Some("first".into()),
            arguments_delta: "{\"a\":".into(),
        }),
        Ok(StreamEvent::ToolCallDelta {
            index: 0,
            id: None,
            name: None,
            arguments_delta: "1}".into(),
        }),
        // ToolCallDone for the same index replaces id/name/arguments wholesale.
        Ok(StreamEvent::ToolCallDone {
            index: 0,
            call: ToolCall {
                id: "call_done".into(),
                name: "final".into(),
                arguments: "{\"final\":true}".into(),
            },
        }),
        // Index 1: deltas only, no id/name on the second fragment.
        Ok(StreamEvent::ToolCallDelta {
            index: 1,
            id: Some("call_b".into()),
            name: Some("other".into()),
            arguments_delta: "{\"b\":".into(),
        }),
        Ok(StreamEvent::ToolCallDelta {
            index: 1,
            id: None,
            name: None,
            arguments_delta: "2}".into(),
        }),
        // Index 2: delta with no id at all → synthesized id.
        Ok(StreamEvent::ToolCallDelta {
            index: 2,
            id: None,
            name: None,
            arguments_delta: "{\"x\":1}".into(),
        }),
        // Index 3: ToolCallDone without any prior delta.
        Ok(StreamEvent::ToolCallDone {
            index: 3,
            call: ToolCall {
                id: "call_d".into(),
                name: "d".into(),
                arguments: "[]".into(),
            },
        }),
    ];
    let response = collect_chat(stream_of(events)).await.unwrap();
    // One call per index, ordered by ascending index.
    assert_eq!(response.tool_calls.len(), 4);
    assert_eq!(
        response.tool_calls[0],
        ToolCall {
            id: "call_done".into(),
            name: "final".into(),
            arguments: "{\"final\":true}".into(),
        },
        "ToolCallDone must override accumulated deltas for the same index"
    );
    assert_eq!(
        response.tool_calls[1],
        ToolCall {
            id: "call_b".into(),
            name: "other".into(),
            arguments: "{\"b\":2}".into(),
        }
    );
    assert_eq!(
        response.tool_calls[2],
        ToolCall {
            id: "call_2".into(),
            name: String::new(),
            arguments: "{\"x\":1}".into(),
        }
    );
    assert_eq!(
        response.tool_calls[3],
        ToolCall {
            id: "call_d".into(),
            name: "d".into(),
            arguments: "[]".into(),
        }
    );
    assert!(response.content.is_empty());
    assert!(response.reasoning.is_empty());
    assert_eq!(response.finish_reason, None);
    assert_eq!(response.usage, None);
}

#[tokio::test]
async fn collect_chat_ignores_late_events_after_tool_call_done() {
    // `ToolCallDone` finalizes a call: later deltas (or another Done) for the
    // same index must not mutate it.
    let events = vec![
        Ok(StreamEvent::ToolCallDone {
            index: 0,
            call: ToolCall {
                id: "done_id".into(),
                name: "done_name".into(),
                arguments: "{}".into(),
            },
        }),
        Ok(StreamEvent::ToolCallDelta {
            index: 0,
            id: Some("late_id".into()),
            name: Some("late_name".into()),
            arguments_delta: "more".into(),
        }),
    ];
    let response = collect_chat(stream_of(events)).await.unwrap();
    assert_eq!(
        response.tool_calls,
        vec![ToolCall {
            id: "done_id".into(),
            name: "done_name".into(),
            arguments: "{}".into(),
        }],
        "a late delta must not mutate a finalized call"
    );

    // A late delta without id/name is also ignored.
    let events = vec![
        Ok(StreamEvent::ToolCallDone {
            index: 0,
            call: ToolCall {
                id: "done_id".into(),
                name: "done_name".into(),
                arguments: "{}".into(),
            },
        }),
        Ok(StreamEvent::ToolCallDelta {
            index: 0,
            id: None,
            name: None,
            arguments_delta: "late".into(),
        }),
    ];
    let response = collect_chat(stream_of(events)).await.unwrap();
    assert_eq!(
        response.tool_calls,
        vec![ToolCall {
            id: "done_id".into(),
            name: "done_name".into(),
            arguments: "{}".into(),
        }]
    );

    // Two ToolCallDone events for the same index: the first one wins.
    let events = vec![
        Ok(StreamEvent::ToolCallDone {
            index: 0,
            call: ToolCall {
                id: "first".into(),
                name: "first".into(),
                arguments: "1".into(),
            },
        }),
        Ok(StreamEvent::ToolCallDone {
            index: 0,
            call: ToolCall {
                id: "second".into(),
                name: "second".into(),
                arguments: "2".into(),
            },
        }),
    ];
    let response = collect_chat(stream_of(events)).await.unwrap();
    assert_eq!(
        response.tool_calls,
        vec![ToolCall {
            id: "first".into(),
            name: "first".into(),
            arguments: "1".into(),
        }]
    );
}

#[tokio::test]
async fn collect_chat_delta_aggregation_synthesized_ids_and_ordering() {
    let events = vec![
        // Out-of-order indices: output must be sorted by index.
        Ok(StreamEvent::ToolCallDelta {
            index: 2,
            id: None,
            name: Some("two".into()),
            arguments_delta: "{\"a\":".into(),
        }),
        Ok(StreamEvent::ToolCallDelta {
            index: 0,
            id: Some("id0".into()),
            name: Some("zero".into()),
            arguments_delta: "1".into(),
        }),
        Ok(StreamEvent::ToolCallDelta {
            index: 2,
            id: None,
            name: None,
            arguments_delta: "2}".into(),
        }),
        Ok(StreamEvent::ToolCallDelta {
            index: 1,
            id: None,
            name: Some("one".into()),
            arguments_delta: "[]".into(),
        }),
        // A later delta overwrites the id (id is not append-only).
        Ok(StreamEvent::ToolCallDelta {
            index: 0,
            id: Some("id0b".into()),
            name: None,
            arguments_delta: "2".into(),
        }),
        // Delta with only id/name and empty arguments is preserved.
        Ok(StreamEvent::ToolCallDelta {
            index: 5,
            id: Some("call_e".into()),
            name: Some("empty".into()),
            arguments_delta: String::new(),
        }),
        // Largest index: synthesized id must not overflow.
        Ok(StreamEvent::ToolCallDelta {
            index: u32::MAX,
            id: None,
            name: None,
            arguments_delta: "?".into(),
        }),
    ];
    let response = collect_chat(stream_of(events)).await.unwrap();
    assert_eq!(
        response.tool_calls,
        vec![
            ToolCall {
                id: "id0b".into(),
                name: "zero".into(),
                arguments: "12".into(),
            },
            ToolCall {
                id: "call_1".into(),
                name: "one".into(),
                arguments: "[]".into(),
            },
            ToolCall {
                id: "call_2".into(),
                name: "two".into(),
                arguments: "{\"a\":2}".into(),
            },
            ToolCall {
                id: "call_e".into(),
                name: "empty".into(),
                arguments: String::new(),
            },
            ToolCall {
                id: "call_4294967295".into(),
                name: String::new(),
                arguments: "?".into(),
            },
        ]
    );

    // A ToolCallDone with an empty id gets the same synthesized id convention.
    let events = vec![
        Ok(StreamEvent::ToolCallDone {
            index: 7,
            call: ToolCall {
                id: String::new(),
                name: "n".into(),
                arguments: "{}".into(),
            },
        }),
        Ok(StreamEvent::ToolCallDelta {
            index: 3,
            id: Some(String::new()),
            name: None,
            arguments_delta: "x".into(),
        }),
    ];
    let response = collect_chat(stream_of(events)).await.unwrap();
    assert_eq!(response.tool_calls[0].id, "call_3");
    assert_eq!(response.tool_calls[1].id, "call_7");
    assert_eq!(response.tool_calls[1].name, "n");
    assert_eq!(response.tool_calls[1].arguments, "{}");
}

#[tokio::test]
async fn collect_chat_last_usage_and_finish_win_and_channels_stay_separate() {
    let events = vec![
        Ok(StreamEvent::TextDelta { text: "Hel".into() }),
        Ok(StreamEvent::ReasoningDelta { text: "think ".into() }),
        Ok(StreamEvent::TextDelta { text: "lo".into() }),
        Ok(StreamEvent::TextDelta { text: String::new() }),
        Ok(StreamEvent::ReasoningDelta { text: "more".into() }),
        Ok(StreamEvent::Usage(Usage {
            input_tokens: Some(1),
            output_tokens: Some(2),
            reasoning_tokens: None,
            cached_input_tokens: None,
        })),
        Ok(StreamEvent::Finish {
            reason: FinishReason::Length,
        }),
        // A later Usage and Finish replace the earlier ones entirely.
        Ok(StreamEvent::Usage(Usage {
            input_tokens: Some(10),
            output_tokens: Some(20),
            reasoning_tokens: Some(5),
            cached_input_tokens: Some(3),
        })),
        Ok(StreamEvent::Finish {
            reason: FinishReason::Stop,
        }),
        Ok(StreamEvent::Finish {
            reason: FinishReason::Other("late".into()),
        }),
    ];
    let response = collect_chat(stream_of(events)).await.unwrap();
    assert_eq!(response.content, "Hello");
    assert_eq!(response.reasoning, "think more");
    assert_eq!(
        response.usage,
        Some(Usage {
            input_tokens: Some(10),
            output_tokens: Some(20),
            reasoning_tokens: Some(5),
            cached_input_tokens: Some(3),
        })
    );
    assert_eq!(
        response.finish_reason,
        Some(FinishReason::Other("late".into()))
    );
    assert!(response.tool_calls.is_empty());

    // Usage/Finish alone produce an otherwise empty response.
    let events = vec![
        Ok(StreamEvent::Finish {
            reason: FinishReason::Stop,
        }),
    ];
    let response = collect_chat(stream_of(events)).await.unwrap();
    assert_eq!(response.content, "");
    assert_eq!(response.reasoning, "");
    assert_eq!(response.finish_reason, Some(FinishReason::Stop));
    assert_eq!(response.usage, None);
}

#[tokio::test]
async fn collect_chat_propagates_stream_errors_and_discards_partial_content() {
    let error = LlmError::new(ErrorCode::RateLimit, "slow down")
        .with_provider("openai")
        .with_status(429)
        .with_retryable(true)
        .with_retry_after_ms(Some(1500))
        .with_raw(json!({"error":{"message":"slow"}}));
    let events = vec![
        Ok(StreamEvent::TextDelta {
            text: "partial".into(),
        }),
        Ok(StreamEvent::ToolCallDelta {
            index: 0,
            id: Some("call_1".into()),
            name: Some("f".into()),
            arguments_delta: "{\"a\":".into(),
        }),
        Err(error),
    ];
    let err = collect_chat(stream_of(events)).await.unwrap_err();
    // The stream error is returned verbatim (code/message/retry metadata intact);
    // the partially accumulated text/tool call are dropped with the Result.
    assert_eq!(err.code, ErrorCode::RateLimit);
    assert_eq!(err.message, "slow down");
    assert!(err.retryable);
    assert_eq!(err.retry_after_ms, Some(1500));
    assert_eq!(err.provider.as_deref(), Some("openai"));
    assert_eq!(err.status, Some(429));
    assert_eq!(err.raw, Some(json!({"error":{"message":"slow"}})));

    // An error as the very first item is propagated the same way.
    let err = collect_chat(stream_of(vec![Err(LlmError::new(
        ErrorCode::Timeout,
        "timed out",
    ))]))
    .await
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::Timeout);
    assert_eq!(err.message, "timed out");
    assert!(!err.retryable);
}

#[tokio::test]
async fn assistant_message_from_keeps_text_and_tools_but_drops_reasoning() {
    let response = ChatResponse {
        content: "answer".into(),
        reasoning: "thought that is not persisted".into(),
        tool_calls: vec![ToolCall {
            id: "call_1".into(),
            name: "apply".into(),
            arguments: "{}".into(),
        }],
        finish_reason: Some(FinishReason::ToolCalls),
        usage: None,
    };
    let message = assistant_message_from(&response);
    assert_eq!(message.role, Role::Assistant);
    assert_eq!(message.name, None);
    assert_eq!(message.tool_call_id, None);
    assert_eq!(message.content, vec![ContentPart::text("answer")]);
    assert_eq!(message.tool_calls, response.tool_calls);
    assert_eq!(message.text_content(), "answer");
    // OBSERVATION/BUG: the doc comment says "Appends the streamed reasoning/text
    // content to the assistant history", but `reasoning` is not carried into the
    // message at all (only `content` and `tool_calls` are copied).
    assert!(
        !message.content.iter().any(|part| match part {
            ContentPart::Text { text } => text.contains("thought"),
            ContentPart::ImageUrl { .. } => false,
        }),
        "reasoning should not leak into message content"
    );
    roundtrip(&message);

    // Reasoning-only response → empty message content (the reasoning is lost).
    let reasoning_only = ChatResponse {
        content: String::new(),
        reasoning: "only a thought".into(),
        ..ChatResponse::default()
    };
    let message = assistant_message_from(&reasoning_only);
    assert!(message.content.is_empty());
    assert!(message.tool_calls.is_empty());
    assert_eq!(message.text_content(), "");
    assert_eq!(message.role, Role::Assistant);

    // Empty response → empty assistant message.
    let message = assistant_message_from(&ChatResponse::default());
    assert!(message.content.is_empty());
    assert!(message.tool_calls.is_empty());
    assert_eq!(message.tool_call_id, None);
    assert_eq!(message.name, None);

    // Tool-calls-only response → empty content + copied tool calls.
    let tool_only = ChatResponse {
        tool_calls: vec![ToolCall {
            id: "c".into(),
            name: "n".into(),
            arguments: "{}".into(),
        }],
        ..ChatResponse::default()
    };
    let message = assistant_message_from(&tool_only);
    assert!(message.content.is_empty());
    assert_eq!(message.tool_calls, tool_only.tool_calls);
    roundtrip(&message);
}

// ---------------------------------------------------------------------------
// ProviderAdapter default methods
// ---------------------------------------------------------------------------

struct DummyAdapter;

#[async_trait(?Send)]
impl ProviderAdapter for DummyAdapter {
    fn id(&self) -> &str {
        "dummy"
    }

    async fn chat_stream(&self, _request: ChatRequest) -> Result<ChatStream, LlmError> {
        Err(LlmError::new(ErrorCode::Other, "unused"))
    }
}

#[tokio::test]
async fn provider_adapter_default_methods_report_unsupported() {
    let adapter = DummyAdapter;
    assert_eq!(adapter.id(), "dummy");

    // Default `list_models` returns `LlmError::unsupported("list_models")`.
    let err = adapter.list_models().await.unwrap_err();
    assert_eq!(err.code, ErrorCode::UnsupportedCapability);
    assert_eq!(err.message, "provider does not support capability: list_models");
    assert!(!err.retryable);
    assert_eq!(err.retry_after_ms, None);
    assert_eq!(err.provider, None);
    assert_eq!(err.status, None);
    assert_eq!(err.raw, None);
    assert_eq!(
        err.to_string(),
        "UnsupportedCapability: provider does not support capability: list_models"
    );

    // Default `probe` names the requested model in its message.
    let err = adapter.probe("some-model").await.unwrap_err();
    assert_eq!(err.code, ErrorCode::UnsupportedCapability);
    assert_eq!(
        err.message,
        "provider does not support capability probing for model: some-model"
    );
    assert!(!err.retryable);
    assert_eq!(err.provider, None);

    // The required method is the one the test adapter implements.
    let err = adapter
        .chat_stream(ChatRequest::default())
        .await
        .err()
        .expect("dummy adapter returns an error");
    assert_eq!(err.code, ErrorCode::Other);
    assert_eq!(err.message, "unused");
}
