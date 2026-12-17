# 模型接入层设计：本地 + 市面主流 LLM 全覆盖

- 日期：2026-12-15
- 关系：`DESIGN_V3.md` §6 的展开与修正。**引擎支持的不只是本地 wgpu 推理**；本地推理（wgpu/原生/浏览器）和市面上的主流云端/本地服务商，都通过**同一个统一的 LLM 接口**接入；模型、提供商、协议都是可插拔的，不是写死在引擎里的。
- 一句话：**一套统一 API（chat / reasoning / tools / structured output / embeddings / multimodal / speech），多条接入通道（内置 wgpu 本地推理、本地推理服务器、远程 API）、一个可配置的路由与能力协商层。**

## 0. "支持所有主流模型"的定义（避免空话）

"支持"分三层，缺一不可：

1. **协议层适配**：该提供商的 API 协议有适配器（标准化消息、流、工具调用、推理内容、结构化输出、错误、用量、取消）。OpenAI 兼容协议作为通用底座，覆盖绝大多数；非兼容协议（Anthropic、Gemini、Bedrock 等）写原生适配器。
2. **模型能力协商**：目录里登记该模型的上下文长度、是否支持 tools / JSON Schema / 视觉 / 音频 / 推理模式 / 流式 / 缓存 / 价格等；引擎按能力选择实现路径，**不支持时明确报错或按策略降级并告知，绝不静默**。
3. **契约测试 + 评测**：每个适配器过统一的 conformance 测试（mock SSE/JSON 夹具 + 可选真实 API 冒烟）；关键模型过引擎任务集（工具调用成功率、结构化输出、延迟/成本），结果决定"第一方支持"等级。

支持等级（在 `nx models list` / 文档里自动标注）：
- **Tier 1（第一方）**：适配器 + 真实模型评测进 CI/发布矩阵，功能按能力标注；
- **Tier 2（协议兼容）**：走 OpenAI 兼容通用适配器，可用但未逐项评测（自填 base_url/model 即可接入）；
- **Tier 3（社区/插件）**：通过 Provider 插件接口接入，引擎不背书。

这样"覆盖所有主流"是可验证的：OpenAI 兼容协议 + 主要原生协议 = 几乎覆盖市面全部商用 API；本地开放权重模型由 ① 内置 wgpu 运行时支持的架构 ② 本地推理服务器适配器（Ollama/llama.cpp/vLLM…）兜底；新模型/新厂商出现时 = 更新目录（多数情况无需改代码）或写一个适配器/插件。

## 1. 接入通道（四类，统一到一层接口之下）

| 通道 | 覆盖对象 | 接入方式 | 备注 |
|---|---|---|---|
| **A. 内置本地运行时（wgpu）** | 开放权重 GGUF 模型（Llama、Qwen、Mistral、Gemma、Phi、DeepSeek 蒸馏版……） | 引擎自己的 WGSL 内核（与渲染共享 RenderDevice）；Native 全量，Web 走 WebGPU 小模型 | 离线/隐私/零 API 成本；浏览器现实范围 0.5B–2B 量化 |
| **B. 本地推理服务器** | Ollama、llama.cpp server、LM Studio、vLLM、SGLang、text-generation-webui 等本地/内网服务 | 原生协议或 OpenAI 兼容协议适配器 + 本地发现 | 用它们覆盖我们内核暂未支持的大模型/MoE/新架构/多模态；同一接口 |
| **C. 远程 API 提供商** | OpenAI、Anthropic、Google Gemini、Azure OpenAI、AWS Bedrock、Vertex AI、Mistral、Cohere、DeepSeek、Qwen/DashScope、智谱 GLM、Moonshot、MiniMax、火山方舟/豆包、百度千帆、腾讯混元、SiliconFlow、OpenRouter、Together、Fireworks、Groq、xAI、Perplexity 等 | 原生适配器 + OpenAI 兼容通用适配器；目录提供预设 | 以各厂商当前官方 API 为准；协议细节变化只改适配器 |
| **D. 引擎 Model Gateway（自托管）** | 浏览器端、团队/多用户部署、需要隐藏密钥或统一审计/限流/路由的场合 | 引擎自带一个 OpenAI 兼容的本地/服务端网关，持有 provider 密钥，供引擎自身、Studio、浏览器与外部 Agent 访问 | 解决 CORS、密钥不下发、配额/审计/缓存/降级；Native 直连或走网关都可 |

