# P2-1 Runtime Report — 烘焙运行时预览（Play / Pause / Step）+ motion/runtime 编辑

- 日期：2026-12-17
- 目标（续 P2-1）：在 Studio 里**可操作地运行场景**——Play / Pause / Step / Reset；补齐场景的时间数据（`runtime` + `motion`）和编辑能力；保持现有静态渲染、diff、事务、持久化不回归；发布/推送。
- 结论：**烘焙帧运行时预览已落地**（`nx_scene` → `nx_bevy_render` → `nx_studio_server` → `apps/studio`）。它不是实时 60 fps 模拟：是一段确定性的、预渲染的 motion 帧序列，在 Studio 里可播放/暂停/单步。完整规格见 [RFC-0006](../rfcs/0006-runtime-preview.md)。
- 如何体验：`.\start-studio.ps1 -Scene demos\scenes\orbit-showcase.json` → 点 **播放**（首次会渲染约 4.3–4.7s 预览）→ 单步/重置；或在「实体 → MOTION」「设置 → RUNTIME PREVIEW」中改运动后应用再播。

![Runtime preview in Studio](screenshots/studio-runtime-orbit.png)

## 1. 场景模型（`nx_scene`）

新增**可选**字段（不写时序列化与原 JSON 完全一致；`version` 仍为 1）：

- `runtime: { fps, duration_s, loop }`：`fps` 1..=12（默认 8）、`duration_s` 1..=4（默认 2.0）、`loop` 默认 true。
  - `frame_count = max(2, ceil(duration_s * fps))`（≤48）；采样时刻 `t = k/fps`。
  - `Scene::runtime_settings()`、`preview_times()`、`supports_runtime_preview()`（有 runtime 或任一 motion）。
- `entities.<id>.motion`：
  - `spin_deg_per_s: [x,y,z]`：在 authored Euler (YXZ) 上每秒加 `spin[axis]` 度；
  - `orbit: { center:[x,y,z], speed_deg_per_s }`：把 authored XZ 位置绕 `center` 旋转 `speed*t` 度（Y 不变；半径隐含为 authored 位置到中心的 XZ 距离；默认中心 0、速度 30°/s）；
  - **t=0 不变量**：`entity_transform_at(id, 0)` 等于 authored transform → 加 motion 不改变任何静态渲染/暖光 diff 输出。
  - 正角方向：+90° 把 +X 上的点转到 +Z（相机若绕原点 orbit 且始终看向原点，其 yaw spin 需与 orbit 同号；`orbit-showcase` 用 orbit +90、camera spin −90）。
- 验证（`nx_scene`）：新增 `tests/runtime.rs` 5 tests（默认/往返、采样、spin/orbit 变换、越界路径/NaN、diff `runtime_changed`）；`cargo test -p nx_scene` → 37 tests 全过。`E005` + 精确路径：`runtime.fps`、`runtime.duration_s`、`entities.<id>.motion.spin_deg_per_s[i]`、`...orbit.center[i]`、`...orbit.speed_deg_per_s`；角速度上限 ±3600°/s。
- `nx_commands`：schema 感知 `set` 支持 `runtime` / `runtime.fps|duration_s|loop`、`entities.<id>.motion` / `spin_deg_per_s`（含元素路径）/ `orbit` / `orbit.center`（含元素）/ `orbit.speed_deg_per_s`；缺失容器自动物化默认；`null` 可清除/重建；非法值回滚；revision/version 仍禁写。`tests/runtime_set.rs` 12 tests（多 op 归因、回滚等）；`nx_commands` 63 tests 全过。

## 2. 渲染：`nx_bevy_render` 单 App 序列帧

