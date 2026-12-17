# RFC-0005: 本地 LLM 运行时接口（现状 · 占位约定 · 未来路线）

- 状态：**已接受；interface-only**。本轮（2026-12-17 用户决定）**只留接口、不测试本地推理**。
- 日期：2026-12-17
- 依据：`DESIGN_V4.md` §4、§3.14；`DESIGN_V1_BEVY.md` §2–§3（共享 RenderDevice 推理内核）；`MODEL_LAYER.md` §3；`engine/docs/nx/P1_REPORT.md` §3.3；`crates/nx_llm_local`、`nx_gguf`、`nx_llm_compute`、`nx_llm_api` 的实际代码。
- 范围：引擎自有 wgpu 本地运行时（provider id = **`local-wgpu`**）的接口面与未来实现路线。**不**含远程 API、本地推理服务器（Ollama/vLLM/llama.cpp）——它们走 `nx_llm_provider_openai`（OpenAI 兼容），不属于本文。
- 一句话：**现在只有接口：不加载权重、不推理、不测试；`local/*` 在 Studio 一律 `interface_only`、不可选；未来实现替换 `LocalProvider::chat_stream` 内部，不改变调用方。**

---

## 1. 结论先行

| 项 | 本轮状态 |
|---|---|
| 本地模型可推理 | **否**。`LocalProvider::chat_stream` 立即返回 `LlmError{ code: unsupported_capability, provider: "local-wgpu", retryable: false, raw: {reason: "interface_only", model, runtime_status: "interface_only"} }` |
| 本地模型可选中（Studio） | **否**。`/api/models` 的 `local/*` 为 `interface_only`，`/api/model` 选它 → `409 E_MODEL_NOT_READY` |
| 是否有权重下载/缓存 | **无**。模型文件不进仓库，也没有下载器 |
| 是否测试 | **不测试**。只做 `cargo check -p nx_llm_local`（编译通过）；不下载权重、不跑 tokenizer/KV/sampler/生成、不报 tok/s |
| `capabilities()` 的含义 | **计划契约**（"实现后将具备"），不是探针结果、不是当前可用性 |
| 今天要本地推理 | 用 OpenAI 兼容的本地服务器（Ollama / vLLM / llama.cpp server）经 `nx_llm_provider_openai` 接入，或用 DeepSeek（有 key） |

> **禁止事项**：在 `LocalProvider` 返回 `interface_only` 的情况下把目录状态标成 `ready`；静默回退到云端；返回伪造的 `TextDelta/Usage`；在文档/UI 暗示本地推理"已可用/已测"；把 `capabilities()` 当实测结果使用。

---

## 2. 现有构件（实际代码）

### 2.1 `nx_gguf` —— 文件格式层（implemented，无运行时）

- **GGUF v2/v3**（小端；v1/大端拒绝）：header、完整 metadata（UINT8/16/32/64、INT8/16/32/64、FLOAT32/64、BOOL、STRING、嵌套 ARRAY，保留类型与顺序）、tensor info（name/dims/ggml_type/offset/alignment、重复名/重叠/越界/块整除校验）。
- **按需读取**：`Gguf::read_tensor_raw(name)` 返回可能量化的原始字节；`Gguf::read_tensor_f32(name)` 反量化。**不整文件载入**（`Read + Seek`，约 1 MiB 分块流式反量化）；有 `MAX_*` 上限防恶意输入。
- **反量化**：`F32`、`F16`（手写、含 subnormal/inf/NaN，65536 位型穷举测试）、`Q4_0`、`Q8_0`。**其它已知类型（Q4_K/Q5_0/Q6_K/Q5_K/Q8_K…）可解析 + raw 读取，但不可反量化**（`UnsupportedDequantization`）。`DEQUANTIZABLE_GGML_TYPES` 由代码导出。
- **模型 helper**：`ModelMetadata`（`architecture()` + `context_length()/embedding_length()/block_count()/attention_head_count()/…`，与 llama.cpp 默认值对齐，不一致报错）、`ModelHyperparams`、`TokenizerMetadata`（tokens/scores/token_type/merges/added_tokens/bos/eos/chat_template 的**原始访问**）。
- **不在本 crate**：BPE/SentencePiece 分词器、chat template 渲染、KV cache、sampler、任何 GPU 计算。写入 GGUF、mmap 也不支持。
- **证据（P1）**：107 tests + 1 ignored；真实小模型 smoke（`stories260K.gguf` 48 tensors F32；`stories15M-q4_0/q8_0` 57 tensors；`SmolLM2-135M-Instruct-Q4_K_M` 272 tensors 中 76 可反量化、196 仅 raw；`qwen2.5-0.5b-instruct-q4_k_m.gguf` 仅前缀结构验证：qwen2 / 32768 / 896 / 24 blocks / 14 heads / 2 kv heads / 4864 ffn / rope 1e6 / 151936 tokens）。
- **已知缺口**：Q4_K/Q6_K 未实现 → Qwen2.5-0.5B 的 `Q4_K_M` 文件尚不能完整反量化（先用官方 **Q8_0** 文件可绕开）；未与 llama.cpp 做 logits golden；未验证 wasm/32 位；真实模型只验证结构/长度/有限性，**没验证数值正确性**。

