# P0 已知问题 / 待修清单（由边界测试发现）

日期：2026-12-15；最近更新：2026-12-20（P2-2 属性动画、模型资产、glTF 贴图、scene-material 图片贴图、遥测材质绑定 RFC-0008..0012）。来源：`core-tests` teammate 新增的边界测试（见各 crate 的 `tests/edge_cases.rs`）。
状态：P0 已修 5 项；原 P1 高优第 1–8 项全部已修（第 1–4、8 项 `core-fixes`，第 5 项 lead task-6，原第 6、7 项 task-19）；剩余为原 P1 的后续/设计项与新发现的残余（见下）。

## 已修

### P2-2 遥测通道 + 材质绑定（2026-12-20，RFC-0012）

- 已实现：`Scene.telemetry`（`unit`、`samples` 1..=4096、`linear`/`step`）与 `Scene.bindings`
  （`channel`、`target` = `material.base_color|emissive|metallic|roughness`、`material`、`input`、`from`/`to`）；
  `E014` 校验及精确 path；`set` 整 map/已有条目子路径、`C_PATH_NOT_FOUND` 新增限制、diff `telemetry_changed`/
  `bindings_changed`；renderer 逐帧应用（static 不应用）；runtime 可用性含 telemetry；Studio Settings 只读计数；
  prompt/mock（smoke 332）；digital-twin 2 通道/3 绑定 + 20 帧重烘焙 + `browser-telemetry-e2e.mjs` 9/9；
  详见 [P2_2_TELEMETRY_REPORT.md](P2_2_TELEMETRY_REPORT.md)。
- 仍存在：仅烘焙式场景数据采样，无网络/轮询/推送/外部数据源、无历史回放 UI、无阈值/滞回/单位换算、
  仅 linear/step；仅绑定 scene material（glTF 内置材质不可），不能绑定 transform/light/text/visible；
  无专用 telemetry 编辑器（JSON/LLM set 编辑），无仪表盘/标签；仍不是 60 fps 实时循环。

### P2-2 scene-material 图片贴图（2026-12-20，RFC-0011）

- 已实现：`Material` 的 `base_color_texture` / `metallic_roughness_texture` / `normal_texture` / `occlusion_texture` /
  `emissive_texture`（`assets/` 相对路径、240B、png/jpg/jpeg、E013）；pattern+base_color_texture 冲突 E008；schema
  `OptionalScalar` set/null 与整材质/整 map；renderer preflight 与 `image` 解码、sRGB/linear、primitive 切线生成；
  Studio 材质编辑器 5 个贴图输入；prompt；mock 234→271；5 张外置 PNG + digital-twin demo 14 实体/7 材质 +
  新 `browser-material-texture-e2e.mjs` 23/23；详见 [P2_2_MATERIAL_TEXTURES_REPORT.md](P2_2_MATERIAL_TEXTURES_REPORT.md)。
- 仍存在：无 sampler 参数、KHR_texture_transform、UV2+、alphaMode/透明排序、浮点图像、mip 链、纹理压缩、
  资产 manifest/浏览/缩略图/上传/热重载、DDC；图片在每次渲染时完整解码；贴图只在材质面板以路径文本编辑；
  normal_texture 依赖切线（primitive 为 best-effort 生成，glTF 走导入/生成）；emissive_texture 需非零 emissive 才可见。

### P2-2 glTF 材质贴图（2026-12-19，RFC-0010）

- 已实现：glTF/GLB 图片解码（8/16-bit → RGBA8；浮点格式跳过）与缓存；`StandardMaterial` 的 baseColor /
  metallicRoughness / normal / occlusion / emissive 贴图、sRGB vs linear、UV0/UV1、TANGENT 导入及
  缺切线时 `generate_tangents()`；generated twin GLB 内嵌 128×128 遥测屏幕 PNG（baseColor+emissive）；
  真实 GPU 贴图截图/前后对比与 CPU 槽位测试；详见 [P2_2_TEXTURES_REPORT.md](P2_2_TEXTURES_REPORT.md)、
  [RFC-0010](../rfcs/0010-gltf-textures.md)。
