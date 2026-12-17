# LLM-native 通用引擎设计 v2（基于 Bevy fork）

- 日期：2026-12-15
- 定位：一套 **完整、通用、可扩展** 的游戏引擎（编辑器 + 运行时 + 内容管线 + 多平台 + 多人 + 工具链），面向人创作；同时 **LLM 是内核级一等公民**（推理、Agent、内容生成、编辑器 Copilot 都由引擎自己承载），不是"外挂一个聊天框"。
- 基础：**fork Bevy**（0.20.1 起，wgpu 30），在同一个 workspace 里加入我们的引擎 crate、编辑器、运行时与工具。
- 取代：`DESIGN.md`（v0 调研）、`DESIGN_V1.md`、`DESIGN_V1_BEVY.md` 中"插件小样"的定位；那几份里的技术结论（LLM 内核、共享设备、Web/WASM、工具协议、事务/回放）继续作为本文档的子部分。
- 现实前提：Unreal/Unity 是上千人年量级的工程。即使以 Bevy 为底，做"完整引擎"也需要 **多年 + 团队**。本文的"完整"指：对目标品类（见 §1.3）有完整闭环的 1.0，而不是 3 个人一年追平 UE5；路线图按 3 年、团队 3→30 人估算。

---

## 1. 定位与边界

### 1.1 双原生（Dual-native）
- **Human-first**：编辑器、可视化、撤销/重做、协作、调试、构建、文档都要像专业引擎；人不用写代码也能做场景、动画、UI、逻辑。
- **LLM-native**：引擎的每一项能力都有机器可读的契约（schema / command / event / snapshot / test）；LLM 可以在编辑器里、在运行时里、在 CI 里端到端地**看、改、跑、验**，而不只是聊天。
- 判定标准：同一件事（改灯光、建场景、加行为、修报错、烘资产）——人通过 UI 能做，LLM 通过工具也能做，**两者走同一条命令链、同一个事务、同一个撤销栈、同一套测试**。

### 1.2 三类用户与核心差异化
1. **人类创作者**：场景/关卡/材质/动画/逻辑/UI/数值/构建。
2. **引擎内 LLM/Agent**：NPC 认知、叙事导演、世界生成、自动化测试、实时内容。
3. **外部 Agent/开发者**：编码 Agent、CI、插件作者（CLI/MCP/IDE）。

差异化（也是护城河）：
1. 内核自带本地 LLM 推理（Native + 浏览器 WebGPU，同一 Rust 内核、与渲染共享 GPU）。
2. 全引擎"LLM 可操作"：所有子系统暴露语义 API，工具调用=引擎命令，结果可回放/可验证。
3. 编辑器 Copilot 与运行时 Agent 共用同一套 Agent 运行时、记忆、权限、预算与评测。
4. 人机协作的治理：LLM 的每个修改都可预览、diff、撤销、审计；不静默改世界。
5. Web/WASM 一等：同引擎能出 Web 版本（WebGPU），LLM 也能在浏览器本地跑小模型。

### 1.3 目标品类（建议，待拍板）
- **首选**：中小体量 3D 游戏（RPG/冒险/叙事/沙盒/模拟）与 Web 3D/2D 游戏；2D 复用同一套渲染/UI/音频/LLM。
- **不追**：AAA 写实画面（纳米级几何、影视级 GI 调优）、主机首发级性能、亿级实体的开放世界、顶级物理破坏。Bevy（尤其 Solari 路径追踪、WESL、mesh shader 等）的渲染能力会尽量利用，但渲染顶级画质不是本引擎的卖点，LLM 集成才是。
- 若你们要的是"给某个具体品类做的完整引擎"，请告知品类；路线图排序会随之调整。

### 1.4 1.0 的"完整"定义（验收清单）
编辑器 + 运行时 + 构建/烘焙 + 资产管线 + 脚本 + 物理 + 动画 + 音频 + 导航 + 游戏框架 + 运行时 UI + 网络 + 3D/2D 渲染 + 持久化/存档 + 诊断/性能分析 + 插件 SDK + 模板/文档 + LLM 推理内核 + Agent 运行时 + Copilot + 内容生成 + 安全/权限 + 测试/评测。目标平台 v1.0：Windows/Linux/macOS + Web（WebGPU）。

---

## 2. Fork 策略（最先落地）

### 2.1 为什么 fork 而不是纯插件
- 需要改到 Bevy 内部/边界：Render World 里的持久计算调度与帧预算、反射元数据与语义注册表、资产导入/DDC/流式加载钩子、编辑器需要的 picking/undo/PIE 状态、Web 的 WebGPU-only 裁剪。
- 纯插件会在渲染调度、资产管线、编辑器集成处碰到硬边界，长期成本更高。
- 目标形态：**"Bevy 发行版"** —— 一个带我们自己引擎层与编辑器的 Bevy fork；能不 fork 的部分尽量用新增 crate，越少改上游越好。

### 2.2 Fork 纪律（必须写进 CONTRIBUTING）
1. Fork 完整 `bevyengine/bevy`（保留 git 历史），加 remote `upstream`。我们的分支 `main`，上游标签保留。**不改名 Bevy crate**（便于合并；对外发布用我们的产品名）。
2. 仓库布局：整个 fork 就是引擎 monorepo；新增我们的 crate 加入同一个 Cargo workspace members，不复制 Bevy 代码。
   ```text
   crates/bevy_*           上游代码（尽量不动）
   crates/nx_*             我们的引擎层（nx_ 为占位前缀，正式名待定）
   apps/editor             编辑器（egui + Bevy 视口）
   apps/runtime            运行时 player
   apps/cli                nx CLI（build/cook/run/serve/export/test）
   apps/cooker / server    烘焙器 / 专用服务器
   templates/              项目模板
   examples/              引擎示例
   docs/rfcs/              设计决策（RFC）与迁移指南
   evals/                  LLM/Agent 评测任务与基线
   tools/                  构建、检查、基准脚本
   ```
