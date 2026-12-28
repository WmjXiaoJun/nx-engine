# Talos Engine 对比分析与 NX 演进计划

- 日期：2026-12-20
- 对象：Talos Engine 0.8.3 文档 / 产品站（公开资料）
- 我们的定位：**数字孪生优先、同时服务游戏的 AI 渲染引擎与可操作编辑器（NX）**
- 结论先行：Talos 最值得抄的不是“又一个 3D 引擎”，而是 **agent-first 的操作面**——MCP 工具、会话/工作区、
  读完即可改、改完可验证、每步可 diff/revert；以及一个**人能直接用的编辑器**而不是只给 Agent 的 API。
  NX 已有 SceneStore 事务/图像 diff/Studio/严格 schema 等很好的底座，接下来要补齐 **Agent 接口层、资产浏览器、
  交互式 viewport/sequencer、项目与工作区、质量/性能反馈**。

> **实施状态（2026-12-29，P2-3 → P2-51）**：P0-A `nx-mcp` 已落地（**20 tools**，真实后端
> smoke 33/33）；P0-B 泵房旗舰已落地并追加 `settings.cinematic`（SSR/SSAO/程序化 IBL/
> 体积雾/DOF/色散/暗角）、`scene.overlays` 动态 HUD 文字和 `Material.alpha_mode`；
> P0-C 资产浏览器首版已落地（`/api/assets` + `/api/asset-file` + Studio `资产` 页签，
> 真实 Chrome 资产+SIM E2E **18/18**）；P0-D `HDR + Bloom` / `Cinematic` 开关已落地。
> **P2-5 已落地固定步长 60 Hz 模拟时钟**（`POST /api/runtime/control`、
> `GET /api/runtime/query`、`GET /api/runtime/measure`、Studio SIM bar、MCP
> `nx_play_*` 4 tools）。**P2-6 编辑器交互首片**（按 Talos 编辑器指南
> Selection/Outliner、Transform gizmos、Undo 语义）：`POST /api/pick` CPU 射线拾取、
> 图像上 SVG 选区标记 + **世界轴 Move gizmo**（0.1 m 吸附、Ctrl 关闭、Esc 取消、一次拖动=一次
> apply/undo）、Outliner 眼睛隐藏（`entities.<id>.hidden`，可撤销/可持久化）、MCP `nx_pick`，
> 真实 Chrome E2E **13/13**。**P2-7 编辑器 Shell（按 Talos 0.8 编辑器指南 The interface/
> The shell/The theme）**：菜单栏（文件/编辑/视图/窗口/帮助，带真实菜单动作）、单行工具栏
> （撤销/重做 + 居中播放/单步/重置）、右侧全高 OUTLINER·DETAILS 列（336px）、底部 Drawer
> （提示/审核/状态，可缩放/折叠，待审核自动切 Review，拒绝回 Prompt，只跨视口列）、全宽
> Statusbar、视口左上场景名+橙色选中 id、Getting started 卡片；配色按 Talos 参考
> `#1A1A1A/#242424/#1C1C1C/#383838/#2C7FE8`、12.5px、3px 圆角；shell E2E **25/25**。
> **P2-8 变换工具补全**（按 Talos *Transform gizmos*）：视口 gizmo toolbar（选择 Q / 移动 W /
> 旋转 E / 缩放 R / 世界·局部 X / 吸附 ON-OFF / `0.1 m · 10° · 0.25×`）；Move 支持世界/局部轴、
> 网格吸附与 Ctrl 反转；**Rotate** 三轴圆环 + 虚线视图环、10° 吸附、world/local 四元数组合；
> **Scale** 局部轴方柄、0.25× 步进因子；ghost 预览、Esc 取消、一次拖动=一次 apply/undo；
> 真 Chrome E2E **15/15**，Move E2E **13/13**、shell **25/25** 回归通过。
> **P2-9 数字孪生可见性 + 场景切换**：公开 gallery 顶部新增 `#digital-twin` 旗舰章节
> （hero 主图、20 帧 @10 fps 烘焙预览 mp4、静态/峰值/旧 showcase/Studio 图、参数、启动命令、
> 更新诚实说明）；Studio 新增内置场景选择器（`GET /api/scenes`、`POST /api/open-scene`，
> 工具栏 `场景…` / 文件→打开场景… / Ctrl+O；8 个 demo 场景，打开为新会话并渲染初始
> before/after，泵房约 11 s）；泵房默认选中 `pump_hall` 而非相机，≥20 实体密集场景默认隐藏
> Getting-started 卡片。scene picker E2E **11/11**、gallery 验收 **42/42**、Rust **568 / 5 ignored**
> （server 142）。**P2-10 多选 + 成组变换**（按 Talos *Several entities / Space and pivot*）：
> Shift/Ctrl 点击 Outliner 或渲染图添加/切换选中，Ctrl+A 全选；最后选中者为 primary/枢轴，
> 其他成员橙色小环 + `N selected · pivot`；成组 Move（同 Δ）、Rotate（相同 qΔ 转朝向，位置绕枢轴
> 旋转）、Scale（各自局部轴 scale × 因子，位置沿枢轴局部轴展开）；W/E/R/Q/世界·局部/吸附沿用；
> 一次拖动=一个多 op apply/一次 undo（精确恢复），保留组选择。multi-select E2E **17/17**。
> **P2-11 框选 + 平面/等比手柄**：Shift 拖拽框选（`POST /api/pick-box`，投影 AABB 中心在框内 +
> 面积≤55% 排除巨地面；与现选择合并；Shift 点击回退为加选）、Move 的 XY/XZ/YZ 平面方块
> （世界=枢轴坐标吸附网格 / 局部=整步；成组），Scale 统一缩放中心柄（0.25× 步进，三轴同因子、
> 位置从枢轴径向展开）；全部一次 apply/undo。box/handles E2E **11/11**、Rust **570 / 5 ignored**
> （server 144）。
> **P2-12 编辑器易用性**：GRID/ANGLE/SCALE 分项吸附 chip（单击切换、Shift+点击循环步长
> 0.01–100m / 1–90° / 0.05–1×；总开关保留、Ctrl 反转）；手柄 hover 高亮 #ffe066；
> 右键取消拖动/框选（不写场景）；Outliner 会话级锁定（不写场景/undo；锁定 primary 无手柄、
> 锁定非 primary 成员从成组拖动跳过）。ergonomics E2E **15/15**。
> **P2-13 视口相机导航 + 聚焦**：中键拖拽环绕（绕选中 pivot，保距）、Shift+中键平移、
> Ctrl/Alt+中键或滚轮推拉、F / 视图→聚焦选中（半径×4、lookAt，2 op）；右键/Esc 取消；
> 松手后一次 apply+重渲染（PNG 视口，非实时；轮子逐事件）；undo 精确恢复相机 T/R。
> camera E2E **14/14**。
> **P2-14 Alt 复制 + 成组操作 + Move 视图环**：Alt+拖拽手柄把选中未锁定实体复制为 ghost 并拖动，
> 松手一次 spawn 副本（原件不动、选中副本、一次 undo 移除）；Ctrl+D 成组复制（一次 apply）；
> Delete / 编辑→删除 对 2+ 选中为两步确认（4s，跳过锁定，活动相机顺延），一次 apply/undo；
> Move 新增 r=60px 屏幕朝向视图环（`#gizmo-move-view-ring`，自由相机平面移动、无吸附、环命中优先于轴）。
> alt/group E2E **13/13**。
> **P2-15 SURFACE 吸附 + 旋转环远半淡化**：SURFACE chip（总开关门控、Ctrl 反转）；`/api/pick`
> 新增可选 `exclude` 与 world `point`；Move 轴/平面/视图环拖动时异步拾取（排除选中，序号防过期），
> 枢轴与全部目标移到命中点（覆盖轴/网格），hint/消息显示 ground+点，一次 apply/undo；
> 旋转环记录视深，远半环透明度 0.24 + 近半 `-front` 不透明覆盖。surface/ring E2E **12/12**，Rust **571**。
> **P2-16 工作区项目**：工具栏「项目…」弹窗；另存为 `projects/<name>.json`（pretty 场景副本，不改
> revision/历史/label），`GET /api/projects` 列表（标题/计数/字节/当前标记），打开项目=新会话
> （rev 0、历史/预览清空、重新初始渲染）；严格项目名校验。projects E2E **15/15**，Rust **572**
> （server 146）。
> **P2-17 编辑器偏好**：Edit→编辑器偏好设置 / Ctrl+, 弹窗；吸附默认值 + 分项开关、6 个可重映射快捷键
> （move/rotate/scale/select/space/frame，a–z 唯一校验），表单恢复默认，localStorage
> `nx.studio.prefs.v1` 持久化；工具条标题/视口提示跟随键位；旧键失效。prefs E2E **17/17**。
> **P2-18 Sequencer-lite**：drawer Sequencer 标签（片段选择、轨道 lanes、关键帧菱形、标尺/播放头、
> 播放/暂停/+1/首帧、时间线 scrub→运行时预览烘焙）；选中 key 表单 at/X/Y/Z/easing，
> Apply=`set animations` 一次 CAS apply/undo；Delete（至少留 1 key）；播放头处添加 key（当前作者值，
> 排序）；一次 undo 精确恢复。sequencer E2E **15/15**。**无相机镜头/剪辑轨、片段/轨道管理、拖菱形、
> F 曲线、autokey、实时动画求值。**
> **P2-19 项目重命名/删除 + Ctrl+S + 脏标记**：`/api/rename-project`（不覆盖、当前项目改名同步
> label/title，rev/历史不变）、`/api/delete-project`（当前项目 400 保护）、项目卡「重命名 / 两步删除」、
> Ctrl+S / 文件→保存当前项目、`● 项目未保存` 标记（savedRevision≠revision）、beforeunload 原生提示。
> project-management E2E **13/13**，Rust **573**（server 147）。**无 autosave/恢复/回收站/空白场景/项目资产。**
> **P2-20 相机镜头书签**：Sequencer「相机镜头」（无动画场景也可用）；记录活动相机 translation/rotation 到
> localStorage `nx.studio.shots.v1`（按场景、最多 24、可选名）；镜头标尺+列表+CURRENT（实时比较相机）；
> 列表/标尺跳转=一次 apply（必要时切 camera.active）+ undo；上一/下一镜头；删除；刷新保留，
> 当前项目重命名迁移 key。camera-shots E2E **18/18**。**仅书签：无时长/剪辑/定时播放，不写入项目文件，无 fov/重命名/排序/缩略图。**
> **P2-21 输出 / 作业**：drawer「输出 / 作业」（状态栏「输出」/ Window 菜单）；Jobs 摘要卡来自
> `/api/state.metrics`（applies/undos/redos/restores/last apply）+ 运行时预览烘焙状态 + 日志数；
> `/api/state.log` 审计日志倒序（seq/level/时间/event/message/revision），级别+全文搜索过滤、计数、
> 空态、刷新；apply/undo 后实时更新。output-log E2E **14/14**。**仅查看：无持久 job 队列/导出/清空/流式。**
> **P2-22 中心枢轴**：工具条 `#gizmo-pivot-btn`「枢轴: 选择 / 中心」；中心模式多选枢轴 = 未锁定选中实体
> 原点平均（单选用实体原点；非 AABB 中心）；marker/轴/环/手柄画在中心；旋转/缩放位置绕中心，
> overlay `N selected · pivot 中心 (primary id)`；切换不增 revision、不持久化、无快捷键。
> centre-pivot E2E **13/13**。
> **P2-23 Alt+点击复制**：视口 Alt+点击实体（非手柄）→ `/api/pick` 仅取被点击实体；锁定/空点忽略并记日志；
> 否则 `makeEntityCopy`（原地独立副本 `<id>_copy`、名 `… Copy`、tags copy 非 hero）一次 spawn、选中副本、
> 一次 undo；多选只复制被点击实体；Alt+拖手柄仍复制拖拽。alt-click E2E **12/12**。**独立副本，非实例/Prefab；无拖到光标。**
> **P2-24 项目回收站 + 新建空白项目**：删除（非当前）改为移入 `projects/.trash/<name>.json`（同名旧回收项覆盖）；
> `GET /api/trash-projects`、`POST /api/restore-project`（目标存在则拒绝，不覆盖）；弹窗回收站列表+恢复；
> `#project-new-btn` / `POST /api/new-project` 从 `examples/nx/blank_scene.json`（camera+sun+ground，rev 0）
> 新建并打开；已有同名则拒。trash/new-project E2E **11/11**。**无彻底删除/清空回收站；一名一槽；模板固定。**
> **P2-25 相机镜头时间线**：镜头 `duration_s`（默认 1.5 s，0.2–20 可编辑/夹取）；`#shot-play` 顺序播放
> （逐镜头 apply+渲染，等待该镜头时长；PLAYING/状态、编辑控件禁用），`#shot-stop` token 取消（不再跳下一镜头）；
> 仍 localStorage-only。camera-shot-timeline E2E **11/11**。**无跨淡/缓动/帧精确剪辑/循环/暂停/seek；时长不含渲染耗时。**
> **P2-26 回收站彻底删除 / 清空**：`POST /api/purge-project`（缺项 400 `回收站没有项目`）、`POST /api/empty-trash`
> （移除全部 `.trash/*.json`，返回 removed/count）；`.trash-purge` 彻底删除与 `#trash-empty-btn` 清空均两步确认
> （4s，`不可恢复`，空时禁用）；恢复仍可用。trash-purge E2E **10/10**。**不可逆；无过期/配额/多槽/undo。**
> **P2-27 相机镜头管理**：行内 `.shot-actions`：更新视角（当前相机 pose 覆盖，保留名/时长）、重命名（内联表单/空名拒绝/取消）、
> 复制（`源名 副本`，新 id，紧跟源）、↑/↓ 排序（首↑末↓禁用，列表/标尺/播放顺序跟随）；全部仅 localStorage、不改 revision、
> 播放时禁用。shot-management E2E **12/12**。**仍不写项目文件；管理无 undo；复制共享 pose → 多个 CURRENT。**
> **P2-28 镜头写入场景 schema**：`Scene.shots: Vec<CameraShot>`（id/name/camera_id/translation/rotation_euler_deg/duration_s，
> 默认省略；id 唯一/非空、有限向量、0.2–20 校验；`camera_id` 不校验存在）；apply `set shots` + `shots.N.*`；
> Studio「写入场景」= 一次 apply（+1 rev/可 undo；另存/Ctrl+S 后随项目 JSON 落盘）、「从场景载入」= 覆盖 localStorage（不改 rev）；
> 显式同步。另修复打开场景/项目 revision 未归零。scene-shots E2E **11/11**。**仍无自动同步/脏标记；本地与场景镜头库是两份。**
> **P2-29 项目自动保存开关**：项目弹窗 `#project-autosave-toggle`（localStorage `nx.studio.autosave.v1`，默认关）；
> 开启后 apply/undo/redo 后 300ms 防抖 `save-project` 写当前 `projects/<name>.json`、清 `项目未保存`、日志
> `自动保存当前项目 …`；undo 回退也自动写；内置场景不自动保存；Ctrl+S 仍可用；开关跨刷新记忆。autosave E2E **10/10**。
> **仅防抖保存：非崩溃/草稿恢复（300ms 内或 busy 时关闭/崩溃可能丢失）；仅当前项目；覆盖写无版本。**
> **P2-30 本地草稿/崩溃恢复**：`nx.studio.draft.v1` 在每次 revision 变更时同步写完整场景；载入时同场景草稿不同 →
> `#draft-banner`「恢复草稿」（整场景一次 apply：settings/runtime/animations/telemetry/bindings/shots/entities/materials；
> overlays 不支持）/「丢弃草稿」；草稿与当前一致则静默清除。draft-recovery E2E **12/12**。**单槽/按浏览器 localStorage；
> 非自动恢复、无草稿历史/WAL/合并；恢复后仍需保存项目；交互式 reload 仍弹未保存确认。**
> **P2-31 Output Log 导出**：`#logs-export-txt` / `#logs-export-json` 按当前 `logLevel`/`logQuery` 导出
> `/api/state.log` 审计日志（TXT 带标题/时间/场景/revision/filter/计数头；JSON `export/version/exported_at/scene/
> filter/total/count/logs`；`-filtered` 后缀；零匹配也导出）；日志 `已导出 Output Log…`。output-log-export E2E **10/10**。
> **仅服务端审计日志（非对话 transcript/指标/Jobs 历史）；UI 只显示最新 200 行但导出全部过滤结果；Jobs 仍只读计数。**
> **P2-32 性能 / Profiler 标签**（参考用户提供的 Talos 截图）：新增 `性能 / Profiler` 抽屉标签 + 状态栏按钮；`api()` 计时 →
> 300 条环形采样（method/route/ms/ok/revision）+ 累计/会话；统计卡（samples/total/avg/p95/max/failures/applies/last_apply/
> runtime/undo_depth/checkpoints/scene/logs）、路由表（count/avg/p95/max/errors，按总耗时排序）、最近 15 条；刷新仅重绘、
> 清空重置客户端采样并写日志；profiler E2E **11/11**。**仅客户端 api() 往返 + 服务端 metrics/runtime preview；非 60 fps
> GPU/帧级 profiler（PNG 烘焙帧）；内存样本不持久/不导出；参考截图底部 8 标签均已提供（Activity P2-38；Content P2-39；Library P2-40；Undo History P2-36；Animator P2-41；Jobs/Output Log/Profiler 更早），但各自边界见各报告。**
> **P2-33 镜头自动同步 + 同步状态**：`#shot-autosync-toggle`（`nx.studio.shots.autosync.v1`，默认关）+ `#shot-sync-note`
> （`✓ 与场景 shots 一致` / `● 本地与场景不一致（N 处差异）`）；开启后 record/rename/update/duplicate/reorder/delete/duration
> 变更 150ms 防抖 → 一次 `set shots` apply（+1 rev/可 undo；日志 `已自动同步 N 个镜头…`）；开启时同步待写差异；删空自动写
> `[]` 清空场景 shots。shot-autosync E2E **13/13**。**可选、单向 local→scene；无冲突合并；对 shots apply 的 undo 不回写本地
> （显示不一致）；失败无后台重试；按位置的差异计数；开关按浏览器。**
> **P2-34 作业历史 / Jobs 标签**（参考 Talos 截图）：`localStorage['nx.studio.jobs.v1']` 客户端操作作业日志（≤100 条）；
> `api()` finally 对 apply/undo/redo/restore/checkpoint/save-project 记录 `{kind,status,ms,detail,revision_before/after}`；
> 统计（total/success/error/last_ms/last_kind）、状态/类型筛选、刷新、清空、最新在前行（rev `r0→r1` / `r1→r0`）；
> jobs-history E2E **12/12**。**仅客户端持久化作业日志（非服务端后台队列；无排队/取消/重试/进度/服务端历史/导出；
> 100 条上限按浏览器；ms 为客户端往返；未记录所有变更）。**
> **P2-35 AABB 中心枢轴**：`GET /api/bounds` 世界 AABB（mesh/model 8 角变换，光源/相机不计；`time_s=0`）；
> `#gizmo-aabb-pivot-btn`「AABB 枢轴」（独立于选择/中心）；单选=实体包围盒中心，多选=未锁定选中 AABB 并集中心；
> 进入时拉取 + revision 变化自动刷新；marker/轴/拖拽 origin 用 AABB；覆盖层 `N selected · pivot AABB 中心 [x,y,z] (primary id)`；
> AABB pivot E2E **13/13**。**保守 AABB（旋转 primitive/sphere 不紧）；无动画 bounds；隐藏实体包含；无盒轮廓/吸附；
> AABB 模式下每个 revision 额外 GET /api/bounds；旋转并集后包围盒中心会变化。**
> **P2-36 历史 / Undo History 标签**（参考 Talos 截图）：合并服务端撤销/重做状态（undo_depth/can_undo/can_redo）、
> 检查点创建/恢复（label 覆盖参数）与 Jobs 日志操作时间线（apply/undo/redo/restore/checkpoint，最近 30 条）；
> `#history-undo-btn`/`#history-redo-btn` 标签内撤销/重做；`#history-checkpoint-btn` + 检查点行 `.history-checkpoint-restore`；
> history E2E **10/10**。**服务端撤销栈仅快照+深度（无逐条标签）；不可跳任意 revision/无逐条 Diff；时间线来自本机
> Jobs 日志（≤100/显示 30，随 Jobs 清空）；检查点按服务端会话（打开场景清空）；与「状态」检查点 UI 重复。**
> **P2-37 大视口布局**（用户反馈：3D 窗口太小，铺满它）：底部抽屉默认收起（26px 标签栏；点标签展开；偏好
> localStorage）；1440×900 下 stage 1075×511、16:9 画面 **908×511**（原 443×249，≈4.2×）；右上「⤢ 铺满」
> （`#viewport-maximize-btn`）隐藏右栏+抽屉、单列全窗、下方控制条绝对定位叠加，画面 **1205×678**（≈7.5×）；
> 偏好跨刷新；点任意标签退出铺满；surface 吸附提示改 3 位小数；viewport layout E2E **16/16**。
> **仅按 1440×900 调校（无小窗断点）；铺满隐藏大纲/详情/抽屉（需还原再编辑）；叠加控制条遮住画面底部；
> 抽屉拖拽高度不持久；默认收起时提示面板需点标签；仍是 PNG 视口非 60 fps。**
> **P2-38 活动 / Activity 标签**：本会话提示/助手/系统事件流（`state.activity` ≤200 条；appendUserMessage /
> presentAssistant / appendSystem 钩子）；统计 total/prompts/assistants/systems/errors/revision；5 个筛选
> （全部/提示/助手/系统/错误）；最新在前、显示最近 100；清空活动仅清 feed；链接 Jobs / 输出日志；
> activity E2E **15/15**。**仅内存会话（刷新/清空丢失）；客户端从 transcript 钩子派生而非服务端审计；
> 仅记录走上述钩子的消息（后台/网络/导出/项目打开保存等不记）；文本行无 payload/diff/逐条跳转；
> 与提示/控制台内容重复；无导出/未读徽标。**
> **P2-39 内容库 / Content 标签**：并行 GET `/api/scenes` + `/api/projects` + `/api/assets`；统计 scenes/projects/assets/revision；
> 场景/项目/资产子标签、客户端搜索、资产类型筛选、刷新；场景「加载场景」、项目「打开项目」（复用 openBuiltinScene/
> openSavedProject，新会话 reload；当前项 `.is-current`/当前）；资产只读元数据行、显示前 100/300；content-library E2E **13/13**。
> **只读：无上传/导入/新建/删除/重命名（项目重命名/删除仍在原项目弹窗）；无资产预览/缩略图/模型读取/插入；
> 搜索筛选仅客户端、无服务端分页/排序/收藏/最近/标签/多选；assets 仅前 100 条、scenes/projects 上限 500；
> 非 Talos 共享库/云 cache；加载场景/打开项目会 reload（无额外未保存提示）；刷新重读三 API。**
> **P2-40 资源库 / Library 标签**：GET `/api/assets` 只读可视化资源库（默认贴图 269 / 模型 31 / 总 300）；贴图
> `/api/asset-file` 缩略图 + 点击大图预览；模型仅元数据卡片（无 GLB 缩略图/3D 预览）；搜索、类型标签、客户端分页
> 24/页（上一页/下一页）、刷新保留选择；library E2E **16/16**。**只读（无上传/导入/重命名/删除/标签/收藏/复制路径/
> 拖入场景）；无共享库/云 cache；贴图仅原图 <img>（无缩放/平移/UV/棋盘格），缩略图 cover 裁切；模型无缩略图/3D 预览；
> 搜索/类型/分页仅客户端（固定 24）；切换类型/搜索重置页码；刷新重读全部资源。**
> **P2-41 动画 / Animator 标签**：animation-showcase 5 片段总览（bounce/orbit/pulse/wobble/float）；片段卡片、轨道/关键帧
> 时间线、标尺播放头、点击关键帧查看值并定位（按需烘焙 runtime 预览）、播放/暂停/首帧、「在 Sequencer 编辑」共享
> `state.sequencer` 选择打开选中关键帧表单；animator E2E **14/14**。**仅总览/定位，不是关键帧编辑器（编辑仍在 Sequencer）；
> 无 F 曲线/曲线图/洋葱皮/轨道静音独奏/片段混合/自动关键帧/片段增删；播放为烘焙 runtime 预览而非实时 60 fps；
> 12 个抽屉标签在 1440×900 下曾换行两行（P2-41 报告误写为 14，已更正），P2-42 改为单行横向滚动。**
> **P2-42 快捷键扩展 + 单行抽屉标签**：可重映射动作 6→11，新增 maximize=m（铺满视口）、duplicate=d、undo=z、
> redo=y、save=s（旧 w/e/r/q/x/f 不变；固定 Ctrl+Z/Y/D/S/A 仍可用）；loadPrefs 为旧 6 动作偏好补齐新默认键
> （保留旧自定义 g/h/j）；偏好 11 个下拉/重置/重复校验；快速上手卡片 `#start-card-line-1/2/4` 随 keyHint 动态更新；
> `.drawer-tabs` 单行横向滚动（不收缩 nowrap + 细滚动条）、`applyDrawerState` 将当前标签 scrollIntoView；
> shortcut-expansion E2E **24/24**。**仅单字母 a–z（无组合键/修饰键重映射）；固定 Ctrl/Delete/Escape 不可改；
> 无单动作重置/按工作区 keymap；单键撤销/重做/复制/保存可能意外（输入/修饰键时已忽略）；prefs version 仍为 1；
> 标签条无滚轮横滚/溢出菜单/箭头/拖拽滚动；1440×900 下部分标签需滚动（当前项会自动滚入）。**
> **P2-43 Sequencer 拖拽关键帧改时间**：指针左右拖动 `.sequencer-key` 菱形（4px 阈值、实时 `.sequencer-drag-tip`
> `拖动 at X.XX s`、`.is-dragging`）；`at` = 轨道比例×时长取 2 位小数，夹在 `[prev+0.01, next−0.01]`/`[0,时长]`；
> 释放时 `sequencerDragKey` 深拷贝并只改 at，选中所选键，调用既有 `sequencerCommitKeys` → 一次 CAS `animations` apply + undo
> （transcript `已拖动 … apply 可 undo`）；拖动后吞掉 click，纯点击仍选择/打开表单；夹回原值（如首键拖到 0 以下）不 apply；
> `#sequencer-drag-note` 提示；key-drag E2E **12/12**。**拖拽只改 at（值/easing 仍在表单）；无纵向拖值、F 曲线/贝塞尔手柄、
> 多键/跨轨拖拽、吸附（仅 0.01 取整+邻键夹取）、ripple；Animator 不可拖；需 Sequencer 标签且菱形可见（26px 轨道）；
> 无夹取警告 toast；pointercancel 视觉左值需重渲染才复位；0.01 s 间隔的键无法移动。**
> **P2-44 Animator 曲线 F-Curve 视图**：`state.animatorView` timeline（默认）/curves；`#animator-view-timeline` /
> `#animator-view-curves` 切换；`buildAnimatorCurves` 为每轨绘制 `.animator-curve-chart[data-track-index]`：X/Y/Z 图例 min..max、
> SVG 1000×140 网格、3 条 `.animator-curve-line[data-component][data-min/max/samples="65"]`（64 区间采样）、每键 3 点、
> 选中键竖线、32 单位 `.animator-curve-keyband`、HTML 播放头、时间轴；`animatorCurveValue` 与服务端 easing 一致
> （step→0，smooth→3u²−2u³，否则线性）；点键带共享 `state.sequencer` 选择 + `seekAnimatorTo(at)`；详情/「在 Sequencer 编辑」
> 可用；时间线↔曲线保持选择；切换片段清空选择；曲线视图不改 revision；curves E2E **14/14**。
> **只读曲线：无点拖拽/贝塞尔切线/切线模式/图上增删键/独立 F 曲线编辑面板；每分量独立自动范围（仅图例，无数值 y 刻度）；
> 无分量显隐/缩放平移/归一化/幽灵曲线/图上播放头拖拽/轨道过滤；所有轨道堆叠；SVG 拉伸（非缩放描边）。**
> **P2-45 F 曲线值拖拽编辑**：每键 3 个透明 `.animator-curve-handle`（X/Y/Z，ns-resize）+ `编辑分量：全部/X/Y/Z`
> 选择器（`#animator-curve-component-*`，state `animatorCurveComponent`；具体分量只渲染该分量 10 个手柄，解决常量 X/Z 重叠）；
> `attachAnimatorCurveHandleDrag`（3px 阈值、实时 `.animator-curve-drag-tip`、旧自动范围映射 `dyPx×140/wrapH×(hi−lo)/124`、
> 2 位小数）→ `sequencerCurveValue` 只替换该分量，深拷贝关键帧，一次 `sequencerCommitKeys` CAS apply + undo
> （transcript `已拖动曲线 … <X|Y|Z>: old → new（apply 可 undo）`）；图表自动范围/圆点/详情跟随；纯点击选择键；注释/提示更新；
> curve-drag E2E **12/12**。**仅纵向拖单个分量（曲线上无时间拖拽/多键/贝塞尔切线/图上增删/吸附约束/数值输入）；
> 拖拽用旧自动范围（apply 后图表重新缩放，像素差≠最终视觉差）；常量 ±1 范围敏感度任意；2 位取整；无巨大值夹取/警告；
> 手柄重叠仍需选分量（默认全部仍重叠）；选择器仅影响手柄；无分量显隐/缩放平移/y 刻度/幽灵曲线/轨道过滤；所有轨道堆叠。**
> **P2-46 项目缩略图**：另存为项目时复制当前 `after.png` → `projects/<name>.thumb.png`（响应 `has_thumbnail`；
> 无渲染则清旧 thumb 仍保存成功）；`/api/projects` 增加 `has_thumbnail` + `thumbnail` URL；新增
> `GET /api/project-thumb?name=<percent-encoded>`（`parse_project_name_body` 校验、image/png、no-store）；
> 重命名/回收站/恢复/彻底删除/清空回收站同步移动或删除 sidecar；Studio 项目卡片 `img.project-thumb`（72px cover，
> `&v=modified_unix` cache-bust）/`无缩略图`，内容库项目行 `img.content-project-thumb`（64×40）；`.gitignore` 忽略 sidecar；
> thumbnails E2E **13/13**。**缩略图只是 Save-As 时 `after.png` 的原始拷贝（非专用视口截图；编辑/自动保存/打开后不更新，
> 再次另存为才刷新）；无封面/帧/裁剪选择；固定 cover 裁切；全尺寸 PNG（~98–124 KB）无压缩/多尺寸/etag；
> 无内置场景/回收站列表/最近/历史/资源库缩略图（回收站列表未扩展）；JSON 在服务端生命周期外被删会遗留 sidecar（仅 gitignore）；
> 无拖拽排序/选择态。**
> **P2-47 镜头序列跨淡**：`#shot-fade`（0/0.2/0.35/0.8/1.2 s，默认 0.35 s，localStorage
> `nx.studio.shots.crossfade.v1`；修复缺省 key 时 `Number(null)===0` 变成硬切的问题）；
> `playCameraShotSequence` 从第 2 个镜头起：视口截图（640×360 PNG data URL）→ `#shot-fade-overlay`
> 盖在 `#viewport-stage` → 既有 `jumpCameraShot`（1 次 CAS apply+渲染）→ `waitForShotImageSwap`
> 等新 `after.png` 加载（20 s 超时）→ WAAPI `opacity 1→0` 线性淡出（`min(2000, v*1000)` ms）
> → 再等镜头时长；0 s/<30 ms 硬切；单步/列表跳转/撤销不跨淡；停止立即清遮罩；
> crossfade E2E **16/16**（旧帧像素哈希=播放前视口、渐变中间透明度、遮罩下新帧哈希不同、
> 0.8 s 持久化、0 s 无遮罩、停止清遮罩）。**非帧精确：旧画面是 apply 前单张静态快照，
> 淡出在新 after.png 加载后才开始（渲染慢时旧帧停留）；仅序列播放；无逐镜头转场/缓动/类型；
> 快照不含 gizmo/HUD/运行时帧；全尺寸 PNG；偏好不随项目保存；停止不取消在途 apply；
> 序列总时长因 swap+fade 增加。**
> **P2-48 逐镜头跨淡覆盖**：`CameraShot.fade_s: Option<f32>`（`nx_scene`；缺省省略、0 保留；
> 有限且 0..=2，越界 `E005` @ `shots[i].fade_s`）；`nx_commands` schema `fade_s => Scalar, OptionalScalar`
> （整表 `set shots`、子路径 `shots.<i>.fade_s` 数字/null；越界 `C_VALIDATION` 422 不提交）；
> Studio 每行「跨淡」下拉（跟随全局 / 硬切 0 s / 0.2 / 0.35 / 0.8 / 1.2 s + 场景非预设值动态项）→
> localStorage + payload `fade_s`；写入场景/从场景载入/自动同步/另存项目往返；序列进入镜头时用
> 该镜头 `fade_s`，否则全局 `#shot-fade`（0/<30 ms 硬切，2 s 夹取）；fade-override E2E **15/15**
> （0.2 s 覆盖淡出 80–450 ms、0 s 无遮罩、跟随全局 550–1200 ms、写入/载入 0 保留与缺省省略、422 校验）。
> **只覆盖时长：仍非帧精确；仅序列播放入场（第 1 镜头/跳转/撤销不淡）；无逐镜头缓动/类型/重叠/转场关键帧、
> 无淡出/循环；预设值不能手输（非预设只能从场景带入）；本地与场景仍两份拷贝；旧版二进制拒绝含 fade_s 的场景。**
> **P2-49 检查点重命名 / 两步删除**：History / Undo History 行新增 恢复 / 重命名 / 删除；`POST /api/checkpoint-rename`
> （id 1..128、label 必填 1..120，空白/过长/未知字段 400；未知 404 `E_CHECKPOINT_NOT_FOUND`；200 = state +
> `checkpoint` summary + `state`）与 `POST /api/checkpoint-delete`（200 = state + `deleted` summary；移除快照并保持
> 其余顺序；id 不复用；restore 已删 id 404）；不改场景/revision/generation/undo；审计 `checkpoint.rename` /
> `checkpoint.delete`；立即持久化；内联重命名表单（预填/聚焦/aria/1–120/Esc/取消；空白/过长本地拒绝）+ 两步删除
> （`确认删除`+btn-danger、4 s 自动解除、与重命名互斥）；busy checkpoint、state 刷新、404 过期行刷新；Status 仍只读+恢复
> 并提示到 History；checkpoint-management E2E **17/17**。**仅 History 管理；删除不可逆（无检查点回收站/撤销/批量/清空/
> 多选/排序/标签历史/时间戳/diff/导出/搜索）；改名/删除只进审计日志、非 Jobs 时间线；无版本/ETag（后写覆盖）；
> 检查点仍为会话级 FIFO 64 快照（存 state 文件；打开其他场景/项目清空）。**
> **P2-50 锁定持久化 + 删除/变换保护**：Outliner 锁定按场景/项目存 localStorage `nx.studio.locks.v1`
> （`{version:1,scenes:{key:[id...]}}`，与镜头同一场景 key）；`persistSceneLocks` / `syncSceneLocksFromStore`
> （`refreshSceneQuiet` 中与现存实体求交、清理失效 id、仅在变化时写回）/ `migrateSceneLocks`（当前项目重命名时合并迁移）；
> 刷新/打开项目按 key 恢复、不同场景/项目不继承、另存为不改当前 key；undo/redo 不改锁定；删除实体后清理其锁定
> （撤销后为未锁定）；localStorage 失败仍本会话生效并提示；标题/提示/转录改为「本机持久化…阻止变换与删除」；
> 单实体删除（DETAILS 删除 / Delete 键）被拒绝（`删除：<id> 已锁定，请先解锁（Outliner 锁图标）`，不进入两步确认/不 apply），
> 多选删除/成组拖动/Alt 复制此前已跳过锁定；`applyEntityEdit` 仅当 ops 含 `set_transform` 时拒绝（非变换字段仍可编辑）；
> lock E2E **16/16**（刷新恢复、Delete/按钮/数值变换拒绝、解锁后删除、undo 不恢复锁定、项目另存/打开/重命名迁移）。
> **仅浏览器本地（不写入场景/项目/导出/检查点/不同步）；服务端/prompt/LLM/MCP/undo/检查点恢复不受锁定限制；
> 回收/删除项目遗留 key（同名复用会继承）；仅当前项目重命名迁移；锁定仍可改名/换材质/打光/显隐/复制；
> 无多选锁定/全部锁定/锁定列表/快捷键；撤销删除后的实体未锁定。**
> **P2-51 镜头库撤销/重做**：镜头场景行 `#shot-undo` / `#shot-redo`（`↶ 撤销` / `↷ 重做`，仅本机镜头库，最多
> 50 步）；`state.shotUndo`/`shotRedo`/`shotHistoryKey` + `ensureShotHistoryKey`/`recordShotHistory`/
> `undoShotLibrary`/`redoShotLibrary`；9 类本机变更（记录/删除/重命名/更新视角/复制/移动/修改时长/修改跨淡覆盖/
> 从场景载入）成功后记录前一份列表；撤销/重做写回 localStorage、清 `shotRenameId`、转录 `已撤销/已重做镜头库操作
> 「label」…`、重渲染并调度自动同步；写入失败回滚栈；播放中禁用；标题显示剩余步数；不改场景 revision/camera/entities；
> 新本机操作清空重做栈；刷新/换场景/项目重命名重置历史；shot-library-undo E2E **17/17**（记录/重命名/时长/跨淡/
> 更新视角/复制/移动/删除的 undo+redo、场景不变、刷新清历史、重做清空）。**仅内存历史（刷新/换场景/重开项目即清空，
> 不写入 localStorage/项目、不同步）；仅本机镜头库操作（写入场景/自动同步/跳转/F 相机移动仍走服务端撤销）；
> 无历史面板/逐条跳转/合并/快捷键；最多 50 步、整份列表快照；自动同步开启时撤销/重做会触发一次同步 apply；
> 手动写入后再撤销本机会让场景领先（不一致）；撤销更新视角只改姿态不动相机；撤销删除不重新选中。**
> **仍未做**：真正的实时渲染循环/逐帧 60 fps 视口与帧流式传输
> （当前 tick 只推进模拟/遥测，不逐帧出图；编辑器视口仍是 PNG）、套索/替换式框选、层级/父子、
> 移动中心环、vertex/edge 吸附与法线对齐（当前 SURFACE 为 AABB 命中、枢轴贴点无 resting offset）、AABB 盒角/面吸附与轮廓、动画 bounds、
> 环的真实几何遮挡（当前仅深度淡化，暗半仍可拖）、实例化/层级复制（Alt 点击复制已有独立副本）、
> 实时相机预览/滚轮逐事件重渲染延迟、光标枢轴/碰撞/俯仰限制/正交相机/聚焦全部、
> 圆环远半遮挡、分项吸附值菜单（当前 Shift+点击循环）、
> 锁定多选/全部锁定/锁定列表（持久化+删除/变换保护已在 P2-50 完成）、子网格拾取、多槽/跨设备草稿恢复与合并/项目资产、
> 相机镜头双向同步/冲突合并/帧精确跨淡（当前为单张旧帧快照遮罩；逐镜头淡出时长已可覆盖）/逐镜头缓动与类型/剪辑/循环/暂停/seek、镜头库多选/拖拽排序（本机 undo/redo 已在 P2-51 完成）、检查点批量/清空/导出/逐条 diff（重命名+两步删除已在 P2-49 完成）、Profiler 主线程/GPU/帧级与导出、服务端 Jobs 后台队列/调度/取消/进度/日志清理/流式、片段管理/可编辑 F 曲线/实时动画求值、
> jobs/evidence、真实外部数据源、authored HDRI 等（P1/P2）；Talos 的 Preferences/
> 快捷键（仅 6 个可映射，固定 Ctrl 键不可改）/Jobs 持久队列/实时视口仍是差距；项目系统已有另存为/列表/打开/重命名/两步删除/
> Ctrl+S/脏标记/自动保存开关/草稿恢复/回收站/空白新项目（无项目内资产/缩略图/预设）。详见
> `docs/nx/P2_4_PHOTO_CINEMATIC_AND_ASSET_BROWSER_REPORT.md`、
> `docs/nx/P2_5_RUNTIME_CLOCK_AND_PLAY_QUERY_REPORT.md`、
> `docs/nx/P2_6_EDITOR_VIEWPORT_PICKING_AND_GIZMO_REPORT.md`、
> `docs/nx/P2_7_TALOS_EDITOR_SHELL_AND_THEME_REPORT.md`、
> `docs/nx/P2_8_EDITOR_TRANSFORM_TOOLS_ROTATE_SCALE_REPORT.md`、
> `docs/nx/P2_9_DIGITAL_TWIN_GALLERY_AND_SCENE_PICKER_REPORT.md`、
> `docs/nx/P2_10_MULTISELECT_AND_GROUP_TRANSFORMS_REPORT.md`、
> `docs/nx/P2_11_BOX_SELECT_MOVE_PLANES_UNIFORM_SCALE_REPORT.md`、
> `docs/nx/P2_12_EDITOR_ERGONOMICS_REPORT.md`、
> `docs/nx/P2_13_VIEWPORT_CAMERA_NAVIGATION_REPORT.md`、
> `docs/nx/P2_14_ALT_DUPLICATE_GROUP_OPS_MOVE_VIEW_RING_REPORT.md`、
> `docs/nx/P2_15_SURFACE_SNAPPING_RING_FADE_REPORT.md`、
> `docs/nx/P2_16_WORKSPACE_PROJECTS_SAVE_OPEN_REPORT.md`、
> `docs/nx/P2_17_EDITOR_PREFERENCES_REMAP_SHORTCUTS_REPORT.md`、
> `docs/nx/P2_18_SEQUENCER_LITE_ANIMATION_TIMELINE_REPORT.md`、
> `docs/nx/P2_19_PROJECT_RENAME_DELETE_SAVE_DIRTY_GUARD_REPORT.md`、
> `docs/nx/P2_20_CAMERA_SHOT_BOOKMARKS_REPORT.md`、
> `docs/nx/P2_21_OUTPUT_LOG_JOBS_PANEL_REPORT.md`、
> `docs/nx/P2_22_CENTRE_PIVOT_MODE_REPORT.md`、
> `docs/nx/P2_23_ALT_CLICK_DUPLICATE_REPORT.md`、
> `docs/nx/P2_24_TRASH_RESTORE_AND_NEW_BLANK_PROJECT_REPORT.md`、
> `docs/nx/P2_25_CAMERA_SHOT_TIMELINE_DURATIONS_PLAYBACK_REPORT.md`、
> `docs/nx/P2_26_TRASH_PURGE_AND_EMPTY_REPORT.md`、
> `docs/nx/P2_27_CAMERA_SHOT_MANAGEMENT_REPORT.md`、
> `docs/nx/P2_28_CAMERA_SHOTS_IN_SCENE_SCHEMA_REPORT.md`、
> `docs/nx/P2_29_PROJECT_AUTOSAVE_REPORT.md`、
> `docs/nx/P2_30_DRAFT_CRASH_RECOVERY_REPORT.md`、
> `docs/nx/P2_31_OUTPUT_LOG_EXPORT_REPORT.md`、
> `docs/nx/P2_32_PROFILER_TAB_REPORT.md`、
> `docs/nx/P2_33_CAMERA_SHOT_AUTOSYNC_REPORT.md`、
> `docs/nx/P2_34_JOBS_HISTORY_REPORT.md`、
> `docs/nx/P2_35_AABB_CENTRE_PIVOT_REPORT.md`、
> `docs/nx/P2_36_HISTORY_TAB_REPORT.md`、
> `docs/nx/P2_37_LARGE_VIEWPORT_LAYOUT_REPORT.md`、
> `docs/nx/P2_38_ACTIVITY_TAB_REPORT.md`、
> `docs/nx/P2_39_CONTENT_LIBRARY_REPORT.md`、
> `docs/nx/P2_40_LIBRARY_TAB_REPORT.md`、
> `docs/nx/P2_41_ANIMATOR_TAB_REPORT.md`、
> `docs/nx/P2_42_SHORTCUT_EXPANSION_REPORT.md`、
> `docs/nx/P2_43_SEQUENCER_KEY_DRAG_REPORT.md`、
> `docs/nx/P2_44_ANIMATOR_FCURVE_VIEW_REPORT.md`、
> `docs/nx/P2_45_ANIMATOR_FCURVE_VALUE_DRAG_REPORT.md`、
> `docs/nx/P2_46_PROJECT_THUMBNAILS_REPORT.md`、
> `docs/nx/P2_47_SHOT_CROSSFADE_REPORT.md`、
> `docs/nx/P2_48_SHOT_FADE_OVERRIDE_REPORT.md`、
> `docs/nx/P2_49_CHECKPOINT_MANAGEMENT_REPORT.md`、
> `docs/nx/P2_50_ENTITY_LOCK_PERSISTENCE_REPORT.md`、
> `docs/nx/P2_51_SHOT_LIBRARY_UNDO_REDO_REPORT.md`、RFC 0015–0063。

