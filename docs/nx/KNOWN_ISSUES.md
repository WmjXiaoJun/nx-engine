# P0 已知问题 / 待修清单（由边界测试发现）

日期：2026-12-15。来源：`core-tests`  teammate 新增的 84 个边界测试（见三个 crate 的 `tests/edge_cases.rs`）。
状态：**P0 只修了下面"已修"的 5 项**；其余进入 P1 backlog，按优先级处理。

## 已修（本日）

| 问题 | 修复 | 测试更新 |
|---|---|---|
| `CommandError::from_scene_errors` 把缺失 path/hint 变成 `Some("")` | 保留 `None` | 相关 edge tests 断言改为 `None`，Display 不再输出空 ` at ` / `hint: ` |
| `SceneStore::from_json_str("{not json")` 报 `C_VALIDATION` 而非 `C_PARSE` | 单个 `E000` 场景解析错误映射为 `C_PARSE` | edge test 更新 |
| `Pricing::default().currency == ""`，与 `{}` 反序列化不一致 | 手写 `Default`，默认 `"USD"` | edge test 更新 |
| `collect_chat` 中 `ToolCallDone` 之后同 index 的 delta/Done 会改写已完成调用 | 记录 finalized 集合，忽略后续事件 | edge test 更新 |
| `assistant_message_from` 文档声称保留 reasoning 但实际不保留 | 修正文档：reasoning 故意不进入历史（DeepSeek 等不接受回传 `reasoning_content`） | — |

## P1 高优先级（open）

1. **`set` 路径无法写入"schema 合法但当前序列化被省略"的字段**：`rotation_euler_deg`（默认全 0 被 skip）、`camera/light/mesh/aspect/range/active_camera/name` 等为 `None` 的 Option 字段、清空后无法再加回。LLM 工具用 `set` 会得到误导性 `C_PATH_NOT_FOUND`。建议：路径解析基于 schema/能创建可选字段（或加 `set_component`/`clear` 等语义命令），并在错误里提示可用的 typed op。当前 demo/prompt 需引导使用 `set_transform/set_light/set_material/rename`。
2. **校验失败没有 `op_index`，且按场景错误序（BTreeMap 顺序）取第一条**：多 op 批处理中无法定位出错 op。建议：对校验错误做 op 归因（不改变"仅最终状态校验"的语义），或在 `details` 里附 op 索引。
3. **`restore(snapshot)` 采用快照 revision，revision 会倒退/复用；`undo/redo` 也会使 revision 回退** → `expected_revision` CAS 在 restore/undo 后可能重新放行陈旧客户端。建议：restore 时 revision 必须前进（`current + 1`）；若要严格 CAS，引入单调 `generation` 与 `revision` 分离。需要同步修改 edge tests 与文档。
4. **revision 到 `u64::MAX` 饱和后 CAS 永久放行**：`checked_add` 失败时报错（新错误码）而不是 saturating_add。
5. **`nx_llm_api` 配置类型不拒绝未知字段**：`ChatRequest`/`Sampling`/`ModelCapabilities` 等拼错的字段被静默忽略，与场景/命令的 `deny_unknown_fields` 策略相反。建议配置型 struct 加 `deny_unknown_fields` + 测试更新。
6. **JSON 数组可位置式填充 struct**（serde 宽松）：`set settings []` 会把 settings 重置为 default，`"entities": {"hero": []}` 等；`Scene::from_json_str("[]")` 返回默认场景。建议接受/拒绝要明确，最好 object-only（自定义 deserialize 或 DTO）。
7. **重复 map key（实体/材质 id）静默 last-wins**（重复 struct 字段会报错）；手工/生成场景时可能静默丢内容。建议用自定义 map 反序列化拒绝重复 key。
8. **`SceneStore::new` 不校验，`apply` 静默把 `version` 改写为 1**；构造入口与事务语义不一致。建议 `try_new()` 或文档化 + 不静默改 version。

## P2 中低优先级（open / 观察）

- `collect_chat` 空流返回 `Ok(default)` 且无 finish_reason，无法区分"provider 没发东西"与"截断"；考虑要求 Finish 或返回 `StreamInterrupted`（需确认）。
- 空 batch / 无变化 batch 仍 +1 revision 并占 undo 槽；是否允许空批待定。
- `clear_color` 与 light color 只有有限且非负校验（无上限；HDR 是否有意？）；`f32` JSON 溢出（`1e39`）解析成 inf 后按校验错误处理而非解析错误。
- `LlmError` Display 用 Debug 变体名而非 snake_case；status 不做范围校验；`strict: None` 序列化成 `"strict":null`；`ToolSpec.parameters` 不校验为 schema 对象；`Message` 无 role/content 交叉校验。
- `SceneStore::from_scene_errors(&[])` 返回 `C_VALIDATION` + `details: []`（空 details vs None）— 低。
- 超大规模/恶意输入未测（fuzz、超深路径、大 JSON、并发多写者）。

> 备注：`nx_bevy_render` 的无头渲染依赖 Bevy `SubApps`/`Screenshot` 的具体行为；升级 Bevy 版本时必须回归。`nx_llm_compute` 目前只是 f32 GEMV spike（分块 + 异步回读）；生产 LLM 运行时需量化内核、KV cache、调度、wasm 读回（queueMicrotask/Promise），不要直接在该 spike 上堆功能。