### 2.2 `nx_llm_compute` —— 共享 RenderDevice 上的计算 spike（**不是运行时**）

- 在 Bevy **Render World** 的 `RenderDevice/RenderQueue`（wgpu 30）上跑 f32 GEMV 微内核：
  - `RenderStartup` 建 pipeline/buffer；分块提交（默认 8×16 规模、`chunk_rows` 每帧）；
  - 结果拷到 staging buffer，`map_async` 异步回读，经 `crossbeam_channel` 发回主世界（`SpikeOutput`）；
  - 与 CPU 参考比对：P0 记录最大误差 ~`2.98e-8`（8×16，2 行/帧，7 帧）。
- 仅此：**f32 only、无量化、无 KV、无 prefill/decode 调度、无多 session、无 wasm 回读**。P1 报告明确："生产 LLM 运行时需量化内核、KV cache、调度、wasm 读回，不要直接在该 spike 上堆功能"。
- 价值：证明"主世界 ↔ Render World 的 channel 请求/回读"与共享设备路径可行；**生产调度需按 §5 重写**。

### 2.3 `nx_llm_local` —— 对外接口占位（interface-only）

`crates/nx_llm_local/src/lib.rs`（`#![forbid(unsafe_code)]`，零推理实现）：

```rust
pub const PROVIDER_ID: &str = "local-wgpu";

pub enum LocalRuntimeStatus { InterfaceOnly }        // as_str() => "interface_only"；未来可加状态（如 Ready/Loading）——加变体是 API 变更需评估

pub struct LocalModelSpec {
    pub id: String,                 // "local/<name>"，与 Studio 目录一致
    pub display_name: String,
    pub family: String,             // "qwen2"
    pub quantization: String,       // 计划值，如 "Q4_K_M"
    pub params: String,             // "0.5B"
    pub context_window: Option<u32>,
    pub max_output_tokens: Option<u32>,
    pub file_name_hint: String,     // 建议的 GGUF 文件名（不是保证存在的路径）
    pub notes: String,
}
impl LocalModelSpec {
    pub fn capabilities(&self) -> ModelCapabilities;   // 计划契约
    pub fn to_model_info(&self) -> ModelInfo;          // provider = "local-wgpu"，raw 带 status/runtime/family/...
}

pub fn default_models() -> Vec<LocalModelSpec>;

pub struct LocalProvider { /* models, status */ }
impl LocalProvider {
    pub fn new() -> Self;
    pub fn with_models(models: Vec<LocalModelSpec>) -> Self;
    pub fn status(&self) -> LocalRuntimeStatus;
    pub fn models(&self) -> &[LocalModelSpec];
    pub fn find(&self, model: &str) -> Option<&LocalModelSpec>;   // 接受 "local/x" 或裸名 "x"
    pub fn not_implemented(&self, model: &str) -> LlmError;
}
impl ProviderAdapter for LocalProvider {
    fn id(&self) -> &str;                                          // "local-wgpu"
    async fn chat_stream(&self, request: ChatRequest) -> Result<ChatStream, LlmError>;  // Err(not_implemented)
    async fn list_models(&self) -> Result<Vec<ModelInfo>, LlmError>; // Ok(default_models → ModelInfo)
    async fn probe(&self, model: &str) -> Result<ModelCapabilities, LlmError>; // 计划能力；未知 → NotFound
}

pub struct LocalModelFile { pub path: String, pub architecture: String, pub name: Option<String>,
    pub context_length: u32, pub embedding_length: u32, pub block_count: u32, pub tensor_count: usize }
pub fn inspect_model_file(path: impl AsRef<Path>) -> Result<LocalModelFile, String>; // 仅 nx_gguf 元数据
```

