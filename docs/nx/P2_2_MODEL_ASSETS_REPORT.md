# P2-2 Model Assets Report — glTF / GLB 模型资产第一增量

- 日期：2026-12-19
- 产品方向：[DIGITAL_TWIN](../design/DIGITAL_TWIN.md)（数字孪生优先，同时服务游戏）
- 规格：[RFC-0009](../rfcs/0009-model-assets.md)（模型资产第一增量）
- 后续（同日）：glTF 材质贴图已补齐，见 [RFC-0010](../rfcs/0010-gltf-textures.md) / [P2_2_TEXTURES_REPORT.md](P2_2_TEXTURES_REPORT.md)；本报告“贴图忽略”的描述只代表模型资产第一增量当时状态。
- 再后续（2026-12-20）：scene-material 独立图片字段（RFC-0011）把 demo 扩到 14 实体/7 材质（甲板四贴图 + 外置 emissive 状态屏），见 [P2_2_MATERIAL_TEXTURES_REPORT.md](P2_2_MATERIAL_TEXTURES_REPORT.md)；本报告的 13/6 计数为第一增量当时值。
- 目标：让数字孪生真实设备/建筑/产线资产能以 glTF 2.0 / GLB 进入 JSON 场景、由真实渲染器画出来，
  并在 Studio 中可编辑、由 LLM prompt 可理解、通过事务/校验/回滚；旧的 primitive 场景完全不受影响。

## 1. 数据与校验（nx_scene）

`Entity` 新增可选 `model`（additive，省略时 JSON 不出现）：

```json
"pump_station": {
  "transform": {"translation": [0, 0.06, 0]},
  "model": {"path": "assets/models/nx/twin_pump_station.glb", "cast_shadow": true}
}
```

- `ModelRenderer { path, material: Option<String>, cast_shadow: bool=default true }`；
  `material` 缺省省略，`cast_shadow:true` 也按序列化约定省略。
- **路径规则**（`nx_scene::is_valid_model_path` / `MAX_MODEL_PATH_BYTES=240`）：`assets/` 前缀、相对地址、
  正斜杠、`.glb`/`.gltf`（大小写不敏感）、无 `..`/`.`/空段、无 `\`、`:`、leading slash；错误码
  **`E013`**（`error_code::ASSET`），精确 path `entities.<id>.model.path` + hint。
- `model.material` 若存在必须引用已有 `materials.<id>`，否则 `E004` 在
  `entities.<id>.model.material`。
- 严格 JSON：`model: []`、未知字段、错类型、重复 key 都拒绝（`E000` import / `C_DESERIALIZE` set）。
  旧场景 round-trip 与默认字段完全不变（旧 `mesh.primitive` 路径保持原样）。
- 文件存在/解析不在 `nx_scene`（纯数据校验）里查；渲染器在渲染前置校验里加载并报
  `entity `<id>` failed to load model asset `<path>`: ...`；序列帧失败不会留下半套帧。

## 2. 命令（nx_commands，schema-aware `set`）

- `set entities.<id>.model = {...}` 创建/替换；`null` 移除（JSON 省略）。`spawn` 的 entity 可直接带 `model`。
- 子路径：`model.path`、`model.material`（值或 `null` 清空）、`model.cast_shadow`；`model` 不存在时
  子路径先物化 `{path:"", cast_shadow:true}`，最终校验在 `.path` 报 `E013` 直到写入合法路径。
- 校验失败按既有事务回滚并归因到 op（含 E013/E004 多 op、引用材质被删除、预存坏状态等）。
- 新增 `crates/nx_commands/tests/model_set.rs` **8 tests**；`nx_commands` 现 **95 tests**。

## 3. 渲染器（nx_bevy_render）

- 新依赖 `gltf = 1.4`（`KHR_materials_unlit` feature）；只用 `gltf::Gltf::open` +
  `import_buffers`，不在这里解码图片（glTF 贴图/法线/ORM/emissive 留待下个增量）。
- 渲染前 `validate_model_assets(scene)` 预检（每个可见 model 只查一次）：文件存在、glTF/GLB 可解析、
  buffers 可读、存在 default scene（否则 fall back 到第一个 scene）。
- `spawn_nx_scene` 中按实体创建 glTF children：
  - 遍历 default scene 节点，累乘父/子变换（`Mat4`），压平但保留每个 primitive 的世界 transform；
  - primitive 作为 owning nx entity 的 Bevy children；父实体仍是唯一场景级 transform，motion 会带动
    整个模型；同时给根实体补上 `GlobalTransform` / `Visibility` / `InheritedVisibility` /
    `ViewVisibility`，避免 Bevy B0004 警告且保证层级变换/可见性正确；
  - 只接受 Triangle list（strip/fan/points/lines 跳过）；取 POSITION/NORMAL/TEXCOORD_0/indices，
    缺失 normals 时 `Mesh::compute_normals()`；空顶点或非法未索引长度跳过；
  - material 有场景 `model.material` 覆盖时，所有 primitive 使用该材质（支持已有 pattern/unlit）；
    否则映射 glTF PBR 系数：`baseColorFactor`→`Color::linear_rgba`，`metallicFactor`，
    `roughnessFactor`（下限 0.04），`emissiveFactor`，`unlit()`，`double_sided`；
  - 资产路径相对 process cwd（CLI/Studio 从 engine 根运行），测试中额外回落 workspace root
    （`CARGO_MANIFEST_DIR/../..`）。
- 新增 CPU tests：`.gltf` 外置 buffer、`.glb` 内嵌 BIN、generated twin GLB 都能加载；
  26-node/22-primitive 压平后平移/旋转保持；override material 覆盖全部 primitive；缺失文件预检错误含实体/路径。
- 真实 GPU ignored test（`sequence_gpu.rs`）：渲染 960×540 数字孪生场景，检查颜色统计，并把
  `pump_station.model=None` 再渲染，要求 changed pixels > 2000（实际 **77,064 / 14.87%**，MAE 8.70）。

## 4. Studio / prompt / mock

- **Studio 实体面板 MODEL 区块**（`#entity-model-section`）：
  - `#model-path` 文本框、`#model-material`（“glTF 内置材质（不覆盖）”或已有 scene material）、
    `#model-cast-shadow`；应用/重置走现有实体表单。
  - 有 path → 整体 `set entities.<id>.model={path,material?,cast_shadow}`；空 path → `null`。
    空路径/E013 失败时服务端 422 + `#scene-error` 显示、revision/generation/场景不变；重置可恢复。
  - `entityType`/label 把 model-only 实体当 mesh 类型，标签 `model`。
