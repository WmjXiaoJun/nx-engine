# NX Demo Gallery

**NX · LLM-native engine 的公开展示页。** 一句话进，受校验的原子操作出；真渲染，像素级 diff，可撤销，可重放。

- 在线演示（GitHub Pages）：<https://wmjxiaojun.github.io/nx-engine/>
- 仓库：<https://github.com/WmjXiaoJun/nx-engine>
- 本目录就是未来的 **GitHub Pages 站点根**。所有资源引用都是相对路径（没有前导 `/`），可把整个 `demos/` 的内容直接复制到 Pages 分支根目录。

> **所有位图都是引擎实际渲染的。** 场景 PNG 来自 `nx_render_scene`（`nx_bevy_render` / wgpu，debug 构建）；`diff.png` 来自 `nx_image_diff`。没有 AI 生成图片、没有手绘占位、没有后期处理。Studio 截图来自真实 `nx-studio-server` + headless Chrome。

---

## 1. Demo 一览

| # | Demo | 参与方式 | 模型 / 运行 | 关键真实数据 | 素材 |
|---|---|---|---|---|---|
| 01 | **Warm Edit** 暖光改造 | 真实 LLM 工具循环 | `deepseek-flash` · attempts 1 | 74,263 / 230,400 px（32.23%），MAE 7.87，bbox 640×160 @ y 200 | `live-warm/` |
| 02 | **Cool Makeover** 冷色换装 | 真实 LLM 工具循环 | `deepseek-v4-pro` · attempts 1 | 77,490 / 230,400 px（33.63%），MAE 7.75，bbox 640×164 @ y 196 | `live-cool/` |
| 03 | **Tidal Shift** 冷潮改版 | 手写 7 ops 批，无 LLM | `nx apply`，expected_revision 0 | 84,474 / 230,400 px（36.66%），MAE 18.36，bbox 640×164 @ y 196 | `direct-edit/`、`batches/direct-edit-batch.json` |
| 04 | **原创场景** Amber Atelier / Neon Tidal / Daylight Study | 离线原创，无 LLM | `nx validate` + `nx_render_scene` | 960×540，分别为 13/8、18/7、11/7 entities/materials | `scenes/` |
| 04D | **Daylight → Dusk** 灯光研究 | 手写 6 ops 批，无 LLM | `nx apply`，expected_revision 0 | 518,070 / 518,400 px（99.94%），MAE 116.83，全画面 | `daylight-to-dusk/`、`batches/daylight-to-dusk-batch.json` |
| 05 | **History Story** 一次改动的完整寿命 | Studio e2e，mock planner + 真实后端 | headless Chrome，5 张分镜 | rev 0 → 1 → … → 0，gen 0 → 10，applies 2 / undos 5 / redos 2 / restores 1 | `history/` |
| 06 | **Reproduce & data notes** | 页面附录 | 全部可重跑 | 命令入口、数据口径与档案链接 | 本 README |
| 07 | **Orbit Showcase**（Studio 交互式运行时预览） | 不在此静态页内；用 Studio 播放 | `.\start-studio.ps1 -Scene demos\scenes\orbit-showcase.json` | 640×360，fps 8 / 2s → **16 帧**；orbit 相机 + 自转 cube + 绕场 sphere/ice/lantern；烘焙 ~4.3–4.7s | `scenes/orbit-showcase.json` |
| 08 | **Pattern Gallery**（新几何 + 程序化图案 + unlit） | 静态渲染（也可在 Studio 编辑） | `nx_render_scene`；`.\start-studio.ps1 -Scene demos\scenes\pattern-gallery.json` | 960×540，12 实体/7 材质；checker/stripes/grid/dots 图案、cylinder/cone/torus/capsule、unlit 方块、chrome 球 | `scenes/pattern-gallery.{json,png}` |
| 09 | **Animation Showcase**（属性动画 clip + animator + scrub） | Studio 交互式播放/单步/scrub | `.\start-studio.ps1 -Scene demos\scenes\animation-showcase.json` | 640×360，12fps/2s → 24 帧；5 clips / 5 动画实体；linear/step/smooth + animator speed/loop | `scenes/animation-showcase.json` |
| 10 | **Digital Twin Showcase**（glTF/GLB 模型 + glTF/scene-material 贴图 + 遥测绑定 + 数字孪生） | Studio 编辑 MODEL / 材质贴图 / 播放，或静态渲染 | `.\start-studio.ps1 -Scene demos\scenes\digital-twin-showcase.json` | 960×540，14 实体/7 材质/20 帧；导入 26-node GLB 泵站（内嵌遥测屏幕 PNG），甲板四张外置 PBR 贴图 + 外置 emissive 遥测屏，传感器 + 旋转扫描环；2 遥测通道/3 绑定（高温/阀门告警）；材质覆盖可见变化 | `scenes/digital-twin-showcase.{json,png}` |
| 11 | **Digital Twin Pump Hall**（室内旗舰：三泵组 + 全息 HUD + 实时遥测文字 + 电影级渲染） | Studio 编辑/播放，或静态渲染 | `.\start-studio.ps1 -Scene demos\scenes\digital-twin-pump-hall.json` | 1440×810，25 实体/13 场景材质/2 overlays/20 帧；592-node/27-material GLB + 22 张程序化 PNG；三台蓝色泵组、过滤罐、钢结构、湿地面、HUD 卡 + Digital Twin Station、地面/轮毂全息环；2 遥测通道/3 绑定（1.0 s 峰值 HUD A+站变红、HUD C 变琥珀）；`settings.cinematic=true`：延迟 SSR/SSAO + 程序化 IBL + 体积雾/光柱 + HDR/Bloom + FXAA/DOF/色散/暗角；HUD 上 40→94 C 实时文字；`Material.alpha_mode=blend` 全息纱幕 | `scenes/digital-twin-pump-hall.json`、`docs/nx/screenshots/digital-twin-pump-hall*.png` |

页面顺序：Hero → 数字一览 → `01 + 02` Live edits → `03` Direct edit → `04` Original scenes（含 04D）→ `05` History story → `06` Reproduce & data notes → Footer。

> **运行时 demo（交互式）**：`scenes/orbit-showcase.json` 带可选的 `runtime` 与实体 `motion`（spin / orbit）。
> 运行 `.\start-studio.ps1 -Scene demos\scenes\orbit-showcase.json` 后点 **播放 / 暂停 / 单步 / 重置**；
> 这是 P2-1 的**烘焙帧运行时预览**（16 帧 640×360，约 4.3–4.7s 预渲染，不是实时 60fps 模拟）。
> 详见 `docs/nx/P2_1_RUNTIME_REPORT.md`、`docs/rfcs/0006-runtime-preview.md` 与截图 `docs/nx/screenshots/studio-runtime-orbit.png`。

