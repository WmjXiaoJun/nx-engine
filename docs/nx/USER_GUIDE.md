# NX Studio v2 使用指南 —— 你能操作、能看效果的部分

> 一句话：在 `engine` 目录运行 `.\start-studio.ps1`，浏览器打开 `http://127.0.0.1:4180/`，即可**直接改场景**或**用自然语言让 DeepSeek 改场景**，看到 before/after/diff、撤销/重做/检查点、模型与用量。

**在线 Demo（无需安装）：** <https://wmjxiaojun.github.io/nx-engine/> · [demos/README](../demos/README.md) · **GitHub：** <https://github.com/WmjXiaoJun/nx-engine>（`demos/` 里有真实 DeepSeek 改场景、模型对比、手写直接编辑、原创场景和 Studio 历史故事）

![Studio v2（DSH key → DeepSeek 模式）](screenshots/studio-v2-deepseek.png)

![Studio v2（提示 → 待审核）](screenshots/studio-v2-review.png)

## 1. 启动

```powershell
cd D:\BaiduSyncdisk\wmj_work\XJ\Wgpu\engine
.\start-studio.ps1
```

或双击 `engine\start-studio.cmd`。脚本会：

1. 增量构建 `nx-studio-server`（debug）；
2. 若环境没有 `DEEPSEEK_API_KEY`，从本机 DSH 凭据（`%DSH_HOME%\.credentials.yaml` 或 `%USERPROFILE%\.dsh\.credentials.yaml` 的 `refs.DEEPSEEK_API_KEY`）读入，**只放进服务进程环境变量**，不打印、不写文件（你已授权使用这个 key）；
3. 后台启动 `nx-studio-server` 于 `127.0.0.1:4180`，等待端口就绪后打开浏览器；
4. 终端打印 URL / PID；停止用 `.\start-studio.ps1 -Stop`。
5. **默认自动恢复上次项目**（`out/studio/project_state.json`：当前场景、检查点、最近日志、usage、选中的模型）；想从头开始用 `-Fresh`。

常用参数：

| 参数 | 作用 |
|---|---|
| `-NoKey` | 不读 DSH key，强制离线 mock（固定暖光 planning，不调用 LLM） |
| `-Port 4181` | 换端口（默认 4180；4173 可能被别的服务占用） |
| `-NoBuild` | 跳过 cargo build，直接用已有 exe |
| `-NoBrowser` | 不自动开浏览器 |
| `-Foreground` | 在当前终端前台运行（Ctrl+C 停） |
| `-Stop` | 停止由本脚本启动的服务器 |
| `-Fresh` | 忽略并覆盖已保存的项目状态，回到初始场景（或 `-Scene` 指定场景） |
| `-Scene demos\scenes\neon-tidal.json` | 用某个 demo 场景全新启动（隐含 `-Fresh`）；可玩 `demos/scenes/` 里的原创场景 |
| `-Scene demos\scenes\orbit-showcase.json` | **运行时预览 demo**（16 帧 orbit 相机/自转/绕场，带 runtime + motion）——进去点「播放」 |
| `-Scene demos\scenes\animation-showcase.json` | **属性动画 demo**（24 帧：bounce / orbit / pulse / wobble / float，带 runtime + animations + animator）——播放、拖动 scrub、编辑实体动画 |
| `-Scene demos\scenes\digital-twin-showcase.json` | **数字孪生 demo**：GLB 泵站模型（26 节点/22 primitive，含内嵌遥测屏贴图）+ 外置甲板四贴图 + 外置 emissive 状态屏 + 蓝图网格地面 + 传感器标记 + 旋转扫描环 + 2 遥测通道/3 材质绑定（高温 / 阀门告警）；可在 Studio 改 MODEL / 材质贴图并播放 20 帧运行时预览 |
| `-Scene demos\scenes\pattern-gallery.json` | **表现层 demo**：4 种新 primitive（圆柱/圆锥/圆环/胶囊）+ 程序化图案（checker/stripes/grid/dots）+ unlit 霓虹方块 + chrome 球（960×540） |
| `-NoPersist` | 本次不读也不写项目状态文件（纯内存，`autosave=关`） |

> 安全：服务固定绑定 `127.0.0.1`，无鉴权/无 CORS，**不要暴露到公网**。屏幕共享/录屏时注意 `模型下拉` 不会显示 key（key 只在服务端环境变量里）。

首次启动、每次 apply/undo/redo/restore 需要重新渲染（约 2.7–3.8 秒；改分辨率约 5.4 秒），期间页面会显示“应用中…”并稍后刷新图像。若端口已被占用，脚本会提示并直接打开已有 URL。

## 2. 界面：四区

### 01 Viewport 视口 / 场景

- 左上图像：**Before / After / Diff** 三个切换按钮；有 `runtime` / `motion` / `animator` 的场景，`播放` / `单步` / 帧滑块进入烘焙运行时预览（见 §3.D、§3.F）；其它场景仍是 before/after 静态图对，`重置` 回到 frame 0 或 Before。
- 右侧 **SCENE 场景操作**（三个标签页，都是真正修改引擎场景）：
  - **实体**：搜索框（name / id / 标签）、类型筛选、实体列表（点选可编辑）；属性编辑：名称、transform 平移/旋转/缩放、light 颜色/强度、mesh primitive/material、camera fov/near/far/active_camera、**MOTION** 与 **ANIMATION**（clip / speed / loop）；底部 **应用更改**（提交这组编辑）/ **重置**。顶部按钮：`+ 立方体 / + 球 / + 平面 / + 圆柱 / + 圆锥 / + 圆环 / + 胶囊 / + 方向光 / + 点光 / + 相机`；实体下方有 **复制**、**删除**。
  - **材质**：选择已有材质，编辑 `base_color / metallic / roughness / emissive`，**应用更改**；可**新建材质**（输入名称/参数；通过替换整个 `materials` 映射创建）。
  - **设置**：`width` / `height`（1..8192）、`active_camera`，**应用设置**。改分辨率时真实后端会用新尺寸重渲染 before/after（diff 同尺寸，不再报错）。
- 直接编辑**立即生效**（没有单独的审核步骤）；每次“应用更改”都会产生一条 revision，可撤销。
- 只要有**待审核的 LLM 变更**，直接编辑会被锁住：先在 03 接受/拒绝。
- 修改只在你点“应用更改/应用设置”时提交；409 冲突会提示并刷新场景（丢失过期草稿），其它错误保留草稿。

### 02 提示 / 控制台 Prompt & Console

- 右上 **模型下拉**：来自 `/api/models`，只允许选 `ready` 的模型：
  - 配了 DSH key：默认 `DeepSeek Flash`（`deepseek/deepseek-flash`），也可切 `DeepSeek V4 Pro`（`deepseek/deepseek-v4-pro`）；
  - 没 key 或 `-NoKey`：`Offline Mock Planner`（离线确定性示例，仅适用于 minimal_scene）；
  - `local/*`：显示 `interface_only`（本地运行时仅接口占位、未实现、未测试），**不可选**（后端也会 409 拒绝）。
- 输入提示（Enter 发送 / Shift+Enter 换行；`示例提示` 可填入 warm-light 示例）→ 模型规划 → 工具调用 `apply` 出现在控制台与 03 审核区；**这一步不改场景**。
- 有 pending 时不能发下一条；先接受或拒绝。transport/provider 错误不自动重试；结构化错误回喂最多 3 次。
- 状态提示区：pending 的批包含 `expected_revision` 与 `expected_generation`（双 CAS 守卫）。

### 03 变更审核 Review & History

- **待审核**：显示模型计划、`apply` 批的 ops、受影响 entities/materials/settings、before/after/diff 小图与像素变化摘要；按钮 **接受并应用** / **拒绝**。
- **撤销上一变更 / 重做**：对应 `POST /api/undo` / `POST /api/redo`；撤销会重渲染并更新图像。
- **HISTORY / 历史与检查点**：输入标签（最多 80 字，可不填）→ **创建检查点**（保存当前场景快照，不改 revision/undo）；列表里每个检查点有 **恢复**。
  - **恢复语义**：采纳快照内容，但 `revision = 当前 + 1`、`generation + 1`、会进入 undo 栈（不是回到旧 revision）；恢复后可以再撤销/重做。
  - 有待审核变更时不能恢复（先处理审核）。
- 冲突（409）：说明有人/别的操作改了场景或历史；界面提示并刷新，请重新修改。

### 04 状态 Status

- `REVISION / GENERATION`、待审核数、撤销栈/重做栈深度；
- **自动保存 / 恢复**：`自动保存：开/关`、状态文件短路径（默认 `out/studio/project_state.json`）、最近保存时间；若本次启动从上次会话恢复，顶部会出现可关闭横幅，状态区与控制台也会提示「已从上次会话恢复：场景/检查点/用量保留；撤销/重做栈与 generation 已重置」；
- 服务状态：API 在线、渲染 files、校验 `nx_scene` 校验、服务端 engine·Rust（mock 模式会是 mock 规划器）；
- 指标：APPLIES / UNDOS / REDOS / RESTORES、APPLY MS、PLAN MS；
- USAGE：requests、attempts、prompt_tokens、completion_tokens、reasoning_tokens、cached_tokens（自动保存，重启保留；`-NoPersist` / `--no-persist` 时不落盘）；
- **RUNTIME PREVIEW（烘焙帧）**：有 runtime/motion/animator 的场景会显示 `frame k / N · t s · fps · loop`、「单步」按钮与帧滑块（scrub）；更详细的玩法见 §3.D、§3.F。
- 顶部 `刷新` 重新拉取 state/scene/models/usage/files。

## 3. 三个典型玩法

### A. 用自然语言让 LLM 改场景（真实 DeepSeek）

1. `.\start-studio.ps1`（终端应显示 provider = DeepSeek，key 从 DSH 凭据读取，不显示 key；页面右上角 LIVE + `deepseek/deepseek-flash`）。
2. 在 02 输入：`把主光调暖一点，地面也跟着偏暖，红方块改名为 Ember Cube。`（或点示例提示）；Enter 发送。
3. 等几秒：02 出现 `apply(...)` 工具调用，03 出现 **待审核**（ops、affected entities/materials、diff 小图）。
4. 点 **接受并应用** → 约 3 秒后：Before/After/Diff 更新、rev +1，Scene 面板同步；不满意点 **撤销上一变更**。
5. 也可先 **创建检查点**，改坏了点检查点的 **恢复**（会生成新 revision、可再撤销）。

> 真实 DeepSeek 调用会消耗你的 API 额度；离线体验请用 `.\start-studio.ps1 -NoKey` 或模型下拉选 mock。

### B. 纯手动改场景（不调用 LLM）

