# 无编辑器 LLM 引擎（Editor-less Engine）设计 v3

- 日期：2026-12-15
- 定位修正：v2 把"人用的完整编辑器 + LLM Copilot"当成产品，方向错了。**LLM 不是编辑器的助手，LLM 就是编辑器。** 本设计删掉传统引擎里臃肿的编辑器功能（面板、图编辑器、时间线、蓝图……），把工程投入到 ① 完整可用的运行时 ② 机器可读的创作契约（schema/文本/命令/校验） ③ LLM 推理与 Agent 工具闭环 ④ 验证/评测/回放。
- 继承：v2 的运行时能力清单（去掉其中所有编辑器 UI 部分）；`DESIGN_V1.md` / `DESIGN_V1_BEVY.md` 的 LLM 推理内核（共享设备、WGSL、GGUF、Web/WASM）；v0 的 JSON 场景/稳定 ID/事务命令/统一协议/可复跑；Bevy fork 策略（更少补丁，因为不再做编辑器）。

## 0. 一句话

**一个没有传统编辑器的完整引擎：场景、逻辑、动画、UI、材质全部是可以被 LLM 可靠读写的文本；引擎提供完整的运行时、校验器、预览/回放/评测工具；人类只保留一个极薄的控制台（视口 + 对话/命令 + 变更审核 + 状态），以及普通文本编辑器/CLI 和美术 DCC（Blender 等）。**

> "省掉编辑器"不是省掉能力：每项能力都仍然存在，只是它的操作入口从"人点某个面板"变成"schema + 文本 + 命令 + 自动校验 + 预览"。**任何只能靠点点点操作的功能都算没做完。**

## 1. 为什么这样设计

- 传统编辑器里绝大多数 UI 是"给操作/信息一个可视化入口"：检查器、内容浏览器、材质图、蓝图、时间线、UI 编辑器、地形笔刷、音频混音器、导航网格编辑、构建面板、调试器……每一项都要定制 UI、状态管理、插件 API，是 Unity/Unreal 体积与复杂度的主要来源之一。
- LLM 的强项是**读写文本、生成结构化内容、调用工具、从错误中修复**；它不需要（也不该）去模拟人点那些面板。把功能做成文本 + 命令 + schema，LLM 可以直接做；人类也照样可以读、改、diff、版本控制。
- 这样团队可以把"编辑器团队"的预算转移到：**运行时能力、推理内核、文本格式与编译器、校验/评测/回放、工具契约**——这些才是 LLM-native 引擎真正的价值。
- 代价与取舍：**不是面向非技术人群的"零代码编辑器"**，而是面向"技术型创作者 / AI 导演 / 小团队"；美术资产继续用成熟 DCC（Blender、Aseprite、DAW 等）+ 标准格式导入；人通过"意图 → 审核 → 试玩"来控制，而不是拖面板。这是主动选择，不是缺陷。

## 2. 砍掉什么 / 保留什么 / 替换成什么