> **表现层 demo（P2-2 起步）**：`scenes/pattern-gallery.json` 用引擎内生成的 256² 程序化纹理与 4 种新 primitive 渲染（`demos/scenes/pattern-gallery.png`）。
> 在 Studio 打开后可在「材质 → PATTERN / UNLIT」改图案/颜色/scale，或添加 圆柱/圆锥/圆环/胶囊 后应用看 After；详见 `docs/nx/P2_2_REPORT.md`、`docs/rfcs/0007-materials-and-primitives.md` 与 `docs/nx/screenshots/pattern-gallery*.png`。
> **属性动画 demo**：`scenes/animation-showcase.json`（24 帧）→ `.\start-studio.ps1 -Scene demos\scenes\animation-showcase.json`；详见 `docs/nx/P2_2_ANIMATION_REPORT.md`。
> **数字孪生 demo**：`scenes/digital-twin-showcase.json` 引用 `assets/models/nx/twin_pump_station.glb` 与 `assets/textures/nx/` 的外置 PNG（甲板四贴图、遥测屏 baseColor+emissive），并带 `telemetry` 通道 + `bindings`（高温/阀门 → 传感器与遥测屏告警色；运行时 20 帧，frame 10 峰值）；详见 `docs/design/DIGITAL_TWIN.md`、`docs/rfcs/0009-model-assets.md`、`docs/rfcs/0010-gltf-textures.md`、`docs/rfcs/0011-material-textures.md`、`docs/rfcs/0012-telemetry-bindings.md`，报告 `docs/nx/P2_2_MODEL_ASSETS_REPORT.md` / `P2_2_TEXTURES_REPORT.md` / `P2_2_MATERIAL_TEXTURES_REPORT.md` / `P2_2_TELEMETRY_REPORT.md`。
> **室内泵房旗舰（P2-3）**：`scenes/digital-twin-pump-hall.json` 是独立的 1440×810 旗舰 demo（旧 demo 是回归 fixture，不动）；`assets/models/nx/facility/north_booster_hall.glb`（592 nodes / 37 meshes / 27 materials / 9 images）、`unit_ui_quad.glb`、`assets/textures/nx/facility/`（22 张原创 PNG，7.23 MB）由 `tools/generate-facility-textures.mjs` / `tools/generate-facility-demo.mjs` 确定性生成。`settings.bloom` 默认 false，只在本 demo 打开；帧 0 与静态图字节一致，帧 10 峰值 HUD A+站红、HUD C 琥珀（vs 帧 0：203,913 px / 17.48%，MAE 3.20 @ threshold 8）。截图 `docs/nx/screenshots/digital-twin-pump-hall{,-peak,-contact-sheet}.png`；详见 `docs/rfcs/0013-bloom-and-pump-hall.md` 与 `docs/nx/P2_3_PUMP_HALL_AND_MCP_REPORT.md`。
> **P2-4 电影级渲染 + 资产浏览器**：同场景开/关 `cinematic` 差异 76.87% px（MAE 9.86）；SSR 无 TAA，静态 vs 帧 0 有 1.94% 随机高光差（MAE 0.24）；帧 0→峰值 19.14%/MAE 2.66。Studio 新增第 4 个 Scene 页签 **资产**：`GET /api/assets`（300 资产=31 模型/269 贴图，30 个 NX 优先）、`GET /api/asset-file` 缩略图、搜索/筛选；模型/贴图可经 apply CAS 写入并 undo；真实 Chrome E2E 14/14，旧 Studio E2E 58/58。截图 `docs/nx/screenshots/studio-assets-browser.png`；详见 `docs/rfcs/0015-cinematic-overlays-alpha.md`、`docs/rfcs/0016-asset-browser.md`、`docs/nx/P2_4_PHOTO_CINEMATIC_AND_ASSET_BROWSER_REPORT.md`。
> **固定步长模拟 + play/query（P2-5）**：Studio 新增琥珀色 `FIXED-STEP SIM · 60 HZ` 条与 SIM 播放/暂停/`+1 tick`/重置；服务端 `POST /api/runtime/control`、`GET /api/runtime/query`、`GET /api/runtime/measure`；`nx-mcp` 新增 `nx_play_*` 4 个工具（共 19）。它推进 60 Hz 逻辑时钟/遥测/动画实体 transform 并返回 preview 帧映射，**但不逐帧渲染**——真实 60fps 视口仍未实现；详见 `docs/rfcs/0017-runtime-clock-play-query.md` 与 `docs/nx/P2_5_RUNTIME_CLOCK_AND_PLAY_QUERY_REPORT.md`、截图 `docs/nx/screenshots/studio-runtime-sim-bar.png`。
> **编辑器拾取 + Move gizmo（P2-6）**：真实后端下可直接在视口渲染图上**单击模型选择**（`POST /api/pick` CPU 射线拾取），选中后出现选区标记与 **X/Y/Z 世界轴 Move gizmo**：拖动轴移动、0.1 m 吸附（Ctrl 关闭）、Esc 取消、松手一次 apply/可 undo；Outliner 眼睛按钮切换 `entities.<id>.hidden`；MCP 新增 `nx_pick`（共 20 tools）。截图 `docs/nx/screenshots/studio-editor-gizmo.png`、`studio-editor-gizmo-moved.png`；详见 `docs/rfcs/0018-viewport-picking-and-move-gizmo.md` 与 `docs/nx/P2_6_EDITOR_VIEWPORT_PICKING_AND_GIZMO_REPORT.md`。仍只有 **Move/单选/AABB**，无 Rotate/Scale、多选、视口相机导航或实时 60fps 渲染。
> **Talos 风格编辑器 Shell（P2-7）**：Studio 界面按 Talos 0.8.3 编辑器指南（The interface / The shell / The theme）重排：菜单栏、单行工具栏、右侧全高 OUTLINER·DETAILS、底部可缩放 Drawer（提示/审核/状态）、全宽状态栏、视口左上场景名+橙色选中 id、Getting started 卡片；参考配色 `#1A1A1A/#242424/#1C1C1C/#383838` + 蓝强调 `#2C7FE8` + 橙色选中、12.5px、3px 圆角。截图 `docs/nx/screenshots/studio-talos-editor-shell.png`、`-review.png`、`-status.png`、`-assets.png`；详见 `docs/rfcs/0019-talos-editor-shell-and-theme.md` 与 `docs/nx/P2_7_TALOS_EDITOR_SHELL_AND_THEME_REPORT.md`。仍是 Web 近似 + PNG 视口。
> **变换工具补全（P2-8）**：视口工具条 `选择 Q / 移动 W / 旋转 E / 缩放 R / 世界·局部 X / 吸附 ON·OFF`；Move 箭头（世界/局部轴、0.1m 吸附），**Rotate** 三轴圆环 + 虚线视图环（10° 吸附，world/local 四元数），**Scale** 局部轴方柄（0.25× 步进）；ghost 预览、Esc 取消、松手一次 apply/undo，Ctrl 临时反转吸附。截图 `docs/nx/screenshots/studio-editor-rotate-gizmo.png`、`studio-editor-scale-gizmo.png`、`studio-editor-transform-toolbar.png`；详见 `docs/rfcs/0020-transform-tools-rotate-scale-space-snap.md` 与 `docs/nx/P2_8_EDITOR_TRANSFORM_TOOLS_ROTATE_SCALE_REPORT.md`。仍是单选/实体原点枢轴；多选、平面/中心环/统一缩放、surface/vertex 吸附和实时帧流仍未实现。
> **数字孪生 Gallery + 场景选择器（P2-9）**：本页 hero 主图与顶部 `#digital-twin` 旗舰章节展示泵房数字孪生：20 帧 @10 fps 烘焙预览 mp4（**非实时渲染**，`demos/digital-twin/pump-hall-preview.mp4`）、静态/峰值/旧 showcase/真实 Studio 图、参数与启动命令；旧“无贴图/无 glTF”的过期说明已更新。Studio 工具栏 `场景…` / 文件→打开场景… / Ctrl+O 打开 8 个内置场景（Digital Twin Pump Hall 排第一）；泵房默认选中 `pump_hall`，密集场景自动隐藏 Getting-started 卡片。截图 `demos/verify/desktop-1440-digital-twin.png`；详见 `docs/rfcs/0021-builtin-scene-picker-and-digital-twin-gallery.md` 与 `docs/nx/P2_9_DIGITAL_TWIN_GALLERY_AND_SCENE_PICKER_REPORT.md`。多选/成组/枢轴已落地。
> **多选 + 成组变换（P2-10）**：Shift/Ctrl 点击 Outliner 或渲染图多选；Ctrl+A 全选；最后选中者为枢轴（橙色左条/小环，`N selected · pivot`）；成组 Move/Rotate/Scale 绕枢轴，一次拖动=一个多 op apply/一次 undo；W/E/R/Q、世界·局部、吸附沿用。截图 `docs/nx/screenshots/studio-editor-multiselect.png`、`studio-editor-group-scale.png`；详见 `docs/rfcs/0022-multiselect-group-transforms-pivot.md` 与 `docs/nx/P2_10_MULTISELECT_AND_GROUP_TRANSFORMS_REPORT.md`。**P2-11 框选 + 平面/等比手柄**：Shift 拖拽橙色框选（`POST /api/pick-box`，投影 AABB 中心 + ≤55% 面积规则排除大地面；Shift 单击=加选）；Move 的 XY/XZ/YZ 平面方块、Scale 的统一缩放中心柄，支持多选成组、一次 apply/undo。截图 `docs/nx/screenshots/studio-editor-box-select.png`、`studio-editor-move-planes.png`、`studio-editor-uniform-scale.png`；详见 `docs/rfcs/0023-box-select-move-planes-uniform-scale.md` 与 `docs/nx/P2_11_BOX_SELECT_MOVE_PLANES_UNIFORM_SCALE_REPORT.md`。**P2-12 编辑器易用性**：GRID/ANGLE/SCALE 分项吸附 chip（单击开关、Shift+点击循环值，总开关保留）；手柄 hover 高亮；右键取消拖动/框选；Outliner 会话级锁定（不写场景/undo；锁 primary 隐藏手柄，锁其他成员跳过成组拖动）。截图 `docs/nx/screenshots/studio-editor-snap-chips-hover.png`、`studio-editor-locked-primary.png`；详见 `docs/rfcs/0024-per-type-snap-hover-right-click-locks.md` 与 `docs/nx/P2_12_EDITOR_ERGONOMICS_REPORT.md`。**P2-13 视口相机导航 + 聚焦**：中键拖拽环绕（绕选中 pivot、保距）、Shift+中键平移、Ctrl/Alt+中键或滚轮推拉、F / 视图→聚焦选中（radius×4、lookAt）；悬停提示实时增量，**松手后一次 apply+重渲染（PNG 视口，非实时）**，右键/Esc 取消，undo 恢复相机。截图 `docs/nx/screenshots/studio-camera-orbit.png`、`studio-camera-frame-selected.png`；详见 `docs/rfcs/0025-viewport-camera-navigation-frame-selected.md` 与 `docs/nx/P2_13_VIEWPORT_CAMERA_NAVIGATION_REPORT.md`。**P2-14 Alt 复制 + 成组操作 + Move 视图环**：Alt+拖拽手柄复制并拖动选中未锁定实体（原件不动、松手 spawn 副本、选中副本、一次 undo 移除）；Ctrl+D 成组复制；Delete 两步确认成组删除（4s、跳过锁定、活动相机顺延、一次 apply/undo）；Move 视图平面环（r=60px、自由移动、无吸附）。截图 `docs/nx/screenshots/studio-editor-alt-duplicate.png`、`studio-editor-group-duplicate.png`、`studio-editor-move-view-ring.png`；详见 `docs/rfcs/0026-alt-drag-duplicate-group-ops-move-view-ring.md` 与 `docs/nx/P2_14_ALT_DUPLICATE_GROUP_OPS_MOVE_VIEW_RING_REPORT.md`。**P2-15 SURFACE 吸附 + 旋转环远半淡化**：`SURFACE` chip（默认关、总开关门控）；移动时 `/api/pick` 排除选中实体、返回 world 命中点，枢轴/组目标贴到 AABB 表面点（覆盖轴/网格），hint/消息显示 ground+点，一次 apply/undo；旋转环远半 0.24 透明度 + 近半不透明 `-front` 覆盖。截图 `docs/nx/screenshots/studio-editor-ring-fade.png`、`studio-editor-surface-snap-drag.png`、`studio-editor-surface-snap-after.png`；详见 `docs/rfcs/0027-surface-snapping-ring-far-half-fade.md` 与 `docs/nx/P2_15_SURFACE_SNAPPING_RING_FADE_REPORT.md`。**P2-16 工作区项目**：工具栏「项目…」/ 文件→项目 / 工作区… 弹窗；另存为 `projects/<name>.json`（场景副本，不改 revision/历史）、项目列表（CURRENT 标记）、打开项目=新会话 rev 0 并重渲染；严格项目名校验。截图 `docs/nx/screenshots/studio-projects-save-as.png`、`studio-projects-opened.png`、`studio-projects-invalid-name.png`；详见 `docs/rfcs/0028-workspace-projects-save-as-open.md` 与 `docs/nx/P2_16_WORKSPACE_PROJECTS_SAVE_OPEN_REPORT.md`。**P2-17 编辑器偏好 + 快捷键重映射**：编辑→编辑器偏好设置… / Ctrl+,；吸附默认与分项开关、6 个可重映射单字母键（唯一校验）、恢复默认、localStorage 持久化（刷新保留）；工具条标题/提示跟随键位。截图 `docs/nx/screenshots/studio-prefs-defaults.png`、`studio-prefs-edited.png`、`studio-prefs-duplicate-error.png`；详见 `docs/rfcs/0029-editor-preferences-remappable-shortcuts.md` 与 `docs/nx/P2_17_EDITOR_PREFERENCES_REMAP_SHORTCUTS_REPORT.md`。**P2-18 Sequencer-lite**：底部 drawer Sequencer 标签；片段选择、轨道 lanes、关键帧菱形、标尺/播放头、播放/暂停/+1/首帧；时间线 scrub 烘焙预览；关键帧 at/X/Y/Z/easing 编辑/删除/添加（CAS apply + undo）。截图 `docs/nx/screenshots/studio-sequencer-initial.png`、`studio-sequencer-key-edited.png`、`studio-sequencer-scrubbed.png`；详见 `docs/rfcs/0030-sequencer-lite-animation-keyframe-editor.md` 与 `docs/nx/P2_18_SEQUENCER_LITE_ANIMATION_TIMELINE_REPORT.md`。**P2-19 项目重命名/删除 + Ctrl+S + 脏标记**：项目卡「重命名」「两步删除」，当前项目删除保护；Ctrl+S / 文件→保存当前项目；`● 项目未保存`；beforeunload 原生提示。截图 `docs/nx/screenshots/studio-projects-renamed.png`、`studio-projects-dirty-unsaved.png`、`studio-projects-current-renamed.png`；详见 `docs/rfcs/0031-project-rename-delete-save-dirty-guard.md` 与 `docs/nx/P2_19_PROJECT_RENAME_DELETE_SAVE_DIRTY_GUARD_REPORT.md`。**P2-20 相机镜头书签**：Sequencer「相机镜头」（任意场景，含无动画 orbit）——记录活动相机 translation/rotation 到本机 localStorage（按场景、最多 24、可选名）；镜头标尺+列表+CURRENT；列表/标尺跳转=一次 apply（必要时切 camera.active）+ undo；上一/下一镜头；删除；刷新保留；当前项目重命名迁移 key。截图 `docs/nx/screenshots/studio-camera-shots-empty.png`、`studio-camera-shots-two.png`、`studio-camera-shots-jumped.png`；详见 `docs/rfcs/0032-camera-shot-bookmarks.md` 与 `docs/nx/P2_20_CAMERA_SHOT_BOOKMARKS_REPORT.md`。**P2-21 输出 / 作业**：drawer「输出 / 作业」；Jobs 摘要（applies/undos/redos/restores/最近 apply、运行时预览状态、日志数）+ 审计日志倒序、级别/搜索过滤、空态与刷新；apply/undo 后实时更新。截图 `docs/nx/screenshots/studio-output-log-initial.png`、`studio-output-log-after-apply.png`、`studio-output-log-search-empty.png`；详见 `docs/rfcs/0033-output-log-jobs-panel.md` 与 `docs/nx/P2_21_OUTPUT_LOG_JOBS_PANEL_REPORT.md`。**P2-22 中心枢轴**：工具条「枢轴: 选择 / 中心」；中心模式多选枢轴=未锁定选中实体原点平均（单选用实体原点；非 AABB 中心），marker/轴/环/手柄画在中心，旋转/缩放绕中心；overlay `N selected · pivot 中心 (primary id)`；切换不增 revision/不持久化/无快捷键。截图 `docs/nx/screenshots/studio-centre-pivot-enabled.png`、`studio-centre-pivot-rotated.png`；详见 `docs/rfcs/0034-centre-pivot-mode.md` 与 `docs/nx/P2_22_CENTRE_PIVOT_MODE_REPORT.md`。**P2-23 Alt+点击复制**：视口 Alt+点击实体（非手柄）→ `/api/pick` 取被点击实体；锁定/空点忽略并记日志；否则原地 spawn 独立副本（`<id>_copy`、`… Copy`、tags copy 非 hero），选中副本，一次 undo；多选只复制被点击实体；Alt+拖手柄仍复制拖拽。截图 `docs/nx/screenshots/studio-alt-click-copied.png`；详见 `docs/rfcs/0035-alt-click-duplicate.md` 与 `docs/nx/P2_23_ALT_CLICK_DUPLICATE_REPORT.md`。**P2-24 项目回收站/恢复 + 新建空白项目**：删除非当前项目移入 `projects/.trash/<name>.json`，弹窗回收站列表 + 恢复（不覆盖现有同名）；「＋ 新建空白项目」用 `examples/nx/blank_scene.json`（camera+sun+ground，rev 0）新建并打开。截图 `docs/nx/screenshots/studio-trash-with-project.png`、`studio-blank-project-opened.png`、`studio-trash-restore-collision.png`；详见 `docs/rfcs/0036-project-trash-restore-new-blank-project.md` 与 `docs/nx/P2_24_TRASH_RESTORE_AND_NEW_BLANK_PROJECT_REPORT.md`。**P2-25 相机镜头时间线**：每个镜头 `duration_s`（默认 1.5 s、0.2–20 可编辑）；`▶ 播放镜头序列` 逐镜头 apply+渲染并等待该镜头时长，PLAYING/状态/控件禁用；`⏹ 停止` 取消后续镜头；仍 localStorage-only。截图 `docs/nx/screenshots/studio-shot-sequence-playing.png`、`studio-shot-sequence-complete.png`；详见 `docs/rfcs/0037-camera-shot-durations-and-sequence-playback.md` 与 `docs/nx/P2_25_CAMERA_SHOT_TIMELINE_DURATIONS_PLAYBACK_REPORT.md`。**P2-26 回收站彻底删除/清空**：「彻底删除」单项目与「清空回收站」均两步确认、`不可恢复`、空时禁用；缺失项 400；恢复仍可用。截图 `docs/nx/screenshots/studio-trash-single-purged.png`、`studio-trash-emptied.png`；详见 `docs/rfcs/0038-trash-permanent-delete-empty-trash.md` 与 `docs/nx/P2_26_TRASH_PURGE_AND_EMPTY_REPORT.md`。**P2-27 相机镜头管理**：「更新视角」「重命名」（内联、空名拒绝）「复制」「↑/↓」排序；仅 localStorage、不改 revision、播放时禁用。截图 `docs/nx/screenshots/studio-shot-management-done.png`；详见 `docs/rfcs/0039-camera-shot-management-rename-update-duplicate-reorder.md` 与 `docs/nx/P2_27_CAMERA_SHOT_MANAGEMENT_REPORT.md`。**P2-28 镜头写入场景**：场景 JSON `shots` + apply `set shots`；「写入场景」一次 apply（+1 rev/可 undo；另存/Ctrl+S 后随项目 JSON 落盘）、「从场景载入」覆盖 localStorage（不改 rev）；打开场景/项目 revision 归零修复。截图 `docs/nx/screenshots/studio-shots-written-to-scene.png`、`studio-shots-scene-saved.png`；详见 `docs/rfcs/0040-camera-shots-in-scene-schema.md` 与 `docs/nx/P2_28_CAMERA_SHOTS_IN_SCENE_SCHEMA_REPORT.md`。**P2-29 项目自动保存**：项目弹窗「自动保存当前项目」开关（默认关、localStorage 记忆）；开启后 apply/undo/redo 后 300ms 防抖写入当前项目、清脏标记、写日志；undo 回退也自动写；内置场景不自动保存；Ctrl+S 仍可用。截图 `docs/nx/screenshots/studio-autosave-modal.png`、`studio-autosave-after-edit.png`、`studio-autosave-off-dirty.png`；详见 `docs/rfcs/0041-project-autosave-toggle.md` 与 `docs/nx/P2_29_PROJECT_AUTOSAVE_REPORT.md`。**P2-30 本地草稿/崩溃恢复**：每次 revision 变更写 `nx.studio.draft.v1`；重新打开若草稿与当前不同显示横幅，可「恢复草稿」（整场景一次 apply，可 undo；overlays 不支持）或「丢弃草稿」；草稿与当前一致则静默清除。截图 `docs/nx/screenshots/studio-draft-recovery-banner.png`、`studio-draft-recovery-restored.png`；详见 `docs/rfcs/0042-draft-crash-recovery.md` 与 `docs/nx/P2_30_DRAFT_CRASH_RECOVERY_REPORT.md`。**P2-31 Output Log 导出**：「导出 TXT」「导出 JSON」按当前级别/搜索过滤下载 `/api/state.log`；含标题/计数头或结构化 JSON；`-filtered` 文件名；零匹配也导出。截图 `docs/nx/screenshots/studio-output-log-export-buttons.png`；详见 `docs/rfcs/0043-output-log-export.md` 与 `docs/nx/P2_31_OUTPUT_LOG_EXPORT_REPORT.md`。**P2-32 性能 / Profiler 标签**（参考 Talos 截图）：新标签 + 状态栏「性能」；`api()` 往返采样（≤300 条）、统计卡、路由 count/avg/p95/max/errors 表、最近 15 条、刷新仅重绘、清空客户端采样。截图 `docs/nx/screenshots/studio-profiler-tab.png`；详见 `docs/rfcs/0044-profiler-tab-api-timing.md` 与 `docs/nx/P2_32_PROFILER_TAB_REPORT.md`。**P2-33 镜头自动同步 + 同步状态**：默认关「自动同步」开关；状态 `✓ 与场景 shots 一致` / `● 本地与场景不一致（N 处差异）`；开启后镜头变更 150ms 防抖自动 `set shots`（+1 rev/可 undo）；删空自动清空场景 shots。截图 `docs/nx/screenshots/studio-shot-autosync-synced.png`；详见 `docs/rfcs/0045-camera-shot-autosync.md` 与 `docs/nx/P2_33_CAMERA_SHOT_AUTOSYNC_REPORT.md`。**P2-34 作业历史 / Jobs 标签**：`nx.studio.jobs.v1` localStorage 操作作业日志（apply/undo/redo/restore/checkpoint/save-project，≤100 条）；统计、状态/类型筛选、revision 方向、清空；刷新保留。截图 `docs/nx/screenshots/studio-jobs-history-tab.png`；详见 `docs/rfcs/0046-jobs-history-tab.md` 与 `docs/nx/P2_34_JOBS_HISTORY_REPORT.md`。**P2-35 AABB 中心枢轴**：`GET /api/bounds` 世界 AABB；「AABB 枢轴」模式（单选=盒中心，多选=并集中心）；marker/轴/旋转缩放绕 AABB；覆盖层显示坐标。截图 `docs/nx/screenshots/studio-aabb-pivot-enabled.png`、`studio-aabb-pivot-rotated.png`；详见 `docs/rfcs/0047-aabb-centre-pivot.md` 与 `docs/nx/P2_35_AABB_CENTRE_PIVOT_REPORT.md`。**P2-36 历史 / Undo History 标签**（参考 Talos 截图）：服务端撤销/重做状态、检查点创建/恢复、Jobs 时间线；标签内撤销/重做按钮。截图 `docs/nx/screenshots/studio-history-tab.png`；详见 `docs/rfcs/0048-history-tab-undo-checkpoints.md` 与 `docs/nx/P2_36_HISTORY_TAB_REPORT.md`。**P2-37 大视口布局**：默认抽屉收起 + 右上「⤢ 铺满」整窗 3D（隐藏右栏/抽屉、控制条叠加）；16:9 画面 443×249 → 908×511 → 铺满 1205×678。截图 `docs/nx/screenshots/studio-viewport-large-default.png`、`studio-viewport-maximized.png`；详见 `docs/rfcs/0049-large-viewport-layout.md` 与 `docs/nx/P2_37_LARGE_VIEWPORT_LAYOUT_REPORT.md`。**P2-38 活动 / Activity 标签**：本会话提示/助手/系统事件流（仅内存，刷新清空；5 筛选/统计/清空/Jobs 与输出日志跳转）。截图 `docs/nx/screenshots/studio-activity-tab.png`；详见 `docs/rfcs/0050-activity-tab-session-feed.md` 与 `docs/nx/P2_38_ACTIVITY_TAB_REPORT.md`。**P2-39 内容库 / Content 标签**：场景/项目/资产只读内容库（搜索、资产类型筛选、加载场景/打开项目新会话、当前标记）。截图 `docs/nx/screenshots/studio-content-library-scenes.png`、`studio-content-library-assets.png`；详见 `docs/rfcs/0051-content-library-tab.md` 与 `docs/nx/P2_39_CONTENT_LIBRARY_REPORT.md`。**P2-40 资源库 / Library 标签**：贴图缩略图/大图预览、模型元数据卡片、搜索/类型/24 页分页（只读）。截图 `docs/nx/screenshots/studio-library-texture-preview.png`、`studio-library-model-preview.png`；详见 `docs/rfcs/0052-library-tab-visual-assets.md` 与 `docs/nx/P2_40_LIBRARY_TAB_REPORT.md`。**P2-41 动画 / Animator 标签**：5 片段总览、轨道/关键帧时间线、标尺播放头定位、在 Sequencer 编辑跳转（总览/定位，编辑仍在 Sequencer）。截图 `docs/nx/screenshots/studio-animator-pulse-key.png`、`studio-animator-bounce-overview.png`；详见 `docs/rfcs/0053-animator-tab-overview.md` 与 `docs/nx/P2_41_ANIMATOR_TAB_REPORT.md`。**P2-42 快捷键扩展 + 单行抽屉标签**：可重映射 6→11（M 铺满视口 / D 复制 / Z 撤销 / Y 重做 / S 保存）；旧偏好兼容补齐；帮助卡片动态显示映射；12 个抽屉标签单行横向滚动并自动滚入当前项。截图 `docs/nx/screenshots/studio-shortcut-prefs-11-actions.png`、`studio-shortcut-tabs-single-row.png`；详见 `docs/rfcs/0054-shortcut-expansion-tab-overflow.md` 与 `docs/nx/P2_42_SHORTCUT_EXPANSION_REPORT.md`。**P2-43 Sequencer 拖拽关键帧改时间**：左右拖菱形改 `at`（邻键/时长夹取、0.01 取整、一次 CAS apply、undo、纯点击仍选键）。截图 `docs/nx/screenshots/studio-sequencer-key-dragged.png`；详见 `docs/rfcs/0055-sequencer-keyframe-drag-retime.md` 与 `docs/nx/P2_43_SEQUENCER_KEY_DRAG_REPORT.md`。**P2-44 Animator 曲线 F-Curve 视图**：时间线/曲线切换；按轨 SVG X/Y/Z 曲线（与服务端 easing 一致采样）、关键帧点/可点键带、选中竖线、播放头；点击键共享选择并跳 Sequencer。截图 `docs/nx/screenshots/studio-animator-curves-bounce.png`、`studio-animator-curves-pulse.png`；详见 `docs/rfcs/0056-animator-fcurve-view.md` 与 `docs/nx/P2_44_ANIMATOR_FCURVE_VIEW_REPORT.md`。**P2-45 F 曲线值拖拽编辑**：曲线视图每键 X/Y/Z 透明手柄上下拖改分量值（图表自动范围/详情跟随、一次 CAS apply + undo、纯点击仍选中）；「编辑分量」选择器解决重叠。截图 `docs/nx/screenshots/studio-animator-curve-y-dragged.png`；详见 `docs/rfcs/0057-animator-fcurve-value-drag.md` 与 `docs/nx/P2_45_ANIMATOR_FCURVE_VALUE_DRAG_REPORT.md`。**P2-46 项目缩略图**：另存为项目复制 after.png → `/api/project-thumb`；项目卡片/内容库项目行显示真实缩略图；重命名/回收站/恢复/彻底删除同步处理。截图 `docs/nx/screenshots/studio-project-thumbnail-modal.png`、`studio-project-thumbnail-content.png`；详见 `docs/rfcs/0058-project-thumbnails.md` 与 `docs/nx/P2_46_PROJECT_THUMBNAILS_REPORT.md`。**P2-47 镜头序列跨淡**：`#shot-fade`（0/0.2/0.35/0.8/1.2 s，默认 0.35 s，localStorage `nx.studio.shots.crossfade.v1`）；序列播放第 2 个镜头起把旧视口截图盖在 `#viewport-stage`，等新 after.png 加载后线性淡出；0 s 硬切；单步/跳转不跨淡；停止清遮罩；截图 `docs/nx/screenshots/studio-shot-crossfade-{toolbar,mid,done}.png`；详见 `docs/rfcs/0059-camera-shot-crossfade.md` 与 `docs/nx/P2_47_SHOT_CROSSFADE_REPORT.md`。**P2-48 逐镜头跨淡覆盖**：镜头行新增「跨淡」下拉（跟随全局 / 硬切 0 s / 0.2 / 0.35 / 0.8 / 1.2 s），写入场景 `shots[].fade_s`（0..2 s，0 保留、缺省省略，越界 422）并随项目/自动同步/场景载入往返；序列进入该镜头时用其覆盖时长，缺省跟随全局；截图 `docs/nx/screenshots/studio-shot-fade-override-{ui,done}.png`；详见 `docs/rfcs/0060-camera-shot-fade-override.md` 与 `docs/nx/P2_48_SHOT_FADE_OVERRIDE_REPORT.md`。**P2-49 检查点重命名/两步删除**：History 检查点行新增 恢复/重命名/删除；内联重命名表单（1–120 字符、空白/过长本地拒绝）；删除两步确认（`确认删除`+btn-danger、4 秒自动解除）；`POST /api/checkpoint-rename` / `/api/checkpoint-delete` 只改检查点、不改场景/revision/generation/undo、审计日志+持久化；删除后 restore 404；截图 `docs/nx/screenshots/studio-checkpoint-{rename-inline,delete-armed,management-done}.png`；详见 `docs/rfcs/0061-checkpoint-rename-delete.md` 与 `docs/nx/P2_49_CHECKPOINT_MANAGEMENT_REPORT.md`。**P2-50 锁定持久化 + 删除/变换保护**：Outliner 锁定存 localStorage `nx.studio.locks.v1`（按场景/项目 key，刷新/打开项目恢复、失效清理、当前项目重命名迁移）；锁定期间 Delete 键/DETAILS 删除/数值变换（`set_transform`）均被拒绝；多选/成组/Alt 此前已跳过；截图 `docs/nx/screenshots/studio-lock-{locked,restored-after-reload,delete-blocked,project-renamed}.png`；详见 `docs/rfcs/0062-entity-lock-persistence.md` 与 `docs/nx/P2_50_ENTITY_LOCK_PERSISTENCE_REPORT.md`。**P2-51 镜头库撤销/重做**：镜头场景行 `#shot-undo` / `#shot-redo`（↶ 撤销 / ↷ 重做，仅本机镜头库，最多 50 步）；记录/删除/重命名/更新视角/复制/移动/时长/跨淡覆盖/从场景载入成功后入栈；撤销/重做写回 localStorage、转录 `已撤销/已重做镜头库操作「label」…`，不改场景 revision/camera；播放中禁用；新本机操作清空重做；刷新/换场景重置历史；截图 `docs/nx/screenshots/studio-shot-library-{undo,redo,final}.png`；详见 `docs/rfcs/0063-shot-library-undo-redo.md` 与 `docs/nx/P2_51_SHOT_LIBRARY_UNDO_REDO_REPORT.md`。仍未实现：小窗断点/全屏 API/抽屉高度持久化、Profiler 主线程/GPU/帧级与导出、多槽/跨设备草稿恢复与合并、项目资产/空白场景预设、套索/替换框选、层级/实例化/移动中心环/AABB 盒角吸附与动画 bounds/vertex-edge 吸附与法线对齐/真实环遮挡/多选锁定与全部锁定（持久化+删除/变换保护已在 P2-50 完成）、吸附值菜单、实时相机预览/光标枢轴/正交相机、相机镜头双向同步/冲突合并/帧精确跨淡（当前为单张旧帧快照遮罩；逐镜头淡出时长已可覆盖）/逐镜头缓动与类型/剪辑/循环/暂停/seek、镜头库多选/拖拽排序（本机 undo/redo 已在 P2-51 完成）、检查点批量/清空/导出/逐条 diff（重命名+两步删除已有）、服务端 Jobs 后台队列/调度/取消/进度/日志清理/流式、剪辑轨/F曲线/实时动画求值/实时帧流；固定 Ctrl 键不可重映射，快速上手卡片仍显示默认键位。
> **Agent/MCP**：`crates/nx_mcp` 的 `nx-mcp` 可让外部 AI 助手通过 MCP 读取/编辑/回滚/渲染 NX Studio；配置与工具见 `crates/nx_mcp/README.md`、`docs/rfcs/0014-mcp-agent-bridge.md`；路线见 `docs/design/TALOS_ANALYSIS_AND_PLAN.md`。