3. **补丁最小化**：修改 `bevy_*` 的每一处都要有独立 commit、理由、对应的上游 PR/issue（能上游就上游）。目标：`bevy_*` 的 diff 只包含无法通过插件/新 crate 实现的部分（如 render graph 钩子、语义元数据钩子）。其余全部放在 `nx_*`。
4. **同步节奏**：跟 Bevy 每次正式发布（约 3 个月一版）+ 必要时跟 main；每次同步都跑我们的全套 CI + Bevy 核心测试子集；同步冲突/补丁失效是 P0 级任务。禁止长期落后（最多落后一个 release）。
5. **贡献回上游**：把通用能力（compute 调度钩子、反射元数据、资产流式接口、Web 优化）提 PR；回到"上游为主"的形态（目标是 fork diff 占比越来越小）。若 Bevy 上游接受我们的关键架构（如 LLM 钩子/编辑器接口），则升级为正式依赖，fork 只保留引擎层。
6. **许可证**：保留 Bevy 的 MIT/Apache 双许可声明与 ours 的许可；不复制 Unreal/Unity 的代码、美术、品牌或专有资产。
7. **版本号**：引擎有自己的 SemVer；每个引擎版本记录 `base_bevy = 0.20.1`；API 有 stable/experimental/internal 三档稳定性标记与弃用周期。

### 2.3 初始补丁清单（按需逐项验证，能不 patch 就不 patch）
| 区域 | 期望的钩子 | 不 patch 的替代 |
|---|---|---|
| Render World | 持久计算/渲染图节点顺序、帧预算、设备访问、异步回读 | 先用公共 API（custom render node / Render schedule）验证，不够再改 |
| 反射/ECS | 语义元数据（描述/单位/范围/权限/AI hint）、稳定 ID、schema 导出 | `nx_reflect_ext` 用 TypeRegistry 包装，仅在 derive/注册处加钩子 |
| 资产 | 导入器/DDC/内容寻址/GGUF 流式/重导入依赖图 | Bevy 资产系统已有 processor/loader 扩展点，先做外部适配 |
| Web | 仅 WebGPU 的 feature 裁剪、fetch/OPFS 虚拟文件系统、异步调度 | 通过 feature 组合与自定义配置 |
| 编辑器 | Play-in-Editor 状态快照/恢复、picking、gizmo、undo 接入 | `nx_editor` 自己做，尽量只读 Bevy 世界 |
| 脚本 | 脚本 VM 与引擎命令层的绑定（不必须改 Bevy） | 独立 crate |

### 2.4 编辑器技术选型（最关键的产品决策之一）
- 现状（2026-12）：Bevy 官方编辑器尚未发布（`bevy_editor` 原型、Feathers、BSN，`.bsn` 可热重载的人读格式在计划中；社区有 Cauldron 等编辑器）。所以**不能等 Bevy 编辑器**。
- 方案：**编辑器用 egui（经 bevy_egui 嵌入 Bevy 视口）做外壳**，因为 Unity/UE 级编辑器需要 docking、属性面板、内容浏览器、图形化编辑器、时间线、多窗口；egui 生态在这些工具型界面上最成熟、迭代最快。渲染视口用 Bevy（离屏渲染到纹理）。
- 编辑器是**独立程序**（`apps/editor`），通过命令协议驱动运行时/世界；可同进程调试，也可连接已运行的游戏（BRP/本地 IPC）。这样编辑器崩溃不会带走游戏，也方便 Play-in-Editor。
- 长期：把面板迁到 Bevy 原生 UI（Feathers/BSN）是可选路线；`nx_editor` 内部用我们自己的面板/属性抽象，避免绑定死。
- bevy_egui 与 Bevy 0.20 的兼容性需要 fork 小补丁或等待升级；这是可接受的维护项（同样是 fork 的理由之一）。

---

## 3. 总体架构

### 3.1 分层

```text
┌─────────────────────────────────────────────────────────────────────────────┐
│ 应用层： 编辑器(egui+Bevy视口) │ 运行时 Player │ CLI/Cooker │ 专用服务器 │ Web 版   │
├─────────────────────────────────────────────────────────────────────────────┤
│ 自动化与协作：Copilot / Agent 协议(BRP/MCP) / 评测与 QA / 构建农场 / 插件与市场   │
├─────────────────────────────────────────────────────────────────────────────┤
│ 游戏框架：GameMode/实体生命周期、控制器、输入、相机、存档、对话、任务、交互      │
├─────────────────────────────────────────────────────────────────────────────┤
│ 仿真：物理 │ 动画 │ 音频 │ 导航 │ 传统 AI(BT/GOAP) │ 网络/复制 │ VFX/粒子 │ 地形  │
├─────────────────────────────────────────────────────────────────────────────┤
│ 世界：ECS、层级、预制体(BSN/JSON)、关卡流送/世界分区、时间/tick、回放、确定性     │
├─────────────────────────────────────────────────────────────────────────────┤
│ 资产：AssetServer、导入器、烘焙/DDC、虚拟文件系统、流式/热重载、语义索引、来源审计  │
├─────────────────────────────────────────────────────────────────────────────┤
│ 子系统：渲染/RHI(wgpu) │ UI │ 脚本 VM │ LLM 运行时(nx_llm_*) │ 音频后端 │ 平台层  │
├─────────────────────────────────────────────────────────────────────────────┤
│ 内核：数学、反射/Schema、序列化、任务/并行、内存、日志/诊断、ID、命令/事务/撤销    │
└─────────────────────────────────────────────────────────────────────────────┘
```

