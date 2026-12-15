# RFC-0003: 统一 LLM 模型接入层（首发 DeepSeek）

- 状态：已接受，P0 已实现统一 API + OpenAI 兼容/DeepSeek 适配器（mock 契约测试）
- 日期：2026-12-15
- 详见：仓库根目录 `MODEL_LAYER.md`、`DECISIONS.md`。

## 摘要

- 四类通道（内置本地 wgpu 运行时、本地推理服务器、远程 API、自托管 Gateway）统一到 `nx_llm_api::ProviderAdapter`。
- 流式事件：`TextDelta` / `ReasoningDelta` / `ToolCallDelta` / `ToolCallDone` / `Usage` / `Finish`；流项为 `Result<StreamEvent, LlmError>`。
- 错误统一为 `ErrorCode`（Auth/Quota/RateLimit/ContextLength/ContentFilter/InvalidRequest/UnsupportedCapability/ProviderUnavailable/Timeout/Cancelled/StreamInterrupted/ToolParse/SchemaValidation/NotFound/Other）+ 可重试标志、Retry-After、provider/status/raw。
- **不静默降级**：请求了适配器不支持的参数/能力（例如 DeepSeek 的 `json_schema`、`reasoning_effort`、`seed`、`top_k`）时，在发请求前返回 `UnsupportedCapability`；路由器（后续）决定显式 fallback。

## 首发 Tier-1：DeepSeek

- 官方 OpenAI 兼容端点：`OpenAiCompatProvider::deepseek(api_key)`，默认 `base_url = https://api.deepseek.com`，路径 `/chat/completions`，`Authorization: Bearer`。
- 模型 ID 不写死在适配器；由目录/调用方给出（当前官方为 `deepseek-chat` / `deepseek-reasoner` 一类；以官方现行文档与目录为准）。
- DeepSeek 适配器能力配置：`supports_json_schema=false`、`supports_reasoning_effort=false`、`supports_top_k=false`、`supports_seed=false`；思考内容由模型选择（`reasoner`）决定，流式 `reasoning_content` 映射为 `ReasoningDelta`，与 `TextDelta` 分离；推理 token 计入 `Usage.reasoning_tokens`（若提供）；缓存命中从 `prompt_cache_hit_tokens` 或 `prompt_tokens_details.cached_tokens` 映射。
- 流式解析（SSE）：
  - `choices[0].delta.content` → `TextDelta`；`reasoning_content`/`reasoning` → `ReasoningDelta`；
  - `tool_calls[]`（index/id/function.name/function.arguments 分片）→ `ToolCallDelta`；`collect_chat` 负责拼接与生成 `ToolCall`（id 缺失时生成 `call_<index>`）；
  - `finish_reason`（stop/length/tool_calls/content_filter/其它）→ `Finish`；
  - `usage`（含 reasoning/cached 细节）→ `Usage`；
  - `[DONE]` 正常结束；流在未见 finish/`[DONE]` 时 EOF 或传输错误 → `StreamInterrupted`（可重试）；HTTP 200 流内 `{"error": ...}` → 映射错误并终止。
- HTTP 错误映射：401/403 Auth；402 Quota（DeepSeek 余额不足）；429 RateLimit（retryable，解析 Retry-After 秒）；400 含 context length 语义 → ContextLength；413 ContextLength；404 NotFound；408 Timeout；5xx ProviderUnavailable（retryable）；其余 Other；`raw` 保留 provider 响应。
- 请求映射：messages（system/user/assistant/tool；assistant tool_calls；content 多段/图片；tool 结果字符串）、tools（function JSON Schema）、tool_choice（auto/none/required/specific）、response_format（text/json_object/json_schema）、采样参数（temperature/top_p/max_tokens/stop/presence/frequency，按配置支持 top_k/seed）、`stream: true`；`stream_options.include_usage` 可配置（默认关，兼容多数端点）。
- 兼容性：同一适配器用于任何 OpenAI 兼容端点（OpenAI、Ollama、llama.cpp server、vLLM、LM Studio、OpenRouter 等）；通过 `OpenAiCompatConfig`（base_url、auth 样式、额外头、能力标志、max_tokens 字段名）配置。

## 契约测试（CI）

文件：`crates/nx_llm_provider_openai/tests/provider_conformance.rs`。

- 本地 mock HTTP 服务器（127.0.0.1 临时端口）断言：请求路径/头部/JSON body；SSE 解析（reasoning、文本、工具分片、finish、usage）；工具调用拼接；HTTP 402/429/400/401/503 映射与 Retry-After；请求映射；不支持能力显式拒绝；中断流错误；带 finish 无 [DONE] 可接受；流内 error 事件；`/models` 列表解析。
- 不需要真实 API key、不访问外网。

## 下一步

- 模型目录/角色/路由（`nx_llm_catalog`/`nx_llm_router`）：能力探测、`local-first` 策略、fallback 记录、成本/预算账本、Record/Replay。
- Gateway（`nx_gateway`）：DeepSeek 密钥保管、浏览器/Studio 调用、审计；OpenAI 兼容入口。
- Anthropic Messages、Gemini、Azure 适配器（P1）。
- mock 适配器/交互式工具循环与 Studio 端到端演示（P0）。
- 本地 wgpu 推理运行时（`nx_llm_compute`）在 Bevy Render World 中共享 RenderDevice（见 RFC-0004/后续）。
