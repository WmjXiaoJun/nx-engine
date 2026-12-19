# P2-2 Telemetry Report — 遥测通道与材质绑定（数据驱动状态第一增量）

- 日期：2026-12-20
- 规格：[RFC-0012](../rfcs/0012-telemetry-bindings.md)（Telemetry channels & material bindings）
- 前序：[RFC-0006](../rfcs/0006-runtime-preview.md) 烘焙运行时、[RFC-0008](../rfcs/0008-property-animation.md) 属性动画
- 目标：让数字孪生场景带**时间序列遥测**，并把遥测映射到材质状态（告警颜色 / 发光指示 / 屏幕变色），
  在现有烘焙运行时预览里逐帧采样。这是数据驱动的第一增量；实时外部数据源、仪表盘/历史回放留到后续。

## 1. Schema 与校验

`Scene` 新增两个可选顶层 map（默认空、空时省略；旧场景完全不变）：

```json
"telemetry": {
  "bearing_temp": {"unit": "C", "samples": [{"t": 0.0, "v": 40.0}, {"t": 1.0, "v": 94.0}]},
  "valve_state": {
    "unit": "bool", "interpolation": "step",
    "samples": [{"t": 0.0, "v": 0.0}, {"t": 0.8, "v": 1.0}, {"t": 1.5, "v": 0.0}]
  }
},
"bindings": {
  "board_alert": {
    "channel": "bearing_temp", "target": "material.emissive", "material": "telemetry_board",
    "input": [40.0, 90.0], "from": [1.0, 1.0, 1.0], "to": [1.0, 0.15, 0.08]
  }
}
```

- `TelemetryChannel`：`unit` 可选（≤32 字节）；`samples` 1..=4096，`t` 有限且 ≥0、严格递增，`v` 有限；
  `interpolation` = `linear`（默认）| `step`。低于首个样本 / 高于末个样本时 clamp 到首/末值；非有限时间用首值。
- `TelemetryBinding`：`channel` 必须存在；`material` 必须存在于 `scene.materials`；
  `target` ∈ `material.base_color`（4 分量）/ `material.emissive`（3）/ `material.metallic`（1）/
  `material.roughness`（1）；`input = [min,max]` 有限且 `min<max`；`from`/`to` 长度等于 target arity，
  有限且满足对应 Material 值域（baseColor 0..=1，emissive ≥0，metallic 0..=1，roughness (0,1]）。
- 映射：`k = clamp((v - input[0]) / (input[1] - input[0]), 0, 1)`，
  `value = from + (to - from) * k`（逐分量）。同一 material+property 多条绑定按 binding id 顺序应用，
  后者覆盖前者。
- 错误码 **`E014`**（`error_code::TELEMETRY`），精确 path 例如 `telemetry.<id>.samples[2].t`、
  `telemetry.<id>.samples`、`bindings.<id>.channel/material/input/from/to`；strict JSON 数组填充/未知字段按既有规则拒绝。
- `supports_runtime_preview()` 现在包含 `has_telemetry()`（`telemetry` 或 `bindings` 非空）；只有 telemetry 的场景
  也走默认 8 fps / 2 s / 16 帧烘焙路径。`telemetry_material_updates_at(t)` 返回按 binding id 排序的
  `(material_id, target, values)` 列表。
- `SceneDiff.telemetry_changed` / `bindings_changed` 已加入 diff。

## 2. 命令 / prompt / mock

- `nx_commands` 把 `telemetry` / `bindings` 做成类似 `animations` 的 map schema：
  - 整体 `set telemetry = {...}` / `set bindings = {...}` 替换（可增删），`{}`/`null` 清空；缺失顶层字段可整体创建；
  - 已有条目支持整对象与全部子路径（`samples[N].t/v`、`interpolation`、`unit`、`channel`、`target`、`material`、
    `input`/`input[N]`、`from`/`from[N]`、`to`/`to[N]`）；
  - **新增条目 id 仍须整体替换 map**（`set telemetry.<new>` / `bindings.<new>` → `C_PATH_NOT_FOUND`）；
  - strict 类型/未知字段/枚举校验；`E014` 原子回滚 + `op_index` 归因；undo/redo、diff 标志。