### 3.2 引擎对象模型（所有子系统统一遵守的不变量）
- **Entity**：稳定 GUID + 人类可读 Name + 组件集（Bevy ECS）。ID 跨保存/复制稳定；运行时临时 ID 不暴露给 LLM。
- **Asset**：GUID + 源文件路径 + 类型 + 内容哈希 + 导入设置 + DDC 产物 + 依赖图 + 来源（手写/导入/LLM 生成：模型、提示、种子、许可证）。
- **Component**：Bevy 组件 + 语义元数据（标题、描述、单位/范围、类别、标签、可读写权限、AI hint、示例）；从 `Reflect` + 属性宏派生。
- **Command**：JSON（可读、可存、可发、可 diff、可复放），带 schema、校验、revision CAS、dry_run、事务（全成或全回滚）、可撤销（与编辑器共用撤销栈）、审计信息（谁/什么/为什么）。
- **Event**：typed、可订阅、可流式、可回放；外部 Agent 通过 BRP 看到的事件流是同一个事件层。
- **Query/Snapshot**：原始（ECS，调试用）与语义（按用途分组的投影，如灯光、相机、可交互物、Agent 列表）；默认给 LLM 的是语义快照（delta-first），不是组件大杂烩。
- **Surface**：每个实体/资产可声明"可被谁、用哪些工具、做什么"，并带权限；LLM 的工具注册表从命令注册表 + Surface 自动生成。
- **不变量**：一切影响世界/工程状态的数据都必须可序列化、可观测、可回放、可撤销；"看不见的状态"视为 bug。确定性：固定 tick、注入时间、可种子随机、确定的迭代/调度顺序（提供单线程/锁步模式）。

### 3.3 模块划分（`nx_*` 占位名）

| 组 | crates | 说明 |
|---|---|---|
| 内核 | `nx_core`, `nx_reflect_ext`, `nx_commands`, `nx_serial`, `nx_diag`, `nx_replay` | 数学/ID/时间/RNG（kernel 用 Bevy/glam）；语义反射与 schema；命令/事务/撤销；版本化序列化；诊断；确定性回放 |
| 渲染 | `nx_render`, `nx_materials`, `nx_post`, `nx_vfx`, `nx_terrain`, `nx_font` 等 | 以 Bevy 渲染为底；材质图→WESL；后处理；VFX；地形；着色器热重载/编译缓存；解释"为什么没画出来" |
| 资产 | `nx_assets`, `nx_import_gltf`, `nx_import_texture`, `nx_import_audio`, `nx_import_model(GGUF)`, `nx_vfs`, `nx_ddc`, `nx_cook`, `nx_search` | 导入器可插拔；内容寻址 DDC；烤制；流式；热重载；语义索引；浏览器 fetch/OPFS |
| 世界/场景 | `nx_world`, `nx_scene`, `nx_prefab`, `nx_streaming`, `nx_save` | BSN/JSON 场景；预制体；关卡流送/世界分区；存档；版本迁移 |
| 仿真 | `nx_physics`, `nx_animation`, `nx_audio`, `nx_nav`, `nx_behavior`, `nx_net`, `nx_input`, `nx_camera` | 物理(Avian/Rapier 适配)；动画状态机/混合/IK/Sequencer；音频；导航；BT/GOAP；Lightyear 适配；输入；相机 |
| 脚本 | `nx_script`, `nx_script_api`, `nx_plugin_wasm` | 嵌入式脚本 VM、类型检查与引擎绑定、WASM 沙箱（native wasmtime / 浏览器原生模块） |
| 游戏框架 | `nx_gameplay`, `nx_interaction`, `nx_dialogue`, `nx_quest` | 游戏模式、角色控制、交互、对话系统、任务系统；**LLM 产出的叙事/逻辑的落点** |
| LLM | `nx_llm_core`, `nx_llm_compute`, `nx_llm_models`, `nx_llm_agent`, `nx_llm_safety`, `nx_llm_meta` | 推理运行时；内核；模型目录/下载；Agent 认知；安全/权限；meta/评测 |
| LLM 协议 | `nx_llm_proto` (BRP 方法 + MCP 封装), `nx_llm_spec` | 外部 Agent 与引擎内 LLM 共用的工具层 |
| 编辑器 | `nx_editor` + 子模块（scene/assets/graphs/inspector/timeline/copilot/profiler） | egui 外壳 + Bevy 视口；共享命令层/撤销栈 |
| 应用/工具 | `apps/editor`, `apps/runtime`, `apps/cli`, `apps/cooker`, `apps/server` | 产品二进制与 CLI |

依赖规则：上层依赖下层，禁止反向；`nx_llm_*` 不能依赖编辑器；渲染/资产等不要互相依赖；提供 trait/接口以便插件替换（物理、脚本、网络、音频、模型后端）。

---

## 4. 子系统设计与 LLM 钩子

> 每一节都包含：**目标 / 关键设计 / 依赖与取舍 / LLM-native 钩子 / 1.0 验收**。这是完整引擎的骨架。

### 4.1 核心运行时、ECS、场景、时间
- ECS 沿用 Bevy ECS（并行调度、change detection、observers、relations）；我们的命令层在其上做事务/撤销/稳定 ID/语义元数据。
- 时间：固定 tick（可配 30/60Hz）+ 渲染插值；可注入时钟；暂停/步进（编辑器与测试）；确定性模式（固定系统顺序、固定随机种子、可选单线程调度、浮点约束说明）。
- 场景：BSN（Rust 宏，人用）与 JSON 场景（LLM/管线用）双向映射；预制体/变体/嵌套/实例化；子场景与关卡流送；世界分区（大世界，后续）。
- 回放：输入+种子+命令日志 → 确定性重放；LLM 会话记录也进回放。
- LLM 钩子：语义快照/查询、事务命令、`explain`、回放工具（让 LLM 能复现 bug、做反事实实验并回滚）。
- 1.0：场景/预制体/流送/存档/迁移完整；确定性回放覆盖模拟层。

### 4.2 渲染与材质（基于 Bevy 渲染）
- 沿用 Bevy 0.20 渲染栈：wgpu 30；PBR/IBL、阴影/CSM、后处理、2D、UI、GPU 驱动；可选用其 Solari 路径追踪（离线画质/光照烘焙）、WESL、mesh shader 等；Web 端走 WebGPU 路径，WebGL2 仅作降级。
- 我们的分层：渲染图/后处理预设/材质图（节点图→WESL 源码，编译缓存，错误映射到节点/源码行）；渲染档位（Web / Medium / High / Native RT）；Shader warmup / PSO 缓存；设备丢失恢复。
- 可观测：每 pass 时间、draw call/三角数、显存估算、GPU timestamp（不支持时标 unavailable）、可见性/剔除调试、"为什么这个物体没被画出来"（可见性、材质、管线、绑定、frustum）。
- LLM 钩子：语义化的场景/材质/灯光编辑命令；`render` 截图+差异+校验；`explain`；由 LLM 写 WESL/材质图时的编译-反馈-修复循环；生成纹理/HDRI 进资产管线。
- 1.0：PBR+IBL+阴影+后处理+粒子/地形+2D+运行时 UI；性能与 Web 档位达标；材质图/热重载稳定。