`default_models()`（与 Studio `local/*` 一一对应）：

| id | family | 量化（计划） | 计划上下文 | 说明 |
|---|---|---|---|---|
| `local/qwen2.5-0.5b-instruct` | qwen2 | Q4_K_M | 32768（来自 GGUF） | 小尺寸工具基线；Q4_K_M 需 Q4_K/Q6_K 内核（未实现）；官方 Q8_0 是更早目标 |
| `local/deepseek-r1-distill-qwen-1.5b` | qwen2 | Q4_K_M | 从 GGUF 读（`None`） | 推理蒸馏候选；reasoning 流与 grammar 为计划能力 |

`list_models()` → `ModelInfo { id, provider: "local-wgpu", display_name, capabilities, pricing: None, raw: { status: "interface_only", runtime: "not_implemented", family, quantization, params, file_name_hint, notes } }`。

**`chat_stream` 的错误（当前唯一行为）**：

```json
{
  "code": "unsupported_capability",
  "message": "local wgpu LLM runtime is interface-only in this phase; model `local/qwen2.5-0.5b-instruct` cannot be served yet. The tokenizer, KV cache, sampler and quantized WGSL kernels are not implemented or tested. Use DeepSeek via the `deepseek` provider, or an OpenAI-compatible local server (Ollama/vLLM/llama.cpp) through nx_llm_provider_openai.",
  "retryable": false,
  "provider": "local-wgpu",
  "raw": { "reason": "interface_only", "model": "local/qwen2.5-0.5b-instruct", "runtime_status": "interface_only" }
}
```

`probe(unknown)` → `LlmError{ code: not_found, provider: "local-wgpu" }`。

> **口径差异（待统一）**：`nx_llm_local::LocalModelSpec::capabilities()` 返回计划能力（`streaming: true`、`tools: prompted_fallback`、`structured_output: grammar`、context 等）；而 Studio `/api/models` 对 `interface_only` 条目的 `capabilities` 一律为 `false`（因为当前不可用）。**展示/路由以 Studio 目录（false）为准**；未来本地 `ready` 时由路由层把两者对齐。本 RFC 把"计划能力"与"可用能力"分开是故意的，不得据此宣称可用。

---

## 3. 接口契约（保持稳定）

未来实现必须保持以下形状不变（只增不改；破坏性变更需新 RFC + `api_version`）：

1. **Provider id**：`local-wgpu`；目录 id 以 `local/` 开头。
2. **`ProviderAdapter` 实现**（`nx_llm_api`）：`id()`、`chat_stream()`、`list_models()`、`probe()` 的签名与语义（`ChatStream = Pin<Box<dyn Stream<Item = Result<StreamEvent, LlmError>>>>`，`!Send`、wasm 友好）。
3. **`LocalProvider` 公共方法**：`new()/with_models()/status()/models()/find()/not_implemented()`；`LocalModelSpec` 字段；`default_models()` 的 id 集合；`inspect_model_file` 的签名与字段。
4. **状态**：`LocalRuntimeStatus::InterfaceOnly`（`"interface_only"`）与未来变体；Studio 只在 `ready` 时允许选择。
5. **错误**：未实现/未知模型/上下文超限/不支持的量化或架构 → 结构化 `LlmError`，带 `provider`、`retryable=false`（能力类）与 `raw.reason`；**不**静默回退、**不**伪造输出。
6. **流式事件**（未来）：`TextDelta` / `ReasoningDelta` / `ToolCallDelta`（或 `ToolCallDone`）/ `Usage` / `Finish`，与 `nx_llm_api::collect_chat` 兼容；usage 是本地产出的 token 计数（无服务端账单）。
7. **目录**：`local/*` 的 `ModelEntry` 字段（id/provider/model/display_name/status/reason/capabilities）与 Studio `/api/models` 契约（RFC-0004 §3.4/§4.7）。
8. **不打包权重**；不访问网络除非显式下载（未来）；不在项目文件/日志里放密钥（本地无密钥）。