| 传统编辑器功能 | 处理 | 替代（面向人 + LLM 的统一入口） |
|---|---|---|
| 每种组件定制的 Inspector | **砍** | schema/`describe`/`spec` 生成文档；LLM 改文本；可选：只读的通用属性查看器（从 Reflect 自动生成，不按类型定制） |
| 内容浏览器/资源管理器 | **砍**（只留极简文件列表/搜索） | git 仓库 + `assets.search` + CLI；Studio 里最小资源搜索/拖入 |
| 关卡/场景编辑器（大量 gizmo、面板） | **砍**；只保留视口里的运行/暂停/选择/相机（可选） | JSON 场景 + `apply` 命令；`run/render/diff` 反馈；PIE 用 Studio 视口 |
| 材质图/着色器图编辑器 | **砍** | 材质参数 JSON + 直接写 WESL/WGSL（LLM 生成 + 编译错误定位 + 预览渲染） |
| 蓝图/可视化脚本图 | **砍** | 文本脚本（沙箱 VM，spike 选型）+ 声明式行为/对话/任务 DSL |
| 动画时间线 / Sequencer 编辑器 | **砍** | 声明式动画片段/状态机/时间线文本；运行时 Sequencer 读取；按帧预览、diff |
| 动画曲线/状态机/IK 编辑器 | **砍** | 文本描述；IK 参数、混合树用声明式格式；运行时行为完整 |
| UI 可视化编辑器 | **砍** | 声明式 UI 文本（热重载）+ Accessibility 语义树给 Agent；视口实时显示 |
| 地形/植被雕刻/笔刷 | **砍** | 高度图/程序化参数文本 + 导入外部 heightmap；运行时地形完整 |
| 物理约束/碰撞体编辑 | **砍** | 场景 JSON 里声明刚体/碰撞体/关节；物理查询工具；运行时完整 |
| 音频混音器/音效编辑器 | **砍** | 声明式总线/音效/事件配置；运行时音频完整；语音走 TTS 管线 |
| 导航网格可视化编辑 | **砍** | CLI 烘焙参数 + 运行时查询；错误用数据解释 |
| 性能分析器/调试器 GUI | **砍**（不维护 GUI） | 结构化统计、Chrome trace 导出（用外部工具看）、`explain`/`stats` 命令、LLM 问答；Studio 只显示摘要 |
| 构建/烘焙/项目设置面板 | **砍** | `project.toml` + CLI（`build/cook/run/package`） |
| 插件管理器/资产商店 UI | **砍**（后期可做 Web 版目录） | cargo/注册表/CLI |
| 纹理/网格/模型/音频等导入设置编辑器 | **砍** | 导入配置文件 + CLI + 自动默认；重新导入命令 |
| 本地化表格编辑器 | **砍** | CSV/JSON 表 + 校验/占位符检查 |
| 停靠窗口/多窗口/主题/快捷键体系 | **砍** | Studio 是固定四区薄壳；不用做通用 UI 框架 |
| 多用户协同编辑界面 | **砍** | 以 git 为中心：分支、diff、review、合并；不实时协同光标 |
| 资产预览器（每个类型一个） | **砍** | 统一走 `render/preview` 生成缩略图/截图；通用图片/音频查看 |
| 过场/关卡流送可视化编排 | **砍** | 声明式时间线与流送配置文本；运行时完整 |

仍然**保留的"人用界面"**只有 Studio（见 §4）以及外部工具（文本编辑器、git、浏览器、Blender 等 DCC）。

## 3. 新的创作闭环

### 3.1 文本即源码（Text is the project）
工程就是 git 仓库里的一组文本（+ 标准二进制资产）：

```text
project.toml              项目、平台、构建目标、模型与供应商、预算
scenes/*.json             场景/关卡：实体（稳定 ID/路径）、组件、标签、语义描述
prefabs/*.json            预制体与变体
materials/*.toml          材质参数（+ 可选 .wesl 自定义）
shaders/*.wesl            WESL/着色器
animations/*.json|dsl     片段、状态机、混合、IK 参数、Sequencer 时间线
behaviors/*.dsl           行为树/FSM/GOAP、对话、任务
ui/*.json|dsl             运行时 UI 声明（语义名/角色/动作）
scripts/*.<vm>            沙箱脚本（逻辑/LLM 生成）
agents/*.json|toml        persona、prompt、工具、记忆、模型、预算、评测
evals/*.json              评测任务与断言
assets/**                 glTF、纹理、音频、字体等（由 DCC/生成管线产出）
```

- **场景是规范 JSON**（稳定 ID、可局部 diff、带 `$schema`）；其余领域使用小 DSL/配置文件；人类可读、git 友好、LLM 可写、无需编译。
- 每个格式都有：JSON Schema/语法、校验器（带 file:line:col + 错误码 + 修复提示）、规范化 formatter、紧凑 `spec`（可整体塞进上下文）、可选 GBNF 语法（约束解码）。
- 场景编辑既可以直接改文件，也可以走 `apply` 命令批（revision CAS、dry_run、原子、回滚、undo）；两者最终等价、都进同一个事务/审计/撤销体系。
- 没有隐藏状态：编辑器（Studio）不保存任何"只存在于 UI 里"的数据；删掉 Studio 也能完整构建和运行。

### 3.2 Agent 创作循环（外部 Agent 与 Studio 内的 Copilot 共用）
```text
读 spec/schema → snapshot/query 当前状态 → 计划
→ 改文本 / apply 事务（可 dry_run）→ validate（编译器/校验器）
→ run / render（无头或 Studio 视口）→ 看结果（截图、图像 diff、日志、统计、explain）
→ 修复 → test / eval → 请求人审核或直接提交（按权限档）
```
- 工具面刻意收敛（参考 Sculta/Jolteon 的 4 工具思路）：
  - 对外 MCP/CLI 核心：`spec`（按需主题文档）、`read`/`inspect`（语义快照/查询）、`edit`（文本或命令批事务）、`run`（模拟/渲染/测试/回放）、`tx`（checkpoint/undo/rollback）——具体命名以 `nx_llm_proto` 为准。
  - 内部还注册：`validate`、`render`、`diff`、`test`、`eval`、`build`、`checkpoint/restore`、`assets.*`、`llm.*`、`agent.*`。