1. 01 右侧 Scene → **实体** → 点 `Hero Cube` → 改平移/缩放/颜色参数（或点 `+ 立方体` 等添加）→ **应用更改**。
2. 视口会重渲染：先看 After，再点 Diff 看变化；不满意在 03 点 **撤销上一变更**。
3. Scene → **材质** 改 metallic/roughness/emissive；**设置** 改 1280/720 再应用（约 5 秒）看更高分辨率效果。

### C. 切换模型 / 对比

- 02 右上模型下拉：有 key 时可在 `DeepSeek Flash`、`DeepSeek V4 Pro` 间切（`POST /api/model`，不改场景/历史）。
- 切到 `Offline Mock Planner` 后，prompt 会返回固定的暖光示例批（仅 minimal_scene 场景有意义）；适合离线验证 UI。
- 切模型不会自动清空场景；想从头来：`.\start-studio.ps1 -Stop` 后用 `.\start-studio.ps1 -Fresh` 启动（初始场景来自 `examples/nx/minimal_scene.json`）。没有多存档槽/页面内 load，但自动保存+检查点已持久化。

### D. 运行时预览：Play / Pause / Step（烘焙帧）

1. 打开 demo：`.\start-studio.ps1 -Scene demos\scenes\orbit-showcase.json`（或 `-Stop` 后换这个参数）。页面 01 视口下方会出现 **RUNTIME PREVIEW（烘焙帧）** 状态条、`播放`、`单步`、`重置`。
2. 点 **播放**：若还没烘焙，会先显示「渲染运行预览…」约 4.3–4.7 秒（16 帧 640×360），然后按 8 fps 播放 orbit 动画；`loop=true` 循环播放。再点一次暂停（停留在当前帧）。
3. **单步**：暂停并前进 1 帧（无预览/场景改动后会先烘焙，显示 frame 0）；**重置**：停止并回到 frame 0。
4. **时间轴 scrub**：runtime 条新增帧滑块（`0..N-1`，旁边的标签是 `frame k / N · t s`，与 `runtime-info` 一样从 0 开始）。拖动会暂停播放；已有可用预览时直接显示对应的预烘焙帧。若预览还没烘焙或已 dirty，松手（change）时先烘焙一次，然后停在你选的那一帧（不是回到 frame 0）。滑块在烘焙期间禁用；单步/播放仍先暂停。
5. 修改运动：在 01 右侧 **SCENE → 实体** 选一个实体（如 `Hero Cube`）→ 下方 **MOTION**：勾选启用/移除，改 `spin_deg_per_s`（每轴度/秒）或 `orbit`（center + speed）→ **应用更改**。也可在 **SCENE → 设置 → RUNTIME PREVIEW** 改 fps（1–12）、duration_s（1–4）、loop、启用/移除 → **应用设置**。
6. 应用会让旧预览失效（`dirty`，视口提示「重新烘焙」）；再点播放/单步/scrub 会重新渲染并播放新运动。motion 只是确定性的 Transform（spin 自转 + 绕 Y 轴的 orbit），没有物理/输入；属性动画见 §3.F。这是**烘焙帧预览**，不是实时 60fps 的 3D 运行时。
7. 也可不开 Studio 单独烘焙帧：`cargo run -q -p nx_bevy_render --bin nx_render_sequence -- demos\scenes\orbit-showcase.json out\runtime_preview_check`（输出 `frame-000.png`…）；忽略 `--render-sequence-only` 等内部参数。

### E. 新几何 / 程序化图案 / unlit（P2-2 起步）

1. 打开 demo：`.\start-studio.ps1 -Scene demos\scenes\pattern-gallery.json`（960×540，12 实体/7 材质）：棋盘格地面、条纹 torus/cylinder、网格 cone、圆点 capsule、粉青 unlit 霓虹方块、chrome 球。
2. 在 **SCENE → 实体** 里，顶部添加按钮有 `+ 立方体 / + 球 / + 平面 / + 圆柱 / + 圆锥 / + 圆环 / + 胶囊 / + 方向光 / + 点光 / + 相机`；实体 mesh 的 primitive 下拉也可在 7 种几何间切换；复制/删除保留完整 mesh。
3. 在 **SCENE → 材质** 选中材质 → 下方 **PATTERN / UNLIT**：启用/移除图案；`kind` = checker（棋盘）/ stripes（竖条）/ grid（网格线）/ dots（圆点）；`color_a`、`color_b` 各 RGBA 四个 0–1 数值；`scale` 2–64（每 UV 轴单元数）；`unlit` 复选框（不受光照的霓虹/平面效果）。改完点 **应用更改** → 真实重渲染；After/Diff 可见变化。新建材质表单也支持 pattern/unlit。
4. 后端 `/api/apply` 走标准 ops：`set_material`（base_color/metallic/roughness/emissive/pattern/unlit）与 `set materials.<id>.pattern`（整体对象或 null）/`.unlit`；`E008` 校验错误（如 `pattern.scale must be in 2..=64, got 99 at materials.checker_floor.pattern.scale`）会显示并整体回滚，不改变 revision。LLM prompt 也列出了新 primitive 和 pattern/unlit 字段。
5. 图案纹理是**引擎内程序化生成**的 256×256 贴图（无需图片文件）；颜色会与 `base_color` 相乘（想精确呈现图案色时把 base_color 设为白色）。限制：单 mip、每材质一张；图案在球/柱等 UV 上可能随 UV 拉伸；`cast_shadow` 仍未生效。glTF/GLB 外部模型见 §G。严格 JSON：现在数组不能用来“位置填充”对象字段（如 `set settings []` 会被拒绝），重复对象 key 也会报 E000——见 KNOWN_ISSUES。

### F. 属性动画：clip / animator / scrub（P2-2）

1. 打开 demo：`.\start-studio.ps1 -Scene demos\scenes\animation-showcase.json`（640×360、12 fps、2 s → 24 帧，5 个 clip / 5 个带动画实体）。点「播放」烘焙；runtime 条的帧滑块可拖到任意帧。
2. 选择实体（如 `Bouncing Cube` / `hero_cube`）→ 右侧 **ANIMATION**：`clip` 下拉（None 或 `clip id · duration · track count`）、`speed`（0.01–20）、`loop` → **应用更改**。有 animator 时写入 `set entities.<id>.animator = {clip,speed,loop}`；选 None 发 `set entities.<id>.animator = null`。选 clip 即绑定；没有 clip 时提示用 JSON / LLM 的 `set animations = {...}` 添加。
3. 动画 clip 本体用 JSON 或 LLM `set animations = {...}` 编辑：`duration_s` 0.1–600；track `target` + `property`（`transform.translation` / `transform.rotation_euler_deg` / `transform.scale`）；`keys` 的 `at` 严格递增且在 0..duration，`value` 为 [x,y,z]，`easing` = linear / step / smooth（从该 key 到下一个 key 的区间）。`set animations.<new>` 不会创建新 clip，整体替换 `animations` map 才能新增或 `{}` 清空；已有 clip 的子路径（如 `animations.bounce.tracks.0.keys.1.value.0`、`animations.bounce.tracks.0.keys.1.easing`）可直接 `set`。
4. 校验错误 `E012`（未知 clip/target、空 keys、at 顺序/超界、非有限 value、重复 track、speed 越界等）会整体回滚并显示具体 path，例如 `animations.bounce.duration_s`、`entities.hero_cube.animator.speed`。静态渲染仍画 authored transform；只有运行时预览采样动画（t=0 的替换通道也可能与静态不同）。
5. 单独烘焙：`cargo run -q -p nx_bevy_render --bin nx_render_sequence -- demos\scenes\animation-showcase.json out\animation_preview_check`（输出 24 帧）。限制：只有 transform 三通道、Euler 分量插值、每实体一个 clip，无混合/状态机/骨骼；仍是烘焙帧，不是实时 60fps。

### G. 数字孪生模型资产：Entity.model（glTF / GLB，P2-2）

1. 打开 demo：`.\start-studio.ps1 -Scene demos\scenes\digital-twin-showcase.json`。它会载入
   `assets/models/nx/twin_pump_station.glb`（base / pump / motor / twin tanks / control cabinet，含
   内嵌遥测屏幕 PNG 贴图的 emissive screen、beacon、管道），外加地面、扫描环、悬浮传感器和
   runtime 10fps 2s（20 帧）。
2. 在 Scene → 实体 里选 **Twin Pump Station**（id `pump_station`）→ 下方 **MODEL · glTF / GLB**：
   - `path`：`assets/` 下相对路径，必须 `.glb` 或 `.gltf`、正斜杠、无 `..` / 反斜杠 / 盘符，最多 240 字节
     （例如 `assets/models/nx/twin_pump_station.glb`）；空 path 表示移除模型。
   - `material`：留空 → 用 glTF PBR 系数（baseColor / metallic / roughness / emissive / unlit / double-sided）；
     选一个 scene material → 覆盖该模型所有 primitive（可配合已有 pattern / unlit）。
   - `cast_shadow`：默认 true（与旧 mesh 一样目前只存字段，阴影开关尚未生效）。
   改完点「应用更改」，是一次整体 `set entities.<id>.model = {path, material?, cast_shadow}`；清空 path → `null`。
3. 非法 path 会报 `E013`（精确 `entities.<id>.model.path`）并整体回滚；`material` 引用不存在会报
   `E004`。错误显示在 Scene 面板上方，revision/generation/场景不变；重置后回到服务端值。
   文件不存在/坏 glTF 属于**渲染失败**（校验只检查 path 语法），错误消息包含实体 id 和 path；
   回滚/不提交；`nx_render_scene`/`nx_render_sequence` 同样返回错误（不留半套帧）。
4. 渲染：每个 primitive 成为 owning 实体的 Bevy children，保留 glTF 节点层级变换；实体 transform 是
   父变换（motion 会带动整个模型）。仅 Triangles；缺 normals 自动计算；`TEXCOORD_0/1` 与 `TANGENT`
   导入（有法线贴图但缺切线时尝试生成 tangents）。
   **glTF 材质贴图已支持**：baseColor / metallicRoughness（G=roughness、B=metallic）/ normal / occlusion /
   emissive；baseColor/emissive 用 sRGB，其余 linear；GLB 内嵌与 `.gltf` 外部图片均可（坏图会导致渲染失败）。
   仍不支持 glTF sampler 参数（统一线性）、KHR_texture_transform、UV2+、浮点图像、alphaMode；没有
   骨骼/蒙皮/形态键/glTF 动画、Draco/KTX2。独立 scene material 图片字段见下面 §H。
5. 生成器 / 单独渲染：`node tools/generate-twin-model.mjs` 可复现（确定性）生成 GLB；
   `cargo run -q -p nx_bevy_render --bin nx_render_scene -- demos\scenes\digital-twin-showcase.json out\visual_check\digital-twin-showcase.png`；
   `nx_render_sequence` 可烘焙 20 帧。模型与 demo 也是游戏/其它 3D 场景的同一资产路径。