---

## 2. 每个 demo 是什么

### 01 · Warm Edit（真实 DeepSeek Flash）

- **Prompt**（2026-12-17）：

  > Make the scene feel warm: warm the sunlight, warm the ground, and rename the hero cube to Ember Cube.

- **过程**：`nx_llm_loop_demo` 把 `examples/nx/minimal_scene.json` 和 `apply` 工具描述发给 DeepSeek；模型返回一次工具调用，批被 `nx_commands::SceneStore` 校验并提交（revision 0 → 1），随后渲染 before / after 并用 `nx_image_diff` 计量。`attempts = 1`，`visual_change = true`。
- **实际改动**（`scene_after.json` 对照 `minimal_scene.json`）：
  - `sun.color`：`[1.0, 0.93, 0.84]` → `[1.0, 0.72, 0.45]`（强度仍为 10000）
  - `ground.base_color`：`[0.22, 0.24, 0.22]` → `[0.34, 0.27, 0.18]`
  - `hero_cube.name`：`Hero Cube` → `Ember Cube`
- **Changed**：entities `hero_cube`, `sun`；materials `ground`；settings 未变。
- **指标**（`live-warm/result.json`，`threshold = 8`）：changed 74,263 / 230,400（32.23%），MAE 7.87，max abs error 108，bbox 640×160 @ (0, 200)。
- **素材**：`live-warm/before.png`、`after.png`、`diff.png`、`result.json`、`scene_after.json`、`run.out.txt`、`run.err.txt`（原始素材，未修改）。