- LLM system prompt + apply tool schema 已文档化上述 schema/映射/E014/set 规则（3 个新 prompt 测试）。
- Node mock 完整镜像校验、set、diff、runtime 可用性与 reason，smoke **271 → 332**（+61）。

## 3. Renderer / Studio

- `spawn_nx_scene` 插入 `NxMaterialHandles`（场景材质 id → `Handle<StandardMaterial>`）；
  `render_scene_sequence` 在每帧 pose 后、pump 前调用 `apply_telemetry_material_updates`：
  baseColor → `Color::srgba`，emissive → `LinearRgba::rgb`，metallic、roughness（≥0.04）。
  静态 `render_scene_to_png` **不应用** telemetry（仍渲染 authored 材质）。
- 只有 scene material 可绑定；glTF 内置材质不可绑定（可先通过 `model.material` 覆盖为 scene 材质）。
- Studio Settings 的 RUNTIME PREVIEW 说明新增只读计数：「遥测通道：N 个；材质绑定：M 条」与
  「telemetry / bindings 由 JSON 或 LLM 的 set 编辑，播放 / scrub 时按帧采样」；runtime bar / Play / Step / scrub 沿用原有能力。
- 服务端 `RUNTIME_UNAVAILABLE_REASON` 更新为 `scene has no runtime, motion, animation or telemetry`，
  新增 telemetry-only `/api/runtime` 测试；Studio 设置说明/文档同步。

## 4. 数字孪生 demo

- `demos/scenes/digital-twin-showcase.json`（仍 14 实体 / 7 材质）新增：
  - `bearing_temp`（linear）：0 s 40 → 0.9 s 86 → **1.0 s 94** → 2.0 s 40（峰值）；
  - `valve_state`（step）：0 s 0 → 0.8 s 1 → 1.5 s 0 → 2.0 s 0；
  - `bearing_sensor`：`sensor_cyan.base_color` 青 → 红（输入 40..90）；
  - `board_alert`：`telemetry_board.emissive` 白 → 红（同温度通道）；
  - `valve_alert`：`sensor_amber.base_color` 琥珀 → 红（step 阀状态）。
- 所有 `from` 与 authored 材质一致：**frame 0 与静态渲染像素完全一致（0 px diff）**；t=0.9~1.4 时
  三个传感器/指示灯变红、遥测屏偏红；20 帧 runtime 序列与 contact sheet 重新烘焙。
- 截图：`docs/nx/screenshots/digital-twin-telemetry-peak.png`（frame 10 峰值）、
  `telemetry-e2e-peak-frame10.png`（Studio 实际 scrub 画面）、`telemetry-e2e-settings.png`
  （遥测/绑定计数）；contact sheet 更新。

## 5. 验证

- **Rust 全相关回归**：`cargo test -q -p nx_scene -p nx_commands -p nx_llm_api -p nx_llm_provider_openai -p nx_cli -p nx_image_diff -p nx_gguf -p nx_llm_local -p nx_demo -p nx_bevy_render -p nx_studio_server`
  → **535 passed / 0 failed / 5 ignored**（exit 0）。
  - `nx_scene` **93**（+24 tests `telemetry.rs`）、`nx_commands` **118**（+13 `telemetry_set.rs`）→ 两包 211；
  - `nx_studio_server --lib` **133**（prompt +3、state telemetry-only +1）；`nx_bevy_render` **18 passed + 4 GPU-ignored**（lib 17）。
- **真实 GPU**（`sequence_gpu -- --ignored`）：**4/4**（orbit、pattern、digital-twin static、telemetry）。
  - telemetry test：1 fps × 1 s 裁成 2 帧（t=0,1.0），同一 motion 下「有绑定 vs 无绑定」在 t=1.0 产生
    **5,962 changed px / 1.15%（MAE 0.21）** 的差异——隔离证明变化来自 telemetry；frame 0 vs static **0 px**。
  - digital-twin static：unique_colours=11,172、mean_brightness=46.72、移除 GLB 79,654 px / 15.37%。
