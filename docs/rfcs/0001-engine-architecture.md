# RFC-0001: 引擎总体架构（LLM-native，基于 Bevy fork）

- 状态：已接受（P0 实施中）
- 日期：2026-12-15
- 依据：仓库根目录 `DESIGN_V3.md`、`MODEL_LAYER.md`、`DECISIONS.md`（设计与决策记录，不在本仓库历史内）。

## 摘要

以 **Bevy 0.20.1** 为底座 fork 出本引擎。产品形态是"**没有传统编辑器**"的 LLM-native 通用引擎：

- 运行时完整（渲染、动画、物理、音频、导航/AI、UI、网络、脚本、资产/烘焙、构建、诊断），由 Bevy 与我们新增的 `nx_*` crate 提供。
- 创作界面 = 文本（JSON 场景 + 领域小 DSL）+ 命令/工具 + 校验/预览/回放；**LLM 是编辑器**。人只保留极薄的 Studio（视口、提示、变更审核、状态）。
- 模型接入层统一本地与远程：内置 wgpu 推理、本地推理服务器、远程 API、自托管 Gateway；首发 Tier-1 提供商为 **DeepSeek**。
- 所有能力都必须无 GUI 可操作、可测试；任何状态变更都经过可撤销的事务命令。

## 底座与 Fork 纪律

- 基线：`bevy v0.20.1`（commit `a0577b5`），wgpu 30，edition 2024，**MSRV 1.97.1**。
- 本仓库直接 fork Bevy 社区仓库；`upstream` remote 指向上游，我们的分支为 `nx/main`。所有 Bevy crate 保留原名与路径；我们的 crate 放在 `crates/nx_*`，加入同一个 workspace（Bevy workspace `members = ["crates/*"]` 自动包含）。
- 补丁最小化：能通过新 crate 实现的绝不改 `bevy_*`；必须修改时单独提交并说明理由，优先回馈上游。同步策略：跟每个 Bevy release（不长期落后一个版本）。
- 目前**未修改任何 Bevy crate**（P0 阶段全部为新增 crate）。

## 代码结构（P0 现状）

| crate | 职责 | 状态 |
|---|---|---|
| `nx_scene` | 场景数据模型（JSON、稳定 ID）、结构校验、语义 diff、活动相机解析 | ✅ 已实现（11 tests） |
| `nx_commands` | 命令枚举、`CommandBatch`、revision CAS、原子 dry-run、undo/redo/restore | ✅ 已实现（13 tests） |
| `nx_llm_api` | 统一 LLM 类型与 `ProviderAdapter` trait、流式事件、能力/错误/用量模型、`collect_chat` | ✅ 已实现（4 tests） |
| `nx_llm_provider_openai` | OpenAI 兼容协议适配器 + **DeepSeek profile**（reasoning_content、工具流、JSON、错误映射、模型列表） | ✅ 已实现（10 tests，mock HTTP 契约测试） |
| `nx_cli` | `nx validate / apply / diff` 文本与 JSON 输出 CLI | ✅ 已实现 |
| `nx_image_diff` | 渲染反馈：PNG 差异指标（changed 比例/平均误差/bbox）+ 高亮 diff 图 + CLI | ✅ 已实现（4 tests） |
| `nx_bevy_render` | 基于 Bevy 的无头渲染：nx 场景 → 离屏 PNG（`SubApps` 手动驱动 + `Screenshot`） | ✅ P0 验证通过（640×360，RTX 3080 Ti / Vulkan，27 帧） |
| `nx_llm_compute` | Bevy Render World 共享 RenderDevice 的计算 spike：WGSL GEMV、按帧分块、异步回读 | ✅ Spike 验证通过（8×16，2 行/帧，7 帧，最大误差 ~3e-8） |
| `nx_llm_agent` / `nx_proto` | Agent 工具循环、GBNF、BRP/MCP 工具面 | ⏳ 后续 |
| `nx_demo` | LLM 工具闭环 demo（mock / DeepSeek、渲染、diff、undo） | ✅ 已实现（21 tests；mock 端到端通过，真实 DeepSeek 路径待 key 联调） |
| `apps/studio` | 极薄 Studio（视口/提示/变更审核/状态） | ⏳ 队友实现中（mock 后端） |

依赖方向（禁止反向）：`nx_scene` → `nx_commands` / `nx_cli`；`nx_llm_api` → `nx_llm_provider_*`；`nx_bevy_render` 依赖 Bevy 渲染与 `nx_scene`。`nx_scene`/`nx_commands`/`nx_llm_api` 不依赖 Bevy、文件系统或墙钟时间。

## 关键设计不变式

1. **Text is the project**：场景是 JSON（`$schema` 入口、稳定 ID、可 diff、规范化 formatter）；无隐藏编辑器状态。
2. **一切修改都走命令批**：`expected_revision` CAS、dry-run、整体回滚、undo/redo、Validation Gate、错误带稳定 code/path/hint/details。
3. **LLM 工具 = 命令**：工具 schema 从命令/组件元数据生成；外部 Agent 与引擎内 LLM 使用同一工具注册表；破坏性操作有白名单/预算/确认档（后续）。
4. **模型接入统一**：`ProviderAdapter` 的流式事件覆盖文本/推理/工具/用量/结束；能力不支持时显式 `UnsupportedCapability`，不静默降级；DeepSeek 为首发 Tier-1，其余（Anthropic/Gemini/Azure 等）按路线图添加。
5. **默认 local-first + Gateway 持密钥**：云端调用需显式策略；浏览器/多用户经 Gateway。
6. **无 GUI 可测**：所有能力可由 CLI/tool/测试驱动；CI 不需要窗口、不需要真实 API key（mock 夹具）。
7. **原生与浏览器同源**：核心 crate 避免平台相关依赖；Web 目标只启用 wgpu `webgpu`（浏览器编译 WGSL），模型权重不进 WASM。

## P0 验收（当前目标）

- Fork + 工具链 + CI 就绪；RFC 落盘。
- 场景/命令/LLM API/DeepSeek 适配层：库测试 + mock 契约测试通过。
- Bevy 无头渲染：`examples/nx/minimal_scene.json` 渲染成 PNG，场景修改（暖光批次）前后可生成两张图并做 diff。— ✅ 已验证（diff：33.8% 像素变化，bbox 640×164）。
- Bevy Render World 共享设备计算 + 异步回读最小验证（spike）。— ✅ 已验证。
- 最小 Studio/工具闭环：mock 或 DeepSeek 输出命令批 → 校验 → 应用 → 渲染 → 审核/撤销。

## 非目标（P0/P1 不做）

传统编辑器 UI（停靠面板/图编辑器/时间线/蓝图）；UE 级渲染上限；本地 MoE/VLM；移动/主机；训练/微调；完整网络复制。详见 `DESIGN_V2.md` / `DESIGN_V3.md` 的 Non-goals。

## 风险

- Bevy 0.20 尚未 1.0，API 迁移多 → 固定基线、里程碑升级、封装稳定公共 API。
- `nx_bevy_render` 依赖 Bevy 的 `Screenshot`/`SubApps` 行为，需在版本升级时回归。
- Render World 内 LLM 计算与渲染共享设备需要谨慎的调度/回读（见后续 RFC）；独立 Device 作为回退。
- 模型与提供商 API 变动 → 适配器 + mock 契约测试；目录数据驱动。