## 1. 资料来源与阅读范围

- 文档索引（0.8.3）：<https://docs.talosengine.ai/0.8/llms.txt>
- 编辑器与托管会话：<https://docs.talosengine.ai/0.8/guides/editor.md>
- 资产库：<https://docs.talosengine.ai/0.8/guides/asset-library.md>
- 材质文件：<https://docs.talosengine.ai/0.8/guides/materials.md>
- 产品页：<https://talosengine.ai/ai/>、<https://talosengine.ai/features/>、
  <https://talosengine.ai/why/>、<https://talosengine.ai/rendering/>、
  <https://talosengine.ai/materials/>、<https://talosengine.ai/sequencer/>、
  <https://talosengine.ai/training/digital-twinning/>
- 文档索引列出的关键向导：Editor and managed sessions、Asset library、Materials、Animation、Audio、Lighting、
  Look presets、Particles (.vfx.json)、Physics、Multiplayer、Netcode、Native export、Profiler、
  Training events/scorecards、UI、VFX、Foliage presets；API 工具页含 editor tools、play tools、query API、
  material tools、library tools 等（见 llms.txt 的 Guides / API 目录）。

> 说明：只阅读了公开文档/产品页；未安装或运行 Talos。下面的能力判断以这些页面为准，数字与细节可能随版本变化。