允许的增量：`LocalRuntimeStatus` 新变体；`LocalModelSpec` 新字段（注意 Rust 结构体字面量构造是 semver 破坏——内部 crate，可接受，但需同步 README/tests）；新模块（tokenizer/chat/kv/sampler）；`LocalProvider` 内部字段与 `Clone` 语义（未来持共享 runtime 时可能变 `Arc<...>`）；新查询函数。

**切换实现时的唯一变化**：`LocalProvider::chat_stream` 内部从 `Err(not_implemented)` 改为真实推理；`list_models`/`probe` 从"计划目录"改为"可用模型 + 实测能力"；Studio 状态由 `interface_only` 升 `ready`（在 §6 门禁通过后）。

---

## 4. 未来运行时架构（planned）

### 4.1 模块切分（建议）

```text
nx_gguf             文件格式：GGUF 解析、tensor 读取、反量化（Q4_0/Q8_0 → Q4_K/Q6_K…）
nx_llm_local        纯 Rust（不依赖 Bevy/wgpu 的尽量多）：
  tokenizer         BPE（qwen2/llama3 等）+ special tokens + byte fallback + added_tokens
  chat_template     受限 Jinja 子集或家族内置模板：messages/tools → token ids + stop 集合
  arch              qwen2 / llama 适配：超参、tensor 名映射、RoPE、GQA、LM head
  kv                KV cache 布局/分页/前缀共享/量化
  sampler           temperature/top_p/top_k/seed/repetition/stop +（后续）GBNF
  session           请求 → prefill → decode → 流事件；取消/超时/用量
  provider          LocalProvider::chat_stream 的真实实现（保持 §3 接口）
nx_llm_compute      Bevy 插件：WGSL 内核、RenderStartup 资源、帧预算调度、map_async 回读、设备丢失
nx_llm_api          对外统一词汇（已存在）
```

### 4.2 Tokenizer（G2）

- 来源：`tokenizer.ggml.model`（`gpt2` BPE / `llama` SentencePiece 等）、`tokens`、`merges`、`scores`、`token_type`、`added_tokens`、`bos/eos/unk/pad`、`tokenizer.chat_template`。
- 先做 **Qwen2 BPE**（byte-level BPE，`Ġ` 等字节映射）；再 Llama 3（tiktoken 风格 BPE，需从 `tokenizer.json`/metadata 的 merges 还原；GGUF 若只有 scores 需另定）；SentencePiece 后置。
- 必须覆盖：特殊 token、byte fallback（未知字节 → `<0xXX>`）、`added_tokens` 匹配、终止 token、超长截断策略（拒绝 > context 或显式策略，**不静默截断**）。
- 验收：对 50 条覆盖中英/emoji/空白/工具 JSON 的文本，token id 序列与 llama.cpp 一致；round-trip 解码一致；非法 UTF-8 行为有测试。

### 4.3 Chat template / 工具格式（G2）

- 受限 Jinja 子集支持（`if/for/set/macro`、过滤器子集）或家族内置模板；从 GGUF 的 `tokenizer.chat_template` 读取并解释；无法解释时报错并回退到家族内置并**标注**实际使用的模板（不静默）。
- 家族格式：Qwen2（ChatML `<|im_start|>role\n...<|im_end|>`）、Llama 3（`<|start_header_id|>...`）、Mistral/Hermes 工具格式；**工具调用**：OpenAI tools → 模板的工具块；解析模型输出的 tool call；本地无原生工具时用 `prompted_fallback` + JSON 校验（后续 GBNF）。
- `reasoning_content` 来源：DeepSeek-R1 蒸馏（thinking tags）→ 拆成 `ReasoningDelta` 与 `TextDelta`；不知道的模型不猜。
- 验收：与 llama.cpp/官方模板渲染结果字符串 golden（每条家族 ≥5 个样例，含 tool 调用与多轮）；特殊 token 不泄露进文本。

### 4.4 架构适配与张量映射（G3）