### H. 场景材质图片贴图：Material.*_texture（P2-2）

1. 打开 demo：`.\start-studio.ps1 -Scene demos\scenes\digital-twin-showcase.json`（14 实体 / 7 材质）。
   `plinth` 用四张外置贴图（`base_color_texture` / `metallic_roughness_texture` / `normal_texture` /
   `occlusion_texture` 都指向 `assets/textures/nx/twin_deck_*.png`）；新增 `telemetry_board` 的
   `base_color_texture` + `emissive_texture` 都指向 `assets/textures/nx/twin_telemetry_screen.png`，
   场景右侧悬浮屏显示同一张遥测图。
2. 切到 Scene → **材质**，选材质（如 `plinth` / `telemetry_board`）→ 下方 **IMAGE TEXTURES · PBR** 五个输入：
   `baseColor`、`metal/rough`、`normal`、`occlusion`、`emissive`。已设值时预填；改完点「应用更改」。
   非空 = `set materials.<id>.<field> = "assets/..."`；清空 = `set ... = null`。
3. 字段与语义（与 glTF 对齐）：`base_color_texture`（sRGB，×base_color）与 `pattern` **互斥**；
   `metallic_roughness_texture`（linear；G=roughness、B=metallic）；`normal_texture`（linear，需切线）；
   `occlusion_texture`（linear，R=AO）；`emissive_texture`（sRGB，×`emissive`，**emissive 为 0 时不发光**）。
4. 路径规则：`assets/` 相对、正斜杠、无 `..`/空段/反斜杠/盘符/前导斜杠，≤240 字节，后缀 `.png`/`.jpg`/`.jpeg`
   （不区分大小写）。非法 → `E013`（`materials.<id>.<field>`）整体回滚；`pattern` + `base_color_texture`
   同时存在 → `E008`（`materials.<id>.base_color_texture`）回滚（先取消 pattern 或清空贴图）。
   语法合法但文件缺失/坏图 → renderer preflight 报错（含材质 id/字段/路径），不留半套帧。
5. 生成器：`node tools/generate-twin-model.mjs` 同时写出 GLB 与 `assets/textures/nx/` 5 张原创 PNG（确定性）；
   静态/序列渲染命令同上（把 scene 换成 digital-twin-showcase）。限制：无 sampler 参数（统一线性）、
   KHR_texture_transform、UV2+、alphaMode/透明、浮点图像、mip/压缩/热重载；也没有资产面板/缩略图/上传。

### I. 遥测通道与材质绑定（P2-2）

1. digital-twin demo 现有 **2 个通道 / 3 条绑定**：`bearing_temp`（linear，40→94→40，t=1.0 峰值）驱动
   `sensor_cyan.base_color` 与 `telemetry_board.emissive` 由青/白转红；`valve_state`（step，0.8 s 开、1.5 s 关）
   驱动 `sensor_amber.base_color` 琥珀→红。`.\start-studio.ps1 -Scene demos\scenes\digital-twin-showcase.json`
   后点「播放」或把帧滑块拖到 **frame 10**（t=1.00 s）即可看到告警；frame 0 与静态渲染一致。
2. `telemetry.<id>`：`unit`（可选，≤32 字节）、`samples`（1..=4096 个 `{t,v}`，`t` 有限 ≥0 严格递增，`v` 有限）、
   `interpolation` = `linear`（默认）| `step`；首/末样本外 clamp，非有限时间用首值。`bindings.<id>`：`channel`、
   `material`（必须存在）、`target` = `material.base_color`（4 个值）/ `material.emissive`（3）/
   `material.metallic`（1）/ `material.roughness`（1）、`input=[min,max]`（有限 min<max）、`from`/`to`（长度=arity，
   值域同 Material：baseColor 0..=1、emissive ≥0、metallic 0..=1、roughness (0,1]）。映射：
   `k=clamp((v-input[0])/(input[1]-input[0]),0,1)`，`value=from+(to-from)*k`；同 material+property 多条按 binding id 顺序后者生效。
3. 校验 `E014`（`error_code::TELEMETRY`），路径如 `telemetry.<id>.samples[2].t`、`telemetry.<id>.samples`、
   `bindings.<id>.channel/material/input/from/to`；strict JSON 数组/未知字段按既有规则。静态渲染不应用 telemetry；
   只有在 runtime 预览（播放/单步/scrub 烘焙）逐帧采样。仅 scene material 可绑定，glTF 内置材质不可。
4. 编辑入口：目前用 JSON 或 LLM 的 `set`——`set telemetry = {...}` / `set bindings = {...}` 整体替换（可增删）；
   已有条目可 `set telemetry.<id>.<子路径>`（如 `.samples.1.v`、`.samples.1.t`、`.interpolation`、`.unit`）与
   `set bindings.<id>.<子路径>`（`.channel`、`.target`、`.material`、`.input.0`、`.from.1`、`.to.2` 等）；
   新条目 id 必须整体替换 map（`set telemetry.<new>` / `bindings.<new>` → `C_PATH_NOT_FOUND`）；`{}` / `null` 清空。
   Settings → RUNTIME PREVIEW 显示「遥测通道：N 个；材质绑定：M 条」，暂无专用 telemetry 编辑表单。
5. 渲染：`cargo run -q -p nx_bevy_render --bin nx_render_sequence -- demos\scenes\digital-twin-showcase.json out\telemetry_preview_check`
   输出 20 帧；`browser-telemetry-e2e.mjs` 验证真实后端 20 帧 scrub。限制：仅 linear/step、无外部/实时数据源、
   无阈值/滞回/单位换算、不能绑定 transform/light/text、无历史回放 UI/仪表盘、无 60 fps 实时循环。

## 4. 现在能做到 / 还不能做到