## 2. Talos 是什么（产品拆解）

Talos Engine（Cadarn Inc.）把自己描述为 **“AI game engine with its own MCP server”**：Claude Code、Codex、
Cursor 等支持 MCP 的助手可以构建、试玩、修复游戏/训练仿真；**每一个改动都能看到 diff，并一键 revert**。
它同时是：可人肉操作的桌面编辑器、可被 Agent 通过 MCP 驱动的运行时、以及面向游戏 + 训练/数字孪生的平台。

### 2.1 操作面（最核心的差异化）

- **MCP 是产品级入口**：文档为 AI 准备了一份 `for-ai` 全量文本（工具、组件、脚本 API、rule codes），
  并把工具分成 editor / play / query / materials / library 等域；Agent 用工具而不是猜 API。
- **审阅闭环**：人类看到 Agent 提交的变更与 diff，可批准/拒绝/回退；编辑器里保留 Undo History、活动流、
  jobs 与 evidence。Agent 的“修改”不是黑盒直接改文件。
- **可查询世界**：`play.query` 等查询 API 返回实体、世界区域、接触、perf、事件、trace 等（见 llms.txt 的
  API 工具页），play 还支持逐 tick 输入与测量。Agent 不只是写代码，还能观察运行结果。
- **会话/托管**：编辑器和后台 runner 共享**workspace/session 生命周期**；session-kind、job-id、pid/socket
  归属有校验；可 headless worker 跑测试；`argus-editor worker`、`argus run` 是一等命令。
