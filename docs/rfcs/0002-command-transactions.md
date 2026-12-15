# RFC-0002: 场景数据、校验与事务化命令

- 状态：已接受；P0 核心 + P1 高优修复已实现（`nx_scene`、`nx_commands`）
- 日期：2026-12-15

## 1. 场景模型（`nx_scene`）

场景是一个确定性序列化的 JSON 文档（`BTreeMap` 保证实体/材质顺序）：

```json
{
  "version": 1,
  "revision": 7,
  "settings": { "width": 1280, "height": 720, "clear_color": [0.04, 0.05, 0.08], "active_camera": "camera" },
  "materials": { "steel": { "base_color": [0.65, 0.7, 0.75, 1.0], "metallic": 0.9, "roughness": 0.25, "emissive": [0, 0, 0] } },
  "entities": {
    "hero_cube": {
      "name": "Hero Cube",
      "description": "red metal cube; the main subject",
      "tags": ["hero", "editable"],
      "transform": { "translation": [0, 0.75, 0], "rotation_euler_deg": [0, 25, 0], "scale": [1.2, 1.2, 1.2] },
      "mesh": { "primitive": "cube", "material": "red_metal", "cast_shadow": true }
    },
    "sun": { "light": { "type": "directional", "color": [1, 0.93, 0.84], "intensity": 10000.0 } },
    "camera": { "camera": { "fov_deg": 50.0, "near": 0.1, "far": 200.0, "active": true } }
  }
}
```

约定：

- ID：`[A-Za-z_][A-Za-z0-9_-]{0,63}`（禁止 `.`，使命令路径无歧义）。实体位于 `entities.<id>`，材质位于 `materials.<id>`。
- 未知字段在解析期直接报错（防 typo 被静默忽略）；字段省略时使用默认值（scale=1、camera 默认参数、material 默认参数等）。`skip_serializing_if`/`Option` 字段在序列化时省略，但 `set` 按 schema 解析路径，因此仍可寻址/创建（见 §2.6）。
- `revision` 是写入场景文档的提交序号；`generation` 是 `SceneStore` 本地的单调计数器，不写入场景 JSON（见 §2.5）。
- 旋转：欧拉角度（度），Y-X-Z 顺序；渲染器按该约定转换为四元数。
- 语义元数据：`name`、`description`、`tags` 供 LLM/Editor 语义快照使用。
- 校验（稳定错误码，带 JSON 路径与修复提示）：
  - `E000` JSON/schema 解析（含 line/column）；`E001` schema 版本；`E002` ID；`E003` 实体字段；`E004` 材质引用不存在；`E005` 数值（NaN/Inf/零缩放等）；`E006` 相机；`E007` 设置/分辨率；`E008` 材质数值范围；`E009` 灯光。
  - 范围：分辨率 1..=8192；fov ∈ (0,180)；near>0；far>near；intensity ≥ 0；颜色 ≥ 0；base_color ∈ [0,1]；metallic ∈ [0,1]；roughness ∈ (0,1]；scale 分量非零有限。
  - `settings.active_camera` 必须指向带 camera 组件的实体；缺省时取 id 序第一个 `camera.active == true` 的实体。
- `Scene::diff` 给出语义变化摘要（added/removed/changed 的实体与材质、settings/version 变化、revision 前后值），用于工具反馈与审核。

## 2. 命令批（`nx_commands`）

```json
{
  "expected_revision": 7,
  "dry_run": false,
  "ops": [
    { "op": "spawn", "id": "floor", "entity": { "mesh": { "primitive": "plane", "material": "steel" } } },
    { "op": "delete", "id": "old_prop" },
    { "op": "set_transform", "id": "hero", "translation": [1.0, 0.5, 0.0] },
    { "op": "set_light", "id": "sun", "color": [1.0, 0.5, 0.2], "intensity": 4.0 },
    { "op": "set_material", "material": "steel", "base_color": [0.9, 0.1, 0.1, 1.0] },
    { "op": "rename", "id": "hero", "name": "Hero" },
    { "op": "set", "path": "entities.hero.transform.translation.1", "value": 2.5 }
  ]
}
```