- 仍存在（本增量）：glTF sampler 参数、KHR_texture_transform、UV2+、浮点图像、alphaMode/alphaCutoff、
  资产面板、DDC/压缩/mip/热重载仍未做；独立 scene-material 图片字段已由 RFC-0011 跟进。

### P2-2 模型资产（2026-12-19，RFC-0009）

- 已实现：`Entity.model`（glTF 2.0 `.gltf`/`.glb`，`assets/` 相对路径、`E013` 语法校验、可选 scene
  material 覆盖、`cast_shadow` 默认 true）、schema-aware `set`（整体/null/子路径/默认物化/回滚归因）、
  渲染器预检 + 节点层级压平 + PBR 因子/unlit/double-sided、Studio MODEL 编辑器、LLM prompt、Node mock
  E013/E004 校验、`digital-twin-showcase`（26 nodes / 22 primitives）与生成器/截图/浏览器 E2E。
  新增 8 个 nx_scene、8 个 nx_commands、3 个 server prompt、2 个 renderer CPU、1 个 renderer GPU ignored
  test、35 条 mock 断言、18 条模型浏览器 E2E；详见
  [P2_2_MODEL_ASSETS_REPORT.md](P2_2_MODEL_ASSETS_REPORT.md)。
- 仍存在（第一增量当时；贴图已由 RFC-0010 跟进）：glTF 贴图最初忽略；仅 Triangles；
  无 skins/morph targets/glTF animation、Draco/KTX2/meshopt、asset manifest/DDC/热重载/资产浏览器；
  `cast_shadow` 字段被接受但未强制生效；文件存在只在 renderer preflight（`nx_scene::validate` 只查
  path 语法，`nx_cli validate` 不检查文件存在）；模型整体不可拆成实体；路径相对 process cwd
  （测试中靠 workspace-root fallback）。没有地理坐标/遥测绑定/标注/实时 60fps（见 DIGITAL_TWIN.md）。

### P2-2 属性动画（2026-12-19，RFC-0008）

- 已实现：`Scene.animations` / `Entity.animator` 的严格 JSON 解析 + `E012` 校验；transform 三通道
  （translation / rotation_euler_deg / scale）关键帧、linear/step/smooth、loop/speed 求值；
  schema-aware `set`（整体 animations、已有 clip 子路径、animator 整体/null/子路径）；`animations_changed`
  diff；Studio ANIMATION 编辑器 + runtime bar scrub；Node mock 同步校验/set；LLM prompt；demo 与
  docs。新增 9 个 nx_scene 动画测试、13 个 nx_commands 动画 set 测试、5 个 nx_studio_server 动画
  相关测试、27 条 mock 断言、13 条动画浏览器 E2E；详见
  [P2_2_ANIMATION_REPORT.md](P2_2_ANIMATION_REPORT.md)。
- 仍存在（设计范围内的限制，不是回归）：仅 transform 三通道 / absolute 值 / 每实体一个 clip；
  Euler 分量插值；无混合、状态机、骨骼/蒙皮、IK、Sequencer、曲线编辑器；`set animations.<new>`
  仍不创建条目（整体替换 map）；无 typed `set_animator`；仍是烘焙帧预览（24 帧约 6 s，持状态锁），
  非实时 60fps；Node mock 无渲染器，不能真正出帧。现存的 `add_material`/per-error op 归因/
  `CommandBatch` 严格化/`nx_llm_api` 严格化等 P1 后续项仍未完成（见下）。

### P0（2026-12-15）

