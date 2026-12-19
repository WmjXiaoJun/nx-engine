# P2-2 Material Textures Report — scene material 独立图片资产

- 日期：2026-12-20
- 规格：[RFC-0011](../rfcs/0011-material-textures.md)（Scene material image textures）
- 前序：[RFC-0009](../rfcs/0009-model-assets.md) 模型资产、[RFC-0010](../rfcs/0010-gltf-textures.md) glTF 贴图
- 目标：让 **scene material** 直接引用 `assets/` 下的独立图片文件——数字孪生的甲板/警示牌/遥测屏/平面图/设备贴图，
  不再必须包进 glTF；同时保持同一套 schema → 校验 → set → 渲染 → Studio → prompt/mock → demo 链路。

## 1. 数据与校验

`Material` 新增 5 个可选字符串路径（默认 None，序列化省略）；旧场景/旧命令不变：

| 字段 | 色彩空间 | 通道 / 语义 |
|---|---|---|
| `base_color_texture` | sRGB | × `base_color`；与 `pattern` 互斥（二者都占 base-colour 槽） |
| `metallic_roughness_texture` | linear | G=roughness、B=metallic |
| `normal_texture` | linear | 切线空间法线贴图；需要网格切线 |
| `occlusion_texture` | linear | R=AO |
| `emissive_texture` | sRGB | × `emissive`（`emissive=[0,0,0]` 时不发光） |

- `is_valid_texture_path` + `MAX_TEXTURE_PATH_BYTES=240`：`assets/` 相对、正斜杠、无 `..`/空段/反斜杠/盘符/前导斜杠，
  `.png`/`.jpg`/`.jpeg` 不区分大小写。非法 → `E013`（ASSET）于 `materials.<id>.<field>`。
- `pattern` + `base_color_texture` 同时存在 → `E008` 于 `materials.<id>.base_color_texture`；任一编辑顺序都会回滚。
- 路径合法但文件缺失/损坏 → renderer preflight 报错，消息包含 material id、field、path（`nx_scene::validate` 保持纯数据校验）。
- `nx_commands` 把五个字段登记为 Material 的 `OptionalScalar`：`set materials.<id>.<field> = "assets/..."` 或 `null` 可创建/替换/清除；
  整材质/整 map/`set_material`/`spawn` 带贴图材质均可；失败无副作用、归因与 undo/redo 沿用现有事务层。
- strict JSON：非字符串 → `C_DESERIALIZE`；未知字段/数组填充按既有严格规则拒绝。

## 2. Renderer

- 新增直接 `image` 依赖（`png`+`jpeg`，0.25），与 glTF 使用同一路径解析（cwd，测试时 workspace-root fallback）。
- `validate_material_textures(scene)` 在构建 headless app 前解码每个引用文件。
- `nx_material_to_bevy` 将贴图加载为 `Image` 并填入 `StandardMaterial`：
  baseColor/emissive `Rgba8UnormSrgb`，metallicRoughness/normal/occlusion `Rgba8Unorm`；均线性采样。
- 若任一材质使用 `normal_texture`，七个内置 primitive mesh（cube/sphere/plane/cylinder/cone/torus/capsule）
  在 spawn 前 best-effort `generate_tangents()`；glTF 模型沿用 RFC-0010 的 TANGENT/自动生成路径。
- 材质覆盖（`model.material`）也走同一 `nx_material_to_bevy`，所以 scene 贴图材质可用作模型覆盖材质。

## 3. Studio / prompt / mock

- Studio 材质编辑器新增 **IMAGE TEXTURES · PBR** 区块，五个文本框：
  `#material-base-color-texture`、`#material-metallic-roughness-texture`、`#material-normal-texture`、
  `#material-occlusion-texture`、`#material-emissive-texture`；空 = `set null`，非空 = `set` 路径；
  所选材质已设值时预填；材质列表显示 `tex:base` / `tex:emissive` / `tex:normal` 标签。
- LLM prompt + apply tool schema 已补五字段、路径规则、E013/E008、sRGB/linear 语义、emissive 相乘、
  set/null（不新增 op）；3 个 prompt 测试。
- Node mock 同步路径/冲突/类型/set/回滚/whole-map 校验，smoke **234 → 271**（+37）。

## 4. 数字孪生 demo

- `tools/generate-twin-model.mjs` 现在同时生成 5 张原创 PNG（Node zlib，零依赖、确定性）：
  `assets/textures/nx/twin_telemetry_screen.png`（128×128）、`twin_deck_albedo.png`、
  `twin_deck_normal.png`、`twin_deck_mr.png`、`twin_deck_ao.png`（512×288）；GLB 仍内嵌同一 screen PNG。
- `demos/scenes/digital-twin-showcase.json`：**13 实体/6 材质 → 14 实体/7 材质**；
  - `plinth` 改用 4 张外置贴图（albedo + metallic-roughness + normal + occlusion），factors 置 1；
  - 新增 `telemetry_board` 材质（baseColor + emissive 均指向外置 telemetry PNG，`emissive=[1,1,1]`）与
    一个面向相机的悬浮状态屏实体；其余模型/贴图/demo 叙事不变。
