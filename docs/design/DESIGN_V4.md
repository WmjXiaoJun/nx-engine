# DESIGN_V4 — 完整且可执行的 LLM-native 引擎（P2 起点）

- 日期：2026-12-17
- 状态：**P2 起点设计基线**。§1 是"现在到底有什么"的唯一口径；`engine/docs/rfcs/0004-studio-operable-api.md`、`0005-local-llm-interface.md` 与 `0006-runtime-preview.md` 是本文的契约附件。
- **P2-1 进展（2026-12-17 晚）**：持久化/诊断（`P2_1_REPORT.md`）与**烘焙运行时预览**（`RFC-0006` / `P2_1_RUNTIME_REPORT.md`：`runtime` + `motion` 数据、单 App 序列帧烘焙、Studio Play/Pause/Step、Motion/Runtime 编辑）已落地；§3.1 的“运行时循环”当前为 baked frames，**不是**实时固定步长模拟/60fps；其余 planned 项不变。
- **P2-2 起步（2026-12-18）**：严格场景 JSON（拒绝数组式 struct / 重复 key；`RFC-0002`/P2_2_REPORT）；§3.2 渲染新增 4 primitives（cylinder/cone/torus/capsule）、**程序化 Pattern 纹理**（checker/stripes/grid/dots）、unlit（`RFC-0007`）；Studio 可编辑；图片/glTF 资产管线、音频、运行时 UI、2D/VFX 仍 planned（属性动画见下条）。
- **P2-2 属性动画（2026-12-19）**：`RFC-0008` 第一增量落地：transform clip（3 通道 / linear·step·smooth / loop·speed）、per-entity animator、`E012` 校验、schema-aware `set`、Studio ANIMATION 编辑器与帧 scrub、`animation-showcase` 24 帧烘焙、动画浏览器 E2E 与文档（`P2_2_ANIMATION_REPORT.md`）。仍为烘焙帧预览；骨骼/状态机/混合/IK/实时循环等仍 planned。
- **P2-2 模型资产（2026-12-19）**：`RFC-0009` 第一增量落地：`Entity.model` glTF/GLB 路径 + `E013`、可选 material 覆盖、`set`、真实渲染器节点层级/PBR 因子、Studio MODEL 编辑器、prompt/mock、`digital-twin-showcase` 与 GPU/browser E2E（`P2_2_MODEL_ASSETS_REPORT.md`）。产品方向改为**数字孪生优先、同时服务游戏**，见 [`DIGITAL_TWIN.md`](DIGITAL_TWIN.md)。
- **P2-2 glTF 材质贴图（2026-12-19）**：`RFC-0010` 落地：解码 glTF 图片并接入 `StandardMaterial` 的 baseColor / metallicRoughness / normal / occlusion / emissive 贴图（sRGB/linear、UV0/UV1、TANGENT 导入/生成、缓存）；generated twin GLB 内嵌原创遥测屏幕 PNG，数字孪生截图更新（`P2_2_TEXTURES_REPORT.md`）。仍无独立 scene-material 图片字段、sampler 参数或 alphaMode 映射。
- **P2-2 scene-material 图片贴图（2026-12-20）**：`RFC-0011` 落地：`Material` 新增 baseColor / metallicRoughness / normal / occlusion / emissive 五个 `assets/...` 图片路径字段（E013 校验、pattern 冲突 E008、`set`/null），renderer preflight/加载、primitive 切线生成、Studio 五个贴图输入、prompt/mock、生成 5 张外置 PNG + demo 扩到 14 实体/7 材质、新材质贴图浏览器 E2E 23/23（`P2_2_MATERIAL_TEXTURES_REPORT.md`）。仍无资产面板/sampler/alphaMode/压缩/热重载。
- **P2-2 遥测绑定（2026-12-20）**：`RFC-0012` 落地：`Scene.telemetry` 时间序列（linear/step、unit、最多 4096 采样）与 `Scene.bindings`（channel → `material.base_color|emissive|metallic|roughness`，`input` + `from`/`to` 映射）；`E014` 校验、set/子路径/diff、prompt/mock、renderer 逐帧应用（静态渲染不变）、Studio Settings 计数、digital-twin 2 通道/3 绑定 + 20 帧重烘焙、telemetry 浏览器 E2E **9/9**（`P2_2_TELEMETRY_REPORT.md`）。仍无外部/实时数据源、transform/light 绑定、仪表盘/历史回放 UI。
- 继承：`DESIGN_V3.md`（产品定位：LLM 就是编辑器）、`DESIGN_V2.md` §4（完整运行时能力愿景）、`MODEL_LAYER.md`（模型接入层）、`DECISIONS.md`、`engine/docs/rfcs/0001..0003`。
- 证据来源：`engine/docs/nx/P0_REPORT.md`、`P1_REPORT.md`、`KNOWN_ISSUES.md`、`crates/nx_*`、`apps/studio` 的实际代码与测试；测试数字取自 P1 报告与本轮代码基线，**本轮未在文档写作中重跑全部测试**（以 P2 报告的复跑结果为准）。
- 用户最新要求（2026-12-17）："**本地的先不用测试，接口留好了就行；我需要的是全部的功能、我能操作看效果的功能；设计如果不完善请完善。**"
- 本文的"完成"标准：任何一项能力都按 **数据 → 命令 → 执行 → 观察 → 操作入口 → 回退/测试** 六件套验收；只有代码或只有愿景都不算"可操作"。
- 冻结契约：`RFC-0004`（Studio v2 HTTP API）、`RFC-0005`（本地 LLM 接口）。二者与本文冲突时，以 RFC 为准并回改本文。

---

## 0. 术语、状态口径与路线编号

### 0.1 状态标记（三层）

| 标记 | 含义 | 判定标准 |
|---|---|---|
| `implemented` | 有代码 + 自动测试 + 可被 CLI 或 Studio 操作 | 见 §1.1 |
| `interface` | 接口 / trait / 端点 / 目录项已冻结或已落盘；**真实能力不存在或明确返回"未实现"** | 见 §1.2、RFC-0005 |
| `planned` | 只有本设计。其中 `planned(Bevy base)` 表示 fork 里已有底层 `bevy_*` crate，但 **nx 层没有任何数据 / 命令 / 入口**，不算引擎能力 | 见 §3 |

### 0.2 能力级别（用于 §3 能力地图）

- **L0** 无；**L1** 数据可表达 / 校验（可写、可 diff）；**L2** 无头可执行（CLI 能看到效果，有自动测试）；**L3** 可操作（Studio 四区内可操作、可看效果、可回退）；**L4** 完备（边界 / 性能 / 跨平台 / 文档 / CI 门禁）。
- **L3 是"我能操作看效果"的最低线**；只有 L2 的子系统必须在表里显式标出缺口。

### 0.3 路线编号（本文件统一使用）

| 编号 | 内容 | 判定完成的标志 |
|---|---|---|
| **P2-0** | 当前 sprint：Studio v2 可操作闭环（RFC-0004）+ 本地 LLM 接口占位（RFC-0005） | v2 端点与前端合入、smoke 通过；`nx_llm_local` 可编译且明确 `interface_only` |
| **P2-1** | 可操作核心：运行时循环 / 暂停步进、渲染与相机补强、场景存档、诊断最小集 | 模板场景能在 Studio 里运行、暂停、单步、编辑、撤销、看 diff |
| **P2-2** | 内容与表现：资产管线（glTF/贴图/音频/字体）、动画（属性 clip）、音频、运行时 UI、2D/VFX | 每个子系统至少 L2 + 一个 Studio 入口 |
| **P2-3** | 行为与系统：脚本 VM、物理、导航/传统 AI、构建（native）、诊断/回放 | 模板内容"可玩"；CLI 能构建可运行包 |
| **P3-1** | 网络（Lightyear）、世界流送、Web/WASM 实测、多用户/Gateway | wasm 构建 + 浏览器实测进 CI；网络双客户端可复跑 |
| **P3-2** | 性能、发布、1.0 稳定性、Local LLM 运行时（可选启动，见 RFC-0005） | L4 门禁 + 发布清单 |

> P2/P3 的墙钟时间取决于团队规模（`DECISIONS.md` 假设 P2 8–15 人），本文只给顺序与完成定义，不承诺日期。

---

## 1. 当前真实状态基线（P2 起点，2026-12-17）

### 1.1 implemented（有代码 + 测试 + 可操作入口）

| 能力 | 位置 | 级别 | 事实与证据 |
|---|---|---|---|
| 场景 JSON 模型、稳定 ID、校验、语义 diff | `nx_scene` | L1 | `Scene` 含 `version/revision/settings/materials/entities`；错误码 E000–E009，带 path/hint；`Scene::diff` 给出新增/删除/变化实体与材质。P1 报告：nx_scene 21+11 tests |
| 事务命令 | `nx_commands` | L2 | 7 种 op：`spawn/delete/set/set_transform/set_light/set_material/rename`；revision CAS、generation 严格 CAS、dry-run、原子回滚、undo/redo/restore、op 归因；P1 报告：edge 38 + transactions 13 |
| 统一 LLM API | `nx_llm_api` | L2 | `ProviderAdapter { id, chat_stream, list_models, probe }`；`ChatRequest/Message/ToolSpec/StreamEvent/Usage/LlmError/ModelCapabilities`；`collect_chat`；`#[serde(deny_unknown_fields)]` 已加 |
| DeepSeek / OpenAI 兼容适配器 | `nx_llm_provider_openai` | L2 | SSE、`reasoning_content` 分离、工具调用流、JSON 模式、错误映射（401/402/429/400/413/5xx）、`/models`、`request_timeout_ms`/`connect_timeout_ms`；mock HTTP 契约测试（P1 报告：`nx_llm_api` + provider 4+27+10 全过，其中 provider 10）；P1 真实运行 `deepseek-flash` 成功（rev 0→1、图像 diff 28.67%、undo 精确恢复） |
| 无头渲染（最小） | `nx_bevy_render` | L2 | 离屏 PNG；支持 cube/sphere/plane、`StandardMaterial`（base_color/metallic/roughness/emissive）、directional/point light（开阴影）、透视相机、clear_color、固定环境光 120、`hidden`；**不支持**贴图、IBL、CSM、后处理、2D、粒子、地形、自定义 shader |
| 图像差异 | `nx_image_diff` | L2 | changed 像素/比例、mean/max 误差、bbox、高亮 diff 图；默认阈值 8 |
| CLI | `nx_cli` | L2 | `nx validate / apply [--dry-run] [--write] / diff`，`--json`，退出码 0/2/3 |
| LLM 工具闭环 demo | `nx_demo` | L2 | mock / DeepSeek → `apply` 工具 → 事务 → before/after 渲染 → diff → undo；3 次错误回喂重试 |
| Studio 真实后端 v1 | `nx_studio_server` | L3（v1 四端点） | `/api/state`、`/api/prompt`、`/api/apply`、`/api/undo`、`/files/*.png`；真 SceneStore / provider / 子进程渲染 / 图像 diff；P1 报告：59 lib tests、smoke 74/74、headless E2E 29/29、live 17/17 |
| Studio 前端 | `apps/studio` | L2（v0 mock） | 四区、纯 vanilla JS；v2 契约（直接编辑/历史/模型面板）由 task-9 并行实现，见 §1.2 |
| GGUF 读取 + 部分反量化 | `nx_gguf` | L1 | GGUF v2/v3、全 metadata 类型、tensor info、按需读取；F32/F16/Q4_0/Q8_0 反量化；Q4_K/Q5_0/Q6_K 仅 raw；tokenizer/超参 helper；P1 报告 107 tests / 1 ignored + 真实模型 smoke（小模型结构检查） |
| 共享 RenderDevice GEMV spike | `nx_llm_compute` | 仅 spike | RenderWorld 的 `RenderDevice` 上 f32 GEMV 微内核，分块 7 帧 + 异步回读；8×16 对照 CPU 最大误差 ~3e-8；**不是 LLM 运行时** |
| 本地 LLM 接口占位 | `nx_llm_local` | interface | `LocalProvider`（`id = "local-wgpu"`）、`LocalRuntimeStatus::InterfaceOnly`、`LocalModelSpec`、`default_models()`、`inspect_model_file()`；`chat_stream` 返回 `UnsupportedCapability`；**本轮不测试** |