### 02 · Cool Makeover（真实 DeepSeek V4 Pro）

- **Prompt**（2026-12-17）：

  > Give the scene a cool, frosty look: make the sunlight icy blue, make the ground cold steel, and rename the hero cube to Frost Cube.

- **实际改动**：
  - `sun.color`：`[1.0, 0.93, 0.84]` → `[0.45, 0.7, 1.0]`（强度不变）
  - `ground.mesh.material`：`ground` → `steel`（“冷钢地面”是让地面实体改引用钢材质量，材质表本身未变）
  - `hero_cube.name`：`Hero Cube` → `Frost Cube`
- **Changed**：entities `ground`, `hero_cube`, `sun`；没有 changed material；settings 未变。
- **指标**：changed 77,490 / 230,400（33.63%），MAE 7.75，max abs error 130，bbox 640×164 @ (0, 196)。
- **素材**：`live-cool/`（结构同 `live-warm/`）。

> 两次 Live 运行各只发起 **1 次真实 DeepSeek API 调用**（`attempts = 1`），失败重试 0 次。API key 来自本机 DSH 凭据，只进入进程环境，没有写进仓库、页面或截图。

### 03 · Tidal Shift（手写 ops，无 LLM）

- 起点是 `examples/nx/minimal_scene.json` 的副本 `direct-edit/before.json`。
- 批：`batches/direct-edit-batch.json`，`expected_revision: 0`，**7 个 ops**：
  1. `set` 整个 `materials` 映射（ground / red_metal / steel 改值，新增 `glacier`）
  2. `spawn` `tide_orb`（glacier 高光球，位置 `[0.65, 0.66, 0.5]`，scale 1.32）
  3. `spawn` `lantern`（暖色 point light，intensity 115000，range 9）
  4. `set_transform` `hero_cube` → translation `[-1.0, 0.55, 0.1]`，rotation `[0, -20, 0]`，scale `[1.1, 1.1, 1.1]`
  5. `set_transform` `steel_sphere` → translation `[2.12, 0.55, 0.1]`，scale `[1.05, 1.05, 1.05]`
  6. `set_light` `sun` → color `[0.48, 0.7, 1.0]`，intensity 10500
  7. `rename` `hero_cube` → `Tide Cube`