- **外部数据源/资产库也是工具**：`library.*` 工具走本机 cache / 可选共享库（folder、buckets、hosted）；
  `search`、`fetch`、`publish` 等；离线也能用本地 cache。

### 2.2 编辑器（“人能用的编辑器”）

`guides/editor.md` 列出的编辑器面很完整：launcher（最近项目/模板/按路径打开）、toolbar、viewport、project 与
inspector、activity feed、jobs/evidence，使用 egui 与游戏画面同帧绘制；后台接 workspace service 和 session
authority。主要能力：

- **场景编辑**：场景的增删改、Selection、Outliner 与 view state、变换 gizmo（多选、父子、pivot、撤销、锁定）；
  Play 控制、viewport modes、输出日志、Undo History。
- **项目语义**：项目设置、World Settings、Preferences、Prefabs、Buildings & streets、UI category 的 viewport
  preview、导入模型（Importing models）。
- **未保存工作与恢复**：保存提示、自动保存、recovery；重启状态（restart state）明确。
- **输入与模拟**：Input table、simulating the human in tests；为真实按键/鼠标/UI 测试提供确定性模拟。
- **已知边界也写清楚**：Known limits 单列，不把“在建”包装成“已有”。

### 2.3 资产、材质与渲染

- **材质是文件**：`.material.json` 是手写/Agent 可写的物理材质（glTF metallic-roughness + KHR_materials_* 扩展，
  扁平化无 Factor 后缀）；preset 提供起点，文件键覆盖 preset。工具有
  `material.write`、`material.measure`（albedo/roughness/emission in nits/tile size in metres）、
  `material.compare`（渲染并与参考图比较）。支持按 glTF 材质名的部分子网格覆盖 `mesh.materials`。