| 问题 | 修复 | 测试更新 |
|---|---|---|
| `CommandError::from_scene_errors` 把缺失 path/hint 变成 `Some("")` | 保留 `None` | 相关 edge tests 断言改为 `None`，Display 不再输出空 ` at ` / `hint: ` |
| `SceneStore::from_json_str("{not json")` 报 `C_VALIDATION` 而非 `C_PARSE` | 单个 `E000` 场景解析错误映射为 `C_PARSE` | edge test 更新 |
| `Pricing::default().currency == ""`，与 `{}` 反序列化不一致 | 手写 `Default`，默认 `"USD"` | edge test 更新 |
| `collect_chat` 中 `ToolCallDone` 之后同 index 的 delta/Done 会改写已完成调用 | 记录 finalized 集合，忽略后续事件 | edge test 更新 |
| `assistant_message_from` 文档声称保留 reasoning 但实际不保留 | 修正文档：reasoning 故意不进入历史（DeepSeek 等不接受回传 `reasoning_content`） | — |

### P1（`core-fixes`：`nx_scene`/`nx_commands`；`nx_llm_api` 项由 lead task-6 完成）

| 问题 | 修复 | 测试更新 |
|---|---|---|
| **`set` 写不了"schema 合法但序列化被省略"的字段**（`rotation_euler_deg`、`camera/light/mesh/aspect/range/active_camera/name`、清空后无法加回；错误误导） | 选 **方案 A：schema 感知 `set`**（`nx_commands` 的 `SchemaNode`/`field_spec` 按 `nx_scene` 的 serde 定义解析路径）。已存在字段替换；`null` 清除 `Option`/整个组件；缺省的可选/默认字段可创建（`name`/`description`、`camera`/`light`/`mesh`、`camera.aspect`、点光源 `range`、`settings.active_camera`、`transform.rotation_euler_deg`，写其元素路径时先物化默认 `[0,0,0]`）；子路径不能穿过缺失组件、`range` 仅 point light、新 map 条目 / typo 仍 `C_PATH_NOT_FOUND`，但 hint 明确可创建字段、先建组件、`spawn`/整体替换 `materials` 等做法；JSON 契约与既有 typed op 不变。理由：不改变序列化（避免文件膨胀/破坏既有 round-trip 断言）、无需新增命令/改 prompt，LLM 用统一 `set` 即可增删可选字段 | 重写 `set_creates_and_clears_optional_and_defaulted_fields`；`set_whole_collections_and_object_replacements` 增补 hint 断言；`set_number_key...`/`set_type_errors...` 等原行为保持不变；`nx_cli` 冒烟验证 `apply --write` 后可 `validate` |
| **校验失败没有 `op_index`，且按 BTreeMap 顺序取第一条** | 保持"仅校验最终状态/允许中间瞬态"不变。最终校验失败时按 **op 前缀重放**归因 surfaced（第一条）错误：从后往前找最近一次引入/重新引入该失败状态的 op（错误首次出现，或相关状态变化：字段值、被引用材质是否存在、`active_camera` 目标实体是否存在/变化）；本批之前已存在或无法安全归因 → `op_index = None`（不猜测）。`message`/`path`/`hint`/`details` 形状不变（`details` 仍是按场景序的全部 `SceneError`）。**语义**：`op_index` 对应被 surfaced 的错误，不保证是下标最小的出错 op | 更新约 20 处旧 `op_index == None` 断言为归因后的索引；`validation_error_attribution_follows_the_surfaced_scene_error`（原"first error not first offending op"）改写；新增 `validation_error_attribution_tracks_the_op_that_introduced_the_failure`（材质删除致悬空引用、重写非法值、瞬态修复、预存错误不归因） |
| **`restore` 采用快照 revision，会倒退/复用；`undo/redo` 也让 revision 回退，CAS 可能重放陈旧客户端** | `restore` 采纳内容但 revision = 当前 revision + 1（不倒退、不复用快照编号）；`undo`/`redo` 仍显式恢复历史快照（含其 revision，保持 `nx_demo` 的 undo 语义）。新增 store 本地单调 **`generation`**（不写入场景 JSON；每次提交性操作 `apply` 非 dry-run / `restore` / `undo` / `redo` 严格 +1，永不回退）：`SceneStore::generation()`、`ApplyOutcome.generation`（含 would-be dry-run 值）、`CommandBatch.expected_generation`（严格 CAS，`C_GENERATION`，检查在 revision 之后）。仅用 `expected_revision` 的旧客户端行为不变（undo 后旧 revision 仍可能放行，已文档化）；需要跨历史导航严格 CAS 时用 `expected_generation` | 重写 `restore_advances_revision_and_generation_guards_history_navigation`（原 `restore_can_move_revision_backwards...`）、`restore_undo_redo_combinations`、`undo_limit_one_and_zero_are_clamped_to_one`、`restore_snapshot_is_undoable`；`failed_restore...` 增加 generation 不变断言；新增 `expected_generation_is_a_strict_cas_guard`；`CommandBatch` 往返测试覆盖 `expected_generation`（缺省仍省略） |
| **revision 到 `u64::MAX` 饱和后 CAS 永久放行** | `apply`/`restore` 用 `checked_add`；溢出返回新错误码 **`C_REVISION_OVERFLOW`**（path=`revision`/`generation`，含 `dry_run`、空批；不提交、不改任何状态）。CAS 仍先于溢出检查（陈旧 `expected_revision` 仍报 `C_REVISION`）。`u64::MAX - 1` 可提交/restore 一次到 `u64::MAX`；`undo`/`redo` 恢复历史快照不 +1 revision，仍可用（generation 继续前进） | 重写 `revision_u64_max_checked_add_reports_overflow`（原 `revision_u64_max_saturates_and_disables_cas`） |
| **`SceneStore::new` 不校验；`apply` 静默把 `version` 改写为 1；空批/无变化批语义** | 新增 **`SceneStore::try_new`**（校验后构造，失败 `C_VALIDATION`）；`new` 文档化为受信不校验构造器；`apply` **不再改写 `version`**（非法 version 在最终校验报 `E001`，不再静默"修复"；`from_json_str`/`try_new` 保证合法输入）。**决定并文档化**：空批/无变化批仍是一次提交（`revision+1`、`generation+1`、占 1 个 undo 槽、清空 redo；`changed` 只反映 revision 变化）；`revision` 是提交序号而非内容哈希；预检用 `dry_run` | `new_store_is_unchecked_but_try_new_validates_and_apply_does_not_repair`（原 `new_store_does_not_validate_but_apply_does`）；empty/noop batch 测试增加 generation 断言；`dry_run_and_revision_mismatch` 更新 dry-run generation 断言 |
| **`nx_llm_api` 配置类型不拒绝未知字段**（task-6） | `nx_llm_api` 多个配置/契约结构加 `#[serde(deny_unknown_fields)]`（15 处），与场景/命令策略一致 | `nx_llm_api/tests/edge_cases.rs::unknown_fields_are_rejected` |
| **JSON 数组可位置式填充 struct**（原 P1 #6） | **严格场景 JSON**（`nx_scene/src/strict.rs` + 自定义 `Scene::deserialize`）。`Raw` AST 保留重复 key；`check_scene` 拒绝：① 任何对象的重复 key；② 对象/struct/map 位置出现 JSON 数组。`Scene::from_json_str`：严格 AST 检查 → 报 `E000`（path=`$`/`settings`/`entities.hero`/`materials.steel.pattern` 等）→ 再对剩余错误（未知字段、值类型、枚举变体、缺失必需字段）从原文 typed decode，保留 `line X, column Y`。`serde_json::from_str::<Scene>`/`from_value::<Scene>` 走同一自定义 `Deserialize`；`set` 整体替换（`serde_json::from_value::<Scene>`）同样严格 → `C_DESERIALIZE`（path=命令路径，message 含 `found an array ... at \`settings\``）。`SceneStore::from_json_str` → 单 E000 映射 `C_PARSE`（保留严格 path）。真实数组字段（translation/rotation/scale、clear_color、tags、color_a/b、spin、orbit.center 等）不受影响。**理由**：object-only 最安全；`Raw` 先于 typed decode 才能同时拿到重复 key 精确 path 与既有 line/column 语义；自定义 `Scene` Deserialize 防止直接 serde 入口绕过 | 更新 `nx_scene`：`empty_scene_and_malformed_documents`（原 `[]`→default 断言改为 E000 路径 `$`）、`duplicate_json_keys_last_wins` → `duplicate_json_keys_are_rejected`；新增 `array_positional_struct_filling_is_rejected`、`strict_json_applies_to_direct_serde_entry_points_too`。`nx_commands`：`struct_fields_accept_positional_json_arrays` → `struct_fields_reject_positional_json_arrays`（16 个结构/数组用例 + 真实数组仍可 set）；`visual_set.rs` 覆盖 `SceneStore::from_json_str` 的数组/重复 key 拒绝；`set entities []` 旧消息断言更新；`"cone"` 非法 primitive 断言改 `"pyramid"`（nx_scene 已由 lead 改） |
| **重复 map key（实体/材质 id）静默 last-wins**（原 P1 #7） | 同上的重复 key 检测：entities/materials map、所有 struct 字段、嵌套对象（pattern/runtime/motion 等）以及未知 extra 对象均拒绝；错误 `E000` 带重复处 JSON path（如 `entities.hero`、`materials.steel`、`settings.width`、`materials.m.pattern.kind`）；重复 key 检查先于 typed decode 与语义校验（`{"entities":{"bad.id":{},"bad.id":{}}}` → E000 `entities.bad.id`，不再 last-wins 后报 E002） | 同上（`duplicate_json_keys_are_rejected` 13 例 + `scene_store_from_json_str_rejects_positional_structs_and_duplicate_keys`） |