- 结果：revision 0 → 1；entities 5 → 7，materials 3 → 4；settings 未变。
- **Changed**：added entities `lantern`, `tide_orb`；changed entities `hero_cube`, `steel_sphere`, `sun`；added material `glacier`；changed materials `ground`, `red_metal`, `steel`。
- **指标**：changed 84,474 / 230,400（36.66%），MAE 18.36，max abs error 242，bbox 640×164 @ (0, 196)。
- **素材**：`direct-edit/before.json`（minimal 副本）、`after.json`（rev 1）、`before.png`、`after.png`、`diff.png`、`metrics.json`、`apply.json`（`nx apply --json` 原始输出）、`diff.json`（`nx_image_diff --json` 原始输出）、`scene-diff.json`。

### 04 · 原创场景（离线，无 LLM）

三个 960×540 场景，只用当前引擎能力：cube / sphere / plane、PBR 材质（base_color / metallic / roughness / emissive）、directional / point 灯光、透视相机、`settings.clear_color`。全部通过 `nx validate`，PNG 由 `nx_render_scene` 渲染。

| 文件 | 风格 | 构成 | entities / materials | 灯光 |
|---|---|---|---|---|
| `scenes/amber-atelier.json` | Amber Atelier · 琥珀工作室，暖色静物 | 蜂蜜色球体 + 青铜方碑 + 余烬珠 + 铬球 + 玄武岩台座 | 13 / 8 | directional key 6000 · point ember_fill 85000（range 9）· directional cool rim 1800 |
| `scenes/neon-tidal.json` | Neon Tidal · 霓虹潮汐，冷色夜景 | 三块巨石门框 + 青/品红自发光球 + 霓虹管 + 湿玄武岩地面 | 18 / 7 | point cyan 340000（range 11）· point magenta 230000（range 10）· directional moon_key 3600 |
| `scenes/daylight-study.json` | Daylight Study · 日光习作，高调棚拍 | 朱红哑光球 + 粉笔色台座 + 墨色高塔 + 钴蓝方块 + 拉丝金属球 | 11 / 7 | directional sun_key 7600 · directional sky_fill 1900 |