### 4.3 资产管线与 DDC
- 虚拟文件系统（native 文件系统 / Web fetch+OPFS+Cache Storage）；AssetServer 异步加载；导入器插件（glTF/GLB、OBJ、FBX 后续、PNG/JPG/KTX2、WAV/OGG、字体、WGSL/WESL、GGUF 模型、行为/对话图）。
- 导入设置（纹理压缩/尺寸、网格 LOD/碰撞、模型量化等）+ 重新导入 + 依赖追踪；内容哈希 → DDC（本机/共享缓存）→ 按平台烘焙（纹理 BCn/ASTC、网格压缩、shader variants、Web 资源打包）。
- 热重载（源文件变化 → 导入 → 依赖刷新 → 运行时更新）；浏览器无文件系统用显式重新加载/上传。
- 生成资产（LLM/图像/音频/模型）的一等支持：来源（provider/model/prompt/seed/license/费用）写入元数据；审核/校验/替换；可回滚。
- 语义索引：资产名/描述/标签/向量嵌入，让 LLM 能按意图找资产。
- LLM 钩子：`assets.search/import/describe/reimport` 工具；导入错误带修复建议；语义搜索；生成资产进入同一 DDC 与审核流程。
- 1.0：导入→DDC→烘焙→打包全链路可复现；热重载稳定；资产依赖/许可证可审计。

### 4.4 动画
- 骨骼/蒙皮/形态目标（Bevy 动画基础 + 扩展）；动画剪辑、混合树、状态机、IK、根运动、重定向、事件/通知；Sequencer/Timeline（过场动画，编辑器可视化时间线）；NPC 的动画与对话/音频同步；物理交互（布娃娃后续）。
- LLM 钩子：语义查询动画/状态；用图/脚本创建状态机；生成/编辑时间线命令（带 preview/回滚）；对话驱动表情/口型（音频 lip-sync 后续）；动画事件触发 LLM 行为。
- 1.0：状态机/混合/IK/Sequencer/重定向可用，编辑器可预览。

### 4.5 物理
- 选型：**Avian**（纯 Rust、ECS 原生、WASM 友好）优先，评估 **Rapier**（成熟、特性多、可开启 determinism）作为复杂项目后端；用 trait 适配，避免写死。
- 刚体/碰撞体/关节/角色控制器/射线与形状查询/CCD/触发器/分层过滤；**固定 tick 与顺序**；确定性声明与边界（浮点/平台差异要说明，锁步模式限制并行）。
- 编辑器：物理体/碰撞体的可视化与编辑；PIE 中可视调试。
- LLM 钩子：`physics.query/raycast/overlap`、创建/修改碰撞与物理命令、`explain` 为什么没碰撞/穿透；物理事件进事件流（可被 Agent 订阅）。
- 1.0：刚体/碰撞/角色/查询/关节稳定；可复跑测试。

### 4.6 音频
- 原生/浏览器统一用跨平台后端（评估 Kira 或 Bevy audio + web audio）；总线/混音器/效果/空间音频/流式/随机化；音乐分层与动态音乐；音频资源导入与压缩。
- **语音**：TTS 作为 LLM 内容管线的一环（本地/远程模型），带缓存；对话音频与字幕。
- LLM 钩子：语义化音频事件/播放命令、动态音乐/SFX 选择（模型+规则）、生成音频进入资产管线；语音对话（STT→LLM→TTS）作为 Agent 交互插件。
- 1.0：混音/总线/空间音频/流式/字幕/语音接口。

### 4.7 导航与传统 AI
- 导航网格烘焙/加载/查询、A*/漏斗路径、避障、群体/转向；动态障碍（后续）。
- 传统 AI：行为树（BT）、有限状态机、Utility、GOAP、黑板、感知（视锥/听觉）；目标选择、编队、掩体（后续）。**逐帧/高频行为永远用确定性规则，LLM 只负责低频的高层决策与对话**（混合式 AI 架构）。
- LLM 钩子：LLM 计划映射为 BT/GOAP 参数或命令序列；可通过查询工具感知世界；传统 AI 节点也可调用"LLM 节点"（带超时、预算、fallback）。
- 1.0：导航网格 + 路径 + BT/FSM/GOAP + 感知；混合式 Agent 可配置。

### 4.8 脚本与扩展（LLM 写代码的落点）
- 三档：
  1. **数据/图**：场景（BSN/JSON）、动画图、材质图、行为图、对话图、UI。
  2. **嵌入式脚本**：沙箱化、热重载、可在 Web 运行、对 LLM 友好——候选 Rhai（纯 Rust）/ Luau（mlua）/ JS（Boa）/ Wasm 组件；M0 用 1 周 spike 按"wasm 可用性、性能、调试、类型/schema、LLM 语料熟悉度、许可证"定夺。脚本只通过公开的引擎 API 工作，带类型与命令绑定。
  3. **原生 Rust 插件**：性能关键/引擎扩展；编辑器内热重载（dylib 策略需验证）；发布时静态链接。
- 沙箱：脚本能力声明（可用 API 集）、资源限制、错误隔离；LLM 生成的脚本必须先编译/测试/可回滚；不可用时给出诊断与修复建议。
- 脚本即资产：版本化、diff、测试、模板、代码生成来源标记。
- 1.0：至少一档跨 Web 的脚本 VM + 原生插件 SDK + 热重载 + 测试框架。