本地推理和远程模型在调用方看来**没有区别**：Agent、NPC、Copilot、内容生成、评测只写 `model = "npc_dialogue"` 这样的**逻辑角色**，由路由层决定用哪个通道/模型。

## 2. 统一接口（引擎的 LLM API）

所有通道实现同一组 trait/JSON 协议（Rust 侧 `nx_llm_api` 占位名）：

```rust
// 逻辑模型（角色）而非硬编码厂商
#[derive(Clone)] struct ModelRole(String);

struct ModelCapabilities {
    context_window: u32,
    max_output_tokens: Option<u32>,
    streaming: bool,
    tools: ToolSupport,             // Native / JsonModeFallback / Grammar
    structured_output: StructuredSupport, // JsonSchema / JsonObject / Grammar / PromptFallback
    reasoning: ReasoningSupport,    // None / ExposedThinking / Summary / Budget
    vision: bool, audio_in: bool, audio_out: bool,
    embeddings: Option<u32>, rerank: bool,
    logprobs: bool, seed: bool, prefix_cache: bool,
    pricing: Option<Pricing>,       // 每 1M token，含缓存/推理 token
}

struct ChatRequest {
    model: ModelRole,
    messages: Vec<Message>,        // system/user/assistant/tool；content = text | image | audio | document
    tools: Vec<ToolSpec>,          // JSON Schema，全引擎同一份（来自命令注册表）
    tool_choice: ToolChoice,       // auto/none/required/specific
    response_format: Option<ResponseFormat>, // text/json_object/json_schema
    reasoning: Option<ReasoningConfig>,      // off/low/medium/high 或 token 预算
    sampling: Sampling,            // temperature/top_p/top_k/max_tokens/stop/seed/presence+frequency penalty
    stream: bool,
    metadata: RequestMeta,         // 项目/Agent/会话/审计/追踪标识
}

enum StreamEvent {
    TextDelta(String),
    ReasoningDelta(String),        // 推理/思考内容与最终答案分开
    ToolCallDelta { index: u32, arguments_delta: String, name: Option<String> },
    ToolCallDone { index: u32, call: ToolCall },
    Usage { input_tokens: u32, output_tokens: u32, reasoning_tokens: Option<u32>, cached_tokens: Option<u32> },
    Finish { reason: FinishReason }, // stop / length / tool_calls / content_filter / error
    Error { code: ErrorCode, message: String, retryable: bool, retry_after_ms: Option<u64> },
}

trait ProviderAdapter {
    fn list_models(&self) -> Result<Vec<ModelInfo>>;
    fn probe(&self, model: &str) -> Result<ModelCapabilities>;      // 能力探测/缓存
    fn chat(&self, req: ChatRequest) -> Result<BoxStream<StreamEvent>>;
    fn embedding(&self, req: EmbeddingRequest) -> Result<EmbeddingResponse>;
    fn rerank(&self, req: RerankRequest) -> Result<RerankResponse>;     // 可选
    fn speech(&self, req: SpeechRequest) -> Result<SpeechResponse>;     // TTS，可选
    fn transcribe(&self, req: TranscribeRequest) -> Result<TranscribeResponse>; // STT，可选
    fn image(&self, req: ImageRequest) -> Result<ImageResponse>;       // 图像生成，可选
    fn count_tokens(&self, model: &str, msgs: &[Message], tools: &[ToolSpec]) -> Result<Option<u32>>;
}
```