- 材质亮点：`honey`（metallic 0.32 / roughness 0.16 / emissive）、`chrome`（0.95 / 0.16）、`ember`（emissive 3.2, 1.05, 0.28）、`cyan_glow` / `magenta_glow`（emissive）、`wet_basalt`（metallic 0.30 / roughness 0.26）、`brushed`（metallic 0.85 / roughness 0.30）。
- 灯光上限 / 约束只用了现有 schema 的字段；没有新增引擎能力。

#### 04D · Daylight → Dusk（手写批，无 LLM）

- 对 `scenes/daylight-study.json` 的副本 `daylight-to-dusk/before.json` 跑 `batches/daylight-to-dusk-batch.json`（`expected_revision: 0`，**6 个 ops**）：改 `settings.clear_color`、压低太阳角度、太阳转橙（4200）、天光转冷（900）、整组 7 个材质换暮色调、`spawn` 暖色点光 `dusk_lamp`。
- 结果：revision 0 → 1；entities 11 → 12；settings changed；changed entities `sky_fill`, `sun_key`；changed materials `backdrop`, `brushed`, `chalk`, `cobalt`, `ink`, `sand`, `vermilion`。
- **指标**：518,070 / 518,400 px（99.94%），MAE 116.83，max abs error 240，bbox 960×540（全画面）。
- 说明：全画面调色让几乎所有像素都变了，所以 changed ratio 接近 100%，这是预期值。
- **素材**：`daylight-to-dusk/` 的 `before.json` / `after.json` / `before.png` / `after.png` / `diff.png` / `metrics.json` / `apply.json` / `diff.json`。

### 05 · History Story（Studio v2 真实 e2e 截图）

- **来源**：Studio v2 的 e2e 运行，**mock planner + 真实 `nx-studio-server` 后端**，headless Chrome，1424×805 截图。运行于 2026-12-17 20:23（+08；服务日志 `started_at: 2026-12-17T12:23:45Z`），端口 4184。
- **不是真实 DeepSeek 截图**。真实 DeepSeek 的两条运行是 01 与 02；`history/studio-v2-deepseek.png` 是 Studio v2 的 DeepSeek 模式首页（真实截图，1440×900），只说明界面形态。
- **故事线**（页面可切换 5 个分镜）：
  1. `e2e-pending.png` 待审核：3 个 ops 的 `apply` 批待审；rev 0、gen 0；`expected_revision 0` + `expected_generation 0`；场景尚未改变。
  2. `e2e-accepted.png` 已接受：rev 0 → 1，gen 0 → 1，applies 1；像素差异 74,992 / 230,400（32.55%），MAE 10.36，bbox 640×164 @ (0, 196)；undo 深度 1。
  3. `e2e-checkpoint.png` 检查点：undo → redo → undo 后 rev 0 / gen 4，创建 `cp-1`（label `e2e-checkpoint`，rev 0 / gen 4）；checkpoint 不改变 rev / gen / undo / redo。
  4. `e2e-restored.png` 已恢复：第二次 prompt 接受后 rev 1 / gen 5；从 `cp-1` 恢复 → rev 2 / gen 6（revision 前进，不是倒带），进入 undo 栈；随后 undo → rev 1 / gen 7，redo → rev 2 / gen 8。
  5. `e2e-final.png` 最终态：undo / redo / undo ×2 后刷新：rev 0 / gen 10；applies 2、undos 5、redos 2、restores 1；`cp-1` 仍在，redo 可用。
- **语义**（页面同款）：
  - `undo`：回到上一个快照；revision 数值可回退，generation 仍 +1。
  - `redo`：重做被撤销的一步；revision 再前进，generation 继续 +1。
  - `checkpoint`：保存当前场景快照（上限 64，FIFO）；不改变 revision / generation / undo / redo。
  - `restore`：把检查点内容作为一次新提交恢复；revision +1、generation +1，进入 undo 栈。
  - undo / redo 栈上限 128。
- **素材**：`history/e2e-*.png`、`history/studio-v2-deepseek.png`、`history/e2e-result.json`（从 `out/studio/verify/` 复制，原文件未动；5 张截图与 result 来自同一次运行，自洽）。`out/studio/verify/` 是临时输出，之后可能被再次运行覆盖；**发布素材以 `demos/history/` 为准**。
- 注意：这次 Studio e2e 使用的内置 `warm_light` 批（`examples/nx/warm_light_batch.json`）与 01 的真实 DeepSeek 输出数值不同，所以它的像素指标（32.55% / MAE 10.36）与 01（32.23% / 7.87）**不可横向比较**，属于两次独立运行。

---

## 3. 目录 / 文件清单

```text
engine/demos/
├─ index.html                 静态画廊（零外部依赖；所有内容与数据都内联在 HTML 中，无 fetch）
├─ style.css                  单主题深色样式 + 响应式
├─ app.js                     before/after/diff 滑块、历史分镜、灯箱、复制、导航高亮、入场动画（均可降级）
├─ README.md                  本文件
├─ live-warm/                 真实 DeepSeek Flash run（原始素材，只读未改）
│  ├─ before.png after.png diff.png  result.json  scene_after.json  run.out.txt  run.err.txt
├─ live-cool/                 真实 DeepSeek V4 Pro run（原始素材，只读未改）
│  └─ before.png after.png diff.png  result.json  scene_after.json  run.out.txt  run.err.txt
├─ direct-edit/
│  ├─ before.json after.json  before.png after.png diff.png
│  ├─ metrics.json           聚合后的真实数字（来自 apply.json / diff.json）
│  ├─ apply.json             nx apply --json 原始输出
│  └─ diff.json scene-diff.json
├─ batches/
│  ├─ direct-edit-batch.json          7 ops
│  └─ daylight-to-dusk-batch.json     6 ops
├─ scenes/
│  ├─ amber-atelier.json / .png
│  ├─ neon-tidal.json / .png
│  └─ daylight-study.json / .png
├─ daylight-to-dusk/
│  ├─ before.json after.json  before.png after.png diff.png
│  ├─ metrics.json  apply.json  diff.json
├─ history/
│  ├─ e2e-pending.png e2e-accepted.png e2e-checkpoint.png e2e-restored.png e2e-final.png
│  ├─ studio-v2-deepseek.png
│  └─ e2e-result.json
└─ verify/
   ├─ check.mjs               headless Chrome 验收脚本（Node >= 22，零 npm 依赖）
   ├─ report.json             42 项检查、console / network 结果
   └─ *.png                   1440×900 与 390×844 截图 + 分章节 / 交互 / 灯箱截图
```