**能（已实测）**：场景 JSON 实体/材质/灯光/相机/分辨率直接编辑；Before/After/Diff PNG 渲染与像素差异；prompt → 审核 → apply 闭环（真实 DeepSeek / 离线 mock / DeepSeek V4 Pro）；undo/redo；检查点创建/恢复；模型列表与切换（local 仅占位不可选）；usage 统计；409 冲突处理；完整四区响应式页面（桌面 + 移动窄屏）；**状态自动保存并在重启后恢复（场景/revision/检查点/日志/usage/选中模型）**，顶部有恢复提示；诊断端点 `/api/diagnostics`；在线 demo 画廊；**烘焙运行时预览（有 runtime/motion/animator 的场景：Play/Pause/Step/Reset/scrub，16 帧 orbit demo ~4.5s 烘焙；可编辑 motion、runtime 与 animator）**；**属性动画（transform clip + animator + 时间轴 scrub；24 帧 animation-showcase demo ~6s 烘焙）**；**glTF/GLB 模型资产（Entity.model + Studio MODEL 编辑 + material 覆盖 + PBR factors + baseColor/metallicRoughness/normal/occlusion/emissive 贴图 + 数字孪生 20 帧 demo）**；**scene material 独立图片贴图（Material 五类 `_texture` 字段 + 材质面板五输入 + E013/E008 + 真实重渲染 + 20 帧 demo）**；**遥测→材质绑定（telemetry linear/step + bindings → baseColor/emissive/metallic/roughness + E014 + 20 帧 scrub 告警变色）**；**新 primitive（圆柱/圆锥/圆环/胶囊）、程序化材质图案（checker/stripes/grid/dots）与 unlit，可编辑并实时看渲染变化；严格场景 JSON（拒绝数组式 struct 与重复 key）**。**P2-3 新增**：设置面板的 `HDR + Bloom` 开关（`settings.bloom`，默认关；1440×810 室内泵房旗舰 `demos/scenes/digital-twin-pump-hall.json`，20 帧遥测告警）；`nx-mcp` stdio MCP 桥（外部 AI 可读场景、CAS apply、undo、checkpoint/restore、runtime preview、截图、模型/诊断；见 `crates/nx_mcp/README.md`）。**P2-4 新增**：设置面板 `Cinematic` 开关（`settings.cinematic`，延迟 SSR + SSAO + 程序化 IBL + 体积雾/光柱 + HDR/Bloom + FXAA + DOF/色散/暗角；默认关）；`scene.overlays` 用遥测值实时绘制 HUD 文字（泵房 HUD A/站 40→94 C、峰值变红）；`Material.alpha_mode: "blend"` 透明混合（全息纱幕）；Studio 第 4 个 Scene 页签 **资产**：`/api/assets` 列表 + 搜索/筛选/缩略图，模型“设为实体模型” / 贴图“应用到材质槽” 走 apply CAS 且可 undo；`nx-mcp` 增至 15 个工具（含 `nx_list_assets`）。**P2-5 新增**：固定步长 60 Hz 模拟时钟（Studio 琥珀色 `FIXED-STEP SIM · 60 HZ` 条：SIM 播放/暂停/`+1 tick`/重置；`POST /api/runtime/control`、`GET /api/runtime/query`、`GET /api/runtime/measure`），返回 tick/time/telemetry/动画实体 transform 与 preview 映射；`nx-mcp` 增至 19 个工具（`nx_play_control`、`nx_play_tick`、`nx_play_query`、`nx_play_measure`）。注意：这只是**模拟时钟**，渲染仍是烘焙帧，不是实时 60fps 视口。**P2-6 编辑器交互**：在视口渲染图上**单击**模型 → 服务端 `POST /api/pick` 射线拾取并选中实体；选中后显示标记与 **X/Y/Z 世界轴 Move gizmo**，拖动轴移动（0.1m 网格吸附，按住 Ctrl 临时关闭，Esc 取消），松手作为一次 apply（含 Before/After/Diff、CAS、undo）；Outliner 每行眼睛按钮切换 `entities.<id>.hidden`（渲染与拾取都忽略隐藏实体，可 undo）；MCP 新增 `nx_pick`（共 20 tools）。**仅 Move/单选/AABB 拾取/PNG 视口**，尚未实现 Rotate/Scale、多选、视口相机导航、局部轴/子网格拾取。**P2-7 编辑器 Shell（按 Talos 0.8 编辑器指南 The interface / The shell / The theme）**：顶部菜单栏（文件/编辑/视图/窗口/帮助）与单行工具栏（撤销/重做、居中播放/单步/重置、项目名/设置）；右侧全高 **OUTLINER · DETAILS**（实体列表 + 详情页签）；底部 **Drawer**（提示 / 变更审核 / 状态，可拖动缩放、可收起，待审核自动切到 Review，拒绝回 Prompt），只跨视口列；底部全宽状态栏；视口左上显示场景名与橙色选中 id；右上 Getting started 卡片；参考配色 `#1A1A1A/#242424/#1C1C1C/#383838`、蓝色强调 `#2C7FE8`、橙色选中、12.5px 正文、3px 圆角。这是 Talos 风格 Web 近似，不是原生 egui 编辑器；视口仍是 PNG。**P2-8 变换工具**：视口工具条 `选择 Q` / `移动 W` / `旋转 E` / `缩放 R` / `世界·局部`（X 切换）/ `吸附 ON·OFF`（Ctrl 临时反转，`0.1 m · 10° · 0.25×`）；Move 箭头（世界/局部轴、网格吸附），Rotate 三轴圆环 + 虚线视图环（10° 吸附，world/local 四元数），Scale 局部轴方柄（0.25× 步进）；ghost 预览、Esc 取消、松手一次 apply/undo；W/E/R/Q 在输入框聚焦时不会触发。仍是**单选、实体原点枢轴**；无平面/中心环/统一缩放、无 surface/vertex 吸附、无成组变换。**P2-9 数字孪生可见性 + 场景切换**：公开 demo gallery 的 hero 与顶部新增 `#digital-twin` 旗舰章节（20 帧 @10 fps 烘焙预览 mp4、静态/峰值/Studio 图、参数、启动命令）；Studio 工具栏 **`场景…`** / **文件 → 打开场景…** / **Ctrl+O** 打开内置场景选择器（8 个 demo 场景，**Digital Twin Pump Hall** 排第一；打开=新会话 revision 0 并渲染初始 before/after，泵房约 11 s）；也可 `.\start-studio.ps1 -NoKey -Scene demos\scenes\digital-twin-pump-hall.json`。泵房默认选中 `pump_hall`（不再选中相机），≥20 实体密集场景默认隐藏 Getting-started 卡片（窗口菜单可重新打开）。**P2-10 多选 + 成组变换**：Shift/Ctrl 点击 Outliner 或渲染图添加/切换选中，Ctrl+A 全选；最后选中者是 primary/枢轴（橙色左条/橙色小环 + `N selected · pivot`）；成组 Move/Rotate/Scale 绕枢轴（Rotate 同时转位置与朝向；Scale 各自局部 scale × 因子、位置沿枢轴轴展开），W/E/R/Q、世界·局部、0.1m/10°/0.25× 吸附沿用，一次拖动=一个多 op apply/一次 undo 并保留组选择。**P2-11 框选 + 平面/等比手柄**：按住 Shift 在渲染图拖拽画橙色框 → `POST /api/pick-box` 按投影 AABB 中心在框内且面积≤55% 加选（自动排除大地面；Shift 单击仍是加选）；Move 新增 XY/XZ/YZ 平面方块（世界吸附枢轴、局部整步）；Scale 新增统一缩放中心柄（0.25× 步进、三轴同因子、位置从枢轴径向展开）；均支持多选成组、一次 apply/undo。**P2-12 编辑器易用性**：GRID / ANGLE / SCALE 三个分项吸附 chip（单击切换、Shift+点击循环步长；总吸附开关保留；拖动时 Ctrl 反转）；悬停手柄高亮 #ffe066；右键取消拖动/框选；Outliner 锁图标（会话级，不写场景/undo；锁 primary 隐藏手柄，锁其他成员跳过成组拖动）。**P2-13 视口相机导航 + 聚焦**：中键拖拽=绕选中实体 origin 环绕（保距）；Shift+中键=平移；Ctrl/Alt+中键 或 滚轮=推拉；F / 视图→聚焦选中实体=保持当前视线方向拉近到 radius×4 并 lookAt。悬停提示显示实时角度/位移，**松手后一次 apply+重渲染（PNG 视口，非实时）**，滚轮逐事件；右键/Esc 取消；撤销恢复相机。**P2-14 Alt 复制 + 成组操作 + Move 视图环**：Alt+拖拽任意手柄复制选中未锁定实体（原件不动、松手一次 spawn 副本并选中、一次 undo 移除）；Ctrl+D 成组复制；Delete / 编辑→删除 对 2+ 选中两步确认（4s、跳过锁定、活动相机顺延），一次 apply/undo；Move 新增 r=60px 视图平面环（自由移动、无吸附，环命中优先）。**P2-15 SURFACE 吸附 + 旋转环远半淡化**：`SURFACE` chip（默认关；总开关门控；Ctrl 反转）；移动时异步 `/api/pick`（排除选中实体）并把枢轴/组目标贴到光标下 AABB 表面的 world 命中点，hint 与消息显示命中实体和点，一次 apply/undo；旋转环远半变暗（0.24），近半不透明叠加，视觉上区分前后。**P2-16 工作区项目**：工具栏「项目…」/ 文件→项目 / 工作区… 打开弹窗；输入项目名另存为 `projects/<name>.json`（当前场景 pretty JSON 副本；不改当前 revision/历史/label）；列表显示标题/实体/材质/字节并标记 CURRENT；点击项目卡片打开→新会话 rev 0、历史/检查点/预览清空并重新初始渲染；非法项目名（含 `/ \ : * ? " < > |` 等）被拒。**P2-17 编辑器偏好 + 快捷键重映射**：编辑→编辑器偏好设置… 或 Ctrl+, 打开弹窗；设置吸附默认值与分项开关、重映射 6 个单字母快捷键（移动/旋转/缩放/选择/世界·局部/聚焦，a–z 唯一校验，重复报错）；表单恢复默认、取消、保存；偏好写入浏览器 localStorage（`nx.studio.prefs.v1`）并在刷新后保留；工具条标题与视口提示跟随键位，旧键失效。**P2-18 Sequencer-lite（动画时间线）**：底部 drawer「Sequencer」/ 状态栏「时间线」/ 窗口菜单；片段选择、轨道 lanes、关键帧菱形、标尺/播放头，播放/暂停/+1/首帧沿用烘焙运行时预览；点击标尺/轨道 scrub（必要时 /api/runtime/preview 烘焙）；选中关键帧后编辑 at/X/Y/Z/easing →「应用关键帧」= `set animations` 一次 CAS apply/undo；删除关键帧（至少留 1 个）；「＋当前时间添加关键帧」用实体当前作者值并按 at 排序；一次 undo 精确恢复关键帧。**仅动画关键帧，不含相机镜头/剪辑轨/片段管理/拖菱形/F 曲线/autokey/实时动画求值。** **P2-19 项目管理**：项目卡「重命名」（不覆盖已有项目；重命名当前项目同步标题/路径，rev/历史不变）与「两步删除」（当前项目按钮禁用 + API 400 保护）；`Ctrl+S` / 文件→保存当前项目（内置场景会打开项目弹窗提示另存为）；编辑已打开项目后工具条/状态栏显示 `● 项目未保存`，`beforeunload` 弹浏览器原生离开确认；保存后标记清除。**P2-20 相机镜头书签**：Sequencer「相机镜头」区在任意场景（含无动画的 orbit）；输入镜头名（可空）→「＋记录当前视角」记录活动相机 translation/rotation 到本机 localStorage（按场景、最多 24，不写场景/项目、不增 revision）；镜头标尺+列表，CURRENT 由实时相机比较得出；点镜头/标尺跳转=一次 apply（必要时切 camera.active）+ undo；上一/下一镜头；删除；刷新保留；当前项目重命名迁移镜头 key。**仅书签：无镜头时长/剪辑/定时播放，不写入项目文件，不含 fov/重命名/排序/缩略图。** **P2-21 输出 / 作业**：drawer「输出 / 作业」/ 状态栏「输出」/ Window 菜单；Jobs 摘要卡（applies/undos/redos/restores/最近 apply、运行时预览帧烘焙状态、日志数）+ `/api/state.log` 审计日志倒序（seq/level/本地时间/event/message/revision）；级别（all/info/success/warn/error）与全文搜索过滤、计数、空态、刷新；apply/undo 后实时更新。**仅查看：无持久 job 队列/id/产物、无日志导出/清空/流式。** **P2-22 中心枢轴**：工具条「枢轴: 选择 / 中心」；中心模式下多选枢轴=未锁定选中实体原点平均（单选用实体原点；非 AABB 中心），marker/轴/环/手柄画在中心；旋转/缩放位置绕中心，overlay 显示 `N selected · pivot 中心 (primary id)`；切换不增 revision、不持久化、无快捷键。**P2-23 Alt+点击复制**：视口 Alt+点击实体（非手柄）→ `/api/pick` 取被点击实体；锁定/空点忽略并记日志；否则原地 spawn 独立副本（`<id>_copy`、`… Copy`、tags copy 非 hero），选中副本，一次 undo；多选只复制被点击实体；Alt+拖手柄仍为复制拖拽。**独立副本，非实例/Prefab；无拖到光标。** **P2-24 项目回收站 + 新建空白项目**：非当前项目删除先移入 `projects/.trash/<name>.json`（当前项目仍不可删；同名旧回收项被最新删除替换）；项目弹窗底部「回收站」列出可恢复项，点「恢复」移回（若 `projects` 已有同名则拒绝，不覆盖）；`＋ 新建空白项目` 用 `examples/nx/blank_scene.json`（camera+sun+ground，rev 0）新建并打开（已有同名拒绝）。**无彻底删除/清空回收站；一名一槽；无回收站过期/undo；模板固定。** **P2-25 相机镜头时间线**：每个镜头 `duration_s` 默认 1.5 s，行内时长输入 0.2–20（超界夹取，localStorage 持久化）；`▶ 播放镜头序列` 按顺序逐镜头 apply+渲染，渲染完成后再等待该镜头时长（末镜头不等待）；播放中显示 `播放中：镜头 i/N`、PLAYING 标记，记录/跳转/时长/删除/播放控件禁用、停止可用；`⏹ 停止` 取消序列（当前已发起的 apply 不撤销，后续不再跳转）。**仍 localStorage-only；无跨淡/缓动/帧精确剪辑/循环/暂停/seek/时长比例标尺；时长不含渲染耗时，非线性实时。** **P2-26 回收站彻底删除 / 清空**：回收站行新增「彻底删除」（两步确认 4s，`不可恢复`）；回收站头新增「清空回收站」（两步确认，空时禁用；移除全部 `.trash/*.json`，状态/日志列出项目名）；缺失项 API 返回 400 `回收站没有项目`；恢复仍可用。**不可逆（仅两步确认，无输入确认/过期/配额/多槽/undo）。** **P2-27 相机镜头管理**：行内「更新视角」（用当前活动相机 pose 覆盖，保留名称/时长）、「重命名」（内联表单预填，空名 `镜头名不能为空` 拒绝、可取消）、「复制」（`源名 副本`，新 id，插在源后，上限 24）、「↑/↓」调整顺序（首 ↑/末 ↓ 禁用；列表、标尺、▶ 序列播放顺序随之改变）；全部仅 localStorage、不改 revision、播放时禁用。**管理无 undo；复制共享 pose 会有多个 CURRENT。** **P2-28 镜头写入场景**：场景 JSON 新增可选 `shots`（id/name/camera_id/translation/rotation_euler_deg/duration_s，apply `set shots`，一次 apply/undo）；镜头区「写入场景」把本机镜头库写成场景 shots（+1 revision，另存/Ctrl+S 后随项目 JSON 落盘），「从场景载入」用场景 shots 覆盖本机镜头库（不改 revision）；打开已保存场景/项目现在一律从 revision 0 开始（修复此前保留文件 revision 的缺陷）。**显式同步：本地编辑后需再次「写入场景」；本地与场景是两份拷贝，无自动同步/脏标记；camera_id 不校验存在。** **P2-29 项目自动保存**：项目弹窗新增「自动保存当前项目」勾选（默认关，localStorage `nx.studio.autosave.v1` 记忆）；开启后 apply/undo/redo 后约 300 ms 防抖写入当前 `projects/<name>.json`、清除 `项目未保存`、日志 `自动保存当前项目 …`；undo 回退也自动写；内置场景不自动保存；Ctrl+S 仍可用。**仅防抖保存当前项目（300ms 内或 busy 时关闭/崩溃可能丢失）；覆盖写无版本。** **P2-30 本地草稿/崩溃恢复**：每次 revision 变更把完整场景快照写入 localStorage `nx.studio.draft.v1`；载入时若同场景草稿与当前不同，顶部出现「发现未保存的编辑草稿」横幅：「恢复草稿」= 一次 apply 恢复 settings/runtime/animations/telemetry/bindings/shots/entities/materials（可 undo；overlays 不支持），「丢弃草稿」保留当前场景；草稿与当前一致则静默清除。**单槽/按浏览器 localStorage；不自动恢复、无草稿历史/WAL/合并；恢复后仍需保存项目；交互式刷新仍弹未保存确认。** **P2-31 Output Log 导出**：输出/作业区新增「导出 TXT」「导出 JSON」，按当前级别/搜索过滤把 `/api/state.log` 下载为 TXT（标题/时间/场景/revision/过滤/计数头 + 每行 `#seq [level] at event rN message`）或 JSON（`export/version/exported_at/scene/filter/total/count/logs`）；有过滤时文件名带 `-filtered`；零匹配也导出；日志 `已导出 Output Log…`。**仅服务端审计日志（不含对话 transcript/指标/Jobs 历史）；UI 只显示最新 200 行而导出全部过滤结果；Jobs 仍只读、非持久队列。** **P2-32 性能 / Profiler 标签**（参考 Talos UI）：新增「性能 / Profiler」抽屉标签与状态栏「性能」；每次 `api()` 往返计时进入最多 300 条采样（method/route/ms/ok/revision）；面板显示样本/累计/平均/P95/最大/失败、服务端 applies/last_apply/runtime/可撤销深度/检查点/场景规模/日志数、按路由统计表（count/avg/p95/max/errors）与最近 15 条；「刷新采样」只重绘，「清空采样」重置客户端窗口与累计并写日志（服务端 metrics 不清零）。**仅客户端 api() 往返 + 服务端 metrics/runtime preview；非实时 60 fps GPU/帧级 profiler（视口仍 PNG 烘焙帧）；样本在内存、上限 300、不持久不导出；Undo History/Activity/Content/Library/Animator 标签未加。** **P2-33 镜头自动同步 + 同步状态**：镜头区新增「自动同步」勾选（默认关，`nx.studio.shots.autosync.v1` 记忆）与状态 `✓ 与场景 shots 一致` / `● 本地与场景不一致（N 处差异）`；开启后记录/重命名/更新视角/复制/排序/删除/时长变更约 150 ms 防抖自动 `set shots`（一次 apply、+1 rev、可 undo，日志 `已自动同步 N 个镜头到场景 shots…`）；开启时自动写入待同步差异；删空镜头自动写 `[]` 清空场景 shots；关闭后本地改动保持不一致。**可选、单向 local→scene；无冲突检测/合并；对 shots apply 的 undo 不回写本地（显示不一致）；自动同步失败无后台重试；差异计数按位置（顺序敏感）；开关按浏览器。** **P2-34 作业历史 / Jobs 标签**（参考 Talos 截图）：新「作业历史 / Jobs」抽屉标签与状态栏「作业」；`localStorage['nx.studio.jobs.v1']` 保存客户端操作作业（apply/undo/redo/restore/checkpoint/save-project，最多 100 条，刷新保留）；统计 total/success/error/最近耗时/最近作业；状态（全部/成功/失败）与类型筛选；最新在前行显示时间、类型、状态、耗时、revision 方向（如 `r0→r1` / `r1→r0`）、detail（`N 个操作`/标签/项目路径）；「刷新」仅重绘；「清空作业历史」清空本机记录并写日志（服务端 metrics 不清零）。**仅客户端操作作业日志，不是服务端后台队列：无排队/取消/重试/进度/服务端历史/导出；100 条上限按浏览器；ms 为客户端往返；并非所有变更都记录（prompt、项目重命名、导出等不记）。** **P2-35 AABB 中心枢轴**：新服务端只读 `GET /api/bounds`（mesh/model 的世界 AABB min/max/center，光源/相机不计）；工具栏新「AABB 枢轴」按钮（`AABB 枢轴` ↔ `枢轴: AABB`），与「选择 / 中心（原点平均）」并存；AABB 模式下单选=实体包围盒中心、多选=未锁定选中实体 AABB 并集中心；进入时拉取 bounds、revision 变化自动刷新；marker/轴/旋转缩放绕 AABB 中心；覆盖层显示 `N selected · pivot AABB 中心 [x, y, z] (primary id)`；切换不改 revision。**AABB 为保守世界包围盒（旋转 primitive/sphere 不紧）；bounds 按 time_s=0（无动画求值）；隐藏实体也参与；无盒轮廓/盒角吸附；AABB 模式每个 revision 额外 GET /api/bounds；旋转后并集包围盒中心会变化。** **P2-36 历史 / Undo History 标签**（参考 Talos 截图）：新「历史 / Undo History」抽屉标签与状态栏「历史」；集中显示服务端撤销/重做状态（undo_depth / can_undo / can_redo / revision）、检查点、以及来自 Jobs 日志的操作时间线（apply/undo/redo/restore/checkpoint，最近 30 条）；标签内「↶ 撤销」「↷ 重做」按钮（同顶部）；可输入标签「＋ 创建检查点」，检查点行可「恢复」；时间线显示 revision 方向与 detail。**服务端撤销栈仅快照+深度，无逐条标签/不可跳到任意 revision/无逐条 Diff；时间线来自本机 Jobs 日志（≤100，显示 30，随「清空作业历史」清空）；检查点按当前服务端会话（打开场景/项目清空）；与「状态」页检查点 UI 重复。** **P2-37 大视口布局**（用户反馈 3D 窗口太小）：底部抽屉现在**默认收起**成 26px 标签栏（点任意标签展开，点「▾ 收起」或再点 `▾ 收起` 收起；偏好刷新保留）——1440×900 下 16:9 3D 画面由 443×249 放大到 **908×511**（≈4.2 倍）；右上「**⤢ 铺满**」按钮隐藏右侧面板与底部抽屉、整窗给 3D，并把工具/运行时/模拟/底部信息条叠加在画面底部，画面 **1205×678**（≈7.5 倍）；再点「⤡ 还原」或任意抽屉/状态栏标签退出铺满；铺满偏好刷新保留。**布局仅按 1440×900 调校（无小窗口断点）；铺满时隐藏大纲/详情/抽屉，需还原后编辑；叠加控制条会遮住画面底部；抽屉拖拽高度不持久；默认收起时提示/控制台需点标签展开；仍是 PNG 视口而非 60 fps。** **P2-38 活动 / Activity 标签**：新「活动 / Activity」抽屉标签与状态栏「活动」；本会话的「用户提示 / 助手回复 / 系统事件（apply、undo、检查点等反馈）」时间线，最新在前；统计与 5 个筛选（全部/提示/助手/系统/错误）；「清空活动」只清本活动流；「作业历史」「输出日志」快捷跳转。**活动流仅存在内存中（刷新/清空即丢，无导出）；是客户端从对话/sys 钩子派生，不是服务端审计——后台/网络/导出/项目打开保存等不会记录；文本行无 payload/diff 或逐条 revision 跳转；与「提示 / 控制台」内容重复；无未读徽标。** **P2-39 内容库 / Content 标签**：新「内容库 / Content」抽屉标签与状态栏「内容」；并行读取 `/api/scenes`、`/api/projects`、`/api/assets`，分 场景/项目/资产 三个子标签；客户端搜索、资产类型筛选（如 model）、↻ 刷新；场景可「加载场景」、项目可「打开项目」（新会话并刷新页面，当前项标「当前」）；资产只显示元数据（kind/NX/大小/路径，只读徽标）并可筛选/搜索。**只读浏览：无上传/导入/新建/删除/重命名（项目的重命名/删除仍在原项目弹窗）；无资产预览/缩略图/模型读取/插入场景；搜索筛选仅客户端（无服务端分页/排序/收藏/最近/标签/多选）；资产只显示前 100 条（共 300），场景/项目上限 500；不是共享库/云 cache；加载场景/打开项目会整页刷新（无额外未保存提示）；刷新重读三 API。** **P2-40 资源库 / Library 标签**：新「资源库 / Library」抽屉标签与状态栏「资源」；本地 `/api/assets` 的可视化只读浏览：默认「贴图 269」，用 `/api/asset-file` 显示缩略图，点击卡片在右侧显示大图；「模型 31」只有元数据卡片（无 GLB 缩略图/3D 预览）；全部 300；搜索文件名/路径、类型标签、上一页/下一页（每页 24）、刷新保留选择。**只读（无上传/导入/重命名/删除/标签/收藏/复制路径/拖入场景）；无共享库/云 cache；贴图仅原图 <img>（无缩放/平移/UV/棋盘格），缩略图 cover 裁切；模型无缩略图/3D 预览；搜索/类型/分页仅客户端（固定 24 页大小）；切换类型/搜索重置页码；刷新重读全部资源。** **P2-41 动画 / Animator 标签**：新「动画 / Animator」抽屉标签与状态栏「动画」（参考截图最后一个标签）；在 Animation Showcase 显示 5 个片段卡片（bounce/orbit/pulse/wobble/float）、轨道/关键帧时间线、标尺与播放头；点击关键帧查看值/easing 并把播放头定位到该时间（必要时按需烘焙 runtime 预览）；播放/暂停/首帧；「在 Sequencer 编辑 →」共享当前片段/轨道/关键帧选择并打开选中关键帧表单；空场景给提示与内容库入口。**仅总览/定位，不在此增删改关键帧（编辑仍在 Sequencer）；无 F 曲线/曲线图/洋葱皮/轨道静音独奏/片段混合/自动关键帧/片段增删；播放为烘焙 runtime 预览而非实时 60 fps；12 个抽屉标签在 1440×900 曾换行两行（P2-41 报告误写 14，已更正），P2-42 改为单行横向滚动。** **P2-42 快捷键扩展 + 单行抽屉标签**：可重映射快捷键由 6 个扩到 11 个，新增 **M 铺满视口、D 复制选中、Z 撤销、Y 重做、S 保存项目**（原 W/E/R/Q/X/F 不变；固定 Ctrl+Z/Y/D/S/A 仍可用）；偏好面板显示 11 个下拉、重置恢复 11 个默认、重复键仍报错；旧版只有 6 个动作的偏好会保留旧自定义（如 g/h/j）并补齐新默认键；快速上手卡片显示当前映射（重映射为 K/U 后显示 K 铺满视口 / U 撤销）；抽屉标签条改为**单行横向滚动**，当前标签自动滚入视野（条高仍 25px）。**仅单字母 a–z，无组合键/修饰键重映射；固定 Ctrl/Delete/Escape 不可改；无单项重置/按工作区 keymap；单键撤销/重做/复制/保存可能意外（在输入框或按住修饰键时不触发）；prefs version 仍为 1；标签条无滚轮横滚/溢出菜单/箭头/拖拽滚动；1440×900 下部分标签需滚动（当前项会自动滚入）。** **P2-43 Sequencer 拖拽关键帧改时间**：在 Sequencer 时间线上左右拖动菱形可改关键帧 `at`（拖动中显示 `拖动 at X.XX s` 小提示）；自动夹在相邻关键帧 ±0.01 s 与 `0..时长` 内，保持严格递增；释放后一次 CAS apply（`已拖动 … apply 可 undo`），一次 undo 恢复；纯点击仍只选择并打开 at/值/easing 表单；夹回原值（如首键拖到 0 以下）不产生 apply。**拖拽只改时间 at，值/easing 仍在表单；无纵向拖值、F 曲线/贝塞尔手柄、多键/跨轨拖拽、吸附（仅 0.01 取整+邻键夹取）、ripple；Animator 总览不可拖；需打开 Sequencer 且菱形可见（26px 轨道）；无夹取警告 toast；pointercancel 的视觉位置需重渲染复位；间隔 0.01 s 的键无法移动。** **P2-44 Animator 曲线 F-Curve 视图**：Animator 新增「视图：时间线 | 曲线 F-Curve」切换；曲线视图按轨道绘制 SVG：X/Y/Z 三分量曲线（图例显示各分量 min..max）、关键帧点、可点击关键帧带、选中键竖线/详情、播放头与时间轴；采样与服务端 easing 一致（step 保持起点、smooth = 3u²−2u³、否则线性）；点击曲线上的关键帧与时间线共享选择并可「在 Sequencer 编辑」。**曲线视图只读：不能在图上拖点/改值/改时间、无贝塞尔切线/切线模式、无图上增删关键帧、无独立 F 曲线编辑面板；每分量独立自动范围（仅图例，无数值 y 刻度）；无分量显隐/缩放平移/归一化/幽灵曲线/图上播放头拖拽/轨道过滤；所有轨道堆叠；SVG 拉伸（描边不缩放）。** **P2-45 F 曲线值拖拽编辑**：曲线视图中每个关键帧的 X/Y/Z 分量有透明拖拽手柄（圆点上下拖，`ns-resize`）；向上/下拖改该分量值，实时显示 `Y 1.95 → 2.16` 提示；松开后一次 CAS apply（`已拖动曲线 … <轴>: old → new（apply 可 undo）`），一次 undo 恢复；图表自动范围、圆点、详情跟随；新增「编辑分量：全部 / X / Y / Z」选择器（曲线重叠时选具体分量，只显示该分量的 10 个手柄）；纯点击手柄只选中关键帧。**仅纵向拖单个分量：曲线上不能拖时间（时间拖拽仍在 Sequencer）、不能多键/多选拖拽、无贝塞尔切线/切线模式/图上增删/吸附约束/数值输入；拖拽用旧自动范围（apply 后重新缩放，像素差≠最终视觉差）；常量分量 ±1 范围敏感度任意；2 位小数取整；无巨大值夹取/警告；默认「全部」仍会让重叠手柄叠在一起；选择器只影响手柄；无分量显隐/缩放平移/数值 y 刻度/幽灵曲线/轨道过滤；所有轨道堆叠。** **P2-46 项目缩略图**：另存为项目时把当前 after.png 复制为 `projects/<name>.thumb.png`；`/api/projects` 返回 `has_thumbnail` 与 `thumbnail` URL；新端点 `GET /api/project-thumb?name=…` 返回 PNG；项目弹窗卡片显示 72px 缩略图（无则「无缩略图」），内容库项目行显示 64×40 缩略图；重命名/移入回收站/恢复/彻底删除/清空回收站会同步移动或删除缩略图文件。**缩略图只是另存为时的 after.png 原始拷贝（非专用视口截图，场景编辑/自动保存/重新打开后不更新，需再次另存为刷新）；无封面/帧/裁剪选择，固定 cover 裁切；全尺寸 PNG（约 98–124 KB）无压缩/多尺寸/etag；内置场景、回收站列表、最近/历史、资源库没有缩略图；回收站列表未扩展；JSON 在服务端生命周期外被删会遗留缩略图（仅 gitignore）；无拖拽排序。** **P2-47 镜头序列跨淡**：相机镜头工具栏新增 `#shot-fade` 下拉（0 关 / 0.2 / 0.35 / 0.8 / 1.2 s，默认 0.35 s，存 localStorage `nx.studio.shots.crossfade.v1`，重载保留）；序列播放时，从第 2 个镜头起，先把当前视口截图（640×360 PNG）作为 `#shot-fade-overlay` 盖在视口上，再执行该镜头 apply+渲染，等新 after.png 加载后线性淡出旧画面；0 s 为硬切；单步/列表跳转/撤销不跨淡；停止会立即清掉遮罩。**不是帧精确混合：旧画面是 apply 前的单张静态快照，淡出在新 after.png 加载后才开始（渲染慢时旧画面会停留）；快照不含 gizmo/HUD/运行时帧；仅序列播放有效；每镜头仍 1 次 apply/渲染，跨淡会让序列总时长增加；偏好不随项目保存，无逐镜头缓动/类型（逐镜头跨淡时长覆盖见 P2-48）；停止不会取消已发出的 apply。** **P2-48 逐镜头跨淡覆盖**：每个镜头行新增「跨淡」下拉（跟随全局 / 硬切 0 s / 0.2 / 0.35 / 0.8 / 1.2 s；场景里其他 0–2 s 值会动态显示），localStorage 镜头 `fade_s` 随「写入场景」写入场景 `shots[].fade_s`（0 保留、缺省不写），「从场景载入」/自动同步/另存项目随之往返；序列进入该镜头时优先用 `fade_s`（0=硬切，缺省跟随全局 #shot-fade）。**仅覆盖淡出时长：仍非帧精确；仅序列播放入场（第 1 个镜头/跳转/撤销不淡）；无逐镜头缓动/类型/重叠/转场关键帧、无淡出/循环；0–2 s 夹取，<30 ms 视为硬切；0.5 s 等非预设值只能从场景带入不能手输；本地与场景仍是两份拷贝；旧版二进制会拒绝含 fade_s 的场景。** **P2-49 检查点重命名/两步删除**：历史 / Undo History 检查点行新增「重命名」（内联表单，预填/聚焦、1–120 字符、空白或过长本地拒绝、Esc/取消）与「删除」（两步确认：首次变红「确认删除」，4 秒自动解除，再次点击才删除）；`POST /api/checkpoint-rename` / `POST /api/checkpoint-delete` 只改检查点（标签/移除），不改场景/revision/generation/undo，写审计日志并立即持久化；删除后不可恢复（restore 404），其余检查点仍可恢复、顺序保持；Status 标签仍只读+恢复，并提示到 History 管理。**仅在 History 标签管理（Status 无管理按钮）；删除不可逆、无检查点回收站/撤销/批量清空/多选/排序/标签历史/时间戳/diff/导出/搜索；改名/删除只进审计日志、不是 Jobs 时间线条目；无版本/ETag（并发后写覆盖，过期行 404 刷新）；检查点仍是会话级 FIFO 64 快照（存 state 文件，打开其他场景/项目清空）。** **P2-50 锁定持久化与删除/变换保护**：Outliner 锁定按场景/项目存入 localStorage `nx.studio.locks.v1`（与镜头同一场景 key），刷新/打开项目恢复、失效 id 清理、当前项目重命名迁移；锁定状态不随 undo/redo 变化，删除实体后其锁定记录被清理（撤销后恢复为未锁定）；锁定期间 DETAILS「删除」/ Delete 单删 / DETAILS 数值变换（`set_transform`）均被拒绝（非变换字段仍可编辑），多选删除/成组拖动/Alt 复制此前已跳过锁定。**仅浏览器本地（不写入场景/项目/导出/检查点，不同步）；服务端/prompt/LLM/MCP/undo/检查点恢复不受锁定限制；删除/回收项目会遗留 key（同名项目可能继承）；仅当前项目重命名迁移；锁定仍可改名/换材质/打光/显隐/复制；无多选锁定/全部锁定/锁定列表/快捷键；撤销删除后的实体为未锁定。** **P2-51 镜头库撤销/重做**：镜头场景行新增 `↶ 撤销` / `↷ 重做`（`#shot-undo` / `#shot-redo`，最多 50 步，仅本机镜头库，与场景 apply 的顶部撤销独立）；本机 9 类变更（记录/删除/重命名/更新视角/复制/移动/时长/跨淡覆盖/从场景载入）成功后入栈；撤销/重做写回 localStorage、清空重命名状态、转录 `已撤销/已重做镜头库操作「label」…`，播放中禁用；不改场景 revision/camera/entities；新本机操作清空重做栈；刷新/切换场景/项目重命名重置历史。**仅内存历史（刷新/换场景/重开项目即清空，不写入 localStorage/项目、不同步）；仅本机镜头库操作（写入场景/自动同步/跳转/F 相机移动仍走服务端撤销）；无历史面板/逐条跳转/合并/快捷键；最多 50 步、每条保存整份列表；自动同步开启时撤销/重做会触发一次同步 apply；手动写入场景后再撤销本机会使场景领先（不一致）；撤销「更新视角」只恢复镜头姿态不动相机；撤销删除不重新选中。** 尚未实现全部 Talos 对标项：多槽/跨设备草稿恢复与合并/项目内资产/空白场景预设；套索/替换式框选、层级/父子、Alt 点击复制/实例化、中心枢轴、移动中心环、vertex/edge 吸附与法线对齐（当前 SURFACE 为 AABB 命中、枢轴贴点）、真实几何遮挡环（当前深度淡化、暗半仍可拖）、锁定持久化、吸附值菜单（当前循环）、实时相机预览、光标枢轴/碰撞/俯仰限制/正交相机、帧精确镜头跨淡/逐镜头缓动与类型/剪辑轨/F 曲线/实时帧流；固定 Ctrl 快捷键不可重映射，快速上手卡片仍显示默认键位。