- 先 **qwen2** 与 **llama**（DeepSeek-R1 蒸馏复用）；稠密 transformer：embedding、RMSNorm、RoPE（含 `rope.freq_base`/scaling）、GQA attention、SwiGLU/MLP、LM head（tie/untie embedding 由 metadata 决定）。
- Tensor 名映射表（`token_embd.weight`、`blk.<i>.attn_q.weight`、`attn_k/v`、`attn_output`、`ffn_gate/up/down`、`output_norm`、`output.weight`）按 architectures 维护；缺失张量 → 明确错误；量化类型不支持 → 列出可用类型。
- MoE（expert 超参、路由）、VLM/视觉、多模态**不在首批**（走本地推理服务器/远程）；MoE 的超参 helper 已有，但无 kernel。
- 验收：加载 Qwen2.5-0.5B Q8_0（或 Q4_0 若官方提供）/ tiny llama；与 llama.cpp 的 logits 余弦/最大误差、greedy token 一致率 ≥95%（20 prompt）；固定 seed 可复现。

### 4.5 KV cache 与上下文（G3/G4）

- 布局：按层 `[K, V]`；GQA（`n_kv_heads` 可 < `n_heads`）；f16 起步，可选 q8_0 KV（后置）；`context_window` 来自 GGUF。
- 预算示例（Qwen2.5-0.5B：24 层、2 KV heads、head_dim 64）：`2 × 24 × 2 × 64 × 2 bytes = 12 KiB/token`（f16）→ 4K 上下文 ≈ 48 MiB，32K ≈ 384 MiB；q8 KV 约减半（估算，需实测）。
- 分页/前缀共享（P3 后）：共享 system prompt 的前缀；会话取消时归还；LRU 淘汰；上下文满时报错（`context_length`）或按显式策略截断。
- 验收：多轮 KV 复用与全量重算 greedy 一致；超出上下文明确报错；取消后无泄漏（再次请求正常）。

### 4.6 量化内核（G3）

目标矩阵（按优先级）：

| ggml 类型 | 现在（nx_gguf） | 运行时目标 |
|---|---|---|
| F32 / F16 | 反量化已实现 | 参考/小模型；f16 可作算力路径（可选） |
| Q4_0 / Q8_0 | 反量化已实现 | **首批** GEMV 融合反量化 + f32 累加 |
| Q4_K / Q6_K | 仅 raw | 第二优先（Qwen2.5-0.5B 官方 Q4_K_M 需要 Q4_K + Q6_K）；先补反量化（CPU 参考）再上 GPU |
| Q5_0 / Q5_K / Q8_K | 仅 raw | 后续 |
| IQ* / 其它 | 仅 raw | 不在首批 |

- WGSL 内核：`dequant + matvec` 融合（Q4_0/Q8_0 的 block 32：f16 scale + nibbles/i8）；RMSNorm、RoPE、GQA attention、SwiGLU、LM head（可复用 GEMV）、sampling。
- 精度：f32 累加为基线；f16/子组（subgroups）仅当 adapter 探测支持（非基线）；结果对照 CPU 反量化参考，记录 max abs/相对误差与成句一致性。
- 显存/分片：遵守 WebGPU 默认 limits（单 buffer 256 MiB、storage binding 128 MiB、每 stage 8 storage buffers、workgroup ≤256、shared ≤16 KiB——以目标浏览器实测为准）；权重按层/shard 切分；`map_async` 读回 token id 与少量统计（不要每 token 回读 logits 全部）。
- 验收：GEMV 与 CPU 误差在阈值内；量化权重与 f32 参考的成句差异记录；Q4_K 反量化与 llama.cpp 值一致（抽样）；不支持的量化给出明确错误。

### 4.7 采样与解码（G4）

- `Sampling` 字段：`temperature/top_p/top_k/max_tokens/stop/seed/presence_penalty/frequency_penalty`（`nx_llm_api::Sampling`）；本地只声明真正支持的参数（能力里标注；不支持的下发前拒绝 `UnsupportedCapability`）。
- 采样器：greedy（`temperature=0`）/ top-k / top-p / 温度；重复惩罚（presence/frequency 或 repetition）；`seed` 用确定性 PRNG（算法与版本记录）；stop 序列按 token 后缀匹配。
- （后置）**GBNF/grammar 约束解码**：从工具参数 JSON Schema 生成（与 `StructuredSupport::Grammar` 声明对应）；先支持 JSON 值/对象子集，失败要能定位。
- 验收：同 seed 同 prompt 同参数逐 token 一致；temperature=0 与 llama.cpp greedy 对齐；stop/`max_tokens` 行为正确；grammar 只生成合法规格（若启用）。

