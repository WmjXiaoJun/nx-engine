# P2-2 Report（起步）— 严格 JSON 清理 + 新几何 / 程序化材质 / unlit + Studio 编辑

- 日期：2026-12-18
- 本轮回应："解决遗留然后下一步"：先清掉 KNOWN_ISSUES 里与场景解析/材质有关的遗留，再开始 P2-2（内容与表现）的第一块：**新 primitive、程序化 Pattern 纹理、unlit、Studio 可编辑、pattern demo**；顺手修掉一个偶发测试 flake。
- 规格：[RFC-0007](../rfcs/0007-materials-and-primitives.md)；证据图：[pattern-gallery.png](screenshots/pattern-gallery.png)（纯渲染）、[pattern-gallery-studio.png](screenshots/pattern-gallery-studio.png)（Studio 改 pattern 后）。
- 后续（2026-12-19）：同属 P2-2 的**属性动画第一增量**已落地，见 [RFC-0008](../rfcs/0008-property-animation.md) / [P2_2_ANIMATION_REPORT.md](P2_2_ANIMATION_REPORT.md)；本报告末尾"尚未做动画 clip"的描述只代表 12-18 当时状态。
- 后续（2026-12-19）：**glTF/GLB 模型资产第一增量**已落地，见 [RFC-0009](../rfcs/0009-model-assets.md) / [P2_2_MODEL_ASSETS_REPORT.md](P2_2_MODEL_ASSETS_REPORT.md)；产品方向见 [DIGITAL_TWIN.md](../design/DIGITAL_TWIN.md)。

![Pattern Gallery — 960×540 rendered by nx_bevy_render](screenshots/pattern-gallery.png)

## 1. 遗留清理

### 1.1 严格场景 JSON（KNOWN_ISSUES P1 #1/#2）

- 新增 `nx_scene/src/strict.rs`：用 `Raw` AST（保留重复 key/顺序）做两层检查：
  1. **重复 key**（任意对象，含 entities/materials map 与嵌套对象）→ `E000`，path 例如 `entities.hero`、`materials.steel`、`mystery`；不再 last-wins。
  2. **形状检查**：struct/map 位置只接受 JSON object；数组只能在真正的数组字段（`transform.translation/rotation_euler_deg/scale`、colors、`tags`、`pattern.color_a/b`、`spin_deg_per_s`、`orbit.center`、`clear_color` 等）→ 如 `[]`、`settings: []`、`entities.hero: []`、`entities.hero.transform: []`、`runtime: []`、`materials.m.pattern: []` 都报 `E000`（`Scene::from_json_str` / `SceneStore::from_json_str`）或 `C_DESERIALIZE`（`set` 整体赋值，path = 命令路径）。
  - 语法错误保留原来的 `line X, column Y` 消息；未知字段/枚举/类型错误仍经 typed decode（`line X, column Y`）；`Scene` 也改为自定义 `Deserialize`，所以 `serde_json::from_str::<Scene>` 同样严格。
- 更新旧“数组式 struct 被接受”的 edge 断言（nx_scene 2 测试改写/新增 15 例；nx_commands `struct_fields_accept_positional_json_arrays` → `struct_fields_reject_positional_json_arrays` 16 例）；`cone` 由“非法 primitive”改成 `pyramid`（cone 现在是合法 primitive）。
- **仍未覆盖（已记录 KNOWN_ISSUES）**：`CommandBatch::parse` 自身（batch/op 对象重复 key、typed op 负载如 `spawn.entity: []`）仍 derive serde；`nx_llm_api` 配置结构（`sampling: []` 等）也未改——留作后续 P1 项。
- 成本：场景解析约 2×（Raw + typed；仅解析路径），大 JSON 多保留一份 Raw；深递归仍受 serde_json 限制。

### 1.2 偶发测试 flake（provider mock server）

