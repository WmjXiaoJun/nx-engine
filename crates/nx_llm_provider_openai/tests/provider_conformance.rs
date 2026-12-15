//! Provider conformance tests against a local mock HTTP server.
//!
//! These tests are the seed of the provider contract suite: streaming,
//! reasoning separation, tool-call assembly, request mapping, HTTP error
//! mapping and explicit rejection of unsupported capabilities.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use nx_llm_api::*;
use nx_llm_provider_openai::{OpenAiCompatConfig, OpenAiCompatProvider};
use serde_json::{Value, json};

struct Captured {
    request_line: String,
    headers: String,
    body: String,
}

struct MockServer {
    base_url: String,
    captured: Receiver<Captured>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockServer {
    fn new(status: u16, headers: Vec<(String, String)>, body: Vec<u8>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            // Wait up to 5 seconds for one connection.
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break Some(stream),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        if std::time::Instant::now() > deadline {
                            break None;
                        }
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break None,
                }
            };
            let Some(mut stream) = stream else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            let _ = reader.read_line(&mut request_line);
            let mut request_headers = String::new();
            let mut content_length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if line == "\r\n" {
                    break;
                }
                if let Some(rest) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    content_length = rest.trim().parse().unwrap_or(0);
                }
                request_headers.push_str(&line);
            }
            let mut request_body = vec![0u8; content_length];
            let _ = reader.read_exact(&mut request_body);
            let _ = tx.send(Captured {
                request_line,
                headers: request_headers,
                body: String::from_utf8_lossy(&request_body).to_string(),
            });

            let reason = if status == 200 { "OK" } else { "Error" };
            let mut response = String::new();
            response.push_str(&format!("HTTP/1.1 {status} {reason}\r\n"));
            response.push_str("Connection: close\r\n");
            let mut has_content_type = false;
            for (name, value) in &headers {
                if name.eq_ignore_ascii_case("content-type") {
                    has_content_type = true;
                }
                response.push_str(&format!("{name}: {value}\r\n"));
            }
            if !has_content_type {
                response.push_str("Content-Type: text/event-stream\r\n");
            }
            response.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        });
        Self {
            base_url: format!("http://{addr}"),
            captured: rx,
            handle: Some(handle),
        }
    }

    fn captured(&self) -> Captured {
        self.captured
            .recv_timeout(Duration::from_secs(5))
            .expect("mock server did not receive a request")
    }

    fn base_url(&self) -> &str {
        &self.base_url
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        // The mock loop has a 5 second accept timeout; avoid blocking the test
        // teardown if no request was made.
        if let Some(handle) = self.handle.take() {
            if !handle.is_finished() {
                // Detach; process teardown reaps it.
                drop(handle);
            }
        }
    }
}

fn sse(lines: &[&str]) -> Vec<u8> {
    let mut body = String::new();
    for line in lines {
        body.push_str("data: ");
        body.push_str(line);
        body.push_str("\n\n");
    }
    body.into_bytes()
}

fn sse_with_done(lines: &[&str]) -> Vec<u8> {
    let mut all = lines.to_vec();
    all.push("[DONE]");
    sse(&all)
}

fn deepseek_provider(base_url: &str) -> OpenAiCompatProvider {
    OpenAiCompatProvider::new(OpenAiCompatConfig {
        id: "deepseek".to_string(),
        base_url: base_url.to_string(),
        api_key: Some("test-key".to_string()),
        supports_json_schema: false,
        supports_reasoning_effort: false,
        supports_seed: false,
        ..Default::default()
    })
    .unwrap()
}

fn simple_request() -> ChatRequest {
    ChatRequest {
        model: "deepseek-chat".to_string(),
        messages: vec![Message::user("hi")],
        ..Default::default()
    }
}