### 4.8 会话循环、并发与调度（G4/G5）

- 状态机：`Idle → Tokenize/Template → Prefill(chunks) → Decode(step) → Finish/Error`；每步向 `StreamEvent` 映射：prefill 无 token 输出；decode 每步 1 个 token（可合并 delta）；结束发 `Usage` + `Finish{Stop|Length|ToolCalls}`；出错发 `LlmError` 终止。
- **帧预算与渲染优先**：每帧给 LLM 的 GPU 提交量有上限（prefill 行数/decode 步数）；渲染帧时间不得被拖垮（目标：生成时渲染平均帧时间增幅有上限，P3 定数）；空闲/暂停时可用更多预算；用户取消立即生效。
- 并发：单 session 起步；多 session 轮转/连续批处理后置（P3）；权重共享；每会话独立 KV。
- 取消/超时：`ChatStream` drop 或 abort → 停止提交、释放中间资源；不阻塞主线程（Render World 回读 `map_async` 在 wasm 用 Promise/queueMicrotask）。
- 设备丢失：报错 + 重载权重（P3）；不支持时明确 `provider_unavailable`。
- 验收：Qwen2.5-0.5B 能流式生成并正确 EOS/stop；取消在有限时间内停止；生成时 render frame 记录；连续 10 轮对话上下文正确增长。

### 4.9 映射到 `nx_llm_api`（对外行为）

- `chat_stream(ChatRequest)`：校验能力（tools/structured/sampling 是否支持；不支持 → 请求前 `UnsupportedCapability`）；用 `messages + tools` 渲染模板 → tokenize → 推理 → `StreamEvent`。
- 工具：`tools` → 模板/提示 → 解析 tool call → `ToolCallDelta/ToolCallDone`；`tool_choice` 支持范围写进能力（不支持就拒绝）。
- `Usage`：prompt tokens / completion tokens / （reasoning tokens 若模板能区分）；`cached_input_tokens` 可选（前缀命中）。
- 错误：`context_length`、`cancelled`、`provider_unavailable`（显存不足/设备丢失）、`unsupported_capability`、`invalid_request`；原始错误放 `raw`。
- 模型目录：`local/<model>` → `ModelInfo`；`probe` 返回实测能力（上下文、streaming/tools/structured/reasoning、量化、显存需求估算）。
- `list_models()` 只列**已安装/可加载**的模型（未来），未安装的不出现或标 `not_installed`（新增状态需 RFC-0004 同步）。

---

## 5. 与共享 RenderDevice 的关系

**目标形态**（继承 `DESIGN_V1_BEVY.md` §2）：

```text
Main World (Bevy ECS / Studio server host)
  ├─ nx_llm_local::LocalProvider（请求、PAD 生命周期、StreamEvent）
  │     └─ 请求经 Send channel → Render World
  └─ Render World（Bevy 渲染）
        ├─ LLM compute 插件（RenderStartup 建 pipeline/buffer；每帧预算内提交 prefill/decode）
        ├─ map_async 回读 token id / 统计 → channel → 主世界
        └─ 与渲染共用 RenderDevice / RenderQueue（wgpu 30，不新建 device）
```

- **为什么共享**：只有一套显存/设备；权重、KV 与渲染 buffer 在同一地址空间，避免第二块设备与额外显存；Bevy 的 Render World 本来就有每帧调度与 `RenderDevice`。
- **约束**：主世界不能 `block_on` 等 GPU；所有跨世界通信 `Send`（native 多线程 pipelined rendering；wasm 同线程）；每帧提交量必须受限（"渲染优先"）；不能在渲染/物理热路径等 LLM。
- **现状**：`nx_llm_compute` 的 f32 GEMV spike 证明了路径（§2.2）；**生产形态需重写**：持久资源布局（按层权重/KV）、多 pipeline、阶段调度、错误/取消、device lost、wasm 回读、shader 兼容（不依赖 subgroups/shader-f16）。
- **回退**：独立 Device（仅 native、性能/显存次优）作为验证/兜底，**不是**共享路径交付；若共享路径在 wasm/特定 GPU 不可用，必须显式报告不支持，不静默切换。
- **Studio 集成**：v2 Studio 是独立进程（`nx_studio_server`）；本地运行时未来可以：
  1. 在 Studio 进程内（或由其启动的专用进程）作为 `LocalProvider` 使用——与 `/api/models` 的 `ready` 状态打通；
  2. 或作为独立 `nx` 服务/CLI 运行。
  两种都要求 `ProviderAdapter` 形状不变；本轮不决定（见 §7）。