### 4.9 运行时 UI / 交互
- 运行时 UI 基于 Bevy UI/Feathers + BSN（热重载、布局、文本/字体、本地化、无障碍 AccessKit、输入焦点、样式 tokens）；编辑器 UI 用 egui。数据绑定、列表/滚动、动画、输入处理。
- **可访问性树同时是 Agent 的语义 UI 模型**（role/name/state/action，参考 Playwright/无障碍树思路）：LLM 点按钮 = 触发同一个 action，而不是猜像素。
- LLM 钩子：用 JSON/BSN 生成/修改 UI（带预览与截图 diff）；读取语义树；模拟输入；无障碍一致性测试。
- 1.0：常用控件、布局、文本/本地化、可访问性树、UI 热重载。

### 4.10 网络与多人
- 传输抽象：WebTransport(QUIC)/WebRTC/WebSocket（Web 回退）/UDP/TCP（native）；基于 **Lightyear**（Bevy 0.20 对应 0.31，服务器权威、预测/回滚、与 Avian 集成、WebTransport/WASM）做复制/预测/回滚，必要时扩展。
- 复制：实体快照/增量、输入/命令、RPC、兴趣管理、权威服务器；确定性/回滚与物理/动画一致性。
- **LLM 多人策略**：默认服务器端推理（成本/隐私/一致性），流式 token 复制给客户端；也可按房间配置本地小模型/远程服务；对话状态与 transcript 同步、持久化；NPC 权威在服务端；延迟与打断（取消、超时、降级为脚本）；token 费用/限额/审计；模型配置不进客户端。
- LLM 钩子：网络事件/状态进工具层；Agent 可查询复制状态；服务器/客户端调试工具；LLM 测试机器人做多人 QA。
- 1.0：服务器权威复制 + 客户端预测基础 + WebTransport/WebSocket + 大厅/匹配（最小）+ LLM 服务端策略。

### 4.11 游戏框架
- 游戏模式/状态机、实体生命周期（spawn/despawn/池化）、角色/控制器/相机、输入映射（键盘/鼠标/手柄/触屏）、交互系统（可交互对象、提示、拾取/使用）、对话系统、任务/目标/触发器/事件、存档/读档（世界状态 + 会话/记忆序列化）、本地化、成就（后续）。
- 对话系统同时支持**图（人类可控）**与**LLM 生成（动态）**；任务系统支持 LLM 生成/改写但要经过校验（schema + 可达性检查 + 测试）。
- 1.0：RPG/冒险所需的基础框架完整，模板工程可跑通。

### 4.12 构建、烘焙、发布（CLI）
- `nx build/cook/run/package/serve/test/export`；项目配置（目标平台、质量档、资源清单、模型清单/量化、语言）；DDC 复用；shader 变体/预热；WASM 裁剪/压缩（wasm-opt）；打包（Windows/Linux/macOS 安装包；Web 静态资源 + 模型下载；专用服务器）。
- 版本/补丁/内容更新（热更新清单、增量资源）；崩溃报告符号；CI 集成。
- 1.0：一条命令产出可运行桌面/Web 包；构建可复现、可缓存、可发布。

### 4.13 诊断、性能与 QA
- 结构化日志/错误码/上下文建议；tracing/chrome trace；性能面板（CPU 系统、GPU pass、内存、加载、资产 DB）；帧捕获与回放；远程调试（BRP）；崩溃处理；Profiler 与 Inspector（编辑器内）。
- QA 自动化：确定性回放测试、黄金图像测试、输入机器人、fuzz、性能基准（native/Web 两套）、浏览器矩阵（Chrome/Edge/Safari/Firefox）；**LLM 测试 Agent**（生成用例、探索场景、报告 bug、Playwright 式语义 UI 操作）；评测套件进 CI。
- 1.0：性能/诊断工具可用于日常开发；CI 覆盖 native + web + 确定性 + golden。

### 4.14 编辑器（详细）
- 窗口/面板：
  - **Project/Content Browser**：资产浏览、导入设置、DDC 状态、语义搜索、生成资产审核、来源/许可证。
  - **Scene/Level Viewport**：Bevy 离屏视口 + egui 覆盖层；选择/变换 gizmo、吸附、网格、相机导航、PIE、多视口（后续）。
  - **Hierarchy** 与 **Inspector**：自动由 Reflect/schema 生成 + 自定义编辑器；多选；批量编辑；锁定/只读字段。
  - **Material/Shader Graph**：节点图→WESL；实时预览；错误定位。
  - **Animation/Sequencer**：时间线、关键帧、曲线、预览。
  - **Behavior/Dialogue/UI Graph**；**Agent Graph**（LLM 节点 + 规则节点）；**UI Editor**（运行时 UI，实时预览）。
  - **Profiler/Debugger**：帧时间、AI 会话 telemetry、GPU、日志、回放。
  - **Build/Cook Panel**、**Project Settings**、**Plugin Manager**、**Console**。
  - **Copilot / Agent 面板**：上下文（选择、场景语义快照、错误、文档、最近命令）→ 计划 → 工具调用；**权限档：只读 / 建议 / 需确认 / 自动（可设白名单与预算）**；每次修改可预览/diff/撤销/写审计日志；多步任务的检查点；可调用本地或远程模型。
- **统一命令层**：编辑器每个 UI 操作都产生命令；LLM 产生同样的命令；因此自动获得撤销/重做、协作、回放、脚本化、测试与 LLM 可操作性。这是编辑器"人机共用"的基石。
- **Play-in-Editor**：编辑世界快照 → 启动运行时世界 → 停止时恢复；运行时可暂停/步进/热重载脚本与资产；LLM 在 PIE 中可以玩/测试。
- 插件/面板 SDK：每个资产类型自动生成默认面板，自定义编辑器用我们的 UI 抽象注册；编辑器命令通过同一个 schema 暴露给 LLM（自定义编辑器也能被 LLM 驱动）。
- 1.0：上述面板 + 命令/撤销 + PIE + 插件面板 + Copilot 四档权限；稳定性与键盘工作流达标。

