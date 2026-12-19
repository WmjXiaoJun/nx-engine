# P2-2 Animation Report — 属性动画 clip + animator + scrub

- 日期：2026-12-19
- 规格：[RFC-0008](../rfcs/0008-property-animation.md)（属性动画第一增量）
- 目标：把仓库里已有的动画 schema/命令半成品补成可操作闭环——JSON 关键帧 → `set` 命令 →
  Studio 实体动画编辑 → 烘焙预览 → 时间轴 scrub，并保留旧场景与旧流程。
- 证据图：[contact sheet](screenshots/animation-showcase-contact-sheet.png)（真实渲染 8 帧）、
  [Studio scrub](screenshots/animation-showcase-scrub.png)、[Studio animator 编辑](screenshots/animation-showcase-studio.png)。

![Animation Showcase — 24 baked frames, contact sheet of 8](screenshots/animation-showcase-contact-sheet.png)

## 1. 数据、命令与求值（nx_scene / nx_commands）

- `nx_scene`：`Scene.animations`（`AnimationClip {duration_s, loop, tracks}`）、
  `AnimationTrack {target, property, keys}`、`AnimKey {at, value, easing}`、
  `Entity.animator {clip, speed, loop}`；`AnimProperty` 支持
  `transform.translation | transform.rotation_euler_deg | transform.scale`，easing 支持
  `linear | step | smooth`。旧场景序列化时省略空 `animations` 与 `animator`。
- 校验（`E012`）：clip id、duration `0.1..=600`、target 存在、keys 非空、at 有限且在
  `0..=duration_s` 且严格递增、非有限 value、重复 `(target, property)`、animator clip 存在、
  speed `0.01..=20`。严格 JSON 对 animations/animator 对象同样拒绝数组位置填充和重复 key。
- 求值：`Scene::entity_transform_at` 先应用 authored transform，再 motion，最后由 animator
  替换其 track 覆盖的通道；`local = t * speed`，clip 与 animator 的 loop 同时为 true 才循环，
  否则 clamp 到末尾；`runtime` 可缺失（默认 8 fps / 2 s / loop；animator 自身也让
  `supports_runtime_preview()` 为 true）。静态渲染仍画 authored transform。
- `nx_commands` 的 schema-aware `set` 支持：
  - `set animations = {...}` 整体替换/新增 clip，`{}` 清空；`set animations.<new>` 不创建新条目
    （`C_PATH_NOT_FOUND`，hint 指向整体替换 `animations`）。
  - 已有 clip：整体对象、`duration_s`、`loop`、`tracks`、`tracks.N`、
    `target/property/keys`、`keys.M`、`keys.M.at/value/value.K/easing`。
  - `entities.<id>.animator` 整体对象 / `null` / `clip` / `speed` / `loop`；缺失时物化默认
    `{clip:"", speed:1, loop:true}`，随后由 `E012` 校验最终状态。
  - 校验失败统一回滚并保持 op 归因；`animations_changed` 单独出现在 `SceneDiff`，animator 改动
    计入 `changed_entities`。
- 新增 `crates/nx_commands/tests/animation_set.rs`：13 个集成测试，覆盖整体 map、所有子路径、
  新 clip 失败、默认物化、边界值、坏数据回滚与多 op 归因、类型/未知字段错误、dry-run、undo/redo
  与 wire round-trip。

## 2. Studio 服务端与 prompt

- `nx_studio_server/src/prompt.rs`：系统 prompt 与 `apply` 工具 schema 已补上动画数据模型、
  easing/循环/替换语义和 `set` 用法；当前场景摘要包含 clip ids；`diff_brief` 报告
  `runtime 变化` / `animations 变化`。
- 运行时 API：animator-only（没有 `runtime` 和 `motion`）场景的 `GET /api/runtime` 返回
  `available=true, reason=null`（默认 8 fps / 2 s / 16 帧）；`POST /api/runtime/preview`
  通过 `E_NO_RUNTIME` gate 并走原有烘焙路径。新增 Rust 测试覆盖状态层与 HTTP 层。
- 预览帧由既有 `render_scene_sequence` 自动采样 `entity_transform_at`，无需新渲染路径；
  场景变更/apply 后预览 `dirty=true`，旧帧失效。

## 3. Studio 前端（`apps/studio`）

- **时间轴 scrub**：Runtime bar 新增 `#runtime-scrub` range 滑块（`0..N-1`，frame/time 标签，
  0-based，与既有 `frame k / N` 一致）。拖动即暂停播放；已有可用帧时直接显示该帧；预览
  dirty / 未烘焙时只在 `change` 提交时烘焙一次并停在所选帧（不是回到 frame 0）。应用后
  `requestRuntimePreview('scrub', targetFrame)` 会 clamp 目标并保持暂停。
- **ANIMATION 编辑器**：实体面板新增 clip 下拉（None 或 `clip · duration · track count`）、
  `speed`（0.01..20）、`loop`；保存时以**整体对象**发
  `set entities.<id>.animator = {clip, speed, loop}`，None 发 `null`；无 clip 时提示用
  `set animations = {...}` 添加；无动画片段场景仍可正常编辑其它属性。
- **差异摘要**：diff 块在 `animations_changed` 存在时显示 animations 行；设置页 Runtime 说明
  增加 animator 实体数与动画片段数。
- **Node mock**：新增 `E012` 校验、`animations` map 整体/子路径 set、animator 整体/null/子路径与
  默认物化、严格类型错误、`animations_changed`/摘要、animator-only runtime 支持与新的 reason
  文案；有渲染器场景在 mock 下仍 `available:false`（mock 无帧渲染器），但 reason 区分"没有
  runtime/motion/animation"和"mock 无渲染器"。