`metrics.json` 字段：`demo`、`kind`、`date`、`source_scene`、`batch`、`expected_revision`、`ops`、`op_names`、`revision_before/after`、`changed`（来自 apply 输出）、`image_diff`（来自 nx_image_diff 输出）、`renderer`、`diff_tool`、`llm_calls`。每个数字都能在对应的 `apply.json` / `diff.json` / `result.json` 里找到原值。

---

## 4. 复现

### 4.0 前置

在 `engine\` 目录、PowerShell 下执行。默认使用已构建的 debug 二进制：

```text
target\debug\nx.exe                       (nx_cli)
target\debug\nx_render_scene.exe          (nx_bevy_render)
target\debug\nx_image_diff.exe
target\debug\nx_llm_loop_demo.exe         (nx_demo)
target\debug\nx-studio-server.exe
```

若二进制不存在，先构建（debug）：

```powershell
cargo build -p nx_cli -p nx_bevy_render -p nx_image_diff -p nx_demo
```

> 仅渲染类 demo 需要可用的 wgpu 适配器。**不要跑 release**。真实 LLM 调用会消耗你的 API 额度。

### 4.1 原创场景：validate + render

```powershell
.\target\debug\nx.exe validate demos\scenes\amber-atelier.json
.\target\debug\nx.exe validate demos\scenes\neon-tidal.json
.\target\debug\nx.exe validate demos\scenes\daylight-study.json

.\target\debug\nx_render_scene.exe demos\scenes\amber-atelier.json  demos\scenes\amber-atelier.png
.\target\debug\nx_render_scene.exe demos\scenes\neon-tidal.json     demos\scenes\neon-tidal.png
.\target\debug\nx_render_scene.exe demos\scenes\daylight-study.json demos\scenes\daylight-study.png
```

本仓库实测：三个场景均 `ok`，分别 13 / 18 / 11 entities、8 / 7 / 7 materials；PNG 960×540；每个渲染约 2–3 秒（`rendered 960x540 scene in 27 frames`）。

### 4.2 Direct edit：apply → render → diff

为避免覆盖已发布素材，先复制到 `out\repro\`：

```powershell
New-Item -ItemType Directory -Force out\repro | Out-Null
Copy-Item demos\direct-edit\before.json out\repro\direct.json
.\target\debug\nx_render_scene.exe out\repro\direct.json out\repro\before.png
.\target\debug\nx.exe apply out\repro\direct.json --batch demos\batches\direct-edit-batch.json --write --json
.\target\debug\nx_render_scene.exe out\repro\direct.json out\repro\after.png
.\target\debug\nx_image_diff.exe out\repro\before.png out\repro\after.png --threshold 8 --out out\repro\diff.png --json
```

- `nx apply` 应输出 `"applied_ops": 7`、`"revision": 1` 与 `changed`（added entities `lantern`, `tide_orb`；changed entities `hero_cube`, `steel_sphere`, `sun`；added material `glacier`；changed materials `ground`, `red_metal`, `steel`）。
- `nx_image_diff` 应输出 `changed_pixels: 84474`、`changed_ratio: 0.366640625`、`mean_abs_error: 18.359466145833334`、`max_abs_error: 242`、`bbox {x:0,y:196,width:640,height:164}`、`threshold: 8`。
- 逐字节对比 `demos\direct-edit\before.json` 与 `minimal_scene.json` 应一致；`after.json` 即发布版本（revision 1）。
- 交付前已按上述命令在 `out\repro-check` 重跑一遍：生成的 `direct.json` 与 `demos\direct-edit\after.json` SHA-256 一致，`diff.png` 与发布版本逐字节一致，`nx_image_diff` 的 JSON 也与 `direct-edit/diff.json` 相同；dusk 批的 `after.json` 同样逐字节一致。重跑产物已清理。

Daylight → Dusk 同理：

```powershell
Copy-Item demos\daylight-to-dusk\before.json out\repro\dusk.json
.\target\debug\nx_render_scene.exe out\repro\dusk.json out\repro\dusk-before.png
.\target\debug\nx.exe apply out\repro\dusk.json --batch demos\batches\daylight-to-dusk-batch.json --write --json
.\target\debug\nx_render_scene.exe out\repro\dusk.json out\repro\dusk-after.png
.\target\debug\nx_image_diff.exe out\repro\dusk-before.png out\repro\dusk-after.png --threshold 8 --out out\repro\dusk-diff.png --json
```

应得到 `applied_ops: 6`、`changed_pixels: 518070`、`changed_ratio: 0.999363425925926`、`mean_abs_error: 116.82608121141975`。

> 发布时的 `demos\direct-edit\after.json` 与 `demos\daylight-to-dusk\after.json` 就是在 `before.json` 副本上执行上面 `nx apply ... --write` 得到的；`apply.json` / `diff.json` / `scene-diff.json` 是原始 JSON 输出（已规范为 UTF-8）。

### 4.3 Live edits：真实 DeepSeek（花钱、需要 key）

```powershell
$env:DEEPSEEK_API_KEY = "<your DeepSeek key>"
$env:NX_DEEPSEEK_MODEL = "deepseek-flash"
.\target\debug\nx_llm_loop_demo.exe --scene examples\nx\minimal_scene.json `
  --request "Make the scene feel warm: warm the sunlight, warm the ground, and rename the hero cube to Ember Cube." `
  --out-dir out\repro\warm
```

Cool Makeover：

```powershell
$env:NX_DEEPSEEK_MODEL = "deepseek-v4-pro"
.\target\debug\nx_llm_loop_demo.exe --scene examples\nx\minimal_scene.json `
  --request "Give the scene a cool, frosty look: make the sunlight icy blue, make the ground cold steel, and rename the hero cube to Frost Cube." `
  --out-dir out\repro\cool
```

- 输出：`before.png` / `after.png` / `diff.png` / `scene_after.json` 落在 `--out-dir`；stdout 有两段 JSON（摘要 + undo 结果），摘要字段与 `live-warm/result.json` 相同。
- 发布的素材是 2026-12-17 用 `demos/live-warm`、`demos/live-cool` 作为 `--out-dir` 直接写出的（页面与 README 使用发布时的原始 `result.json` 数字）。复现时请用新的输出目录，避免覆盖。
- **模型可能返回不同的 ops / 数值**；`attempts` 也可能因校验失败而增加。**不要提交 key。** 本页不展示 key、token usage 或费用。

### 4.4 History Story：Studio e2e

需要一台上线即全新的 mock 模式服务（脚本头注释说明 e2e 会改状态，必须重启服务在干净状态上跑）：

```powershell
.\start-studio.ps1 -NoKey -NoBrowser -Port 4184
node crates\nx_studio_server\scripts\browser-e2e.mjs http://127.0.0.1:4184
.\start-studio.ps1 -Stop
```

- 默认截图与 `e2e-result.json` 输出到 `out/studio/verify/`；发布时把 5 张 `e2e-*.png`、`e2e-result.json` 和 `studio-v2-deepseek.png` 复制进 `history/`。
- 发布素材对应 2026-12-17 20:23（+08）的那次 e2e 运行；之后 `out/studio/verify/` 可能被重跑覆盖，`demos/history/` 里的截图与 `e2e-result.json` 是那次运行的自洽快照。
- `studio-v2-deepseek.png` 是 DeepSeek 模式首页真实截图（1440×900），不是 e2e 时间线的一部分。

### 4.5 在 Studio 里打开这些场景

```powershell
# 原创场景：查看 / 直接编辑（mock planner 的固定 warm 批只适用于 minimal 系列场景）
.\start-studio.ps1 -NoKey -Scene demos\scenes\amber-atelier.json
.\start-studio.ps1 -NoKey -Scene demos\scenes\neon-tidal.json
.\start-studio.ps1 -NoKey -Scene demos\scenes\daylight-study.json

# minimal 系列：mock 的 warm 批可以跑
.\start-studio.ps1 -NoKey -Scene demos\direct-edit\before.json
.\start-studio.ps1 -NoKey -Scene demos\direct-edit\after.json

# 真实 DeepSeek：去掉 -NoKey（会读写本机凭据，调用会消耗额度）
.\start-studio.ps1 -Scene demos\scenes\daylight-study.json
```

`start-studio.ps1 -Scene <path>` 会以 `-Fresh` 方式启动，并忽略已持久化的 Studio 项目状态。Studio 默认绑定 `127.0.0.1`，没有鉴权，**不要暴露到公网**。

### 4.6 本地预览页面 & 验收

```powershell
cd engine\demos
python -m http.server 8000
# 打开 http://127.0.0.1:8000/
```

也可以直接双击 `demos\index.html`（`file://`）：页面没有任何 `fetch`，数据全部内联，CSS / JS / 图片都是相对路径。验收脚本里也包含一次 `file://` 检查。

```powershell
cd engine
node demos\verify\check.mjs
```