**当前能端到端做到的事**（P1 基线，且只有这些）：在有 `DEEPSEEK_API_KEY` 时用自然语言让 `deepseek-flash` 产出 `apply` 批次 → dry-run 预检 → 人审核 → `apply` → 渲染/图像 diff → undo。无 key 时走确定性 mock 规划器（固定 warm-light 批）。在 P1 基线之上，P2-1/P2-2 顶部进展已补充烘焙运行时预览、属性动画、额外几何/材质与 Studio 编辑；实时运行时循环、资产/物理/音频/UI/网络/脚本/构建仍没有。

### 1.2 interface（接口存在或本轮已冻结，真实能力未完成）

| 接口 | 现状 | 契约 |
|---|---|---|
| 本地 LLM `LocalProvider` | 可 `cargo check`；`list_models`/`probe` 返回计划目录与声明能力；`chat_stream` 立即返回 `UnsupportedCapability`（不打包假响应、不静默回退云端） | RFC-0005 |
| Studio `/api/models` 的 `local/*` | `local/qwen2.5-0.5b-instruct`、`local/deepseek-r1-distill-qwen-1.5b`，`status: "interface_only"`，禁止选中 | RFC-0004 §4.7 |
| Studio v2 新增端点 | `GET /api/scene`、`POST /api/redo`、`POST /api/checkpoint`、`POST /api/restore`、`GET /api/models`、`POST /api/model`、`GET /api/usage`；`/api/apply` 接受 `expected_generation` 并修复分辨率修改；**由 task-8 / task-9 并行实现**，契约冻结在 RFC-0004 | RFC-0004 |
| `expected_generation` 接入 Studio | `nx_commands` 已实现 generation 严格 CAS；Studio v1 body 白名单尚未接受；v2 接入，prompt 的 `apply` 工具 schema 也带上 | RFC-0002 §2、RFC-0004 §5 |
| `nx_llm_api` 的 embedding / rerank / speech / image | **不存在**（旧 `MODEL_LAYER.md` 草案里的方法未实现） | RFC-0003；P3 再扩展（默认返回 `UnsupportedCapability` 的 trait 方法） |

### 1.3 planned（未开始，仅设计）

运行时循环与时间；输入/相机控制；贴图/PBR/IBL/后处理/2D/VFX/地形；资产管线；动画（骨骼/状态机/混合；属性动画第一增量已落地上表）；物理；音频；导航/传统 AI；运行时 UI；网络；脚本 VM；诊断/回放；构建/烘焙/发布；Web/WASM 引擎构建；模型目录/角色/路由/Gateway/成本账本；本地 LLM tokenizer/KV/sampler/量化 kernel。全部见 §3–§5。

### 1.4 与旧设计的偏差纠正（必须按本表读旧文档）

| # | 旧设计/旧说法 | 实际情况（证据） | V4 纠正 |
|---|---|---|---|
| 1 | `DESIGN_V3.md` §9 把运行时、资产、动画、物理、音频、脚本、UI、构建、本地运行时都放进 P1 | P1 实际交付 = 真实 DeepSeek 闭环 + Studio 真后端 + 核心修复 + `nx_gguf`；上述子系统一项都未实现 | 重新基线：这些全部进入 §3 的 P2/P3；**P2 的设计目标就是"把它们逐个做成可操作"** |
| 2 | `DECISIONS.md`、RFC-0003 用 `deepseek-chat` / `deepseek-reasoner` 举例 | 2026-12-15 实测 `GET /models` 返回 **`deepseek-flash`、`deepseek-v4-pro`**；代码默认模型已改为 `deepseek-flash` | 模型 ID 永远来自目录/探测，不写死；文档示例统一用 `deepseek/deepseek-flash`、`deepseek/deepseek-v4-pro`；`deepseek-chat` 只作为历史示例 |
| 3 | `DESIGN_V3.md` §4：Studio 是"查看器 + 审批台，不是创作主界面" | 用户要求"我能操作看效果的功能"；v2 契约加入 Scene 操作面板（实体/材质/设置/增删/复制）、历史/检查点、模型面板、用量 | **Studio 定位改为"可操作薄控制台"**：四区 + 受约束的直接编辑；仍不做停靠面板、时间线/曲线编辑器、节点图、gizmo 大编辑器 |
| 4 | `DECISIONS.md`：默认 **local-first** | 本地运行时未实现；当前可用的只有 `mock` 与 DeepSeek（有 key） | 当前可执行默认：**有 key → DeepSeek，否则 mock**；`local/*` 全为 `interface_only`、不可选；`local-first` 仅保留为未来路由策略，文档不得暗示本地推理可用 |
| 5 | `MODEL_LAYER.md` §2 草案：`ProviderAdapter` 含 `chat()` 并带 `embedding/rerank/speech/image/transcribe/count_tokens`，`ChatRequest.model` 是 `ModelRole` | 实际 trait 只有 `id/chat_stream/list_models/probe`；`ChatRequest.model: String`；`ChatStream` 是 `!Send`；`collect_chat` 聚合 | 以实际 trait 为准（RFC-0003）；embedding 等属于 P3 的**新增默认方法**，不得按旧草案写调用代码 |
| 6 | `DECISIONS.md`：浏览器/多用户**一律**走 Gateway | Gateway 不存在；当前 Studio 是 127.0.0.1 单用户：服务端进程 env 持 key，浏览器同源访问，无鉴权、无 CORS | 明确信任边界：**Studio v2 只允许本机 loopback 单用户**；公网/团队/多用户必须等 Gateway（P3-1），不能把 Studio 暴露到公网 |
| 7 | `DESIGN_V3.md`：权限四档（只读/建议/需确认/自动） | 只有"prompt 产出 pending → 人显式 `/api/apply`" | P2 保持强制人工审核（无自动应用档）；权限档与 Gateway/Agent 一起做（P3） |
| 8 | 旧设计只讲 `expected_revision` CAS；P1 报告说 Studio `/api/apply` 暂不接受 `expected_generation` | `nx_commands` 已引入**单调 generation**（apply/undo/redo/restore 均 +1，永不回退）；Studio v1 未接 | 所有 Studio 编辑与 LLM 工具调用都带 `expected_revision` + `expected_generation`；仅用 revision 的旧客户端在 undo 后可能被放行（已文档化局限） |
| 9 | P1 报告已知限制：改分辨率批被 `E_IMAGE_DIFF` 拒绝 | v1 用旧 `after.png` 当 before，尺寸不一致 | v2 规定：**分辨率改变时，before 用"当前场景 + 新分辨率"重渲染**，保证同尺寸可 diff（RFC-0004 §5.4） |
| 10 | `P1_REPORT.md` §4 下一步："P1 后续做本地 LLM 运行时"（tokenizer/KV/sampler/kernel） | 只有 `nx_gguf` 解析 + 部分反量化 + f32 GEMV spike | 用户 2026-12-17 明确：**本轮本地只留接口、不测试**（RFC-0005）；`nx_llm_local` 占位；不得标 `ready` |
| 11 | `DESIGN_V3.md` 渲染目标：PBR/IBL/阴影/后处理/2D/粒子/地形 | 只有 3 种 primitive、标准材质、两灯、透视相机、clear color、固定环境光；无贴图、无 IBL/后处理/2D/粒子/地形 | 渲染标 `implemented (L2, 最小)`；其余是 P2-1/P2-2 的 planned；不得把 Bevy 的能力当"引擎已可操作" |
| 12 | 旧设计未明确 Studio 状态持久化；P1 报告"状态全内存" | revision/generation/undo/redo/checkpoint/usage 全在进程内存；重启即丢 | v2 **不承诺**持久化；P2-1 增加显式 `save/load` + 检查点落盘；在此之前文档/UI 必须说明 |
| 13 | `P0_REPORT.md`：CI 已配置（GitHub Actions），wasm 只做了核心 crate 的 `check` | CI 配置存在但"尚未在 GitHub 实际运行"；Bevy wasm 构建与浏览器验证从未做过 | 标"CI 配置存在、未验证"；P2 必须真实跑一次；wasm 计划见 §3.13/§7 |
| 14 | `DESIGN_V3.md` §5 `nx_llm_compute` 是"共享设备计算 + 异步回读"的地基 | 仍是 8×16 f32 GEMV spike（`chunk_rows` 逐帧、`crossbeam` channel）；无量化 kernel、无 KV、无 wasm 回读 | 本地运行时**不能**直接在该 spike 上堆功能；需按 RFC-0005 重建调度与内核 |
| 15 | 旧设计把 `checkpoint` 隐含为"快照恢复即回到旧 revision" | v2 契约：checkpoint 是内存快照；`restore` 用 `SceneStore::restore`：**采纳内容、revision = 当前+1、generation+1、可 undo** | 按 RFC-0004 §6 写清"恢复不是时光倒流"；UI 文案不得说"回到旧 revision" |

### 1.5 本轮明确不做 / 不测