- **真实浏览器 E2E**：
  - 新 `scripts/browser-telemetry-e2e.mjs` **9/9**：runtime descriptor（available、20 帧、dirty）、2 通道/3 绑定、
    Settings 计数、scrub → frame 10 / t 1.00 s、20 帧烘焙、峰值 frame ≠ frame 0、无 JS 错误/console error；
  - 回归重跑：model **18/18**、material texture **23/23**、animation **13/13**、legacy Studio **58/58**。
- **Node mock smoke**：**332/332**；`node --check` 通过；无残留测试服务进程。
- **GitHub Actions `nx-ci`**：push 后的 run `50515321621`（commit `8a31efd`）**5/5 jobs success**
  （Studio mock smoke 332、Bevy integration crates、wasm32 check、core tests Ubuntu + Windows）。

## 6. 限制 / 后续

- telemetry/bindings 只是场景数据进行**烘焙式**采样，不是实时数据源：无网络/轮询/推送、无外部数据适配器、
  无持久化采集/历史回放 UI、无阈值/滞回/单位换算、无曲线插值（仅 linear/step）。仍不是 60 fps 实时循环。
- 只能绑定 scene material 的 baseColor/emissive/metallic/roughness；不能绑定 transform/light/text/可见性，
  glTF 内置材质不可绑定；无仪表盘/标签/图表叠加层。
- 无专用 telemetry 编辑 UI（当前由 JSON/LLM `set` 编辑；Settings 显示计数）；没有资产/时间轴浏览。
- 下一步建议：`data source` 适配器（CSV/JSON/HTTP 模拟）与时间范围回放 UI → transform/light 绑定
  → 标签/仪表盘叠加层 → 实时固定步长循环。

## 7. 相关文件

- 规格：[`docs/rfcs/0012-telemetry-bindings.md`](../rfcs/0012-telemetry-bindings.md)
- Schema/方法/测试：[`crates/nx_scene/src/lib.rs`](../../crates/nx_scene/src/lib.rs)、
  [`crates/nx_scene/tests/telemetry.rs`](../../crates/nx_scene/tests/telemetry.rs)
- 命令：[`crates/nx_commands/src/lib.rs`](../../crates/nx_commands/src/lib.rs)、
  [`crates/nx_commands/tests/telemetry_set.rs`](../../crates/nx_commands/tests/telemetry_set.rs)
- Renderer：[`crates/nx_bevy_render/src/lib.rs`](../../crates/nx_bevy_render/src/lib.rs)、
  [`tests/sequence_gpu.rs`](../../crates/nx_bevy_render/tests/sequence_gpu.rs)
- 服务端/前端：[`state.rs`](../../crates/nx_studio_server/src/state.rs)、[`server.rs`](../../crates/nx_studio_server/src/server.rs)、
  [`prompt.rs`](../../crates/nx_studio_server/src/prompt.rs)、[`apps/studio/app.js`](../../apps/studio/app.js)
- Mock：[`apps/studio/server.mjs`](../../apps/studio/server.mjs)、[`smoke-test.mjs`](../../apps/studio/smoke-test.mjs)
- Demo：[`demos/scenes/digital-twin-showcase.json`](../../demos/scenes/digital-twin-showcase.json)
- E2E：[`browser-telemetry-e2e.mjs`](../../crates/nx_studio_server/scripts/browser-telemetry-e2e.mjs)
- 截图：[digital-twin-telemetry-peak.png](screenshots/digital-twin-telemetry-peak.png)、
  [digital-twin-contact-sheet.png](screenshots/digital-twin-contact-sheet.png)、
  [telemetry-e2e-peak-frame10.png](screenshots/telemetry-e2e-peak-frame10.png)、
  [telemetry-e2e-settings.png](screenshots/telemetry-e2e-settings.png)