- 新 API：`render_scene_sequence(scene, out_dir) -> Result<Vec<PathBuf>, String>`；写 `frame-000.png…`（3 位、数量 = `preview_times().len()`），尺寸 = scene settings；每帧按 `entity_transform_at` 设置所有实体的 `Transform`（相机/灯光/网格）。
- 新 CLI：`nx_render_sequence <scene.json> <out_dir>`（stdout JSON `{frames,fps,duration_s,loop,out_dir}`）；`nx_render_scene` 保持兼容。
- 实现：单 `App`/`SubApps`；warmup 24 后逐帧更新 Transform → `Screenshot::image` + `save_to_disk` → 等文件；60s/帧超时/失败清理；旧帧清理；`frame-000` 与静态渲染**逐像素一致**。约 2.5s 固定开销 + 约 0.12s/帧（debug，RTX 3080 Ti）；16 帧约 4.4–4.5s（**不是实时 60fps**；烘焙预览）。
- **Bevy 0.20.1 workaround**：相机移动 + 点光/阴影时 render thread 会 panic（`Failed to get point light visible entities: QueryDoesNotMatch`，`bevy_pbr/src/render/light.rs:3113`）；根因是 change-filter 的 `extract_lights` 与 retained shadow views 的清理不同步。仅 sequence app 的 Update 挂 `keep_lights_in_extract_query`（每帧 `set_changed()` 灯光，不改值/像素）；静态路径不受影响。已写进 `nx_bevy_render/README.md`；升级 Bevy 后应重跑 GPU ignored 测试复核，若上游修复可移除。
- 验证：`cargo test -q -p nx_bevy_render` → 5 passed，**1 ignored**（GPU 测试，需 `--ignored` 手跑；teammate 实跑通过 14s）；`out/runtime_preview_check/` 16 帧 640×360。修正后 demo（相机 spin −90）：`frame-000` vs 静态 **changed_pixels=0 / MAE=0**；0v4 = 40,241 px（17.47%）、0v8 = 39,032（16.94%）、0v15 = 84,652（36.74%）、4v8 = 44,463（19.30%）、8v15 = 77,779（33.76%）；16 帧互异；frame-004/008 正常显示舞台（不再背对）。

## 3. Studio 后端（`nx_studio_server`）

- `GET /api/runtime`（15 字段）：`available/reason/scene_revision/scene_generation/fps/duration_s/loop/frame_count/frames/rendered/dirty/rendered_revision/rendered_generation/rendered_at/preview_ms`。
  - `available = scene.supports_runtime_preview()`；不可用 → `reason="scene has no runtime or motion"`、`frames=[]`、`dirty=false`；
  - `frames` 仅在**当前 revision+generation 已渲染**时给出 `/files/preview/frame-NNN.png`；任何场景变更（apply/undo/redo/restore/fresh/resume）→ `dirty=true, rendered=false, frames=[]`，旧帧删除/404；readonly checkpoint / model switch / prompt 不使预览失效；重启后 preview 不恢复（dirty）。
- `POST /api/runtime/preview`：空 body/`{}` 同步渲染（与 apply 同锁；**不改** scene/revision/generation/undo/checkpoint/usage）；200 返回描述符；无 runtime/motion → 422 `E_NO_RUNTIME`；失败 → 500 `E_RUNTIME_RENDER`（error+detail 裁剪）；写审计 `runtime.preview`/`runtime.preview_failed`；不持久化帧。隐藏子进程 `--render-sequence-only <scene> <outdir>`（清 key、180s 超时、清旧帧）；输出 `out/studio/preview/`。
- 帧服务：`GET /files/preview/frame-NNN.png`（恰 3 位、GET-only；HEAD→405；非法/越界/旧帧 404 JSON）；原有 `/files/{before,after,diff}.png` 不变。
- `/api/state` 增加 `runtime` 描述符与 `links.runtime`；`diagnostics.runtime` 摘要；`preview` 写入 `out/studio/` 不进行 state 文件（scene 里的 runtime/motion 照常持久化）。
- 验证（Lead 复跑）：`cargo test -q -p nx_studio_server --lib` → **118 passed**（+7 runtime）；`smoke.ps1` → **247/247**；**`runtime-smoke.ps1 -Port 4192`**（真 GPU，自起停隔离 server）→ **62/62**：
  - 初始 available=true/dirty=true/16 帧；preview 200、**preview_ms≈4.3–4.7s**；16 帧全部 640×360、16 个不同 SHA-256、总计约 1.54 MiB；rev/gen/undo/cp/usage 不变；
  - apply → dirty/frames=[]/旧帧 404 → 再 preview（rendered_revision=1）；checkpoint 保持；undo/redo/restore → dirty；重启 → dirty、帧不恢复；
  - minimal 场景 → available=false、POST preview 422 `E_NO_RUNTIME`、白名单/405/400 守卫、state/log 不变；preview 失败时 500 且状态不变（旧 renderer 版本实测）。