- **渐进披露**：默认只给 `spec`（几百 token 的语言速查），复杂能力用 `inspect(topic)` 按需取；观察默认 delta-first。
- **严格模式**：校验失败/不变量违背 → 整体回滚、不写出半成品、给出定位；LLM 拿到错误后重试（有轮次/时间/token 上限）。
- **权限**：只读 / 建议 / 需确认 / 自动（白名单+预算）四档；所有修改带来源（模型/提示/种子）写入审计；人可一键撤销/回滚。
- 人在环路：Studio 展示"变更审核"（文件 diff + 关键画面 before/after + 影响的测试），人决定接受/拒绝/继续。

### 3.3 文本格式设计准则（决定 LLM 能不能写对）
1. 少概念、正交原语；一个东西只有一种写法（不要 JSON + 图 + 宏三套并存；可选紧凑 DSL 只能作为同一命令层的语法糖并自动规范化）。
2. 语义选择器（如 `vertical`、`outer_rim`、`lights`、`hero`）取代易错的索引/句柄；稳定 ID 用字符串/路径。
3. 行式、diff 友好；允许注释；提供 canonical formatter（LLM 的 diff 噪声最小化）。
4. 缩写词表最小、字段名直白；枚举/单位/范围在 schema 里自明。
5. 紧凑：常用操作有管道/简写（如 `scene.json | add(light, ...) | render` 这种风格可按需加），但导出仍是规范格式。
6. 错误信息面向修复：错误码 + 位置 + 期望/实际 + 建议命令；能被 LLM 直接消化。
7. 每类格式都有"最小可运行示例"，由测试保证与实现同步（防止 spec 漂移）。

## 4. Studio（唯一的"编辑器"，极薄壳）

固定四区，不做面板系统、不做定制编辑器、不做插件 UI：

1. **视口 / 运行**：运行/暂停/单步/重开；相机轨道/平移；可选点选查看；显示画面/序列帧；浏览器或原生均可。
2. **提示/控制台**：一个输入框（自然语言或命令）；流式显示计划与工具调用；可选定上下文（当前场景/选中实体/最近错误）；可粘贴代码/命令。
3. **变更审核**：文件 diff + 关键画面 before/after + 受影响测试；接受/拒绝/回滚/检查点/分支；历史与审计记录。
4. **状态**：错误、日志、运行统计、测试结果、模型/显存/推理耗时、构建状态。可选：通用只读属性查看（Reflect 自动生成）和图结构通用只读视图（不提供编辑图）。

- Studio 是**查看器 + 审批台**，不是创作主界面；创作主界面是"提示 + 文本"。
- 实现建议：一个轻量的**网页应用**（同一套 UI 同时服务 Native 和 Web；引擎本地起服务或嵌入 WebView；不需要 egui 大外壳）；可用 Web 技术快速做 diff、图片对比、日志流。CLI 是 power user 与 CI 的主入口。Studio 不进入引擎核心依赖图，删掉它不影响构建/运行。
- 不做：停靠/多窗口/主题/插件面板/每种资产定制编辑器；这些正是要省的复杂度。

## 5. 运行时能力（完整，但全部数据驱动、无专属 UI）

运行时是完整引擎，能力按目标品类逐步补齐；所有能力都通过"文本/命令/schema"可操作，并且可在无 GUI 条件下测试：