- **本地 LLM 推理**（tokenizer/chat template/KV/sampler/量化 kernel/生成循环）——只留接口，**不测试**；详见 RFC-0005 与 §4。
- Gateway、多用户、鉴权、计费、云部署；网络复制；移动/主机；训练/微调；传统编辑器 UI。
- `dry_run` 的 `/api/apply`：v2 仍返回 `400 E_DRY_RUN`；预检由 `/api/prompt` 的 preview 给出。

---

## 2. "可操作"的定义：从"有代码"到"能看见效果"

### 2.1 六件套（每个子系统都必须回答）

1. **数据**：场景字段或资产文件 + schema 描述 + 校验（稳定错误码 + JSON path + hint）。
2. **命令**：改动用 `nx_commands::Command`（`CommandBatch`：CAS、事务、回滚、op 归因）；只读用查询；运行时控制（暂停/步进/重开）不进场景事务，单独定义。
3. **执行**：无头可运行（CLI 或 Studio 子进程），不依赖窗口。
4. **观察**：至少一种可验证效果——渲染 PNG/帧、语义 diff、查询结果、事件/日志、指标。不可用的指标必须标 `unavailable`，不得编造。
5. **操作入口**：Studio v2 内有可点/可填/可拖的入口；若只有 CLI，必须在能力表里写"豁免 + 原因 + 计划"。
6. **回退与测试**：undo/checkpoint 覆盖；有自动测试（单元 / 契约 / golden / smoke）。

### 2.2 同一命令层，三个操作者

- 人：Studio Scene 操作面板 → 组装 op → `POST /api/apply`（带 `expected_revision` + `expected_generation`）。
- LLM：`/api/prompt` → 模型产出 `apply` 工具调用 → 同一个 `CommandBatch`，同样 CAS/校验/回滚。
- CLI / 外部 Agent：同一份 op JSON，经 `nx apply --batch` 或未来 MCP 工具。

**任何"只有某一条路径能做"的功能都不算完成**；Studio 不保存任何只存在于 UI 的数据。

### 2.3 P2-0（Studio v2）完成后的可操作边界

> 契约见 RFC-0004；截至本文基线，v2 后端/前端仍在并行实现（task-8/task-9），以下为**目标边界**，不是已完成事实（已完成项见 §1.1）。

- **能操作（L3）**：场景里已有的实体、灯光、材质、相机、`settings`（含分辨率）→ before/after/diff 视觉反馈；prompt 生成 pending 批 → 审核/接受/拒绝；undo/redo；checkpoint/restore；模型选择（mock ↔ DeepSeek，需 key）；usage。
- **只读占位**：`local/*`（`interface_only`，不可选）。
- **尚无入口**：其余子系统按 §3 的 P2/P3 推进；在它们落地前，Studio 不显示任何假面板/假指标。

### 2.4 "全部功能"的验收口径

- **P2 可操作版**：§3 每个子系统至少 **L2**（无头可执行 + 测试），且至少有一个 Studio 可操作入口或一份经 Lead 批准的"仅 CLI 豁免 + 截图/录屏证据 + 计划"。
- **P3 1.0**：全部 **L4**；模板工程（§8）必须能纯文本/Studio 完整制作、运行、回退、构建。
- "完整"是**所有子系统都有可操作入口**，不要求逐项达到 UE 的深度；渲染/动画等的深度目标写在 §3 各小节。

---

## 3. 完整引擎能力地图与接口草稿

> 约定：以下"数据草稿 / 命令 / 观察"都是 **planned 的接口草稿**（除非明确标 implemented）。新字段采用**增量的 schema 版本**（`version: 2` 起，旧场景仍可读）；未知字段仍拒绝；新 op 只增不改；每个子系统的落地必须同时更新本表、RFC/文档、测试与 Studio 入口。

### 3.0 汇总表

| 子系统 | 当前基线 | P2 目标（可操作） | P3 目标（完备） | 首要阶段 |
|---|---|---|---|---|
| 核心 / 场景 / 时间 | `implemented (L2)` 数据+事务 | 运行时循环、暂停/步进、存档、预制体 | 流送、多场景、迁移 | P2-1 |
| 渲染 | `implemented (L2)` 最小 | 贴图/相机/画质档/曝光/渲染解释 | IBL/后处理/2D/粒子/地形/可选路径追踪 | P2-1 → P2-2 |
| 资产管线 | `implemented (L2, 前三增量)` glTF/GLB + PBR 贴图 + scene-material 图片贴图 | glTF/贴图/音频/字体导入 + 引用校验 + 资产面板 | DDC、烘焙、热重载、语义搜索、生成资产 | P2-2 |
| 动画 | `implemented (L2, 第一增量)` transform clip + animator + scrub | 属性 clip + animator + 时间轴预览/scrub（第一增量已落地，见 RFC-0008） | 骨骼/状态机/IK/Sequencer/重定向 | P2-2 → P3 |
| 遥测 / 数据绑定 | `implemented (L2, 第一增量)` telemetry 通道 + material bindings（RFC-0012） | 数据驱动的告警/指示颜色 + 时间序列采样 | 外部数据源、transform/light 绑定、仪表盘/历史回放 | P2-2 → P3 |
| 物理 | `planned`（选型待 spike） | 刚体/碰撞/查询 + 步进测试 | 关节/角色控制器/CCD/确定性文档 | P2-3 → P3 |
| 音频 | `planned (Bevy base)` | clip 播放 + 事件 + 面板 | 总线/空间/动态音乐/TTS | P2-2 → P3 |
| 导航 / 传统 AI | `planned` | 网格/寻路 + FSM/BT + 调试路径 | 避障/群体/GOAP/感知 | P2-3 → P3 |
| 运行时 UI | `planned (Bevy base)` | 声明式 UI + 语义树 + 输入机器人 | 本地化/无障碍/复杂控件 | P2-2 → P3 |
| 网络 | `planned`（Lightyear 0.31 已定，未实测） | —（只保留配置草稿） | 服务器权威/预测回滚/WebTransport | P3-1 |
| 脚本 | `planned`（VM 待 spike） | VM 选型 + 沙箱 + 命令桥 | 热重载、类型绑定、测试框架 | P2-3 → P3 |
| 诊断 | `implemented (L1/L2)` 错误码+日志+指标 | 渲染统计、`explain`、trace、回放 | 崩溃报告、profiler 摘要、bench | P2-1 → P2-3 |
| 构建 / 烘焙 | `planned` | `nx build --target native` 可运行包 | web 包、打包、增量/缓存、发布 | P2-3 → P3 |
| 平台 / Web WASM | `planned`（核心 crate 过 wasm check） | `wasm32` 构建实验、体积/启动测量 | 浏览器实测进 CI、兼容矩阵 | P2-3 → P3 |
| 模型接入 / Gateway | `implemented (L2)` 单适配器 | 目录/角色/路由最小版 | Gateway、成本账本、Provider 插件、多用户 | P2-3 → P3 |
| 本地 LLM 运行时 | `interface`（本轮不测试） | 接口占位（已完成） | tokenizer/KV/sampler/kernels 分批落地 | P3-2（见 RFC-0005） |

### 3.1 核心 / 场景 / 时间 / 运行时循环

- **现状**：`implemented (L2)`——场景 JSON 与事务已可用；**没有时间、循环、输入、存档**。Bevy ECS/时间/输入底座在 fork 中，但未接 nx 层。
- **数据草稿**（schema `version: 2` 的增量）：
```json
{
  "version": 2,
  "runtime": { "fixed_hz": 60, "seed": 42 },
  "entities": {
    "crate_2": { "prefab": "prefabs/crate.json", "parent": "root", "transform": { "translation": [2, 0, 0] } }
  }
}
```
`prefabs/<id>.json` 与场景同构（只含实体与局部材质）；实例化在加载期展开，覆盖用实体级字段表达。
- **命令**：已有 `spawn/delete/set/set_transform/set_light/set_material/rename`；计划 `reparent`、`instantiate`（prefab + overrides）、`set_runtime`。运行控制（暂停/单步/重开/速度）**不是场景 op**：CLI `nx run --steps N --seed S`，Studio 未来 `POST /api/run`（草稿，未进 RFC-0004）。
- **观察**：`GET /api/scene`（当前）；计划 `GET /api/runtime` → `{tick, paused, sim_time_s, alive}`；`nx simulate --frames N --seed S --json` 输出结束场景与事件。
- **阶段**：P2-1（循环、暂停/步进、`--steps`、存档 `nx save/load`）；P2-2（预制体/父子）；P3（多场景/流送/迁移）。
- **验收**：固定 seed 的 1000 tick 重放状态逐字段一致；运行中 apply/undo 的语义写清（默认：修改作用于场景，runtime 按下一 tick 重新读取；回退只回滚场景，runtime 重置到 tick 0）。

### 3.2 渲染与画质

- **现状**：`implemented (L2)` 最小渲染（§1.1）；`settings` 只有 `width/height/clear_color/active_camera`。
- **数据草稿**：
```json
{
  "settings": { "render": { "quality": "medium", "msaa": 4, "exposure": 0.0, "shadows": true, "tonemap": "linear" } },
  "materials": { "wood": { "base_color": [0.8, 0.6, 0.4, 1.0], "base_color_texture": "assets/textures/wood.png", "roughness": 0.6 } },
  "entities": { "sun": { "light": { "type": "directional", "color": [1, 0.93, 0.84], "intensity": 10000.0 } } }
}
```
新增：材质贴图引用、`settings.render`、`sky`/`fog`/`post`、`sprites`、粒子/地形组件（P2-2 以后）。
- **命令**：沿用 `set_material`（增量加字段）、`set`（`settings.render.*`、`sky.*`）、`set_light`；新 typed op 仅在有校验价值时加（`set_camera`、`set_render_settings`）。材质贴图是资产引用，走资产校验（E010/E011）。
- **观察**：`/files/{before,after,diff}.png`、`nx_image_diff`；计划 `nx render --stats` → `{frame_ms, draw_calls, triangles, gpu_bytes, visible}`；`nx explain "为什么 X 没画出来"`（遮挡/材质/相机/隐藏/尺寸）。
- **阶段**：P2-1（贴图、曝光/MSAA、画质档、相机字段编辑、渲染统计/explain、2D 最小）；P2-2（IBL、后处理、粒子、地形）；P3（可选 Solari 路径追踪/烘焙、更多画质档）。
- **验收**：native 1280×720 模板场景 ≥60 fps（RTX 3080 Ti 基线，记录实测）；golden 截图在容差内稳定；`explain` 对"实体 hidden / 无相机 / 材质缺失"给出正确原因。

### 3.3 资产管线（glTF 等）