- 组合跑测试时 `nx_llm_provider_openai` 曾偶发失败（0–6/10 不等）；单独 stress 30 次抓到 1 次（`mid_stream_error_event_is_surfaced`：本地 mock 请求 `error sending request`），再跑 80/120 次又各抓到一次不同测试。根因是测试里手写的 mock HTTP server 用 **non-blocking accept 轮询**，Windows 上偶尔 transient accept 错误导致 listener 被 drop，客户端立刻失败；不是产品 provider 的 bug。
- 修复：测试 `MockServer` 改为 **blocking accept**（每个测试恰好连一次；Drop 仍 detach 线程，不阻塞 teardown）；并注释说明。验证：单二进制 `--test-threads=10` **150 次连跑 0 失败**；组合 `cargo test` 连跑 3 次 exit 0、0 FAILED；`nx_llm_provider_openai` 10 tests 全绿。属测试稳定性修复，不改变产品行为。记录在此以免误以为产品仍有 flake。

### 1.3 KNOWN_ISSUES

`core-fixes` 已更新 `docs/nx/KNOWN_ISSUES.md`：P1 原 1–8 中已修的移入“已修”（含 pattern/unlit/new primitive、严格解析、runtime/motion set 等）；剩余 open：`add_material`/新 map 条目、逐条错误 op 归因、`expected_generation` 上层（注：Studio 已支持；`nx_demo` 仍未）、`CommandBatch` 严格、`nx_llm_api` 严格、烘焙/实时等 runtime 限制。Lead 后续补了 `expected_generation` 条目的现状说明（见 KNOWN 文内）。

## 2. P2-2 表现层（新 primitive / Pattern / unlit）

### 2.1 数据与命令

- `nx_scene`：
  - `Primitive` 新增 `Cylinder / Cone / Torus / Capsule`（JSON snake_case）。尺寸约 1 单位，由 entity scale 缩放。
  - `Material` 新增 `pattern: Option<Pattern>` 与 `unlit: bool`（默认 false，`false` 省略）；结构：`Pattern {kind: checker|stripes|grid|dots, color_a:[f32;4], color_b:[f32;4], scale: 2..=64}`（默认色 cream/ink、scale 8）。校验 `E008` + 精确 path（color 分量 finite∈[0,1]；scale 2..=64）；未知 kind/字段 parse error。旧材料 JSON 序列化不增加键。
  - 新测试 `tests/materials_visual.rs` 4 tests（primitive 往返/非法、pattern/unlit 默认与往返、校验路径、diff）。
- `nx_commands`：
  - schema 感知 `set`：`materials.<id>.pattern`（整体对象/null、缺失物化默认、`kind/color_a/color_b/scale` 及元素路径）、`.unlit`；整 `materials.<id>` 替换；新 primitive 可 `set`/`spawn`。
  - `set_material` 增加可选 `pattern`、`unlit`（JSON 缺省省略、旧批兼容；no-change 判断含它们；`pattern: null` 视为未提供，清空用 `set materials.<id>.pattern = null`）。
  - 无效 pattern → 最终校验 E008 + 回滚 + op 归因（多 op 前缀归因测试）；`visual_set.rs` 11 tests。`edge_cases` 的 `cone` 非法断言改为 `pyramid`。
- `nx_studio_server/src/prompt.rs`：LLM prompt 的 primitive 列表加 4 个新值；`set_material` 描述加 `pattern`/`unlit`；`describe_op` 显示 `pattern`/`unlit`（Lead 修复了 `SetMaterial` 新字段的 match 编译错误）。

### 2.2 渲染（`nx_bevy_render`）