| 子系统 | 1.0 目标能力 | 创作入口（无编辑器） | 验证方式 |
|---|---|---|---|
| 场景/世界 | ECS、层级、预制体、关卡流送、固定 tick、回放、存档 | JSON 场景/预制体 + `apply` 事务 | validate、`simulate --frames`、replay |
| 渲染 | PBR/IBL、阴影、后处理、2D、GPU 粒子/VFX、地形、可选路径追踪(Solari)、画质档位 | 材质参数 JSON / WESL；场景组件；渲染设置文本 | `render --at`、截图 diff、`explain`（为何未绘制） |
| 动画 | 骨骼/混合树/状态机/IK/根运动/重定向/Sequencer 运行时 | 声明式 JSON/DSL；按帧预览 | 状态查询、确定性回放、截图 |
| 物理 | 刚体/碰撞/关节/角色控制/查询/CCD（Avian 优先，Rapier 评估） | 场景声明；物理命令/查询 | 确定性测试、场景 golden |
| 音频 | 总线/混音/空间/流式/动态音乐/TTS | 声明式事件与配置；TTS 管线 | 事件日志、波形/触发测试 |
| 导航/传统 AI | 导航网格、寻路、BT/FSM/GOAP、感知 | 文本 DSL；烘焙 CLI | 模拟测试、路径/决策断言 |
| 运行时 UI | 控件、布局、文本/本地化、Accessibility 语义树 | 声明式 UI 文本（热重载） | 语义树测试、截图、输入机器人 |
| 网络 | Lightyear：服务器权威、复制、预测/回滚、WebTransport | 网络配置文本、命令 | 多人回放、网络测试 |
| 脚本 | 沙箱 VM（Rhai/Luau/JS/Wasm 里 spike 选）+ Rust 插件 + Wasm mod | 文本脚本 + 类型绑定 | 编译/单测/回放 |
| 资产 | 导入器（glTF/纹理/音频/字体/GGUF/WESL）、DDC、烘焙、流式、热重载、语义索引 | 导入配置文本 + CLI + `assets.*` | 导入测试、hash、依赖图 |
| 构建 | 一条命令出 Native/Web 包；DDC；shader 预热；裁剪/压缩；增量发布 | `project.toml` + CLI | 构建产物测试、体积/启动门槛 |
| 诊断 | 结构化日志/错误码、trace 导出、统计、崩溃报告、回放 | CLI/JSON + 外部 trace 查看器 | 自动检查 |
| 平台 | Windows/Linux/macOS + Web(WebGPU)；功能档位由能力清单决定 | 同一工程多目标 | CI 矩阵 |

原则：**任何能力都不允许"只有 GUI 才能用"**；如果某个编辑功能无法用文本/schema/命令表达，那说明数据模型还没设计好（先修数据模型，不加 UI）。

## 6. LLM 内核与 Agent（沿用 v1/v1-bevy 的结论）

- **模型覆盖范围：不只是本地 LLM。** 本地 wgpu 推理只是四类通道之一；市面主流模型/服务商通过**统一 LLM API + 适配器 + 模型目录/角色路由**接入：OpenAI 兼容协议（OpenAI/Azure/DeepSeek/Qwen/智谱/Moonshot/MiniMax/火山/SiliconFlow/OpenRouter/Together/Fireworks/Groq/xAI/Perplexity 等）、原生协议（Anthropic Messages、Google Gemini、AWS Bedrock Converse、Vertex、Ollama、llama.cpp/vLLM/SGLang 本地服务），以及自托管 **Gateway**（浏览器/多用户隐藏密钥、限流审计）。能力（tools/JSON Schema/推理模式/视觉/音频/嵌入/语音）按模型协商，降级必须显式；支持等级（Tier 1/2/3）与测试矩阵自动生成。详见 `MODEL_LAYER.md`。
- **推理内核**：Bevy Render World 共享 RenderDevice（wgpu 30），自研 WGSL 内核（Q4_0/Q8_0 + f32 累加基线，后续 Q4_K 等）；GGUF + arch 适配；tokenizer/chat template；KV 分页/前缀共享；采样/种子/stop；GBNF 约束解码；模型目录/流式加载；本地优先，远程后端可选；Web 只启用 wgpu `webgpu`（不编 naga/wgpu-core），异步、模型权重单独下载、遵守 WebGPU 默认 limits；目标 Qwen2.5-0.5B/1.5B Q4 做基线。
- **创作 Agent（引擎外/Studio 内）**：用 §3.2 工具闭环做"意图→文本/命令→校验→运行→看→修→审"；人管审批与目标。编码 Agent 通过 MCP/CLI 接入，同一工具注册表。
- **运行时 Agent（游戏内）**：Mind 栈（persona、感知、记忆/检索、规划、工具、对话）、Director；异步/预算/取消/降级到确定性行为；权威在服务器；Agent 即资产（可版本化、diff、评测）。
- **内容生成**：文本/图片/音频/（后期）3D 都走统一生成作业 → 校验 → 审核 → 资产管线（带模型/提示/种子/许可来源）；默认本地优先。
- **评测驱动**：场景任务集（"加一盏暖灯并渲染"、"建一个有对话的 NPC"、"修一个材质报错"、"让角色走到门口并播放动画"），量化工具轮次、成功率、人工审核时间、回放可复现；进 CI。**"不用编辑器完成任务"是核心 KPI。**