### P2 视觉扩展（task-19：材质 pattern/unlit + 新 primitive）与 P2-1 set 支持

| 问题 | 修复 | 测试更新 |
|---|---|---|
| **`materials.<id>.pattern` / `.unlit` 编辑（P2-2）** | `nx_commands` schema 新增 `Pattern` 节点与 `Material.pattern`/`.unlit` 字段：`materials.<id>.pattern` 整体对象或 `null`（缺失创建、清除后可重建；`{}` 因 `kind` 必填 → `C_DESERIALIZE`）；子路径 `pattern.kind`、`pattern.color_a`（整体/元素）、`pattern.color_b`（整体/元素）、`pattern.scale`；缺失 pattern 时子路径自动物化 `Pattern::default()`（checker、默认色、scale 8）。`materials.<id>.unlit` bool（false 时省略；缺失时可 set）；`set materials.<id>` 整体替换仍可用。`set_material` 新增可选 `pattern: Option<Pattern>`、`unlit: Option<bool>`（`pattern: null` 视为未提供，清空用 `set ...pattern = null`；no-change 消息含新字段）。无效 pattern 颜色/scale → 最终校验 **`E008` (MATERIAL)**，精确 path `materials.<id>.pattern.color_a[i]` / `color_b[i]` / `.scale`，回滚 + 前缀重放 op 归因；`unlit` 类型错误、未知 kind/字段、`pattern []` → `C_DESERIALIZE`（`set` 路径）/ `C_PARSE`（`set_material` 批解析）。 | 新增 `nx_commands/tests/visual_set.rs`（11 tests）：pattern 整体/子字段/元素/null/重建、unlit、`set_material` pattern/unlit、多 op 归因、E008 回滚、事务兼容；`command_roundtrip_with_all_variants` 覆盖 set_material pattern/unlit 往返与省略；`set_material_boundaries`/`typed_non_finite` 的 Material/SetMaterial 字面量补新字段；`nx_scene/tests/materials_visual.rs` 5 tests 通过；CLI 在 `demos/scenes/pattern-gallery.json` 冒烟通过 |
| **新 primitive `cylinder`/`cone`/`torus`/`capsule`** | serde 枚举自动支持：`set entities.<id>.mesh.primitive = "cone"` 等、`spawn` 带新 primitive 均可；未知 primitive（如 `"pyramid"`）→ `set` 为 `C_DESERIALIZE`、`spawn` 批解析为 `C_PARSE`；旧 `"cone"` 非法断言改为 `"pyramid"`。 | `visual_set.rs::new_primitives_work_through_set_and_spawn`；`nx_commands` 旧 `bad_types` 断言更新；nx_scene `materials_visual.rs::new_primitives_are_accepted_and_roundtrip` |
| **P2-1 runtime/motion set 支持（task-16，补记）** | `set runtime` / `runtime.fps` / `runtime.duration_s` / `runtime.loop`、`entities.<id>.motion` / `spin_deg_per_s`（数组及元素）/ `orbit` / `orbit.center`（数组及元素）/ `orbit.speed_deg_per_s`；缺失 runtime/motion/orbit 自动物化默认（`RuntimeSettings::default()`、`Motion::default()`、`Orbit::default()`）；`null` 清除并可重建；invalid runtime/motion → `E005` + 回滚 + op 归因。 | `nx_commands/tests/runtime_set.rs`（12 tests） |