- **LLM prompt**：系统 prompt + `apply` tool schema 新增 `Entity.model` 数据模型、路径规则、material
  override、cast_shadow、E013/E004、文件缺失→渲染失败、`set` 整体/null/子路径、`spawn`；摘要列出
  model 实体；新增 3 个 prompt/schema tests（server lib 123→126）。
- **Node mock**：加入 E013 路径校验/E004 material ref/模型 strict schema、whole/null/子路径 set、
  default 物化、prefix replay op 归因、`models`/`model_entities` summary；
  smoke **199 → 234**（+35）。
- **数字孪生示例**：`demos/scenes/digital-twin-showcase.json`（13 实体 / 6 材质 / 960×540 / runtime 10fps 2s
  → 20 帧）：imported pump-station GLB、深色 plinth、teal blueprint grid 地面、暖/冷灯、悬浮传感器球、
  细桅杆、旋转扫描环（`motion` spin 18°/s）。
- **生成器**：`tools/generate-twin-model.mjs`（零依赖、确定性）→
  `assets/models/nx/twin_pump_station.glb`（68,872 B，26 nodes / 20 meshes / 22 mesh-bearing nodes，
  8 materials，base/pump/motor/twin tanks/control cabinet 及屏幕/指示灯/管道）。

## 5. 验证汇总

- **Rust 全相关回归**：`cargo test -q -p nx_scene -p nx_commands -p nx_llm_api -p nx_llm_provider_openai -p nx_cli -p nx_image_diff -p nx_gguf -p nx_llm_local -p nx_demo -p nx_bevy_render -p nx_studio_server`
  → **468 passed / 0 failed / 4 ignored**（exit 0）。
  - `nx_scene` **60**（新增 model_assets 8）；`nx_commands` **95**（新增 model_set 8）；
  - `nx_studio_server` **126** lib tests；`nx_bevy_render` **14 passed / 3 GPU-ignored** tests；
  - `nx_bevy_render --lib` 13 tests（含新增 2 个 glTF CPU tests）。
- **真实 GPU**：数字孪生静态图 `out/visual_check/digital-twin-showcase.png`（960×540, 318,995 B）；
  `nx_render_sequence` 20/20 帧（960×540，10 fps / 2 s）到 `out/digital_twin_preview_check/`；
  GPU ignored test **1/1**（7.85 s）；unique_colours 6,673、mean brightness 43.94、dominant share 0.426、
  colourful share 0.071；无 model diff changed=77,064 (14.87%) MAE 8.70。