统一语义要点：
- **消息/内容**：`system/user/assistant/tool`；`content` 支持多段（text/image/audio/document）。各家的 system 位置差异（Anthropic 独立 system、Gemini systemInstruction）由适配器映射。
- **推理模型**（o 系列、Claude extended thinking、Gemini thinking、DeepSeek/Qwen 的思考模式等）：`ReasoningDelta` 与答案分离、可开关/预算；不强迫推理模型先输出 JSON；工具调用里保留推理上下文。思考 token 计入用量/预算。
- **工具调用**：全引擎一份 JSON Schema 工具规范；适配器映射到各家格式（function calling / tool_use / Bedrock toolConfig / Ollama tools / 本地模板 + GBNF）；流式 partial JSON 累积、结束校验失败可重试；tool 结果格式统一。
- **结构化输出**：优先级：原生 JSON Schema > 严格工具调用模拟 > JSON 模式 > 提示词 + 校验重试；本地模型额外可用 **GBNF 约束解码**（从同一 schema 生成）。任何 fallback 都在响应里标注实际方式。
- **采样参数**：各家支持不同（top_k、seed、penalty、stop 等）；不支持的参数明确记录在能力里，引擎按策略忽略并**标注**，不让调用方误以为生效。
- **取消/超时**：统一 `AbortHandle`；流式取消会中断请求并归还配额；重试策略（429/5xx：指数退避 + 抖动，遵循 retry-after；非幂等生成默认不自动重试，或按请求配置）。
- **错误码**：`AUTH`, `RATE_LIMIT`, `QUOTA`, `CONTEXT_LENGTH`, `CONTENT_FILTER`, `INVALID_REQUEST`, `UNSUPPORTED_CAPABILITY`, `PROVIDER_UNAVAILABLE`, `TIMEOUT`, `CANCELLED`, `STREAM_INTERRUPTED`, `TOOL_PARSE`, `SCHEMA_VALIDATION`……统一映射并保留 provider 原始错误。
- **用量/成本**：input/output/reasoning/cached tokens、每请求延迟、TTFT、重试次数；写入账本（按 Agent/会话/项目/模型）。
- **模型列表/探测**：`models list`、`probe`（小请求或元数据探测能力）、目录可离线缓存；启动时按角色校验所需能力（缺能力直接报配置错误，不等到运行时才炸）。

## 3. 本地运行时覆盖（通道 A）

- **格式**：v0 以 **GGUF** 为主（生态最广、量化最全）；后续通过 loader trait 支持 HF safetensors（`config.json` + 权重）、ONNX（视觉/嵌入）等。本地推理服务器可直接覆盖暂未支持格式。
- **架构适配器**：共享 transformer 模板（tokenizer、embedding、norm、attention、RoPE/RoPE scaling、MLP/SwiGLU、LM head、GQA），按家族给差异。目标覆盖：
  - 稠密：Llama 2/3.x、Qwen2/2.5/3（含 thinking 模式）、Mistral、Gemma 2/3、Phi-3/4、DeepSeek（蒸馏版/R1 蒸馏）、GLM-4、Yi、InternLM、MiniCPM、Command-R、Falcon 等；
  - MoE：Mixtral、Qwen-MoE、DeepSeek-MoE（专家路由、显存分片/offload；较复杂，P2 起逐步支持；之前走本地服务器通道）；
  - 多模态 VLM：Qwen-VL、LLaVA、InternVL、Gemma 3n、Pixtral（视觉编码器走 wgpu，P2+）；
  - 不承诺"第一天所有新架构"；新增 = adapter + 目录项 + 对齐测试（greedy 输出对比 llama.cpp）。
- **量化**：`Q4_0 / Q4_K / Q5_K / Q6_K / Q8_0 / IQ*`（按优先级逐步支持），F16/BF16/F32 参考；反量化融合；f32 累加基线，f16/subgroups 作为探测到的加速路径；KV cache 可量化。Web 端遵守 WebGPU 默认 limits 分片。
- **tokenizer / chat template / tool 格式**：GGUF 元数据驱动 BPE/SentencePiece；受限 Jinja 子集或内置家族模板；每个家族的工具调用约定（Hermes/Llama/Qwen/Mistral 等）可扩展；**渲染后与 llama.cpp/官方模板做 golden 对比**。
- **能力**：流式、停止/取消、KV 前缀缓存、分页 KV、连续批处理（P2）、embedding、rerank（小模型）、理解（视觉/音频后续）；本地模型不支持工具原生格式时用 GBNF 兜底。
- **浏览器**：内置运行时跑 WebGPU 小模型（Qwen2.5-0.5B/1.5B 级）；需要更大本地模型时连本地 Gateway/本地推理服务器（用户授权后允许访问 localhost/内网），或走远程 API。
- **可选本地加速后端**（native）：llama.cpp / Ollama / vLLM 等本地服务器（通道 B），以及后续评估的 CPU 后备（小模型/无 GPU 环境），都实现同一 `ProviderAdapter`；调用方无感。