> 验证记录（task-19）：`cargo test -q -p nx_scene -p nx_commands -p nx_cli -p nx_demo` 全绿：nx_scene 43（edge_cases 23 + materials_visual 4 + runtime 5 + scene_validation 11）、nx_commands 74（edge_cases 38 + runtime_set 12 + transactions 13 + visual_set 11）、nx_demo 21（17+4）、nx_cli 构建通过且无警告。额外回归：`nx_studio_server` `cargo check --tests` 通过、其 118 tests 全绿（未改该 crate；其 `prompt.rs` 已按 `SetMaterial { pattern, unlit }` 字段编写并映射 `materials.<id>.pattern`/`.unlit`，与本次实现一致）；CLI 在 `pattern-gallery.json` 上 `apply --write` + `validate` 通过，非法 pattern/`set settings []`/`validate []`/重复 key 的 CLI 冒烟符合预期。
>
> 文档：`docs/rfcs/0002-command-transactions.md` 更新了 CAS 顺序、归因、revision/generation、restore/undo/redo、空批、schema 感知 `set`、新错误码；严格 JSON 与 pattern/unlit 的说明写入 `nx_scene`/`nx_commands` 的 doc comment（本任务仅允许改 `docs/nx/KNOWN_ISSUES.md`，未改 RFC/其它 docs）。