## 7. Bevy fork（更简单了）

- Fork完整 Bevy（0.20.1，wgpu 30，需要 rustc 1.97.1+），我们的 crate 同 workspace；保留上游同步纪律、补丁最小化、上游优先（同 v2 §2.2）。
- 因为不再做编辑器，**删掉编辑器相关的补丁与依赖**：不需要 egui/bevy_egui 大外壳、不需要 PIE 编辑器钩子、不需要 per-type inspector/graph/timeline；Studio 是独立薄应用。
- 仍需的 fork 工作只有：LLM 计算在 Render World 的调度/帧预算/异步回读、反射语义元数据与 schema 导出、资产导入/DDC/流式钩子、WebGPU 裁剪。其余都在 `nx_*` crate 里（无需 `nx_editor` 大 crate）。
- 运行时 crate 组与 v2 §3.3 相同（去掉 nx_editor 组，加一个很小的 `apps/studio`）。
- 美术/动画/音频制作继续用 DCC（Blender、Aseprite、DAW 等）→ 标准格式导入；引擎不重造建模/绘画/混音工具。
- BSN/可视化图不作为主创作格式（面向 LLM 的主格式是 JSON/DSL）；Bevy 的 BSN/API 可以给 Rust 开发者作为代码级用法保留。

## 8. 工程、测试、发布

- 主干工具链围绕 CLI：`nx spec / schema / describe / validate / lint / format / run / render / diff / simulate / test / replay / eval / build / cook / package / serve`；所有输出支持 `--json` 与稳定错误码；CI 完全不需要 GUI。
- 测试：单元/集成；场景 golden（native + Web 截图容差）；确定性回放；LLM 评测（任务成功率/轮次/非法调用率/越权率/延迟/成本）；性能基准（帧、加载、WASM 体积与启动、推理 tok/s、TTFT）；浏览器矩阵（Chrome/Edge 必测，Safari/Firefox 尽量）；fuzz（GGUF/场景/脚本/网络）。
- 文档：由 schema/注册表生成参考，`spec` 供上下文；RFC 流程；模板项目；迁移指南。
- 发布：SemVer、记录 `base_bevy`/wgpu、LTS、资产/场景迁移、API 稳定性三档。

## 9. 路线图（团队比 v2 小，因为没有编辑器工程）

| 阶段 | 时间 | 团队 | 交付 |
|---|---|---:|---|
| **P0 闭环原型** | 0–2 月 | 2–4 | fork + 同步/CI；LLM 内核 spike（Render World 共享设备 + Qwen2.5-0.5B Q4 native/浏览器）；JSON 场景 + schema/validate + 无头渲染；CLI；Studio 四区最小版；**演示**：提示 → LLM 改场景 → 校验 → 渲染/截图 diff → 审核/撤销 |
| **P1 Engine Alpha** | 3–8 月 | 4–8 | 运行时：资产管线（glTF/纹理/音频/GGUF）、渲染/材质（WESL）、动画运行时/Sequencer、物理、音频、脚本 VM、运行时 UI、输入/相机、导航/BT、存档、本地化、构建 Native+Web；LLM 单 session 运行时 + 工具注册表 + GBNF；Agent 创作评测；一个完整可玩的 3D 模板（无编辑器） |
| **P2 Production Beta** | 9–18 月 | 8–15 | 网络（Lightyear）、地形/VFX、更多渲染与画质档位、世界流送、多人 LLM 策略、插件 SDK/Mod、内容生成管线（图/音/文）+ 审核、多 Agent 与 Director、诊断/回放、Web 性能、文档/模板、可选商业化准备 |
| **P3 1.0** | 18–30 月 | 15–25 | 稳定性/性能/兼容/迁移、安全审计、完整文档与模板、LTS、性能/体积/Agent 指标验收；移动/主机按需评估 |

**相对 v2 省掉的**：整个编辑器（停靠/面板/检查器/内容浏览器/图编辑器/时间线/UI 编辑器/自定义资产编辑器/编辑器插件系统/PIE 编辑器集成）——这是最大的一块 UI 工程；换来的是更早的运行时完整度和 LLM 闭环质量。