## 4. 远程提供商协议适配

| 协议 | 代表 | 适配要点 |
|---|---|---|
| OpenAI Chat Completions | OpenAI、Azure OpenAI、Ollama、vLLM、LM Studio、llama.cpp server、DeepSeek、Qwen/DashScope 兼容端点、智谱、Moonshot、MiniMax、SiliconFlow、OpenRouter、Together、Fireworks、Groq、xAI、Perplexity 等大量兼容端点 | 基础适配器；base_url + 认证头 + 模型 ID 即可接新端点；兼容差异用配置修正（如 `reasoning_content` 字段、developer/system 角色、tools 格式） |
| OpenAI Responses API | OpenAI 新接口 | 独立适配器（原生状态/工具/多模态/推理）；与 Chat Completions 二选一可配 |
| Anthropic Messages | Claude 系列 | system 独立、content blocks、tool_use/tool_result、extended thinking、prompt caching、vision |
| Google Gemini generateContent | Gemini 系列 | parts/functionDeclarations、systemInstruction、thinking、视觉/音频、files API；另有 OpenAI 兼容端点可作备选 |
| AWS Bedrock Converse | Bedrock 上的多厂商模型 | 统一 Converse 消息/工具/流；SigV4/凭证链；模型 ID 目录 |
| Vertex AI | Gemini/第三方模型 | Google 认证/区域；原生或 OpenAI 兼容端点 |
| Azure OpenAI / Foundry | Azure 托管模型 | 部署名 vs 模型名、api-version、Entra ID 认证、区域端点 |
| 其他原生协议 | Mistral、Cohere、火山方舟、百度千帆、腾讯混元等 | 优先走其 OpenAI 兼容端点；没有则写薄适配器 |
| 本地服务器 | Ollama（原生+OpenAI 兼容）、llama.cpp server、vLLM、SGLang、LM Studio | 本地发现（默认端口探测，可关）、模型标签、并发/排队语义 |

- 所有远程适配器都必须处理：流式 SSE/分块解析、reasoning 字段、工具调用流式参数、usage、错误体、限流/重试、超时、取消、内容过滤；
- 认证：`Authorization: Bearer`、`x-api-key`、`api-key`、AWS SigV4、Google OAuth/service account 等；**密钥只来自密钥库/环境变量/Gateway**，不进项目文件；
- 区域/数据驻留、零数据保留/不训练标志、代理（HTTP_PROXY）可作为 provider 配置项；
- "模型 ID 目录"随目录数据更新（内置快照 + 可刷新 + 用户自定义），不把模型名写死在代码里。

## 5. 模型目录、角色与路由

配置文件（`project.toml` / 用户级 settings）：
```toml
[llm]
default_role = "authoring"

[llm.roles]
npc_dialogue = { candidates = ["local/qwen2.5-1.5b-instruct", "deepseek/deepseek-chat"], policy = "local-first", max_cost_usd_per_call = 0.01 }
authoring    = { candidates = ["anthropic/claude-sonnet-*", "openai/gpt-*", "local/qwen2.5-7b"], policy = "cloud-allowed" }
vision       = { candidates = ["google/gemini-*"], policy = "cloud-allowed", requires = ["vision"] }
```

