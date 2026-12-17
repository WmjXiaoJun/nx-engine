# `nx_llm_local` — 本地 LLM 运行时接口（仅接口/占位，不测试）

本 crate 预留引擎自有本地 LLM 运行时的接入面。**现在没有实现推理**：tokenizer、KV cache、
sampler、量化 WGSL kernel 均未接入；按当前阶段决定，**本地推理不做测试**。这里只保证接口就位。

## 现在提供什么

- `LocalProvider`：实现 `nx_llm_api::ProviderAdapter`（`id() == "local-wgpu"`）。
  - `list_models()` → 计划中的本地模型目录（`local/qwen2.5-0.5b-instruct`、
    `local/deepseek-r1-distill-qwen-1.5b`），`ModelInfo.raw` 里带
    `"status": "interface_only"`、量化/参数/文件名提示/备注。
  - `probe(model)` → 该模型声明的能力（streaming、prompted tools、grammar constrained decoding 等
    为计划契约；**不代表已经可推理**）。
  - `chat_stream(request)` → 立即返回结构化错误 `UnsupportedCapability`（带 `provider=local-wgpu`、
    `raw.reason=interface_only`），不会静默回退到云端、不会伪造响应。
- `default_models()` / `LocalModelSpec`：与 Studio `/api/models` 的 `local/*` 条目对应的目录。
- `inspect_model_file(path)`：通过 `nx_gguf` 读取 GGUF 元数据（architecture/name/context/
  embedding/block/tensor 数），证明模型文件层可以接到接口上（仅元数据，不加载权重做推理）。
- `LocalRuntimeStatus::InterfaceOnly`：状态枚举，未来运行时实现后可扩展。

Studio 的模型列表把 `local/*` 标为 `interface_only` 并禁止选中；只有运行时接入后才可 `ready`。

## 为什么先不测试本地推理

用户当前阶段明确要求："本地的先不用测试，接口留好了就行"。所以本 crate 只做编译检查：

```powershell
cargo check -p nx_llm_local
```

不下载权重、不跑 tokenizer/KV/采样、不做本地模型生成。真实可用的模型路径仍是 DeepSeek
（`nx_llm_provider_openai::OpenAiCompatProvider::deepseek`，默认 `deepseek-flash`）或任何
OpenAI 兼容的本地服务器（Ollama / vLLM / llama.cpp server，用同一个适配器接入）。

## 未来实现路线（接口不变）

1. **Tokenizer / chat template**：用 `tokenizer.ggml.tokens/merges/added_tokens/scores/token_type`
   实现 Qwen2 BPE；实现受限的 chat template（system/user/assistant/tool，停止 token）。
2. **权重加载**：`nx_gguf` 读张量 → 上传/常驻 `wgpu` buffer；补齐 Q4_K/Q5_0/Q6_K（当前仅
   F32/F16/Q4_0/Q8_0 可反量化），先让 Qwen2.5-0.5B（建议先用官方 q8_0 版本）跑通。
3. **Kernels**：在 Bevy 共享 `RenderDevice` 上实现 RMSNorm、RoPE、GQA attention、SwiGLU、
   量化 GEMV/GEMM、采样（top-k/top-p/temperature/repetition）；复用 `nx_llm_compute` 的
   分块提交 + 异步回读模式。
4. **KV cache / 调度**：prefill/decode 循环、上下文预算、取消与超时、逐 token
   `StreamEvent::TextDelta` / `ReasoningDelta` / `Usage` / `FinishReason`。
5. **接入**：实现 `LocalProvider::chat_stream` 的真实版本（`ProviderAdapter` 不变），
   模型目录/路由将 `local/*` 从 `interface_only` 变为 `ready`；wasm 端需整体评估
   WebGPU 内存/性能并单独验证。

设计与验收标准见 `engine/docs/rfcs/0005-local-llm-interface.md` 与根目录 `DESIGN_V4.md`。

## 已知限制

- 无推理实现、无测试、未验证 wasm/32 位、无模型下载/许可证管理。
- `capabilities()` 是"计划契约"不是探针结果；`list_models()` 可用不代表模型可服务。
- 模型文件、权重不包含在本仓库；`nx_gguf` 真实模型 smoke 证据见其 README。