- **渲染**：HD 渲染器，产品页强调实时光、阴影、反射、天空/云/水、材质、look presets、sequencer 镜头时间线；
  `guides/lighting.md`、`guides/clouds.md`、`guides/look-presets.md`、`guides/profiler.md` 等是独立系统文档。
- **资产库**：本地 cache + 可选共享库；search/generate/import/fetch/publish；错误码 + next action；
  资产生成与复用被当作一等工作流。
- **Sequencer**：v0.8.0 起有相机镜头时间线（product 页 `sequencer`），用于电影化展示；不是单纯的动画 clip。
- **数字孪生插件**：`training/digital-twinning` 宣称 **2D floor plans & photos → 1:1 3D, 100% offline**；
  这是 Talos 切训练/企业市场的垂直入口。

### 2.4 游戏 / 训练平台

Multiplayer（rollback，最高 1024 玩家）、netcode、physics、audio、UI、NPC、particles、VFX、foliage、prefabs、
export/build/ship、profiler、events/metrics/scorecards 等；产品页还展示 World building、Clouds、Water、
Flight Simulation、Public safety、Maritime、Globe、Cities 等 vertical。对 NX 来说，**不是要在同一迭代追平全部
游戏引擎能力**；而是把“AI 可读可改可验证”的范式，用在数字孪生/场景展示/游戏原型这个更窄的入口。

