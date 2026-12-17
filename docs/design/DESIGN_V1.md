# LLM-native WGPU 引擎设计 v1

- 日期：2026-12-15
- 关系：取代 v0 的"Agent-first、LLM 在外层"的定位；v0 的调研（`DESIGN.md`）仍然有效，其中"JSON 场景 / 稳定 ID / 事务化命令 / 统一协议 / 可复跑 / Web/WASM 一等"继续保留，现在作为 LLM 的工具层存在。
- 一句话：**引擎内核 = 场景/渲染 + LLM 推理运行时**。LLM 不是外挂服务，而是像物理、音频一样的引擎子系统：它和渲染跑在**同一个 wgpu Device** 上，共享显存预算和帧调度；模型可以本地跑（隐私、离线、低延迟），Native 和浏览器 WebGPU 用同一套 Rust 内核。
- 对 AI 的两种"用户"统一：**引擎内的 LLM Agent**（NPC/剧情/世界生成，用工具改场景）和**引擎外的编码 Agent**（CLI/MCP 调试与创作）走**同一套命令协议**。

## 1. 目标与非目标

### 目标
1. 引擎原生内置 LLM 推理：加载 GGUF、量化权重、KV cache、采样、流式 token、embeddings。
2. 原生 + Web/WASM 双目标：浏览器里通过 WebGPU 跑推理和渲染，无需后端服务。
3. LLM 与场景深度打通：LLM 通过**受约束的工具调用**读写场景，工具就是引擎命令；渲染出的帧和状态是它可观察的反馈。
4. 多个 LLM 会话共享权重；可选多 Agent 并发；帧率可预测（推理不卡渲染）。
5. 可复现、可度量：固定种子/记录回放、与参考实现对比的正确性测试、性能基线。
6. 轻量 WASM：WebGPU-only 路径（我们实测 wgpu 本身只有 67KB raw / 29KB gzip，见 `DESIGN.md` §1.5）。

### 非目标（v0）
- 不做训练/微调，不做通用 ML/张量框架，不做分布式推理或云端推理服务。
- 不与 llama.cpp / WebLLM / MLX 拼裸推理吞吐峰值；护城河是"推理 × 场景 × 渲染 × 工具闭环 × 可复跑 × 浏览器可运行"的集成。
- v0 不做多模态（视觉/音频编码器后续）、不做多模型全家桶、不做 speculation、不做大而全渲染器/物理/UI/动画。

## 2. 使用场景与定位

- **NPC / 对话 / 行为**：角色有自己的模型、记忆和可用工具；生成异步流式进行，不阻塞游戏循环。
- **程序化内容**：让 LLM 生成场景描述，再经语法约束解析成命令批，事务化应用到世界（非法则回滚）。
- **引擎内 Agent**：LLM 调 `inspect` 看世界状态、调 `apply` 改场景、调 `render` 看结果，形成闭环。
- **语义记忆**：`llm.embed` + 向量检索给 NPC/Agent 做长期记忆，也可给资产做语义索引。
- **外部编码 Agent**：仍通过 CLI/MCP（4 个工具：`eval/inspect/tx/render`）操作引擎；与引擎内 LLM 共用同一工具注册表。

为什么必须在底层：
1. **延迟**：本地首 token + 流式生成，不走网络；同 GPU 上推理与渲染可协同调度。
2. **离线/隐私/成本**：无 API Key、无后端、数据不出设备（尤其浏览器）。
3. **确定性**：种子、记录回放、与参考实现对齐，才能做自动评测和回归测试。
4. **集成收益**：LLM 工具 = 场景命令，结果 = 渲染校验；这是外挂 API 做不到的。