路由逻辑：
- **候选链 + 策略**：`local-only` / `cloud-allowed` / `provider allowlist` / `cost cap` / `latency cap` / `require(capability)`；按顺序尝试并**记录实际使用的模型与降级/回退原因**（响应元数据 + 审计）。
- **能力校验**：角色所需能力（tools/json/vision/reasoning/context）不满足 → 启动/调用直接报 `UNSUPPORTED_CAPABILITY`，不静默换模型；显式配置 fallback 才切换。
- **预算**：每 Agent/会话/项目/时间窗的成本、token、并发、延迟预算；超限熔断/降级/排队；本地推理计入 GPU 时间而非 API 费用。
- **缓存**：上下文前缀缓存（provider 原生/本地 KV 前缀）、确定性响应缓存（评测/测试）、embedding 缓存；缓存键含 model/provider/版本/参数/seed。
- **Record/Replay**：记录实际模型、provider、版本、参数、token 流（或完整响应），回放不依赖网络/GPU；评测与回归用。
- **Pin**：任务/测试可 pin 到精确模型版本或本地模型文件 hash；发布构建锁定目录版本。

## 6. 密钥、Gateway、浏览器与多用户

- **密钥存放**：Native 用系统密钥链（Windows Credential Manager / macOS Keychain / libsecret）或环境变量；**永不写入工程文件、日志、场景、评测记录**。日志与遥测自动脱敏。
- **浏览器**：不默认把 API Key 放前端；通过 `nx serve --gateway`（本机或团队部署）提供 OpenAI 兼容端点，浏览器/Studio 访问 Gateway，Gateway 持有全部密钥并做鉴权（token）、限流、配额、审计、缓存、路由。需要直连某些 provider 时仅在用户显式同意下浏览器内存持有 key（不落盘），并提示 CORS/泄露风险。
- **Gateway**：一个轻量服务（可嵌入 `nx serve`），同时解决：CORS、密钥隐藏、跨设备共享模型、团队/多用户计费与权限、离线/内网模型聚合、日志审计、provider 故障切换。它也是给外部 Agent（MCP/CLI）与 Web 客户端统一接入点。
- **多用户/托管**：服务端配置 provider，客户端只知角色；按用户/租户限额；数据策略（是否允许云、是否允许记录）由服务端策略强制。
- **插件/供应商扩展**：`ProviderAdapter` 插件 SDK（Rust/WASM 插件均可？native 优先）；YAML/TOML 声明式 OpenAI 兼容端点接入（新聚合器/自建服务零代码接入）；第三方适配器需过 conformance 测试并可被项目禁用。

## 7. 契约测试与评测（保证"适配"不是嘴上说说）

- **Conformance（每个适配器）**：mock 服务器（录制/构造 SSE、JSON、错误、限流、中途断流）+ 可选真实 API 冒烟（CI secrets 可选，失败只告警）；测试：流式拼接、工具调用（含流式参数）、结构化输出、reasoning 分离、多模态输入、usage、取消、超时/重试、错误映射、认证。
- **目录健康检查**：`nx models probe` 对所有角色候选做能力探测并缓存；`nx models doctor` 给出配置问题与修复建议。
- **模型评测**：引擎任务集（对话、工具调用、结构化场景编辑、代码生成/修复、视觉理解）在模型矩阵上跑，记录成功率/轮次/延迟/成本；用于给用户推荐角色候选和标注 Tier。
- **回归门禁**：任何适配器/目录/引擎升级都要过 mock conformance + 离线 replay 评测；真实模型评测按周/发布前跑。
- **本地模型对齐**：每个 arch + 量化类型与 llama.cpp 做 greedy token 一致率（≥95%）与 logits 误差测试；chat template / tool render 做字符串 golden。

## 8. 可观测性、成本与治理

- 每请求记录：provider/model/role、路由命中与 fallback、TTFT、总耗时、输入/输出/推理/缓存 token、成本、重试/限流、错误码；导出 OpenTelemetry/trace 与 JSON 账本。
- 成本：价目表（目录维护，可覆盖），按角色/Agent/项目汇总；预算阈值告警/熔断；本地推理只计 GPU 时间。
- 隐私/合规：项目数据策略（local-only / 云白名单 / 禁止训练/零留存偏好）；出网白名单；敏感字段脱敏；审计日志（谁/角色/模型/命令/结果）；内容安全 hook；模型/供应商条款与许可证提示（不打包第三方权重、不代用户接受条款）。
- 模型输出永远视为不可信：工具权限、事务、回滚、沙箱照旧。