语义（检查顺序固定为：`expected_revision` → `expected_generation` → revision/generation 溢出 → ops → 最终状态校验）：

1. **CAS**：若提供 `expected_revision` 且不等于当前 revision → `C_REVISION`（path=`expected_revision`），不修改任何东西。若提供 `expected_generation` 且不等于 store 当前 generation → `C_GENERATION`（path=`expected_generation`），不修改任何东西。generation 是严格 CAS：即使 `undo`/`redo`/`restore` 让某个 revision 数字重新合法，旧 generation 仍会被拒绝。
2. **事务**：所有 op 在场景副本上执行；任一 op 失败或最终校验失败 → 返回错误（带 `op_index`、`path`、`hint`、`details`），原场景、revision、generation、undo/redo 栈完全不变。
3. **仅最终状态校验 + op 归因**：只校验批次执行后的最终状态，允许中间瞬态非法（例如同一批里先删相机再清 `settings.active_camera`，或先 spawn 再删除）。若最终校验失败：
   - `message`/`path`/`hint` 仍取自确定性场景顺序（实体/材质 `BTreeMap` 顺序）的第一条 `SceneError`，`details` 保留全部 `SceneError`（保持既有形状）；
   - `op_index` 通过**前缀重放归因**得到：对每条最终错误，从后往前找最近一次"引入/重新引入该失败状态"的 op——判断依据是该错误在前缀中首次出现，或其相关状态发生变化（错误路径的值变化、被引用材质是否存在变化、`settings.active_camera` 指向的实体是否存在/变化等）。若失败状态在本批之前已存在（例如 `SceneStore::new` 传入非法场景且 op 未触碰它），或无法安全归因，则 `op_index = None`，不猜测；
   - 因此顶层 `op_index` 指向**被 surfaced 的那条错误**的 op，不保证是下标最小的出错 op；`details` 里其余错误可能来自别的 op，调用方可按序修复。中间瞬态仍然不会被拒绝。
4. **提交**：成功后 `revision += 1`、`generation += 1`；`version` **不改写**（作为最终状态的一部分参与校验；store 应由合法场景构造：`from_json_str` / `try_new`。`SceneStore::new` 是不校验的受信构造器：非法场景在 `apply` 最终校验（或 `restore` 的快照校验）时报 `C_VALIDATION`，不会"静默修复"；`apply` 因当前场景非法而失败后可用 `restore(合法快照)` 替换）。`dry_run` 返回 `preview`（would-be 场景）、would-be `revision`/`generation` 与 `changed`，但不修改 store、不写 undo、不推进 generation。
   - **空批 / 无变化批**：一次成功的 `apply` 就是一次提交，即使 `ops` 为空或内容未变：`revision += 1`、`generation += 1`、占一个 undo 槽并清空 redo；`changed` 只反映 revision 前后值（语义变化列表为空）。`revision` 是提交序号（commit sequence），不是内容哈希；预检用 `dry_run`。
5. **undo/redo/restore 与 revision/generation**：
   - `undo`/`redo` 是显式历史导航：恢复目标快照记录的**完整状态（含其 revision）**，因此 revision 数字可随 undo/redo 回退/复用；`undo`/`redo` 各自使 `generation += 1`。
   - `restore(snapshot)` 采纳快照内容但**不采纳其 revision**：恢复后的 revision = 当前 revision + 1（当前已达 `u64::MAX` 时 `C_REVISION_OVERFLOW`），因此 restore 不会让 revision 倒退或复用快照编号；`generation += 1`，清空 redo，记录被替换状态到 undo；失败（校验或溢出）不改任何状态（包括 redo 与 generation）。
   - `generation` 是 store 本地单调计数器（不写入场景 JSON；重新加载后从 0 开始），每次提交性操作（非 dry-run 的 `apply`、`restore`、`undo`、`redo`）严格 +1，永不回退/复用。仅用 `expected_revision` 的客户端在 undo 使旧 revision 再次成为当前值时仍可能被放行（文档化局限）；需要跨历史导航的严格 CAS 时使用 `expected_generation`。
   - 可达性：revision 或 generation 已达 `u64::MAX` 时，`apply`/`restore` 返回 `C_REVISION_OVERFLOW`（path=`revision` 或 `generation`，`dry_run` 与空批同样报错），不会饱和后让 CAS 永久放行；`undo`/`redo` 恢复历史快照不需要 +1 revision，仍可工作（generation 仍前进）。