**不能（下一步 P2-1 起，见 `DESIGN_V4.md`）**：

- 运行时目前是**烘焙帧预览**：有 runtime/motion/animator 的场景可 Play/Pause/Step/Reset/scrub；无运动场景的播放仍是 before/after 静态对比。还没有实时 60 fps 循环 / PIE、输入、物理、脚本、骨骼/状态机/混合动画、音频、运行时 UI、网络；遥测只是场景内时间序列的烘焙采样，没有外部/实时数据源、transform/light 绑定、历史回放 UI 或仪表盘；烘焙 16 帧约 4.3–4.7s、24 帧约 6s（持状态锁），预览不持久化（重启/改动后需重新烘焙）。
- 已有 glTF/GLB 几何 + PBR 系数 + glTF 贴图 + scene material 图片贴图 + 可选 Bloom/HDR + Cinematic 的 IBL/SSR/SSAO/体积雾/DOF 等；仍没有音频/字体资产、资产上传/共享库/GLB 缩略图/热重载、glTF sampler/alphaMode、纹理压缩/mip、glTF 骨骼/蒙皮/动画；仍无光追/GI、authored HDRI/light probe、TAA 降噪（会糊 HUD，已移除）、暴露/调色 UI；`overlays` 只覆盖两处温度数值，不是通用 3D 文本/UI 系统；Node mock 未实现 `/api/assets`（资产页会显示不可用）；实时 60 fps 仍未实现。
- 持久化是**部分**：只保存当前场景、检查点快照、最近日志、usage、选中的模型；**undo/redo 栈、generation（恢复后从 0）、待审核批、计时/错误统计不保存**（重启后 generation 变化，旧待审核批会 409）；没有多存档槽/项目切换/页面内 load/检查点批量管理（重命名/两步删除已支持，无批量/清空/撤销）、无备份/迁移；损坏文件会被启动时回退并覆盖。多用户/鉴权/公网 Gateway 仍没有。
- 没有流式输出（prompt 等整段返回）；没有本地 LLM 推理（`nx_llm_local` 仅接口占位，`local/*` 不可选；按你的要求本轮不测试本地）；没有 Bevy 引擎 wasm 实测（只通过核心 crate 的 wasm32 编译检查）；GitHub Actions 的 `nx-ci` 已真跑通过（5/5）。
- 模型 readiness 在服务启动时确定：先启动再设置 key 不会生效，需 `-Stop` 后重新 `.\start-studio.ps1`。新增 key 不会在页面输入（避免浏览器侧存密钥）。