---

## 6. 测试策略（本轮不测试）

### 6.1 本轮明确不做

- 不下载任何权重；不运行为本地模型准备的加载/分词/template/KV/sampler/kernel/生成测试；不报 tok/s/TTFT/显存数字；不把 `nx_llm_local` 加进 CI 的推理 job；不把 `local/*` 在 Studio 里标 `ready`。
- 唯一验证：`cargo check -p nx_llm_local`（编译通过）；`nx_gguf` 已有测试保持通过（它们属于格式层，不是推理测试）。

### 6.2 未来实现的门禁（G0–G6）

| 门禁 | 内容 | 通过条件（建议） |
|---|---|---|
| **G0 编译/接口** | `cargo check`、trait 对象安全、wasm check | 通过；`LocalProvider` 公共 API 不变 |
| **G1 格式** | `nx_gguf` 单元 + 真实模型解析（已有） | 107+ tests 全过；新增 Q4_K 反量化测试 |
| **G2 tokenizer/template** | token id golden（50 条中英/emoji/工具 JSON）；template 字符串 golden（Qwen2/Llama3/Hermes） | token 一致率 100%（deterministic 文本）；模板一致；特殊 token 不泄漏 |
| **G3 数值** | 反量化 vs llama.cpp；逐 op 误差；全模型 logits；greedy 一致率（20 prompt） | greedy token 一致率 ≥95%（目标值，待定）；偏差有记录；Q4_K 反量化抽样一致 |
| **G4 端到端** | Qwen2.5-0.5B（Q8_0 优先）流式生成、EOS/stop、usage、取消、多轮、上下文满报错 | `collect_chat` 得到正确 TextDelta/Finish；固定 seed 一致；取消有效；错误可读 |
| **G5 性能/wasm** | TTFT、tok/s、显存；生成时渲染帧影响；wasm 构建/浏览器实测 | 达 P3 目标（待定）；渲染帧增幅有上限；wasm 至少在 Chrome/Edge 实测一次 |
| **G6 接入** | Studio `/api/models` 变 `ready`、`/api/model` 可选、prompt 走本地；smoke/E2E；fallback 规则 | 目录/路由/用量正确；失败不静默回退；Studio 回归通过 |
| **负向** | 缺张量/未知 arch/不支持量化/上下文超限/OOM/设备丢失/取消 | 全部返回结构化错误、不崩溃、不泄漏显存 |

> `status: ready` 的**唯一**依据：G2–G4 在本机实测通过（先 native、后 wasm）；G1 为已有；G5 作为 P3 门槛。任何一项未过，Studio 保持 `interface_only`/`not_installed`。

### 6.3 测试基线与工具

- 极小模型：`stories260K`（F32）/`stories15M`（Q4_0/Q8_0）——已用于 nx_gguf smoke，适合做数值/分词快速单测（注意其词表与模板特殊性）。
- 目标：`Qwen2.5-0.5B-Instruct`（先用官方 **Q8_0**；Q4_K_M 等 Q4_K/Q6_K 反量化完成后再用）；`DeepSeek-R1-Distill-Qwen-1.5B` 作为 reasoning 用例。
- 对照：llama.cpp（同模型/同量化/temperature 0/同 prompt）产出 token/logits 作 golden；记录版本与命令行。
- 回归：把通过的门禁加入 CI（native 必跑；GPU 不可用的 runner 跳过并明确标注；wasm 单独 job）。
- 真实模型权重不进仓库；测试用模型放 `out/`（ignored）或 CI 缓存，带 SHA256 与许可证提示。

---