### 4.15 LLM 推理内核（`nx_llm_core` / `nx_llm_compute` / `nx_llm_models`）
（详见 `DESIGN_V1_BEVY.md`，此处摘要）
- 集成方式：Bevy Render World 里的持久计算（RenderDevice/Queue 共享，RenderStartup 建资源，每帧 chunk 执行，map_async 异步回读 token id，主世界事件）；**wgpu 30 = Bevy 版本**，自研 WGSL 内核（Q4_0/Q8_0 + f32 累加基线；后续 Q4_K 等），不依赖 wgpu 31 的库共享设备（cera/inferi 仅作 spike 参考；Burn 自带后端）。
- 模型：GGUF + arch adapter；tokenizer/chat template；模型目录/下载（许可证、哈希、量化、架构、上下文、硬件要求）；权重共享、LRU、分片遵循 WebGPU limits（单 buffer 256MiB、storage binding 128MiB、每 stage 8 storage buffers、workgroup ≤256、shared ≤16KiB）。
- Session/KV：分页 KV、前缀共享、取消；调度：prefill 分块、decode 逐步、帧预算、多会话 continuous batching（后续）；采样/种子/stop/GBNF 约束解码（从命令 schema 生成）——保证工具调用合法。
- 后端抽象：本地 `WgpuBackend` 默认；远程 OpenAI 兼容（native/浏览器 fetch）可选；`unavailable` 明确；隐私/离线模式。
- 嵌入式工具调用：`inspect/apply/render` 等工具注册表；权限/预算/重试/审计（见 §5）。
- Web：只启用 wgpu `webgpu`（不编 naga/wgpu-core 到 wasm）；异步；模型 fetch 分块 + Cache/OPFS；不支持 WebGPU 时降级为仅渲染/远程 LLM。

### 4.16 认知运行时（引擎内 Agent，`nx_llm_agent`）
- **Mind 组件栈**（挂在 NPC/实体上，全部可序列化/可观测）：
  - `Identity/Persona`（提示、语言风格、价值观、目标、约束、模型配置）；
  - `Perception`（场景语义查询、事件订阅、可选视觉模型；感知按需采样而非每帧）；
  - `Memory`（工作记忆/对话窗口、情景记忆、语义记忆+向量检索、社交关系、摘要；持久化与回放）；
  - `Mood/Needs/Emotion`（数值状态，LLM 输出经解析后更新，规则系统也可驱动）；
  - `Planner`（Utility/HTN + LLM 规划；LLM 输出计划 → 行为树/命令；失败重规划）；
  - `Tools`（该角色能用的游戏/引擎命令白名单：移动、说话、给物品、开任务…）；
  - `Dialogue`（流式；与对话图/字幕/语音/TTS 集成；打断/超时/降级）；
  - `Schedule/Routine`（日常作息；空闲时低频"思考"）。
- **Director/Story**（世界级 Agent）：叙事节奏、事件调度、任务/遭遇生成；约束 + 审核 + 确定性回退。
- **异步与预算**：LLM 调用是带 deadline 的任务；每帧只推进事件；token/费用/延迟预算；取消；缓存（相同上下文命中）；无模型时由 BT/规则 fallback；**永远不在物理/动画热路径同步等 LLM**。
- **Agent 即资产**：persona/提示/工具/模型/预算/评测用例以资产形式版本化、diff、可审核；Agent Graph 可视化编辑（LLM 节点 + 规则节点）。
- **多人**：权威服务器持有 Mind 状态与模型调用；客户端收到流式文本/事件；模型配置/密钥不下发；隐私模式。
- **评测**：固定场景 + 脚本化用户/工具回放，测任务成功率、越权率、延迟、成本、恢复；进 CI。
- 1.0：多 Agent 并发、记忆、规划、工具、对话、Director、回放、评测、降级。

### 4.17 内容生成管线（`nx_llm_meta` 等）
- 文本（对话/任务/世界观/本地化初稿）→ 校验（schema/可达性/一致性）→ 审核 → 进资产/图/表。
- 2D 图像（概念图/纹理/UI 素材）、音频（TTS/音效/音乐）、3D（外部 text-to-3D/本地模型，后期）、动画（后期）：全部走**统一生成作业**：provider/model、提示模板、种子、参数、成本、许可证、产物 → 自动导入/验证（拓扑/贴图/格式）→ DDC → 可回滚；失败/不合格进审核队列。
- 人类审核与"生成即草稿"策略；来源标记让运行时/导出可过滤（例如禁止未审核资产进包）。
- 模型/供应商管理：本地优先；远程供应商可配（密钥只在设置中）；离线模式；成本/额度/审计。

### 4.18 平台与 Web/WASM
- 平台能力清单（由 adapter 生成）与渲染/模拟/LLM 的档位选择；Windows/Linux/macOS 优先，Web(WebGPU) 一等，移动/主机后续评估（需要平台 SDK 与专门团队）。
- Web 约束内建：默认 WebGPU limits、单线程（无 SharedArrayBuffer 依赖）、异步初始化、模型流式、内存/设备丢失处理、WASM 体积预算（引擎 gzip 5–10MB 量级；权重另行下载）。
- 构建矩阵：native release + wasm（webgpu）/（webgl2 仅降级）；Chrome/Edge 优先，Safari/Firefox 按 WebGPU 成熟度列兼容矩阵。

---

## 5. LLM 与引擎的统一契约（LLM-native 的"标准"）

1. **元数据即文档**：每个组件/资产/命令/事件都注册：标题、描述、单位/范围、枚举、示例、类别/标签、AI hint、读写权限、版本。由宏从 `Reflect` + doc 注释派生；`spec`/`schema` 自动生成（人读的文档也从同一来源生成，防漂移）。
2. **三层接口**：
   - 原始层（BRP/ECS 查询、组件读写）——调试用，能力全但语义弱；
   - 语义层（`snapshot/query` 投影、领域对象、交互语义、UI 无障碍树）——LLM 默认用这层；
   - 意图层（Copilot/Planner：自然语言 → 计划 → 工具命令；带预览）——人机交互用。