- **Studio 浏览器 E2E（真实后端 + digital-twin-showcase）**：
  `browser-model-e2e.mjs` **18/18**：MODEL 字段初值、material override 成功（rev 1/gen 1，before/after
  SHA 不同）、非法 `../evil.glb` → E013 前端错误 + 回滚（rev 仍 1）、重置后 cast_shadow=false rev2/gen2、
  清空 path 移除 model rev3/gen3 且渲染可见变化；无 JS exception/console error（apply 约 3.4–3.9 s/次）。
- **回归**：动画浏览器 E2E 再跑 **13/13**；旧 Studio v2 浏览器 E2E **58/58**；
  Node mock smoke **234/234**；`nx_studio_server --lib` **126/126**。
- 本轮再次手工跑过真实 GPU 的 digital twin ignored test 并确认 B0004 警告为 0（补 Visibility 组件后）。

## 6. 已知限制 / 下一步

- **glTF 材质贴图不支持**（baseColor/normal/ORM/emissive maps 被明显忽略；仅 PBR 系数 + unlit/double-sided）；
  `gltf::import_buffers` 绕过图像解码是有意为之。下个 asset 增量优先贴图/图片资产。
- 仅 Triangles；不支持 skins/morph targets/glTF animation、Draco/KTX2/meshopt 压缩、稀疏访问器；
  无 external resource 安全 sandbox；未做资产 manifest/DDC/浏览器/热重载；`cast_shadow` 字段被接受但
  与旧 primitive 一样尚未强制使用（保持现有渲染状态）。
- 文件存在只在 renderer preflight 查，`nx_scene::validate` 只做路径语法（E013）；`nx_cli validate`
  不检查文件存在。缺失/坏资产会使 apply/render 失败（不会提交）或 render 子命令出错。
- 一个模型被当作一个整体：无 per-node 编辑/选择/碰撞；无地理坐标、遥测绑定、标注/UI、实时 60fps
  （当前仍是烘焙帧）；这些是 `DIGITAL_TWIN.md` 的 T1–T3 路线。
- 已有的 `add_material`/per-error op 归因细节/CommandBatch & nx_llm_api strictness 等 P1 遗留仍在
  `KNOWN_ISSUES.md`，不在本轮范围。

## 7. 相关文件

- RFC：[`docs/rfcs/0009-model-assets.md`](../rfcs/0009-model-assets.md) · 方向：[`DIGITAL_TWIN.md`](../design/DIGITAL_TWIN.md)
- Scene / commands：[`crates/nx_scene/src/lib.rs`](../../crates/nx_scene/src/lib.rs)、
  [`crates/nx_commands/src/lib.rs`](../../crates/nx_commands/src/lib.rs)；
  tests：[`model_assets.rs`](../../crates/nx_scene/tests/model_assets.rs)、
  [`model_set.rs`](../../crates/nx_commands/tests/model_set.rs)
- Renderer：[`crates/nx_bevy_render/src/lib.rs`](../../crates/nx_bevy_render/src/lib.rs)、
  [`tests/sequence_gpu.rs`](../../crates/nx_bevy_render/tests/sequence_gpu.rs)、
  [`Cargo.toml`](../../crates/nx_bevy_render/Cargo.toml)
- Server / prompt：[`prompt.rs`](../../crates/nx_studio_server/src/prompt.rs)
- Studio：[`apps/studio/app.js`](../../apps/studio/app.js)、[`server.mjs`](../../apps/studio/server.mjs)、
  [`smoke-test.mjs`](../../apps/studio/smoke-test.mjs)
- E2E：[`browser-model-e2e.mjs`](../../crates/nx_studio_server/scripts/browser-model-e2e.mjs)
- Demo / model：[`digital-twin-showcase.json`](../../demos/scenes/digital-twin-showcase.json)、
  [`twin_pump_station.glb`](../../assets/models/nx/twin_pump_station.glb)、
  [`generate-twin-model.mjs`](../../tools/generate-twin-model.mjs)
- 截图：[digital-twin-showcase.png](screenshots/digital-twin-showcase.png)、
  [digital-twin-studio.png](screenshots/digital-twin-studio.png)、
  [digital-twin-contact-sheet.png](screenshots/digital-twin-contact-sheet.png)