- 新旧静态截图对比（`nx_image_diff`）：**48,272 changed px / 9.31%（MAE 2.94）**，bbox `(134,170,706×341)`
  ——甲板警示条与右侧遥测屏可见变化（旧图→`docs/nx/screenshots/digital-twin-showcase.png`）。
- 静态图、20 帧 runtime 序列（`out/digital_twin_preview_check/`）与 contact sheet 重新烘焙；
  Studio 截图见 `docs/nx/screenshots/material-textures-studio.png`、`material-textures-grid-floor.png`、
  `material-textures-conflict.png`。

## 5. 验证

- **Rust 全相关回归**：`cargo test -q -p nx_scene -p nx_commands -p nx_llm_api -p nx_llm_provider_openai -p nx_cli -p nx_image_diff -p nx_gguf -p nx_llm_local -p nx_demo -p nx_bevy_render -p nx_studio_server`
  → **493 passed / 0 failed / 4 ignored**（exit 0）。
  - `nx_scene` +9 tests（`tests/material_textures.rs`），`nx_commands` +10（`tests/material_texture_set.rs`）→ 两包共 **174 passed**；
  - `nx_bevy_render --lib` **16 tests**（+2：五贴图槽/格式 + missing preflight）；`nx_studio_server --lib` **129 passed**（prompt +3）。
- **真实 GPU**（`sequence_gpu -- --ignored`）：**3/3**（digital-twin、orbit sequence、pattern gallery）。
  新 digital-twin：unique_colours=11,172、mean_brightness=46.72、dominant_share=0.404、colourful_share=0.081；
  移除 imported GLB 后 **79,654 px / 15.37%** 变化、MAE 8.12。
- **真实浏览器 E2E**（fresh real backend + digital-twin scene）：
  - 新 `crates/nx_studio_server/scripts/browser-material-texture-e2e.mjs` → **23/23**：材质面板预填、E008 冲突回滚、
    pattern→texture 切换（rev1）、emissive 清空（rev2）、E013 rollback；两次真实渲染 SHA-256 变化；
  - `browser-model-e2e.mjs`（更新场景计数 14/7）→ **18/18**；`browser-animation-e2e.mjs` → **13/13**；
    旧 `browser-e2e.mjs` → **58/58**。
- **Node mock smoke**：**271/271**；`node --check` app.js / E2E 脚本通过；无残留测试服务进程。
- **GitHub Actions `nx-ci`**：push 后的 run `50511298537`（commit `c6bf1ff`）**5/5 jobs success**
  （Studio mock smoke、Bevy integration crates、wasm32 check、core tests Ubuntu + Windows）。
- **无回归**：旧场景（无新字段）渲染/测试不变；orbit sequence、pattern-gallery GPU 测试仍全绿。

## 6. 仍有限制 / 下一步

- 无 glTF sampler 参数、`KHR_texture_transform`、UV2+、alphaMode/transparency、float image、mip 生成、纹理压缩或热重载；
  图片每次渲染完整解码（无 DDC）；贴图在材质面板以文本路径编辑，还没有资产浏览器/缩略图/上传。
- 字体/音频资产、glTF skins/morphs/animation、实时固定步长循环、遥测数据绑定、标签/仪表盘、大规模 LOD/实例化仍未做。
- `cast_shadow` 仍只存字段；仅 Triangles；模型整体仍是一个实体。

## 7. 相关文件

- 规格：[`docs/rfcs/0011-material-textures.md`](../rfcs/0011-material-textures.md)
- Schema/校验：[`crates/nx_scene/src/lib.rs`](../../crates/nx_scene/src/lib.rs)、
  [`crates/nx_scene/tests/material_textures.rs`](../../crates/nx_scene/tests/material_textures.rs)
- 命令：[`crates/nx_commands/src/lib.rs`](../../crates/nx_commands/src/lib.rs)、
  [`crates/nx_commands/tests/material_texture_set.rs`](../../crates/nx_commands/tests/material_texture_set.rs)
- Renderer：[`crates/nx_bevy_render/src/lib.rs`](../../crates/nx_bevy_render/src/lib.rs)
- Studio：[`apps/studio/app.js`](../../apps/studio/app.js)、[`crates/nx_studio_server/src/prompt.rs`](../../crates/nx_studio_server/src/prompt.rs)
- Mock：[`apps/studio/server.mjs`](../../apps/studio/server.mjs)、[`apps/studio/smoke-test.mjs`](../../apps/studio/smoke-test.mjs)
- 生成器/贴图：[`tools/generate-twin-model.mjs`](../../tools/generate-twin-model.mjs)、
  [`assets/textures/nx/`](../../assets/textures/nx/README.md)
- Demo：[`demos/scenes/digital-twin-showcase.json`](../../demos/scenes/digital-twin-showcase.json)
- 浏览器 E2E：[`browser-material-texture-e2e.mjs`](../../crates/nx_studio_server/scripts/browser-material-texture-e2e.mjs)
- 截图：[material-textures-studio.png](screenshots/material-textures-studio.png)、
  [material-textures-grid-floor.png](screenshots/material-textures-grid-floor.png)、
  [material-textures-conflict.png](screenshots/material-textures-conflict.png)、
  [digital-twin-showcase.png](screenshots/digital-twin-showcase.png)
