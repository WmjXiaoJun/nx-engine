# 面向 AI Agent 的 WGPU 引擎：调研与规划 v0

- 日期：2026-12-15
- 状态：待拍板（范围与产品目标需要确认）
- 目标：用 `wgpu` 构建一个让 AI Agent 能可靠地 **改 → 跑 → 看 → 验** 的场景/渲染引擎。
- 北极星指标：Agent 在无人值守、无屏幕查看的条件下，用尽量少的轮次把一个任务做对（可复跑、可验证）。
- 平台（已定）：Native（Windows 优先）**+ Web/WASM（WebGPU）必须支持**；Web 不是后补的移植目标，从 M0 起就是一等构建目标。

## 0. TL;DR

1. **wgpu 引擎里 Bevy 一家独大**：50.4k stars，2026-10-08 发布 0.20、0.20.1（10-28），渲染后端使用 wgpu 30，活跃度极高。
2. **第二梯队已经断层**：Ambient（3.9k stars）在 2025-01 之后没有新提交，README 明确写"runtime work paused indefinitely"；Fyrox（9.8k stars）默认仍是 OpenGL，2026-08 才合并了 feature-gated 的 wgpu 后端草案。
3. **围绕 Bevy 已出现 Agent 工具链**（BRP + MCP：bevy_fairy、bevy_brp 等），但形态都是"外挂调试器"：读取的是原始 ECS 组件数据，需要运行中的 Rust 程序与 BRP 端口，改场景通常仍要改 Rust 代码并重新编译。
4. **机会不在渲染器本身，而在"Agent 接口层"**：语义化视图、无需编译的文本场景、确定性无头执行、原子命令、自描述 schema、可验证的反馈回路。这部分目前没有公认赢家。
5. **决策建议**：不要从零造通用游戏引擎。造一个 **agent-first、headless-first 的 3D 场景/渲染 runtime**，内核基于 wgpu，范围先窄后宽。若目标确实是完整游戏（物理/UI/动画/网络），应直接在 Bevy 上做 Agent 层，而不是自研。
6. **现象级的新变量是 Sculta/Forma**：Douyin 视频里那个"给 AI 重做 Blender、<2MB、4 行代码建法兰"的项目就是 [Forma](https://github.com/wrong-nebula/forma)，现已改名为 [Sculta](https://github.com/wrong-nebula/sculta)。它创建 14 天拿到 26,743 stars，但它是**纯 CPU 几何内核 + 软件渲染 + 0.8MB 零导入 WASM**，不是 wgpu 引擎。它验证了"Agent 原生工具"的设计路线，而不是"GPU 渲染"路线；它的做法（小工具面、事务、严格不变量、渐进披露、极简 DSL）应直接借鉴。

## 1. 调研快照（2026-12-15，数据来自 GitHub API && crates.io）

| 项目 | Stars | 最近活动 | 与 wgpu 的关系 | 定位 / 备注 |
|---|---:|---|---|---|
| [Bevy](https://github.com/bevyengine/bevy) | 50,449 | 2026-12-15 有推送；最新 [v0.20.1](https://github.com/bevyengine/bevy/releases/tag/v0.20.1)（2026-10-28） | 渲染后端，依赖 wgpu 30 | 通用引擎，ECS、插件生态、反射、场景、Remote Protocol；事实标准 |
| [Ambient](https://github.com/AmbientRun/Ambient) | 3,910 | 最后提交 2025-01-07 | 是 | 数据驱动多人游戏运行时；[README](https://github.com/AmbientRun/Ambient) 声明工作无限期暂停，团队转向 Braindump |
| [Fyrox](https://github.com/FyroxEngine/Fyrox) | 9,777 | 2026-12-14 有推送 | 默认 OpenGL；wgpu 后端为可选 feature | 编辑器优先；[PR #927](https://github.com/FyroxEngine/Fyrox/pull/927) 于 2026-08-17 合并了 `backend_wgpu`，合并说明列了若干未解决的渲染 bug |
| [wgpu](https://github.com/gfx-rs/wgpu) | 18,821 | 2026-12-15 有推送；crate 最新 31.0.1（2026-12-05） | 本身是图形抽象层 | 不是引擎，是我们要用的底座 |
| [Nannou](https://github.com/nannou-org/nannou) | 6,794 | 活跃 | 基于 wgpu | 创意编程框架，不是游戏引擎 |
| [Rerun](https://github.com/rerun-io/rerun) | 12,000 | 活跃 | 渲染/查看器基于 wgpu | 机器人数据工具，不是游戏引擎 |
| [Veloren](https://github.com/veloren/veloren) | 7,757 | 活跃 | 基于 wgpu | 游戏，不是引擎 |
| [Sculta（原 Forma）](https://github.com/wrong-nebula/sculta) | 26,743 | 2026-12-14 有推送；创建于 2026-12-02 | CPU 软件渲染，无 GPU，**不是 wgpu** | 面向 Agent 的 headless 3D 建模引擎（B-rep/CSG），WASM ~0.8MB；截图里的引擎 |
| [Jolteon](https://github.com/wrong-nebula/jolteon) | 225 | 2026-12-10 有推送 | CPU + 可选 Metal/Vulkan，**不是 wgpu** | 同作者 headless 渲染器，WASM ~479KB，9 条不变量 `--strict` 校验 |

结论：**"最火的基于 wgpu 写的引擎" = Bevy**。Ambient 曾是最像"数据驱动 + 热重载 + 多人运行时"路线的引擎，但已停摆；Fyrox 证明了把已有渲染器迁到 wgpu 的代价不低。若把范围放宽到"AI 原生的 3D 工具"，Sculta/Forma 才是当下最火的现象级项目——但它不是渲染引擎，也不是 wgpu，而是 CPU 建模内核/工具。

### 1.1 Bevy 0.20 里与"AI 友好"相关的信号

来源：[Bevy 0.20 发布说明](https://bevy.org/news/bevy-0-20/)

- **BSN（Bevy Scene Notation）** 继续演进：声明式场景组合，但它是 Rust 宏（`bsn! { ... }`），写场景仍然意味着写/编译 Rust。
- **反射 + 场景序列化**：`.scn.ron` 场景格式，依赖 `bevy_reflect`。
- **Bevy Remote Protocol (BRP)**：`bevy_remote` 提供 JSON-RPC over HTTP（默认端口 15702）、`rpc.discover`，可远程查询/生成/修改实体与组件。
- **WESL**：Bevy 全面转向 WESL（WGSL 的标准化扩展，带模块、条件编译），并有 wgsl-analyzer 工具链；shader 工具化在变好。
- **Schedule Randomization**（可设种子打乱系统顺序）与 **Catching Panics**（系统 panic 转为错误交给处理器）：说明"确定性可测"和"出错可恢复"正在成为引擎的正式需求。
- **片元/网格着色器、Solari 路径追踪、DLSS**：渲染上限很高，但也意味着自研想追平的成本极高——不要在这条轴上正面竞争。

### 1.2 现有 Agent 工具链长什么样

- [bevy_fairy](https://github.com/dark-incorporated/bevy_fairy)（31 stars，Bevy 0.20）：一个游戏内插件 + MCP 服务器，经 BRP 让 Agent `status`、`observe`、`diff`、`experiment`（带回滚）、`watch`、`burst`、`commands/run`、`scene save`、`screenshot`（支持 rect/zoom）、输入注入、`hypothesis`、`detect_anomaly`。README 自标"Vibe Coded"，但也明确写了"BRP 不提供帧时间/CPU/内存，工具会如实说不知道"——这点值得抄。
- [bevy_brp](https://github.com/natepiano/bevy_brp)（87 stars）：MCP ↔ BRP 桥，包含 `brp_type_guide`（因为 Agent 猜不出反射组件的 JSON 形状）。
- [SpawnForge / project-forge](https://github.com/Tristan578/project-forge)：Bevy + MCP 的"AI-native" 3D 引擎，自带 383 条命令清单；规模还小。
- 社区设计复盘（[buiy 的 prior-art 文档](https://github.com/intendednull/buiy/blob/main/docs/prior-art/llm-agent-interface/bevy-mcp-bridges.md)）指出 BRP 路线的核心问题：
  1. **原始 ECS 不等于语义模型**。Agent 拿到的是 `Entity` ID 和一堆 `Transform`/`Node`/`Text`，需要自己反推"这是一个叫 Save 的按钮"。
  2. 类型形状不自明，所以需要额外的 type guide。
  3. 外挂进程 + HTTP 两跳，且需要游戏先以 RemotePlugin 运行（生产构建通常不开）。
  4. 它本质是**调试接口**，不是创作/编辑接口。
  5. 它的建议：语义层（类似无障碍树/Accessibility tree）作为 Agent 主要界面，原始 BRP 作为低层调试通道。

### 1.3 案例：Forma → Sculta（截图里的引擎）

- **识别**：视频里的 "FORMA // PIPE"、`box(60, 60, 12) | bevel(vertical, 6) | shell(1)` 来自 [wrong-nebula/forma](https://github.com/wrong-nebula/forma)，仓库现已改名为 [wrong-nebula/sculta](https://github.com/wrong-nebula/sculta)（README 标题为 Sculta）。2026-12-02 创建，14 天内 26,743 stars、2,084 forks。**许可证 GPL-3.0-or-later**（只可学模式，不能把代码搬进非 GPL 项目；同作者的 [Jolteon](https://github.com/wrong-nebula/jolteon) 是 MIT）。
- **是什么**：~1.7MB native / ~0.8MB WASM 的纯 Rust headless 3D 建模引擎（Blender 的无头替代）：f64 多面体 B-rep/CSG 内核（watertight、bevel/shell/subsurf/loft/thread/pattern）、声明式管道语言 Sculta-Pipe + 语义选择器（`vertical`/`top_rim`/`outer_rim`…，不用脆弱顶点索引）、**零 GPU** 的 4 视图 PNG 软件渲染（~2.8ms）与 SVG 工程图、导出 GLB/STL/3MF/OBJ/STEP。
- **WASM 做法**：`wasm32-unknown-unknown`、零 import（无 WASI、无顶层 `node:*`）、npm 包 `sculta-3d`（`npx -y` 零安装）、同一 crate 编进 CLI / MCP / WASM / HTTP，声称原生 = WASM 场景几何一致、GLB 可 byte-identical。
- **Agent 原生设计（最值得抄的部分）**：
  1. **极小工具面**：MCP 只有 4 个工具 `eval / inspect / tx / export`，schema ~723–900 tokens；`spec` 给 ~485 token 语言速查；内嵌 GBNF 语法支持约束解码。
  2. **渐进披露**：`inspect(topic)` 按需取专题语法文档，基础 prompt 不带长尾能力。
  3. **事务 + 严格模式**：每个 eval 先 O(1) 弧拷贝快照，失败或违反不变量整体回滚；`--strict` 失败 exit code 3 且不写出任何产物；`tx` 提供 checkpoint/rollback/undo/reset。
  4. **delta-first 观察**：只回 ~100 tokens 的变化摘要；`inspect(part=...)` 只取局部事实；清理通过的 `--critique` 0 额外 token。
  5. **自验证**：几何不变量（watertight、非流形边、自交…）每次 eval 后检查。Jolteon 更进一步有 9 条渲染不变量（构图、遮挡、过曝、NaN 等）的 `--strict` 渲染 oracle，返回 ~95 token 遥测。
  6. **分发即文档**：AGENTS.md、SKILL.md、llms.txt、机器可读索引。
- **局限（对我们）**：它解决的是"无头建模/CAD 导出"，不是场景/游戏引擎——没有实时渲染循环、物理、动画、UI、交互，材质/画质有限；零 GPU 既是普适性优势也是性能与画质天花板。
- **对我们的直接启发**：
  - Web/WASM 必须是原生一等目标（第 3、4 节已按此改）；WASM 体积设硬预算；但 **wgpu 的 WASM 目标依赖浏览器 WebGPU**（Node 默认没有 `navigator.gpu`，Deno/浏览器/Edge 可用），所以 Agent 的无头循环 Native CLI/MCP 优先，Web 端用同一 Rust 核心 + WebGPU 出图；若要求"Node/Edge 无 GPU 也能渲染"，需准备 CPU 后备渲染器（列 M5 可选项）。
  - 协议层抄它的收敛：**4 个 MCP 工具**（不是二三十个）、`spec` 速查、`inspect(topic)`、CoW 事务与 delta 观察、`--strict` 校验。
  - `render` 也返回校验项与紧凑遥测（帧号、分辨率、相机、可见实体数、过曝/全黑比例等），对应 Jolteon 的 render oracle。
  - 不照搬"全部交给 CPU"；我们的差异化仍是 wgpu 渲染 + Agent 原生接口。

### 1.4 Bevy 的体积与 Web 支持（回答"Bevy 编译后多大、支持 web 吗"）

- **支持 Web**：官方 examples 全部编成 WASM 在浏览器运行；默认构建走 **WebGL2**（bevy.org/examples 标题即 "Bevy Examples in WebGL2"），另有单独的 WebGPU examples 页；0.20.1 同时提供 `bevy/webgl2` 与 `bevy/webgpu` feature（`bevy_render/webgl` → `wgpu/webgl`；`bevy_render/webgpu` → `wgpu/webgpu`），可两者都编进去、运行时选择。WebGL2 路径功能受限（无 compute shader、绑定/资源限制更紧、部分 Bevy 特性不可用）；WebGPU 路径需要较新浏览器（Chrome/Edge、Safari 26+、较新的 Firefox）。WASM 多线程需要 cross-origin isolation，默认单线程。
- **体积（均为第三方实测/公开数据，非官方承诺；随版本/feature/编译配置波动很大）**：
  - 0.17.3 debug 构建：961MB 二进制，其中 803MB 是调试信息（bevy issue #21938）。
  - 0.17.3 WASM 探针（3d + pbr + gizmos + sprite + winit + asset + default_font + png + webgl2，空相机）：编译产物 40.9MB → `wasm-opt` 后 **18.9MB** → gzip **5.5MB**（orbsh/wiki 实测，2026-10）。
  - 0.20 游戏（WebGL2，`lto=thin`+strip）：WASM 原始 **30.07MB**，压缩后主包+分包约 **4.98MB** + 122KB glue JS（npm `bevy-minigame-kit` 实测，2026）。
  - 0.15.3 游戏：WASM 33MB 原始 / 网络传输 8.3MB（火山引擎文章）。
  - 旧版本用 `default-features=false` + 按需 feature + `opt-level="z"` + `lto="fat"` + `codegen-units=1` + `strip` + `panic="abort"` + `wasm-opt -Oz`，可从 76MB 压到约 12MB（Zenn 实测）；但完整引擎特性下 raw 通常仍是 10–30MB 量级，gzip 约 3–8MB（不含游戏资产）。
  - Native release 通常几十 MB 量级（0.15-era 游戏优化后约 30–40MB），debug 构建可达 ~1GB。
- **对决策的影响**：
  - 对"Web 一等、`npx` 零安装、沙箱/边缘秒开"的目标，5MB gz 的 Bevy WASM 偏重（Sculta 0.8MB raw / Jolteon 0.48MB raw 是另一个量级）；并且 Bevy 独占事件循环，嵌入宿主页面/框架时较难（orbsh/wiki 的实测结论）。
  - 因此本规划的取舍更清晰：**v0 自研薄 wgpu 核心**，浏览器先只支持 WebGPU（体积小、能力全，能省掉 WebGL2 所需的 naga GLSL 翻译体积）；若未来要做完整游戏功能（物理/UI/动画/网络）且能接受 5–10MB gz，再基于 Bevy 做 feature 裁剪，或把 Bevy 作为可选后端。

### 1.5 wgpu 自身的编译体积（本机实测，2026-12-15）

- **方法**：wgpu 31.0.1 + rustc 1.91.1，Windows x64；最小探针只做：创建 instance/adapter/device、编译一个 compute WGSL、建 buffer/bind group/pipeline、dispatch、submit。不含 winit、图片编码、serde、资产加载。wasm 侧用 wasm-bindgen 0.2.130 + `wasm-opt -Oz`（132），profile 为 `opt-level="z"` + `lto="fat"` + `codegen-units=1` + `panic="abort"`（先不 strip 以保留 target_features，最后由 wasm-opt 去调试段）。探针在 `%TEMP%\wgpu_size_probe`。

| 目标 | 依赖配置 | 结果 |
|---|---|---:|
| native Windows x64 | release 默认（dx12 + vulkan + gles 等默认 feature） | **6.96 MB** |
| native Windows x64 | 同上 + fat LTO + strip | **6.26 MB** |
| wasm32 | 仅 WebGPU：`features=["std","webgpu","wgsl"]`（不带 wgpu-core/naga） | **67 KB raw / 29 KB gzip** + ~30KB JS glue |
| wasm32 | WebGL2：`features=["std","webgl","wgsl"]`（带 wgpu-core + naga 的 GLSL 路径） | **1.79 MB raw / 694 KB gzip** + ~68KB JS glue |

- **解读**：
  - 体积大头是 **naga（着色器编译器）+ wgpu-core/hal**。WebGPU-only 的 wasm 把 WGSL 校验/编译交给浏览器，wgpu 本身只是 JS 绑定，所以只有几十 KB；WebGL2 路径必须把 naga/wgpu-core 编进 wasm，体积约为其 25 倍。这与公开的"wgpu hello triangle wasm 约 1.5MB"（偏向 WebGL2 的旧数据）一致。
  - 对比 Bevy 0.17.3 wasm 18.9MB raw / 5.5MB gz：Bevy 的体积主要来自引擎功能与内置资源，不是 wgpu 本身。
  - 结论：v0 自研薄 wgpu 核心 + 浏览器 WebGPU-only，WASM 体积可以比 Bevy 小一个数量级以上；前面设的"WASM gzip < 2MB"门槛主要会花在我们自己的场景/协议/JSON/引擎代码上，而不是 wgpu。若将来加 WebGL2 回退，需要额外预算约 +0.7MB gzip（naga）以及 WebGL2 功能子集。
  - 以上仅是编译体积，不含引擎自身代码与内容资产；不同 rustc/wgpu 版本会有波动。

## 2. 从调研推出的设计原则

1. **窄范围切入**：先做"场景 → 帧"的确定性管线（PBR、相机、灯光、材质、glTF 导入、截图/序列帧），不做物理、UI、动画系统、网络、编辑器，直到 Agent 闭环被验证。
2. **场景是 JSON 数据，不是 Rust 代码**：Agent 改场景不需要 rustc，热加载即生效。上轮说的 RON 改为 **JSON 为规范格式**（LLM 对 JSON 最稳，schema 工具最全），可加 `$schema` 与注释版 jsonc 作为可选输入。
3. **语义优先、原始数据兜底**：默认 `snapshot` 返回按用途分组的紧凑摘要（相机、灯光、网格、材质、命名节点）；需要细节时用选择器查原始组件。单独提供底层 `query` 调试通道（对应 BRP 的定位）。
4. **一个协议，多种入口**：命令集用 JSON 定义，CLI、MCP、测试、编辑器共用同一套语义；用 CAS（revision）+ 原子批处理 + dry-run + undo，避免"改一半"。
5. **反馈必须结构化、可归因、可复跑**：
   - 错误：稳定错误码 + 文件:行:列 + hint；GPU 资源全部 label。
   - 观察：截图、图像 diff（bbox + 指标）、渲染统计（draw call/三角形数/显存估算/GPU 时间戳，不支持的项明确标 `unavailable`）。
   - 解释：`explain` 回答"这个实体为什么没被画出来"（可见性、frustum、材质/管线编译失败、绑定缺失）。
   - 复跑：显式帧号、固定步长、种子、adapter 指纹；像素比对用容差 + per-adapter 基线，不做跨 GPU 逐位一致的承诺。
6. **自描述**：从 Rust 类型生成 JSON Schema（`schemars` 或自建 registry），`describe`/`schema`/`manifest` 都是生成物，不能和实现漂移。文档要从源码/注册表出，而不是手写。
7. **渲染不追新**：WGSL 先用标准 WGSL 文件 + naga 校验和错误定位；shader 模块化/WESL 可后续再评估。先用"足够好的 PBR"，不碰路径追踪/DLSS。
8. **工具面收敛 + 渐进披露**（学 Sculta）：对 Agent（尤其 MCP）只暴露极少的高杠杆工具——`eval`（命令批/DSL 脚本）、`inspect`（查询 + 主题文档）、`tx`（checkpoint/rollback/undo）、`render/export`；长尾能力通过 `inspect(topic)` 按需取；`spec` 给一份可整体塞进上下文的速查。CLI 可以有很多子命令，但都只是同一命令层的薄包装。
9. **事务与严格模式**（学 Sculta）：每次求值前 O(1) 快照（CoW/Arc），任何失败或不变量违背整体回滚；`--strict` 下不写出半成品；观察默认 delta-first（只回变化 + 摘要）。
10. **Web/WASM 是一等公民**：核心 Rust crate 不依赖文件系统/线程/系统时钟/OS API；资产读取走抽象层（native=文件，web=fetch/内嵌）；同一协议、同一场景格式、同一语义；浏览器后端用 wgpu 的 WebGPU，初始化失败时给明确错误码（WebGL2/CPU 后备放到 M5 再按数据决定）；WASM 体积进验收指标（目标 gzip < 2MB）。
11. **可选 DSL + GBNF**（学 Sculta/Jolteon）：JSON 仍是规范数据格式；在此之上提供一层小的声明式管道 DSL（更省 token、更符合模型书写习惯），由命令层自动导出 GBNF 语法供约束解码。DSL 只是语法糖，绝不引入第二套语义。

## 3. 架构 v0

```text
crates/
  ecore      math, ids, time, deterministic rng, ordered containers
             （核心无 OS 依赖：不碰 fs/线程/wall-clock）
  escene     scene schema (JSON), components, validate, migrations,
             command batch -> revision (CAS), schema generation,
             checkpoints (Arc CoW 快照)
  erender    wgpu device/queue, offscreen targets, render graph (passes as data),
             PBR-lite pipeline, resources with labels, stats, capability manifest
  eheadless  fixed-step runner, frame capture, image diff, golden tests
  eproto     command definitions, JSON (later JSON-RPC 2.0 + rpc.discover),
             error codes, semantic snapshot, delta observation, `spec`
  ecli       `engine validate|inspect|query|apply|run|render|diff|explain|describe|spec|manifest`
  emcp       MCP wrapper: 仅 4 个工具 (eval / inspect / tx / render)   [later]
  ewasm      wasm-bindgen JS API: load / createSession / eval / inspect / tx / render / export
  ewin       optional window front-end    [later]
```

- 依赖方向：`ecore` ← `escene` ← `erender` ← `eheadless` / `eproto` ← `ecli`。`win` 不进入核心。
- wgpu 版本：启动时锁定（最新 31.0.1；Bevy 0.20 在 30）。升级只在里程碑节点进行，且改动限制在 `erender`。
- **wasm 构建**：`wasm32-unknown-unknown` + `wasm-bindgen`（`webgpu` 特性；`wasm-bindgen-futures`、`web-sys`、`web-time`）。核心不要求线程/共享内存；初始化全异步；渲染只使用 WebGPU 基线能力（不依赖 mesh shader / ray tracing / 可选扩展；timestamp 等按 feature 探测并如实标 `unavailable`）；默认请求保守 limits，最大兼容。构建用 `opt-level="z"` + LTO + strip，CI 检查 gzip 体积（目标 < 2MB）。`wgpu` 只出现在 `erender`，浏览器差异不外泄。
- **浏览器端的运行形态**：`ewasm` 暴露一个 JS 对象（类似 `engine.createSession()`），可驱动同一个场景/命令/渲染循环；Agent 在浏览器里通过页面 JS API 或（可选）WebSocket 桥；真正的无头 Agent 循环仍由 Native CLI/MCP 承担（Node/Edge 默认没有 WebGPU）。WASM 里不阻塞等待 GPU：所有 `map_async`/adapter 请求走 async/Promise。
- 数据模型：实体（稳定字符串 ID/路径）+ 有类型组件；初始不上 ECS 调度器，使用有序实体表（或 `hecs` 作为实现细节）；遍历/序列化顺序确定。
- 场景文件：`scene.json` + `$schema` + `version`；资产用内容哈希；编辑通过命令批处理落盘并递增 revision。
- 命令示例（示意）：

```json
{
  "revision": 7,
  "dry_run": true,
  "ops": [
    {"op": "spawn", "id": "key_light", "type": "directional_light",
     "props": {"color": [1.0, 0.95, 0.9], "intensity": 3.0, "rotation": [-45, 30, 0]}},
    {"op": "set", "target": "hero_cube.material", "props": {"base_color": [0.9, 0.1, 0.1, 1.0]}}
  ]
}
```

- 统一返回（示意）：

```json
{"ok": true, "revision": 8, "changed": ["key_light", "hero_cube.material"],
 "warnings": [], "next": "engine render scene.json --at 60 --out shot.png"}
```

- 错误（示意）：

```json
{"ok": false, "error": {"code": "E021", "message": "material texture not found",
 "path": "scene.json:18:9", "hint": "did you mean assets/wood.png?"}}
```

- `manifest`：引擎版本、wgpu/naga 版本、adapter 指纹与 limits/features、支持的格式、场景 schema 版本、工具列表、限制（最大纹理/实体数）。Agent 先读它再干活。

## 4. 里程碑（每个都有可执行验收）

- **M0 无头垂直切片（约 1 周）**
  - 无窗口初始化 adapter/device；离屏渲染一个带深度的场景（一个立方体 + 一个球，简单光照）到 PNG。
  - `engine run --frames N --out` 可重复；同一构建/同一 adapter 两次像素一致（带容差）；记录 adapter 指纹。
  - **同时交付浏览器最小页**：`ewasm` 加载同一场景，经 WebGPU 渲染进 `<canvas>`；页面和 CLI 输出同一个 PNG（容差内）；CI 构建 `wasm32-unknown-unknown` 并检查 gzip 体积。
  - 验收：CI 里的 golden 测试；无 GPU 机器给出清晰错误；Chrome/Edge 最新版打开示例页可见；WASM 目标从第一天就能跑（不是 M4 才补）。
- **M1 场景数据与自描述（约 1–2 周）**
  - JSON 场景 schema（相机/灯光/网格/材质/变换/渲染设置），稳定 ID，`validate` 带行号与错误码。
  - `describe`/`schema` 自动生成；`snapshot`（语义摘要）、`inspect`、`query`（过滤 + 投影 + 分页）；`spec` 输出可放进上下文的速查（目标 < 600 tokens）。
  - 基础图元 + glTF 静态网格导入；材质支持 PBR 金属度/粗糙度与贴图。
  - 验收：手写/Agent 生成场景文件即可出图，全程无编译。
- **M2 命令协议（约 1 周）**
  - `apply`（eval）原子批处理、revision CAS、`dry_run`、CoW checkpoint/rollback/undo、delta 观察（只回变化 + 摘要）、`--strict`；`--json` 全量输出；稳定错误码表。
  - 不变量：ID 唯一、引用可解析、数值有限、材质/shader 可编译，失败即回滚、不写出半成品（exit code 约定）。
  - 验收：一个批处理里故意放一条坏命令 → 整体回滚且返回定位信息；同一批命令 native 与 WASM 得到相同场景 hash。
- **M3 观察与验证（约 1–2 周）**
  - `render --at <frame>`、序列帧；`diff` 输出 bbox/百分比/叠加图；`explain` 未绘制原因；渲染统计 + `--strict` 渲染校验（非空画面、无 NaN、过曝/全黑比例、相机与可见实体数，返回紧凑遥测）。
  - Scene/shader watch 热重载（失败保留上一个可用版本）；WGSL 错误定位到文件:行。
  - 验收：改材质/灯光后 1 秒级看到新截图；错误 shader 不会让引擎崩。
- **M4 Agent 接口与评测（约 1 周）**
  - `engine mcp`（stdio）**只暴露 4 个工具**：`eval / inspect / tx / render`（长尾文档走 `inspect(topic)`）；`AGENTS.md` + `SKILL.md` + `llms.txt` + 示例；`evals/` 任务集与自动评分。
  - 验收：任务成功率、轮次数、墙钟时间、token 消耗形成基线；与 Bevy + BRP + bevy_fairy 跑同一组任务做对照。
- **M5+ 按需求扩展**：声明式管道 DSL + GBNF 约束解码（语法糖，复用同一命令层）；WebGL2 或在 WASM 内的 CPU 后备渲染器（按浏览器/CI 数据决定）；Node/Edge 侧 `npx` 零安装的 WASM+MCP 包；动画/相机路径、后处理、2D/文字、物理、UI、glTF 动画、编辑器前端、Live 模式（本地 socket 长驻实例）。

**暂不做（Non-goals v0）**：通用 ECS 调度器、编辑器、物理/导航、联网/多人、音频、UI 框架、完整 PBR/路径追踪/DLSS、WASM/Web 目标（除非范围拍板）。

## 5. 评测：怎么证明"更适合 AI 用"

- 任务示例（隐藏校验只看渲染结果 + 场景文件，不看过程）：
  1. 给定一个场景，加入一盏灯并让画面整体变暖，渲染第 60 帧。
  2. 把红色方块改成金属材质，保持其他物体不变。
  3. 相机绕物体旋转 90°，输出指定帧。
  4. 解释"为什么某个物体没有出现在画面里"。
  5. 坏场景修复：定位重复 ID / 缺贴图 / 类型错误。
- 指标：一次通过率、平均工具调用轮数、人工介入次数、端到端时间（含冷启动）、token 数、错误恢复率；另加：native 与 WASM 场景 hash 一致性、WASM gzip 体积、浏览器首个可交互帧时间。
- 对照基线：Bevy + bevy_remote + bevy_fairy（如果它能覆盖该任务）。
- 参考量级（Sculta/Jolteon 自报，用于校准目标，不是我们已达成的事实）：MCP 工具面 4 个、schema ~723–900 tokens、`spec` ~485 tokens、delta 观察 ~100–166 tokens、100 场景中位 1 个 MCP 回合、strict 渲染遥测 ~95 tokens。
- 判定标准（建议）：M4 时 20 个任务一次通过率 ≥ 70%，平均 ≤ 8 轮工具调用，单次"改场景 → 新截图"≤ 1 秒（热态），且显著快于/少轮于基线；Web 端在 Chrome/Edge 最新版任务通过率 ≥ 70%。达不到就说明差异化不成立，需要回头调整范围或直接基于 Bevy。

## 6. 风险与对策

| 风险 | 对策 |
|---|---|
| 范围膨胀成"再造一个 Bevy" | Non-goals 写进 README；每个里程碑先有评测再接功能 |
| wgpu API 迭代快 | 精确锁定版本；只在 `erender` 内使用 wgpu；里程碑节点统一升级 |
| 跨 GPU 像素差异 | 容差比较 + 按 adapter 存基线；模拟层确定性优先；不承诺逐位一致 |
| Rust 编译慢影响开发 | 小 crate、少依赖、少泛型；场景/shader 不经过编译器；只对引擎本体编译 |
| Agent 不知道新 API | 自描述（manifest/schema/describe）+ 示例 + AGENTS.md + 评测驱动 |
| 与 Bevy 生态正面竞争 | 主打迭代闭环（无编译、无窗口、语义化、原子命令）；若要做完整游戏功能，转为 Bevy 上的 Agent 层 |
| 渲染质量追不上 Bevy | 不追；v0 目标"够用的 PBR + 稳定可复跑" |
| WebGPU 在部分浏览器/CI 不可用 | 明确错误码 + manifest 暴露能力；核心只用 WebGPU 基线特性；WebGL2/CPU 后备列为 M5 按数据决定 |
| WASM 体积/冷启动膨胀 | 核心不带 Bevy 等重依赖；`opt-level=z`+LTO+strip；CI 体积门槛与冷启动基准；场景/shader 编辑不进编译器 |
| Node/Edge 没有 `navigator.gpu`，Agent 无法用 WASM 出图 | 无头 Agent 主路径是 Native CLI/MCP；WASM 渲染前提是浏览器/Deno 等有 WebGPU 的运行时；M5 评估 CPU 后备 |
| native 与 web 像素不一致 | 不承诺像素逐位一致；结构化场景/语义输出用 hash 断言；图像按 adapter 存容差基线 |
| 学习 Sculta 时的许可证风险 | Sculta 为 GPL-3.0-or-later：只学设计模式、不拷贝代码；依赖做许可证审计（MIT/Apache 优先，Jolteon 是 MIT） |

## 7. 需要拍板的问题

已定：Web/WASM 必须支持（渲染走浏览器 WebGPU；Native 为无头主路径）。

1. 这个引擎最终服务于什么：Agent 生成游戏场景 / 分镜与展示渲染 / 资产预览 / 其他？决定 M1 的材质与相机优先级。
2. 浏览器最低支持范围：只支持 WebGPU（Chrome/Edge/Safari 26+/Firefox 认最新版，推荐 v0 这样定）还是必须 WebGL2 / 无 GPU 后备？
3. 是否接受"先不做物理/UI/动画"的窄范围 v0？要不要先做 1 天 Bevy + BRP + bevy_fairy 对照 spike？
4. 是否要 Sculta 式的声明式管道 DSL 作为一等写法（还是 JSON 优先、DSL 放到 M5）？

## 参考链接

- Bevy 仓库与发布：https://github.com/bevyengine/bevy ；https://github.com/bevyengine/bevy/releases/tag/v0.20.1 ；https://bevy.org/news/bevy-0-20/
- Bevy 0.20 的 wgpu 版本（Cargo.toml）：https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_render/Cargo.toml
- Ambient：https://github.com/AmbientRun/Ambient
- Fyrox FAQ（OpenGL）：https://fyrox-book.github.io/introduction/faq.html ；wgpu PR：https://github.com/FyroxEngine/Fyrox/pull/927
- wgpu：https://github.com/gfx-rs/wgpu ；https://crates.io/crates/wgpu
- bevy_fairy：https://github.com/dark-incorporated/bevy_fairy
- bevy_brp：https://github.com/natepiano/bevy_brp
- BRP 作为 Agent 接口的批评：https://github.com/intendednull/buiy/blob/main/docs/prior-art/llm-agent-interface/bevy-mcp-bridges.md
- Sculta（原 Forma）：https://github.com/wrong-nebula/sculta ；架构：https://github.com/wrong-nebula/sculta/blob/main/docs/explanation/architecture.md
- Jolteon（同作者 headless 渲染器）：https://github.com/wrong-nebula/jolteon
