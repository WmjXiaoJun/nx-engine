# NX Digital Twin First — 数字孪生优先的 AI 渲染引擎

- 日期：2026-12-19
- 状态：产品方向基线（数字孪生优先，同时服务游戏/实时 3D）
- 继承：[DESIGN_V4](DESIGN_V4.md) 的工程/事务/Studio 架构；本文补足产品定位与优先级
- 落地第一块：[RFC-0009 model assets](../rfcs/0009-model-assets.md)

## 1. 一句话定位

**NX 是一个 AI-native 的渲染引擎：让 AI 与工程师用可审核的 JSON/命令直接搭建、检查、运行数字孪生场景，并复用于游戏与实时 3D。**

“AI-native” 不是把聊天框贴在传统编辑器上，而是：

- 场景是**纯文本 JSON**，AI 与人都能精确 diff/review/回退；
- 每次修改走**事务 + 校验 + 重新渲染 + 图像差异**，有可验证反馈；
- 渲染是**确定性、无头优先**的（PNG、帧序列、Studio），不依赖人工盯着 GUI 才能验证；
- LLM 通过受约束的 `apply` 工具修改场景，而不是任意脚本/不可审计改动；
- 已有资产（场景、模型、相机、时间线、数据绑定）全部可被 AI 读取与操作。

数字孪生是**首要产品场景**：设备/产线/园区/建筑的建模、状态可视化、时间回放与监控。游戏是同一套核心的**第二场景**：同样的模型导入、光照、动画、运行时与编辑闭环直接复用；不为了“像完整游戏引擎”而优先做物理、音频、骨骼。

## 2. 目标用户与第一个“哇”时刻

- **目标用户**：工业/能源/楼宇/城市数字孪生团队；需要 AI 辅助搭场景、出可复现渲染、评审变更的工程团队；
  独立开发者与小团队（想把设备/园区数据变成可操作 3D 场景）。
- **第一个哇时刻**：给一个 glTF 模型 + 一句自然语言“把泵站放到场景里、暖光、展示运行中”，
  LLM 产出 `apply` 批次 → 审阅 → 一点应用 → 真实渲染出可操作的孪生场景，带撤销/历史；
  或打开 demo，拖动时间、改模型/材质、AI 直接继续改。

## 3. 当前基线（2026-12-19，诚实口径）

已有且可操作：

- 场景 JSON、严格解析、校验/稳定错误码/path；schema-aware `set`、双 CAS、dry-run、原子回滚、undo/redo/checkpoint。
- LLM 工具闭环：DeepSeek / OpenAI 兼容流式、reasoning 工具调用、审阅→接受/拒绝、渲染 diff。
- 无头真实 Bevy 渲染：7 primitives、PBR 系数、glTF 与 scene-material 图片贴图（五类 PBR 槽）、程序化材质图案、unlit、点/方向光、透视相机、PNG diff。
- Studio 四区：直接编辑实体/材质/设置、模型切换、历史/检查点、持久化/诊断、实时预览烘焙帧。
- 烘焙运行时预览：`runtime`、`motion`、属性动画（transform clip、animator、SCRUB）。
- **近期增量**：实体级 glTF/GLB 模型引用（RFC-0009）、glTF 材质贴图（RFC-0010：baseColor /
  metallicRoughness / normal / occlusion / emissive、sRGB/linear、UV0/UV1、切线）与 **scene material
  独立图片贴图**（RFC-0011：同五槽 + 路径校验 E013/E008 + Studio 材质编辑器）；**遥测通道 + 材质绑定**
  （RFC-0012：`telemetry` 时间序列 linear/step、`bindings` → material baseColor/emissive/metallic/roughness、
  E014、运行时逐帧采样）；渲染器导入、Studio MODEL/材质编辑、LLM prompt、mock 与 digital-twin demo
  （`assets/models/nx/twin_pump_station.glb` + 5 张 `assets/textures/nx/*.png`：甲板四贴图 + 状态屏；
  bearing_temp / valve_state → 传感器与遥测屏告警变色）。

还没有（不能对外宣称）：资产面板/缩略图/上传、glTF sampler/alphaMode、骨骼/蒙皮/形态键、真实 60fps 实时循环、外部/实时数据源、遥测历史回放 UI、
GIS/地理坐标、点云/IFC/BIM 导入、仪表盘/标注/空间叠加层、大规模实例化/LOD、Web/WASM 实测发布、
资产上传/浏览器/热重载、认证/多用户/Gateway。