#[tokio::test]
async fn deepseek_stream_separates_reasoning_text_finish_and_usage() {
    let body = sse_with_done(&[
        r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":null,"reasoning_content":"Let me"},"finish_reason":null}]}"#,
        r#"{"choices":[{"index":0,"delta":{"content":"","reasoning_content":" think"},"finish_reason":null}]}"#,
        r#"{"choices":[{"index":0,"delta":{"content":"Hello"},"finish_reason":null}]}"#,
        r#"{"choices":[{"index":0,"delta":{"content":"!"},"finish_reason":"stop"}]}"#,
        r#"{"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":5,"total_tokens":15,"prompt_cache_hit_tokens":4,"completion_tokens_details":{"reasoning_tokens":3}}}"#,
    ]);
    let server = MockServer::new(200, vec![], body);
    let provider = deepseek_provider(&server.base_url());
    let stream = provider.chat_stream(simple_request()).await.unwrap();
    let response = collect_chat(stream).await.unwrap();

    assert_eq!(response.reasoning, "Let me think");
    assert_eq!(response.content, "Hello!");
    assert_eq!(response.finish_reason, Some(FinishReason::Stop));
    let usage = response.usage.unwrap();
    assert_eq!(usage.input_tokens, Some(10));
    assert_eq!(usage.output_tokens, Some(5));
    assert_eq!(usage.reasoning_tokens, Some(3));
    assert_eq!(usage.cached_input_tokens, Some(4));

    let captured = server.captured();
    assert!(captured.request_line.starts_with("POST /chat/completions"));
    let headers = captured.headers.to_ascii_lowercase();
    assert!(headers.contains("authorization: bearer test-key"));
    assert!(headers.contains("content-type: application/json"));
}

#[tokio::test]
async fn deepseek_stream_assembles_streamed_tool_calls() {
    let body = sse_with_done(&[
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_abc","type":"function","function":{"name":"apply","arguments":""}}]},"finish_reason":null}]}"#,
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"revision\":"}}]},"finish_reason":null}]}"#,
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"7}"}}]},"finish_reason":null}]}"#,
        r#"{"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}"#,
    ]);
    let server = MockServer::new(200, vec![], body);
    let provider = deepseek_provider(&server.base_url());
    let stream = provider.chat_stream(simple_request()).await.unwrap();
    let response = collect_chat(stream).await.unwrap();

    assert_eq!(response.content, "");
    assert_eq!(response.tool_calls.len(), 1);
    let call = &response.tool_calls[0];
    assert_eq!(call.id, "call_abc");
    assert_eq!(call.name, "apply");
    assert_eq!(call.arguments, "{\"revision\":7}");
    assert_eq!(response.finish_reason, Some(FinishReason::ToolCalls));
    let _ = server.captured();
}

async fn expect_http_error(status: u16, headers: Vec<(String, String)>, body: &str) -> LlmError {
    let server = MockServer::new(status, headers, body.as_bytes().to_vec());
    let provider = deepseek_provider(&server.base_url());
    let error = provider
        .chat_stream(simple_request())
        .await
        .err()
        .expect("expected HTTP error");
    let _ = server.captured();
    error
}

#[tokio::test]
async fn http_errors_map_to_normalized_codes() {
    let quota = expect_http_error(
        402,
        vec![],
        r#"{"error":{"message":"Insufficient Balance","type":"unknown_error","code":"invalid_request_error"}}"#,
    )
    .await;
    assert_eq!(quota.code, ErrorCode::Quota);
    assert_eq!(quota.status, Some(402));
    assert!(!quota.retryable);
    assert_eq!(quota.provider.as_deref(), Some("deepseek"));
    assert!(quota.raw.is_some());

    let rate = expect_http_error(
        429,
        vec![("Retry-After".to_string(), "3".to_string())],
        r#"{"error":{"message":"Rate limit reached","type":"rate_limit_error"}}"#,
    )
    .await;
    assert_eq!(rate.code, ErrorCode::RateLimit);
    assert!(rate.retryable);
    assert_eq!(rate.retry_after_ms, Some(3000));

    let context = expect_http_error(
        400,
        vec![],
        r#"{"error":{"message":"This model's maximum context length is 65536 tokens. However, you requested 80000 tokens.","type":"invalid_request_error"}}"#,
    )
    .await;
    assert_eq!(context.code, ErrorCode::ContextLength);

    let auth = expect_http_error(
        401,
        vec![],
        r#"{"error":{"message":"Authentication Fails","type":"authentication_error"}}"#,
    )
    .await;
    assert_eq!(auth.code, ErrorCode::Auth);
    assert!(!auth.retryable);

    let unavailable = expect_http_error(503, vec![], "upstream overloaded").await;
    assert_eq!(unavailable.code, ErrorCode::ProviderUnavailable);
    assert!(unavailable.retryable);
}