3. **命令即工具**：工具注册表 = 命令注册表的投影（受权限/类型过滤）；工具 schema → JSON Schema → GBNF 约束解码；外部 Agent（MCP/BRP）与引擎内 LLM 用同一注册表/同一事务/同一审计。
4. **观察即反馈**：语义快照（delta）、截图+diff、渲染解释、物理/动画/导航查询、UI 语义树、日志/错误码+定位+建议、性能统计（不可用项明确标 unavailable，不编造）。
5. **事务与撤销**：所有修改经 `apply`（revision CAS、dry_run、原子、回滚、undo、diff）；编辑器的撤销栈与 LLM 的修改是同一个；PIE/回放/实验可分支与恢复（类似 bevy_fairy 的 experiment 回滚）。
6. **权限与安全**：
   - 工具白名单 + 能力令牌；默认不开放文件系统/网络/任意代码；脚本沙箱/资源限额/超时/取消。
   - 权限档：只读/建议/需确认/自动（带白名单与预算）；人类可随时接管；审计日志（谁/模型/提示/命令/结果）。
   - 提示注入防护：外部文本、资产描述、模型输出都视为不可信数据；工具结果与用户指令分层；敏感工具需确认；内容安全/审核 hook。
   - 模型数据治理：本地优先/隐私模式、下载同意、许可证、哈希校验、内容来源；密钥留在设置/服务器，不下发客户端。
7. **模型与成本**：模型目录 + 量化/架构/上下文/硬件需求/许可证；本地缓存与显存预算；远程供应商可配；每 Agent/会话/设备的 token/费用/时延预算与熔断；用量统计。

---

## 6. 工程实践

- **语言/工具链**：Rust（edition 2024，MSRV 跟 Bevy，0.20.1 需 1.97.1）；wasm32-unknown-unknown；wasm-bindgen/wasm-opt；CI 缓存（sccache/自建）；`cargo xtask` 统一检查/基准/打包。
- **测试**：
  - 单元/集成（内核、命令事务、导入器、物理/动画/网络确定性）；
  - 场景 golden（native + Web 截图容差、逐帧校验）；
  - LLM：算子/模型对齐 llama.cpp、固定种子复现、record/replay、Agent 任务评测（成功率/轮次/非法调用/延迟/成本/越权）；
  - 性能基准（帧时间、加载、WASM 大小/启动、推理 tok/s/TTFT）；进 CI 有阈值；
  - 浏览器矩阵（Chrome/Edge 最新版必测，Safari/Firefox 尽量）；
  - fuzz（GGUF/场景/网络/脚本）。
- **文档**：从 schema/注册表生成参考文档；RFC 流程（架构变更必须 RFC + 评审）；教程/模板/示例（至少：3D 场景 + NPC + 对话 + 构建）；迁移指南（引擎版本/资产 schema）。
- **发布**：引擎 SemVer；每版记录 `base_bevy`、`wgpu` 版本、已知问题；LTS 原则；资产/场景版本与迁移；插件 API 稳定性承诺。

---

## 7. 路线图（相对月份，团队规模为假设）

| 阶段 | 时间 | 团队 | 目标与交付 |
|---|---|---:|---|
| **P0 基础与原型** | 0–2 月 | 3–5 | Fork 搭建（upstream 同步、CI）；升级 Rust；`nx_core/nx_commands/nx_reflect_ext` 最小版；LLM 内核 spike（Render World 共享设备计算 + Qwen2.5-0.5B Q4 native/浏览器）；编辑器壳（egui + Bevy 视口）；最小场景 + 命令/撤销；**端到端演示**：编辑器里让本地 LLM 用工具改场景、截图、撤销 |
| **P1 Engine Alpha** | 3–9 月 | 6–10 | 编辑器核心（视口/hierarchy/inspector/content browser/PIE/undo）；JSON+BSN 场景、预制体；资产管线（glTF/纹理/音频/GGUF，DDC）；脚本 VM + 绑定；基础物理/动画/音频/UI/输入/相机；导航/BT 基础；构建 CLI（native+web）；模型目录/流式加载；Copilot 面板 + 四档权限；Agent 运行时 v0（人格/记忆/工具/对话）；评测与基准骨架；模板项目 |
| **P2 Production Beta** | 10–20 月 | 12–25 | 渲染完善（材质图/后处理/VFX/地形/画质档位/性能）；动画系统（状态机/IK/Sequencer）；物理完善；音频/语音；导航/AI；网络（Lightyear 复制/预测/回滚、WebTransport）；World Partition/流送；运行时 UI 完善/本地化/无障碍；诊断/Profiler/回放；插件 SDK；DDC/烘焙/打包完整；多人 LLM 策略；生成内容管线（图/音/文）与审核；文档/示例 |
| **P3 1.0** | 21–32 月 | 25–40 | 稳定性/性能/兼容性/迁移工具；完整文档与模板；资产市场/插件目录（可选）；平台扩展（移动评估）；安全审计；LTS 流程；性能与 Web 达验收指标 |
| **P4 超越** | 2–4 年+ | 按需 | 高级渲染（更大世界/更高质量）、主机（合作/授权）、云 LLM 集群/路由、LoRA/微调管线、多模态（视觉/语音）、协作编辑、AI QA 农场、市场/社区 |

**验收指标示例（待定稿）**：
- 本地推理：浏览器 Qwen2.5-0.5B Q4 在笔记本独显 decode ≥20 tok/s、TTFT <1s；Native 1.5B Q4 ≥30 tok/s；与 llama.cpp greedy token 一致率 ≥95%；同适配器固定种子可复现。
- 帧预算：生成期间 60fps 目标场景平均帧时间增量受控（如 ≤20%），无单次主线程阻塞 >16ms。
- 构建：Windows/Linux/macOS + Web 一条命令出包；构建时间/包体/首屏加载有基线与门槛（WASM gzip 目标在 P1 后实测确定，量级 5–10MB+）。
- Agent：场景任务集成功率、工具轮次、非法调用率、越权率、延迟/成本；Copilot 修改撤销/审计 100% 可回放。
- 引擎：确定性回放覆盖模拟层；golden 截图稳定；无 WebGPU 时明确报错/降级。