## 9. 路线图增量（并入 `DESIGN_V3.md` §9）

- **P0**：统一接口类型 + 适配器 trait；**DeepSeek（唯一首发 Tier 1 提供商）**——官方 OpenAI 兼容 API profile、`reasoning_content` 分离、工具调用/JSON/错误/usage 映射、mock 夹具 + 可选真实冒烟；**OpenAI 兼容通用适配器**（Tier 2，配置接入）；**Ollama/llama.cpp server**；内置 wgpu 本地运行时（Qwen2.5-0.5B/1.5B + **DeepSeek-R1-Distill-Qwen-1.5B**，Q4_0/Q8_0）；角色/路由/能力校验最小版；mock conformance 测试；Gateway 最小版（保管 DeepSeek 密钥、供浏览器/Studio 调用）。**Anthropic/Gemini 原生适配器移到 P1**。
- **P1**：Anthropic Messages、Google Gemini、Azure OpenAI 适配器；目录/探测/预算/成本账本/缓存；记录回放；模型矩阵评测（DeepSeek 首发评测 + 新适配器）；Gateway 多用户鉴权/限流；浏览器经 Gateway 调用；reasoning 字段；工具调用/结构化输出全路径；`nx models` CLI；本地 embedding 模型（补 DeepSeek 无 embedding 端点）。
- **P2**：Bedrock Converse、Vertex、Mistral/Cohere 等原生/兼容；embeddings/rerank/TTS/STT/图像生成适配器；Provider 插件 SDK 与声明式端点；Gateway 多用户鉴权限流；fallback/断路器；VLM 本地（Qwen-VL 等）；MoE 本地（逐步）；更多量化类型；真实 API 冒烟与发布门禁。
- **P3**：本地运行时对更多架构/量化的完整覆盖（与 llama.cpp 生态同步）、本地多模态/语音、性能优化（f16/subgroups/投机解码）、Provider 生态与目录自动更新。

## 10. 支持承诺与边界

- "市面主流模型"覆盖 = **协议覆盖（OpenAI 兼容 + 主要原生）+ 目录（主流厂商/模型）+ 本地架构适配（逐步扩展）+ 本地服务器兜底**；不承诺任何新模型发布当天第一方支持，但承诺：**可配置的 OpenAI 兼容端点零代码接入、原生协议有适配器扩展点、目录与能力矩阵自动生成、支持等级清晰标注**。
- 不把模型权重/供应商 SDK 打包进引擎；不强制联网；不替用户做云调用决策（默认本地优先、云需显式策略）；不隐藏降级/切换。
- 支持矩阵（`nx models matrix` 自动生成）是唯一真相：每个模型/通道/能力组合是 ✅ / ⚠️（有降级路径）/ ❌（明确报错）。

## 11. 已拍板（2026-12-15，详见 `DECISIONS.md`）

1. **首发 Tier 1 提供商 = DeepSeek**（唯一）；其它通过 OpenAI 兼容通用适配器（Tier 2）与路线图补充适配器。
2. **默认数据策略 = local-first**；云端（含 DeepSeek）需项目/角色显式 `cloud-allowed` 或用户确认。
3. **浏览器/多用户一律走引擎 Gateway**，密钥在服务端/Gateway；Native 用系统密钥链/环境变量。
4. **本地运行时基线 = Qwen2.5 + Llama 3.x 稠密家族**，`Q4_0/Q8_0` 起步；DeepSeek-R1 蒸馏模型纳入首发本地验证；MoE/VLM v1.0 不做（本地服务器/远程适配器兜底）。
5. **v1.0 = 文本/推理/工具/结构化输出/embeddings 必须**；视觉/TTS/STT/图像生成走远程适配器（P2），本地多模态 P3。