## 4. Studio 前端（`apps/studio`）

- 新增 **Runtime Preview** 控件（仅在 available 时显示）：
  - `播放`（沿用 `#play-btn`）：若预览缺失/dirty → 先 POST `/api/runtime/preview`（busy「渲染运行预览…」，约 4.5s，按钮禁用/场景锁）→ 按 fps 播放；loop=true 循环，loop=false 末帧停止；末帧再点从 0 重启；暂停停当前帧；
  - 新 `单步`：无预览先烘焙显示 frame 0；有预览暂停并 +1 帧；loop 回绕、non-loop 末帧保持；
  - `重置`：停播并回 frame 0（无运行时则回 Before 静态视图）；
  - 帧显示 `/files/preview/frame-NNN.png`；`RUNTIME PREVIEW（烘焙帧） frame k / N · t s · fps · loop`、overlay；`data-runtime` 状态；
  - apply/undo/redo/restore 后 dirty → 停止、退出 runtime 视图、提示「重新烘焙」，再播放/单步会重新 POST；token + revision/generation 竞态丢弃旧响应；422/500/帧加载失败/过期提示不崩；
  - `available=false` → Step 隐藏，Play 回原 before/after 静态对比（旧流程回归通过）。
- **Motion / Runtime 编辑**：
  - 实体 inspector 新增 `MOTION`：启用/移除；`spin_deg_per_s` xyz；`orbit` 开关 + `center` xyz + `speed_deg_per_s`；整体 `set entities.<id>.motion {...}` / `null`；
  - 设置 tab 新增 `RUNTIME PREVIEW`：启用/移除、fps 1..12、duration_s 1..4、loop；整体 `set runtime {...}` / `null`；显示 motion 实体数；
  - 提交走原有「应用更改/应用设置」+ 双 CAS；diff 显示 runtime 行；输入前端校验 + 后端结构化错误（E005 回滚）。
- Node mock：`GET /api/runtime` 返回 available=false 形状（默认）、`POST /api/runtime/preview` 恒 422 `E_NO_RUNTIME`；mock `set` 支持 runtime/motion 及校验；`node smoke-test.mjs` **158/158**（Lead 复跑）。
- 真实后端 UI 走查（studio-web，headless Chrome，隔离 4187 + orbit-showcase）：**35/35 pass** —— Play 烘焙→16 帧播放、暂停/单步/重置/loop 15→0、apply→dirty→重新烘焙、修改 hero_cube spin 90→180 应用→播放、runtime fps6/duration1.5/loop=false → 9 帧、移除 runtime/motion → available=false 回静态、重启恢复（7/7）。另 mock+假 runtime 错误路径 44/44。Lead 复跑旧 v2 E2E **58/58**，并截图确认 runtime UI 出现在 orbit-showcase 中。

## 5. Demo

- `demos/scenes/orbit-showcase.json`：7 实体 / 5 材质，640×360，`runtime {fps:8, duration_s:2, loop:true}`；相机绕场（orbit +90°/s、yaw −90°/s），Hero Cube 自转，钢球绕场 + 自转，蓝方块反向绕场，发光灯笼绕场（点光）；16 帧。
- 启动：`.\start-studio.ps1 -Scene demos\scenes\orbit-showcase.json`（隐含 `-Fresh`）。也可独立烘焙：`cargo run -q -p nx_bevy_render --bin nx_render_sequence -- demos\scenes\orbit-showcase.json out\runtime_preview_check`。
- 该 demo 是 **Studio 里的交互式**（Play/Pause/Step）；静态 demo 画廊（Pages）不自动播放烘焙帧（画廊是静态站点）。

## 6. 验证汇总（本轮 Lead 复跑）

- **Rust：396 passed / 2 ignored**：
  - nx_scene 37（+5 runtime）、nx_commands 63（+12 runtime_set）、nx_llm_api 31、nx_llm_provider_openai 10、nx_image_diff 4、nx_gguf 107+1 ignored、nx_demo 21、nx_studio_server 118（+7）、nx_bevy_render 5+1 ignored。
  - `nx_llm_local` 仍仅 `cargo check`（接口占位，不做本地推理）。