## 3. NX 现状（诚实盘点，2026-12-20）

### 3.1 已有且可验证

| 维度 | NX 现在有什么 |
|---|---|
| 场景数据 | 严格 JSON `Scene`（version/revision/entities/materials/animations/runtime/telemetry/bindings）；严格解码拒绝数组填充/重复 key/未知字段；`E000..E014` 错误码和精确 path |
| 事务 | `SceneStore` revision + generation CAS、dry-run 校验、原子提交/回滚、undo/redo、checkpoints/restore；`SceneDiff` 字段级变化 |
| 渲染 | 无头真实 Bevy/wgpu：7 primitives、glTF/GLB 资产（节点层级/PBR 因子/五类贴图）、scene material 五类贴图、程序化 pattern、unlit、direction/point light、透视相机、PNG + 图像 diff；P2-2 新增 `settings.bloom` HDR/Bloom；无头烘焙序列 20–24 帧 |
| 资产 | `assets/` 下 glTF/GLB + PNG/JPEG；`Entity.model` 路径校验 E013；材质贴图 E013/E008；模型/贴图 preflight；当前没有资产浏览/缩略图/上传/共享库 |
| 运行时 | `runtime` + `motion` + 属性动画（clip/animator/easing/scrub）；`telemetry`（linear/step）+ `bindings`（材料 baseColor/emissive/metallic/roughness）；**烘焙帧**预览，不是 60 fps 实时循环 |
| Studio v2 | 四区页面：Viewport + Scene 面板（实体/材质/设置编辑）、Prompt/Console、Review & History、Status；runtime bar Play/Pause/Step/Reset/scrub；MODEL/材质贴图/ANIMATION/遥测计数；checkpoint/undo/redo；持久化/诊断 |
| AI | 内部 `POST /api/prompt` 的 DeepSeek/OpenAI/离线 mock 工具循环 + 人工审阅 apply；**没有对外 MCP server**；没有外部 Agent 通过 tools 读取/修改/渲染的协议 |
| 验证 | 535 Rust tests / 4 ignored；GPU 4/4；浏览器 E2E model 18、material 23、telemetry 9、animation 13、legacy 58；Node mock smoke 332；GitHub Actions nx-ci 5/5 |
| 数字孪生 demo | 对外有两个层级：`digital-twin-showcase.json`（14 实体/7 材质，泵站小场景 + 遥测）；本轮 WIP 的 `digital-twin-pump-hall.json`（室内三泵组 + HUD + Bloom；见 §5） |