## 5. 故障排查

- **端口 4180 被占用**：`.\start-studio.ps1 -Port 4181`；如果只是已有 Studio 监听，脚本会直接打开已有 URL。`-Stop` 只停本脚本 pidfile 记录的进程。
- **页面显示 mock / 模型下拉全是 not_configured**：确认你是在 `engine` 目录用 `.\start-studio.ps1` 启动（不加 `-NoKey`），终端应显示 provider DeepSeek；或手动设 `$env:DEEPSEEK_API_KEY` 后重新启动。请勿把 key 写进项目文件/提交。
- **改了没生效**：Scene 面板要点“应用更改/应用设置”；检查 409 冲突提示；顶部 `刷新` 或刷新页面重读。
- **渲染很慢/失败**：需要可用 wgpu 适配器（本机 RTX 3080 Ti / Vulkan 实测）；失败时状态不变并在界面/服务端 stderr 给错误；当前不支持改分辨率以外的高负载设置。
- **想彻底重置**：`.\start-studio.ps1 -Stop`，然后用 `.\start-studio.ps1 -Fresh` 启动（等价于忽略 `out/studio/project_state.json` 并重写成初始场景）；`-NoPersist` 可本次完全不读写状态。想连渲染产物一起清掉可删 `engine/out/studio/`（不影响 git；但检查点/状态在 `project_state.json` 里）。如果状态文件损坏或模型不再 ready，服务会记录 `persistence.load_failed` / `persistence.model_fallback` 并退回 `--scene` / 默认模型，不会崩溃。
- **重启后提示 generation/undo 重置**：这是设计预期（完整撤销历史不持久化）；需要严格版本控制时重新读取 `/api/scene` 的 `generation` 再编辑。
- **Node 离线 mock**（无需 Rust/GPU）：`cd engine\apps\studio; $env:PORT='4174'; node server.mjs; node smoke-test.mjs`。注意 Node mock **没有渲染器**（图像是演示静态图，`image_diff=null`，只有 mock 模型 ready）；真效果请用 `nx-studio-server`。