- **现状**：`implemented (L2, 前三增量)` — 2026-12-19/20 落地 RFC-0009 + RFC-0010 + RFC-0011：`Entity.model` glTF 2.0 / GLB 模型（路径规则 + E013、可选 scene material 覆盖、PBR 因子/unlit/double-sided、渲染器压平节点层级、五类 glTF 贴图；sRGB/linear、UV0/UV1、法线切线）；`Material` 五个独立图片字段（E013/E008、`set`/null、renderer preflight、Studio 五个贴图输入、prompt/mock）；数字孪生 demo 14 实体/7 材质（内嵌遥测屏幕 + 甲板四张外置贴图 + 外置 emissive 状态屏）。glTF 动画/蒙皮、资产 manifest/面板/上传、sampler/alphaMode/压缩/热重载仍待做。
- **数据草稿（早期草稿；实际字段为 entity.model，见 RFC-0009）**：
```toml
# project.toml
[assets]
roots = ["assets"]
cache = ".nx-cache"
[assets.rules."**/*.glb"]
mode = "split_nodes"      # 每个 node → 实体；保留层级
collision = "none"        # none | trimesh | convex
scale = 1.0
```
```json
{ "entities": { "crate": { "mesh": { "model": "assets/models/crate.glb", "material": "wood", "cast_shadow": true } } } }
```
资产 ID = 项目相对路径；导入产物 `assets/.nx/index.json`（`{id, kind, hash, source, license, deps, settings}`）由工具生成，手不改。
- **命令 / CLI**：`nx assets list|import|reimport|search|doctor [--json]`；场景用 `set`/`spawn` 引用路径；校验新增 `E010`（资产不存在）、`E011`（资产类型不匹配）；工具 `assets.search`。
- **观察**：导入报告（错误位置/原因/哈希）、依赖图、`nx assets doctor`；Studio 资产列表（P2-2，最小搜索 + 点击插入）。
- **阶段**：P2-2（glTF/PNG/WAV/字体导入 + 校验 + 面板）；P3（DDC、纹理压缩/烘焙、热重载、语义索引、生成资产来源/审核）。
- **验收**：同一 glTF 重复导入产物哈希一致；缺资产在 validate 阶段报错；Web 端资源经 fetch 加载（P3）。

### 3.4 动画

- **现状**：`implemented (L2, 第一增量)` — 2026-12-19 落地 RFC-0008：`Scene.animations`（transform.translation / rotation_euler_deg / scale 三通道、linear/step/smooth、loop/speed）、`Entity.animator`、`E012` 校验、`set` 与 Studio scrub/ANIMATION 编辑。仍只做**属性 clip**；骨骼/混合/状态机/IK/Sequencer 仍待做。
- **数据草稿（早先草稿；字段名以 RFC-0008 为准）**：
```json
// animations/wave.json
{ "clips": { "wave": { "duration": 2.0, "loop": true, "tracks": [
  { "target": "hero", "property": "transform.rotation_euler_deg", "keys": [ [0, [0, 25, 0]], [1, [0, 80, 0]], [2, [0, 25, 0]] ] }
] } } }
```
场景实体加 `"animator": { "clip": "wave", "speed": 1.0, "loop": true }`；后续扩展 `state` 状态机（`{state, transitions:[{to, when}]}`）、骨骼/蒙皮、IK、Sequencer 时间线（`timelines/*.json`）。
- **命令**：`set animations = {...}`（整体 clip map）、已有 clip 子路径、`entities.<id>.animator[.clip|.speed|.loop]`（详见 RFC-0008 §5）；`set_animator` typed op 仍是未来便利项。
- **观察**：`GET /api/scene` 读 animations/animator；`POST /api/runtime/preview` 烘焙序列帧；Studio runtime bar 的 frame scrub + 实体的 ANIMATION 编辑（**不做关键帧曲线编辑器**，关键帧在 JSON / LLM `set animations` 里写）；`nx_render_sequence` 输出 `frame-NNN.png`。
- **阶段**：P2-2 第一增量（属性 clip + animator + scrub）**已完成**；后续：更多通道/混合、状态机、骨骼/IK、重定向、Sequencer。
- **验收**：固定 t 的帧与 golden 一致；播放/暂停/重开确定；坏 track 报 schema 错误带 path。

### 3.5 物理

- **现状**：`planned`；物理后端未选（`DECISIONS.md`：Avian 优先、Rapier 评估，需 1 周 spike）。Bevy 本身不带物理。
- **数据草稿**：
```json
{
  "physics": { "gravity": [0, -9.81, 0], "substeps": 1 },
  "entities": {
    "ball": { "body": { "type": "dynamic", "mass": 1.0 }, "collider": { "shape": "sphere", "radius": 0.5, "restitution": 0.3, "friction": 0.6 } },
    "floor": { "collider": { "shape": "box", "half_extents": [5, 0.1, 5] } }
  }
}
```
关节（`joint`：fixed/revolute/prismatic）、角色控制器、CCD、过滤层为后续字段。
- **命令**：`set`/typed op `set_body`、`set_collider`；只读查询 `POST /api/query`（草稿）或 `nx query raycast --from .. --to .. --json` / `overlap`；不提供"直接改位置"绕过物理的命令。
- **观察**：`nx simulate --frames N --seed S` 输出实体位姿/事件流；Studio 播放/暂停/单步；`explain` 为什么没碰撞（层过滤/无 collider/静态）。
- **阶段**：P2-3（spike 选型 → 刚体 + 球/盒碰撞 + 重力落地测试 + 查询）；P3（关节、角色控制器、CCD、触发器、确定性说明）。
- **验收**：自由落体/反弹 120 tick 位置误差在文档阈值内；固定 seed 可复跑；同平台同版本一致（跨平台浮点差异写进文档）。

### 3.6 音频

- **现状**：`planned (Bevy base)`；`bevy_audio` 在 fork 中；Web 端需 web audio。
- **数据草稿**（场景或 `audio/audio.json`）：
```json
{
  "audio": {
    "buses": { "master": { "gain": 1.0 }, "sfx": { "parent": "master", "gain": 0.8 } },
    "clips": { "click": { "source": "assets/audio/click.wav", "bus": "sfx", "gain": 1.0, "loop": false } },
    "rules": [ { "when": { "event": "ui.click" }, "play": "click" } ]
  },
  "entities": { "fountain": { "audio_source": { "clip": "water", "autoplay": true, "spatial": true, "range": 8 } } }
}
```
- **命令**：`set`（`audio.*` 配置、`audio_source`）；运行控制 `audio.play`/`stop`（草稿）；事件规则由事件触发。
- **观察**：确定性**音频事件日志**（谁在什么 tick 播放什么，可被测试断言）；Studio 看事件列表 + 波形/峰值摘要，浏览器里可直接听；离线混音导出（P3 可选）。
- **阶段**：P2-2（clips + 事件 + 播放/停止 + 面板）；P3（总线/空间/流式/动态音乐/TTS 管线、字幕）。
- **验收**：脚本化输入的事件日志匹配 golden；缺 clip 报资产校验错误；Web 端可播放。

### 3.7 导航 / 传统 AI

- **现状**：`planned`。
- **数据草稿**：
```json
{
  "nav": { "agents": { "npc_1": { "radius": 0.4, "speed": 2.0 } }, "bake": { "cell_size": 0.25, "agent_height": 1.8, "max_slope_deg": 45 } },
  "ai": { "npc_1": { "behavior": "ai/guard.bt.json" } }
}
```
`ai/*.bt.json`（行为树）与 `ai/*.fsm.json`（状态机）声明式；感知（视锥/听觉）与 GOAP 是 P3。
- **命令**：`nx nav bake --scene ...`（生成 `nav/*.navmesh.json`，只读产物）；`set` 修改 agent 参数；查询 `nav.path {from,to,agent}` → waypoints，`ai.decision {agent}`；运行时 `agent.move_to`（草稿）。
- **观察**：路径长度/可行走断言；决策日志；Studio 选中 agent → 点目标 → 显示路径（2D 覆盖或相机内调试线，P2-3 可选）。
- **阶段**：P2-3（栅格/NavMesh + A* + FSM/BT + 烘焙 CLI + 查询）；P3（避障、群体/转向、GOAP、感知、动态障碍）。
- **验收**：固定地图路径 golden；不可达返回结构化 `E_NAV_UNREACHABLE`；没有 NavMesh 时查询明确报错。

### 3.8 运行时 UI

- **现状**：`planned (Bevy base)`；`bevy_ui`/`bevy_text` 在 fork 中。
- **数据草稿**（`ui/hud.json`，`$schema` + 语义名）：
```json
{ "root": { "type": "panel", "children": [
  { "type": "text", "id": "title", "text": "Demo", "role": "heading" },
  { "type": "button", "id": "start", "text": "开始", "role": "button", "on": { "click": "emit start" } }
] } }
```
- **命令**：`ui.click {id}`、`ui.set_text {id, text}`（输入机器人/测试用，草稿）；绑定只读场景状态（`bind: "entities.hero.name"`）；UI 事件进事件流触发音频/剧本。
- **观察**：**Accessibility 语义树** JSON（role/name/state/action，Agent 的 UI 模型）+ 截图 + 输入机器人；`nx ui tree --json`。
- **阶段**：P2-2（面板/文本/按钮/输入 + 语义树 + 点击）；P3（列表/滚动/动画/布局、本地化、无障碍一致、热重载）。
- **验收**：语义树断言 + 截图 golden；`ui.click start` 产生预期事件；键盘/焦点基本可用。

### 3.9 网络

- **现状**：`planned`；`DECISIONS.md` 定 Lightyear 0.31，但**未验证**；无任何代码。
- **数据草稿**（`network.toml`）：`[session] transport = "websocket" | "webtransport" | "udp"`、`tick_rate = 30`、`authority = "server"`、`[[replicate]] tag = "player"`、`[[rpc]] name = "say"`；运行时 LLM 权威在服务端（`MODEL_LAYER.md` §6）。
- **命令**：`nx serve --net`（草稿）；场景无需为网络改结构，通过 tag/组件过滤复制。
- **观察**：双客户端回放日志、快照哈希、延迟/丢包模拟；网络测试专用 harness。
- **阶段**：P3-1（Lightyear spike → 服务器权威复制 + WebSocket 回退 → 预测/回滚 → WebTransport）；P3-2 多人 LLM 策略与限额。
- **验收**：两个客户端同 seed 输入回放一致；断线重连状态收敛；服务端模型密钥不下发客户端。

### 3.10 脚本