- `runtime-smoke.ps1` 62/62（真 GPU）、`smoke.ps1` 247/247、旧 browser E2E 58/58、Node mock smoke 158/158、runtime UI 走查 35/35（teammate）。
- **GitHub Actions**：本次 runtime 推送后 `nx-ci`（run `50076930882`）在 GitHub 上 5/5 success —— 含 `nx_bevy_render` CPU tests（GPU 测试 ignored）与 158 条 Studio mock smoke；`wasm32` check 仍只覆盖 core/model crates。
- 说明：一次组合 `cargo test` 出现过 provider 测试的瞬时失败（4 passed/6 failed），随后单包 5 次、组合两次均全绿；未复现（可能是并行构建/端口瞬态）。如需可在 CI 观察。
- 未由 Lead 重跑：GPU ignored 测试（teammate 跑过 1 passed，14s）、runtime UI 35 条（teammate 跑过；Lead 复跑旧 E2E 58 + runtime API 62 + 截图确认 UI）。 
- 未做：实时 60fps 渲染、物理/输入/动画 clip/骨骼、服务端运行状态机、wasm 运行时、CI 上 GPU 测试（GitHub runner 无 GPU；CI 只跑无 GPU 的 lib/集成测试与 wasm32 check）。

## 7. 已知限制 / 后续

- **烘焙预览不是实时循环**：16 帧约 4.3–4.7s、约 270ms/帧（debug）；持状态锁串行（烘焙期间 state 等请求等待）；无逐帧进度/取消；180s 超时；帧 2..48；预览帧不持久化，重启/场景改动后必须重新烘焙；`preview/` 帧大小约 1.54 MiB。
- 仅确定性 Transform 运动（spin/orbit）；无物理、动画 clip、输入、相机 look-at、事件/脚本、音频；orbit 半径隐含；`orbit` 方向语义已文档化。
- 仅 active camera 渲染；hidden 实体不参与 motion（不 spawn）；同 out_dir 不可并发 bake；`/files/preview/*` GET-only（HEAD 405）。
- `GET /api/runtime` 的 `rendered_revision/generation` 在 dirty 时保留“上次成功”值，调用方以 `dirty`/`rendered` 判断有效性；`POST preview` 不改 rev/gen/undo；`runtime.preview` 日志会写入审计日志（随 state 保存）。
- 既有 `set` 的数组位置式填充、重复 map key 等 KNOWN_ISSUES 仍在；motion/runtime 尤其要写对象而非数组。
- Bevy workaround 需在升级 Bevy 后复核（见 §2）。
- 后续：运行时 tick 状态、实时渲染/增量 GPU 帧、输入/相机控制、动画系统、烘焙进度/取消、GPU-free CI 覆盖。

## 8. 相关文件 / 提交

- 规格：[`docs/rfcs/0006-runtime-preview.md`](../rfcs/0006-runtime-preview.md)、[`DESIGN_V4.md`](../design/DESIGN_V4.md) §3.1/§3.2
- 设计/说明：[`crates/nx_bevy_render/README.md`](../../crates/nx_bevy_render/README.md)、[`crates/nx_studio_server/README.md`](../../crates/nx_studio_server/README.md)、[`apps/studio/README.md`](../../apps/studio/README.md)
- 场景/数学：`crates/nx_scene/src/lib.rs`（runtime/motion）、`crates/nx_scene/tests/runtime.rs`
- 命令：`crates/nx_commands/src/lib.rs`、`crates/nx_commands/tests/runtime_set.rs`
- 渲染：`crates/nx_bevy_render/src/lib.rs`、`src/bin/nx_render_sequence.rs`、`tests/sequence_gpu.rs`
- 后端：`crates/nx_studio_server/src/{state,server,media,body,error,main}.rs`、`scripts/runtime-smoke.ps1`
- 前端：`apps/studio/{app.js,index.html,style.css,server.mjs,smoke-test.mjs}`
- demo：`demos/scenes/orbit-showcase.json`、`out/runtime_preview_check/`（ignored）、截图 `docs/nx/screenshots/studio-runtime-orbit.png`
- 提交见 `git log`（本轮为“P2-1 runtime …”系列提交，随后推送 GitHub）。