## P1 高优先级（open）

1. **`set` 不创建新 map 条目 / 无显式材质创建 op**：`entities.<new>` 用 `spawn`；`materials.<new>` 当前只能整体替换 `materials` 对象（或引用已有材质）。是否新增 `add_material`/`spawn_material`（或允许 `set materials.<new>`）待定；若新增属于向后兼容的 op 扩展，需同步 prompt/工具 schema 与测试。
2. **逐条错误的 op 归因**：当前只有顶层 `op_index`（surfaced 错误）；`details` 仍为 `SceneError[]`。若需要每条错误各自的 `op_index`，需扩展 `details` 形状（向后兼容需新字段/版本化），并同步 `nx_studio_server::error` 的映射。
3. **`expected_generation` 上层（仅剩 `nx_demo`）**：**Studio 已接入**（`/api/apply` 接受 `expected_generation`、prompt 批含四字段、前端直接编辑带它；见 P2_REPORT/P2_1_REPORT）；`nx_demo` 的 prompt/tool schema 仍只把 `expected_revision` 作为可选参数（`nx_demo` 循环只用 revision；若要跨 undo/redo 严格 CAS 可加 `expected_generation`）。其它新工具/agent 也应带 generation。
4. **`CommandBatch` 自身的 JSON 仍未严格**：`CommandBatch::parse` 仍走 derive serde：batch/op 对象的重复 key 仍 last-wins；typed op 负载仍可被位置式填充（如 `{"op":"spawn","id":"x","entity":[]}` 会得到默认 Entity；`set_material` 的 `pattern: ["checker"]` 可位置填充）。场景 JSON（`Scene::from_json_str` / `Scene` 的 serde）与 `set` 整体替换已严格；若要全命令批 object-only + 唯一 key，需在 `nx_commands` 复用/扩展 Raw 校验并加 op 形状表，同时同步 `nx_studio_server::body` 的 op 预校验与 prompt。
5. **`nx_llm_api` 的数组位置填充 / 重复 key 未改**：`ChatRequest`/`Sampling`/`ModelCapabilities` 等配置/契约 struct 仍为 derive serde（如 `"sampling": []` 会位置填充为默认值）；按 task-19 范围未改 `nx_llm_api`。若要全仓 object-only，需在 `nx_llm_api` 加自定义 `Deserialize`/严格 DTO（报告 Lead）。