- **现状**：`planned`；VM 未选（Rhai / Luau / JS / Wasm 需 1 周 spike，`DECISIONS.md`）。
- **数据草稿**：`scripts/*.<vm>` + 场景 `"scripts": ["scripts/guard.<vm>"]` 或 `behaviors/*.json`；脚本通过受限 host API 工作：`scene.get(path)`、`dispatch({op:...})`（进命令队列）、`emit(event)`、`log(...)`；能力声明（可用 API 集）+ 资源限额（指令数/超时）。
- **命令**：脚本不能直接改场景，只能把 op 排入当前 tick 的命令队列（同一 `apply` 事务/归因/回滚）；`nx script check <file>` 编译检查。
- **观察**：编译错误带行/列；运行日志/事件；`--steps N` 可复跑；Studio 脚本文件只读查看（编辑在外部编辑器/git）。
- **阶段**：P2-3（spike 定 VM → 沙箱 + 命令桥 + 触发示例）；P3（热重载、类型绑定、完整测试框架、Wasm mod/原生插件）。
- **验收**：沙箱逃逸/越权用例全拒绝；死循环被指令预算中止；同 seed 回放一致。

### 3.11 诊断

- **现状**：`implemented (L1/L2)`——稳定错误码（E000–E009、C_*、E_MODEL_* 等）、Studio 审计日志（上限 200）、`/api/state.metrics`（apply/undo/render 耗时）、图像 diff 指标、`nx_studio_server` 只打印 `METHOD path → status (ms)`。
- **数据草稿**：`nx trace --duration 5 --out trace.json`（Chrome trace）；`nx stats --json` → `{frame_ms, sim_ms, render_ms, draw_calls, asset_loads}`；`nx explain <topic>`；`nx replay <record.json>`。
- **命令**：CLI/JSON 为主；Studio 状态区展示真实 metrics（不得显示硬编码假值）。
- **阶段**：P2-1（渲染统计 + `explain` 基础）；P2-3（trace、record/replay、错误汇总）；P3（崩溃处理、profiler 摘要、bench 门禁）。
- **验收**：所有失败都有 `{code, error, path?, hint?, details?}`；trace 能被外部查看器打开；回放不访问网络/GPU 权重。

### 3.12 构建 / 烘焙

- **现状**：`planned`；当前只有 `cargo run -p nx_studio_server` / `nx_demo`。
- **数据草稿**（`project.toml`）：
```toml
[project]
name = "demo"
[build]
targets = ["native", "web"]
quality = "medium"
[build.web]
backend = "webgpu"      # 不提供 WebGL2 运行时（按 DECISIONS）
```
- **命令**：`nx build --target native|web [--release]`、`nx cook`（烘焙：navmesh、贴图压缩、shader 预热缓存）、`nx package`、`nx serve`；
- **观察**：产物大小/启动时间报告、可复现哈希；Studio 不提供构建面板（CLI 为主），状态区只显示最近一次构建摘要（P3）。
- **阶段**：P2-3（native 可执行包 + 一条命令运行）；P3（web 打包、增量/缓存、发布/更新、CI 产物）。
- **验收**：干净 checkout 一条命令得到可运行包；离线可复现（固定工具链/锁文件）；体积/启动进门槛。

### 3.13 平台 / Web / WASM

- **现状**：`planned`；仅 P0 做过 `nx_scene`/`nx_commands`/`nx_llm_api` 的 `wasm32-unknown-unknown` check；**Bevy wasm 从未构建/浏览器从未实测**。Studio 本身是 Web 应用（Node 服务器 + 浏览器 UI），与引擎 wasm 是两回事。
- **计划**：`bevy/webgpu` + `wasm-bindgen` 构建；`wasm-opt`、LTO、按需 feature；体积/首帧/内存测量；不依赖 SharedArrayBuffer；模型权重不进 wasm；浏览器矩阵 Chrome/Edge 必测，Safari/Firefox 按 WebGPU 成熟度记录；`nx build --target web` 产出静态资源。
- **阶段**：P2-3（第一次纯渲染 wasm 构建 + 体积/启动数据）；P3-1（交互场景 wasm + 进 CI 矩阵）；P3-2（性能达标）。
- **验收**：CI 有真实 wasm 构建 job（不是只 `cargo check`）；体积/启动有基线；不支持 WebGPU 时明确降级/报错，不白屏。

### 3.14 模型接入 / 本地 LLM（摘要，详见 §4、§5 与 RFC）

当前只有单适配器 DeepSeek + mock；模型目录/角色/路由/Gateway/账本是 P2-3→P3 的 planned；本地 LLM 仅接口（RFC-0005）。

---

## 4. 本地 LLM 运行时接口（本轮：只留接口，不测试）

> 完整契约见 `engine/docs/rfcs/0005-local-llm-interface.md`。本节只给设计摘要与边界。

### 4.1 现状（三层，别混淆）

| 层 | crate | 状态 | 能做什么 / 不能做什么 |
|---|---|---|---|
| 文件格式 | `nx_gguf` | implemented（解析/部分反量化）；**无运行时** | 解析 GGUF v2/v3、metadata、tensor info、按需读 tensor；反量化 F32/F16/Q4_0/Q8_0。**不能**分词、渲染 chat template、跑推理。Q4_K/Q5_0/Q6_K 只能 raw 读（Qwen2.5-0.5B 的 Q4_K_M 文件尚不能完整反量化） |
| GPU 计算 | `nx_llm_compute` | spike | Bevy RenderWorld 共享 `RenderDevice` 上的 f32 GEMV（8×16、2 行/帧、7 帧、异步回读）；**不是**运行时；无量化 kernel、KV、wasm 回读 |
| 对外 Provider | `nx_llm_local` | **interface only** | `LocalProvider`（`id = "local-wgpu"`）实现 `nx_llm_api::ProviderAdapter`：`list_models()` 返回计划目录；`probe()` 返回声明的能力（streaming/prompted tools/grammar——**契约声明不是实测**）；`chat_stream()` 立即返回 `UnsupportedCapability`（`raw.reason = "interface_only"`）；`inspect_model_file()` 仅读 GGUF 元数据；`LocalRuntimeStatus::InterfaceOnly` |

计划目录（与 Studio `/api/models` 的 `local/*` 一致，均 `status: interface_only`、**不可选**）：
`local/qwen2.5-0.5b-instruct`、`local/deepseek-r1-distill-qwen-1.5b`。

> 口径差异：`nx_llm_local::LocalModelSpec::capabilities()` 是**计划契约**（streaming/grammar 等）；Studio `/api/models` 对 `interface_only` 条目的 `capabilities` 一律为 `false`（当前不可用）。展示/路由以 Studio 目录为准，详见 RFC-0005 §2.3。

### 4.2 未来实现路线（接口不变，内部替换）

1. **Tokenizer / chat template**：从 `tokenizer.ggml.tokens/merges/scores/token_type/added_tokens` 实现 BPE（Qwen2 先）；受限 Jinja 子集或家族内置模板（ChatML、Llama 3、Hermes 工具格式）；与 llama.cpp 做 token/字符串 golden。
2. **权重与 KV**：tensor 名映射（arch adapter：qwen2 → llama）、量化类型补齐（Q4_K/Q6_K/Q5_0 先于 IQ）、上传/常驻 GPU buffer；分页 KV + 前缀共享（Qwen2.5-0.5B：24 层 × 2 KV head × 64 dim × K/V × 2 bytes ≈ 12 KiB/token@f16，4K 上下文 ≈ 48 MiB）。
3. **Kernels（WGSL，wgpu 30 / Bevy RenderDevice）**：RMSNorm、RoPE、GQA attention、SwiGLU、量化 GEMV/GEMM（融合反量化）、LM head、采样。复用 `nx_llm_compute` 的"分块提交 + 异步回读 + channel"模式，但**重写**为生产形态（见 RFC-0005 §5）。
4. **Sampler / 循环 / 调度**：temperature/top_p/top_k/seed/stop/repetition；prefill 分块 → decode 逐步；帧预算与渲染优先；取消/超时/设备丢失；每步只回读 token id + 少量元数据；输出映射为现有 `StreamEvent`（`TextDelta/ReasoningDelta/Usage/Finish`），工具调用走 prompted JSON + 校验/Grammar 兜底。
5. **接入**：`LocalProvider::chat_stream` 内部替换为真实实现；`list_models`/`probe` 不变；目录/路由将它从 `interface_only` 升 `ready`；wasm 端单独验证（WebGPU limits、内存、回读）。

### 4.3 共享 RenderDevice 的关系与风险

- 走 **Bevy Render World 的 `RenderDevice/RenderQueue`（wgpu 30）**，不新建第二块设备；主世界 ↔ Render World 用 `Send` channel；每帧只提交预算内工作，不得阻塞渲染/主线程；回读走 `map_async`（wasm 用 Promise/queueMicrotask）。
- 风险：多线程 pipelined rendering 下的时序；设备丢失；显存与权重/KV 分片（WebGPU 默认 limits）；与渲染争抢 GPU 导致帧时间抖动。回退方案：独立 Device（仅 native，且不作为共享路径交付）。
- **本轮不测试**：不下载权重、不跑 tokenizer/KV/采样/生成、不做性能数字；只 `cargo check -p nx_llm_local`。`capabilities()` 是计划声明，`status: interface_only` 必须一路透传到 Studio/模型列表，禁止显示"可用"。

---

## 5. 模型接入层：目录、角色、路由、Gateway、成本与安全

### 5.1 当前事实

- 一个适配器 `OpenAiCompatProvider`（DeepSeek profile；可配任意 OpenAI 兼容 base_url 作 Tier 2）；`deepseek/deepseek-flash`、`deepseek/deepseek-v4-pro`（有 key → `ready`，否则 `not_configured`）；`mock`（`ready`）；`local/*`（`interface_only`）。
- Studio 只有一个"当前模型"（`/api/model`）与启动时的 provider 模式；**没有**角色、候选链、路由、成本、Gateway、持久账本。
- `GET /api/usage` 只有进程内会话计数（requests/attempts/tokens）。

### 5.2 模型目录（catalog，P2-3 最小版）

条目字段（在 `/api/models` 的 `ModelEntry` 上扩展，保持已有字段）：
`id`（`provider/model`，mock 用 `mock`）、`provider`、`model`、`display_name`、`status`（`ready | not_configured | interface_only | disabled`）、`reason`、`capabilities`（`streaming/tools/structured_output/reasoning` + 后续 `context_window/vision/...`）、`pricing`（每 1M token，USD；可覆盖）、`data_policy`（`local | cloud`）、`tier`（1/2/3）、`source`（`builtin | live | user | plugin`）。
来源：内置静态目录（id 不写死厂商名）+ 可选实时探测（`GET /models` 映射，如 DeepSeek）+ 用户 `project.toml` 覆盖。**目录是唯一真相**；能力不满足就在调用前报 `UnsupportedCapability`，不静默降级。