**团队（P2 起需要专职）**：引擎核心/ECS/反射、渲染、编辑器/工具、资产管线/烘焙、物理/动画/音频、网络、LLM 推理内核、Agent/ML、编辑器 Copilot、平台/Web、QA/自动化、构建发布、技术写作/DevRel、产品/设计（引擎 UX 很关键）。3 人无法做"完整引擎"，这一点必须现实；以 Bevy 为底能把 P0/P1 压缩，但 P2+ 仍是几十人年的工程量。

---

## 8. 风险与对策

| 风险 | 影响 | 对策 |
|---|---|---|
| 范围/时间被低估 | 最大风险 | 明确目标品类与 1.0 清单；按阶段验收；每阶段有可玩/可用产物；不追 UE5 渲染上限 |
| Bevy 尚未 1.0、API 每版迁移 | 维护成本 | 固定 Bevy 基线；升级集中在里程碑；封装稳定公共 API；fork 维护/贡献上游 |
| Fork 与上游分叉失控 | 升级地狱/社区割裂 | 补丁最小化 + 每个补丁上游 PR；同步 CI；禁止长期落后；尽量把功能做成插件 crate |
| 编辑器工作量巨大（UE/Unity 级） | 交付慢/体验差 | egui 外壳 + 自动生成面板 + 命令驱动；先做 3D 场景/资产/脚本/构建核心；UGC/模板渐进 |
| 渲染质量与 UE 差距 | 高端市场受限 | 不承诺 AAA 画质；利用 Bevy 渲染与 Solari 等；聚焦目标品类足够好的画质；资产/光照工具补齐 |
| Web 限制（WebGPU、显存、体积、单线程） | Web 体验受限 | WebGPU-only 路径；小模型/量化/分片；模型另载；浏览器矩阵与降级；性能门槛 |
| LLM 推理性能不如 llama.cpp/WebLLM | 本地推理卖点被质疑 | 不比裸速度；护城河是引擎集成/工具闭环/可复跑；可选远程后端；kernel 持续优化（f16、subgroups、投机解码） |
| 推理库生态不成熟/许可变化 | 进度风险 | 自研内核 + kernel backend trait；模型目录与许可证校验；不捆绑模型 |
| 模型/供应商/安全/隐私 | 合规风险 | 本地优先；权限/审计/沙箱；内容审核；数据不出设备模式；供应商可替换 |
| 人才与团队 | 多年工程 | 分阶段招聘；优先核心（编辑/资产/LLM/渲染）；社区贡献与外包（文档/素材/测试） |
| 命名/品牌与既有引擎冲突 | 法务/品牌 | 尽早商标检索；不抄袭 UE/Unity 美术/命名/UI 外观；开源许可规划 |
| 平台扩展（主机/移动） | 资源消耗 | 放到 P3/P4，评估合作；架构上保持平台抽象 |

---

## 9. 前 6 周行动计划（从"设计"到"能跑"）

第 1–2 周：
1. 工具链升级到 rustc 1.97.1+、wasm target；`cargo` 提速（sccache/选项）。
2. Fork Bevy（0.20.1）建仓库、upstream remote、CI 骨架（native+wasm 构建、测试、体积门槛）、分支/同步流程文档。
3. 写 RFC-0001（总体架构）/RFC-0002（命令/事务/撤销/语义层）/RFC-0003（LLM 内核与 Render World 集成）。
4. Spike-1：Bevy Render World 内用 RenderDevice 跑 chunked GEMV + 异步回读，主世界收到 token（验证共享设备路径）；并行验证独立 Device 回退。
5. Spike-2：Bevy wasm `webgpu` feature 出图 + 体积/启动实测；浏览器加载 Qwen2.5-0.5B Q4（最简实现）。

第 3–4 周：
6. `nx_commands`（schema/校验/事务/撤销/diff/revision）+ JSON 场景 + 语义快照（灯光/相机/实体/材质的最小集合）。
7. 编辑器壳：egui + Bevy 视口（离屏渲染）、hierarchy、inspector（自动生成）、选择/变换 gizmo、撤销/重做、打开/保存场景。
8. `nx_llm_compute` 接通：单 session 流式 token（native 先用，随后 wasm），统计与事件。
9. 工具注册表 v0（inspect/apply/render）+ GBNF 约束 → LLM 改场景；权限=需确认；预览/撤销。

第 5–6 周：
10. 端到端 demo（目标）：编辑器内用自然语言让本地 LLM 完成"加一盏灯并调暖画面"→ 看到预览 → 撤销/回放；记录评测指标（成功率/轮次/延迟/帧影响）。
11. 编写评测脚本 + 基准报告；做 P1 的详细排期与用人计划；评审是否 fork 补丁需要哪些（反馈到 RFC）。
12. 决策落地：引擎/产品名（商标初查）、许可证与开源策略、目标品类、平台优先级。

---

## 10. 待你拍板（按重要性）

1. **目标品类与画质/规模上限**：先做哪类游戏（3D RPG/冒险/叙事/沙盒？Web 游戏？工具/可视化？）——决定渲染/物理/动画/网络/LLM 的优先级与 1.0 定义。
2. **团队与预算/时间**：能投入多少人、多久？是否接受"团队 3 人起步、P2 起 12–25 人、3 年 1.0"的现实估算？（这直接决定路线图要不要进一步砍范围）
3. **开源/商业策略与命名**：开源许可（MIT/Apache？）、是否商业化（市场/托管/企业支持）、产品名（商标检索）——影响 fork 策略与社区计划。
4. **编辑器路线**：v1 编辑器用 egui 外壳 + Bevy 视口（推荐，快），还是坚持等/用 Bevy 原生 UI（Feathers/BSN）？是否接受为 bevy_egui 兼容做小补丁？
5. **平台优先级**：Windows 优先还是三桌面 + Web 同时？移动/主机是否在 3 年内考虑？
6. **物理/脚本/网络后端**：Avian vs Rapier；脚本 VM（Rhai/Luau/JS/Wasm）；Lightyear 直接采用——是否同意"1 周 spike 后定"的做法？
7. **模型与本地推理的定位**：本地推理是"引擎自带必选项"（哪怕 Web 只跑小模型），还是 Native 主打、Web 可选？是否接受远程供应商作为可选 fallback（默认关闭）？