定位边界：**在浏览器上现实的目标是 0.5B–2B 量化模型**。WebGPU 没有可用的矩阵核心（subgroups 只在 Chrome/Edge 144+，Safari/Firefox 没有；`shader-f16` 也并非所有环境可用），7B+ 主要属于 Native 大显存场景。公开数据参考：in-browser Qwen2.5-0.5B Q4 在 WebLLM 约 20.15ms/token，GPU-resident 内核可到约 5.93ms/token（[2026 论文](https://arxiv.org/html/2610.39761)）；即 0.5B 在笔记本 GPU 上做到几十 token/s 是现实范围。

## 3. 平台与硬约束（设计必须围绕它们）

**WebGPU 默认 limits（浏览器基线，不要假定更高）**（[MDN GPUSupportedLimits](https://developer.mozilla.org/en-US/docs/Web/API/GPUSupportedLimits)）：

| 限制 | 默认值 | 对设计的含义 |
|---|---:|---|
| `maxBufferSize` | 256 MiB | 不能把一个大权重矩阵塞进单个 buffer；按层/分片拆 buffer |
| `maxStorageBufferBindingSize` | 128 MiB | 单个绑定 ≤128MiB；权重矩阵 shard 化 |
| `maxStorageBuffersPerShaderStage` | 8 | 一个 kernel 同时绑定数有限；多 pass 或打包绑定 |
| `maxComputeWorkgroupStorageSize` | 16 KiB | attention/矩阵乘 tiling 必须按此设计 |
| `maxComputeInvocationsPerWorkgroup` | 256 | workgroup 尺寸 ≤256（基线） |
| `maxComputeWorkgroupsPerDimension` | 65535 | 大矩阵要 2D dispatch |

- **f16 / subgroups 不作为基线**：`shader-f16` 按 adapter 探测启用（有报告称 Chromium 在部分 NVIDIA/Vulkan 配置默认禁用 f16，需要 dev flag）；subgroups 目前仅 Chrome/Edge 144+。基线内核：**量化存储 + f32 累加**，可选快速路径。
- **没有同步阻塞**：浏览器不能阻塞等 GPU；所有 adapter/device/map_async 都是 async。采样后取回 token id 是每步的关键延迟，保持只有 4 字节（或小结构）的异步回读，并与渲染交错。
- **线程**：需要 COOP/COEP 才能用 SharedArrayBuffer，不作为前提；单线程 + 异步即可工作。
- **模型加载**：WASM 没有文件系统；走 fetch/stream（含 Range）→ GPU buffer；浏览器用 Cache Storage / OPFS 缓存；大模型必须分块上传并有进度。
- **Native**：wgpu 31.0.1（DX12/Vulkan/Metal），可用更大 limits；naga 做 WGSL 校验；可与 CPU 后端（参考实现）并存。

## 4. 架构

```text
                ┌──────────────────────── 场景 / 世界（JSON，稳定 ID） ───────────────────────┐
                │ 实体、组件、资产；命令批 = 原子事务 + revision；事件流                         │
                └───────────────────────────────┬──────────────────────────────────────────────┘
                                                │ 同一命令层
             ┌──────────────────────────────────┼──────────────────────────────────────────┐
             │                                  │                                          │
     外部 Agent（CLI/MCP）             引擎内 LLM Agent                      脚本 / UI / 测试
     eval / inspect / tx / render      persona、memory、tools（同一注册表）       调用同一 API
             │                                  │
             └──────────────┬───────────────────┴──────────────┐
                            ▼                                  ▼
                    eagent（工具调用/约束解码/             eproto（命令、schema、事件、
                    记忆/权限/重试/预算）                  spec、MCP 封装）
                            │
                            ▼
   ┌─────────────────────── ellm（LLM 运行时）───────────────────────┐
   │ model registry / GGUF / arch 适配 / tokenizer / chat template     │
   │ session / KV cache（分页、前缀共享）/ sampler / embeddings        │
   │ kernel backend trait（wgpu 内核；可选本地库或远程适配器）          │
   └───────────────┬───────────────────────────────────────────────────┘
                   │ 同一个 Device/Queue
   ┌───────────────▼────────── egpu ──────────────────────────────────┐
   │ Instance/Device/Queue；adapter 能力清单；显存预算；              │
   │ 帧调度（render 优先，LLM 分块让出）；资源标签；耗时统计            │
   └───────────────┬───────────────────────────────────────────────────┘
                   │
   ┌───────────────▼────────── erender ───────────────────────────────┐
   │ 最小实时渲染器：相机/灯光/图元/glTF 静态网格/PBR-lite/       │
   │ 离屏与画布输出；render graph（pass 为数据）；截图与校验          │
   └───────────────────────────────────────────────────────────────────┘
```

建议 crate 切分（依赖自上而下单方向；`win` 不进核心）：

```text
ecore        math / ids / time / deterministic rng / ordered containers（无 OS 依赖）
egpu         wgpu 封装、capabilities/limits、memory budget、frame scheduler、stats
erender      最小渲染器 + render graph + WGSL 资源（沿用 v0 的渲染部分）
eworld       场景 schema（JSON）、组件、validate、命令批事务（CoW checkpoints）
eproto       命令/事件定义、schema 生成、spec、错误码、JSON 协议、MCP
ellm         GGUF、arch 适配、tokenizer、chat template、session、KV、sampler、embed
ellm-kernels WGSL 内核（或外部 kernel backend 适配）
eagent       LlmAgent、工具注册、GBNF 约束解码、记忆/检索、权限与预算
eheadless    固定步长运行、LLM record/replay、golden、评测 harness
ecli / ewasm / ewin
```

## 5. LLM 运行时设计

### 5.1 模型资产
- 格式：**GGUF**（社区权重最多）。加载器只读元数据 + 张量；解析要有大小/数量上限，模型是不可信输入。
- **模型规格驱动**：从 GGUF metadata（arch、层数、隐藏维、head/GQA、FFN、RoPE 参数、词表、template 等）解析出"模型图"，由 arch adapter（`llama`、`qwen2`、`gemma`、`phi3` …）生成执行计划。v0 只保证 1–2 个家族；新增家族 = 一个 adapter。
- 量化：v0 支持 `Q4_0 / Q8_0`（+ F16/F32），后续加 `Q4_K/Q6_K` 等；反量化融合进 GEMV/GEMM；f32 累加为基线。KV cache 可选量化。
- **模型仓库**：按内容哈希；一个模型权重在 GPU 上只有一份，多个 session/agent 共享；引用计数 + LRU 驱逐；模型下载按需、带许可证确认与校验（默认测试模型：Qwen2.5-0.5B/1.5B-Instruct，Apache-2.0）。

### 5.2 Tokenizer 与模板
- 从 GGUF 的 tokenizer metadata 实现 BPE / SentencePiece；特殊 token 与 stop token 驱动自模型；轻量、WASM 友好。
- chat template：优先解析 GGUF 自带模板（Jinja 受限子集）；否则按模型家族内置；模板版本随模型清单固定，便于复现。
- tokenizer 与模型版本绑定并进 manifest；token 计数接口供上下文预算用。

### 5.3 内核（wgpu compute）
- v0 内核：RMSNorm、RoPE、QKV/GEMV（融合反量化）、GQA attention（tiled + online softmax，写 KV cache）、O-proj、SwiGLU/GeLU、LM head、embedding lookup、采样（top-k/top-p/temperature，可先在 CPU 上做但要尽量少回读）。
- **分片**：大权重按行/按层拆成多个 storage buffer（默认 limits 下），kernel 支持多绑定遍历或按 pass 切分；KV cache 用分页块。
- 基线遵守 WebGPU 默认 limits（workgroup ≤256、shared memory ≤16KB、≤8 storage bindings）；按 adapter 探测 f16/subgroups 作为可选快速路径，不影响正确性。
- pipeline 按（形状、量化类型）缓存；每步 decode 只提交必要的 dispatch；避免每层 CPU 同步。
- **每步只回读 token id**；不要把整段 logits 拉回 CPU。异步回读 + 状态机，与渲染帧交错。

### 5.4 Session 与 KV cache
- `Session` 持有对话/生成状态；**连续对话复用 KV**；paged KV（块大小如 64 token），页表在 CPU，块在 GPU storage；支持上下文上限与滑动窗口。
- **前缀缓存**：相同 system prompt/persona 的多个 agent 共享前缀 KV（跨 session），降低 prefill 成本。
- 取消（cancel）随时可发生：终止生成、回收临时块，权重保留。
- 显存预算：`weights + KV + render targets + scratch` 在 `egpu` 统一核算；不够时先驱逐空闲 session/前缀缓存/未用模型，仍不够则明确报错（不静默换模型/远程）。

### 5.5 调度与帧预算
- 请求：prompt → prefill（分块）→ decode（逐 token）→ 结束/取消。
- **分块**：prefill 每次提交固定 token 数（如 32–128）后让出；decode 每步后让出。**不提交超长单次 compute**，保证渲染有插队机会。
- 每帧预算（默认如 ≤4–6ms 推理提交 + 等待）由 `egpu` 配置；渲染 > 可交互 LLM 请求 > 后台 embedding。
- 多会话：M4 再做 continuous batching（一次权重搬运服务多个 decode 步）；v0 单会话。
- 异步回读用状态机驱动，绝不在主线程 `block_on`。
- 事件：`llm.token`、`llm.done`、`llm.error`、`llm.cancelled`；可订阅。

### 5.6 采样与结构化输出
- 参数：temperature、top-k、top-p、min-p、repetition/frequency/presence penalty、seed、max_tokens、stop 序列；greedy 可完全确定（同 adapter 同内核）。
- **语法约束解码**：从命令 schema/JSON Schema 生成 GBNF（或等价 token 位掩码），在采样前 mask 非法 token——保证工具调用一定是合法 JSON、参数类型正确（对应 Sculta/Jolteon 的 GBNF 做法）。
- 随机数用引擎可种子 PRNG；跨 adapter 浮点差异不承诺逐位一致，但同机同适配器可复现。
- 可选返回 logprobs（调试/评测用）。

### 5.7 Embeddings 与记忆
- `llm.embed(texts)` 复用同一内核栈（embedding 模型另加载，GGUF 小模型或内置轻量模型）；输出 f32 向量。
- 向量库：内存 + 持久化（native 文件；browser OPFS/IndexedDB）；用于 Agent 长期记忆检索和资产语义检索。
- 记忆策略（eagent）：对话滚动窗口 + 周期摘要 + 检索；模板可控，token 预算硬上限。

### 5.8 观测与测试
- 统计：TTFT、prefill/decode tok/s、每步耗时、KV 块使用、模型/权重字节、队列深度、每帧推理时间占帧比例；`egpu` 的 timestamp query 可用时给出 GPU 时间，不可用则明确标 `unavailable`。
- **Record / Replay**：记录 prompt→token 序列或采样种子，回放不依赖 GPU/模型，CI 可回归 Agent 行为与场景结果。
- **正确性**：CPU 朴素参考实现（小 toy 模型）逐算子对齐；真实模型上 greedy 输出与 llama.cpp 对比（目标：token 一致率 ≥95%，logits 误差在容差内；因 kernel 数值/量化不同不承诺逐位一致）。
- 设备丢失（device lost / 浏览器回收）恢复：重建 device，重新加载必要资源，会话报明确错误而非假死。

### 5.9 后端抽象（本地优先，远程可选）
- `LlmBackend` trait：本地 `WgpuBackend`（默认）、`RemoteBackend`（OpenAI 兼容 HTTP/SSE，native 与 browser fetch 都可）；session API 在上层统一。
- 用途：超显存的大模型、没有 WebGPU 的设备、或用户显式选择；默认不联网。能力声明（上下文长度、工具调用、流式）进 manifest，无法满足时明确报错，不静默降级/静默切换。

## 6. 与引擎的集成方式

场景里可以直接声明模型和 agent（示意，最终 schema 以 `eproto` 为准）：

```json
{
  "llm": {
    "models": { "npc": { "uri": "models/qwen2.5-0.5b-instruct-q4_0.gguf", "context": 2048 } },
    "agents": {
      "blacksmith": {
        "model": "npc",
        "system": "You are the village blacksmith. Only use the provided tools.",
        "tools": ["inspect", "apply"],
        "memory": { "window": 2048, "retrieval": false }
      }
    }
  }
}
```

命令与事件（同一 JSON 协议，外部 Agent 和引擎内 LLM 都走它）：

```json
{"op":"llm.load","model":"npc"}
{"op":"llm.generate","agent":"blacksmith","prompt":"把铁砧旁边的火盆点亮"}
{"op":"trace.subscribe","events":["llm.token","llm.tool_call","llm.done"]}
```

```json
{"event":"llm.tool_call","agent":"blacksmith","name":"apply",
 "args":{"revision":7,"ops":[{"op":"set","target":"brazier.light.intensity","props":{"value":3.0}}]}}
```

- **工具 = 引擎命令**：`inspect/query` 读状态，`apply` 原子批（带 revision CAS + `dry_run`），`render` 出图并返回图像/差异/校验。工具 schema 从命令注册表自动生成，再生成 GBNF 约束。
- **事务与纠错**：工具调用走 `apply`，失败整体回滚并把结构化错误码/定位回给 LLM，允许有限次重试（防止死循环：max_tool_calls、token 预算、超时）。
- **权限**：每个 agent 有工具白名单；默认不给文件/网络/任意代码类工具；浏览器内受沙箱约束；模型输出一律视为不可信输入。
- **异步**：agent 生成的命令在引擎事件循环中应用；渲染帧不受影响；需要帧内确定行为时用 record/replay 或固定响应缓存。
- **外部接口保留**（v0 设计的 4 个 MCP 工具 `eval / inspect / tx / render` 不变），只是现在这两类客户端共享一个工具层。
- 无模型/无 WebGPU 时：agent 明确返回 `unavailable`，场景可以挂静态 fallback 行为，不崩。

## 7. Web/WASM 具体方案

- 构建：`wasm32-unknown-unknown` + `wasm-bindgen`；**wasm 里只启用 wgpu 的 `webgpu` 特性**（浏览器做 WGSL→GPU 编译，不把 naga/wgpu-core 编进去；实测 wgpu 部分 67KB raw / 29KB gzip）；native 侧照常用 naga。
- 初始化全异步：`navigator.gpu` → adapter → device（请求默认 limits，必要时按 adapter 申请更低/更高）；无 WebGPU 返回明确错误码。
- 模型加载：`fetch` 流式/分片写入 GPU buffer；`Cache Storage` 缓存；支持 `device.lost` 重建；进度事件。
- JS API（`ewasm`）：`engine.create()` → `engine.llm.load(uri, opts)` / `session.generate(...)` / `engine.apply(ops)` / `engine.render()`；Promise 与事件流并存；同样命令在 native 的 CLI/MCP 与浏览器的 JS API 语义一致。
- 无头 Agent 圈仍以 Native CLI/MCP 为主（Node/Edge 默认没有 WebGPU）；浏览器端用于交互与展示。若需要 Node/Deno 无头出图，Deno 等带 WebGPU 的运行时可用；Node 侧如需推理/渲染需另配 WebGPU 运行时（或在 M5 评估 CPU 后备，属可选项）。
- WASM 体积预算：引擎 + 内核总 **gzip < 2MB**（尽量 <1MB）；模型权重永远不打包；CI 做体积门槛和冷启动基准。
- 浏览器最低目标：支持 WebGPU 的 Chrome/Edge 最新版（不依赖 subgroups/f16 扩展）；Safari/Firefox 以各自 WebGPU 成熟度为准，做兼容性矩阵而不是硬性承诺。

## 8. 复用还是自研

现状（2026-12，均为公开信息，做选型要重新核实）：
- [cera](https://github.com/hyeons-lab/cera)（0.7.6，MIT/Apache-2.0）：Rust LLM 推理，GGUF、量化内核、CPU SIMD + 可选 `wgpu` 后端、session/前缀缓存/流式 token，有 wasm 产物；较年轻（2026-06 起）。
- [inferi](https://github.com/dimforge/inferi)（Dimforge，活跃开发）：rust-gpu 写 shader、经 wgpu 跑 Vulkan/WebGPU；支持 Llama、Qwen、Whisper；明确"可能缺特性"。
- [burn_llama](https://crates.io/crates/burn_llama)（0.2.0，Apache-2.0）/ Burn 的 WGPU 后端：Llama 3 / LLM2Vec，有 native WGPU + 浏览器 WebGPU；**注意它是文本条件编码用途的 crate，不是通用对话推理**；它的"每阶段让出 GPU 以便渲染/输入推进"值得借鉴。
- WebLLM / Transformers.js（JS）：浏览器推理的事实基线，拿来对标性能，不作为 Rust 内核。
- candle：强但主要 Metal/CUDA，不走 wgpu，不适合当浏览器主路径。

建议：**短期不自研全部推理内核**，但**引擎的 LLM 集成层必须自研**（session、KV 管理、调度、采样、模板、工具、评测、Record/Replay）。做法：

1. 先做 2–4 天 spike：在最小 wgpu 程序里分别接入 cera / inferi / burn_llama（如可行），跑 Qwen2.5-0.5B Q4（native + 浏览器 WebGPU），量：wasm 体积、设备共享能力（能否使用我们传入的 Device/Queue）、tok/s、TTFT、支持模型、许可证、外部依赖。
2. 若某库通过（尤其"能在外部 device 上跑 + wasm 体积可接受"），把它作为 `KernelBackend` 适配到 `ellm` 下面；否则自研最小内核集：v0 只做 `Q4_0/Q8_0` + Llama/Qwen2 架构（RMSNorm/RoPE/GQA/SwiGLU/LM head）。内核是 WGSL 字符串，对 wasm 体积影响相对小。
3. 不自研的底线：不自己造通用张量框架、autograd、多后端编译；不引入 Burn 这类大框架进 wasm（除非体积测试通过）。

## 9. 里程碑（验收导向）

- **M0 可行性 spike（2–4 天）**
  - 基准：Qwen2.5-0.5B Q4 在 native 与 Chrome/Edge WebGPU 上（若使用现有库与自研 GEMV 各一份更好）。
  - 输出：`docs/spike-llm.md`（体积、tok/s、TTFT、设备共享、模型支持、许可证）+ 明确的 kernel 路线选择。
- **M1 基座（约 1 周）**
  - `egpu`（共享 device、能力清单、显存预算、帧调度接口）+ 最小 `erender` 离屏/画布出图 + wasm 构建管线与体积门槛。沿用 v0 M0 的验收（同场景 native/wasm 出图）。
- **M2 LLM 运行时 v0（约 2–3 周）**
  - GGUF 加载、tokenizer/chat template、单 session 流式生成、采样、KV cache、取消、错误码；native + 浏览器 WebGPU。
  - 验收：greedy 输出与 llama.cpp 对比 ≥95% token 一致（20 条 prompt）；同 adapter 固定种子可复现；报告 TTFT/tok/s/内存；浏览器页面可加载模型并逐 token 显示。
- **M3 引擎集成 v0（约 2 周）**
  - 场景/命令/事件接入 llm（load/generate/cancel/embed）；LlmAgent；GBNF 约束的工具调用 → `apply` 事务；显存预算与帧预算调度。
  - 验收：Agent 能在 ≤8 次工具轮次内完成 10+ 个场景任务（改灯光/材质/位置/增删物体并渲染验证），渲染在生成期间保持可交互（测量帧时间，不出现主线程长阻塞）；非法工具调用被约束解码挡住或回滚后能重试。
- **M4 多会话/记忆/评测（约 1–2 周）**
  - 权重共享 + 多会话/前缀缓存；continuous batching（可后置）；embedding + 检索记忆；Record/Replay；外部 MCP 工具接同一注册表；基准套件与硬件矩阵。
- **M5+**
  - 更多架构/量化（Q4_K 等）、f16/subgroups 加速路径、投机解码、视觉/音频模型、远程后端/router、更大 Native 模型、更多渲染能力。

## 10. 评测与指标

- **正确性**：算子/toy 模型对 CPU 参考；真实模型对 llama.cpp（greedy token 一致率、logits 误差）；确定性（固定种子、同适配器重复运行一致）。
- **性能**（targets，需在真机上验证后再定稿）：
  - 浏览器 Qwen2.5-0.5B Q4，笔记本独显：decode ≥ 20 tok/s，TTFT（200-token prompt）< 1s；核显 ≥ 8 tok/s。
  - Native Qwen2.5-1.5B Q4，8GB 级独显：decode ≥ 30 tok/s。
  - 生成期间渲染：60fps 场景平均帧时间增加受控（如 ≤20%），无单次主线程阻塞 >16ms。
  - WASM 总量 gzip < 2MB（不含模型）；模型/会话内存可解释（budget 报表）。
- **Agent 任务评测**：同一组场景任务（见 M3）与外部 LLM API + 命令层基线对比：成功率、工具轮数、非法调用率、端到端与首响应时间、token 数；加上离线/无网络场景（本地推理的独有优势）。
- **可用性**：模型加载、慢设备、设备丢失、内存不足、缺 WebGPU 时给出明确错误与建议。

## 11. 风险与对策

| 风险 | 对策 |
|---|---|
| WebGPU 性能/显存受限（无矩阵核心、buffer 上限、f16 不可用） | 只承诺 0.5B–2B 量化的浏览器范围；量化存储 + f32 累加基线；权重/KV 分片；可选 f16/subgroups 快速路径；native 跑大模型 |
| WebGPU/浏览器兼容性与驱动差异 | 能力清单 + 兼容矩阵；基线只用默认 limits；不支持时明确报错，不静默降级 |
| 推理库不成熟/API 变动（cera/inferi/burn_llama 都年轻） | 用 spike 做 gate；`KernelBackend` trait 隔离；锁定版本；必要时改为自研最小内核 |
| WASM 体积膨胀 | WebGPU-only 不编 naga/wgpu-core；不引入大 ML 框架进 wasm；CI 体积门槛 |
| 推理与渲染争抢 GPU | 分块提交 + 帧预算 + 优先级；先测后调；记录帧时间分布 |
| 数值/量化正确性、tokenizer/template 差异 | 与 llama.cpp/CPU 参考对齐；对每个支持的模型/量化做 golden；tokenizer 随模型版本固定 |
| 模型许可证（Llama/Qwen/Gemma 等） | 不打包权重；按需下载 + 许可证提示 + 校验；默认测试模型选 Apache-2.0 |
| 工具调用的安全/提示注入（LLM 能改场景） | 工具白名单、schema/GBNF 约束、事务回滚、token/轮次/时间预算；不给文件/网络/代码执行类工具 |
| 需求膨胀成"通用 ML 框架/通用引擎" | Non-goals 写死；每个里程碑有验收和基准；只加对闭环有直接价值的模型/内核 |
| 与 WebLLM/llama.cpp 正面比速度不占优 | 不比裸速度；主打同引擎集成、工具闭环、可复跑、共享设备与帧调度 |

## 12. 待你拍板

1. **首要用例**：NPC/对话、程序化内容生成、还是让引擎内 Agent 操作场景？这决定 v0 的模型大小、prompt 模板、工具集与性能目标。
2. **目标硬件**：浏览器先保笔记本独显还是也要照顾集显/移动端？Native 目标显存多大？
3. **是否接受 v0 用第三方推理内核库**（cera/inferi 等，先 spike），还是一开始就要自研内核（差异化更大但慢 2–3 个月）？
4. **本地优先的严格程度**：默认绝不联网、远程后端只是可选；还是允许"小模型本地 + 大模型远程"的路由？
5. 模型默认选谁（建议 Qwen2.5-0.5B/1.5B-Instruct，Apache-2.0）以及是否允许用户自行下载 GGUF。