```toml
# project.toml（计划，P2-3 起生效）
[llm]
default_role = "authoring"
data_policy = "local-first"            # local-only | local-first | cloud-allowed

[llm.providers.deepseek]
kind = "openai_compatible"
base_url = "https://api.deepseek.com"
auth = "env:DEEPSEEK_API_KEY"          # 或 keychain:deepseek；绝不写进仓库

[llm.models."deepseek/deepseek-flash"]
provider = "deepseek"
# Studio 的 structured_output 指 json_schema（DeepSeek 不支持）；json_object 能力单列，P2-3 再定字段
capabilities = { tools = true, reasoning = false }

[llm.roles.authoring]
candidates = ["local/qwen2.5-0.5b-instruct", "deepseek/deepseek-flash"]
policy = "local-first"                 # 见 §5.3
requires = ["tools", "streaming"]
max_cost_usd_per_call = 0.05
```

### 5.3 角色与路由（P2-3，先做单机）

- 角色：`authoring`（Studio 提示）、`npc_dialogue`、`director`、`embedding`、`eval_judge`（后两者 P3）。
- 策略：`local-only` / `local-first`（本地 ready 才用，否则按显式 fallback 或报错）/ `cloud-allowed` / `pinned`。**当前没有本地 ready 模型**，`local-first` 角色会落到显式候选并记录原因，绝不假装用了本地。
- 路由决策必须可审计，响应与账本记录：`{role, requested, selected: {model, provider}, policy, capability_check, attempts: [{model, outcome, error?}], fallbacks: [{from, to, reason}], usage, cost_usd?, latency_ms}`；`fallbacks` 为空表示首选。**不静默切换**（旧设计的硬约束）。
- 能力校验在请求前做：缺 tools / context 不足 / cloud 策略不允许 → `UnsupportedCapability` / `PolicyDenied`（新增错误码），不先发请求再失败。
- 缓存（前缀/响应）与 Record/Replay 是 P3；`seed`/`logprobs` 仅当目录声明支持才下发（DeepSeek 当前不支持则显式拒绝或标记忽略）。

### 5.4 Gateway（P3-1；当前不存在）

- 现状替代：Studio 进程 env 持 key、只绑 127.0.0.1、单用户；**不是 Gateway**。
- Gateway 形态：独立/嵌入式服务 `nx gateway`，持 provider 密钥（服务端 env/密钥链），对外提供：
  - `POST /v1/chat/completions`（OpenAI 兼容，SSE；供浏览器/外部 Agent/Studio）、`GET /v1/models`；
  - `GET /api/usage`、`GET /api/audit`（按调用方/角色/时间窗，需管理员 token）；
  - 鉴权（每用户/设备 token）、限流、配额、并发上限、CORS 白名单、审计、provider 故障切换与熔断。
- 浏览器/团队只能经 Gateway 访问云端模型；密钥不下发、不进日志、不进前端。Studio v2 的 loopback 模式保留为单人本地开发形态。
- 部署形态（本机/团队/云）未定，见 §9。

### 5.5 Provider 插件与 Tier

- Tier 1：适配器 + 真实模型评测进发布门禁（当前仅 DeepSeek，真实闭环已验证一次）。
- Tier 2：OpenAI 兼容端点配置接入（Ollama/vLLM/llama.cpp server/OpenRouter…）——Tier 2 声明即用，但未逐项评测。
- Tier 3：Provider 插件接口（Rust trait 实现，或声明式 TOML 端点）；P3 再做动态加载与第三方包。
- 原生协议（Anthropic/Gemini/Bedrock…）仍在 P3；`MODEL_LAYER.md` 的覆盖承诺不变，但**当前实现只有 OpenAI 兼容 + DeepSeek profile**。

### 5.6 用量 / 成本账本

- v2：`GET /api/usage` 会话累计（`requests` = 到达 planner 的 prompt 请求；`attempts` = 实际 provider 调用；`prompt_tokens/completion_tokens/reasoning_tokens/cached_tokens`）；`/api/state.usage` 同形状；`/api/prompt` **只**增加这些计数，不改 scene/revision/generation/log/undo/checkpoint（RFC-0004 §4.3、§3.3）。
- P2-3 起：请求级账本（计划 `out/usage.jsonl`，逐行 JSON：`{ts, session, role, provider, model, usage, cost_usd, latency_ms, ttft_ms, status, fallback}`）；成本 = 目录价 × tokens（缓存/推理 token 单独计）；本地推理只记 GPU 时间；预算按角色/会话/项目/时间窗；超限熔断或显式降级；账本可导出。
- 注意：目录价与真实计费可能有差（未逐项核对）；账本只能作为估算，不能替代供应商账单——文档必须写清。

### 5.7 安全 / 审计 / 数据策略

- 密钥：只在进程 env / 系统密钥链 / Gateway 服务端；`SensitiveKey` 的 Debug 脱敏；不写日志/文件/错误/前端；渲染子进程清理 env。`DEEPSEEK_API_KEY` 只在启动时读取（运行中改 env 无效）。
- 信任边界：Studio v2 = 127.0.0.1 单用户无鉴权；禁止 `--host 0.0.0.0`（除非未来 Gateway 鉴权上线）；无 CORS 头（同源）。
- 模型输出永远视为不可信：只能通过 `apply` 工具改场景，经过 schema/事务/CAS/校验；prompt 注入防护靠工具白名单 + "只接受 apply"+ 人工审核；外部文本/资产描述不当指令。
- 数据策略：默认不主动外发；调用云端（DeepSeek）需要用户在项目中配置 key/策略（当前是进程 env）；未来 `data_policy` 决定是否允许 cloud；审计日志记录谁/模型/提示摘要/批次/结果。
- 权限档（只读/建议/需确认/自动）与 Gateway 一起做；P2 固定"必须审核后 apply"。

### 5.8 生成提案（proposal）与 generation 绑定

`/api/prompt` 产出的 pending 批不是"绑定到未来某个 revision"，而是绑定到生成时的 `(revision, generation, model)`。Studio 接受/提交时必须带 `expected_revision` + `expected_generation`；若期间有人 undo/redo/编辑/切换分辨率/restore，generation 变了，`apply` 返回 `409 C_GENERATION`（或 `C_REVISION`），状态不变；Studio 必须刷新场景并提示"基于旧状态，请重新生成或重新核对"，**不得**自动把旧批强应用到新状态。`/api/model` 切换不影响已生成但未提交的批的模型标签（显示生成时的 model）。

---

## 6. Studio v2：可操作规格

> HTTP 细节见 RFC-0004。本节给产品/交互规格，二者必须一致。

### 6.1 定位修正

Studio 是**极薄的"可操作控制台"**：四区、固定布局、无停靠/多窗口/主题系统；不做时间线、曲线、节点图、gizmo 重编辑器。它既是人的操作界面，也是 LLM 提案的审核台。**所有直接编辑都与 LLM 使用同一 `ops` 事务**，没有隐藏状态；删掉 Studio 仍可用 CLI 完成同样的事。

### 6.2 四区功能（v2）

1. **视口 / 运行 + Scene 操作面板**
   - before / after / diff 三图切换或并排；显示当前 provider/model（动态，不硬编码 mock 文案）；渲染缺失时显示明确提示。
   - 实体列表（id / name / 类型 / 标签 / hidden）；选中实体编辑：`name`、`tags`、`transform`（平移/旋转/缩放）、`light`（颜色/强度/range）、`mesh`（primitive/material/cast_shadow）、`camera`（fov/near/far/aspect/active）、`hidden`。
   - 添加实体（立方体/球/平面/方向光/点光/相机，带默认组件与材质）；复制（新 id + 复制实体）；删除。
   - 材质列表与编辑：`base_color` / `metallic` / `roughness` / `emissive`；新建材质（v2 用 `set` 整体替换 `materials` 映射，见 §6.3）。
   - `settings`：`width`、`height`、`active_camera`、`clear_color`（分辨率为 P2-0 必须可改；后端按 RFC-0004 §5.4 处理）。
   - **所有编辑先本地校验基本类型，再组装 op 提交**；不提供"离线草稿状态"。
2. **提示 / 控制台**
   - 模型下拉（来自 `/api/models`，非 ready 项禁用并显示 reason）；当前模型徽标。
   - 输入框（≤2000 字符）；发送 → `/api/prompt`；显示 plan、tool_call（`apply` 批）、assistant_message、preview（revision/generation、diff、ops 摘要）、timing、usage。
   - 审核门控：prompt 结果必须"接受/拒绝"；接受才 `POST /api/apply`；拒绝不产生任何状态变化。
   - 展示模型的推理/计划文本（当前 prompt 响应以 plan/assistant_message 呈现）。
3. **变更审核 / 历史**
   - 待审核批：场景文字 diff（added/removed/changed entities & materials、settings）、before/after/diff 图、ops 列表、目标 revision/generation；接受、拒绝。
   - 历史：undo、redo（禁用态由 `/api/scene.history` 决定）、当前 undo_depth；**checkpoint**（label 可选）→ 列表（id/label/revision/generation）→ restore（二次确认；说明"恢复为当前状态下一次提交，revision 前进"）；**不提供"回到旧 revision"按钮**。
   - 每次 apply/undo/redo/restore 后刷新 `/api/scene`、`/api/state`、`/api/usage`、图片。
4. **状态**
   - revision / generation / can_undo / can_redo / undo_depth；当前模型与 provider/status；usage（requests/attempts/tokens）；错误列表（结构化，可复制 JSON）；日志；apply/undo/render 耗时（真实 metrics）；分辨率；checkpoint 数。
   - 不显示假的"引擎测试 未接入"之类硬编码；不可用项标 `unavailable`。

### 6.3 直接编辑 → 命令映射（UI 不得发明新语义）

| UI 操作 | 提交的 op / 批 |
|---|---|
| 改实体名 | `{"op":"rename","id":..,"name":".."}` |
| 改 transform 任一字段 | `{"op":"set_transform","id":..,"translation"?:..,"rotation_euler_deg"?:..,"scale"?:..}` |
| 改灯光颜色/强度 | `{"op":"set_light","id":..,"color"?:..,"intensity"?:..}`（`range` 用 `set entities.<id>.light.range`） |
| 改材质 | `{"op":"set_material","material":..,"base_color"?:..,"metallic"?:..,"roughness"?:..,"emissive"?:..}` |
| 新建材质 | `{"op":"set","path":"materials","value":{...完整映射，含旧+新...}}`（P2 没有 add_material op；见 §9 待决策） |
| 加实体 | `{"op":"spawn","id":"..","entity":{...}}` |
| 删实体 | `{"op":"delete","id":".."}` |
| 复制实体 | 客户端生成唯一 id → `{"op":"spawn","id":"<new>","entity":{...原实体}}` |
| 改相机/网格/hidden/标签/描述 | `{"op":"set","path":"entities.<id>.camera.fov_deg", ...}` 等（schema 感知 `set`；可选组件可整块创建，`null` 清除） |
| 改 settings | `{"op":"set","path":"settings.width","value":1280}` 等；`active_camera` 需指向带 camera 的实体 |
| 添加/切换动画等（P2-2 起） | 按 §3 新 op/字段，届时更新本表与 RFC |