- **新 mesh**（Bevy 0.20.1）：`Cylinder::new(0.5,1.0).mesh().resolution(32)`（Ø1×H1）、`Cone::new(0.5,1.0).mesh().resolution(32)`（底Ø1×H1）、`Torus::new(0.25,0.5).mesh()`（外Ø1、管Ø0.25、XZ 平面）、`Capsule3d::new(0.25,0.5).mesh()`（Ø0.5、含帽高 1、沿 Y）；均带 UV、受 entity scale；cube/sphere/plane 代码未动。
- **Pattern**：`pub fn pattern_rgba(&Pattern, resolution) -> Vec<u8>` + `PATTERN_TEXTURE_RESOLUTION = 256`；RGBA8 sRGB → `Image` + linear sampler → `StandardMaterial.base_color_texture`（与 base_color 相乘）。语义：checker 格、stripes 沿 U 竖带、grid color_a 底 + color_b 细线（AA）、dots color_a 底 + 每格中心 color_b 圆点（r≈0.30 cell，AA）；scale=每 UV 轴单元数。`unlit` → `StandardMaterial.unlit = true`。**无外部图片/资产文件**。
- **验证**：
  - `cargo test -q -p nx_bevy_render` → **12 passed（11 lib + 1 bin），2 ignored**（新增 7 个 pattern CPU tests）；ignored GPU 测试（2）teammate 实跑 **2 passed, 14.4s**（orbit sequence + pattern-gallery 静态）。
  - `demos/scenes/pattern-gallery.json`（12 实体/7 材质，960×540）→ `out/visual_check/pattern-gallery.png`，960×540，257,697 B，sha256 `729086c1…`；unique RGB 9,237、mean brightness 45.16、最大单色占比 51.7%（clear color 背景）；目视 checker 地面、条纹 torus、teal grid cone、紫金 dots capsule、条纹 cylinder、粉青 unlit cube、chrome orb 正常。
  - **旧场景逐像素回归**：用修改前/后二进制分别渲 amber-atelier / daylight-study / minimal → `nx_image_diff` **changed=0, MAE=0, max=0**；orbit-showcase 16 帧 sequence 重跑 **16/16 SHA-256 与修改前完全一致**（runtime 预览未受新材质/几何影响）。

### 2.3 Studio UI + mock（`apps/studio`）

- 新 primitive：添加按钮 `+ 圆柱 / + 圆锥 / + 圆环 / + 胶囊`（原 6 个保留）；primitive 下拉 7 值；默认材质按场景顺序（pattern-gallery 命中 stripes_coral/grid_teal/stripes_coral/dots_violet）；复制/删除保留 mesh。
- 材质编辑器：**PATTERN / UNLIT** 区块（启用/移除、kind 4 值、color_a/b RGBA×4、scale 2..64、unlit 复选框）；pattern 变化按整体 `set materials.<id>.pattern`（移除→null），unlit → `set materials.<id>.unlit`，基础字段仍 `set_material`；新建材质也支持 pattern/unlit（整 map 替换）；客户端校验 + 服务端 E008 显示在材质/场景错误区、状态区与日志；失败保留草稿并回滚。
- mock `server.mjs` 同步：新 primitive/pattern/unlit 校验、`set materials.<id>.pattern` 整体/子路径/null/物化、`set_material` 可选字段、E008 7 类、整体回滚、diff/material 摘要；`node smoke-test.mjs` **172/172**（+14）。
- 真实后端 UI 走查（studio-web，headless Chrome；Lead 重建的 13:59:10 exe；隔离 4189 + pattern-gallery）：**26/26**：
  - checker_floor checker→dots + colors + scale 12→6 → rev1；image diff **126,592 px（24.42%）**，MAE 6.675；After hash 变化；
  - neon_sign unlit off→on→off：rev2/rev3；changed 12,113；确定性回到相同 After hash；
  - `+ 胶囊` spawn（rev4）→ 切 torus（rev5）→ 复制（rev6）→ 删除（rev7，changed 0 且 hash 回到 rev5）；
  - E008 回滚：注入 scale 99 → 真实 422 C_VALIDATION，界面显示 `[E008] pattern.scale must be in 2..=64, got 99 at materials.checker_floor.pattern.scale`；rev/gen 不变、scene 未改、hash 不变。
  - 旧流程回归：新二进制 + minimal_scene `browser-e2e.mjs` **58/58**（4191；4190 是 Node undici bad-port 例子，非应用问题）。
- Studio 截图：`docs/nx/screenshots/pattern-gallery-studio.png`（pattern 改为 dots 后）。

### 2.4 Demo

- 新场景 `demos/scenes/pattern-gallery.json`（+ 渲染 `demos/scenes/pattern-gallery.png` 257,697 B）：
  checker 地面、coral 条纹 torus/cylinder、teal grid cone、紫金 dots capsule、粉青 unlit 霓虹 cube、chrome orb、charcoal plinth；三盏灯（暖 directional + 冷/暖 point）。960×540。
- 打开：`.\start-studio.ps1 -Scene demos\scenes\pattern-gallery.json`；运行预览仍可用（orbit-showcase）。