### 3.2 与 Talos 的关键差距

1. **Agent 接口层缺位**：Talos 有 MCP 工具目录和文档化工具箱；NX 只有内部 prompt 循环，外部助手接入要拿
   curl 拼 HTTP。需补 MCP server（读写场景、应用、回滚、checkpoint、render、读图、列模型/资产）。
2. **资产是“路径文本”不是可浏览资产**：没有 `/api/assets`、缩略图、种类/尺寸/来源、搜索、插入/替换、
   引用检查、上传/导入工作流。Talos 有资产 cache + shared library + asset tools。
3. **viewport 是图片，不是可操作视图**：没有点击拾取、框选、变换 gizmo、相机 bookmarks、播放时相机控制、
   视图模式（wireframe/overlay）等；当前选中来自列表。
4. **没有项目/工作区/多场景/预制体**：Studio 绑定单场景+单 state file；没有 launcher、项目列表、Prefab、
   页面内新建/加载/删除/重命名/复制/多存档槽。
5. **没有 Sequencer / 镜头时间线**：只有属性动画与帧 scrub；没有多相机镜头、镜头时长、播放时间线、
   导出序列的编辑器。
6. **运行时不真**：烘焙帧，无固定步长 tick 循环、输入、物理、脚本、profiler/perf、play measurement；
   telemetry 是场景内数据，不是实时数据源；无历史回放。
7. **渲染广度**：无 IBL/反射探针、体积雾/云/水、后处理链（除 bloom）、阴影控制/层级、材质库/preset/measure/compare、
    alpha blend、骨骼/蒙皮；这些是“质量/Breadth”，不是当前数字孪生 demo 的第一优先级，但会影响观感。
8. **QA/观测**：有 Rust/GPU/E2E，但没有编辑器内 profiler、render stats、tool-visible trace、job/evidence 面板、
    session authority；测试数据在脚本里，不完全是一等可查询数据。
9. **项目治理**：无权限/多用户/共享库/导出包；Talos 的“job/evidence/共享库”值得按小步补，但现在不做多人。

## 4. 战略判断（我们要做哪种引擎）

不建议把 NX 做成“Talos 全功能克隆”。Talos 已覆盖广阔的游戏/训练平台，NX 的机会是：

1. **把“可验证的 AI 编辑”做成核心**：每个修改都有 revision/generation、校验错误、图像 diff、undo、
   checkpoint、可回放的证据。Talos 的 `diff + one-click revert` 是正确方向；NX 的 `SceneStore` 已具备底座，
   要把这套语义**暴露给外部 Agent**（MCP）并延伸到资产/相机/时间线。
2. **数字孪生垂直优先**：真实工业/设施 demo + 遥测 + 资产 + 告警 + 可操作 HUD 是 NX 的差异化；
   游戏能力复用同一套渲染/资产/动画/运行时，不另造一套引擎。
3. **工具优先、可视化其次但必须好用**：先让 Agent 能稳定地 `read → edit → validate → render → inspect → revert`，
   再给人类一个可点、可看、可审的编辑器。Studio 不能只是表单堆叠；需要资产面板、viewport 交互、时间线/镜头。
4. **离线/本地优先**：数字孪生客户/演示常离线；资产、模型、贴图、渲染都在本地；共享库/云作为可选后端。
5. **性能/规模是后续门槛**：当前 debug headless 烘焙几十帧秒级；要在 P2 做固定步长、GPU 统计、LOD/批量，
   而不是宣称“实时 60fps”。

## 5. NX 路线图（从 Talos 对标而来，数值为阶段目标）

### Phase 0（接下来的 1–2 个迭代，马上做）