#[tokio::test]
async fn request_mapping_matches_openai_wire_format() {
    let body = sse_with_done(&[
        r#"{"choices":[{"index":0,"delta":{"content":"ok"},"finish_reason":"stop"}]}"#,
    ]);
    let server = MockServer::new(200, vec![], body);
    let provider = deepseek_provider(&format!("{}/v1", server.base_url()));

    let request = ChatRequest {
        model: "deepseek-chat".to_string(),
        messages: vec![
            Message::system("be terse"),
            Message::user("apply the change"),
            Message {
                role: Role::Assistant,
                name: None,
                content: vec![],
                tool_call_id: None,
                tool_calls: vec![ToolCall {
                    id: "call_1".to_string(),
                    name: "apply".to_string(),
                    arguments: "{\"ops\":[]}".to_string(),
                }],
            },
            Message::tool("call_1", "{\"ok\":true}"),
        ],
        tools: vec![ToolSpec {
            name: "apply".to_string(),
            description: "apply a command batch".to_string(),
            parameters: json!({"type":"object","properties":{"ops":{"type":"array"}}}),
        }],
        tool_choice: Some(ToolChoice::Auto),
        response_format: Some(ResponseFormat::JsonObject),
        sampling: Sampling {
            temperature: Some(0.2),
            top_p: Some(0.9),
            top_k: None,
            max_tokens: Some(128),
            stop: vec!["END".to_string()],
            seed: None,
            presence_penalty: Some(0.1),
            frequency_penalty: Some(0.2),
        },
        reasoning: None,
        metadata: None,
    };

    let stream = provider.chat_stream(request).await.unwrap();
    let response = collect_chat(stream).await.unwrap();
    assert_eq!(response.content, "ok");

    let captured = server.captured();
    assert!(
        captured.request_line.starts_with("POST /v1/chat/completions"),
        "unexpected request line: {}",
        captured.request_line
    );
    let body: Value = serde_json::from_str(&captured.body).unwrap();
    assert_eq!(body["model"], "deepseek-chat");
    assert_eq!(body["stream"], true);
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(body["messages"][0]["content"], "be terse");
    assert_eq!(body["messages"][1]["content"], "apply the change");
    assert_eq!(body["messages"][2]["role"], "assistant");
    assert_eq!(body["messages"][2]["tool_calls"][0]["id"], "call_1");
    assert_eq!(
        body["messages"][2]["tool_calls"][0]["function"]["name"],
        "apply"
    );
    assert_eq!(body["messages"][3]["role"], "tool");
    assert_eq!(body["messages"][3]["tool_call_id"], "call_1");
    assert_eq!(body["messages"][3]["content"], "{\"ok\":true}");
    assert_eq!(body["tools"][0]["type"], "function");
    assert_eq!(body["tools"][0]["function"]["name"], "apply");
    assert_eq!(body["tools"][0]["function"]["parameters"]["type"], "object");
    assert_eq!(body["tool_choice"], "auto");
    assert_eq!(body["response_format"]["type"], "json_object");
    assert!((body["temperature"].as_f64().unwrap() - 0.2).abs() < 1e-6);
    assert!((body["top_p"].as_f64().unwrap() - 0.9).abs() < 1e-6);
    assert_eq!(body["max_tokens"], 128);
    assert_eq!(body["stop"][0], "END");
    assert!((body["presence_penalty"].as_f64().unwrap() - 0.1).abs() < 1e-6);
    assert!((body["frequency_penalty"].as_f64().unwrap() - 0.2).abs() < 1e-6);
    assert!(body.get("top_k").is_none());
    assert!(body.get("stream_options").is_none());
}

#[tokio::test]
async fn deepseek_rejects_unsupported_requested_capabilities() {
    let provider = deepseek_provider("http://127.0.0.1:9");

    let mut request = simple_request();
    request.response_format = Some(ResponseFormat::JsonSchema {
        name: "scene_patch".to_string(),
        schema: json!({"type":"object"}),
        strict: Some(true),
    });
    let error = provider
        .chat_stream(request)
        .await
        .err()
        .expect("json_schema must be rejected");
    assert_eq!(error.code, ErrorCode::UnsupportedCapability);

    let mut request = simple_request();
    request.reasoning = Some(ReasoningConfig {
        effort: Some(ReasoningEffort::High),
        max_tokens: None,
    });
    let error = provider
        .chat_stream(request)
        .await
        .err()
        .expect("reasoning_effort must be rejected");
    assert_eq!(error.code, ErrorCode::UnsupportedCapability);

    let mut request = simple_request();
    request.sampling.seed = Some(42);
    let error = provider
        .chat_stream(request)
        .await
        .err()
        .expect("seed must be rejected");
    assert_eq!(error.code, ErrorCode::UnsupportedCapability);

    let mut request = simple_request();
    request.sampling.top_k = Some(40);
    let error = provider
        .chat_stream(request)
        .await
        .err()
        .expect("top_k must be rejected");
    assert_eq!(error.code, ErrorCode::UnsupportedCapability);
}