## 3. 验证汇总

**Lead 复跑**

- **Rust：420 passed / 3 ignored**：
  - nx_scene **43**（edge 23 + materials_visual 4 + runtime 5 + scene_validation 11）
  - nx_commands **74**（edge 38 + runtime_set 12 + transactions 13 + visual_set 11）
  - nx_llm_api 31、nx_llm_provider_openai 10、nx_image_diff 4、nx_gguf 107+1 ignored、nx_demo 21
  - nx_studio_server **118**、nx_bevy_render **12+2 ignored**
  - `nx_llm_local` 仍仅 `cargo check`（接口占位，不测试本地推理）
  - 组合 `cargo test` 连跑 3 次 exit 0（修 provider mock flake 后）；provider 单二进制 stress 150 次 0 失败。
- `smoke.ps1` **247/247**；`runtime-smoke.ps1`（真 GPU）**62/62**；Node mock smoke **172/172**；旧 browser E2E **58/58**；demo 画廊验收（修复前一轮）42/42。
- `demos/scenes/pattern-gallery.json` 与 `orbit-showcase.json` `nx validate` 通过。
- 新 demo 渲染：`out/visual_check/pattern-gallery.png` 960×540；旧场景 pixel-identical 回归（见 §2.2）。
- 真实后端 UI 26/26 与 GPU ignored 2 passed 由 teammate 执行（证据 `out/studio/verify/p22-*`、`out/visual_check/`）。

**GitHub Actions**：本轮推送后 `nx-ci`（run `50238610610`）在 GitHub 上 **5/5 success** —— nx core tests（Ubuntu + Windows；含 strict/visual suites）、nx Bevy integration crates（含 `nx_bevy_render` 12 CPU tests）、Studio web smoke（172）、wasm32 check；Pages 已同步 pattern-gallery。

## 4. 已知限制 / 后续

- 严格解析只覆盖 **Scene JSON（from_json_str / serde）+ set 整体替换**；`CommandBatch::parse`、typed op 负载、`nx_llm_api` 配置仍非严格（KNOWN_ISSUES open）；`set` 仍不能新建 `materials.<new>`（用整 map 替换；`add_material` op 待做）。
- Pattern：256² 单 mip（远处可能 shimmer）、每材质一张纹理（无去重）、无纹理变换、alpha 保留但材质仍 Opaque；grid/dots AA；奇数 checker 在环绕 UV 网格有接缝（demo 用偶数）；cone 极坐标 UV；capsule 极点 pinch；`cast_shadow` 仍未使用（原有）。
- 仍未做：图片文件/glTF 资产管线、动画 clip、音频、运行时 UI、2D/VFX、物理、脚本、网络、native 构建、wasm 实测、真实实时循环；实时 60fps（runtime 仍是烘焙帧）；Gateway/多用户；本地 LLM 运行时。
- 运行时烘焙约 4.3–4.7s / 16 帧，持状态锁（P2-1 runtime 遗留）；strict 解析成本 ~2×；`nx_scene` 深度递归限制。
- 后续顺序（DESIGN_V4 P2-2 续）：图片/glTF 资产管线与引用校验、动画 clip + scrub、音频、运行时 UI、2D/VFX；并行：`add_material` op、per-error op 归因、CommandBatch/nx_llm_api 严格化、实时/固定步长循环。

## 5. 相关文件

- 规格：[`docs/rfcs/0007-materials-and-primitives.md`](../rfcs/0007-materials-and-primitives.md)
- 核心：`crates/nx_scene/src/{lib.rs,strict.rs}`、`tests/{materials_visual.rs,edge_cases.rs}`；`crates/nx_commands/src/lib.rs`、`tests/visual_set.rs`
- 渲染：`crates/nx_bevy_render/src/lib.rs`、`tests/sequence_gpu.rs`、`README.md`
- 后端 prompt：`crates/nx_studio_server/src/prompt.rs`
- 前端：`apps/studio/{app.js,server.mjs,smoke-test.mjs,README.md}`
- Demo：`demos/scenes/pattern-gallery.{json,png}`；截图 `docs/nx/screenshots/pattern-gallery*.png`
- 遗留清单：`docs/nx/KNOWN_ISSUES.md`