## 6. 相关文档

- 本阶段报告：`P2_1_REPORT.md`（持久化/诊断/demo/发布）、`P2_REPORT.md`（Studio v2）
- 运行时预览：`P2_1_RUNTIME_REPORT.md`、`../rfcs/0006-runtime-preview.md`
- 表现层（P2-2 起步）：`P2_2_REPORT.md`、`../rfcs/0007-materials-and-primitives.md`
- 属性动画（P2-2）：`P2_2_ANIMATION_REPORT.md`、`../rfcs/0008-property-animation.md`
- 数字孪生模型资产（P2-2）：`P2_2_MODEL_ASSETS_REPORT.md`、`../rfcs/0009-model-assets.md`
- glTF 材质贴图（P2-2）：`P2_2_TEXTURES_REPORT.md`、`../rfcs/0010-gltf-textures.md`
- scene material 图片贴图（P2-2）：`P2_2_MATERIAL_TEXTURES_REPORT.md`、`../rfcs/0011-material-textures.md`
- 遥测通道/材质绑定（P2-2）：`P2_2_TELEMETRY_REPORT.md`、`../rfcs/0012-telemetry-bindings.md`
- 室内泵房旗舰 + Bloom + MCP（P2-3）：`P2_3_PUMP_HALL_AND_MCP_REPORT.md`、`../rfcs/0013-bloom-and-pump-hall.md`、`../rfcs/0014-mcp-agent-bridge.md`、`../../crates/nx_mcp/README.md`
- 电影级渲染 + 动态 HUD + 资产浏览器（P2-4）：`P2_4_PHOTO_CINEMATIC_AND_ASSET_BROWSER_REPORT.md`、`../rfcs/0015-cinematic-overlays-alpha.md`、`../rfcs/0016-asset-browser.md`、`../../crates/nx_studio_server/scripts/browser-assets-e2e.mjs`
- 固定步长时钟 + play/query/measure（P2-5）：`P2_5_RUNTIME_CLOCK_AND_PLAY_QUERY_REPORT.md`、`../rfcs/0017-runtime-clock-play-query.md`
- 编辑器视口拾取 + Move gizmo + 可见性（P2-6）：`P2_6_EDITOR_VIEWPORT_PICKING_AND_GIZMO_REPORT.md`、`../rfcs/0018-viewport-picking-and-move-gizmo.md`、`../../crates/nx_studio_server/scripts/browser-editor-e2e.mjs`
- Talos 风格编辑器 Shell + 主题（P2-7）：`P2_7_TALOS_EDITOR_SHELL_AND_THEME_REPORT.md`、`../rfcs/0019-talos-editor-shell-and-theme.md`、`../../crates/nx_studio_server/scripts/browser-shell-e2e.mjs`
- 编辑器变换工具 Rotate / Scale / 空间 / 吸附（P2-8）：`P2_8_EDITOR_TRANSFORM_TOOLS_ROTATE_SCALE_REPORT.md`、`../rfcs/0020-transform-tools-rotate-scale-space-snap.md`、`../../crates/nx_studio_server/scripts/browser-transforms-e2e.mjs`
- 数字孪生 Gallery + 场景选择器（P2-9）：`P2_9_DIGITAL_TWIN_GALLERY_AND_SCENE_PICKER_REPORT.md`、`../rfcs/0021-builtin-scene-picker-and-digital-twin-gallery.md`、`../../crates/nx_studio_server/scripts/browser-scene-picker-e2e.mjs`
- 多选 + 成组变换（P2-10）：`P2_10_MULTISELECT_AND_GROUP_TRANSFORMS_REPORT.md`、`../rfcs/0022-multiselect-group-transforms-pivot.md`、`../../crates/nx_studio_server/scripts/browser-multiselect-e2e.mjs`
- 框选 + Move 平面手柄 + 统一缩放（P2-11）：`P2_11_BOX_SELECT_MOVE_PLANES_UNIFORM_SCALE_REPORT.md`、`../rfcs/0023-box-select-move-planes-uniform-scale.md`、`../../crates/nx_studio_server/scripts/browser-box-handles-e2e.mjs`
- 编辑器易用性：分项吸附 / hover / 右键取消 / 会话锁定（P2-12）：`P2_12_EDITOR_ERGONOMICS_REPORT.md`、`../rfcs/0024-per-type-snap-hover-right-click-locks.md`、`../../crates/nx_studio_server/scripts/browser-editor-ergonomics-e2e.mjs`
- 视口相机导航 + F 聚焦（P2-13）：`P2_13_VIEWPORT_CAMERA_NAVIGATION_REPORT.md`、`../rfcs/0025-viewport-camera-navigation-frame-selected.md`、`../../crates/nx_studio_server/scripts/browser-camera-navigation-e2e.mjs`
- Alt 拖拽复制 / 成组复制删除 / Move 视图环（P2-14）：`P2_14_ALT_DUPLICATE_GROUP_OPS_MOVE_VIEW_RING_REPORT.md`、`../rfcs/0026-alt-drag-duplicate-group-ops-move-view-ring.md`、`../../crates/nx_studio_server/scripts/browser-alt-duplicate-group-e2e.mjs`
- SURFACE 吸附 / 旋转环远半淡化（P2-15）：`P2_15_SURFACE_SNAPPING_RING_FADE_REPORT.md`、`../rfcs/0027-surface-snapping-ring-far-half-fade.md`、`../../crates/nx_studio_server/scripts/browser-surface-snap-ring-fade-e2e.mjs`
- 工作区项目：另存为 / 列表 / 打开（P2-16）：`P2_16_WORKSPACE_PROJECTS_SAVE_OPEN_REPORT.md`、`../rfcs/0028-workspace-projects-save-as-open.md`、`../../crates/nx_studio_server/scripts/browser-projects-e2e.mjs`
- 编辑器偏好 + 快捷键重映射（P2-17）：`P2_17_EDITOR_PREFERENCES_REMAP_SHORTCUTS_REPORT.md`、`../rfcs/0029-editor-preferences-remappable-shortcuts.md`、`../../crates/nx_studio_server/scripts/browser-preferences-e2e.mjs`
- Sequencer-lite：动画时间线与关键帧（P2-18）：`P2_18_SEQUENCER_LITE_ANIMATION_TIMELINE_REPORT.md`、`../rfcs/0030-sequencer-lite-animation-keyframe-editor.md`、`../../crates/nx_studio_server/scripts/browser-sequencer-e2e.mjs`
- 项目重命名/删除、Ctrl+S、脏标记（P2-19）：`P2_19_PROJECT_RENAME_DELETE_SAVE_DIRTY_GUARD_REPORT.md`、`../rfcs/0031-project-rename-delete-save-dirty-guard.md`、`../../crates/nx_studio_server/scripts/browser-project-management-e2e.mjs`
- 相机镜头书签（P2-20）：`P2_20_CAMERA_SHOT_BOOKMARKS_REPORT.md`、`../rfcs/0032-camera-shot-bookmarks.md`、`../../crates/nx_studio_server/scripts/browser-camera-shots-e2e.mjs`
- 输出 / 作业：日志与运行计数（P2-21）：`P2_21_OUTPUT_LOG_JOBS_PANEL_REPORT.md`、`../rfcs/0033-output-log-jobs-panel.md`、`../../crates/nx_studio_server/scripts/browser-output-log-e2e.mjs`
- 中心枢轴模式（P2-22）：`P2_22_CENTRE_PIVOT_MODE_REPORT.md`、`../rfcs/0034-centre-pivot-mode.md`、`../../crates/nx_studio_server/scripts/browser-centre-pivot-e2e.mjs`
- Alt+点击原地复制（P2-23）：`P2_23_ALT_CLICK_DUPLICATE_REPORT.md`、`../rfcs/0035-alt-click-duplicate.md`、`../../crates/nx_studio_server/scripts/browser-alt-click-duplicate-e2e.mjs`
- 项目回收站/恢复 + 新建空白项目（P2-24）：`P2_24_TRASH_RESTORE_AND_NEW_BLANK_PROJECT_REPORT.md`、`../rfcs/0036-project-trash-restore-new-blank-project.md`、`../../crates/nx_studio_server/scripts/browser-trash-new-project-e2e.mjs`
- 相机镜头时长 + 序列播放（P2-25）：`P2_25_CAMERA_SHOT_TIMELINE_DURATIONS_PLAYBACK_REPORT.md`、`../rfcs/0037-camera-shot-durations-and-sequence-playback.md`、`../../crates/nx_studio_server/scripts/browser-camera-shot-timeline-e2e.mjs`
- 回收站彻底删除 / 清空（P2-26）：`P2_26_TRASH_PURGE_AND_EMPTY_REPORT.md`、`../rfcs/0038-trash-permanent-delete-empty-trash.md`、`../../crates/nx_studio_server/scripts/browser-trash-purge-e2e.mjs`
- 相机镜头管理（P2-27）：`P2_27_CAMERA_SHOT_MANAGEMENT_REPORT.md`、`../rfcs/0039-camera-shot-management-rename-update-duplicate-reorder.md`、`../../crates/nx_studio_server/scripts/browser-camera-shot-management-e2e.mjs`
- 镜头写入场景 schema + 同步（P2-28）：`P2_28_CAMERA_SHOTS_IN_SCENE_SCHEMA_REPORT.md`、`../rfcs/0040-camera-shots-in-scene-schema.md`、`../../crates/nx_studio_server/scripts/browser-scene-shots-persist-e2e.mjs`
- 项目自动保存开关（P2-29）：`P2_29_PROJECT_AUTOSAVE_REPORT.md`、`../rfcs/0041-project-autosave-toggle.md`、`../../crates/nx_studio_server/scripts/browser-project-autosave-e2e.mjs`
- 本地草稿/崩溃恢复（P2-30）：`P2_30_DRAFT_CRASH_RECOVERY_REPORT.md`、`../rfcs/0042-draft-crash-recovery.md`、`../../crates/nx_studio_server/scripts/browser-draft-recovery-e2e.mjs`
- Output Log 导出 TXT/JSON（P2-31）：`P2_31_OUTPUT_LOG_EXPORT_REPORT.md`、`../rfcs/0043-output-log-export.md`、`../../crates/nx_studio_server/scripts/browser-output-log-export-e2e.mjs`
- 性能 / Profiler 标签（P2-32）：`P2_32_PROFILER_TAB_REPORT.md`、`../rfcs/0044-profiler-tab-api-timing.md`、`../../crates/nx_studio_server/scripts/browser-profiler-e2e.mjs`
- 镜头自动同步 + 同步状态（P2-33）：`P2_33_CAMERA_SHOT_AUTOSYNC_REPORT.md`、`../rfcs/0045-camera-shot-autosync.md`、`../../crates/nx_studio_server/scripts/browser-shot-autosync-e2e.mjs`
- 作业历史 / Jobs 标签（P2-34）：`P2_34_JOBS_HISTORY_REPORT.md`、`../rfcs/0046-jobs-history-tab.md`、`../../crates/nx_studio_server/scripts/browser-jobs-history-e2e.mjs`
- AABB 中心枢轴（P2-35）：`P2_35_AABB_CENTRE_PIVOT_REPORT.md`、`../rfcs/0047-aabb-centre-pivot.md`、`../../crates/nx_studio_server/scripts/browser-aabb-pivot-e2e.mjs`
- 历史 / Undo History 标签（P2-36）：`P2_36_HISTORY_TAB_REPORT.md`、`../rfcs/0048-history-tab-undo-checkpoints.md`、`../../crates/nx_studio_server/scripts/browser-history-tab-e2e.mjs`
- 大视口布局 / 铺满（P2-37）：`P2_37_LARGE_VIEWPORT_LAYOUT_REPORT.md`、`../rfcs/0049-large-viewport-layout.md`、`../../crates/nx_studio_server/scripts/browser-viewport-layout-e2e.mjs`
- 活动 / Activity 标签（P2-38）：`P2_38_ACTIVITY_TAB_REPORT.md`、`../rfcs/0050-activity-tab-session-feed.md`、`../../crates/nx_studio_server/scripts/browser-activity-tab-e2e.mjs`
- 内容库 / Content 标签（P2-39）：`P2_39_CONTENT_LIBRARY_REPORT.md`、`../rfcs/0051-content-library-tab.md`、`../../crates/nx_studio_server/scripts/browser-content-library-e2e.mjs`
- 资源库 / Library 标签（P2-40）：`P2_40_LIBRARY_TAB_REPORT.md`、`../rfcs/0052-library-tab-visual-assets.md`、`../../crates/nx_studio_server/scripts/browser-library-tab-e2e.mjs`
- 动画 / Animator 标签（P2-41）：`P2_41_ANIMATOR_TAB_REPORT.md`、`../rfcs/0053-animator-tab-overview.md`、`../../crates/nx_studio_server/scripts/browser-animator-tab-e2e.mjs`
- 快捷键扩展 + 单行抽屉标签（P2-42）：`P2_42_SHORTCUT_EXPANSION_REPORT.md`、`../rfcs/0054-shortcut-expansion-tab-overflow.md`、`../../crates/nx_studio_server/scripts/browser-shortcut-expansion-e2e.mjs`
- Sequencer 拖拽关键帧改时间（P2-43）：`P2_43_SEQUENCER_KEY_DRAG_REPORT.md`、`../rfcs/0055-sequencer-keyframe-drag-retime.md`、`../../crates/nx_studio_server/scripts/browser-sequencer-key-drag-e2e.mjs`
- Animator 曲线 F-Curve 视图（P2-44）：`P2_44_ANIMATOR_FCURVE_VIEW_REPORT.md`、`../rfcs/0056-animator-fcurve-view.md`、`../../crates/nx_studio_server/scripts/browser-animator-curves-e2e.mjs`
- F 曲线值拖拽编辑（P2-45）：`P2_45_ANIMATOR_FCURVE_VALUE_DRAG_REPORT.md`、`../rfcs/0057-animator-fcurve-value-drag.md`、`../../crates/nx_studio_server/scripts/browser-animator-curve-drag-e2e.mjs`
- 项目缩略图（P2-46）：`P2_46_PROJECT_THUMBNAILS_REPORT.md`、`../rfcs/0058-project-thumbnails.md`、`../../crates/nx_studio_server/scripts/browser-project-thumbnails-e2e.mjs`
- 镜头序列跨淡（P2-47）：`P2_47_SHOT_CROSSFADE_REPORT.md`、`../rfcs/0059-camera-shot-crossfade.md`、`../../crates/nx_studio_server/scripts/browser-camera-shot-crossfade-e2e.mjs`
- 逐镜头跨淡覆盖（P2-48）：`P2_48_SHOT_FADE_OVERRIDE_REPORT.md`、`../rfcs/0060-camera-shot-fade-override.md`、`../../crates/nx_studio_server/scripts/browser-camera-shot-fade-override-e2e.mjs`
- 检查点重命名/两步删除（P2-49）：`P2_49_CHECKPOINT_MANAGEMENT_REPORT.md`、`../rfcs/0061-checkpoint-rename-delete.md`、`../../crates/nx_studio_server/scripts/browser-checkpoint-management-e2e.mjs`
- 锁定持久化与删除/变换保护（P2-50）：`P2_50_ENTITY_LOCK_PERSISTENCE_REPORT.md`、`../rfcs/0062-entity-lock-persistence.md`、`../../crates/nx_studio_server/scripts/browser-entity-lock-persistence-e2e.mjs`
- 镜头库撤销/重做（P2-51）：`P2_51_SHOT_LIBRARY_UNDO_REDO_REPORT.md`、`../rfcs/0063-shot-library-undo-redo.md`、`../../crates/nx_studio_server/scripts/browser-shot-library-undo-e2e.mjs`
- Talos 对比与路线：`../design/TALOS_ANALYSIS_AND_PLAN.md`
- 产品方向：`../design/DIGITAL_TWIN.md`（数字孪生优先、同时服务游戏）
- Demo 画廊：`../demos/README.md`（在线：<https://wmjxiaojun.github.io/nx-engine/>）
- 设计基线：`../design/DESIGN_V4.md`（仓库内副本；工作区根也有同一份）
- 契约：`../rfcs/0004-studio-operable-api.md`、`../rfcs/0005-local-llm-interface.md`
- 后端：`../crates/nx_studio_server/README.md`；前端：`../apps/studio/README.md`；本地接口：`../crates/nx_llm_local/README.md`
