# P2-2 Textures Report — glTF 材质贴图第一增量

- 日期：2026-12-19
- 规格：[RFC-0010](../rfcs/0010-gltf-textures.md)（glTF material textures）
- 前序：[RFC-0009](../rfcs/0009-model-assets.md) / [P2_2_MODEL_ASSETS_REPORT.md](P2_2_MODEL_ASSETS_REPORT.md)
- 后续（2026-12-20）：独立 scene-material 图片字段已由 [RFC-0011](../rfcs/0011-material-textures.md) / [P2_2_MATERIAL_TEXTURES_REPORT.md](P2_2_MATERIAL_TEXTURES_REPORT.md) 落地；本报告“scene material 独立图片字段未做”的限制只代表当时状态。
- 目标：把上一增量“几何 + PBR 系数”的 glTF/GLB 模型升级为**带贴图的 PBR 材质**——数字孪生的屏幕/标签/铭牌/
  真实表面贴图，以及游戏的通用 PBR 资产。无需改 scene JSON / command / prompt / mock schema。

## 1. 实现

- `GltfAsset` 现在包含解码后的 `gltf::image::Data`：`gltf::import_images(&document, parent_dir, &buffers)`。
  支持 GLB 内嵌图片与 `.gltf` 相对外部图片；损坏/缺失图片在 renderer preflight 就失败。
- 贴图转换 `gltf_image_to_bevy`：常见 8-bit（R8/RG8/RGB8/RGBA8）与 16-bit 图像转 RGBA8
  （16-bit 取高字节）；浮点图像暂跳过并保留 factor-only 材质。
  - sRGB：`baseColorTexture`、`emissiveTexture` → `TextureFormat::Rgba8UnormSrgb`；
  - linear：`metallicRoughnessTexture`、`normalTexture`、`occlusionTexture` → `Rgba8Unorm`。
  - `ImageSampler::linear()`；图片按 `(image_index, srgb)` 在场景构建内缓存，多个 primitive/material 复用解码结果与句柄。
- `gltf_material_to_standard` 将 glTF 贴图接入 `StandardMaterial`：
  `base_color_texture` / `base_color_channel`、`metallic_roughness_texture`（G=roughness, B=metallic）、
  `normal_map_texture` / channel、`occlusion_texture`、`emissive_texture`；`tex_coord=1` 用 `UvChannel::Uv1`。
- 网格输入：`TEXCOORD_0`、`TEXCOORD_1` → `ATTRIBUTE_UV_0` / `ATTRIBUTE_UV_1`；读取 `TANGENT`；
  若有法线贴图但缺切线，在 normals + UV0 齐备时调用 `Mesh::generate_tangents()`（失败则忽略）。
- 旧行为保留：无贴图的 glTF（如 twin 模型的大多数材质）仍用 PBR factors；`model.material` 的 scene
  材质覆盖仍优先于 glTF 材质（覆盖掉 glTF 贴图）；既有图案/材质逻辑不变。

## 2. 数字孪生 demo 的可视贴图

- `tools/generate-twin-model.mjs` 新增一个**原创、程序化生成的 128×128 遥测屏幕 PNG**（深青底、网格、
  青色趋势线、条形图、标题块），用 Node 内置 zlib 写 PNG，嵌入 GLB bufferView，并定义为
  `images[0]` / `textures[0]` / `samplers[0]`。
- `status_teal` 材质：`baseColorTexture` + `emissiveTexture` 都指向该贴图，`baseColorFactor`/`emissiveFactor`
  置 1，因此控制柜屏幕在真实渲染中显示线图与条形读数（见截图）。生成 GLB 从 68,872 B → **70,204 B**，
  仍为确定性零依赖生成。
- 渲染截图：`docs/nx/screenshots/digital-twin-showcase.png`、`digital-twin-contact-sheet.png`（20 帧
  runtime 重新烘焙）；旧无贴图 screenshot 与新图用 `nx_image_diff` 比较：**3,315 changed pixels /
  0.639% / bbox 52×79 @ (562,253)**，差异恰好落在控制柜屏幕上。

## 3. 验证