## 7. 风险、未决与"什么时候重启本地"

### 7.1 风险

| 风险 | 说明 | 缓解 |
|---|---|---|
| Q4_K/Q6_K 反量化缺失 | Qwen2.5-0.5B 官方 Q4_K_M 无法直接跑 | 先用 Q8_0 文件；补 Q4_K/Q6_K 反量化（CPU 参考优先） |
| tokenizer/模板细节多 | byte fallback、added tokens、工具格式、模板演进 | 家族内置 + golden；无法解释的模板报错并标注回退 |
| 性能不达预期 | WGSL 自研 vs llama.cpp/WebLLM | 不拼裸速度；优化后置（f16/subgroups/投机解码）；先保证正确性 |
| wasm/WebGPU 限制 | 显存/limits/回读/浏览器差异 | 分片 + 默认 limits；单独立项；不支持则明确报错 |
| wgpu 30 锁定 | 第三方推理库多为 wgpu 31+ | 自研 WGSL；内核封装在 `nx_llm_compute`；跟 Bevy 升级 |
| spike 被当运行时 | 现有 GEMV 证明路径≠可推理 | P1 报告/RFC/README 三处写明；生产需重写调度 |
| 项目范围 | 本地运行时只是"全部功能"之一 | 用户已明确本轮只留接口；P2 优先 Studio/场景/渲染，本地放 P3-2（可另行提前） |
| 状态口径 | `nx_llm_local` 的计划能力 vs Studio 的 false 能力 | 文档写明；展示以 Studio 为准；ready 时对齐 |
| 许可证/权重 | 模型权重许可因模型而异 | 不打包；下载前展示许可证/哈希；用户确认 |

### 7.2 未决（需后续拍板）

1. **启动时机**：P3-2 还是更早？是否与 P2 并行（需要单独的人/GPU 测试环境）？
2. **首批模型与量化**：Qwen2.5-0.5B Q8_0 先行？1.5B 与 DeepSeek-R1 蒸馏的顺序？是否必须 Q4_K 才对外宣称"本地可用"？
3. **首批架构**：qwen2 + llama 是否足够；是否要更早做 DeepSeek 蒸馏的 reasoning 模板。
4. **性能目标**：native/wasm 的 TTFT、tok/s、显存、生成时渲染帧影响的上限（V3 的数字未验证，需以实测重新定）。
5. **GBNF/grammar**：是否首批就要；范围（JSON 值/对象/null/数组/字符串转义）。
6. **wasm 支持级别**：P3 只做 native 还是必须浏览器可生成；WebGPU 最低版本/浏览器矩阵。
7. **Studio 集成方式**：同进程 `LocalProvider` / 独立进程 / CLI；多会话与权重驻留谁管理。
8. **KV 量化与分页**是否首批；前缀共享的优先级。
9. **模型下载/缓存**：路径、哈希、许可证、离线导入（`--model-file`）；是否由 Studio 下载或只 CLI。
10. **测试门槛数值**：greedy 一致率、logits 误差、性能数字的最终验收值。

### 7.3 与 `nx_llm_api`/Studio 的关系

- 本地运行时成熟后，路由层（`DESIGN_V4.md` §5.3）可按 `local-first` 选择 `local/*`；在 `ready` 之前，路由不得选择它（`E_MODEL_NOT_READY`）。
- 本地推理的 `Usage` 只会计 token 数（无费用）；成本账本把本地记为 GPU 时间而非 API 费用。
- Gateway 场景下本地模型也可作为服务端 provider 暴露（是否需要见 `DESIGN_V4.md` §9）。

---

## 8. 变更控制

- 本 RFC 的接口（§3）冻结；实现落地时新增的模块/函数不改变 §3 签名即可直接提交，并在 README 记录。
- 任何会改变 `ProviderAdapter`/`LocalProvider` 公共 API、`local/*` 目录 id、错误形状、Studio 契约的改动 → 修订本 RFC（或新 RFC）+ 更新 `DESIGN_V4.md` §4 与 RFC-0004。
- 每次阶段推进（例如 `nx_gguf` 补 Q4_K）同步更新本 RFC §2.1 的能力表与 `nx_gguf` README；实现通过某道门禁时记录证据（命令、模型、哈希、数字）到 P*_REPORT。