6. **set 路径（schema 感知）**：点分隔；数组段用数字索引；禁止直接设置 `revision`/`version`（`C_FORBIDDEN_PATH`）。路径按场景 schema 解析（与 `nx_scene` 的 serde 定义保持一致）：
   - 已存在字段可替换；`null` 可清除 `Option<T>` 字段（含整个 `camera`/`light`/`mesh` 组件），之后仍可重新创建；
   - 被 `skip_serializing_if`/`Option`/默认值省略的字段可被 `set` 创建：`entities.<id>.name`、`description`、`camera`、`light`、`mesh`、`camera.aspect`、点光源 `range`、`settings.active_camera`、`transform.rotation_euler_deg`（写入其元素路径如 `...rotation_euler_deg.0` 时先物化默认 `[0,0,0]` 再写入）；
   - 子路径不能穿过缺失的可选组件（如 hero 无相机时 `entities.hero.camera.fov_deg` → `C_PATH_NOT_FOUND`，hint 提示先整体设置 `entities.hero.camera`）；`range` 仅存在于 point light（directional 上是未知字段，hint 提示切换变体）；
   - `set` 不创建新 map 条目：`entities.<new>`、`materials.<new>` → `C_PATH_NOT_FOUND`（实体用 `spawn`；材质通过整体替换 `materials` 对象或既有材质）；未知字段/typo 仍 `C_PATH_NOT_FOUND` 并在 hint 列出可用字段与 typed op；
   - 改后的场景必须能重新通过 serde 反序列化（否则 `C_DESERIALIZE`，path=命令路径）与场景校验（否则 `C_VALIDATION` + 归因）；
   - `set` 的优先方案是 schema 感知（而非改变序列化总是输出默认值，或新增 `set_component`/`clear` 命令）：JSON 契约保持精简，所有既有 `set` 用户/测试兼容，LLM 可直接用统一路径创建/清除可选字段；typed op（`set_transform`/`set_light`/`set_material`/`rename`）保持不变。
7. **稳定错误码**：`C_REVISION`、`C_GENERATION`、`C_REVISION_OVERFLOW`、`C_EXISTS`、`C_MISSING`、`C_ID`、`C_FORBIDDEN_PATH`、`C_PATH_NOT_FOUND`、`C_DESERIALIZE`、`C_VALIDATION`（`details` 内是 `SceneError[]`）、`C_NO_COMPONENT`、`C_NO_CHANGES`、`C_PARSE`、`C_NO_UNDO`、`C_NO_REDO`。

## 3. CLI（P0）

```text
nx validate <scene.json> [--json]
nx apply <scene.json> --batch <ops.json> [--dry-run] [--write] [--json]
nx diff <a.json> <b.json> [--json]
```

退出码：0 成功；2 用法/IO；3 校验/命令错误。`--json` 的 `apply` outcome 含 `revision`、`generation`、`applied_ops`、`changed`（以及 dry-run 的 `preview`）。

## 4. 后续（P1）

- 从 Rust 类型自动生成 JSON Schema（`$schema`）与紧凑 `spec`；`nx describe`/`nx schema`。
- 命令/组件语义元数据（描述、单位、范围、读写权限、AI hint、示例）注册表；工具 schema 与 GBNF 由它生成。
- MCP/BRP 工具面（4 个高杠杆工具：`eval/inspect/tx/render`）映射同一命令层。
- 文本编辑器式批量编辑（直接改文件）与命令批的等价合并、file diff 预览。
- 场景引用/预制体、材质与资产路径、资源校验、schema 版本迁移。
- 可选增强：逐条错误的 op 归因（`details` 中每个 `SceneError` 附 `op_index`，需扩展 `details` 形状）；显式材质创建 op（当前只能整体替换 `materials` 或用 `spawn` 引用既有材质）；严格反序列化（拒绝 JSON 数组按位置填充 struct、拒绝重复 map key；见 KNOWN_ISSUES 剩余 P1 项）。
