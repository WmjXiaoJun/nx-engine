# NX Studio v2 — 可操作的四区 Web 控制台（mock + 真实引擎）

> `engine/apps/studio/` 是 `DESIGN_V3.md` §4「Studio（唯一的"编辑器"，极薄壳）」的纯静态前端 +
> 两个可互换的 v2 后端：随包的 **Node mock server（`server.mjs`，零依赖、内存态）** 与
> **真实 Rust 引擎后端 `nx-studio-server`（`engine/crates/nx_studio_server`，studio-backend 并行交付）**。
>
> v2 在 P1 的「提示 → 计划 / `apply` tool_call → 审核 → 接受/拒绝/撤销」闭环上增加：
> **Scene 面板直接编辑实体 / 材质 / 渲染设置**（标准 ops → `POST /api/apply`）、
> **revision + generation 双 CAS**、**redo**、**检查点创建 / 恢复**、**模型目录 / 运行时切换**、
> **用量（usage）统计**、**历史与最近变更明细（含像素差异）**，并去掉 P1 的硬编码 MOCK / 「未接入」等假文案
> （mock 状态一律由服务端字段驱动，仅在确实为 mock provider / mock server 时标注）。
>
> **P2-1 配套 UI（2026-12-17 第二轮）**：状态区新增 `PERSISTENCE / 持久化` 块（读取 `state.persistence`：自动保存 开/关、
> 状态文件、最近保存时间、note；`resumed_on_start=true` 时顶部横幅 + 状态区 + 控制台一次性通知，字段缺失优雅降级为
> 「不可用 / 旧后端」）；页脚新增「在线 Demos ↗」「GitHub ↗」外链（新窗口、`rel="noopener"`）；Node mock 补同名
> `persistence`。P2-1 后端落地后已用真实 server 复核：`state.persistence` 在状态区正常显示；同 `--state-file` 重启后
> `resumed_on_start=true` → 顶部横幅 + 状态区通知 + 控制台系统行（generation 归 0、undo/redo 清空、revision/场景保留；§7.7）。
> 此外用 mock + 响应拦截覆盖 resumed / 缺失 / 关闭 / 移动端。见 §3、§5.3。
>
> **P2-1 运行时预览 UI（2026-12-17 第三轮）**：`GET /api/runtime` 可用时，Viewport 的**播放 / 暂停 / 单步 / 重置**切换为
> **烘焙帧预览**（首次或场景变更后先 `POST /api/runtime/preview`，按 fps 逐帧播放 / loop，显示
> `frame k / N · t s · fps · loop` 与 `RUNTIME PREVIEW（烘焙帧）`）；`available=false`（无 runtime/motion、旧后端、
> Node mock）时保留原 before/after 静态播放。Scene 面板新增实体 **Motion**（spin ×3 + orbit 开关/center/speed）与设置
> **Runtime**（fps 1..12、duration_s 1..4、loop、启用/移除），均以整体对象 `set entities.<id>.motion` / `set runtime`
> （或 `null`）提交。Node mock 提供 `/api/runtime`（available:false 形状）与 `/api/runtime/preview`（422 `E_NO_RUNTIME`），
> 并支持 motion/runtime 的 set（但无帧渲染器，不烘焙）。详见 §3.1、§3.2、§5、§7.6。
>
> **P2-2 表现层编辑（2026-12-18）**：Scene 面板「添加」新增 **`+ 圆柱 / + 圆锥 / + 圆环 / + 胶囊`**（原 6 个保留），
> `mesh.primitive` 下拉扩为 cube/sphere/plane/**cylinder/cone/torus/capsule**；新 primitive 走标准 `spawn`，按场景优先选材质
> （pattern-gallery 命中 stripes_coral / grid_teal / dots_violet，否则首个材质），复制/删除照旧。材质 tab 新增
> **PATTERN / UNLIT**：启用/移除 pattern、kind（checker/stripes/grid/dots）、color_a/color_b RGBA、scale 2..64、unlit 开关；
> 基础材质字段仍 `set_material`，pattern 以 **整体** `set materials.<id>.pattern`（对象 / `null`）提交、unlit 以
> `set materials.<id>.unlit`（bool）提交；**新建材质**表单也带 pattern kind/colors/scale + unlit（整块进 `set materials` 映射）；
> 输入任一 pattern 字段自动勾选启用。Node mock 同步支持新 primitive、pattern/unlit 整体与子路径/null、`set_material` 可选字段、
> E008 校验回滚。真实后端验证见 §7.8。
>
> **P2-2 属性动画（2026-12-19，RFC-0008）**：实体面板新增 **ANIMATION** 区块（`#animator-clip` 下拉：
> None 或 `clip · duration · track count`，`#animator-speed` 0.01–20，`#animator-loop`）；应用时整体
> `set entities.<id>.animator = {clip,speed,loop}`，None → `null`。Runtime bar 新增 **帧滑块**
> `#runtime-scrub`（0..N-1，0-based 的 `frame k / N · t` 标签）：拖动暂停播放；已有帧时直接显示；
> dirty/未烘焙时只在 `change` 提交时烘焙一次并停在所选帧。diff 摘要支持 `animations_changed`；设置页
> 的 Runtime 说明新增 animator 实体数与动画片段数。Node mock 同步 E012 校验、animations/animator set、
> 严格类型错误、diff 与 animator-only runtime 支持。**真实后端 + animation-showcase 浏览器 E2E
> 13/13**（`crates/nx_studio_server/scripts/browser-animation-e2e.mjs`）；旧 v2 E2E 58/58；mock smoke 199/199。
>
> **P2-2 模型资产（2026-12-19，RFC-0009）**：实体面板新增 **MODEL · glTF / GLB** 区块
> （`#entity-model-section`）：`#model-path` 文本框、`#model-material`（glTF 内置材质 / scene material 覆盖）、
> `#model-cast-shadow` 复选框。有 path 时整体 `set entities.<id>.model = {path,material?,cast_shadow}`，
> 空 path → `null`；`entityType` 把 model-only 实体当 mesh 类型、标签 `model`。E013 路径错误会显示在
> `#scene-error` 并回滚。Node mock 同步 E013/E004 校验、whole/null/子路径 set 与 default 物化；
> 真实后端 + digital-twin-showcase 的 **browser-model-e2e 18/18**（`crates/nx_studio_server/scripts/browser-model-e2e.mjs`）；
> mock smoke **234/234**。
>
> **P2-2 scene-material 图片贴图（2026-12-20，RFC-0011）**：材质编辑器新增 **IMAGE TEXTURES · PBR** 区块
> （`#material-textures-section`）：`#material-base-color-texture`、`#material-metallic-roughness-texture`、
> `#material-normal-texture`、`#material-occlusion-texture`、`#material-emissive-texture` 五个文本输入；
> 已设值预填、空 → `set materials.<id>.<field> = null`、非空 → `set ... = "assets/..."`。材质列表显示
> `tex:base` / `tex:emissive` / `tex:normal` 标签。`pattern` + `base_color_texture` 冲突由服务端 E008 回滚并显示；
> 贴图文件缺失为渲染 preflight 错误。真实后端 + digital-twin-showcase 的 **browser-material-texture-e2e
> 23/23**（`crates/nx_studio_server/scripts/browser-material-texture-e2e.mjs`）；mock smoke **271/271**。
>
> **P2-2 遥测绑定（2026-12-20，RFC-0012）**：Settings 的 **RUNTIME PREVIEW** 说明新增只读计数
> 「遥测通道：N 个；材质绑定：M 条」（`telemetry` / `bindings` 通过 JSON / LLM 的 `set` 编辑；本增量没有
> 专用 telemetry 编辑表单）。runtime bar 自动识别 `telemetry`/`bindings` 并允许 Play / 单步 / scrub；
> 烘焙帧逐帧应用遥测→材质绑定（`material.base_color|emissive|metallic|roughness`），静态 Before/After 不变。
> 真实后端 + digital-twin-showcase 的 **browser-telemetry-e2e 9/9**
> （`crates/nx_studio_server/scripts/browser-telemetry-e2e.mjs`）；mock smoke **332/332**。
>
> 本轮已用真实 `nx-studio-server` 做集成走查：**studio-backend 自带的 v2 browser E2E（58 条断言）对
> 「本前端 + 真实后端」全部通过**；另外对 Scene 直接编辑（含 800×450 分辨率修改后的真实重渲染、CAS 冲突）
> 做了 23 条断言的一次性浏览器走查，全部通过（见 §7.3）。
>
> 界面为固定四区深色布局（1440×900 桌面 2×2；≤1180px 单列；≤760px 移动端），Viewport 区内嵌
> 「Scene 场景操作」面板。走查截图 / 一次性脚本按收尾要求**不随包交付**；运行后即可复现（§7）。
> **仅修改 `engine/apps/studio/` 目录内文件**（本应用 6 个文件见 §4）；`nx_studio_server` 与 `engine/out/**`
> 归 studio-backend 维护，本应用不写。

---

## 1. 定位与边界

Studio 是**查看器 + 审批台 + 轻量直接编辑器**。v2 验证：

- 四区固定信息流 + Scene 面板：**提示 → 计划 / `apply` tool_call → 待审核 diff + 画面 → 接受 / 拒绝**；
  或 **直接改场景 → ops → apply → 重渲染 → 看效果**；
- 事务语义与可视化：revision + generation 双 CAS、原子批、校验失败回滚、undo / redo、检查点 restore
  （revision 前进不倒退、generation 单调递增）；
- 模型可观测性：模型目录（ready / not_configured / interface_only + 原因）、运行时切换（仅 ready）、
  会话 usage 计数；
- 渲染资产缺失 / 服务离线的明确降级；真实后端与 Node mock 共用同一套前端与 v2 契约；
- 深色、紧凑、可读的视觉基线，移动端无横向溢出。

明确**不做**（与 `DESIGN_V3.md` §4 一致）：停靠/多窗口/主题/快捷键体系、插件面板、时间线/材质图/蓝图、
多用户协同、文件级文本编辑器、真实流式传输（仍是客户端分步回放）、会话/待审核草稿持久化。
本地推理模型（local ×2）在两端都只是 `interface_only` 占位。

> **服务端权威**：场景、revision、generation、日志、undo/redo 栈、检查点、模型选择、usage 都以服务端为准；
> 浏览器只持有当前对话展示、待审核草稿 `pending`、表单草稿与视口模式，刷新后这些 UI 态重置，
> 服务端状态不受影响。失败/冲突时前端**重新拉取** state / scene 后重建界面，不自行「修正」revision。

---

## 2. 快速开始

环境：**Node ≥ 18**（实测 `v24.15.0`）、Chrome/Edge；前端零 npm 依赖、零构建。真实后端是已编译的 Rust 二进制
（`engine/target/debug/nx-studio-server.exe`，需要本机 GPU/`nx_bevy_render` 才可渲染）。

### 2.1 Node mock server（默认，立即能跑）

```powershell
cd engine/apps/studio
node server.mjs
#   URL      http://127.0.0.1:4173
#   Mode     mock（本地演示数据；未连接真实引擎 / LLM / 渲染）
#   ...
```

- 打开 `http://127.0.0.1:4173/`；改端口：`$env:PORT='4175'; node server.mjs`（`HOST` 可覆盖，默认 `127.0.0.1`）。
- **端口备注**：本机 4173 被无关的本地服务（openmotion）占用；本轮验证用 `4175`（mock）、`4186`（真实后端隔离实例）。
  应用默认端口仍为 4173；被占用时启动失败并退出 1，日志会建议换 `PORT`。**不要停止 4173 的无关进程。**
- 重置 mock：重启进程（状态只在内存）；停止：`Ctrl+C`（SIGINT/SIGTERM 优雅关闭）。
- 仅需命令行验证：`node smoke-test.mjs`（§7.1）。

### 2.2 真实引擎后端（v2，推荐看「真实效果」时使用）

`nx-studio-server` 已实现本前端依赖的全部 v2 端点（详见 `engine/crates/nx_studio_server/README.md`），
它**直接服务 `engine/apps/studio` 的静态文件**，不需要另起前端服务器：

```powershell
cd engine
.\target\debug\nx-studio-server.exe --port 4180
# 默认 --scene examples/nx/minimal_scene.json，--static-dir apps/studio，--out-dir out/studio
# 打开 http://127.0.0.1:4180/  （界面加载 apps/studio/index.html + style.css + app.js）
```

**运行时预览 demo（`demos/scenes/orbit-showcase.json`：fps 8 / duration 2 s / 16 帧；相机 orbit+spin、cube spin、
sphere/ice/lantern orbit）**：

```powershell
cd engine
.\target\debug\nx-studio-server.exe --port 4187 --fresh `
  --state-file out\studio\verify\web-runtime-state.json `
  --scene demos\scenes\orbit-showcase.json
# 打开 http://127.0.0.1:4187/  → 点「播放」；首次会 POST /api/runtime/preview 烘焙 16 帧（Bevy 渲染，需等数秒到数十秒）
```

> Node mock 没有帧渲染器：它不对 orbit-showcase 提供运行时预览（默认场景 `available:false`；即使场景里 set 了
> runtime/motion，mock 仍 `available:false`，preview 永远 422 `E_NO_RUNTIME`）。真实预览请用上面的真实后端。

**表现层 demo（`demos/scenes/pattern-gallery.json`：12 实体 / 7 材质 / 960×540；checker 地面、stripes torus+cylinder、
dots capsule、grid cone、unlit 霓虹 cube、chrome orb）**：

```powershell
cd engine
.\target\debug\nx-studio-server.exe --port 4189 --fresh `
  --state-file out\studio\verify\web-p22-state.json `
  --out-dir out\studio\verify\web-p22-out `
  --scene demos\scenes\pattern-gallery.json
# 打开 http://127.0.0.1:4189/  → 材质 tab 点 checker_floor/dots_violet/neon_sign 改 pattern/unlit；
# 实体 tab 用 + 圆柱/+ 圆锥/+ 圆环/+ 胶囊 或 mesh.primitive 下拉切换 → 应用更改 → After 重渲染
```

`pattern-gallery.json` 需要含 P2-2 schema 的真实后端二进制（≥ 2026-12-18 重建）；Node mock 默认场景没有 pattern 材质，
可在材质 tab 给 steel/ground 手动启用 pattern 或新建材质验证 UI（mock 不重渲染）。

- CLI：`--port` / `PORT`、`--scene`、`--static-dir`、`--out-dir`、`--model`；`DEEPSEEK_API_KEY` 非空 → live 模式
  （默认 deepseek/deepseek-flash），否则 mock provider（默认）。详见其 README §2。
- show 真实渲染：apply / undo / redo / restore 都会重渲染 `before.png` / `after.png` / `diff.png`（含分辨率修改；
  apply 响应带 `image_diff` 像素指标）；前端用 `media` 缺省 → `files` 路径（`files/before.png` 等）+ 递增 `nonce` 强制重载。
- 隔离验证（本轮做法）：真实后端可另起实例，不碰 studio-backend 的 4180 与其 `out/studio`：
  ```powershell
  cd engine
  .\target\debug\nx-studio-server.exe --port 4186 --out-dir apps\studio\.tmp-real-out
  ```
  `--out-dir` 相对 cwd 解析（从 engine 启动即写 `apps\studio\.tmp-real-out`；验证后删除临时目录）。
- 浏览器 E2E（studio-backend 随 crate 提供，需要**全新**的 mock-mode 实例、每次重启）：
  ```powershell
  cd engine
  # 终端 A（fresh）
  .\target\debug\nx-studio-server.exe --port 4180
  # 终端 B
  $env:E2E_OUT_DIR = 'engine\apps\studio\.tmp-e2e'   # 可选：输出目录（默认 out/studio/verify）
  node crates\nx_studio_server\scripts\browser-e2e.mjs http://127.0.0.1:4180
  ```

### 2.3 环境 / 端口

- 本机 4173 是无关 openmotion 服务（未触碰）；mock 验证改用 4175，真实后端验证用 4186 独立实例（另：studio-backend
  自己的 4180 在运行，未停止、未干扰）。验证后 4175 / 4186 / CDP 9223 / 9224 / 9333 均无残留监听。
- 真实后端 v2 的 `state.server.contract` 仍可能写作 `studio-v0`（studio-backend 保留的兼容字段）；前端不依赖
  `contract` 值，只按端点是否存在降级（§5.11）。

---

## 3. 界面与交互（四区 + Scene 面板）

固定四区（桌面 2×2：左上 Viewport、左下 提示/控制台、右上 变更审核 Review & History、右下 状态 Status；
窄屏按此顺序单列）。顶栏：品牌 + `v2`、当前场景标题/文件名、动态模型徽标（如 `MOCK` / `LIVE`）、连接状态、刷新。

- **页脚外链（`.site-footer`，桌面固定在页面底部；≤1180 跟随页面）**：`在线 Demos ↗` → `https://wmjxiaojun.github.io/nx-engine/`
  （`#link-demos`）、`GitHub ↗` → `https://github.com/WmjXiaoJun/nx-engine`（`#link-github`）；均 `target="_blank"` +
  `rel="noopener"`，带 `title` 提示新窗口，样式为低调胶囊链接、不抢主操作。
- **恢复横幅（`#resume-banner`，位于顶栏之下，仅 `state.persistence.resumed_on_start === true` 时显示）**：
  「已从上次会话恢复：场景/检查点/用量保留；撤销/重做栈与 generation 已重置。」；可点 `×`（`#resume-banner-dismiss`）关闭，
  仅隐藏横幅（状态区仍保留通知）。同一页面会话只在控制台追加**一次**系统行（`persistence.resumed` 标签），重复刷新不重复提示；
  `#app[data-resumed]` 同步 true/false。**generation 以本次服务端返回值为准（已重置），界面不沿用旧值推断**。

### 3.1 01 Viewport / 视口 / 运行

- `before` / `after` / `diff` 分段切换（`#viewport-image`，URL 来自 `/api/state.files`；`/files/*` 同源白名单）。
  叠层显示当前模式、渲染来源（真实后端为 `files/before.png` 等；mock 为 `out/demo/...` 或 `out/...` 回退/占位 SVG）；
  底部场景事实：实体数 / 材质数 / 宽x高 / 主光 / 主角。
- 顶部 chip：`模型: mock|…`、`rev N`、`渲染: demo|files|…`；`#viewport-model-chip` 随当前模型变化。
- **运行时预览（`GET /api/runtime` → `available=true` 时）**：
  - 加载/场景变化后前端随 `/api/scene` 一起 GET `/api/runtime`；`available` 时显示 `#runtime-bar`
    （`RUNTIME PREVIEW（烘焙帧）`、`frame k / N · t s · fps · loop`、状态消息）与 `#runtime-step-btn`（单步）；
  - **播放/暂停（`#play-btn`）**：未烘焙或 `dirty`/无帧 → 先 `POST /api/runtime/preview {}`（`state.busy='runtime'`：
    按钮禁用、`#play-label`=「渲染中…」、bar「渲染运行预览…」、场景锁提示），成功后预加载全部帧并按 `runtime.fps`
    逐帧播放（`loop` 循环；`loop=false` 到最后一帧停止）；已有可用帧且暂停中 → 直接继续；最后一帧为 `loop=false` 时再点
    播放从 frame 0 重新开始；播放中再点 → 暂停（停在当前帧）；
  - **单步（`#runtime-step-btn`）**：运行时可用时显示；播放中按下先暂停；无可用帧 / `dirty` 时先 POST 烘焙再显示
    frame 0（暂停），有可用帧时前进一帧（`loop` 回绕；`loop=false` 最后一帧保持）；`available=false` 时隐藏；
  - **重置（`#reset-view-btn`）**：停播；有可用预览 → 回到 frame 0 并保持 runtime 视图；否则回到 Before 静态视图；
  - runtime 帧经 `/files/preview/frame-NNN.png`（URL 来自 `runtime.frames`，仅接受同源 `/…` 路径）加载，前端加 `?v=nonce`
    防缓存；切换 Before/After/Diff 或缩略图会退出 runtime 视图并停播；`#viewport-mode-text` 显示 `RUNTIME`、
    `#viewport-source-label` 显示 `files/preview/frame-NNN.png`，overlay 显示 `RUNTIME PREVIEW · 烘焙帧 k/N`；
  - **场景变更（apply/undo/redo/restore）→ 旧预览失效**：`refreshSceneQuiet` 随后 GET `/api/runtime` → `dirty`/无帧时
    停止播放、退出 runtime 视图、恢复静态图；bar 显示「预览已失效（场景已变更）— 播放 / 单步会重新烘焙」
    （从未烘焙过则为「尚未烘焙 — 点击播放或单步生成」）；再点播放/单步会重新 POST preview；
  - **错误**：preview 422 `E_NO_RUNTIME` / 500 `E_RUNTIME_RENDER` → 捕获，不崩；`#runtime-msg` 显示错误 + code，
    状态区「最近错误」与系统行也显示；恢复 busy、保持静态视图；帧预加载/加载失败 `E_FRAME_LOAD` → bar + 状态区提示，
    下一次播放/单步强制重新 POST preview（`runtimeNeedRebake`）；场景在烘焙期间变化（`scene_revision`/`scene_generation`
    与请求前不一致）→ 丢弃结果并提示 `E_RUNTIME_STALE`；`runtimeTick`/响应均有 token 竞态保护；
  - runtime 预览不修改场景 / revision / generation / undo（只读帧）；预览帧不持久化，重启/场景改动后需重新烘焙。
- **静态 before/after 播放回退（`available=false` 或 `/api/runtime` 缺失 / 旧后端 / Node mock）**：`#play-btn` 保持原
  `state.playing` 占位切换（「播放演示：before / after 静态图对」/「播放演示中 · 静态图对」），`单步` 隐藏、runtime bar 隐藏、
  重置回 Before；文案不写「未连接运行时 / 演示占位」；按 `prefers-reduced-motion` 降级。
- 每次 apply / undo / redo / restore / 刷新后前端递增 `mediaNonce` 重新加载图片 URL（`?v=…`），
  真实后端重渲染的产物即时可见；mock 则仍是 `nx_demo` 演示对（§3.2 注）。
- 加载失败/离线显示明确占位；点击审核区缩略图会切到对应画面并滚回 Viewport。

### 3.2 Scene 面板（Viewport 右侧，`#scene-panel`/`#scene-body`）

Tabs：**实体 / 材质 / 设置**（`#scene-panel [role=tab]`）。面板数据来自 `GET /api/scene`（完整场景 JSON）；
mock 与真实后端都提供。`/api/scene` 缺失（P1 后端）时面板显示「当前后端未提供 /api/scene（v2 契约）」+ 提示，直接编辑禁用但其余功能可用。

**实体（entities）**
- 工具栏：搜索（name / id / tags，`#entity-search`，即时过滤）+ 类型筛选（全部 / mesh / light / camera）；列表展示类型徽标、
  名称、id、tags（`hero` 高亮）。
- 添加（10 种，spawn 标准 op）：原 6 种 `+ 立方体` / `+ 球` / `+ 平面` / `+ 方向光` / `+ 点光` / `+ 相机` + **P2-2 新增
  `+ 圆柱` / `+ 圆锥` / `+ 圆环` / `+ 胶囊`**（`data-add-kind=cylinder|cone|torus|capsule`，按钮文案与旧 6 个同样在 `.add-grid`）。
  自动生成合法唯一 id（`cube`、`sphere`、`plane`、`cylinder`、`cone`、`torus`、`capsule`、`directional_light`、`point_light`、`camera_1`…）、
  默认 transform/组件（圆柱/圆锥/胶囊 cast_shadow=true；圆环默认位于 XZ 平面）；mesh 自动引用优先材质
  （cube→red_metal；sphere→steel；plane→ground；cylinder→stripes_coral→chrome→steel；cone→grid_teal→stripes_coral→steel；
  torus→stripes_coral→dots_violet→red_metal；capsule→dots_violet→chrome→steel；都没有则首个材质，材质表为空则先 `set materials`
  建 `default_material`）；
  新增相机会同时 `set settings.active_camera` 指向它。
- 选中实体 → 编辑器（非受控输入，输入时只标记脏并启用按钮，不重建表单）：
  - 名称（`rename`）；transform 平移/旋转/缩放 3×3（`set_transform`，只带有变化的向量）；
  - 灯光：颜色 rgb + 强度（`set_light`，只带变化字段）；
  - mesh：primitive 下拉 7 值（cube/sphere/plane/**cylinder/cone/torus/capsule**）与 material 引用
    （`set entities.<id>.mesh.primitive|material`，字段缺失时整块 `set` mesh）；切到新 primitive 后应用即由真实后端重渲染；
  - camera：fov / near / far（`set entities.<id>.camera.<field>`）+ 激活勾选（改的是 `set settings.active_camera`：
    勾选 → 该 id；取消当前活动相机 → 另一台相机或 `null`）；`active` 字段本身仅随生成默认带 `true`；
  - **Motion（P2-1，所有实体都有）**：`启用 motion` 勾选 + `spin_deg_per_s` xyz（±3600 deg/s）+ `orbit` 勾选 +
    `center` xyz（世界 XZ 平面）+ `speed_deg_per_s`（默认 30，±3600）。应用时**整体** `set entities.<id>.motion` 为
    `{spin_deg_per_s:[x,y,z], orbit?:{center:[x,y,z], speed_deg_per_s}}`；取消启用 → `set …motion: null`；无 motion 的实体可新建。
    输入任一 motion 字段/勾选 orbit/输入 orbit 字段会自动勾选 motion（orbit 相关字段也会自动勾选 orbit），无需额外一步；
    spin 叠加到 `transform.rotation_euler_deg`；orbit 将 authored XZ 平移绕 center 的 Y 轴旋转（t=0 与原场景一致）；
    修改后应用 → runtime `dirty` → 播放/单步按新场景烘焙；
  - 操作：**应用更改 (N)**（按钮实时显示将提交的 ops 数）、重置、复制、删除（两次点击确认，4 秒自动取消；
    删除活动相机时同时清理/切换 `settings.active_camera`）。复制：spawn 新 id `<id>_copy`，名称加 ` Copy`，
    tags 去 `hero` 加 `copy`，相机 `active=false`；复制保留新 primitive 的完整 `mesh`（复制后可再切 primitive / 删除）。
- 客户端校验（不合法时不发请求，内联 `.prop-error`）：名称非空；向量/数值有限；灯光颜色 ≥0、intensity ≥0；
  camera `fov ∈ (0,180)`、`near > 0`、`far > near`；scale 任意有限。
- **成功**：`POST /api/apply`（`{ops, expected_revision, expected_generation}`，来自 `/api/scene` 的当前值）→
  更新 state/scene、选中项保留或指向新实体、面板重建、日志/审核历史/图片刷新；
  **非冲突失败**（422 校验等）：保留用户表单草稿与选中项，只显示错误（`#scene-error` + 内联 + 系统行）；
  **CAS 冲突 409**（`C_REVISION`/`C_GENERATION`）：提示冲突并刷新 state + scene，丢弃过期草稿，重建面板为服务端最新值，
  用户核对后重试。**有待审核批次、请求中或离线时**添加/编辑/复制/删除按钮全部禁用，面板顶部 `#scene-lock-note` 说明原因。

**材质（materials）**
- 材质列表（色块 + id + 被引用实体数 + `pattern:<kind>` / `unlit` / `tex:base` / `tex:emissive` / `tex:normal` 标记；有 pattern 时色块显示 color_a→color_b 渐变）；
  新建：`#new-material-name`（留空自动 `material_N`，可自定义 id，需匹配 `[A-Za-z_][A-Za-z0-9_-]{0,63}` 且不重复）
  → `set` **整个 `materials` 映射**追加材质。**P2-2 新建材质选项**（`#new-material-options`）：`pattern` kind（none / checker /
  stripes / grid / dots；选非 none 时带 `pattern:{kind,color_a,color_b,scale}`）、`color_a`/`color_b` RGBA（`[name="new-mat-pattern-color-a-*"]`）、
  `scale` 2..64（`[name="new-mat-pattern-scale"]`）、`unlit`（`#new-material-unlit`）；客户端校验错误内联在 `#new-material-error`；
- 选中材质 → 编辑器：
  - **MATERIAL**：`base_color` RGBA（各 0–1）、`metallic` [0,1]、`roughness` (0,1]、`emissive` rgb（≥0）→ `set_material`（只带有变化字段）；
  - **PATTERN / UNLIT（P2-2，`#material-pattern-section`）**：`启用 pattern`（`mat-pattern-enabled`）+ `kind` 下拉
    （`mat-pattern-kind`：checker / stripes / grid / dots）+ `color_a` RGBA ×4（`mat-pattern-color-a-*`）+ `color_b` RGBA ×4
    （`mat-pattern-color-b-*`）+ `scale` 2..64 整数（`mat-pattern-scale`）+ `unlit`（`mat-unlit`）；
    应用时：pattern 变化 → `{op:"set", path:"materials.<id>.pattern", value:{kind,color_a,color_b,scale}}`（完整对象）或取消启用/
    移除 → `value:null`；unlit 变化 → `{op:"set", path:"materials.<id>.unlit", value:bool}`；base 字段变化仍合并为 `set_material`。
    输入任一 pattern 字段/kind/颜色/scale 会自动勾选「启用 pattern」（无需先点开关）；默认 pattern（无 pattern 时）为
    checker / color_a [0.92,0.9,0.82,1] / color_b [0.08,0.09,0.12,1] / scale 8；勾选启用但未改任何值后应用不会发空 op（若原无 pattern 且仍为默认值则不发）。
  - 客户端校验：`color_a/b` 4 个 [0,1] 有限数；`scale` 2..64 整数；错误内联 `#material-form-error`（不请求、不改状态）。
    服务端校验错误（如 `C_VALIDATION` + details `[E008] materials.<id>.pattern.scale`）会显示在 `#material-form-error` +
    `#scene-error` + 系统行，草稿保留、场景/revision 回滚不变（按 E008 path 定位）；成功后 `changed_materials` 计数、真实后端重渲染。
  - mock 不重渲染（见下）；真实后端由 `set`/`set_material` 触发重渲染。
  - **IMAGE TEXTURES · PBR（P2-2，`#material-textures-section`）**：五个文本输入 `baseColor` / `metal/rough` / `normal` /
    `occlusion` / `emissive`（`mat-base-color-texture` … `mat-emissive-texture`；ID 带 `material-` 前缀）。
    每个输入与当前材质对应字段比较：空 = `set materials.<id>.<field> = null`（清除），非空 = `set ... = "assets/..."`；
    改几个发几个，未改不发。提示中说明 `assets/` 相对路径、`.png/.jpg/.jpeg`、≤240 字节、sRGB/linear、pattern 与
    baseColor 互斥、emissive_texture 需非零 emissive；服务端 E013/E008 显示在 `#material-form-error`/`#scene-error` 并回滚。

**设置（settings）**
- `width` / `height`（1..8192 整数）→ `set settings.width` / `set settings.height`；
- `active_camera` 下拉（`自动（无显式）` → `settings.active_camera: null`，或任一 camera 实体 id）→ `set settings.active_camera`；
  字段缺失时回退为整块 `set settings`；
- 真实后端：改宽高会在**新分辨率**重渲染 before/after，并在同尺寸后计算 diff（已实测 800×450：`#viewport-image`
  `naturalWidth=800/naturalHeight=450`、`scene_summary.resolution=800×450`）；提交前渲染失败不会改变状态。
- **Runtime（P2-1，`#runtime-section`）**：`启用 runtime` 勾选 + `fps`（1..12 整数）+ `duration_s`（1..4，可小数）+
  `loop` 勾选；应用以**整体对象** `set runtime {fps, duration_s, loop}` 提交，取消启用 → `set runtime: null`；无 runtime 的
      场景可新建；输入 fps/duration/loop 会自动勾选「启用 runtime」。说明中显示当前 motion 实体数、animator 实体数、动画片段数、
      **遥测通道数、材质绑定数**；`duration*fps` 向上取整得到
      `frame_count`（至少 2；如 8 fps × 2 s = 16 帧、6 fps × 1.5 s = 9 帧）。`scene.runtime` 移除但仍有 motion / animator /
      telemetry 时，预览按默认 8 fps / 2 s / loop 继续可用；全都无 → `/api/runtime` `available:false`，回到静态播放。说明中区分 mock（无帧渲染器）与真实后端。
- **mock 限制（面板内始终有说明）**：mock 没有渲染器；直接编辑只更新场景 / 日志 / revision / generation /
  历史 / 检查点，**渲染图仍是 `nx_demo` 的静态演示对，不会重渲染**；`outcome.image_diff = null`。
  为避免误导，mock 下直接编辑**不会**自动切到 After；只有 prompt 批「接受」会切 After（演示对的 after 正是
  warm_light 批结果）、undo 到 rev 0 时回 Before。真实后端在 apply / undo / redo / restore 后按服务端结果切图。

**表单 → op 映射速查**

| 界面字段 | 生成的 op |
| --- | --- |
| 名称 | `{op:"rename", id, name}` |
| 平移/旋转/缩放 | `{op:"set_transform", id, translation?, rotation_euler_deg?, scale?}` |
| 灯光颜色/强度 | `{op:"set_light", id, color?, intensity?}` |
| mesh primitive/material | `{op:"set", path:"entities.<id>.mesh.primitive|material", value}`（字段缺失时整块 `set` mesh） |
| camera fov/near/far | `{op:"set", path:"entities.<id>.camera.<field>", value}` |
| 相机激活 / 设置里的 active_camera / 删除活动相机 | `{op:"set", path:"settings.active_camera", value}` |
| 添加 mesh 实体 | 必要时 `set materials`（缺材质）+ `{op:"spawn", id, entity}` |
| 添加灯光 | `{op:"spawn", id, entity}` |
| 添加相机 | `{op:"spawn", …}` + `set settings.active_camera` |
| 复制 | `{op:"spawn", id:<copy>, entity}`（tags/名称/相机 active 调整） |
| 删除 | `{op:"delete", id}`（活动相机附 `set settings.active_camera`） |
| 材质字段 | `{op:"set_material", material, base_color?, metallic?, roughness?, emissive?}` |
| 材质 Pattern（启用/修改） | `{op:"set", path:"materials.<id>.pattern", value:{kind, color_a:[…], color_b:[…], scale}}`（整体对象） |
| 材质 Pattern（移除） | `{op:"set", path:"materials.<id>.pattern", value:null}` |
| 材质 unlit（开/关） | `{op:"set", path:"materials.<id>.unlit", value:true|false}` |
| 新建材质 | `{op:"set", path:"materials", value:{…全部材质, [新id]: {base_color, metallic, roughness, emissive, pattern?, unlit?}}}` |
| 实体 Motion（启用/修改） | `{op:"set", path:"entities.<id>.motion", value:{spin_deg_per_s:[…], orbit?:{center:[…], speed_deg_per_s}}}` |
| 实体 Motion（取消启用） | `{op:"set", path:"entities.<id>.motion", value:null}` |
| 设置 Runtime（启用/修改） | `{op:"set", path:"runtime", value:{fps, duration_s, loop}}` |
| 设置 Runtime（取消启用） | `{op:"set", path:"runtime", value:null}` |
| 宽高 | `{op:"set", path:"settings.width|height", value}` |

### 3.3 02 提示 / 控制台

- 单输入框（`maxlength=2000`、`Enter` 发送、`Shift+Enter` 换行、IME 组合安全、自动增高、字数计数）+ 示例提示；
- 头部**模型选择器** `#model-select`（来自 `GET /api/models`）：选项显示 `display_name · status（原因）`；
  非 ready 项 `disabled`（如 `not_configured` / `interface_only`）；当前模型 chip `#prompt-model-chip`（`ready` 等）；
  切换调用 `POST /api/model`，失败显示服务端错误（如 `E_MODEL_NOT_READY`）并把下拉复原到当前模型；
  仅 mock 就绪时下拉仍列出全部 5 个目录项与禁用原因；`/api/models` 缺失（P1）时退化为仅显示 state.model 当前项。
- 发送后：用户气泡 → typing 文案（用当前模型名，不写死 mock）→ 计划逐条回放 → `tool_call` 卡片
  （`apply({ expected_revision: R, expected_generation: G, dry_run: false, ops: N })`，有 `expected_generation` 时展示）
  → 「等待审核」；原始参数可展开（`tool_call` 内含 batch，含 `expected_generation`）。
- 提示不修改场景/revision/generation/日志/undo；只累计 usage（`attempts` 在规划开始时 +1，成功后 `requests` +1）。
  进入待审核后输入框/发送/直接编辑/撤销/重做/恢复禁用（先接受或拒绝）；**检查点创建仍可用**（E2E 覆盖）。
- 错误（网络、4xx/5xx、形状不符）以系统行 + 状态区「最近错误」显示，输入保留。首次发送后引导卡移除。
- 计划/工具调用来自当前模型：mock provider 返回固定 `warm_light` 演示批（但带动态 revision/generation 守卫与动态 plan 文案）；
  真实后端可切 DeepSeek（live）；local 为接口占位。页面不写死「mock 规划器」等文案（只有服务端字段）。

### 3.4 03 变更审核 Review & History

**待审核（pending）**
- 药丸 `待审核`、`rev R → R+1`、`N ops · apply`、变更摘要（`+ added / − removed / ~ changed`，来自 `preview.diff`；
  字段形状与 `nx_scene::SceneDiff` 一致）、来源提示；
- diff 摘要 chips：`~ hero_cube` / `~ sun` / `~ ground` 等；`settings` 是否有变化；
- before / after / diff 三张缩略图（标注来源；mock 显示 demo，真实后端 `files/*`）；
- 计划操作摘要（`op-tag` + 描述；DOM 文本含 `set_light sun` 形式以兼容 E2E）与可展开原始 batch JSON；
- 按钮：**接受并应用**（`POST /api/apply {batch, prompt}`，成功后 `rev+1`、`gen+1`、图片切 After、助手消息「已接受」/工具「已应用」）；
  **拒绝**（只丢弃浏览器里的 pending，不发请求不改场景，记录一条「已拒绝」结果）；**撤销上一变更**；**重做**（v2）；
- **CAS 守卫**：接受前比较批次的 `expected_revision` **与** `expected_generation` 和当前 state；
  任一不一致 → 黄色警告 + 接受禁用（`C_REVISION` / `C_GENERATION`），提示拒绝后重新提示或刷新；
  若仍被服务端 409 拒绝 → 红色错误 + 刷新 state/scene，保留 pending 供拒绝；
- 空态（无 pending）显示「当前没有待审核变更」、最近结果卡（已接受 / 已编辑 / 已撤销 / 已重做 / 已恢复 / 已拒绝）、
  流程提示；mock server 时追加一条 mock 渲染限制提示（真实后端不显示）。

**History / 历史与检查点（`#history-section`，始终位于审核区下部）**
- 头部：`undo X · redo 无|可重做 · checkpoint N`（来自 `/api/scene.history` + checkpoints）；
- **最近一次操作**（`#last-change`）：标题（`已应用变更批` / `已应用场景编辑` / `已撤销` / `已重做` / `已恢复检查点`）、
  `rev A → B · gen C → D`（优先取 outcome，缺省用请求前 state 兜底）、diff 摘要、`apply N ms` / `render N ms`、
  `像素变化 x.xx% · n/total px`（`outcome.image_diff` 存在时）、`added/removed entities` 等；
- **检查点**：`#checkpoint-label`（可选，≤80 字符，留空默认 `检查点 rev N`）+ `#checkpoint-create-btn` 创建
  （`POST /api/checkpoint`，**不改变** revision / generation / undo）；`#checkpoint-list` 列出 `cp-N`、label、rev、gen，
  每行 `[data-restore-id="cp-N"]` 恢复按钮（有待审核/请求中/离线时禁用）。
- **恢复**（`POST /api/restore {id}`）：内容取快照，但 **revision = 当前 +1**（前进，不倒退）、**generation +1**、
  可再 undo、清空 redo、仍可再次 restore；失败（404 已不存在等）显示错误；成功后刷新场景/历史/图片，回执含
  checkpoint label 与 `revision A → B`。
- 撤销/重做：`POST /api/undo` / `POST /api/redo`；`undo` 后 redo 可用；新 apply 清空 redo；
  redo 空栈 → 409 `C_NO_REDO`；undo 空栈 → 409 `C_NO_UNDO`；成功回执/最近变更含 rev/gen 与像素差异（真实后端）；
- 全部错误带稳定 `code`（`C_REVISION`、`C_GENERATION`、`C_NO_REDO`、`E_CHECKPOINT_NOT_FOUND` 等）与 hint，可关闭。

### 3.5 04 状态 Status

- **REVISION / GENERATION**：大号 revision、`generation N`、待审核（`待审核 1 批`）、`撤销栈 X / 128`、`重做栈 N`、可撤销快照数；
- **自检**：API 在线/离线、渲染来源（`demo` / `files` / `out 回退` / `占位 SVG` / 离线）、
  校验模式（真实后端 `nx_scene 校验`；mock `mock 形状校验`）、服务端（真实引擎 `engine · Rust`；Node mock `mock · Node`）；
- **指标**：`applies` / `undos` / `redos` / `restores` / `apply ms` / `plan ms`（来自 `state.metrics` 与 `/api/prompt.timing.plan_ms`；
  mock 是内存事务耗时，不是引擎性能）；
- **USAGE / 用量**：`requests`、`attempts`、`prompt_tokens`、`completion_tokens`、`reasoning_tokens`、`cached_tokens`
  （来自 `GET /api/usage`；mock 的 token 均为 0，真实后端 live 模式由 provider 返回）；`/api/usage` 不可用时显示提示；
- **MODEL / PROVIDER**：当前模型（provider / model / id / 状态 / 说明），以及**全部模型目录**（`#model-list`：每项
  display_name + id + 状态 + 原因 + capabilities）；local 两项明确 `interface_only`（不假装可用）；
- **PERSISTENCE / 持久化（P2-1，`#persistence-block`）**：读取 `state.persistence` →
  `自动保存：开 / 关`（字段缺失时 `自动保存：未知`）、`状态文件`（短路径；过长折叠为 `…/out/studio/project_state.json`，
  `title` 为完整路径）、`最近保存`（本地时间 `YYYY-MM-DD HH:mm:ss`；`saved_at:null` 显示「尚未保存」）、
  `会话恢复`（已从上次会话恢复 / 未恢复（新会话））、`note`；`resumed_on_start=true` 时额外显示一条与顶部横幅相同文案的
  醒目通知（`data-resumed="true"`）。**字段整体缺失**（旧后端 / 旧 Node mock）时显示 `自动保存：不可用` +
  「不可用（旧后端未提供 state.persistence）；不影响其他功能。」（`data-available="false"`），不报错、不影响其余区块；
  `enabled:false` / `saved_at:null` 等部分缺失也按字段缺省优雅显示。
- **最近错误**（可关闭）：含稳定 `code`、hint；**日志 / 审计**：`state.log` 最新在上，带 `rev/gen/ops/ms` 标签（apply / undo / redo /
  checkpoint / restore / model / prompt 等），最多 200 条。

---

## 4. 文件清单与数据来源

| 文件 | 作用 |
| --- | --- |
| `index.html` | 静态骨架：顶栏 + 恢复横幅 + 四区 + Viewport 内的 Scene 面板（tabs / 搜索 / 列表 / 编辑器 / 设置）+ 页脚外链，无内联脚本/样式 |
| `style.css` | 深色视觉、四区网格、Scene 面板、历史/检查点、模型目录、usage、持久化块、恢复横幅、页脚外链、响应式（≤1180 / ≤760）与 reduced-motion |
| `app.js` | 全部客户端逻辑：fetch、Scene 表单 → ops（新 primitive / motion / runtime / **animator 动画绑定** / **Entity.model glTF 引用** / 材质 pattern+unlit / 新建材质）、审阅/历史/检查点、模型切换、usage、持久化展示/恢复提示、**运行时预览播放/单步/重置/scrub + 帧预加载/竞态/错误**、分步回放、离线/错误处理（vanilla JS，无框架） |
| `server.mjs` | v2 mock server（Node 内置模块）：静态/媒体/API；内存场景 + revision/generation + undo/redo/checkpoint/restore + 模型目录 + usage + `persistence` 模拟 + `/api/runtime`（available:false 形状）与 preview 422；`set runtime` / `set entities.<id>.motion` / **`set animations` 与 animator 路径** / **`set entities.<id>.model`**；**P2-2** 新 primitive、`set materials.<id>.pattern`（整体/子路径/null）与 `.unlit`、`set_material` 可选 pattern/unlit、E008 校验、**E012 动画校验**、**E013 模型路径校验** |
| `smoke-test.mjs` | 零依赖冒烟测试（随机端口自起临时 server，跑完停止；**234 条断言**，v2 全量契约 + persistence + runtime/motion + P2-2 primitive/pattern/unlit + 属性动画校验/set/diff/runtime + **Entity.model 校验/set/ref/diff**） |
| `README.md` | 本文档 |

**不修改** `engine/apps/studio/` 之外的任何文件。`server.mjs` 只读 `engine/examples/nx/{minimal_scene,warm_light_batch}.json`
与 `engine/out/demo|out` 的演示图（读不到用内嵌场景/批与占位 SVG 兜底）。`engine/out/**` 归 nx_demo / 真实后端写，
本应用不写；本轮真实后端验证用隔离 `--out-dir`，未触碰 studio-backend 的 `out/studio`。

| 数据 | mock 来源 | 说明 |
| --- | --- | --- |
| 场景 | `examples/nx/minimal_scene.json`（内嵌兜底） | 5 实体 / 3 材质 / 640×360；`fixtures.scene` 标明来源 |
| 演示批 | `examples/nx/warm_light_batch.json`（内嵌兜底） | set_light sun / set_material ground / rename hero_cube → Ember Cube |
| mock 规划器 | `server.mjs` 固定映射 | 任何非空提示返回同一暖光批；plan/note 明确；**带动态 expected_revision + expected_generation** |
| 预览 diff | mock 在内存 dry-run 后计算 | 与 `nx_scene::SceneDiff` 同形状；不修改状态/日志；含 `generation_before/after`（真后端） |
| 场景事务 | `server.mjs` JS 实现（镜像 `nx_commands` 子集） | spawn/delete/set/set_transform/set_light/set_material/rename；CAS、原子、校验、undo/redo/checkpoint/restore |
| 渲染图 | 优先 `engine/out/demo/{before,after,diff}.png` → `engine/out` 回退 → 占位 SVG | 静态演示对；mock **不重渲染**（真实后端按 revision 重渲染） |
| 模型目录 | 内嵌 `MODEL_CATALOG` | mock ready；deepseek×2 `not_configured`；local×2 `interface_only`（Node mock 无 provider） |
| `persistence`（P2-1） | `server.mjs` 的 `mockPersistence()` | `{enabled:true, path:"out/studio/project_state.json", resumed_on_start:false, saved_at:<当前 ISO>, note}`；**仅状态模拟，不写盘**；每次读取 `saved_at` 为当前 ISO |
| runtime / motion（P2-1） | `server.mjs` 校验 + 存储 | 场景的 `runtime{fps,duration_s,loop}` 与实体 `motion{spin_deg_per_s,orbit{center,speed_deg_per_s}}` 可用整体 `set …` / `null` 编辑并校验（fps 1..12、duration 1..4、spin/orbit speed ≤±3600、未知字段拒绝）；**Node mock 不烘焙帧**：`/api/runtime` 恒 `available:false`，preview 恒 422 `E_NO_RUNTIME` |
| primitive / pattern / unlit（P2-2） | `server.mjs` 校验 + 存储（默认场景无 pattern 材质） | 新 primitive `cylinder/cone/torus/capsule` 可用于 spawn / set；`materials.<id>.pattern` 整体对象 / null / 子路径（`kind`、`color_a/b` 整体或元素、`scale`）与 `.unlit`；`set_material` 可选 `pattern`/`unlit`；E008 `C_VALIDATION` details + 原子回滚；**mock 不重渲染 pattern/新 primitive**（仍是演示图，见 §8） |

**mock 语义（v2，已由 smoke-test 覆盖）**

- `generation` 从 0 起：apply/undo/redo/restore 均 +1（单调）；apply revision +1；undo 恢复快照 revision（可回退数值）、redo 同理；
- undo 栈容量 **128**；redo 栈随 undo 增长；apply 清空 redo；undo/redo 失败 409 `C_NO_UNDO` / `C_NO_REDO`；
- 检查点：`cp-N`、label ≤80、FIFO 容量 **64**、不改变 rev/gen/undo/redo；`restore` 内容取快照、revision = 当前+1、generation +1、
  可 undo、清 redo；重复 restore 同一检查点仍前进；未知 404；
- `POST /api/apply` CAS：先 revision 再 generation，各返回 `current_revision` / `current_generation`；原子失败不写日志/不压栈；
  空 `ops` 允许（revision+1，空 diff）；`dry_run:true` → 400 `E_DRY_RUN`；
- 模型切换：仅 `ready` 可切（mock 只有 `mock`）；切换不触碰 scene/revision/generation/undo；写 `model` 日志；
- usage：每次 prompt `attempts+1`，成功 `requests+1`；mock tokens 全 0；失败 prompt 也计 attempts；`/api/state.usage` 与 `/api/usage` 一致；
- 检查点、usage、日志均内存态，重启即清空；`/api/state` 另含 `checkpoints`、`usage` 元数据（与真实后端对齐）。
- **persistence（P2-1 mock）**：`/api/state.persistence` 固定 `enabled:true`、`path:"out/studio/project_state.json"`、
  `resumed_on_start:false`（mock 不落盘，重启回示例场景，不会从文件恢复）、`saved_at` 为读取时刻的当前 ISO、`note` 明示
  「内存模拟、不落盘」。真实后端的持久化会在下次启动恢复场景/检查点/用量并置 `resumed_on_start:true`，同时**重置
  撤销/重做栈与 generation**（UI 据此显示恢复通知，见 §3/§3.5）。
- **runtime/motion（P2-1 mock）**：`set runtime`（对象或 `null`）与 `set entities.<id>.motion`（对象或 `null`）可创建/替换/
  移除对应块（校验含 `runtime.fps ∈ 1..12`、`duration_s ∈ 1..4`、`loop` 布尔、`spin_deg_per_s` 3 有限且 ≤±3600、
  `orbit.center` 3 有限、`orbit.speed_deg_per_s` ≤±3600；非法 → 422 `C_VALIDATION` + `details`，原子回滚）；diff 新增
  `runtime_changed`（实体 motion 变化计入 `changed_entities`）。**mock 无渲染器**：`/api/runtime` 永远 `available:false`
  （即使场景有 runtime/motion；`fps/duration_s/loop/frame_count` 仍按场景或默认值给出，`frames=[]`、`rendered:false`、
  `dirty:false`、`preview_ms:null`）；`POST /api/runtime/preview` 恒 422 `E_NO_RUNTIME`；不产生 `/files/preview/*`（404）。
- **P2-2 mock**：`mesh.primitive` 仅接受 `cube/sphere/plane/cylinder/cone/torus/capsule`（非法 → 422 `C_VALIDATION` path
  `entities.<id>.mesh.primitive`）；`materials.<id>.pattern` 允许整体 `{kind,color_a,color_b,scale}` / `null` / 子路径
  （缺失 pattern 时子路径自动物化默认 checker/8/默认颜色；`pattern.kind ∈ checker|stripes|grid|dots`，color_a/b 4×[0,1] 有限，
  scale 2..64 整数，未知字段拒绝）；`materials.<id>.unlit` bool（缺省 false，写 false 会显式存为 false，真实 nx_scene 序列化会省略 false）；
  `set_material` 可带 `pattern`（对象；`null` 移除）与 `unlit`（bool）；`set_material` 至少一项（含 pattern/unlit），空 → `C_NO_CHANGES`；
  非法 pattern/unlit → 422 `C_VALIDATION` + `details` 含 `E008` 与精确 path，原子回滚；`changed_materials` 计入 pattern/unlit 变化。

**mock 与真实后端（nx-studio-server v2）差异**

| 维度 | Node mock | 真实 nx-studio-server v2 |
| --- | --- | --- |
| apply/undo/redo/restore 渲染 | 静态演示图，不重渲染 | 重渲染 before/after/diff；支持分辨率修改；`outcome.image_diff` 真实像素指标 |
| provider | 仅 mock（固定演示批） | mock（默认）/ DeepSeek（需 `DEEPSEEK_API_KEY`，live）/ local×2 占位 |
| usage tokens | 0 | live 模式由 provider 上报 token 计数 |
| 历史容量 | undo 128 / checkpoint 64 | 同契约（后端 README 为准） |
| 校验 | 形状子集 | 完整 `nx_scene` + `nx_commands`（`nx_scene 校验`） |
| 状态字段 | 补了 `checkpoints` / `usage` / `generation` 等 v2 对齐字段 | 权威实现；`state.server.contract` 可能仍为 `studio-v0`（兼容字段，前端不依赖） |
| 检查点 HTTP 状态 | 200 | 201（前端 2xx 均视为成功） |
| 持久化 `state.persistence` | 模拟值：`enabled:true` / `path:"out/studio/project_state.json"` / `resumed_on_start:false` / `saved_at` 当前 ISO；不写盘 | 真实 `--state-file` 路径（绝对路径 → 前端短路径显示）、`saved_at`、`resumed_on_start`；真实 server 已复核 fresh（false）与重启恢复（true，generation=0/undo 清空，§7.7） |
| 运行时预览 `/api/runtime` | 恒 `available:false`（无帧渲染器）；preview 422 `E_NO_RUNTIME`；不烘焙、不写帧 | `available = scene.supports_runtime_preview()`；`POST /api/runtime/preview` 烘焙 `frame-NNN.png`；`/files/preview/*` 提供帧；场景改动 `/api/runtime` dirty、frames=[] |
| 新 primitive / pattern / unlit 渲染 | 只存场景数据（校验/落 JSON）；**不重渲染**，After 仍是演示图 | 新 primitive 几何 + 程序化 pattern 纹理 + `unlit` 真实渲染；apply 后 After/diff 更新并给出 `image_diff`；变更 pattern/unlit 通常 `changed_pixels>0`（重叠复制/删除等像素等价变更可为 0） |

---

## 5. HTTP API 契约（v2；mock 与真实后端同一套）

> 前端按 v2 端点实现；`GET /api/scene`、`/api/models`、`/api/usage` 等缺失时自动降级（§5.11），
> 因此对 P1 后端仍能加载页面、提示、审核、undo/redo（redo 会被禁用）。

### 5.1 通用约定

- 仅本机回环（mock 默认 `127.0.0.1`）；JSON UTF-8；`Content-Type: application/json; charset=utf-8`；`Cache-Control: no-store`；
- 请求体上限 64 KiB（`413 E_BODY_TOO_LARGE`）；`ops` ≤256；提示 1–2000 字符；
- 失败统一：`{error, code, hint?, path?, op_index?, details?, …}`（`error` 字符串、`code` 稳定；mock 在 `STUDIO_DEBUG=1` 时 hint 才带堆栈）；
- 成功响应即资源本身；`/api/apply`、`/api/undo`、`/api/redo`、`/api/restore` 另带 `outcome`；state 字段与 `GET /api/state` 一致；
- 无鉴权、无 CORS 头、`OPTIONS` 405。真实后端由 Rust 实现相同形状（额外字段如 `artifacts`、`render_ms` 等允许存在）。

### 5.2 端点总览

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| GET | `/api/state` | 状态：revision + generation + 摘要 + files + log + model + can_undo/can_redo/undo_depth + checkpoints + usage + metrics |
| GET | `/api/scene` | v2：`{revision, generation, scene, history:{can_undo, can_redo, undo_depth}, checkpoints:[{id,label,revision,generation}]}` |
| POST | `/api/prompt` | 只预检、不提交；返回 plan / tool_call{batch(带 expected_revision+expected_generation)} / preview / requires_review；累计 usage |
| POST | `/api/apply` | 提交批或直接编辑：`{batch}` 或 `{ops, expected_revision?, expected_generation?, prompt?}`；CAS → 原子执行 → 成功 `outcome` |
| POST | `/api/undo` | 撤销一步；空栈 409 `C_NO_UNDO` |
| POST | `/api/redo` | 重做一步（v2）；空栈 409 `C_NO_REDO` |
| POST | `/api/checkpoint` | `{label?}` → `{state, checkpoint}`；不改 rev/gen/undo（真后端 201） |
| POST | `/api/restore` | `{id}` → `{state, outcome}`；revision 当前+1、generation+1、可 undo、清 redo |
| GET | `/api/models` | `{current, models:[…]}` 目录（status/reason/capabilities） |
| POST | `/api/model` | `{id}` 切换（仅 ready）；不改 scene/rev/gen/undo；返回 `{current, models}` |
| GET | `/api/usage` | `{requests, attempts, prompt_tokens, completion_tokens, reasoning_tokens, cached_tokens}` |
| GET | `/api/runtime` | P2-1：`{available, reason, scene_revision, scene_generation, fps, duration_s, loop, frame_count, frames[], rendered, dirty, rendered_revision, rendered_generation, rendered_at, preview_ms}` |
| POST | `/api/runtime/preview` | P2-1：空 body 或 `{}` → 烘焙帧序列并返回同 GET 描述符；不支持的场景 422 `E_NO_RUNTIME`；渲染失败 500 `E_RUNTIME_RENDER`；不改 scene/rev/gen/undo；不持久化帧 |
| GET | `/`、`/index.html`、`/style.css`、`/app.js` | 静态白名单（mock 与真后端都只服务这 4 个前端文件） |
| GET | `/files/{before,after,diff}.png` | 渲染图（mock 缺图回退占位 SVG；真实后端由 nx_bevy_render/nx_image_diff 产出） |
| GET | `/files/preview/frame-NNN.png` | P2-1 运行时预览帧（3 位数字白名单、GET-only；仅当预览对应当前场景且未 dirty 时有效；缺失/失效 404） |

### 5.3 `GET /api/state`（v2 新增字段加粗）

核心：`revision`、`scene_summary`、`files`、`log`、`model`。
v2/扩展：`generation`、`can_undo`、`can_redo`、`undo_depth`、`redo_depth`、`undo_limit`、`checkpoint_limit`、
`checkpoints[{id,label,revision,generation}]`、`usage{…}`、`metrics{applies,undos,redos,restores,last_apply_ms,last_undo_ms,last_redo_ms,last_restore_ms,undo_depth,uptime_s,started_at}`、
`media`（可缺省）、`fixtures`、`server{mode,version,contract,host,port,engine_root}`。
`model`：`{id,provider,model,mode,label,note,…}`；`scene_summary`：`id,title,revision,entities,materials,entity_ids[],material_ids[],hero,light{id,type,color,intensity},active_camera,resolution{width,height}`。
`log` 时间正序；条目 `seq,at,level,event,message` + 可选 `revision,generation,ops,revision_before/after,generation_before/after,apply_ms,undo_ms,redo_ms,restore_ms,undo_depth,prompt,provider,model,checkpoint,render_ms,image_diff`。

**`persistence`（P2-1，可缺省）**：`{enabled:boolean, path:string, resumed_on_start:boolean, saved_at:ISO|null, note?:string}`。
`enabled` = 自动保存开关；`path` = 状态文件路径（UI 显示短路径，完整路径在 `title`）；`saved_at` = 最近保存时间
（`null` → 尚未保存）；`resumed_on_start=true` = 本次启动从持久化状态恢复（场景/检查点/用量保留，**撤销/重做栈与
generation 已重置**，该值由后端给出，前端不推断）。字段整体缺失 → 状态区显示 `自动保存：不可用` / 「旧后端未提供」
（§3.5）；mock 返回见 §4（`enabled:true`, `path:"out/studio/project_state.json"`, `resumed_on_start:false`, `saved_at` 当前 ISO）。

### 5.4 `POST /api/prompt`

请求 `{text}`（1–2000 字符，trim 非空；未知字段/坏 JSON/空 → 400）。响应不修改场景/revision/generation/日志/undo；只累计 usage。

```json
{
  "plan": ["读取场景 …", "…", "dry-run 预检通过：…；目标 revision 0 → 1，generation 0 → 1。", "调用 apply 工具（expected_revision=0，expected_generation=0，dry_run=false）并等待人工审核；…"],
  "tool_call": { "name": "apply", "arguments": { "batch": {
    "expected_revision": 0, "expected_generation": 0, "dry_run": false,
    "ops": [
      { "op": "set_light", "id": "sun", "color": [1.0, 0.62, 0.3], "intensity": 12000.0 },
      { "op": "set_material", "material": "ground", "base_color": [0.3, 0.22, 0.12, 1.0] },
      { "op": "rename", "id": "hero_cube", "name": "Ember Cube" }
    ] } } },
  "requires_review": true,
  "assistant_message": "已生成 3 个操作的变更批：…",
  "preview": {
    "revision_before": 0, "revision_after": 1,
    "diff": { "revision_before": 0, "revision_after": 1, "settings_changed": false, "added_entities": [], "removed_entities": [], "changed_entities": ["hero_cube","sun"], "added_materials": [], "removed_materials": [], "changed_materials": ["ground"] },
    "ops": [{ "index": 0, "op": "set_light", "summary": "sun · color [1, 0.62, 0.3] · intensity 12000" }],
    "summary": "暖色主光 + 暖色地面 + 主角重命名",
    "files": { "before": "/files/before.png", "after": "/files/after.png", "diff": "/files/diff.png" }, "media": {}
  },
  "model": { "provider": "mock", "model": "nx-studio-mock", "mode": "mock", "note": "…" },
  "note": "…", "timing": { "plan_ms": 0.48 }
}
```

- 批次同时带 **`expected_revision` + `expected_generation`** 双守卫（mock 与真后端都如此；真后端 planner 会用快照值覆盖模型乱写的守卫，
  `preview` 另含 `generation_before/after`）。接受时前端把 `tool_call.arguments.batch` 原样放进 `{batch, prompt}`；
- mock 固定返回 warm_light 批（仅 plan 文案动态引用提示与守卫值）；真实后端由当前 provider 生成/回喂重试（见其 README）；
- `requires_review:false` → 前端明确报错，不自动提交；`preview` 缺省 → 仍可审核（显示 ops/图片，"diff 预览不可用"）。

### 5.5 `POST /api/apply`

两种互斥请求体（混用 → 400 `E_BAD_REQUEST`）：

```json
{ "batch": { "expected_revision": 0, "expected_generation": 0, "dry_run": false, "ops": [/*…*/] }, "prompt": "可选来源提示" }
{ "ops": [/*…*/], "expected_revision": 0, "expected_generation": 0, "prompt": "可选" }
```

- 顶层允许：`batch | ops | expected_revision | expected_generation | dry_run | prompt`；batch 内允许：
  `expected_revision | expected_generation | dry_run | ops`；未知字段 → 400 `C_PARSE`；`ops` 非数组/未知 op → 400 `C_PARSE`；
  `expected_*` 非负整数；`dry_run:true` → 400 `E_DRY_RUN`（mock；dry-run 预览走 `/api/prompt.preview`）；
- **CAS**：`expected_revision` 不等 → 409 `C_REVISION`（带 `current_revision`）；`expected_generation` 不等 → 409 `C_GENERATION`（带 `current_generation`）；
  都缺省时不做对应检查（直接编辑由前端总是带上两者；**即使 revision 数值因 undo 回到相等，generation 仍单调，旧批会被 C_GENERATION 拒绝**）；
- 然后在副本上执行 ops → 校验结果 → 成功后提交：revision +1、generation +1、清 redo、写日志、压 undo（上限 128）；空 ops 允许；
  任一失败整体回滚（场景/revision/generation/日志/undo/redo 均不变），`op_index`/`path`/`details` 指出位置；**建议/自动档未接**；
- 成功 200：state 字段 + `outcome`：

```json
{ "outcome": {
  "kind": "apply", "dry_run": false, "applied_ops": 3,
  "revision_before": 0, "revision_after": 1,
  "generation_before": 0, "generation_after": 1,
  "diff": { /* SceneDiff；mock 含 version_changed */ },
  "apply_ms": 0.55, "image_diff": null
}, "revision": 1, "generation": 1, "can_undo": true, "can_redo": false, "undo_depth": 1 /* …其余 state 字段 */ }
```

真实后端的 `outcome` 另含 `render_ms`、`artifacts`、真实 `image_diff{width,height,total_pixels,changed_pixels,changed_ratio,mean_abs_error,max_abs_error,bbox?,threshold}` 等；
mock 的 `image_diff: null`。`diff`：`revision_before/after, settings_changed, added_entities, removed_entities, changed_entities, added_materials, removed_materials, changed_materials`（mock 另带 `version_changed`；真实后端字段以实际响应/其 README 为准）。

### 5.6 `POST /api/undo` / `POST /api/redo`

- 无参数（mock 忽略 body；真实后端同样）。undo 弹出最近提交前快照（场景 + revision），**generation +1**，当前压入 redo；redo 反之（rev 恢复快照值、gen +1）；
  apply 清空 redo；undo/redo 均追加审计日志（不回收日志）；空栈分别 409 `C_NO_UNDO` / `C_NO_REDO`；
- 成功 200：state + `outcome{kind:"undo"|"redo", revision_before/after, generation_before/after, diff, undo_ms|redo_ms, …}`；
  revision 数值可回退（例如 1→0），但 generation 永不回退；restore 之后同样可 undo/redo（restore 本身可被撤销）。

### 5.7 `POST /api/checkpoint` / `POST /api/restore`

- `POST /api/checkpoint`：`{}` 或 `{label?}`（string，trim 后 ≤80 字符，留空默认 `检查点 rev N`；未知字段/类型错 → 400）。
  mock 200（真后端 201）：`{ state, checkpoint:{id:"cp-N", label, revision, generation, at?} }`。
  **不改变** revision / generation / undo / redo；checkpoint 仅内存（FIFO 上限 64，超出丢最旧）；日志 event `checkpoint`。
- `POST /api/restore`：`{id}`（非空字符串；未知字段/缺 id → 400；未知/已淘汰 id → 404 `E_CHECKPOINT_NOT_FOUND`）。
  原子：内容取自快照（场景整体），**revision = 当前 revision + 1**（不回退/不复用）、**generation +1**、压 undo、清 redo、可再 undo；
  返回 `{state, outcome:{kind:"restore", revision_before/after, generation_before/after, checkpoint_id, checkpoint_label?, diff, restore_ms, …}}`；
  日志 event `restore`。前端按 label 显示回执（后端未给 `checkpoint_label` 时从本地 checkpoints 查）。

### 5.8 `GET /api/models`、`POST /api/model`、`GET /api/usage`

- `GET /api/models` → `{current:{id, display_name?, provider, model, status, reason?}, models:[{id, display_name?, provider, model, status, reason?, capabilities{streaming,tools,structured_output,reasoning}}]}`；
  mock 目录（5 项）：
  | id | provider / model | mock 状态 | 说明 |
  | --- | --- | --- | --- |
  | `mock` | mock / nx-studio-mock | ready | 离线 mock 规划器（固定 warm_light 批）；Node mock 唯一可切换项 |
  | `deepseek/deepseek-flash` | deepseek / deepseek-flash | not_configured | mock server 不调用真实 provider；真实后端配置 key 后 ready |
  | `deepseek/deepseek-v4-pro` | deepseek / deepseek-v4-pro | not_configured | 同上（reasoning 能力） |
  | `local/qwen2.5-0.5b-instruct` | local-wgpu / … | interface_only | 本地推理运行时仅接口占位，未实现/未测试 |
  | `local/deepseek-r1-distill-qwen-1.5b` | local-wgpu / … | interface_only | 同上 |
- `POST /api/model {id}`：未知 → 404 `E_MODEL_NOT_FOUND`；非 ready → 409 `E_MODEL_NOT_READY`（带 `model`, `model_id`, `status`, `reason`, hint）；
  ready → 切换，**不改** scene / revision / generation / undo / redo，写 `model` 日志；返回 `{current, models}`；
- `GET /api/usage` → 6 计数器；prompt `attempts` 先 +1、成功 `requests` +1；mock tokens=0；真实后端 live 使用 provider 汇报值；
  `/api/state.usage` 与之一致。

### 5.9 媒体 / 静态

- 静态白名单 4 文件（`/`、`/index.html`、`/style.css`、`/app.js`）；其它路径 404 JSON，不做目录遍历；
- mock `/files/{before,after,diff}.png`：优先 `out/demo` 三张齐全 → `out` 回退 → 缺图占位 SVG（200 `image/svg+xml`，头 `X-Studio-Media-Missing: true`）。
  响应头 `X-Studio-Media-Key` / `X-Studio-Media-Source` / `X-Studio-Media-File`；`/api/state.media` 逐张给出 `{source,label,file,exists,bytes}`；
- 真实后端：`/files/*` 为按 revision 重渲染的产物（`before.png`/`after.png`/`diff.png`），`media` 缺省 → 前端按 `files` 显示 `files/before.png` 等；
  前端只接受同源路径（外部 http(s) URL 回退 `/files/<key>.png`）。

### 5.9.1 运行时预览（P2-1）

`GET /api/runtime` → 描述符（15 字段，见 §5.2）：
`available = scene.supports_runtime_preview()`（存在 `runtime` 块或任一实体有 `motion`）；否则 `available:false` + `reason`，
`frames:[]`、`dirty:false`。`fps/duration_s/loop/frame_count` 取 `scene.runtime_settings()`（无 runtime 块时默认 8 / 2.0 / true /
`max(2, ceil(duration_s*fps))`）。`frames` 是 `/files/preview/frame-NNN.png` URL 数组，**仅当预览对应当前
`scene_revision`+`scene_generation` 且未 dirty 时才返回**（建议 dirty 时 `frames=[]`）；`rendered` 表示当前场景已有有效烘焙帧，
`rendered_revision/rendered_generation/rendered_at/preview_ms` 记录最近一次烘焙（可能属于旧 revision，用于失效提示）。

`POST /api/runtime/preview`（空 body 或 `{}`；其它字段/类型 → 400）：当前场景不支持 → **422 `E_NO_RUNTIME`**；烘焙失败 →
**500 `E_RUNTIME_RENDER`**（带错误摘要与 hint）；成功 200 → 同 GET 描述符（`rendered:true`、`dirty:false`、`frames` 为当前帧）。
**不改变** scene / revision / generation / undo/redo / 检查点；不持久化帧；后端需串行化烘焙（与 apply 同锁）；旧帧被清除/失效。
`/files/preview/frame-NNN.png` 为 3 位数字白名单、GET-only，存在才 200 `image/png`，否则 404 JSON；禁止路径穿越。
真实后端由 `nx_bevy_render::render_scene_sequence`（单 Bevy App，逐帧按 `scene.entity_transform_at(id, t)` 更新实体变换）生成；
烘焙是**离线序列帧**，不是实时 60fps 运行时；重启/场景变更后需重新 preview。

前端对描述符的处理：`available=false` 或 `/api/runtime` 404/405（旧后端）→ §3.1 的静态回退；`available=true`：
`dirty/no frames` → 播放/单步先 POST；`frames` 存在且未 dirty → 直接播放；任何场景 apply/undo/redo/restore 后 `refreshSceneQuiet`
会重新 GET `/api/runtime`（UI 停播并退出 runtime 视图，提示重新烘焙）；`GET`/`POST` 响应均以 token + `scene_revision`/
`scene_generation` 校验，过期响应丢弃。Node mock 恒 `available:false`；preview 恒 422（见 §4）。

### 5.10 错误码与状态码

| HTTP | code | 触发 |
| --- | --- | --- |
| 400 | `E_BAD_JSON` / `E_BAD_REQUEST` | 非法 JSON；prompt/apply/checkpoint/restore/model 请求体形状错误；apply 混用 batch 与 ops |
| 400 | `C_PARSE` | 批次/op 形状错误、未知 op/字段、`ops` 非数组、`expected_*` 类型错、空 apply body |
| 400 | `E_DRY_RUN` | `/api/apply` 收到 `dry_run:true` |
| 404 | `E_NOT_FOUND` | 未知 API / 静态 / `/files/*` 未知名 |
| 404 | `E_CHECKPOINT_NOT_FOUND` | restore 不存在的 checkpoint id |
| 404 | `E_MODEL_NOT_FOUND` | `/api/model` 未知模型 id |
| 405 | `E_METHOD_NOT_ALLOWED` | 方法不对（带 `Allow`） |
| 409 | `C_REVISION` | `expected_revision` 与当前不一致（带 `current_revision`） |
| 409 | `C_GENERATION` | `expected_generation` 与当前不一致（带 `current_generation`） |
| 409 | `C_NO_UNDO` / `C_NO_REDO` | 栈为空 |
| 409 | `E_MODEL_NOT_READY` | 切换到非 ready 模型（带 status/reason） |
| 422 | `E_NO_RUNTIME` | `POST /api/runtime/preview` 时当前场景没有 runtime 也没有 motion（Node mock 恒返回 422） |
| 500 | `E_RUNTIME_RENDER` | 运行时预览序列帧渲染失败（带 `detail` 摘要；旧预览失效为 dirty；可重试） |
| 413 | `E_BODY_TOO_LARGE` | 请求体 > 64 KiB |
| 422 | `C_MISSING` / `C_EXISTS` / `C_ID` / `C_NO_CHANGES` / `C_NO_COMPONENT` / `C_FORBIDDEN_PATH` / `C_PATH_NOT_FOUND` / `C_VALIDATION` | 命令执行/场景校验失败；带 `path`/`op_index`/`details`（`C_VALIDATION` 的 `details` 为 `[{code,message,path?,hint?}]`；P2-2 材质 pattern 非法如 scale/colors/kind → `E008` + `materials.<id>.pattern.*`，前端在 `#material-form-error` / `#scene-error` / 系统行显示 `[E008] path — message`；`unlit` 非 bool → 真实后端 C_DESERIALIZE / mock E008，均回滚） |
| 500 | `E_ASSET_MISSING` / `E_INTERNAL` | 静态资源缺失 / 未预期异常（正常不触发） |

### 5.11 op 列表与校验（mock 镜像 `nx_commands` 子集；Scene 面板只用这些）

| `op` | 字段 | 规则 |
| --- | --- | --- |
| `spawn` | `id`, `entity` | id `[A-Za-z_][A-Za-z0-9_-]{0,63}`；已存在 `C_EXISTS`；结果场景须校验通过（如材质引用存在） |
| `delete` | `id` | 不存在 `C_MISSING` |
| `set` | `path`, `value` | 只能改**已存在**字段（点路径可进数组下标）；例外：P2-1 `runtime`、`entities.<id>.motion` 可**整体创建/替换**（对象）或 **`null` 移除**；P2-2 `materials.<id>.pattern` 可整体对象或 `null` 移除/重建，子路径 `pattern.kind`、`pattern.color_a`（整体或 `.0..3`）、`pattern.color_b`、`pattern.scale` 在缺失 pattern 时自动物化默认 Pattern；`materials.<id>.unlit` 可设 bool（缺失也可直接设）；`revision`/`version` 根路径 → `C_FORBIDDEN_PATH`；赋值后须通过校验（规则见下） |
| `set_transform` | `id`, `translation?`, `rotation_euler_deg?`, `scale?` | 至少一项（否则 422 `C_NO_CHANGES`）；向量 3 个有限数；实体不存在 `C_MISSING` |
| `set_light` | `id`, `color?`, `intensity?` | 至少一项；目标须有 light；intensity 有限 ≥0；color 3 个有限非负 |
| `set_material` | `material`, `base_color?`, `metallic?`, `roughness?`, `emissive?`, `pattern?`, `unlit?` | 至少一项（含 pattern/unlit；P2-2）；材质存在；base_color 4×[0,1]、metallic [0,1]、roughness (0,1]、emissive 3 个有限 ≥0；`pattern` 为对象（完整/部分字段，serde 默认补齐）或 `null` 移除；省略 pattern 表示不变（移除用 `set …pattern:null`）；`unlit` bool。非法 pattern → E008 `C_VALIDATION` + path；`unlit` 类型错 → 真实后端 C_DESERIALIZE，mock 视路径为 400 `C_PARSE`（set_material）或 422 `C_VALIDATION` E008（set …unlit） |
| `rename` | `id`, `name` | 实体存在；name 非空 |

场景校验（mock 子集）：`version=1`；revision 非负整数；`settings.width/height ∈ 1..=8192`；active_camera 存在且有 camera；
实体 id 合法、name 非空、tags 非空字符串；transform 向量 3 个有限数；**P2-2** `mesh.primitive ∈ {cube,sphere,plane,cylinder,cone,torus,capsule}`
（非法 → `C_VALIDATION` path `entities.<id>.mesh.primitive`）；mesh.material 引用存在；camera fov∈(0,180)、near>0、far>near；
light type∈{directional,point}、color 3 有限、intensity≥0；material 规则如上。**P2-1**：`runtime` 若存在须为对象，仅
`fps`（1..12 整数）、`duration_s`（1..4 有限数）、`loop`（布尔），无未知字段；`entity.motion` 若存在须为对象，仅
`spin_deg_per_s`（3 个有限数，|v| ≤ 3600）与 `orbit`（对象或 null：`center` 3 个有限数、`speed_deg_per_s` |v| ≤ 3600），
无未知字段。**P2-2 材质**：`unlit` 若存在须为 bool；`pattern` 若存在且非 null 须为对象，键仅 `kind/color_a/color_b/scale`，
`kind ∈ checker|stripes|grid|dots`（必填）、`color_a/color_b` 4 个 [0,1] 有限数（缺省用默认色）、`scale` 2..64 整数（缺省 8），
非法 → `C_VALIDATION` details `E008` + `materials.<id>.pattern.*`。非法 → 422 `C_VALIDATION`（details 含 `E008`/`E010`/`E011` 路径）+ 原子回滚。**不是**完整 nx_scene
（真实后端负责完整 schema）。

**前端降级（P1 后端 / 缺端点）**：`/api/scene` 缺失 → Scene 面板提示不可用、直接编辑/检查点禁用，其余照常；
`/api/models` 缺失 → 模型选择器仅显示 state.model 当前项，不弹错；`/api/usage` 缺失 → usage 块提示不可用；
`/api/checkpoint` 等 404 → 错误行显示，不崩；`can_redo` 缺省 → 重做禁用；`preview`/`media`/`outcome` 缺省按 §3 降级。

---

## 6. 接真实引擎（已联调）

真实后端 `engine/crates/nx_studio_server`（studio-backend，v2）已实现：
`GET /api/scene`、`POST /api/redo`、`POST /api/checkpoint`、`POST /api/restore`、`GET /api/models`、`POST /api/model`、
`GET /api/usage`、双 CAS `apply`（含 `expected_generation`）、按新分辨率重渲染 + `image_diff`、真实模型目录/usage 等；
并**直接服务本目录静态前端**。本前端未修改任何 Rust 文件。

**本轮实际联调（2026-12-17）**
1. 启动真实后端隔离实例：`nx-studio-server.exe --port 4186 --out-dir <studio>\.tmp-real-out --static-dir <studio>`（fresh，mock provider；未使用 `DEEPSEEK_API_KEY`），
   与 studio-backend 的 4180 实例及 `out/studio` 完全隔离；
2. 运行 studio-backend 随 crate 的 `browser-e2e.mjs http://127.0.0.1:4186`（`E2E_OUT_DIR` 指向本目录临时目录）：
   **`RESULT E2E pass=58 fail=0`**。覆盖：初始 4 区/场景事实/模型目录 5 项/状态（`engine · Rust`、`nx_scene 校验`）、提示→待审核
   （raw batch 含 expected_revision+expected_generation、diff、3 张图、PLAN OPS、transcript 含双守卫与 dry-run 预检）、
   接受（rev1/gen1、After 图、像素变化、历史）、undo/redo（rev0/gen2、rev1/gen3）、检查点 cp-1（rev0/gen4、标签）、
   提示 #2→接受（rev1/gen5）、restore（rev2/gen6、Hero Cube 回归、diff/像素）、再 undo/redo（rev1/gen7、rev2/gen8）、
   刷新后（rev0/gen10、redo 可用、检查点仍在、Before 图）以及 HTTP 侧 state/metrics/usage/log/checkpoint 对账；
   无 JS 异常、无 console error（timings：initial≈0.94s、apply_ui≈4.1s、restore_ui≈3.8s，取决于本机 Bevy 渲染）；
3. 另做真实后端下的 **Scene 直接编辑**一次性浏览器走查（23 条断言全部通过）：transform 平移 → After 图真实重渲染（640×360）；
   spawn 立方体；`set_material` steel roughness；`set materials` 新建 glass；settings 800×450 → **图片真实重渲染为 800×450**
   （`naturalWidth/naturalHeight=800/450`、summary 更新、像素变化）；新增相机 → `active_camera=camera_1` → 再切回 camera；
   复制/删除；外部 apply 后陈旧表单提交 → 409 `C_REVISION` → 错误显示、state/scene 刷新为 rev10/gen10、草稿丢弃重建、状态区错误码；
   无意外 JS/console 错误（仅这一次预期的 409）。

> live DeepSeek 模式（`DEEPSEEK_API_KEY`）未由本轮前端走查使用；studio-backend 的 README 记录了其 live v2 验证（38 条断言）。
> 真实后端后端仍可能继续演进（错误文案、`state.server.contract` 等）；前端只依赖 §5 的稳定字段/端点，联调时以两端 README 为准。
>
> **P2-1（persistence UI / runtime preview）联调结果**：真实后端 P2-1 落地后已复核：
> `GET /api/state.persistence` → 状态区 `自动保存：开` + state 文件名 + 最近保存时间（fresh `resumed_on_start:false`）；
> 同 `--state-file` 重启（不带 `--fresh`）→ `resumed_on_start:true`、`revision`/场景保留、`generation=0`、undo/redo 清空 →
> UI 顶部 `#resume-banner` + 状态区通知 + 控制台恰 1 条系统行（真实 server 7/7 断言，§7.7）。
> 运行时预览：真实 server + `demos/scenes/orbit-showcase.json` 的完整 UI 走查 **35/35**（§7.3/§7.7）；16 帧烘焙约 4–10 s。
>
> **P2-2 表现层（2026-12-18）联调结果**：Lead 重建 `nx-studio-server.exe`（2026-12-18 13:59:10，含 nx_scene 新
> primitive/pattern/unlit、nx_commands `set`、renderer、prompt 修复）后，隔离 4189 + `demos/scenes/pattern-gallery.json`
> （12 实体 / 7 材质 / 960×540）做真实 headless 走查 **26/26**（§7.8）：初始渲染；材质 `checker_floor` checker→dots +
> colors/scale → apply（`changed_materials=[checker_floor]`，`image_diff.changed_pixels=126592 ≈24.4%`，After PNG 变化）；
> `neon_sign` unlit off→on（`changed_pixels=12113`）；`+ 胶囊` spawn `capsule_1` + primitive 切换 capsule→torus；复制/删除；
> 服务端 E008 校验失败（`scale=99`）→ `#material-form-error` + `#scene-error` 显示 `[E008] materials.checker_floor.pattern.scale`，
> rev/gen 不动、页面回滚；无 JS 异常。另在最新二进制 + 当前前端重跑 studio-backend `browser-e2e.mjs`（minimal_scene，
> 隔离 4191）→ **`RESULT E2E pass=58 fail=0`**（旧流程不回归；4190 因 Node fetch 的 bad-port 名单不可用，改用 4191）。

---

## 7. 验证

环境：Windows 11 / PowerShell / Node **v24.15.0** / Chrome headless（`C:\Program Files\Google\Chrome\Application\chrome.exe`）。
本轮**只改** `engine/apps/studio/`（及允许的 `out/studio/verify/` 证据）；临时脚本/临时输出目录在收尾时删除；
P2-2 走查截图与证据保留在 `out/studio/verify/p22-*`（见 §7.8），相关后台进程已停止。

### 7.1 自动化冒烟（随包交付）

```powershell
cd engine/apps/studio
node smoke-test.mjs
# ... RESULT pass=234 fail=0
# Server stopped. (started on http://127.0.0.1:<随机空闲端口>)
```

`smoke-test.mjs` 自起随机端口 mock server（跑完停止），**234 条断言全过**。覆盖：静态/媒体/回退、state/scene v2 字段、
模型目录（ready / not_configured / interface_only / 未知 / 切换隔离 / 日志）、usage（prompt 计数、失败 attempts、state 对账）、
prompt 不改状态（batch 含 expected_revision+expected_generation、plan 双守卫、usage 累加）、apply（batch/direct、CAS rev→gen、
stale 409、空 ops、dry_run、原子回滚、嵌套 set、set_transform/set_light/set_material、整块 materials）、
undo/redo 多级（含空栈 409、apply 清 redo、redo 空栈）、checkpoint（创建/默认 label/元数据/FIFO 64/不改 rev-gen-undo）、
restore（前进 revision/递增 generation/内容回滚/可 undo/清 redo/未知 404/重复 restore）、模型切换不触碰场景、
`/api/usage` 与 `/api/state.usage` 一致、**persistence mock 形状（enabled:true / path / resumed_on_start:false / saved_at 当前 ISO /
note；编辑后仍 enabled 且未 resumed）**、**runtime（GET 形状 available:false / dirty:false / frames:[] / preview 422 E_NO_RUNTIME
且不改 state；`set runtime` + `set entities.<id>.motion` 整体对象 / null / 校验错误回滚 / diff.runtime_changed；mock 端点恒
available:false）**、**P2-2（spawn 4 新 primitive / set mesh.primitive 切换 / 非法 primitive 422；set pattern 整体对象 / 子路径 /
null / 缺失 materialize 默认；set unlit；set_material 可选 pattern+unlit / pattern:null；E008 校验 7 例 + 回滚 + 原子混合批；
changed_materials）**、405/404/路径穿越、最终一致性（rev 0 / 场景复原）。

### 7.2 mock 浏览器走查（headless Chrome + CDP；一次性脚本，未随包交付）

在 1440×900 与 390×844 下真实加载、点击、输入、截图；**93 条断言全过**，仅 4 条预期失败路径 console 记录
（2 次 409、离线 fetch 等），无未捕获异常。覆盖：
- 初始：在线、5 实体、默认选中 hero_cube、编辑器字段按实体类型出现、5 个模型选项（仅 mock 可选）、review 空态 + history、
  usage 0、模型目录 5 项及原因、状态无「引擎测试 未接入」等假文案；
- 直接编辑：transform 应用（rev0→1、gen+1、last-change「已应用场景编辑」、日志 apply、mock 不切图 + 说明）；
  6 种添加（cube/sphere/plane/directional/point/camera；camera 自动 active_camera）；复制/删除（两步确认、tags、相机清理）；
  材质编辑（steel roughness→0.4）、新建 glass、settings 800×450 + active_camera 切换；
- CAS 冲突：绕过 UI 外部 apply → 再提交表单 → `#scene-error` 显示 `expected revision …`、state/scene 刷新、草稿丢弃重建、
  `C_REVISION` 进「最近错误」；
- 提示→接受→撤销→重做：待审核（3 ops、diff、3 图、raw batch、双守卫、锁定状态）、接受（rev、After、像素/历史）、
  undo（redo 启用、场景恢复、`已撤销`）、redo（`已重做`）；
- 检查点：创建 milestone（rev/gen 不变、列表 cp-1、日志）、之后编辑、restore（rev 前进、内容复原、`已恢复检查点`）、
  列表仍在；模型切换：强制选 non-ready → 409 `E_MODEL_NOT_READY`、选择器复原、场景不变、错误可关闭；
- 离线/恢复：断网刷新 → 离线占位/场景面板离线提示/输入禁用/最近错误；恢复网络刷新 → 全部恢复；
- 移动 390×844：无横向溢出（scrollWidth=390）、四区顺序堆叠、Scene 面板位于 Viewport 下方（宽 354）、整页截屏检查。

走查截图属一次性验证产物，已删除；上述状态可由 `node server.mjs` + 示例提示 / Scene 面板直接复现。

### 7.3 真实后端联调结果

**v2 基础联调（上一轮）**：**58/58**（studio-backend 的 v2 browser E2E：提示/审核/接受/撤销/重做/检查点/恢复/刷新/HTTP 对账）
+ **23/23**（Scene 直接编辑 + 真实重渲染 800×450 + active_camera + 复制/删除 + 409 冲突）。无未捕获 JS 异常。
真实后端渲染耗时依本机 GPU/Bevy 子进程而定（apply≈3–6s，视操作与分辨率）；前端等待/锁定状态覆盖整个请求期。

**P2-1 runtime 真实后端走查（2026-12-17 晚；22:18:32 重建的 `nx-studio-server.exe` + runtime-renderer 22:17:24 修复）**：
`nx-studio-server.exe --port 4187 --fresh --state-file out\studio\verify\web-runtime-state.json
--out-dir out\studio\verify\web-runtime-out --scene demos\scenes\orbit-showcase.json`（隔离路径，mock provider）→
headless Chrome/CDP 一次性走查 **35 pass / 0 fail**，无 JS 异常 / console error（详见 §7.7）。关键结果：初始
`available=true / dirty=true / 16 帧`；Play → busy → POST preview（**~4.6 s**，`preview_ms≈4585`）→ 16 帧逐帧播放；
Pause / Step +1 / Reset frame 0 / loop 15→0 / apply 后 dirty 并重新烘焙 / motion 与 runtime 编辑 → apply → 再烘焙播放；
全部 motion 与 runtime 移除后 `available=false` 回静态播放。帧 `frame-000`/`frame-008` 为 640×360 PNG 且不同。

**旧 v2 E2E 回归（新二进制 + 最小场景）**：`browser-e2e.mjs http://127.0.0.1:4188` → **`RESULT E2E pass=58 fail=0`**；
runtime 不可用时旧 before/after 静态播放、提示/审核/检查点/恢复等全部保持通过。

### 7.4 端口 / 清理

- 4173 为无关 openmotion 服务（未触碰）；P2-1 轮 mock 用 4175、fake-runtime proxy 用 4176、真实 runtime 走查 4187（orbit-showcase）、
  v2 E2E 回归 4188；P2-2 轮 mock 用 4175、真实 pattern-gallery 走查 **4189**、旧 E2E 回归 **4191**（minimal_scene）——均为隔离实例，
  验证后已停止；临时 `--out-dir`/state-file/E2E 输出目录（`out/studio/verify/web-*`）、一次性 CDP 脚本与 mock 截图/日志均已删除；
  P2-2 验收截图与证据保留 `out/studio/verify/p22-*.png`、`p22-walkthrough-result.json`、`p22-e2e-regression.log`；
  注意 Node `fetch`（undici）把 4190 视为 bad port（`TypeError: fetch failed / bad port`），E2E 改用 4191（非前端/后端缺陷）；
- smoke-test 自起随机端口并自停；无残留监听/进程（仅 4173 无关服务）。

### 7.5 P2-1 配套 UI 走查（persistence / 恢复通知 / 外链；一次性 CDP 脚本，未随包交付）

headless Chrome + CDP，在 1440×900 与 390×844 下用 `Fetch` 响应拦截 `/api/state` 注入三种 `persistence` 状态；**28 条断言全过**，
无 JS 异常 / console error：

- **默认 mock**：`#persistence-block` 显示 `自动保存：开`、`out/studio/project_state.json`、`最近保存 <本地时间 YYYY-MM-DD HH:mm:ss>`
  （`title` 保留原始 ISO）、mock note（不落盘）；`data-available/true`、`data-resumed/false`；`#resume-banner` 隐藏、控制台无恢复行；
  桌面 1440×900 下块与页脚均可见，无横向溢出；
- **`resumed_on_start:true`（拦截注入）**：顶部 `#resume-banner` 显示「已从上次会话恢复：场景/检查点/用量保留；撤销/重做栈与
  generation 已重置。」；状态区同文案通知（`data-resumed=true`）+ 控制台**恰好 1 条**系统行（`persistence.resumed`）；
  显示本次服务端 generation（0，不沿用旧值）；点 `×` 后仅横幅隐藏、状态区通知仍在；随后刷新不再重复通知；
- **旧后端（拦截删除 `state.persistence`）**：`自动保存：不可用` + 「不可用（旧后端未提供 state.persistence）；不影响其他功能。」
  （`data-available=false`）；无横幅、无 `.alert-error`，场景列表/usage 等照常；无 console error；
- **`enabled:false` + `saved_at:null` + 长绝对路径（拦截注入）**：`自动保存：关`、路径折叠为 `…/out/studio/project_state.json`、
  `最近保存 尚未保存`、note 显示；无横幅；
- **移动端 390×844**：默认与 resumed 两态均无横向溢出（`scrollWidth=390`）；恢复横幅（高 47、right=390）、持久化块、页脚外链
  均在 390px 内；两外链的 `href`/`target=_blank`/`rel=noopener` 在桌面精确校验（`https://wmjxiaojun.github.io/nx-engine/`、
  `https://github.com/WmjXiaoJun/nx-engine`）。

> 真实后端 `state.persistence` 已复核（fresh + 重启恢复，§7.7）；上述拦截走查保留了 missing / disabled 等旧后端/边界状态的覆盖。

### 7.6 P2-1 运行时预览 UI 走查（Node mock + fake-runtime proxy；一次性 CDP 脚本，未随包交付）

（旧 22:06 二进制曾对 `orbit-showcase` 触发 Bevy point-light panic → 500 `E_RUNTIME_RENDER`；22:18:32 重建后真实烘焙已通过，
见 §7.3/§7.7。）本小节保留 **Node mock + 临时 fake-runtime proxy（:4176）** 的离线走查：proxy 模拟 `/api/runtime`、`/api/runtime/preview`、
`/files/preview/frame-NNN.png`（复用 `nx_demo` 三张图循环作假帧），其余请求代理到 Node mock（`set runtime` / `set motion` 由
mock 真正校验/存储）。**44 条断言全过**，无意外 JS 异常/console error（仅错误路径模拟的 500/422/404）：

- 初始 minimal 场景 `available:false`：bar/单步隐藏，Play 仍是旧静态 before/after 占位（label 暂停/播放、playing 切换）；
- 设置 tab 启用 runtime（fps 8 / 2 s / loop）→ apply → `GET /api/runtime available=true, dirty=true, frames=[]` →
  bar 显示 `frame 0 / 16 · t 0.00 s · 8 fps · loop` +「尚未烘焙」；单步按钮出现；
- Play：`渲染中…` busy（bar「渲染运行预览…」、play/step 禁用、场景锁提示）→ POST preview → 预加载帧 → 按 8 fps 逐帧播放
  （frame 3→6 变化；`RUNTIME PREVIEW · 烘焙帧 k/16`、mode RUNTIME、源 `files/preview/frame-NNN.png`、图片正常加载）；
- Pause 停在当前帧；Step 恰好 +1 帧；Reset 回 frame 0；loop 从 frame 15 回绕到 0 且仍播放；
- 场景 apply 编辑 → runtime dirty：停播、退出 runtime 视图、bar「失效 — 重新烘焙」；再 Play 重新 POST preview 并播放；
- Motion 编辑：`hero_cube` 启用 motion、spin Y=90、orbit speed=90 → apply → 场景
  `motion={spin_deg_per_s:[0,90,0],orbit:{center:[0,0,0],speed_deg_per_s:90}}`、diff 含 `hero_cube` + runtime「无变化」、
  dirty → Play 重新烘焙播放；
- Runtime 编辑：fps 6 / duration 1.5 / loop=false → apply → 场景 runtime 更新、frame_count 9、info
  `frame 0 / 9 · t 0.00 s · 6 fps · once`；播放到 frame 8 自动停止（label 播放）；末帧 Step 保持；再 Play 从 frame 0 重启；
- 移除 runtime（motion 仍在）→ 仍 available（默认 8 fps / 2 s / loop、16 帧、dirty）；再移除 motion → available:false、
  bar/step 隐藏、Play 回静态；
- 错误：preview 500 → `E_RUNTIME_RENDER`（bar + 状态区「最近错误」+ 系统行，不崩，busy 复位，Play 可重试）；preview 422 →
  `E_NO_RUNTIME`；模拟 frame-005 404 → `E_FRAME_LOAD`（bar + 状态区提示、停播、退出 runtime 视图）；清除故障后 Play
  重新 POST 烘焙成功；
- 移动 390×844：runtime bar 换行、单步按钮/信息均在 390px 内，无横向溢出。

### 7.7 真实后端运行时预览 + 持久化恢复走查（最终，一次性 CDP 脚本，未随包交付）

**A. orbit-showcase runtime（35/35，无 JS 异常/console error）**——隔离 4187 实例（上节配置；未触碰 studio-backend 的 out/state）：

- **初始**：`/api/runtime` → `available=true, dirty=true, rendered=false, frames=[], fps=8, duration_s=2, loop=true, frame_count=16,
  rendered_revision=null, preview_ms=null`；`/api/state` rev0/gen0、`scene_summary.title='Orbit Showcase'`；
  `state.persistence` enabled/not resumed/saved_at；UI `#runtime-bar` 可见、`#runtime-step-btn` 可见、info
  `frame 0 / 16 · t 0.00 s · 8 fps · loop`、msg「尚未烘焙」、source `files/before.png`、transport「待烘焙」；**P2-1 持久化块**
  显示 `自动保存：开` + `…/studio/verify/web-runtime-state.json` + 本地保存时间（fresh，`data-resumed=false`，无恢复横幅）；
- **Play → preview → 播放**：点 Play 后 `#play-label`=`渲染中…`、bar「渲染运行预览…」、play/step 禁用、场景锁提示；
  POST preview 约 **4.6 s**（`preview_ms≈4585.51`）→ 16 个帧 URL；按 8 fps 播放（实测 frame 2→6 变化；source
  `files/preview/frame-006.png`）；mode `RUNTIME`、图片 640×360、overlay `RUNTIME PREVIEW · 烘焙帧 …`、`#playing-chip` 可见；
  `state.revision/generation` 仍 0/0、无 checkpoint（preview 不改场景）；`/files/preview/frame-000.png` 与 `frame-008.png`
  为 640×360 PNG 且字节不同（98663 B / 100171 B）；
- **Pause**：600 ms 后仍停在同一帧（frame 7），runtime 视图保持，msg「已烘焙 · … · 暂停于 frame 7」；
  **Step**：恰 +1 帧（两次）；**Reset**：回 frame 0、info `frame 0 / 16 · t 0.00 s · 8 fps · loop`；
  **Loop**：frame 15 回绕到 frame 0..2 且仍播放；
- **场景编辑 → dirty → 重新烘焙**：`hero_cube.translation[0]=0.5` apply → rev1/gen1；`/api/runtime` →
  `available=true, dirty=true, rendered=false, frames=[], rendered_revision=0`（旧元数据保留）；UI 停止并退出 runtime 视图、
  静态 `files/after.png`、bar「重新烘焙」；Play → 再次 POST → `rendered_revision=1`、`rendered_generation=1`、播放新帧；
- **Motion 编辑 → apply → 播放**：`hero_cube` inspector 显示 `motion-enabled=true, spin Y=90`；改 spin Y 为 180 → apply rev2/gen2
  → `scene.entities.hero_cube.motion = {spin_deg_per_s:[0,180,0]}`（整体对象 set，原 orbit 不写入即移除）；diff 含 `hero_cube`，
  runtime dirty；Play 再次烘焙（`rendered_revision=2`）并播放；
- **Runtime 编辑 → apply → 播放**：inspector 初始 fps 8 / 2 s / loop on；改 fps 6、duration 1.5、loop off → apply rev3/gen3 →
  `scene.runtime={fps:6,duration_s:1.5,loop:false}`、`/api/runtime frame_count=9 / loop=false`、dirty；UI info
  `frame 0 / 9 · t 0.00 s · 6 fps · once`；Play 烘焙 9 帧 → 播到 frame 8 自动停止（`playing=false`、label 播放、info frame 8/9）；
  末帧 Step 保持 frame 8；再 Play 从 frame 0 重启；
- **移除路径（真实 orbit 多 motion 实体）**：取消 runtime → apply rev4：`scene.runtime` 移除，但 camera/ice_cube/lantern/
  steel_sphere/hero_cube 仍有 motion → 仍 `available=true`（默认 8 fps / 2 s / loop / 16 帧、dirty）；取消 `hero_cube.motion`
  → apply rev5：仍 available（剩 camera/ice_cube/lantern/steel_sphere）；依次取消这 4 个实体的 motion（rev6..9）→
  `available=false, reason="scene has no runtime or motion"`、bar/step 隐藏、Play 回静态 before/after toggle；
- 全程无 JS 异常 / console error。

**B. 持久化恢复（真实 server；7/7）**——停 4187 后**不带 `--fresh`** 用同一 `--state-file` 重启（场景 rev9 已自动保存）：

- `/api/state`：`revision=9`（保留）、`generation=0`（归 0）、`resumed_on_start=true`、`undo_depth=0`、`can_undo=false`、
  `can_redo=false`、`saved_at` 保留；`/api/scene` 场景恢复（`hero_cube.translation[0]=0.5`、无 runtime/motion → runtime
  `available=false`）；log 保留（23 条）；
- UI：顶部 `#resume-banner` 可见，文案「已从上次会话恢复：场景/检查点/用量保留；撤销/重做栈与 generation 已重置。」；
  状态区 `PERSISTENCE` 块显示 `自动保存：开`、`…/studio/verify/web-runtime-state.json`、本地保存时间、`已从上次会话恢复` +
  同一通知；`generation 0` / `撤销栈 0`；控制台恰 1 条恢复系统行；Hero Cube 与 translation x=0.5 恢复；无 JS 异常 / console error。

> 另：studio-backend 自测 `scripts/runtime-smoke.ps1` → **62/62**（16 帧 16 个不同 sha256、640×360、preview ~4.65 s、apply 后
> dirty/旧帧 404、checkpoint 保持有效、undo/redo/restore 失效、重启后 available/dirty/frames 空、minimal available=false/422）。
> runtime-renderer 提醒：orbit-showcase 的相机 spin 方向可能使中段帧多为地面/背景（demo 数据问题，已报给 Lead；帧数/hash/API 正常）。

### 7.8 P2-2 真实后端 pattern-gallery + Node mock 走查（2026-12-18；一次性 CDP 脚本，未随包交付）

**A. 真实后端（26/26，无意外 JS 异常/console error）**——`nx-studio-server.exe` **2026-12-18 13:59:10** 重建（Lead 构建；
含新 nx_scene primitive/pattern/unlit、nx_commands `set`、renderer、prompt 修复）；隔离 `:4189`：
`nx-studio-server.exe --port 4189 --fresh --state-file out\studio\verify\web-p22-state.json --out-dir out\studio\verify\web-p22-out
--scene demos\scenes\pattern-gallery.json`（mock provider，未用 key）。证据：`out/studio/verify/p22-walkthrough-result.json`；
截图：`p22-01-initial-pattern-gallery.png`、`p22-02-pattern-dots-after.png`、`p22-03-new-primitive-after.png`、`p22-04-e008-error.png`。

- **初始**：`/api/state` rev0/gen0、title `Pattern Gallery`、960×540、12 实体 / 7 材质；`/api/scene` 含 torus/cone/capsule/cylinder、
  `checker_floor.pattern = checker/12`、`neon_sign.unlit=true` + stripes/5；`/api/runtime available=false`（无 motion/runtime）→
  静态回退：bar/step 隐藏、transport「静态图对」；Play/Pause 旧静态切换正常、无 runtime bar；Before/After PNG 960×540；
  材质列表 7 行，副标题含 `pattern:checker`、`pattern:stripes · unlit`；添加按钮 10 个；ring 的 mesh.primitive 下拉 7 值（torus）。
- **材质 pattern 改色/kind/scale**：`checker_floor` inspector 初值（pattern on / checker / 12 / color_a[0]=0.17 / color_b[0]=0.085 / unlit off）；
  改 **checker→dots**、color_a `[0.32,0.16,0.42,1]`、color_b `[0.05,0.09,0.14,1]`、scale **6** → 1 op（`应用更改 (1)`）apply → **rev1/gen1**；
  `POST /api/apply` 响应 `diff.changed_materials=['checker_floor']`、`image_diff {width:960,height:540,changed_pixels:126592,
  changed_ratio:0.2442,mean_abs_error:6.675}`；Before/After PNG 均 960×540，After sha `729086c1…→a771a5f4…`（字节 257697→261657）；
  UI `AFTER` / `files/after.png` 重新加载、editor 保留 dots/6、行副标题 `pattern:dots`；截图 `p22-02`。
- **unlit 开关（neon_sign）**：初值 unlit checked / stripes / 5；取消 unlit → apply rev2/gen2：`materials.neon_sign.unlit` 在 JSON 中
  省略（false；skip_serializing_if），pattern stripes 保留；`changed_materials=['neon_sign']`、`image_diff.changed_pixels=12113`；
  After sha `25bb4ba5…`（与 rev1 不同），行副标题去 `unlit`；再勾选 → rev3/gen3：unlit true、`changed_pixels=12113`、After sha 回到
  `a771a5f4…`（与 rev1 相同，确定性渲染）；`unlit=false` 的省略语义已由 UI 正确处理（material.unlit !== true）。
- **新 primitive 添加/切换 → 真实渲染**：`+ 胶囊` → spawn **`capsule_1`**（原 id `capsule` 已存在；primitive capsule、优先材质
  `dots_violet`；`added_entities=[capsule_1]`、`changed_pixels=5622`、After sha `762db966…`）；`mesh.primitive` 下拉 capsule→**torus**
  → apply rev5：`capsule_1.mesh.primitive='torus'`、材质保留、`changed_entities=[capsule_1]`、`changed_pixels=7171`、After
  `164d29fa…`；`复制` → rev6 `capsule_1_copy`（primitive torus、tags 含 copy）；`删除`（两次确认）→ rev7 移除、`removed_entities=
  [capsule_1_copy]`；因复制与原件完全重叠（像素等价），删除后 `image_diff.changed_pixels=0` 且 After sha 精确回到 rev5 的
  `164d29fa…`（确定性渲染；capsule_1 保留）。
- **服务端 E008 校验 + 回滚**：对 `checker_floor` 改 scale 7，并在页面 fetch 中把提交的 pattern.scale 注入为 99（客户端校验通过、
  服务端拒绝）→ `422 C_VALIDATION`，`#material-form-error` 与 `#scene-error` 均显示
  `[E008] pattern.scale must be in 2..=64, got 99 at materials.checker_floor.pattern.scale`（+ details）；state rev/gen 仍 **7/7**、
  scene `pattern.scale` 仍 6、After PNG hash 未变（回滚）；Reset 后表单回 6 / 错误隐藏；仅 1 条注入的 422 resource error，无 JS 异常。
- 另检查 `set_material`/pattern 整体/子路径由 smoke 172 覆盖（mock 与真实 nx_commands 语义一致）；真实后端 `set` 子路径 API 由
  nx_commands 测试 `visual_set.rs` 覆盖（core-fixes）。

**B. Node mock UI 走查（28/28，1440×900 + 390×844）**（mock + 一次性 CDP；无意外 JS/console 错误，仅注入 1 次 422）：

- 10 个添加按钮（旧 6 + 新 4 文案 `+ 圆柱/+ 圆锥/+ 圆环/+ 胶囊`）、`mesh.primitive` 7 值；`+ 圆柱`/`+ 圆锥`/`+ 圆环`/`+ 胶囊`
  spawn（默认 mock 材质按优先表：圆柱→steel、圆锥→steel、圆环→red_metal、胶囊→steel；缺 prefs 则首个材质）；
- 复制新 primitive 实体保留 mesh（`capsule_copy`）→ 下拉切 `torus` → apply → 删除，全部接受；
- 材质 `steel`：初始 pattern 关/默认 checker、8、默认色；改 kind 自动勾选启用 pattern；dots + colors + scale 5 → apply（1 op，
  `set materials.steel.pattern` 整体对象）；unlit 开 → apply（`set …unlit` true，pattern 保留）；kind+color+scale+unlit off 同时改 →
  `应用更改 (2)`（pattern + unlit 两个 op）；取消启用 → `pattern:null`（属性移除）；缺失 pattern 时改 kind 自动启用并物化默认
  `grid/8/默认色`；行副标题 `pattern:dots` / `unlit` 同步；
- 新建材质 `wave_metal`：pattern kind stripes + color_a[0]=0.3 + color_b[2]=0.8 + scale 6 + unlit → 整块 `set materials` 创建成功
  （默认 MATERIAL + pattern + unlit）；cell 校验：scale 1 → `#new-material-error`、`pattern.scale 必须是 2..64 的整数`、不请求；
- 已有材质：scale 70 → `#material-form-error`（不请求、rev 不变）；注入服务端 scale 99 → `E008` + `materials.wave_metal.pattern.scale`
  + `#scene-error`、rev/场景不变、reset 还原；移动 390×844 materials + pattern 控件无横向溢出（inputs=12）。

**C. 旧流程回归**：最新二进制 + minimal_scene（隔离 `:4191`，`E2E_OUT_DIR` 隔离）重跑 studio-backend `browser-e2e.mjs` →
**`RESULT E2E pass=58 fail=0`**（提示→审核→接受→undo/redo→checkpoint→restore→刷新/HTTP 对账；timings initial≈0.89s、apply≈3.36s）；
日志保留 `out/studio/verify/p22-e2e-regression.log`。首次在 `:4190` 尝试时 E2E 在 checkpoint 后 Node fetch 报 `TypeError: fetch failed`
——诊断为 Node undici 的 bad-port 名单（4190 ManageSieve），换 4191 后 58/58；与前端/后端无关。

---

## 8. 已知限制与缺口

1. **Node mock 无渲染器**：场景编辑 / 分辨率修改不会重渲染演示图（始终是 `nx_demo` 的 before/after/diff）；`image_diff` 为 `null`；
   真实后端才有真实重渲染与像素指标。mock 下前端不切 After 以避免把演示对误当编辑结果（除 prompt 接受 / rev0 undo）。
   **运行时预览同理**：Node mock 恒 `available:false`、preview 422；motion/runtime 只能保存场景数据，不能烘焙帧。真实预览需
   `nx-studio-server` + 有 runtime/motion 的场景（如 `demos/scenes/orbit-showcase.json`）；烘焙是离线序列帧（非实时 60fps），
   帧不持久化，场景改动/重启后需重新 preview（单次 16 帧在 debug/Bevy 下可能需数十秒）。
   **P2-2 同理**：Node mock 可编辑/校验新 primitive、pattern、unlit 并保存场景 JSON，但**不重渲染**（After 仍是演示对）；
   pattern 纹理/新 primitive 几何的真实渲染需 ≥2026-12-18 13:59 的真实后端 + `demos/scenes/pattern-gallery.json`。
2. **Node mock 无真实 LLM**：仅 `mock` ready（固定 warm_light 批），无 live provider、无 token 计数（全 0）、无工具错误回喂/重试、
   无 streaming（客户端 ~150ms 分步回放）；DeepSeek live 需真实后端 + `DEEPSEEK_API_KEY`（本轮未由前端走查使用）；
   local ×2 为 `interface_only` 占位（不可切换）。
3. **内存态**：Node mock 重启即回到示例场景（检查点/日志/usage/undo/redo 清空）；待审核批次、对话、表单草稿、视图模式不持久化；
   无多用户/协作/并发锁（仅单进程 + 请求内 CAS）。
4. **校验**：mock 只是形状/场景子集（§5.11），不是完整 `nx_scene`（未知字段、`file:line:col` 等以真实后端为准）；
   真实后端完整校验由 `nx_commands`/`nx_scene` 负责。
5. **历史容量**：mock undo 128 / checkpoint 64 FIFO（真实后端以其 README 为准）；无分支/命名版本；恢复是「前进式」新 revision。
6. **没有**：文件级/行级文本 diff、受影响测试/评测、审核评论、trace/explain、GPU/显存/推理耗时、构建状态、实时视口/相机轨道、
   资产上传/搜索、权限档（只读/建议/确认/自动）与鉴权、CSP、Gateway/预算/限流；`requires_review:false` 会被前端明确拒绝。
7. **布局**：固定四区（无 dock/tab/主题）；Scene 面板在移动端位于 Viewport 下方；窄屏只重排不隐藏功能；
   表单区/历史区较长时需滚动（实体列表限高、编辑器在下方；审核区/状态区独立滚动）。
8. **联调边界**：`nx-studio-server` 由 studio-backend 维护，可能继续演进；本轮以 2026-12-17 的 v2 实现与 58 条 E2E 为准。
   真实后端 `state.server.contract` 可能仍写 `studio-v0`（前端不依赖该字段）。
9. **P2-1 持久化 / 运行时联调结论（已复核，§7.7）**：真实 `nx-studio-server` 的 `state.persistence`（fresh + 重启恢复）与
   runtime 预览全流程均已用 22:18:32 重建后的二进制走查通过；但需注意后端语义：重启恢复保留场景/revision/检查点/usage/日志、
   **generation 归 0、undo/redo 清空**（UI 只在 `resumed_on_start=true` 时提示）；runtime 帧不持久化（重启后 available 可能仍
   true 但 dirty、frames=[]、需重新烘焙）；`orbit-showcase` 相机 spin 方向可能使中段帧多为地面/背景（demo 数据，已报 Lead）。
   Node mock 的 persistence 只是模拟（不写盘，重启不恢复，`resumed_on_start` 恒 false），runtime 恒不可用。
10. **P2-2 表现层边界（已复核，§7.8）**：pattern 仅 4 种程序化 kind（checker/stripes/grid/dots），scale 整数 2..64（UV 每轴单元数），
    color_a/b RGBA 0–1；纹理与 `base_color` 相乘（精确 pattern 色需 base_color=[1,1,1,1]）；pattern UV 依赖 mesh UV（新 primitive 的
    圆柱/圆锥/圆环/胶囊按 renderer 的 UV 映射）。`unlit=false` 在真实 nx_scene JSON 中省略（`skip_serializing_if`），UI 以
    `material.unlit === true` 判断；pattern/unlit 变更走 `set` 子路径/整体对象（`set_material` 的 pattern 省略=不变，移除用 `null`）。
    真实后端渲染有随机/确定性差异边界：匹配“像素等价”的变更（完全重叠的复制/删除）`image_diff.changed_pixels` 可为 0；以
    `diff`（removed/added/changed）与 After hash 对照判断。新 primitive 的默认材质按 §3.2 优先表；pattern-gallery 是 960×540 宽屏，
    复杂纹理渲染耗时以本机 GPU 为准（本轮 apply 约 3.0–3.3 s）。`set_material`/pattern 子路径等 nx_commands 语义由 core-fixes 的
    `visual_set.rs` 覆盖；本轮只改 apps/studio，未改 server/crates/demos，也未运行 cargo。

---

## 9. 设计取舍

- **四区固定 + 轻量 Scene 面板**：不做通用编辑器框架；Scene 面板只覆盖 v2 契约的标准 ops（实体/材质/设置），
  不引入 gizmo/时间线/材质图；表单是受控的「ops 生成器」，不是第二套状态模型。
- **服务端权威 + 显式冲突**：revision 与 generation 都交给服务端 CAS；表单提交始终带当前 `/api/scene` 的 rev+gen；
  409 时刷新并丢弃过期草稿且明确提示，不静默覆盖。`pending` 只是浏览器草稿；刷新不提交。
- **不 pretend**：模型徽标/状态/校验模式/渲染来源/usage/服务端模式全部来自服务端字段；mock server 或 mock provider 才显示 `MOCK`；
  不再有 P1 的固定 `MOCK` 徽标、写死「mock 规划器」提示/typing、`引擎测试 未接入`、`演示占位 · 未连接运行时` 等假文案；
  本地模型明确 `interface_only` + 原因；mock 渲染限制在 Scene 面板/审核空态明确说明。
- **失败可见且可恢复**：表单校验内联错误（不发请求）；非冲突服务端失败保留表单草稿；冲突/离线/模型错误在触发处与状态区显示稳定 code；
  不吞 pending、不清用户输入（prompt 失败保留文本）。
- **零依赖、零构建**：`fetch` + 原生 DOM；`server.mjs` 仅 Node 内置模块；真实后端直接托管这 3 个静态文件。
- **兼容降级**：P1 后端（无 v2 端点）仍能加载/提示/审核/undo；v2 能力按端点存在性自动启用（§5.11）。
- **持久化提示不 pretend**：`persistence` 缺失就显示「不可用 / 旧后端」，不假装已开启；`resumed_on_start` 只在后端给 true 时出现
  横幅/通知，文案明确「撤销/重做栈与 generation 已重置」，不沿用旧 generation；mock 的模拟值在 note 中明示不落盘。
- **安全基线**：mock 只绑回环、静态白名单、API 错误不泄堆栈（`STUDIO_DEBUG=1` 除外）、动态文本一律 `textContent`（不拼 `innerHTML`，
  图标用内置 SVG 常量 + `innerHTML` 仅用于常量）、`files` 只接受同源路径；无鉴权仅本机演示。

---

## 10. 与 `DESIGN_V3.md` §4 对照（v2 更新）

| §4 要求 | 本实现（v2） | 说明 |
| --- | --- | --- |
| 视口/运行：播放、相机、点选、画面/序列帧 | before/after/diff + 静态图对播放/重置；Scene 面板可直接选实体/相机/light 并编辑；真实后端按 revision 重渲染 | 实时运行时/相机轨道/点选拾取/序列帧仍未接；播放是静态图对 |
| 提示/控制台：输入框、计划与工具调用、上下文 | 输入框 + 计划分步回放 + `apply` tool_call（双守卫）+ 模型选择器 + 模型目录 | 仍是 HTTP 一次性 JSON + 客户端回放，无 SSE/WS 流式；无上下文选择器/代码粘贴 |
| 变更审核：diff + 画面 + 接受/拒绝/回滚/检查点/历史/审计 | SceneDiff + 3 图 + ops/raw batch + 接受/拒绝 + undo/redo + 检查点创建/恢复 + 历史/最近变更/像素指标 + 日志；直接编辑也走审核式 apply | 仍无文件级/行级文本 diff、受影响测试、分支、评论 |
| 状态：错误/日志/统计/测试/模型/显存/构建 | revision+generation、错误、日志、applies/undos/redos/restores/耗时、usage、模型目录/当前、自检（API/渲染/校验/服务端）、P2-1 持久化（自动保存/状态文件/最近保存/恢复提示） | GPU/显存/推理耗时、构建/测试评测、trace 仍未接（未假装有） |
| 网页应用、轻量、独立于引擎核心 | 纯静态前端 + Node 内置 mock；真实后端直接托管同一静态目录；无构建/无 npm 依赖 | 符合「删掉 Studio 不影响引擎构建/运行」；本任务未改 Rust |
| 不做停靠/多窗口/主题/插件面板/定制编辑器 | 未做（固定四区 + 单一深色主题 + 轻量 Scene 面板） | — |

---

## 11. 版本记录（P1 → v2）

**新增**
- 布局：Viewport 内 Scene 面板（实体 / 材质 / 设置 tabs、搜索/类型筛选、6 种添加、编辑器、复制/删除、材质新建/编辑、
  width/height/active_camera）；顶栏动态模型徽标；提示区模型选择器；审核区 History/检查点/最近变更；状态区 generation、usage、完整模型目录、
  redos/restores 指标。
- 后端 v2（mock 与真实后端）：`/api/scene`、`/api/redo`、`/api/checkpoint`、`/api/restore`、`/api/models`、`/api/model`、`/api/usage`；
  `generation` + `expected_generation` 双 CAS；`checkpoints`/`usage`/`metrics.redos/restores`；模型目录与切换；usage 统计；
  prompt 批带 `expected_generation`、plan 双守卫；真实后端按新分辨率重渲染/`image_diff`。
- 前端：直接编辑 ops 生成与客户端校验；冲突刷新/错误内联/表单草稿保留；redo；检查点创建/恢复；模型切换与禁用原因；
  usage 块；历史/最近变更像素指标；图片 nonce 重载；mock 不误导切图；离线/恢复与移动端适配 v2 面板。
- 文案：移除 P1 硬编码 `MOCK` 顶栏徽标、写死「mock 规划器」提示/typing/「未接入」「演示占位·未连接运行时」等；
  改为服务端字段驱动（mock provider/server 时仍明确标注）。

**保留 / 兼容**
- P1 四区 / 既有选择器（`#conn-label`、`#scene-name`、`#viewport-rev-chip`、`#viewport-media-chip`、
  `#viewport-source-label`、`#scene-meta`、`#review-body`、`#accept-btn`、`#undo-btn`、`#status-body`、`.plan-item`、`.tool-call`、
  `#review-body .shot`、`#review-status-chip` 等）；P1 的提示/审核/undo 语义；静态白名单 4 文件；P1 后端缺 v2 端点时优雅降级。
- `smoke-test.mjs` 由 56 条 → **141 条**（v2 全量）→ **144 条**（P2-1 persistence）→ **158 条**（P2-1 runtime/motion）→ **172 条**（P2-2 primitive/pattern/unlit）→ **199 条**（P2-2 属性动画）→ **234 条**（P2-2 模型资产）。

**验证记录（v2 轮，P2-1 之前）**
- `node smoke-test.mjs` → 141 pass / 0 fail；
- mock headless 浏览器走查（桌面 + 390×844 移动）→ 93 pass / 0 fail（4 条预期失败路径 console）；
- 真实 `nx-studio-server` v2 联调：其 `browser-e2e.mjs` → **58 pass / 0 fail**；
  Scene 直接编辑一次性走查 → 23 pass / 0 fail（含真实渲染 800×450、active_camera、复制/删除、409 冲突）。

**P2-1 配套 UI（后续小改，2026-12-17 晚）**
- 状态区 `PERSISTENCE / 持久化`（`#persistence-block`）：`自动保存：开/关`、状态文件短路径、最近保存本地时间、note、
  `resumed_on_start` 通知块；字段缺失 → `自动保存：不可用` / 旧后端提示；`#app[data-resumed]` 同步。
- 顶部 `#resume-banner` 恢复通知（可关闭；控制台一次性系统行 `persistence.resumed`；generation 用本次服务端值）；
  页脚 `#link-demos` / `#link-github` 外链（`target=_blank`、`rel=noopener`）。
- Node mock `state.persistence`（enabled true / path `out/studio/project_state.json` / resumed_on_start false / saved_at 当前 ISO / note）；
  `smoke-test.mjs` 141 → **144 条**（+3 persistence 断言，仍全过）。
- 验证：P2-1 UI 走查 **28 pass / 0 fail**（默认 mock、拦截 resumed、missing、disabled+null、移动端两态）；真实后端
  `state.persistence` fresh + 重启恢复（`resumed_on_start=true` 横幅/状态/控制台行、generation 0、undo 清空）已复核（7/7，§7.7）。

**P2-1 运行时预览 UI（第三轮，2026-12-17 晚）**
- Viewport 运行时预览：`GET /api/runtime` → available 时 Play/Pause（必要时先 POST `/api/runtime/preview`，busy `渲染中…`）/
  Step（`#runtime-step-btn`）/ Reset（`#reset-view-btn` 回 frame 0）/ 帧预加载 / fps 播放 / loop / once 停止 / 重播 /
  `#runtime-bar`（`RUNTIME PREVIEW（烘焙帧）`、`frame k / N · t s · fps · loop`、状态/错误）/ `RUNTIME` 模式与源标签；
  unavailable → 保留旧静态 before/after 播放；场景变更 dirty → 停播、退出、提示重新烘焙；token + rev/gen 竞态保护；
  错误 E_NO_RUNTIME / E_RUNTIME_RENDER / E_FRAME_LOAD / E_RUNTIME_STALE 不崩且可重试。
- Scene 面板：实体 Motion（启用/移除、spin xyz、orbit 开关+center+speed → 整体 `set entities.<id>.motion` 对象/null）；
  设置 Runtime（启用/移除、fps 1..12、duration_s 1..4、loop → 整体 `set runtime` 对象/null）；输入自动勾选启用；
  客户端校验 + 后端结构化错误；diff 增加 runtime 行（`runtime_changed`）。
- Node mock：`/api/runtime`（available:false 形状，按场景/默认给出 fps/duration/loop/frame_count）、`/api/runtime/preview`
  → 422 `E_NO_RUNTIME`；`set runtime` / `set entities.<id>.motion` 支持（校验、null 移除、`runtime_changed`）但无帧渲染器。
- smoke `144 → 158`（+14 runtime/motion/preview 断言）；runtime UI 走查 **44 pass / 0 fail**（mock + fake-runtime proxy，§7.6）。
- 真实后端（22:18:32 重建二进制 + orbit-showcase 隔离 4187）：runtime UI 走查 **35 pass / 0 fail**（§7.7；preview ≈4.6 s / 16 帧、
  播放/暂停/单步/重置/loop/once/apply dirty→重新烘焙/motion+runtime 编辑→apply→播放/移除全部 motion→不可用）；
  真实持久化恢复 **7/7**；新二进制 + minimal_scene 重跑 `browser-e2e.mjs` → **58 pass / 0 fail**（旧 E2E 回归）。

**P2-2 表现层 UI（第四轮，2026-12-18）**
- 新 primitive：Scene 「添加」旧 6 + 新 4（`+ 圆柱/+ 圆锥/+ 圆环/+ 胶囊`，`data-add-kind=cylinder|cone|torus|capsule`）；spawn 默认
  transform / cast_shadow / 材质优先表（pattern-gallery 命中 stripes_coral/grid_teal/dots_violet，否则首个材质）；`mesh.primitive`
  下拉 7 值（cube/sphere/plane/cylinder/cone/torus/capsule）；复制保留完整 mesh、删除/切换照旧。
- 材质 Pattern/Unlit：材质编辑器 `PATTERN / UNLIT`（启用/移除、kind 4 值、color_a/b RGBA×4、scale 2..64、unlit）；输入自动
  勾选启用；应用时 pattern 整体 `set materials.<id>.pattern` 对象 / null，unlit `set materials.<id>.unlit` bool（base 字段仍
  `set_material`）；新建材质表单带 pattern kind/colors/scale + unlit 并整块进 `set materials`；行副标题 pattern:kind/unlit +
  渐变 swatch；客户端校验 + 服务端 `C_VALIDATION` details `[E008] path — message` 双处显示（`#material-form-error` + `#scene-error`）
  与回滚；apply 成功消息按实际 op 类型显示（`pattern` / `unlit` / `set_material`）。
- Node mock：新 primitive 校验；`set materials.<id>.pattern` 整体/子路径（kind/color_a/b 整体或元素/scale）/null/缺失物化默认；
  `.unlit`；`set_material` 可选 pattern/unlit（含 pattern:null）；`changed_materials`；E008 校验 + 原子回滚；默认场景无 pattern 材质
  （可手动启用或新建）。smoke `158 → 172`（+14 P2-2 断言）。
- 验证：mock CDP 走查 **28/28**；真实后端（13:59:10 重建）+ `demos/scenes/pattern-gallery.json`（隔离 4189）CDP 走查 **26/26**
  （图案 dots 改色/scale → After 真实变化、unlit off/on、`+ 胶囊`/primitive 切换、复制/删除、E008 回滚）；旧 `browser-e2e.mjs`
  → **58/58**（隔离 4191）。截图/证据保留 `out/studio/verify/p22-*`（§7.8）。

---

*文档随 `engine/apps/studio` v2 实现同步更新（2026-12-18）；真实后端细节以 `engine/crates/nx_studio_server/README.md` 为准。*