- 每个请求都是**完整批**：`{expected_revision, expected_generation, ops, prompt?}`；同一交互的多个字段可合并成一个批（例如改 transform 同时改材质）以保持原子性。
- 新建实体 id 规则：`[A-Za-z_][A-Za-z0-9_-]{0,63}`；客户端用 `entity_<n>` 递增并查重；冲突时换 id 或由服务端返回 `C_EXISTS`。
- 一次只允许一个"待提交编辑"；提交期间禁用控件，防止重复提交。

### 6.4 历史 / 检查点语义（与 RFC-0004 §6 一致）

- undo/redo：恢复历史快照（含 revision）；generation 各 +1；`undo_depth` 上限 128（服务端常量）；redo 栈在 apply/restore 后清空。
- checkpoint：`POST /api/checkpoint {label?}` 存**当前**场景快照 + 当时 `{revision, generation}`；**不**改 revision/generation/undo/redo；容量 64，FIFO 淘汰最旧；id 为不透明字符串（如 `cp-1`）；**只在当前进程内存**，重启即失。
- restore：`POST /api/restore {id}` → `SceneStore::restore(快照)`：采纳快照内容、`revision = 当前+1`、`generation+1`、清空 redo、把被替换状态压 undo（可 undo）；失败（未知 id `404 E_CHECKPOINT_NOT_FOUND`、校验失败、溢出）不改任何状态、不换图。restore 后 before = 新当前图、after = 同一图、diff 为无差异。
- 检查点与 undo 栈互不影响：checkpoint 不进 undo 栈；restore 进 undo 栈。
- 持久化（P2-1）：`nx save/load` + checkpoint 落盘路径/格式待定（§9）。

### 6.5 提示 → 审核 → 应用（含失效处理）

1. `POST /api/prompt {text}` 读取当前快照（含 generation），调模型，产出 pending 批；不改 scene/revision/generation/log/undo/checkpoints（只累加 usage）。
2. 前端保存该批 + `preview.revision_before` / `preview.generation_before`（RFC-0004 §4.3；响应同时给出 `generation_after`）。
3. 用户点"接受" → `POST /api/apply`，带 `expected_revision = preview.revision_before`、`expected_generation = preview.generation_before`。
4. 期间若场景被改/undo/redo/restore/分辨率变化 → 409；前端刷新 `/api/scene`，标记 pending 批"已过期"，提供"重新生成"（可把旧批作为参考文本）；不自动重试。
5. 失败错误按 §6.6 展示；`C_VALIDATION` 展开 `details` 每条（code/path/hint）。

### 6.6 冲突与错误处理（前端必须实现）

| 情况 | 响应 | 前端行为 |
|---|---|---|
| 场景已被别人/别的标签改过 | `409 C_REVISION` / `C_GENERATION`（含 `current_revision`、`current_generation`） | 刷新 scene/state/images；保留用户输入；提示"状态已变化，请重新提交/重新生成"；**不自动重放旧 ops** |
| 批内校验失败 | `422 C_VALIDATION` + `details[]` + `op_index` | 展开错误列表；待审核批保留可编辑/拒绝；定位实体/字段 |
| 未知路径 / 类型错 | `422 C_PATH_NOT_FOUND` / `C_DESERIALIZE` / `C_FORBIDDEN_PATH` | 显示 hint（例如"先整体设置组件"） |
| 批形状错 | `400 C_PARSE` | 显示 message+hint（通常是前端 bug） |
| 无 undo / 无 redo | `409 C_NO_UNDO` / `C_NO_REDO` | 禁用按钮并刷新 history |
| 未知 checkpoint | `404 E_CHECKPOINT_NOT_FOUND` | 刷新 checkpoint 列表 |
| 模型未就绪 / 不存在 | `409 E_MODEL_NOT_READY` / `404 E_MODEL_NOT_FOUND` | 保留当前模型；显示 reason；刷新 `/api/models` |
| 渲染失败 / 图像 diff 失败 | `500 E_RENDER` / `E_IMAGE_DIFF` | 表示"场景未变/旧图仍有效"；建议检查 GPU 后重试（分辨率问题已按 RFC-0004 §5.4 修复，不应再出现同尺寸错误） |
| 请求体过大 / 方法错 / 路由错 | `413 E_BODY_TOO_LARGE` / `405 E_METHOD_NOT_ALLOWED` / `404 E_NOT_FOUND` | 显示 message/hint |
| prompt 规划失败（provider/超时/校验） | 4xx/5xx 结构化错误（保留 provider 错误码） | 显示 error.code/message/hint；不产生 pending 批；可重试 |
| 应用成功但产物写盘失败 | 500，消息含"场景已提交到 revision N" | 显示"已提交但图片未更新"；刷新状态；可再触发 apply/undo 重渲染 |

前端刷新原则：任何 409/404 先重新 `GET /api/scene` + `/api/state`，再决定下一步；失败请求不改任何状态（服务端保证）。

### 6.7 安全（v2 不变）

- 只绑 `127.0.0.1`；`--host` 不提供公网模式；无 CORS 头；无鉴权；单用户本地工具。
- 请求体 ≤64 KiB、头 ≤16 KiB、ops ≤256、prompt ≤2000 字符、checkpoint label ≤120 字符、id ≤128 字符；方法仅 GET/POST；静态文件白名单（`index.html/style.css/app.js`）；`/files/*` 白名单；未知 API 404 JSON。
- 密钥只在服务端进程 env；不写日志/文件/响应；渲染子进程清理环境；日志只记方法/路径/状态/耗时（不记 key）。
- 新端点（scene/checkpoint/restore/models/model/usage/redo）沿用同一套限制与错误形状。

### 6.8 未来 UI 演进（P2-2 起，仍守四区）

- 资产列表/搜索（只读 + 点击插入）；动画 scrub/播放；音频事件列表；UI 语义树查看；路径/物理调试显示。
- 通用只读属性查看器可由 schema 自动生成，但**不做每种类型的定制编辑器**。
- 运行控制（暂停/步进/重开）加入视口区（P2-1，对应 `POST /api/run` 等，届时 RFC 增补）。
- 禁止：停靠面板系统、多窗口、主题/快捷键框架、时间线/节点图、拖拽 gizmo 大编辑器。

---

## 7. 测试 / 评测 / 性能 / 发布 / CI

### 7.1 现有（P2 起点）

| 层 | 现有内容 |
|---|---|
| 核心单测 | nx_scene / nx_commands / nx_llm_api / nx_llm_provider_openai（mock HTTP 契约）/ nx_image_diff / nx_demo / nx_gguf（107+1 ignored）；Studio `nx_studio_server` 59 lib tests |
| 契约冒烟 | `nx_studio_server/scripts/smoke.ps1`（v1 74 断言；v2 需覆盖新端点，由 task-8 更新） |
| 浏览器 E2E | v1 用 headless Chrome 跑过 29 断言；v2 需覆盖直接编辑/历史/模型面板（task-9） |
| 真实模型 | 手动 live 脚本（17 断言，DeepSeek `deepseek-flash`）；可选 `DEEPSEEK_API_KEY`，不做 CI 必过 |
| 本地 LLM | **本轮不测试**；仅 `cargo check -p nx_llm_local` |

> 上表为 P1 结束时的数字；Studio v2 合入后会新增大量 lib tests 与 smoke 断言，以 `P2_REPORT` 的复跑数字为准（本表不预写）。

### 7.2 门禁（每阶段必须）

1. `cargo test -p nx_scene -p nx_commands -p nx_llm_api -p nx_llm_provider_openai -p nx_image_diff -p nx_gguf -p nx_studio_server --lib` 全绿（+ 相关集成）。
2. Studio v2：lib 单测 + v2 smoke（所有新端点、冲突、分辨率、checkpoint/restore、模型切换、usage）+ E2E；`node smoke-test.mjs`（mock）全绿。
3. 渲染 golden：native 固定场景截图 + 容差；P2-3 起加入 wasm golden。
4. 确定性：同 seed 同输入的 simulate/replay 哈希一致（物理/动画/脚本每引入一项就加一项）。
5. 错误路径：每个新端点/新 op 至少一个 4xx/5xx 断言，且断言"失败不改状态"。
6. 集成后由 Lead 复核 diff + 复跑；P2 报告记录命令与结果。

### 7.3 CI（现状 + 计划）

- 现状：`.github/workflows/nx.yml` 已存在（core tests、wasm check、Bevy 集成、Studio smoke），但 **P0 报告说尚未在 GitHub 实际运行** → 视为"未验证"。P2 第一周：在 GitHub 实跑一次并修复；Windows + Ubuntu 两个 runner 至少跑核心 + Studio；wasm 构建 job 先做"能构建 + 体积报告"。
- 必过门禁不依赖真实 API key；真实模型评测/可选 smoke 按发布流程开启（失败告警不阻塞日常 CI）。

### 7.4 Record / Replay（P2-3 起）

- LLM 记录：provider/model/params/seed/消息/工具调用/响应（或 token 流）/usage；回放不联网、不花费用；评测与回归用。
- 引擎回放：输入 + seed + 命令日志 + 资产哈希 → 确定性重放；快照哈希比对。
- 隐私：记录默认脱敏，密钥永不入记录；用户提示可选不记录。

### 7.5 评测（真实模型 + Agent）

- 任务集（沿用 V3 方向）：改灯光/材质/加物体并渲染、结构化场景编辑、错误修复、创建对话 NPC、导航到目标等；每条有验收断言（场景 diff + 图像 + 状态）。
- 指标：首次通过率、平均工具轮次、非法调用率、越权率、人工审核时间、延迟、token/成本。V3 目标（20 任务，一次通过 ≥70%、轮次 ≤10）是**待验证目标**，不是现状。
- 真实模型评测按版本/发布跑；`deepseek-flash` 为首发 Tier 1 证据；本地模型评测在运行时实现后再纳入（本轮不做）。
- Agent 越权/注入用例必须包含"模型输出试图改 revision/version、写不存在的路径、超预算"。

### 7.6 性能（当前未测，必须补）