- **P0-A Agent 接口层：`nx-mcp`**（新 crate，stdio JSON-RPC MCP server）
  - 工具（第一版）：`nx_get_scene`、`nx_get_state`、`nx_apply`、`nx_undo`、`nx_redo`、`nx_checkpoint`、
    `nx_restore`、`nx_get_runtime`、`nx_runtime_preview`、`nx_get_screenshot`、`nx_list_models`、
    `nx_select_model`、`nx_get_diagnostics`。
  - 所有写操作走既有 Studio HTTP API 的 revision/generation CAS；返回结构化结果与错误；截图以 MCP image content 返回；
  - 连接/配置文档（Claude Code/Codex/Cursor 的 mcp config 样例）；隐私/loopback 默认；工具 schema、协议测试；
  - 工具列表公开、版本化（`serverInfo` + capabilities）。验收：真实 Studio 后端上，一个 stdio MCP 会话可以
    “读场景→apply→读状态→undo→截图→恢复”；重复/过期调用返回清晰错误。
- **P0-B 旗舰 demo：`digital-twin-pump-hall.json`**（本迭代已在进行）
  - 室内泵房、三台泵组、钢结构/管廊/栏杆/湿地面、HUD 卡片 + 右侧 Digital Twin Station、全息扫描环；
  - `settings.bloom` HDR/Bloom 的可选渲染路径；遥测告警驱动 HUD；
  - 1440×810 静态图 + 20 帧序列 + 截图；作为“真实场景数字孪生”的可交付样板。
- **P0-C 资产浏览器第一版**
  - 服务端 `GET /api/assets?kind=&q=`（models/textures；路径、字节数、宽高/节点统计、mtime；不加载私有内容）；
  - Studio 新「资产」页签：搜索/种类筛选/缩略图、点击插入或替换到当前选择（模型 path / 材质贴图 / 新建材质）；
  - 校验引用：未知/损坏文件、安全路径、路径大小写；Node mock 同步；E2E。
  - 关联：`nx-mcp` 可后续加 `nx_list_assets` 复用同一端点。
- **P0-D Studio 质量**
  - 修复视口/图片缓存失效、保存设置 bloom 开关、显示 renderer/timeline 状态；
  - 把 `settings.bloom` 加入设置面板与文档（已做开关/字段，需测试 + mock）。

### Phase 1（Editor 3 基础：人和 Agent 都能高效操作）

- **Outliner v2 / Inspector v2**：层级分组、搜索、多选、固定选中、字段搜索、编辑 diff 提示；Prefab 雏形
  （复制实体组 + 参数化覆盖）。
- **Viewport 交互**：ray pick（AABB/实体）、点击选中、选择框、变换 gizmo（移动/旋转/缩放）、相机 bookmarks；
  渲染端可先返回简化拾取信息（CPU AABB + 屏幕投影），逐步做 ID buffer。
- **Sequencer / 镜头**：`shots` 时间线（多相机、时长、切换、运动路径）；导出序列帧/联系表；Studio scrub 时间线；
  `nx-mcp` 工具 `nx_get_timeline`/`nx_set_timeline`。
- **Workspace/项目**：多场景项目、新建/载入/复制/重命名/删除、最近项目 launcher、自动保存/崩溃恢复、
  资源引用检查；保持现有 SceneStore 事务语义。
- **Jobs / evidence**：把 render/preview/E2E 作为 job 记录（id、状态、时长、产物）；诊断页/系统行可见。

### Phase 2（数字孪生数据与运行）

- **实时数据源适配**：本地 CSV/JSON/HTTP polling → telemetry channels；时间范围/循环/实时模式；
  历史回放条；告警阈值/滞回；数据质量/超时。
- **固定步长 runtime 预览**：由烘焙脚本升级为 tick loop（可先半实时 10–15 fps，随后目标 60 fps），
  `play/pause/step/tick`、相机/输入、profiler（frame_ms/draw calls/tris/gpu bytes）；
  `nx-mcp` 的 play/query 工具（对标 `play.start`、`play.query`、`play.measure`）。
- **数字孪生叠加层**：标签、告警、仪表盘、图表由数据生成；点选/悬浮拾取信息；2D 平面图 overlay；
  离线地理/工程坐标（本地原点 + 局部坐标）。
- **数据驱动扩展**：telemetry bindings 支持 transform/light；可视化绑定编辑/测试工具。

### Phase 3（资产/材质/渲染质量，按真实项目拉动）

- **Material Library**：`.material.json` 类似的可复用材质文件 + presets；`material.validate / preview / measure / compare`；
  将 glTF/材质贴图、pattern、unlit、bloom 组合为资产。
- **资产库**：缩略图/尺寸/来源/引用图；本地 cache + 可选 shared folder（只做本地目录，不做云）；
  导入/复制/清理；引用校验/依赖图。
- **渲染质量**：可选 IBL/环境光、阴影 cascade/soft、MSAA/超采样、tonemap/exposure、雾/体积光（demo 级）；
  alpha blend/排序；性能预算；保留 `bloom` 作为“质量开关”。
- **数字孪生资产生产**：从 2D 图纸/图片/表格生成布局与标注（离线），与模型导入；2D→3D 工作流；
  大规模场景的分块/实例化/LOD。

### Phase 4（游戏化与平台，不是当前焦点）

- 预制体/脚本/物理/音频/输入/碰撞/简单 gameplay loop；多人/回滚作为明确后置；
- Export/build/ship（native 包里带 runtime，必要时 wasm/web viewer）；插件/Marketplace 不是近期重点；
- 训练/仿真 vertical（评分卡、事件、回放）可复用 telemetry 和 runtime。

## 6. 立即可交付的验收（本迭代）

- 计划文档：本文（引用 Talos 资料 + NX 差距 + 路线图 + 风险）。
- `nx-mcp`：
  - `cargo test -q -p nx_mcp`：协议 initialize/list/call、JSON-RPC 错误、关键 tools schema、fake Studio 读写/错误；
  - 真实后端 smoke（脚本/手工）：读 scene → apply ops → state → undo → checkpoint/restore → runtime → screenshot；
  - README：配置样例、工具列表、限制（loopback、无鉴权、单会话、无资源上传）。
- 旗舰 pump hall：1440×810 静态截图、20 帧序列、docs 报告、`settings.bloom` 文档/测试；与旧 demo 回归。
- 资产浏览器：作为下一迭代（P0-C）但端点设计/字段在本计划定稿；避免同一迭代做太多 UI 改动。

## 7. 风险与护栏

- **不能过度承诺**：Talos 的渲染（云/水/体积/多人等）远多于 NX；NX 当前是“数字孪生优先的可验证 AI 编辑器”，
  demo 观感（Bloom/HUD/高模）不等于实时 AAA 渲染。
- **Agent 安全**：MCP server 默认只连 `127.0.0.1` Studio；不暴露 key；写操作需显式 `ops` 并返回 revision/generation；
  无删除文件/上传/执行任意命令工具；错误和 diff 可见；可撤销/checkpoint。
- **确定性**：MCP 工具不要自动重试非幂等操作；每次写用期望 revision/generation，避免并发覆盖。
- **资产/路径**：所有引用保持 `assets/` 相对路径、E013/E014/E008 校验；不信任外部路径；上传/共享以后做。
- **性能**：pump hall 为静态/烘焙 demo；不把 20 帧烘焙称为实时循环；后续 profiler/runtime 先量后测。
- **回归**：旧 demo、GPU tests、browser E2E、mock smoke 保持；新功能通过 flag/新字段默认不改变旧行为
  （`settings.bloom` 默认 false；新 demo 独立文件）。

## 8. 参考链接

- Talos docs index: <https://docs.talosengine.ai/0.8/llms.txt>
- Editor & managed sessions: <https://docs.talosengine.ai/0.8/guides/editor.md>
- Asset library: <https://docs.talosengine.ai/0.8/guides/asset-library.md>
- Materials: <https://docs.talosengine.ai/0.8/guides/materials.md>
- AI editor: <https://talosengine.ai/ai/> · Why: <https://talosengine.ai/why/> ·
  Features: <https://talosengine.ai/features/> · Rendering: <https://talosengine.ai/rendering/> ·
  Sequencer: <https://talosengine.ai/sequencer/> · Digital twinning: <https://talosengine.ai/training/digital-twinning/>