## P2 中低优先级（open / 观察）

- `collect_chat` 空流返回 `Ok(default)` 且无 finish_reason，无法区分"provider 没发东西"与"截断"；考虑要求 Finish 或返回 `StreamInterrupted`（需确认）。
- `clear_color` 与 light color 只有有限且非负校验（无上限；HDR 是否有意？）；`f32` JSON 溢出（`1e39`）解析成 inf 后按校验错误处理而非解析错误（现由 op 归因指向写入 op）。
- `LlmError` Display 用 Debug 变体名而非 snake_case；status 不做范围校验；`strict: None` 序列化成 `"strict":null`；`ToolSpec.parameters` 不校验为 schema 对象；`Message` 无 role/content 交叉校验。
- `SceneStore::from_scene_errors(&[])` 返回 `C_VALIDATION` + `details: []`（空 details vs None）— 低。
- 校验失败归因的实现代价：仅在校验失败时对每个 op 前缀重放并校验（最坏约 O(ops × 场景校验) 额外开销，并克隆场景）；大场景 + 超长失败批次下可能明显。若成为瓶颈可改为按变更路径/引用关系归因（需保持现有测试语义）。
- 严格解析代价：`Scene::from_json_str` 先构建 `Raw` AST 查重/查数组，再做一次原文 typed decode；`from_value::<Scene>` 为 Value→Raw→Value→Mirror。大场景约为 2 倍解析成本；`Raw` 保留重复 key 以定位 path。若成为瓶颈可改为流式 visitor。
- `set_material` 的 `pattern: null` 因 `Option<Pattern>` 被当作"未提供"（清空用 `set materials.<id>.pattern = null`）；如需 typed op 也能清空可改为显式双 Option/`clear_pattern` 字段。
- `generation` 溢出路径（`C_REVISION_OVERFLOW` for `generation`）防御性实现但不可从公开 API 构造出 `u64::MAX` generation（从 0 开始），未做专门的溢出测试；revision 溢出路径已完整测试。
- 超大规模/恶意输入未测（fuzz、超深路径、大 JSON、并发多写者）；重复 key 检测为线性遍历，但 `Raw` 会把整份文档保留在内存中一次；超深嵌套仍可能触发 serde_json 自身的递归深度限制（既有行为）。

> 备注：`nx_bevy_render` 的无头渲染依赖 Bevy `SubApps`/`Screenshot` 的具体行为；升级 Bevy 版本时必须回归。`nx_llm_compute` 目前只是 f32 GEMV spike（分块 + 异步回读）；生产 LLM 运行时需量化内核、KV cache、调度、wasm 读回（queueMicrotask/Promise），不要直接在该 spike 上堆功能。