## 4. 数字孪生能力地图与优先级

| 能力 | 为什么关键 | 当前 | 下一步 |
|---|---|---|---|
| A. 模型资产 | 真实设备/建筑/产线/园区必须以 glTF 等格式进入 | **glTF/GLB + 独立/glTF PBR 贴图已落地**（baseColor/mr/normal/occlusion/emissive，scene-material 路径字段） | 资产面板/缩略图/上传、FBX/OBJ/IFC/USD 适配、纹理压缩、热重载 |
| B. 大场景与坐标 | 园区/城市尺度的单位、坐标、性能 | 仅场景单位；无 GIS | 地理/工程坐标系、LOD/实例、场景分块、绘制统计 |
| C. 实时与数据 | 数字孪生是“活的”：数据驱动状态 | 烘焙帧预览 + **遥测→材质绑定**（RFC-0012：2 通道/3 绑定 demo） | 实时固定步长循环、外部数据源适配、transform/light 绑定、时间范围回放、告警/仪表盘 |
| D. 观察与交互 | 传感器、标注、仪表盘要可读可操作 | 静态 PNG + Studio 视口 | 运行时叠加层、标签/注释、图表/仪表盘、拾取、相机书签 |
| E. AI 操作面 | 用自然语言/Agent 改场景、解释变化 | 已有 apply 工具/审阅/图像 diff | 场景理解/查询、变更解释、批量导入助手、约束/规范检查、生成资产（后期） |
| F. 交付与治理 | 团队协作、Web 查看、可追溯 | 本地 Studio/loopback；自动保存 | Web/WASM、多场景/项目、角色/权限、Gateway、审阅审计/导出 |

游戏复用的路径：A 模型 + 渲染质量 → 动画/属性（已有）→ 运行时循环 + 交互 + 叠加层 → 物理/音频/脚本
（保持后置，除非数据/用户明确要求）。所有增量都走同一套命令/校验/Studio/AI，不做两套引擎。

## 5. 路线图（数字孪生优先）

- **T0（已到）**：属性动画 + RFC-0009 模型资产 + RFC-0010 glTF 材质贴图 + RFC-0011 scene-material 图片贴图 + RFC-0012 遥测材质绑定。
- **T1（接下来 1–2 个增量）**：
  1. 资产 manifest/列表/缩略图/上传/热重载；IBL/环境光/曝光/MSAA；sampler/alphaMode；
  2. 数字孪生示例场景扩展：building / production line；遥测字段/仪表盘可操作 demo；
  3. 实时预览路径：在现有 baking 之上，做“数据/状态变化→更新场景→重渲染 diff”的快循环，或固定步长实时渲染。
- **T2**：数据绑定与遥测（时间序列/状态源 → entity material/transform/property）、时间回放、
  数据驱动标签/叠加层、检查仪表盘；场景解释/查询工具。
- **T3**：规模与部署：LOD/实例化、地理坐标、多场景/权限、Web/WASM 发布、Gateway。
- **游戏侧**（与 T1–T3 重叠）：glTF 动画/骨骼导入 → 更完整的 PBR/后处理 → 实时循环 → 物理/音频/脚本。
  只有真实游戏使用方需要时才提前。

## 6. 验收标准（每个增量）

- 数据（schema/JSON）→ 命令（事务/回滚）→ 执行（真实渲染/运行时）→ 观察（图/统计）→ 操作入口
  （Studio/CLI/LLM）→ 可回退/测试；缺一不算“可操作”。
- 每个能力至少一个可复跑 demo + 文档 + CPU/集成测试；真实 GPU 截图/帧序列可复现。
- 不夸大：没做/没实测的能力明确列在“未做”；旧场景/旧流程保持回归（图像/测试）。
- 大模型可读：所有能力有稳定 JSON schema、错误 path、`set` 路径、prompt 文档，AI 不需要猜实现。

## 7. 不做什么（当前阶段）

- 不做完整通用游戏引擎（物理/音频/网络/脚本/骨骼）优先于数字孪生；游戏需求增长再按真实使用拉起。
- 不做云端闭源模型依赖：本地/远程/离线 mock 走统一接口，缺能力明确报错不静默降级。
- 不做不可审计的任意脚本修改场景：命令 → 校验 → 审阅 → 应用 → diff 才是主脊柱。