| 指标 | 现状 | P2 目标检查点 | 最终目标（待核） |
|---|---|---|---|
| 无头渲染 640×360 | P0 记录 ~27 帧 warmup（单次） | 记录 1280×720 frame_ms | 模板场景 native ≥60 fps |
| Studio apply 端到端 | ~2.6 s（P1 记录，含子进程渲染） | < 1.5 s（640×360） | 可交互（≤0.5 s 编辑反馈） |
| wasm 体积/启动 | 未测 | 首次测量并建档 | 体积/首帧门槛（待定） |
| 本地 LLM tok/s/TTFT | 未测，本轮不做 | — | 实现后定（V3 数字仅目标） |
| LLM 端到端（DeepSeek） | 真实闭环 attempts=1（未测时延分布） | 记录 plan_ms/provider_ms 分布 | 待定 |

### 7.7 发布与版本

- SemVer；记录 `base_bevy = 0.20.1`、wgpu 30、rustc 1.97.1；`nx` crate 内部 API 稳定性分档。
- 文档：RFC 变更走 review；schema/能力表与实现同步（本文 §1 与各 README）。
- 发布门禁（P3）：核心 + Studio smoke + wasm 构建 + golden + 真实模型评测 + 安全检查清单。

---

## 8. 风险、里程碑与完成定义

### 8.1 风险表

| 风险 | 影响 | 对策 |
|---|---|---|
| 范围爆炸（§3 全部子系统） | 每项都浅、无可操作 | 按 P2-0→P2-1→P2-2→P2-3 排序；每项交付必须闭环六件套；P2 末做一次"全部子系统 L2 + 一个 Studio 入口"审计 |
| Studio v2 前后端/后端并行集成不同步 | 契约漂移 | RFC-0004 单一契约；v2 smoke 覆盖全部端点；Lead 集成复核 |
| 把 planned 写成 implemented | 用户误以为可用 | §1 唯一基线；模型/能力状态透传；P2 报告列证据 |
| 本地 LLM 被误解为可用 | 信任损害 | `interface_only` 全链路；`chat_stream` 明确报错；不可选；本轮不测 |
| 渲染/资产/动画工作量被低估 | 拖期 | 按品类砍范围（模板优先）；Bevy 底座复用；先程序化 primitive + 属性动画 |
| 桌面/浏览器 GPU 差异 | wasm 不可用 | 尽早做 wasm 构建（P2-3）；WebGPU limits 分片；不支持时明确降级 |
| LLM 写错场景/越权 | 数据损坏/安全问题 | schema/事务/校验/CAS/审核；工具白名单；注入用例；预算 |
| 密钥泄露 | 严重 | env/密钥链；SensitiveKey；渲染子进程清 env；日志脱敏；Gateway 后置 |
| Bevy API 迁移 | 升级成本 | 固定 0.20.1；里程碑升级；只用公共 API；渲染/推理细节隔离 |
| 单 Mutex 串行化 | 并发/长时间阻塞 | 现状可接受（单用户）；provider 调用不持锁；P2 后按需拆分；Gateway 独立进程 |
| 状态全内存 | 重启丢失 | v2 文档/UI 明示；P2-1 加 save/load；checkpoint 落盘（待定） |
| 分辨率/图像 diff 边界 | 编辑失败 | 已定 v2 规则（同尺寸重渲染 before）；测试覆盖 0/8192/奇偶尺寸 |

### 8.2 里程碑与完成定义

**P2-0（当前 sprint）— Studio v2 可操作闭环 + 本地接口占位**

- [ ] RFC-0004 全部端点实现并过 lib tests + smoke + E2E；`expected_generation` 接入；分辨率修改成功；redo/checkpoint/restore/models/model/usage 可用。
- [ ] 前端四区：Scene 操作面板（实体/材质/设置/增删/复制）、redo、checkpoint/restore、模型下拉、usage、错误/冲突刷新；不硬编码 mock 文案。
- [ ] `nx_llm_local` 仅接口：`cargo check` 通过；`local/*` 在 `/api/models` 为 `interface_only` 且不可选；无本地推理测试。
- [ ] 文档：DESIGN_V4 + RFC-0004 + RFC-0005 落盘；P2 报告记录 v2 证据。
- **DoD**：一个无 key 的人在本机打开 Studio，能：改灯/材质/位置/分辨率 → 看 after/diff → undo/redo → checkpoint → restore → 切模型（mock 可切；DeepSeek 有 key 可切）→ 看 usage；全部可复跑。

**P2-1 — 可操作核心**

- [ ] 运行时循环（固定 tick、暂停/步进/重开/速度）；`nx run --steps`；Studio 运行控制。
- [ ] 渲染：贴图、相机字段编辑、曝光/MSAA/画质档、渲染统计、`explain` 最小集；`nx render --stats`；2D 最小。
- [ ] 存档：`nx save/load`（场景 + runtime? 定义）；明确 checkpoint 是否落盘。
- [ ] 诊断：`/api/state.metrics` 加帧/tick 统计；trace 最小。
- **DoD**：模板场景在 Studio 里能运行/暂停/单步；改场景后 1 秒内看到新画面；固定 seed 的 1000 tick 回放一致；存档重开恢复。

**P2-2 — 内容与表现**

- [ ] 资产：glTF/PNG/WAV/字体导入 + 引用校验 + Studio 资产列表；`nx assets` CLI。
- [ ] 动画：属性 clip + animator + scrub；音频：clip/事件/播放 + 面板；UI：声明式 + 语义树 + 输入机器人。
- **DoD**：一个含 glTF 道具、动画、音效、HUD 的场景能纯文本/Studio 制作并在 Studio 里看/听效果；每项至少 L2 + 一个 Studio 入口。

**P2-3 — 行为与系统**

- [ ] 脚本 VM spike 定稿 + 沙箱 + 命令桥；物理选型 + 刚体/碰撞/查询；导航/FSM/BT；`nx build --target native` 可运行包；trace/replay/record；模型目录/角色/路由最小版 + 账本。
- **DoD**：模板 demo 可玩（输入→行为→动画/音频/UI）；物理/脚本/导航测试可复跑；一条命令产出 native 可执行包；角色路由与 fallback 记录可查。

**P3-1 — 平台与多人**

- [ ] wasm 交互场景 + 浏览器实测进 CI 矩阵；Lightyear 网络复制；Gateway（鉴权/限流/审计/密钥）；流送。
- **DoD**：浏览器 Chrome/Edge 可运行 demo；双客户端可复跑；浏览器/团队通过 Gateway 调模型且前端无密钥。

**P3-2 — 1.0**

- [ ] 性能达标、发布打包、L4 门禁；Local LLM 运行时（按 RFC-0005 的 DoR/Done，另行排期，不阻塞 1.0 的远程/服务器路径）。
- **DoD**：发布清单（版本/迁移/文档/模板/CI/安全/性能）全部勾选；L4 审计通过。

> **P2 全量完成判定（"全部功能可操作"的 P2 含义）**：§3 每个子系统至少 L2 + Studio 可操作入口（或批准的 CLI 豁免）；模板 demo 可由文本/Studio 从零做到可运行并构建；P2 报告逐项列出证据（命令、截图、测试数、未达项）。

---

## 9. 仍待决策（不阻塞 P2-0）

1. **目标品类/模板**（3D RPG？叙事？沙盒？）——决定 P2-2/P2-3 的子系统优先顺序（如 UI/对话 vs 物理/导航）。
2. **团队/节奏**：P2 的 8–15 人假设是否成立；若不足，先砍 P2-2/3 的广度（保 Studio/场景/渲染/构建闭环）。
3. **Studio 是否需要"嵌入运行时游戏画面"**（PIE 式 viewport）还是在 P2 只做静态 before/after 渲染 + 运行控制；前者成本高得多。
4. **检查点/存档持久化**：落盘格式与位置（`out/checkpoints/*.json`？）；是否进 git；恢复语义是否跨进程一致。
5. **显式材质创建 op**（`add_material`/`set materials.<new>`）：当前只能整体替换 `materials` 映射；是否加新 op（向后兼容扩展）。
6. **多场景/项目结构**：Studio v2 只加载单个 `--scene`；`project.toml` + `scenes/*.json` + `prefabs/` 的目录约定何时落地。
7. **物理/脚本/网络选型**（Avian/Rapier；Rhai/Luau/JS/Wasm；Lightyear）——各需 spike 定稿。
8. **Gateway 部署形态与时机**（本机/团队/云）；Studio 是否始终限 loopback。
9. **本地 LLM 何时重启**（P3-2 或更早）：需先定 tokenizer/量化优先级与测试门槛（RFC-0005 §6/§7）。
10. **真实模型评测预算**：哪些模型进发布门禁、密钥如何管理；DeepSeek 计费与数据策略是否接受。
11. **wasm 支持承诺**：P2 是否必须"浏览器可交互"还是仅构建+体积数据；Safari/Firefox 的最低版本。
12. **`/api/state` 与 `/api/scene` 的字段权威**：当前设计 `/api/scene` 是 revision/generation/history/checkpoints 的权威，`/api/state` 保留兼容并增量补充；是否最终合并。
13. **旧 `MODEL_LAYER.md` 的更新**：`ProviderAdapter` 实际形状与 DeepSeek 模型 ID 已变化；本文与 RFC 为准，是否回写 `MODEL_LAYER.md`（本轮不改它）。

---

## 10. 文档地图与维护

| 文档 | 角色 |
|---|---|
| `DESIGN_V4.md`（本文） | P2 起点总设计：状态基线、能力地图、模型层、Studio 规格、测试/里程碑 |
| `engine/docs/rfcs/0004-studio-operable-api.md` | Studio v2 HTTP API 契约（冻结） |
| `engine/docs/rfcs/0005-local-llm-interface.md` | 本地 LLM 接口、现状与未来路线（本轮不测试） |
| `DESIGN_V3.md` / `DESIGN_V2.md` / `MODEL_LAYER.md` / `DECISIONS.md` | 历史定位与完整愿景；实现状态以本文 §1 为准 |
| `engine/docs/rfcs/0001..0003` | 架构、命令事务、LLM 模型层；命令/生成语义以 0002 为准 |
| `engine/docs/nx/P0_REPORT.md` / `P1_REPORT.md` / `KNOWN_ISSUES.md` / 后续 `P2_REPORT.md` | 阶段证据与遗留；测试数字以报告为准 |

**维护规则**：实现状态变化时先改 §1（与对应报告）；能力/接口变化同步改 §3 与 RFC；任何"planned"在落地前不得写成 implemented；RFC-0004/0005 的字段变更必须兼容已有客户端或升 API 版本（`server.api_version`）。
