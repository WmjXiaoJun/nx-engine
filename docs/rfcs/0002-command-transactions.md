# RFC-0002: 场景数据、校验与事务化命令

- 状态：已接受，P0 已实现核心（`nx_scene`、`nx_commands`）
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
- 未知字段在解析期直接报错（防 typo 被静默忽略）；字段省略时使用默认值（scale=1、camera 默认参数、material 默认参数等）。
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

语义：

1. **CAS**：若提供 `expected_revision` 且不等于当前 revision → `C_REVISION`（path=`expected_revision`），不修改任何东西。
2. **事务**：所有 op 在场景副本上执行；任一 op 失败或最终校验失败 → 返回错误（带 `op_index`、`path`、`hint`、`details`），原场景、revision、undo 栈完全不变。
3. **提交**：成功后 `revision += 1`，version 规范为当前 schema 版本；`dry_run` 返回 `preview`（would-be 场景）与 `changed`，但不修改 store、不写 undo。
4. **undo/redo**：store 保留最近 128 个快照（可配置）；新提交清空 redo；`restore(snapshot)` 可恢复检查点并仍可撤销。
5. **set 路径**：点分隔，必须指向已存在字段（`C_PATH_NOT_FOUND`）；数组段用数字索引；禁止直接设置 `revision`/`version`（`C_FORBIDDEN_PATH`）；改后的值必须能重新通过 schema（否则 `C_DESERIALIZE`）。
6. **稳定错误码**：`C_REVISION`、`C_EXISTS`、`C_MISSING`、`C_ID`、`C_FORBIDDEN_PATH`、`C_PATH_NOT_FOUND`、`C_DESERIALIZE`、`C_VALIDATION`（`details` 内是 `SceneError[]`）、`C_NO_COMPONENT`、`C_NO_CHANGES`、`C_PARSE`、`C_NO_UNDO`、`C_NO_REDO`。

## 3. CLI（P0）

```text
nx validate <scene.json> [--json]
nx apply <scene.json> --batch <ops.json> [--dry-run] [--write] [--json]
nx diff <a.json> <b.json> [--json]
```

退出码：0 成功；2 用法/IO；3 校验/命令错误。

## 4. 后续（P1）

- 从 Rust 类型自动生成 JSON Schema（`$schema`）与紧凑 `spec`；`nx describe`/`nx schema`。
- 命令/组件语义元数据（描述、单位、范围、读写权限、AI hint、示例）注册表；工具 schema 与 GBNF 由它生成。
- MCP/BRP 工具面（4 个高杠杆工具：`eval/inspect/tx/render`）映射同一命令层。
- 文本编辑器式批量编辑（直接改文件）与命令批的等价合并、file diff 预览。
- 场景引用/预制体、材质与资产路径、资源校验、schema 版本迁移。