**验收指标（示例，最终按目标品类定）**：
- 一个不懂引擎内部的人（会提需求、会看画面）在 Studio 里用自然语言 + 审核，能在 1 天内做出一个含场景、动画、对话 NPC、UI、交互的小 Demo；所有改动可 diff/撤销/复现。
- 20 个创作任务集：Agent 一次通过率 ≥70%、平均工具轮次 ≤10、人工审核时间尽可能低、非法/越权调用率有硬门槛。
- 浏览器 Qwen2.5-0.5B Q4 ≥20 tok/s（独显笔记本）；native 1.5B Q4 ≥30 tok/s；生成时渲染帧受控。
- 同适配器固定种子可复现；golden 截图稳定；一条命令出 Native/Web 包；WASM 体积/启动有基线与门槛（Bevy 基础决定量级约 5–10MB gzip+）。

## 10. 风险与对策

| 风险 | 对策 |
|---|---|
| 目标用户不接受"无编辑器"（尤其非技术美术/策划） | 明确目标人群是技术型创作者/AI 导演/小团队；Studio 提供提示+审核+视口；美术继续用 DCC；用公开 demo 证明"更快做出可玩内容"；不做"人人可用的零门槛工具"的承诺 |
| LLM 写文本出错 | 严格 schema/校验/编译错误定位、GBNF 约束、事务回滚、测试/评测、审批档；重要改动由人或强模型确认 |
| 丢失可视化编辑的直观性 | 实时视口/热重载、截图 before/after、按帧预览、通用只读查看器；但不为每个功能做编辑器 |
| 文本格式难用/难学 | 少量正交 DSL + `spec` + 示例 + canonical formatter + 错误提示；必要时加紧凑管道语法，但仍是同一命令层 |
| 运行时范围仍然巨大 | 按目标品类砍范围；不追 UE 渲染上限；先做 P1 的"可玩模板"再扩；参考 v2 风险表（Bevy 版本/编译/WASM/推理性能） |
| Bevy 版本/API 变动、编译慢 | 固定基线 + 里程碑升级 + 补丁最小化 + 上游优先（同 v2） |
| 推理性能不足/显存不够/Web 限制 | 本地优先但允许远程可选；量化/分片/预算；只承诺浏览器 0.5B–2B；native 大模型；不比裸吞吐 |
| 安全/隐私/成本（LLM 能改工程） | 工具白名单、沙箱脚本、权限档、审计、预算/限额、离线/本地模式、模型/许可证治理 |
| 市场认知："没有编辑器=不完整" | 重新定义叙事：编辑器不是产品的 UI，LLM+文本+审核是创作界面；提供强 CLI/Studio/评测；把省下的工程量变成运行时与推理优势 |

## 11. 需要你拍板

> 已拍板事项见 `DECISIONS.md`：首发 Tier 1 提供商 = DeepSeek（其它按推荐：local-first、Gateway 持密钥、Qwen2.5/Llama 3.x 本地基线、v1.0 以文本/工具/嵌入为先）。以下保留为后续决策参考。

1. 确认目标用户就是**技术型创作者 / AI 导演 / 小团队**（接受"无传统编辑器，只有 Studio+文本+CLI"），还是仍要照顾完全非技术用户（那需要给某些功能补 UI，范围会大很多）？
2. 目标品类（先做哪种游戏）——决定 P1 运行时先补哪些能力。
3. Studio 形态：**轻量网页应用（推荐，Native/Web 共用、易做 diff/图片对比）**，还是先只有 CLI + 文本编辑器？
4. 主创作格式用 JSON，还是引入紧凑管道 DSL（Sculta 风格，省 token、好写）作为一等语法糖（自动规范化成 JSON）？
5. 剧本脚本 VM、物理/网络后端是否按 spike 结果定（Rhai/Luau/JS/Wasm；Avian/Rapier；Lightyear）？
6. 命名/开源许可/商业策略、团队与节奏（P0–P1 需要 2–8 人，你能否投入？）。
7. 模型覆盖：首发必须第一方支持哪些提供商/模型（OpenAI/Anthropic/Gemini/Azure/DeepSeek/Qwen/智谱/Moonshot/火山…）？默认数据策略是 local-first 还是 cloud-allowed？是否接受浏览器/多用户走引擎 Gateway 持有密钥？