#[tokio::test]
async fn generic_openai_compatible_supports_json_schema() {
    let body = sse_with_done(&[
        r#"{"choices":[{"index":0,"delta":{"content":"{}"},"finish_reason":"stop"}]}"#,
    ]);
    let server = MockServer::new(200, vec![], body);
    let provider = OpenAiCompatProvider::new(OpenAiCompatConfig {
        id: "openai-compatible".to_string(),
        base_url: server.base_url().to_string(),
        api_key: Some("sk-test".to_string()),
        ..Default::default()
    })
    .unwrap();
    let mut request = simple_request();
    request.response_format = Some(ResponseFormat::JsonSchema {
        name: "result".to_string(),
        schema: json!({"type":"object","properties":{"ok":{"type":"boolean"}}}),
        strict: Some(true),
    });
    let stream = provider.chat_stream(request).await.unwrap();
    let response = collect_chat(stream).await.unwrap();
    assert_eq!(response.content, "{}");
    let captured = server.captured();
    let body: Value = serde_json::from_str(&captured.body).unwrap();
    assert_eq!(body["response_format"]["type"], "json_schema");
    assert_eq!(body["response_format"]["json_schema"]["name"], "result");
    assert_eq!(body["response_format"]["json_schema"]["strict"], true);
    let headers = captured.headers.to_ascii_lowercase();
    assert!(headers.contains("authorization: bearer sk-test"));
}

#[tokio::test]
async fn truncated_stream_without_finish_is_an_error() {
    let body = sse(&[r#"{"choices":[{"index":0,"delta":{"content":"partial"},"finish_reason":null}]}"#]);
    let server = MockServer::new(200, vec![], body);
    let provider = deepseek_provider(&server.base_url());
    let stream = provider.chat_stream(simple_request()).await.unwrap();
    let error = collect_chat(stream).await.expect_err("truncated stream must error");
    assert_eq!(error.code, ErrorCode::StreamInterrupted);
    assert!(error.retryable);
    let _ = server.captured();
}

#[tokio::test]
async fn stream_with_finish_but_without_done_marker_is_accepted() {
    let body = sse(&[
        r#"{"choices":[{"index":0,"delta":{"content":"done"},"finish_reason":"stop"}]}"#,
    ]);
    let server = MockServer::new(200, vec![], body);
    let provider = deepseek_provider(&server.base_url());
    let stream = provider.chat_stream(simple_request()).await.unwrap();
    let response = collect_chat(stream).await.unwrap();
    assert_eq!(response.content, "done");
    assert_eq!(response.finish_reason, Some(FinishReason::Stop));
    let _ = server.captured();
}

#[tokio::test]
async fn mid_stream_error_event_is_surfaced() {
    let body = sse(&[
        r#"{"error":{"message":"Rate limit reached for requests","code":"rate_limit_exceeded"}}"#,
    ]);
    let server = MockServer::new(200, vec![], body);
    let provider = deepseek_provider(&server.base_url());
    let stream = provider.chat_stream(simple_request()).await.unwrap();
    let error = collect_chat(stream).await.expect_err("mid-stream error must surface");
    assert_eq!(error.code, ErrorCode::RateLimit);
    assert!(error.retryable);
    let _ = server.captured();
}

#[tokio::test]
async fn list_models_parses_openai_shape() {
    let server = MockServer::new(
        200,
        vec![("Content-Type".to_string(), "application/json".to_string())],
        br#"{"object":"list","data":[{"id":"deepseek-chat"},{"id":"deepseek-reasoner"}]}"#.to_vec(),
    );
    let provider = deepseek_provider(&format!("{}/v1", server.base_url()));
    let models = provider.list_models().await.unwrap();
    let ids: Vec<_> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec!["deepseek-chat", "deepseek-reasoner"]);
    let captured = server.captured();
    assert!(captured.request_line.starts_with("GET /v1/models"));
}