- **Rust 全相关回归**：`cargo test -q -p nx_scene -p nx_commands -p nx_llm_api -p nx_llm_provider_openai -p nx_cli -p nx_image_diff -p nx_gguf -p nx_llm_local -p nx_demo -p nx_bevy_render -p nx_studio_server`
  → **469 passed / 0 failed / 4 ignored**（exit 0）。
  - `nx_bevy_render --lib` → **14 tests**（较上一增量 +1：`gltf_textures_decode_and_wire_base_normal_orm_and_emissive_slots`）。
  - 新增/更新的 CPU tests 覆盖：`.gltf` 外置 buffer + FlightHelmetLowPoly 的 15 张图；五个贴图槽
    （base/normal/metallicRoughness/occlusion/emissive）与 sRGB/linear 格式；PalmTree emissive map；
    twin GLB 带嵌入屏幕贴图加载。
  - 依然全绿的场景/命令/服务端/mock 回归未受影响（`nx_scene` 60、`nx_commands` 95、`nx_studio_server` 126）。
- **真实 GPU**：`cargo test -p nx_bevy_render --test sequence_gpu -- --ignored --nocapture` → **3/3**
  （digital-twin + orbit sequence + pattern-gallery）。digital-twin 统计：unique_colours=7,158、
  mean_brightness=43.46、dominant_share=0.426、colourful_share=0.066；移除 imported GLB 后
  **77,045 px / 14.86%** 变化、MAE 8.46（说明模型/贴图仍真实贡献画面）。
- **Studio 模型浏览器 E2E**：重建 `nx-studio-server` 后对 textured twin GLB 重跑
  `browser-model-e2e.mjs` → **18/18**（material override 重渲染、E013 回滚、cast_shadow、移除模型）。
- 静态/序列：960×540 静态图 + 20/20 帧（10 fps / 2 s）重新烘焙；无 B0004 警告。

## 4. 已知限制 / 下一步

- glTF sampler（filter/mip/wrap）、`KHR_texture_transform`、纹理 swizzle/atlas、UV2+、浮点图像、
  `alphaMode`/`alphaCutoff`/透明排序暂未实现；生成的 Image 无 mip 链（仅线性采样）。
- 贴图只来自 glTF/GLB 内部/随附文件；**scene material 的独立图片字段**（例如
  `materials.wood.base_color_texture: "assets/..."`）、图片资产面板、DDC、纹理压缩、热重载未做。
- 仍只有 Triangles + 无骨骼/蒙皮/动画；`cast_shadow` 仍未生效；模型整体是一个实体，不支持
  per-node 选择/碰撞。
- 下一步按 `DIGITAL_TWIN.md`：独立图片/资产 manifest + 场景材质贴图 → 遥测数据绑定/时间回放 →
  标注/仪表盘 → 实时 60fps 循环。

## 5. 相关文件

- 规格：[`docs/rfcs/0010-gltf-textures.md`](../rfcs/0010-gltf-textures.md)
- Renderer：[`crates/nx_bevy_render/src/lib.rs`](../../crates/nx_bevy_render/src/lib.rs)、
  [`README.md`](../../crates/nx_bevy_render/README.md)
- 生成器：[`tools/generate-twin-model.mjs`](../../tools/generate-twin-model.mjs)、
  [`assets/models/nx/twin_pump_station.glb`](../../assets/models/nx/twin_pump_station.glb)
- Demo：[`demos/scenes/digital-twin-showcase.json`](../../demos/scenes/digital-twin-showcase.json)、
  [`digital-twin-showcase.png`](../../demos/scenes/digital-twin-showcase.png)
- 截图：[digital-twin-showcase.png](screenshots/digital-twin-showcase.png)、
  [digital-twin-contact-sheet.png](screenshots/digital-twin-contact-sheet.png)、
  [digital-twin-studio.png](screenshots/digital-twin-studio.png)
- E2E：[`crates/nx_studio_server/scripts/browser-model-e2e.mjs`](../../crates/nx_studio_server/scripts/browser-model-e2e.mjs)
- 前序报告：[P2_2_MODEL_ASSETS_REPORT.md](P2_2_MODEL_ASSETS_REPORT.md)