- **可复跑浏览器 E2E**：`crates/nx_studio_server/scripts/browser-animation-e2e.mjs`。需对 fresh 的
  真实后端 + `demos/scenes/animation-showcase.json` 运行（用法见脚本头部）。流程：初始
  clip=bounce/speed=1/loop；scrub 12（首次烘焙，停在 frame-012.png）；播放/暂停；改 speed=2 →
  apply → rev 1 / gen 1 / 预览 dirty；dirty 状态 scrub 10 → 重新烘焙并停在 frame-010.png；
  animator=None → apply → rev 2 / gen 2，`hero_cube.animator` 消失，`runtime` block 仍在 →
  preview 仍 available + dirty。

## 4. Demo 与证据

- `demos/scenes/animation-showcase.json`：12 实体 / 7 材质 / 5 clips（bounce、orbit、pulse、
  wobble、float），640×360、12 fps、2.0 s → 24 帧；`nx validate --json` 通过。
- 真实 GPU（RTX 3080 Ti / Vulkan）`nx_render_sequence` 烘焙 24 帧到
  `out/animation_preview_check/frame-000.png … frame-023.png`；静态图与关键帧见 docs screenshots。
- 演示查看：`.\start-studio.ps1 -Scene demos\scenes\animation-showcase.json`。

## 5. 验证汇总

- **Rust（整合后）**：`cargo test -q -p nx_scene -p nx_commands -p nx_llm_api -p nx_llm_provider_openai -p nx_cli -p nx_image_diff -p nx_gguf -p nx_llm_local -p nx_demo -p nx_bevy_render -p nx_studio_server`
  → **447 passed / 0 failed / 3 ignored**（exit 0）。
  - `nx_scene` 52（animation 9 + edge 23 + materials_visual 4 + runtime 5 + scene_validation 11）
  - `nx_commands` 87（animation_set 13 + edge 38 + runtime_set 12 + transactions 13 + visual_set 11）
  - `nx_studio_server` 123 lib tests（含新增动画 prompt 与 animator-only runtime 测试）
  - `nx_bevy_render` 12 + 2 ignored；其余核心/LLM/CLI/demo 套件保持绿色。
- **Node mock smoke**：`node smoke-test.mjs` → **199/199**（原 172；新增 27 条动画断言，更新 2 条
  runtime reason 断言）。
- **新动画浏览器 E2E**：`browser-animation-e2e.mjs` → **13/13**（scrub_bake ≈ 6.9 s / scrub_rebake
  ≈ 6.1 s，均含 24 帧 640×360 真实烘焙；无 JS exception / console error）。
- **旧 v2 浏览器 E2E 回归**：`browser-e2e.mjs` against fresh minimal_scene → **58/58**，未受前端/
  prompt/mock 改动影响。
- **视觉**：24 帧真实烘焙成功；`animation-showcase.png` / `animation-showcase-contact-sheet.png`
  已写入 `docs/nx/screenshots/`。

## 6. 已知限制 / 后续

- 仅 transform 三通道，absolute values；Euler 按分量插值；每实体一个 clip；无混合/状态机/
  骨骼/蒙皮/IK/Sequencer/重定向/曲线编辑器。
- 仍是**烘焙帧**（24 帧约 6 s，持状态锁），不是实时 60fps 运行时；preview 不持久化，场景变更后
  需重新烘焙。
- `set` 仍不能创建 `animations.<new>` 子条目（整体替换 map）；无 typed `set_animator`；clip 的
  keys 仍通过 JSON / LLM `set animations` 编辑（Studio 只改绑定与播放参数，无曲线编辑器）。
- mock 无渲染器，不能真正出帧；完整 scrub 验收需真实后端 + GPU。
- 其它 P2-2 工作（图片/glTF 资产、音频、运行时 UI、2D/VFX）仍未开始，见
  `P2_2_REPORT.md` / `KNOWN_ISSUES.md` / `DESIGN_V4.md`。

## 7. 相关文件

- 规格：[`docs/rfcs/0008-property-animation.md`](../rfcs/0008-property-animation.md)
- 数据/命令：[`crates/nx_scene/src/lib.rs`](../../crates/nx_scene/src/lib.rs)、
  [`crates/nx_scene/src/strict.rs`](../../crates/nx_scene/src/strict.rs)、
  [`crates/nx_commands/src/lib.rs`](../../crates/nx_commands/src/lib.rs)
- 测试：[`crates/nx_scene/tests/animation.rs`](../../crates/nx_scene/tests/animation.rs)、
  [`crates/nx_commands/tests/animation_set.rs`](../../crates/nx_commands/tests/animation_set.rs)
- 服务端：[`crates/nx_studio_server/src/prompt.rs`](../../crates/nx_studio_server/src/prompt.rs)、
  [`state.rs`](../../crates/nx_studio_server/src/state.rs)、
  [`server.rs`](../../crates/nx_studio_server/src/server.rs)
- 前端：[`apps/studio/app.js`](../../apps/studio/app.js)、
  [`index.html`](../../apps/studio/index.html)、[`style.css`](../../apps/studio/style.css)
- Mock / smoke：[`apps/studio/server.mjs`](../../apps/studio/server.mjs)、
  [`smoke-test.mjs`](../../apps/studio/smoke-test.mjs)
- E2E：[`crates/nx_studio_server/scripts/browser-animation-e2e.mjs`](../../crates/nx_studio_server/scripts/browser-animation-e2e.mjs)
- Demo：[`demos/scenes/animation-showcase.json`](../../demos/scenes/animation-showcase.json)
- 截图：[`screenshots/animation-showcase.png`](screenshots/animation-showcase.png)、
  [`animation-showcase-contact-sheet.png`](screenshots/animation-showcase-contact-sheet.png)、
  [`animation-showcase-studio.png`](screenshots/animation-showcase-studio.png)
