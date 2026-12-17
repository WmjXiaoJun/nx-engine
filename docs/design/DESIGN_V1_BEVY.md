# 基于 Bevy 的 LLM-native 引擎设计（V1-Bevy）

- 日期：2026-12-15
- 决策：底座用 **Bevy 0.20.1**，不 fork；引擎 = Bevy + 我们的 LLM 插件套件。
- 继承自 `DESIGN_V1.md` 的原则仍然成立：LLM 是内核子系统、本地优先、与渲染共享同一 GPU 设备、Web/WASM 一等、JSON 场景/稳定 ID/事务化命令、可复跑可评测。变化的是：不再自研 `egpu` 和 `erender`，它们由 Bevy 提供；本次要落地的是"如何把本地 LLM 推理深度接进 Bevy"。
- 已核实的事实（2026-12-15）：
  - Bevy 0.20.1 使用 **wgpu 30**、edition 2024、**MSRV 1.97.1**（当前本机是 rustc 1.91.1，需要升级工具链）。来源：[Bevy Cargo.toml](https://github.com/bevyengine/bevy/blob/v0.20.1/Cargo.toml)、[bevy_render Cargo.toml](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_render/Cargo.toml)。
  - 0.20.1 同时有 `bevy/webgl2`（默认 web 后端）与 `bevy/webgpu` 两个 feature（`webgl2 → bevy_internal/webgl`，`webgpu → bevy_internal/webgpu`）。
  - WASM 体积参考：0.17.3 实测 18.9MB raw / 5.5MB gzip（3D+PBR 等，空相机，`wasm-opt` 后）；0.20 游戏 WebGL2 实测 ~30MB raw / 压缩后约 5MB。WebGPU-only 的体积要在 M0 实测（预期会小一些，但仍远大于薄引擎）。

## 1. 定位

- 以 **Bevy 插件套件**的形式交付：用户 `app.add_plugins(...)` 就能在 Bevy 里本地跑 LLM；模型、session、agent 都是 ECS 资源/组件；token 通过事件/消息流出；LLM 通过工具调用读写场景，渲染结果作为反馈。
- 不 fork Bevy：所有东西先做成插件/crate；必须改 Bevy 的部分优先上游贡献，实在不行才 patch，且控制范围。
- 与现有生态的关系：

| 现有项目 | 是什么 | 我们的关系 |
|---|---|---|
| [`bevy_llm`](https://crates.io/crates/bevy_llm) | 远程 LLM API 的最小 wrapper（OpenAI 兼容等），**不是本地推理**；crate 名已被占用 | 不重名；远程 API 只作为我们 `RemoteBackend` 的同类可选项，不是核心 |
| [`bevy_gpu_compute`](https://github.com/Sheldonfrith/bevy_gpu_compute) | Bevy 里的通用 GPU compute 插件（Rust 写 shader） | 借鉴其 render-world 管线接法；不依赖它做 LLM |
| [`bevy_laya`](https://github.com/ParkSnoopy/bevy_laya) | Bevy 0.19 + burn-laya 的推理适配 | 参考"推理如何作为 Bevy 模块接入"的执行契约 |
| [`bevy_remote`](https://docs.rs/bevy_remote) / BRP、[bevy_fairy](https://github.com/dark-incorporated/bevy_fairy) | 外部 Agent 的调试/控制接口 | 复用 BRP + 自定义方法；MCP 封装参考/可选复用 bevy_fairy 的截图、输入注入、experiment 回滚 |
| [`cera`](https://github.com/hyeons-lab/cera)、[`inferi`](https://github.com/dimforge/inferi)、[`burn_llama`](https://crates.io/crates/burn_llama) | wgpu 上的 Rust 推理内核/库，版本较新 | M0 spike 评估，受 wgpu 版本约束（见 §2.2） |

## 2. 架构（Bevy 版图）

```text
Main World（Bevy ECS）
  ┌────────────────────────────────────────────────────────────────────┐
  │ 我们的组件/资源/消息/系统                                             │
  │  LlmAgent { model, system, tools, memory, limits }                │
  │  LlmModels（模型注册表）、LlmSessions、LlmBudget、LlmStats            │
  │  语义场景层：JSON 场景 / 命令批（事务、revision）/ 语义快照            │
  │  工具注册表：inspect / apply / render / query（外部 Agent 与引擎内 LLM 共用）│
  │  BRP 自定义方法（bevy_remote RemotePlugin::with_method）+ MCP 封装     │
  └───────────────┬────────────────────────────────────────────────────┘
                  │ 请求：channel / ExtractResource（异步，不阻塞主线程）
                  │ 结果：token / 统计 / 错误 → channel → 主世界消息/事件
  Render SubApp（Render World，Bevy 渲染）
  ┌───────────────▼────────────────────────────────────────────────────┐
  │ 我们的 LLM Compute 插件                                              │
  │  - WGSL 内核（RMSNorm/RoPE/GEMV 融合反量化/attention/SwiGLU/LM head）│
  │  - RenderStartup 里建 pipeline/布局/缓冲区；Render 调度或自建 top-level│
  │    render graph node 每帧执行 chunk（prefill 分块、decode 逐步）      │
  │  - 权重按层/分片存 storage buffer（默认 WebGPU limits 下）            │
  │  - map_async 异步回读 token id → 汇总后发回主世界                      │
  └───────────────┬────────────────────────────────────────────────────┘
                  │ RenderDevice / RenderQueue（与 Bevy 渲染共用）
  Bevy 渲染：相机、PBR、灯光、glTF、阴影、UI、后期……（视图输出即 LLM 可看的反馈）
```

### 2.1 两个关键架构决定

**A. 共享 GPU 设备**（推荐，目标形态）
- 把推理计算放进 Bevy 的 **Render World**：`RenderDevice`/`RenderQueue` 与 Bevy 渲染共用；使用 `RenderStartup` 建资源（0.20 已从 `FromWorld/finish` 迁移到 `RenderStartup`），在 `Render` 调度中的系统或自建 top-level render graph node 里每帧提交有限工作。
- 主世界 ↔ Render World：用 channel / `ExtractResource` 传请求与配置；Render World 写回 token、统计、错误，主世界转成事件。原生渲染是多线程的（pipelined rendering），channel 必须 `Send`；wasm 下同线程。
- 异步回读：`map_async` 回调在 Render World 收集；不要在主线程 `block_on`。token 每步只回读少量字节（token id + 元数据）。
- 参考 Bevy 自带示例的写法：`examples/shader/compute_shader_game_of_life.rs`、`examples/shader/gpu_readback.rs`（0.20 的 API 名称以本版本为准）。

**B. 独立 Device（仅作 M0 回退方案）**
- 在后台线程（native）或主线程异步（wasm）里用 **wgpu 30** 建独立 Device（必须和 Bevy 同版本，否则类型不兼容），跑 LLM；与 Bevy 只通过消息通信。
- 优点：不碰 Render World，最快验证；缺点：不能共享 buffer/texture，显存与绑定额外开销，不算"内核级集成"。**只用于 spike；若 A 的接法验证通过就迁到 A。**

### 2.2 wgpu 版本锁定（非常重要）
- Bevy 0.20.1 固定 wgpu 30。任何想"用同一个 Device"的推理库/内核必须基于 **wgpu 30**；依赖 wgpu 31 的第三方库（cera/inferi 等当前未必对齐 30）**不能**共享设备，只能独立 Device 或改动代码。
- 选择：**自己写 WGSL 内核**（直接对接 Bevy 的 RenderDevice，wgpu 30），v0 只做 `Q4_0/Q8_0 + Llama/Qwen2 架构`；或在 M0 验证 cera 的源码能否以 MIT/Apache 许可 vendor 并降到 wgpu 30 的 kernel 层。Burn 自带后端/Device，不适合共享路径，最多作为 Native 性能参考。
- 升级策略：跟着 Bevy 的 wgpu 版本走；升级只在 Bevy 里程碑做；内核 API 与我们自己的 plugin API 隔离。

### 2.3 Crate 切分（名字待定，避免与 `bevy_llm` 冲突）

```text
<x>_llm_core      不依赖 Bevy：GGUF 解析/arch 规格、tokenizer、chat template、
                  session/KV 管理（页表）、sampler、embeddings 接口、GBNF
<x>_llm_compute   Bevy 插件：WGSL 内核、RenderStartup 资源、Render 调度/render graph
                  node、异步回读、channel、单帧预算、设备丢失恢复
<x>_llm_agent     LlmAgent 组件、工具注册表、GBNF 约束、记忆/检索、权限与预算、
                  重试/错误反馈、transcript、record/replay
<x>_llm_scene     JSON 场景语义层（稳定 ID）、命令批事务、语义快照、基于
                  bevy_reflect 的 schema 生成；与 BSN/DynamicScene 的导入导出可选
<x>_llm_proto     BRP 自定义方法、`spec`、MCP 薄封装（4 工具：eval/inspect/tx/render）
examples/         最小 Bevy 工程：本机 0.5B 模型 + 场景 + agent
```

### 2.4 Bevy 侧集成点

- **组件/资源**：`LlmAgent` 作为组件挂在实体上（NPC 实体天然携带）；`LlmModels/Sessions/Budget/Stats` 资源；`LlmToken/LlmDone/LlmToolCall/LlmError` 作为 Bevy 消息/事件（0.20 中缓冲事件叫 Message，生命周期/观察者用 Observer，以本版本 API 为准）。
- **调度**：`Update` 里驱动 Agent 逻辑/工具执行/应用命令；推理提交与回读在 Render World 由 `llm_compute` 决定每次提交多少（prefill 分块 / 每 session 每帧 decode 步数），受 `LlmBudget` 限制；渲染优先。
- **资产**：实现 `AssetLoader` 加载 `LlmModel`（GGUF）或独立流式 loader；用 Bevy `AssetServer` 的异步加载/句柄/依赖追踪；权重上传 GPU 在 Render World 做；浏览器走 fetch；模型不进仓库、不打包。
- **场景**：Bevy 0.20 的 BSN 是 Rust 宏，适合人来写；LLM 产出的场景/编辑仍用 JSON 命令层（事务、校验、错误定位），通过 `bevy_reflect` 的类型信息生成 schema 并映射到 ECS；保存时可选导出 `DynamicScene`/`.scn.ron`。
- **反射/语义**：schema 与 `describe` 从 `bevy_reflect` 的 `TypeRegistry` 生成，不自建第二套类型系统；但对 LLM/外部 Agent 默认暴露**语义化快照与命令**（命名实体、角色、组件投影），原始 ECS 查询作为调试通道（BRP 原生方法）。
- **外部 Agent 接口**：用 `bevy_remote` 的 `RemotePlugin::with_method(name, handler)` 注册我们的方法（如 `llm/load`、`llm/generate`、`world/apply`、`world/snapshot`、`render/capture`）；`rpc.discover` 暴露清单；MCP 封装只做薄转发（4 个工具），具体可参考/复用 bevy_fairy 的 `observe/diff/screenshot/input/experiment` 模式。**不再自造传输协议**。
- **测试**：Bevy headless 运行（MinimalPlugins + RenderPlugin 离屏）做场景/渲染/推理 golden；固定种子 + record/replay；CI 建 native 与 wasm 两套。

## 3. Web/WASM（Bevy 语境下）

- **必须显式用 WebGPU**：Bevy 的 web 默认是 WebGL2，没有 compute；`bevy/webgpu` 才是 WebGPU。我们的浏览器构建要启用 `bevy/webgpu`（并可在 WebGPU 不可用时退化为"仅渲染/远程 LLM"的 WebGL2 构建，可选）。先支持 Chrome/Edge 最新版，Safari/Firefox 按各自 WebGPU 成熟度做兼容矩阵。
- 体积预期：Bevy 自身 5MB+ gzip 量级（M0 实测 WebGPU-only 能降到多少，仍会远大于我们之前测的 wgpu 29KB gzip）；**模型权重单独下载**（按需/用户确认/缓存）。接受这个代价换取生态。可以按 Bevy Book 做 `default-features=false` + 按需 feature、`opt-level="z"`、LTO、strip、`wasm-opt -Oz` 压体积，但不要为压体积砍掉 Bevy 的核心价值。
- 单线程假设：不依赖 SharedArrayBuffer/COOP-COEP；Bevy 任务与我们的推理都用异步；Render World 在 wasm 上与主线程同一线程，仍走异步状态机。
- 加载：模型经 `fetch`/AssetServer 流式加载 → 分块上传 GPU（遵守 WebGPU 默认 limits：单 buffer 256MiB、单 storage 绑定 128MiB、每 stage 8 个 storage buffer、workgroup shared 16KiB、invocations ≤256）；KV/权重分片；浏览器缓存用 Cache Storage/OPFS。
- 无头 Agent：Node/Edge 默认没有 `navigator.gpu`，所以 CLI/MCP 无头循环仍在 Native；浏览器端是同一套 Rust 核心 + WebGPU 的交互/演示目标（Deno 等带 WebGPU 的运行时可用）。
- 兼容性基线：不依赖 subgroups（Chrome/Edge 144+）或 `shader-f16`（按 adapter 探测）；基线 = 量化存储 + f32 累加。

## 4. 我们得到什么、付出什么

| 得到 | 代价 |
|---|---|
| ECS/Schedule、资产管线、成熟 3D 渲染（PBR/阴影/glTF/UI/音频/动画）、反射与场景、BRP、wasm 平台支持、庞大社区与生态插件（物理、导航、UI、动画…） | WASM 5–10MB gzip（接受）；编译时间长；API 迭代快（必须 pin 版本并定期迁移）；Render World/多线程渲染的接入复杂度；wgpu 版本跟随 Bevy（30），不能直接吃 wgpu 31 生态；`bevy_llm` 名字已被占用 |

缓解：固定 `=0.20.1`，升级只在里程碑；只用稳定公共 API，需要时封装；内核与渲染 details 隔离在 `*_llm_compute`；不 fork，只做插件/上游贡献；CI 缓存编译、体积与性能门槛纳入验收。

## 5. 里程碑（Bevy 版）

- **M0 Spike（2–4 天）**
  1. 升级 rustc 到 1.97.1+，装 wasm32 目标；建最小 Bevy 0.20.1 工程（headless 渲染 + wasm）。
  2. 实测：Bevy wasm 在 `webgpu` vs `webgl2` feature 下的体积/启动；`bevy/webgpu` 下浏览器能否出图。
  3. 在 Render World 用 `RenderDevice` 跑通一个 chunked GEMV 微内核 + 异步回读 → 主世界收到结果（证明共享 Device 路径可行；参考 Bevy compute 示例）；对比"独立 Device"方案。
  4. 检查 cera/inferi/burn_llama 的 wgpu 版本与许可证；给出"借代码/自研 WGSL"结论（预期 wgpu 版本不匹配 → 自研内核）。
  5. 用 Qwen2.5-0.5B Q4 在 native 与 Chrome/Edge 上测基础 tok/s、TTFT（可先用最简实现）并记录基线。
  - 产出：`docs/spike-bevy-llm.md`。
- **M1 `*_llm_core` + `*_llm_compute`（约 2–3 周）**
  - 单 session：GGUF（Qwen2.5-0.5B，Q4_0/Q8_0）、tokenizer/chat template、KV cache、采样、流式 token 事件；native + 浏览器 WebGPU。
  - 验收：greedy 与 llama.cpp 对比 ≥95% token 一致（20 条 prompt）；同 adapter 固定种子可复现；报告 TTFT/tok/s/显存；生成时渲染帧时间受控（帧预算生效）。
- **M2 Bevy 集成与工具层（约 2 周）**
  - `LlmAgent` 组件/资源/消息；JSON 场景 + 语义命令层；工具 `inspect/apply/render` + GBNF 约束 → 事务化 apply（revision CAS、回滚、错误回传重试）；BRP 自定义方法 + MCP 薄封装；Bevy 截图/读回作为反馈。
  - 验收：10+ 场景任务（改灯光/材质/位置/增删物体并渲染）Agent 成功率、工具轮次、非法调用率达标；外部 Agent 用同一工具层完成任务；生成期间帧率稳定。
- **M3 多会话、记忆与评测（约 2 周）**
  - 权重/前缀 KV 共享；多 session 调度（continuous batching 可后置）；embedding + 检索记忆；record/replay；评测套件；设备丢失恢复；wasm 体积/启动/性能门槛；Bevy 版本升级演练。
- **M4+**：更多架构/量化（Q4_K 等）、f16/subgroups 快速路径、投机解码、视觉/音频、远程后端/router、UI/动画/物理生态集成（Bevy 优势区）。

## 6. 风险（Bevy 特有）

| 风险 | 对策 |
|---|---|
| wgpu 30 锁死，第三方推理内核多在 31+ | 自研 WGSL 内核 / vendor 适配降到 wgpu 30；spike 验证；隔离在 `*_llm_compute` |
| Bevy WASM 体积 5–10MB gzip、启动慢 | 接受；`default-features=false` + 按需 feature；WebGPU-only；CI 监控；权重分开；必要时路由/懒加载 |
| 默认 web 后端是 WebGL2，没有 compute | 浏览器构建显式启用 `bevy/webgpu`；不支持的浏览器退化为仅渲染/远程 LLM 并明确提示 |
| Render World 接入复杂、多线程渲染/回读时序 | 先用 Bevy compute 示例验证 A 方案；B 独立 Device 作为回退；异步状态机，绝不同步阻塞；每帧预算 |
| Bevy API 频繁变动、编译慢 | pin `=0.20.1`；只用公共稳定 API；里程碑升级；CI 缓存；封装我们的 API 不暴露 Bevy 细节 |
| 与 `bevy_llm` 等名字/功能混淆 | 换 crate 命名（如 `bevy_llm_core/` 或产品前缀）；文档说明与 `bevy_llm`（远程 wrapper）的区别 |
| 吞吐不如 llama.cpp / WebLLM | 不拼裸速度；护城河是 Bevy 内 LLM × ECS/场景 × 工具闭环 × 可复跑 × WebGPU 浏览器可运行 |
| 直接在场景里让 LLM 改世界（提示注入/越权） | 工具白名单、GBNF/schema 约束、事务回滚、轮次/token/超时预算；不开放 fs/网络/任意代码工具 |
| 模型许可证 | 不打包权重；按需下载 + 许可证提示 + hash 校验；默认测试模型 Qwen2.5-0.5B/1.5B-Instruct（Apache-2.0，使用前再核实） |

## 7. 需要拍板

1. **版本策略**：固定 Bevy `=0.20.1`，里程碑才升级（推荐）；还是追 `main`？
2. **交付形态**：插件套件 + 示例 app（推荐，不 fork），还是 fork 一个 Bevy 定制引擎？
3. **浏览器**：v0 只支持 WebGPU（Chrome/Edge；Safari/Firefox 最新版按成熟度）；WebGL2 只做"仅渲染/远程 LLM"降级，可以吗？
4. **推理内核**：M0 spike 后二选一——自研 WGSL 内核（推荐，控制力/体积/共享 Device）或先 vendor/适配 cera 等库（快，但 wgpu 30 适配和升级风险）？
5. 已有 `bevy_llm` 名字被占用；命名上是否有偏好（新前缀 / 随产品名）？