脚本会自己起一个临时静态服务器、启动 headless Chrome（默认 `C:\Program Files\Google\Chrome\Application\chrome.exe`，可用 `CHROME_PATH` 覆盖；CDP 端口默认 9341，可用 `CDP_PORT` 覆盖），以 1440×900 与 390×844 运行页面，测试：

- 4 个 before/after/diff 对比器（Before / Split / After / Diff 切换、滑块、真实指针拖拽、键盘滑块 → split）；
- 5 个历史分镜 tab（鼠标 + 方向键 + Home/End，隐藏面板只有一个，图片 1424 px 载入）；
- 灯箱（打开、标题、原图、Esc 关闭、焦点回到触发者、关闭按钮）、复制按钮反馈、当前章节导航高亮；
- 图片全部加载、alt 文本、真实指标存在、无 em dash、无外部资源；
- 1440 / 390 无横向溢出、手机端单列布局、导航第二行、灯箱在视口内；
- `file://` 双击路径；
- 全程 **console error / 未捕获异常 / 失败请求 / 4xx-5xx**（要求 0）。

验收结果见 `verify/report.json`（当前：**42/42 通过，0 个 console/network 问题**）。截图：

| 文件 | 内容 |
|---|---|
| `verify/desktop-1440x900.png` | 1440×900 首屏 |
| `verify/mobile-390x844.png` | 390×844 首屏 |
| `verify/desktop-full.png` / `verify/mobile-full.png` | 整页长图（揭示动画已触发） |
| `verify/desktop-1440-{live,direct,scenes,history,reproduce}.png` | 1440 各章节首屏 |
| `verify/mobile-390-{live,direct,scenes,history,reproduce}.png` | 390 各章节首屏 |
| `verify/desktop-warm-diff.png` | Warm Edit 切到 Diff 模式 |
| `verify/desktop-history-restored.png` | History 切到 Restored 分镜 |
| `verify/desktop-lightbox.png` | 场景灯箱打开状态 |

脚本的临时 Chrome profile 放在 `out/demo-site-verify/`，结束时会自动删除。

---

## 5. 数据与诚实说明

1. **图像来源**：所有场景 / 对比图来自引擎真实渲染（`nx_render_scene`，`nx_bevy_render` + wgpu，debug build，27 frames）；`diff.png` 来自 `nx_image_diff`；Studio 截图来自真实后端 + headless Chrome。没有 AI 生图、没有手绘、没有 PS 后期。`nx_render_scene` 输出时 stderr 有 Bevy 的 INFO / WARN 日志（例如点光 ShadowLodOrigin 警告），不影响 PNG；页面不截取日志。
2. **真实 LLM 调用次数**：`live-warm` 1 次 + `live-cool` 1 次 = **2 次真实 DeepSeek API 调用**，`attempts = 1`（无重试）；提示与模型如上。运行日 2026-12-17（文件落盘时间；`result.json` 本身不记日期，Studio e2e 日志日期为 2026-12-17T12:23:45Z）。
3. **没有 key**：仓库与页面不包含 API key、token usage 或费用。Live 的 key 来自本机 DSH 凭据，仅进入 `nx_llm_loop_demo` 进程环境。
4. **mock 与真实 DeepSeek 的边界**：01 / 02 是真实 DeepSeek；05 是 mock planner + 真实后端（`nx-studio-mock`，`requests 2 / attempts 2`，tokens 0）；`studio-v2-deepseek.png` 仅展示 DeepSeek 模式首页。03 / 04 / 04D 无 LLM。
5. **两套指标不要混比**：01 / 02 来自 CLI `nx_llm_loop_demo` 的真实 DeepSeek 输出；05 的 accepted 指标（32.55% / MAE 10.36）来自 Studio e2e 的内置 `warm_light_batch`（颜色/强度与真实输出不同）。它们都是各自真实运行的值，但不是同一个批。
6. **指标口径**：`threshold = 8`（逐通道绝对误差 > 8 才计 changed）；`mean_abs_error` 为全部像素的平均绝对误差；`bbox` 为 changed 像素包围盒；`changed_ratio = changed_pixels / total_pixels`。页面数字四舍五入展示，原文保留在 JSON。`demos/direct-edit/metrics.json` 与 `daylight-to-dusk/metrics.json` 由 `apply.json` / `diff.json` 聚合，未手改数字。
7. **e2e 指标**：`history/e2e-result.json` 的 `state.metrics` 是服务端指标（applies 2、undos 5、redos 2、restores 1 等）；`state.log` 是逐事件审计。页面上的 rev / gen 状态均来自这份记录。
8. **素材完整性**：`live-warm/` 与 `live-cool/` 在本次工作前已由 Lead 生成，本次只读、未改动（`result.json` 中 `out_dir` 为 `demos/live-warm` / `demos/live-cool`，`scene` 为 `examples/nx/minimal_scene.json`）。`history/` 的 5 张 e2e 截图与 `e2e-result.json` 从 `out/studio/verify/` 原样复制。
9. **限制**：静态 PNG 展示，没有实时 3D / 动画 / 运行时；几何只有 cube / sphere / plane；没有贴图、IBL、后处理、glTF、粒子；没有多场景持久化；页面不加载任何外部脚本 / 字体 / CDN。原始场景的 `revision` 均为 0；只有带批的结果是 revision 1。
10. **交互增强降级**：页面所有文案、图片与指标都在 HTML 里；JS 只负责对比器、分镜、灯箱、复制、导航高亮与渐进揭示。关闭 JS 时仍可阅读全部内容与图片（对比默认显示 50/50 分割；交互按钮不可用，底部有 noscript 提示）。

---

## 6. 页面设计与可访问性摘要

- **气质**：深墨色底 + 单一暖橙强调色（与 Studio v2 的 `#0b0d10` / `#ffb25e` 家族一致，但用更暖的墨色、单色强调、编号目录与大标题做展陈式排版），只在 Hero 用径向暖光；无外部字体，中文用系统 UI 字体，英文与数字用等宽系统字体（Cascadia Code 等）。
- **形状系统**：卡片 / 画面 16px，内层控件与代码块 10px，标签 / 徽标 6px；只有对比手柄、滑块 thumb 用圆形。
- **键盘可达**：跳转链接；所有按钮 / 链接 / summary 可聚焦；对比器用原生 `input[type=range]`（聚焦后 ← → 调位置并自动切到 Split），模式按钮带 `aria-pressed`；历史分镜用 `role=tablist / tab / tabpanel` + 方向键 / Home / End + roving tabindex；灯箱 `<dialog>` 支持 Esc、关闭按钮、焦点返回；图片有 alt，分组有 aria-label。
- **动效**：只做章节 / 卡片入场（IntersectionObserver 加 class）与对比淡入；`prefers-reduced-motion: reduce` 时完全关闭揭示和过渡。没有自动轮播或无限动画。
- **响应式**：≤1000px 顶部导航变第二行可横向滚动；≤1080px 对比器与数据上下堆叠；≤900px 场景画廊单列；≤820px 数字条两列、手机端数据单列；≤660px 按钮 / 字号 / 灯箱进一步收紧。1440×900 与 390×844 均无横向溢出（见 report.json）。
- **语义**：`lang=zh-CN`、`header/nav/main/section/article/figure/figcaption/dl/footer`、标题层级 h1 → h2 → h3、`aria-labelledby`、`aria-current="location"`（当前章节）、`skip` 链接；`dialog` 有 `aria-labelledby`。

---

## 7. 上线 / 维护备注（给 Lead）

1. **GitHub Pages**：把 `engine/demos/` 作为站点根发布（如 `gh-pages` 分支根目录，或使用 Pages 的 `/docs` 设置时把内容搬到对应目录）。所有路径均为相对路径；页面不使用 SPA 路由。
2. **Pages 地址**：顶栏与页脚已链接到 `https://wmjxiaojun.github.io/nx-engine/`；如果仓库名/用户变更，请同步替换 `index.html` 与 README 的地址。
3. **不要**把 API key、`.credentials.yaml`、`out/` 或 Chrome profile 放进 `demos/`。当前 `demos/` 只有渲染 PNG、JSON、HTML/CSS/JS、README 与验收截图。
4. **大文件**：`verify/desktop-full.png`（~1.8 MB）与 `verify/mobile-full.png`（~1.2 MB）是整页验收截图；如果 Pages 仓库希望更轻，可只保留首屏 / 分章节截图并删掉长图（不影响页面）。所有页面用图合计约 5 MB（含 5 张 Studio 截图与 960×540 场景图）。
5. **数据更新**：若重新运行真实 DeepSeek，请按 4.3 输出到新目录，确认 `result.json` 的 `request` / `model` / `attempts` / `image_diff`，再决定是否替换 `live-*` 素材，并同步更新页面上的数字（页面数字是手写内联的，不是运行时读取 JSON）。
6. **验证**：改完页面后重跑 `node demos\verify\check.mjs`，把 `verify/report.json` 与截图更新进提交。

---

*NX · LLM-native engine · Bevy / wgpu · 2026*
