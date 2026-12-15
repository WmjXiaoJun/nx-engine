# P0 已知问题 / 待修清单（由边界测试发现）

日期：2026-12-15。来源：`core-tests` teammate 新增的边界测试（见三个 crate 的 `tests/edge_cases.rs`）。
状态：P0 已修 5 项；原 P1 高优中与 `nx_scene`/`nx_commands` 相关的第 1–4、8 项已修（`core-fixes`），`nx_llm_api` 严格性（原第 5 项）已由 lead task-6 修复；剩余 P1（原第 6、7 项及新增后续项）与 P2 见下。

## 已修（本日）

### P0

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

> 文档同步：`docs/rfcs/0002-command-transactions.md` §2 已更新（CAS 顺序、归因语义、revision/generation、restore/undo/redo、空批、schema 感知 `set`、新错误码；§4 记录可选增强）。`nx_demo`/`nx_cli` 源码未改；`nx_demo` 17+4、`nx_cli` 构建与冒烟通过；`nx_studio_server` 使用 `CommandBatch::parse` 与 `ApplyOutcome { .. }`（新增字段兼容，其 `error.rs` 已把 `C_GENERATION`/`C_REVISION_OVERFLOW` 视为 CAS/历史冲突 422）。

## P1 高优先级（open）

1. **JSON 数组可位置式填充 struct**（serde 宽松）：`set settings []` 会把 settings 重置为 default，`"entities": {"hero": []}`、`Scene::from_json_str("[]")` 返回默认场景等。建议接受/拒绝要明确，最好 object-only（自定义 deserialize 或 DTO）；需评估对现有场景文件/`set` 整体替换语义的兼容影响。
2. **重复 map key（实体/材质 id）静默 last-wins**（重复 struct 字段会报错）；手工/生成场景时可能静默丢内容。建议用自定义 map 反序列化拒绝重复 key。
3. **`set` 不创建新 map 条目 / 无显式材质创建 op**：`entities.<new>` 用 `spawn`；`materials.<new>` 当前只能整体替换 `materials` 对象（或引用已有材质）。是否新增 `add_material`/`spawn_material`（或允许 `set materials.<new>`）待定；若新增属于向后兼容的 op 扩展，需同步 prompt/工具 schema 与测试。
4. **逐条错误的 op 归因**：当前只有顶层 `op_index`（surfaced 错误）；`details` 仍为 `SceneError[]`。若需要每条错误各自的 `op_index`，需扩展 `details` 形状（向后兼容需新字段/版本化），并同步 `nx_studio_server::error` 的映射。
5. **`expected_generation` 尚未接入上层工具契约**：`nx_demo`/`nx_studio_server` 目前只用 `expected_revision`；`nx_studio_server` 的 `/api/apply` body 白名单也只接受 `expected_revision`/`dry_run`/`ops`。若 Studio/agent 需要跨 undo/redo 的严格 CAS，需在 prompt、工具 schema 与 HTTP body 中加入 `expected_generation`（新增可选字段，向后兼容）。

## P2 中低优先级（open / 观察）

- `collect_chat` 空流返回 `Ok(default)` 且无 finish_reason，无法区分"provider 没发东西"与"截断"；考虑要求 Finish 或返回 `StreamInterrupted`（需确认）。
- `clear_color` 与 light color 只有有限且非负校验（无上限；HDR 是否有意？）；`f32` JSON 溢出（`1e39`）解析成 inf 后按校验错误处理而非解析错误（现由 op 归因指向写入 op）。
- `LlmError` Display 用 Debug 变体名而非 snake_case；status 不做范围校验；`strict: None` 序列化成 `"strict":null`；`ToolSpec.parameters` 不校验为 schema 对象；`Message` 无 role/content 交叉校验。
- `SceneStore::from_scene_errors(&[])` 返回 `C_VALIDATION` + `details: []`（空 details vs None）— 低。
- 校验失败归因的实现代价：仅在校验失败时对每个 op 前缀重放并校验（最坏约 O(ops × 场景校验) 额外开销，并克隆场景）；大场景 + 超长失败批次下可能明显。若成为瓶颈可改为按变更路径/引用关系归因（需保持现有测试语义）。
- `generation` 溢出路径（`C_REVISION_OVERFLOW` for `generation`）防御性实现但不可从公开 API 构造出 `u64::MAX` generation（从 0 开始），未做专门的溢出测试；revision 溢出路径已完整测试。
- 超大规模/恶意输入未测（fuzz、超深路径、大 JSON、并发多写者）。

> 备注：`nx_bevy_render` 的无头渲染依赖 Bevy `SubApps`/`Screenshot` 的具体行为；升级 Bevy 版本时必须回归。`nx_llm_compute` 目前只是 f32 GEMV spike（分块 + 异步回读）；生产 LLM 运行时需量化内核、KV cache、调度、wasm 读回（queueMicrotask/Promise），不要直接在该 spike 上堆功能。
