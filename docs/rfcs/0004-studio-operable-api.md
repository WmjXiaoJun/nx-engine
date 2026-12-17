# RFC-0004: Studio v2 可操作 API 契约

- 状态：**已冻结（Accepted）**。实现：`engine/crates/nx_studio_server`（task-8）与 `engine/apps/studio`（task-9）并行落地；本 RFC 是二者与后续客户端（CLI/Agent/测试）的唯一契约。日期：2026-12-17。
- 依据：`DESIGN_V4.md` §6、task-8 / task-9 的写入契约、`nx_commands::SceneStore` 语义（RFC-0002）。
- 范围：本机 Studio（`nx-studio-server`，默认 `http://127.0.0.1:4180`）的 HTTP API **v2**。**不含** Gateway/公网/多用户 API，也**不含**运行时控制（P2-1 的 `/api/run` 等届时另立 RFC/增补）。
- 兼容：保留 v1 的全部端点与响应字段；新增字段只增不改；`GET /api/state` → `server.api_version` 升为 `2`，`server.contract` 仍保留 `studio-v0` 以兼容旧客户端；`/api/apply` 新增可选 `expected_generation`（缺省行为与 v1 相同）。
- 一句话：**所有改动都经 `ops` + `expected_revision` + `expected_generation` 的同一事务；所有失败不改状态；所有效果有图可看，所有历史可回退。**

## 1. 通用约定

| 项 | 约定 |
|---|---|
| 地址 | `http://127.0.0.1:<port>`，默认 `4180`；只绑 loopback，不提供公网模式；无 CORS 头（同源）；无鉴权（单用户本地工具） |
| 方法 | 仅 `GET` / `POST`；其它方法 → `405 E_METHOD_NOT_ALLOWED`（带 `Allow` 头）；`OPTIONS` 不实现 |
| 编码 | 请求/响应 `application/json; charset=utf-8`；图片为 `image/png`；静态文件白名单 |
| 请求体 | 普通 JSON 对象；`Content-Length` 必需（不支持 chunked）；**≤ 64 KiB**；头 ≤ 16 KiB；未知字段一律拒绝（`400`） |
| 查询串 | 允许用于 cache-busting（`/api/state?t=...`），服务端忽略；路由按 path 匹配 |
| 大小上限 | `ops ≤ 256`、`text ≤ 2000` 字符（trim 后）、checkpoint `label ≤ 120`、`id ≤ 128`、undo 栈 128、checkpoint 64、审计日志 200 条 |
| CAS 字段 | `expected_revision: u64?`、`expected_generation: u64?`，缺失/`null` 表示不检查；给定则必须与当前值相等，否则 `409 C_REVISION` / `C_GENERATION`（先查 revision，再查 generation） |
| 修订 | `revision` = 场景文档里的提交序号；`generation` = store 本地单调计数器（不写入场景 JSON；任何提交性操作 +1，永不回退） |
| 失败语义 | 错误响应是唯一失败形状；**除"提交后产物写盘失败"外，失败不改 scene/revision/generation/history/checkpoints/log/图片**（详见 §5.5） |
| 幂等 | 非幂等：`apply/undo/redo/restore/model/checkpoint` 每次调用都生效；客户端 409/网络错误后先 `GET /api/scene` 再决定，**不自动重放旧批** |

### 1.1 成功响应

`POST /api/apply`、`/api/undo`、`/api/redo`、`/api/restore`、`/api/checkpoint` 的统一形状：**顶层就是 `GET /api/state` 的 v2 形状**（`revision/generation/scene_summary/files/log/model/can_undo/can_redo/undo_depth/undo_limit/checkpoints/checkpoint_limit/usage/metrics/fixtures/server`），另加：

- `outcome`：本次操作的结果（apply/undo/redo/restore；checkpoint 无 `outcome`，有 `checkpoint`）；
- `state`：与顶层相同的 state 对象（v2 新增，便于只读 `state` 的客户端）；
- `POST /api/checkpoint` 另加 `checkpoint: {id,label,revision,generation}`。

`GET /api/state` 返回完整 state；`GET /api/scene` 只返回 scene 视图；`GET /api/models`、`GET /api/usage` 返回各自对象。

### 1.2 统一错误形状

```json
{
  "error": "generation mismatch: expected 5, current 7",
  "code": "C_GENERATION",
  "hint": "场景已被修改（可能是 undo/redo/restore/另一个标签页）；请 GET /api/scene 重新读取后再提交。",
  "path": "expected_generation",
  "op_index": 2,
  "details": [{ "code": "E004", "message": "material 'steel' does not exist", "path": "entities.hero.mesh.material", "hint": "..." }],
  "current_revision": 3,
  "current_generation": 7
}
```

- 必有：`error`（人读消息；前端直接显示）、`code`（稳定机器码）。
- 可选（出现才有）：`hint`、`path`、`op_index`、`details`、`current_revision`、`current_generation`、`checkpoint`、`model`、`status`、`reason`。
- `current_revision` / `current_generation`：`C_*` 命令错误、`E_MODEL_*`、`E_CHECKPOINT_NOT_FOUND`、`C_NO_UNDO`/`C_NO_REDO` 会带上，供客户端刷新。
- `E_MODEL_NOT_READY` 额外带 `model`、`status`、`reason`；`E_CHECKPOINT_NOT_FOUND` 额外带 `checkpoint`。

### 1.3 错误码 → HTTP 状态

| HTTP | code | 何时 |
|---|---|---|
| 400 | `E_BAD_JSON` | body 不是合法 JSON |
| 400 | `E_BAD_REQUEST` | 形状错误（prompt 未知/缺失字段、batch 与 ops 混用、checkpoint label 非法、restore/model 缺 id 等） |
| 400 | `E_DRY_RUN` | `POST /api/apply` 带 `dry_run: true`（预检走 `POST /api/prompt` 的 preview） |
| 400 | `C_PARSE` | `CommandBatch` 解析失败（未知 op/字段、ops 非数组或 >256、`expected_*` 类型错） |
| 404 | `E_NOT_FOUND` | 未知 API 路由、未知静态文件、未知媒体名 |
| 404 | `E_MODEL_NOT_FOUND` | `POST /api/model` 的 id 不在目录 |
| 404 | `E_CHECKPOINT_NOT_FOUND` | `POST /api/restore` 的 id 不存在（含已被 FIFO 淘汰） |
| 405 | `E_METHOD_NOT_ALLOWED` | 方法不对（带 `Allow` 头） |
| 409 | `C_REVISION` / `C_GENERATION` | CAS 失败（`path` 指向 `expected_revision` / `expected_generation`） |
| 409 | `C_REVISION_OVERFLOW` | revision/generation 已达 `u64::MAX` |
| 409 | `C_NO_UNDO` / `C_NO_REDO` | 栈空 |
| 409 | `E_MODEL_NOT_READY` | 模型存在但 `status != "ready"`（DeepSeek 无 key、`local/*`） |
| 413 | `E_BODY_TOO_LARGE` | 请求体 > 64 KiB |
| 422 | `C_VALIDATION` | 最终场景校验失败（`details: SceneError[]`，`op_index` 为 surfaced 错误的归因） |
| 422 | 其它 `C_*` | `C_MISSING/C_EXISTS/C_ID/C_PATH_NOT_FOUND/C_DESERIALIZE/C_FORBIDDEN_PATH/C_NO_COMPONENT/C_NO_CHANGES` |
| 500 | `E_RENDER` / `E_IMAGE_DIFF` | 无头渲染 / 图像 diff 失败（**提交前**失败，状态不变） |
| 500 | `E_INTERNAL` | 未预期错误 / 提交后产物写盘失败 |
| 500 | `E_ASSET_MISSING` | 静态白名单文件缺失 |

## 2. 端点总览

| 方法 | 路径 | 版本 | 用途 |
|---|---|---|---|
| GET | `/api/state` | v1（v2 增量） | 聚合状态（含 generation/usage/checkpoints） |
| GET | `/api/scene` | **v2 新增** | 完整 `nx_scene` JSON + history + checkpoints |
| POST | `/api/prompt` | v1（v2 增量） | 自然语言/提示 → pending `apply` 批；不修改场景 |
| POST | `/api/apply` | v1（v2 增量） | 提交 `ops` 批（接受 `expected_generation`；支持改分辨率） |
| POST | `/api/undo` | v1 | 撤销 |
| POST | `/api/redo` | **v2 新增** | 重做 |
| POST | `/api/checkpoint` | **v2 新增** | 保存内存检查点（201） |
| POST | `/api/restore` | **v2 新增** | 从检查点恢复（revision 前进、可 undo） |
| GET | `/api/models` | **v2 新增** | 模型目录 + 当前模型 |
| POST | `/api/model` | **v2 新增** | 切换后续 `/api/prompt` 使用的模型 |
| GET | `/api/usage` | **v2 新增** | 会话用量累计 |
| GET | `/files/{before,after,diff}.png` | v1 | 最新渲染产物 |
| GET | `/`、`/index.html`、`/style.css`、`/app.js` | v1 | Studio 静态文件（白名单） |

## 3. 通用对象

### 3.1 scene（`nx_scene::Scene`）

```json
{
  "version": 1,
  "revision": 3,
  "settings": { "width": 640, "height": 360, "clear_color": [0.04, 0.05, 0.08], "active_camera": "camera" },
  "materials": { "red_metal": { "base_color": [0.9, 0.1, 0.1, 1.0], "metallic": 0.8, "roughness": 0.3, "emissive": [0, 0, 0] } },
  "entities": {
    "hero_cube": { "name": "Hero Cube", "tags": ["hero"], "transform": { "translation": [0, 0.75, 0], "rotation_euler_deg": [0, 25, 0], "scale": [1.2, 1.2, 1.2] }, "mesh": { "primitive": "cube", "material": "red_metal", "cast_shadow": true } },
    "sun": { "light": { "type": "directional", "color": [1, 0.93, 0.84], "intensity": 10000.0 } },
    "camera": { "camera": { "fov_deg": 50.0, "near": 0.1, "far": 200.0, "active": true } }
  }
}
```

字段与校验以 `nx_scene` / RFC-0002 为准（E000–E009）。`revision` 由服务端管理，`set` 不可写 `revision`/`version`（`C_FORBIDDEN_PATH`）。

### 3.2 checkpoint（摘要）

```json
{ "id": "cp-1", "label": "before warm light", "revision": 3, "generation": 5 }
```

`id` 是不透明字符串（当前实现为 `cp-<递增序号>`）；`label` 缺省时为 `rev <revision> · gen <generation>`。**不持久化**（进程内存；重启即失）。

### 3.3 usage

```json
{ "requests": 4, "attempts": 5, "prompt_tokens": 3120, "completion_tokens": 410, "reasoning_tokens": 0, "cached_tokens": 0 }
```

- `requests`：到达 planner 的 `/api/prompt` 请求数（body 校验失败不计；规划失败/重试耗尽仍计一次）；
- `attempts`：实际发出的 provider 调用数（含失败的那次；mock 也计）；
- tokens 来自 `nx_llm_api::Usage` 求和；mock 为 0；失败/中断且无 usage 的尝试计 0；
- 进程启动清零；**跨模型切换累计**；`/api/state.usage` 与 `/api/usage` 同形状。

### 3.4 ModelEntry / current

```json
{
  "id": "deepseek/deepseek-flash",
  "provider": "deepseek",
  "model": "deepseek-flash",
  "display_name": "DeepSeek Flash",
  "status": "ready",
  "capabilities": { "streaming": true, "tools": true, "structured_output": false, "reasoning": false }
}
```

`id` 可省略 `display_name` / `reason`。`status`：`ready` | `not_configured` | `interface_only`。`current` 对象同形状但**不含** `capabilities`、`reason`，且必有 `status` 且为 `ready`。

固定目录条目（当前实现）：

| id | provider | model | 状态 |
|---|---|---|---|
| `mock` | `mock` | `nx-studio-mock` | 恒 `ready`（离线确定性规划器，非真实 LLM） |
| `deepseek/deepseek-flash` | `deepseek` | `deepseek-flash` | 启动时有 `DEEPSEEK_API_KEY` → `ready`，否则 `not_configured` |
| `deepseek/deepseek-v4-pro` | `deepseek` | `deepseek-v4-pro` | 同上；`capabilities.reasoning = true` |
| `local/qwen2.5-0.5b-instruct` | `local-wgpu` | `qwen2.5-0.5b-instruct` | 恒 `interface_only`（不可选；本轮不测试） |
| `local/deepseek-r1-distill-qwen-1.5b` | `local-wgpu` | `deepseek-r1-distill-qwen-1.5b` | 恒 `interface_only` |

`--model <id>` / `NX_DEEPSEEK_MODEL` 指定的非默认 DeepSeek 模型会作为额外 `deepseek/<model>` 条目出现（`ready` 取决于 key）。

## 4. 端点详述

### 4.1 `GET /api/state`

200，返回完整 state：

```json
{
  "revision": 3,
  "generation": 5,
  "scene_summary": {
    "id": "minimal_scene", "title": "Minimal Scene", "revision": 3,
    "entities": 3, "materials": 2,
    "entity_ids": ["camera", "hero_cube", "sun"], "material_ids": ["red_metal", "steel"],
    "hero": "hero_cube", "light": { "id": "sun", "type": "directional", "color": [1, 0.93, 0.84], "intensity": 10000 },
    "active_camera": "camera", "resolution": { "width": 640, "height": 360 }
  },
  "files": { "before": "/files/before.png", "after": "/files/after.png", "diff": "/files/diff.png" },
  "log": [ { "seq": 1, "at": "2026-12-17T09:00:00Z", "level": "info", "event": "studio.start", "message": "..." } ],
  "model": { "id": "deepseek/deepseek-flash", "provider": "deepseek", "model": "deepseek-flash", "mode": "live", "label": "DeepSeek", "note": "..." },
  "can_undo": true, "can_redo": false, "undo_depth": 1, "undo_limit": 128,
  "checkpoints": [], "checkpoint_limit": 64,
  "usage": { "requests": 0, "attempts": 0, "prompt_tokens": 0, "completion_tokens": 0, "reasoning_tokens": 0, "cached_tokens": 0 },
  "metrics": { "applies": 1, "undos": 0, "redos": 0, "restores": 0, "last_apply_ms": 123.45, "last_undo_ms": null, "last_redo_ms": null, "last_restore_ms": null, "undo_depth": 1, "uptime_s": 42, "started_at": "2026-12-17T09:00:00Z", "last_render_ms": 80.0 },
  "fixtures": { "scene": "examples/nx/minimal_scene.json", "provider": "deepseek", "warm_batch": "examples/nx/warm_light_batch.json" },
  "server": { "mode": "engine", "api_version": 2, "version": "0.1.0", "contract": "studio-v0", "host": "127.0.0.1", "port": 4180, "engine_root": "engine/", "render": "nx_bevy_render (child process) + nx_image_diff", "out_dir": "out/studio", "static_dir": "apps/studio" }
}
```

- `log` 条目：`{seq, at, level, event, message, revision?, generation?, ops?, revision_before?, revision_after?, generation_before?, generation_after?, apply_ms?, undo_ms?, redo_ms?, restore_ms?, undo_depth?, prompt?, provider?, model?, checkpoint?, attempts?, render_ms?, image_diff?}`；`seq` 单调、`at` ISO-8601 UTC、`level ∈ info|success|warn|error`、`event` 如 `apply/undo/redo/restore/checkpoint/model.switch/studio.start/studio.mode`；超过 200 条丢最旧。日志**不记**密钥。
- `model`（`mode`）：`live`（DeepSeek）、`mock`、`interface_only`；`id` 为当前目录 id。
- `/api/state` 仍保留 v1 字段：`revision/scene_summary/files/log/model/can_undo/undo_depth/undo_limit/metrics/fixtures/server`。

### 4.2 `GET /api/scene`

200：

```json
{
  "revision": 3, "generation": 5,
  "scene": { "version": 1, "revision": 3, "settings": {}, "materials": {}, "entities": {} },
  "history": { "can_undo": true, "can_redo": false, "undo_depth": 1 },
  "checkpoints": [ { "id": "cp-1", "label": "before warm light", "revision": 3, "generation": 5 } ],
  "undo_limit": 128,
  "checkpoint_limit": 64
}
```

- 这是 **scene 的权威读接口**（完整 JSON，可据此组装 ops）；`scene.revision` 与顶层 `revision` 一致。
- `history` / `checkpoints` 与 `/api/state` 同源；`checkpoints` 可能为空数组。

### 4.3 `POST /api/prompt`

请求：`{"text": "把主光调暖，地面改成木色"}`（**只接受 `text`**；trim 后 1–2000 字符）。

200（成功规划；**pending 批，不修改场景**）：

```json
{
  "plan": ["读取场景 minimal_scene.json：revision 3，generation 5，3 实体 / 2 材质。", "…"],
  "tool_call": { "name": "apply", "arguments": { "batch": { "expected_revision": 3, "expected_generation": 5, "dry_run": false, "ops": [ { "op": "set_light", "id": "sun", "color": [1, 0.8, 0.6] } ] } } },
  "requires_review": true,
  "assistant_message": "已生成 1 个操作的变更批：…。请核对 diff 与画面后接受或拒绝。",
  "preview": {
    "revision_before": 3, "revision_after": 4,
    "generation_before": 5, "generation_after": 6,
    "diff": { "revision_before": 3, "revision_after": 4, "settings_changed": false, "changed_entities": ["sun"], "changed_materials": [] },
    "ops": [ { "index": 0, "op": "set_light", "summary": "set_light sun" } ],
    "summary": "1 个操作：set_light sun",
    "files": { "before": "/files/before.png", "after": "/files/after.png", "diff": "/files/diff.png" }
  },
  "model": { "id": "deepseek/deepseek-flash", "provider": "deepseek", "model": "deepseek-flash", "mode": "live", "label": "DeepSeek", "note": "…" },
  "note": "live：由 DeepSeek provider（deepseek-flash）生成；…",
  "attempts": 1,
  "tool_call_id": "call_…",
  "usage": { "input_tokens": 1200, "output_tokens": 80, "reasoning_tokens": null, "cached_input_tokens": null },
  "timing": { "plan_ms": 1234.5, "provider_ms": 1200.0 }
}
```

- `tool_call.arguments.batch` 是**已通过 `nx_commands` dry-run 预检**的批（带 `expected_revision` 与 `expected_generation`，均等于生成时快照）；客户端**必须原样（或复制后）用它**作为 `/api/apply` 的 `batch`；也可以改 ops 后重提交（仍须带当前 CAS 值）。
- `usage` 字段仅在 provider 返回时出现（mock 无）；顶层 `usage` 键名与 `/api/usage` 不同（`input_tokens` 等，来自 `nx_llm_api::Usage`）。
- **副作用**：只累加 `/api/usage` 计数（`requests+1`、`attempts+n`、tokens）；**不**修改 scene/revision/generation/log/undo/redo/checkpoints/图片。
- 失败（provider 错误/超时/校验失败/模型输出无合法 `apply` 批）→ 结构化错误（`code` 来自 `nx_llm_api::ErrorCode` 映射或 `E_*`），不产生 pending 批，不改场景；usage 如实计入失败请求的 attempts。
- 审核门控：不调用 `/api/apply` 就永远不会生效；`requires_review` 恒 `true`。
- 快照一致性：规划期间若场景已变化，`/api/apply` 会以 `409 C_REVISION`/`C_GENERATION` 拒绝该批（不自动重试）。

### 4.4 `POST /api/apply`

请求（两种等价形状，二选一；**不能混用** `batch` 与 `ops/expected_*/dry_run`；`prompt` 可出现在任一形状顶层，仅用于审计）：

```json
{ "expected_revision": 3, "expected_generation": 5, "ops": [ { "op": "rename", "id": "hero_cube", "name": "Ember Cube" } ] }
```
```json
{ "batch": { "expected_revision": 3, "expected_generation": 5, "dry_run": false, "ops": [ … ] }, "prompt": "把主角改名为 Ember Cube" }
```

- 顶层允许键：`batch | ops | expected_revision | expected_generation | dry_run | prompt`（`ops` 形状下只认前 6 个中的这几个；见实现 `body.rs`）。
- `ops` 必填数组、`≤256`；op 形状见 RFC-0002（`spawn/delete/set/set_transform/set_light/set_material/rename`）。未知 op/字段 → `400 C_PARSE`。
- `dry_run: true` → `400 E_DRY_RUN`（**不执行**）；缺省/`false` 才提交。
- 成功 200：完整 state（顶层）+ `outcome` + 嵌套 `state`。`outcome`：

```json
{
  "kind": "apply", "dry_run": false, "applied_ops": 1,
  "revision_before": 3, "revision_after": 4,
  "generation_before": 5, "generation_after": 6,
  "diff": { "revision_before": 3, "revision_after": 4, "changed_entities": ["hero_cube"], "…": "…" },
  "resolution_changed": false, "before_rendered": false,
  "apply_ms": 421.0, "tx_ms": 2.0, "render_ms": 380.0,
  "image_diff": { "width": 640, "height": 360, "total_pixels": 230400, "changed_pixels": 1234, "changed_ratio": 0.00535, "mean_abs_error": 0.73, "max_abs_error": 20, "bbox": { "x": 0, "y": 0, "width": 100, "height": 80 }, "threshold": 8 },
  "artifacts": { "before": "out/studio/before.png", "after": "out/studio/after.png", "diff": "out/studio/diff.png", "scene_after": "out/studio/scene_after.json" }
}
```

- 语义顺序（固定）：`expected_revision` → `expected_generation` → 溢出 → ops/最终校验（dry-run 副本）→ **预渲染 after + 准备 before + 图像 diff** → 真正提交 `store.apply`（再次 CAS）→ 交换产物 → 写 `scene_after.json` → 返回。
- **分辨率修改（v2 修复）**：若本批改变 `settings.width/height`，`before` 用"**当前场景 + 目标分辨率**"重渲染（`before_rendered = true`），`after` 用预览场景渲染，两者同尺寸后做 `nx_image_diff`；`resolution_changed=true`。同分辨率且已有 `after.png` 时直接复用当前 `after.png` 作为 before。
- 成功提交：`revision+1`、`generation+1`、压 undo 栈、清 redo 栈；空 ops / 无变化批也照常提交（revision/generation 各 +1）。
- **失败**（CAS 失败、`C_*`、`E_RENDER`、`E_IMAGE_DIFF`）：状态、历史、日志、checkpoint、图片全部不变（`C_GENERATION`/`C_REVISION` 在渲染前就返回；渲染/diff 失败也在提交前）。`outcome` 不返回。
- **已提交但产物写盘失败**：500 `E_INTERNAL`，`error` 含"场景已提交到 revision N · generation M"；`GET /api/state` 已是提交后的状态；可再次 apply/undo 触发重渲染。这是唯一"失败但状态已变"的情况。
- `prompt` 仅入日志（截断 160 字符），不参与业务。

### 4.5 `POST /api/undo` 与 `POST /api/redo`

请求体：可省略 / `{}`（不读取内容）。200：state + `outcome` + `state`。`outcome`：

```json
{ "kind": "undo", "revision_before": 4, "revision_after": 3, "generation_before": 6, "generation_after": 7,
  "diff": { "…": "…" }, "render_ms": 350.0, "undo_depth": 0, "can_redo": true,
  "undo_ms": 410.0, "image_diff": { "…": "旧 after → 恢复后画面的差异" }, "artifacts": { "…": "…" } }
```

- `redo` 相同，`kind: "redo"`，耗时字段 `redo_ms`；`undo` 为 `undo_ms`。
- undo/redo 恢复历史快照**含其 revision**（revision 可回退/复用），`generation` 各 +1（永不回退）。
- 成功时 before == after == 恢复后的场景，`diff.png` 为无差异高亮；`outcome.image_diff`（若给出）是"旧 after → 恢复后"的视觉变化统计，不是 diff.png 的内容。
- 空栈：`409 C_NO_UNDO` / `C_NO_REDO`，带 `current_revision`/`current_generation`，不改状态。
- 渲染失败：提交前返回 `E_RENDER`/`E_IMAGE_DIFF`，状态不变；已提交但产物失败同 §4.4 的 500 说明。
- undo 后 `can_redo=true`；新的 `apply`/`restore` 会清空 redo 栈。

### 4.6 `POST /api/checkpoint` 与 `POST /api/restore`

**checkpoint**：请求体可为空 / `{}` / `{"label": "before warm light"}`（`label` 可缺省；trim 后 ≤120 字符；空串视为缺省）。**201 Created**：

```json
{
  "…": "完整 state 顶层字段 …",
  "checkpoint": { "id": "cp-1", "label": "before warm light", "revision": 3, "generation": 5 },
  "state": { "…": "同顶层 state …" }
}
```

- 仅存"当前场景 + 当时 revision/generation"（内存）；**不**改 scene/revision/generation/undo/redo；只追加一条 `checkpoint` 审计日志。
- 容量 64；满时 FIFO 淘汰最旧（日志中注明被淘汰的 id）。id 单调递增 `cp-<n>`，不透明。

**restore**：请求 `{"id": "cp-1"}`。200：state + `outcome` + `state`。`outcome`：

```json
{ "kind": "restore", "checkpoint": { "id": "cp-1", "label": "before warm light", "revision": 3, "generation": 5 },
  "revision_before": 6, "revision_after": 7, "generation_before": 9, "generation_after": 10,
  "diff": { "…当前 → 恢复后…" }, "resolution_changed": false, "before_rendered": false,
  "restore_ms": 430.0, "tx_ms": 2.0, "render_ms": 380.0, "image_diff": { "…": "…" }, "artifacts": { "…": "…" } }
```

- 语义 = `SceneStore::restore(快照)`：采纳快照**内容**，`revision = 当前 + 1`（**不**采用快照的 revision）、`generation + 1`、清空 redo、把被替换状态压 undo（**可 undo**）；成功后 `can_undo=true`。
- 分辨率不同时与 apply 相同：before 按恢复目标分辨率重渲染（`resolution_changed=true`、`before_rendered=true`）。
- 未知/被淘汰 id → `404 E_CHECKPOINT_NOT_FOUND`（带 `checkpoint`、`current_revision`、`current_generation`）；校验/溢出/渲染失败 → 状态不变、图片不变。
- 恢复**不是**"回到旧 revision"：revision 前进；旧 revision 不会重现。UI 文案必须表达"基于该检查点内容创建一次新提交"。
- restore 不删除检查点；检查点本身不变。

### 4.7 `GET /api/models` 与 `POST /api/model`

**GET** 200：

```json
{
  "current": { "id": "deepseek/deepseek-flash", "provider": "deepseek", "model": "deepseek-flash", "display_name": "DeepSeek Flash", "status": "ready" },
  "models": [
    { "id": "mock", "provider": "mock", "model": "nx-studio-mock", "display_name": "Offline Mock Planner", "status": "ready", "capabilities": { "streaming": true, "tools": true, "structured_output": false, "reasoning": false } },
    { "id": "deepseek/deepseek-flash", "provider": "deepseek", "model": "deepseek-flash", "display_name": "DeepSeek Flash", "status": "ready", "capabilities": { "streaming": true, "tools": true, "structured_output": false, "reasoning": false } },
    { "id": "deepseek/deepseek-v4-pro", "provider": "deepseek", "model": "deepseek-v4-pro", "display_name": "DeepSeek V4 Pro", "status": "ready", "capabilities": { "streaming": true, "tools": true, "structured_output": false, "reasoning": true } },
    { "id": "local/qwen2.5-0.5b-instruct", "provider": "local-wgpu", "model": "qwen2.5-0.5b-instruct", "display_name": "Qwen2.5 0.5B Instruct (local)", "status": "interface_only", "reason": "本地 wgpu LLM 运行时尚未实现（仅接口占位，本轮不测试）；请使用 DeepSeek 或 OpenAI 兼容的本地推理服务器。", "capabilities": { "streaming": false, "tools": false, "structured_output": false, "reasoning": false } }
  ]
}
```

- 目录 = 静态内置 + 可选实时探测：`GET /api/models?probe=1`（truthy 查询参数）会额外调用 DeepSeek `list_models()`（6 s 超时）并把新 id 合并进 `models`，响应多一个 `probe` 字段：`{"ok": true, "provider": "deepseek", "discovered": ["deepseek/..."]}` 或 `{"ok": false, "error": "..."}`；无 key / 超时不影响静态目录与其它状态。默认（无 `probe`）不联网。
- `local/*` 恒 `interface_only`，`reason` 说明仅接口；**客户端必须禁用选择**。
- 无 key 时 DeepSeek 条目 `status: "not_configured"`，`reason` 说明需要 `DEEPSEEK_API_KEY`。

**POST `/api/model`** 请求 `{"id": "mock"}`：

- 成功 200：与 `GET /api/models` 同形状（`current` 已更新）。
- 未知 id → `404 E_MODEL_NOT_FOUND`（`hint` 列可用 id）；非 ready → `409 E_MODEL_NOT_READY`（带 `model`/`status`/`reason`）。
- **不**改 scene/revision/generation/undo/redo/checkpoints/图片；成功时追加一条 `model.switch` 日志（同一 id 重复切换不追加、不报错）。
- 切换只影响**之后**的 `/api/prompt`；进行中的 prompt 已冻结的模型/工具调用不受影响；已生成的 pending 批带生成时 `model` 信息，apply 不受切换影响。
- 默认选择：启动时有 `DEEPSEEK_API_KEY` → `deepseek/<NX_DEEPSEEK_MODEL 或 deepseek-flash>`；否则 `mock`。运行中修改 env 无效（启动时读取）。
- 现有 DeepSeek/Tier-2 端点不在 v2 切换 UI 中；`local/*` 在运行时实现前永不 ready。

### 4.8 `GET /api/usage`

200：`{requests, attempts, prompt_tokens, completion_tokens, reasoning_tokens, cached_tokens}`（见 §3.3）。与 `/api/state.usage` 相同；进程重启清零。

### 4.9 媒体与静态资源

- `GET /files/before.png`、`/files/after.png`、`/files/diff.png`：200 `image/png`；缺失 → `404 E_NOT_FOUND`（JSON）。成功响应带 `X-Studio-Media-Key`、`X-Studio-Media-Source: nx_bevy_render`、`X-Studio-Media-File` 头。
- `GET /`（=index.html）、`/style.css`、`/app.js`：白名单；其它路径（含 `/server.mjs`、`..`）→ `404 E_NOT_FOUND`；**不做目录映射**。静态文件缺失 → `500 E_ASSET_MISSING`。
- 图片语义：**before = 本次提交前场景的渲染（同尺寸基准）**，**after = 提交后当前场景的渲染**，**diff = 两者差异高亮**。apply/restore 后 before/after 是"这次提交前后"；undo/redo 后 before/after 都等于恢复后的场景（diff 为无差异）；初始状态 before/after 是同一加载场景。**`before.png` 不是"上一个 revision 的存档图"**。

## 5. 状态、CAS 与事务语义

### 5.1 各端点对状态的影响

| 操作 | revision | generation | undo 栈 | redo 栈 | checkpoint | 图片/日志 |
|---|---|---|---|---|---|---|
| `POST /api/apply` 成功 | +1 | +1 | push（清 redo） | 清空 | 不变 | 刷新 before/after/diff + 日志 |
| `POST /api/undo` 成功 | 恢复快照 revision（可回退） | +1 | pop | push | 不变 | 刷新（before=after） |
| `POST /api/redo` 成功 | 恢复快照 revision | +1 | push | pop | 不变 | 刷新（before=after） |
| `POST /api/checkpoint` | 不变 | 不变 | 不变 | 不变 | 新增（FIFO） | 日志 |
| `POST /api/restore` 成功 | 当前 +1 | +1 | push（清 redo） | 清空 | 不变 | 刷新 + 日志 |
| `POST /api/model` 成功 | 不变 | 不变 | 不变 | 不变 | 不变 | 仅日志；`current` 变 |
| `POST /api/prompt` 成功或失败 | 不变 | 不变 | 不变 | 不变 | 不变 | 仅 `/api/usage` 计数；**无日志**（v1 承诺不写日志；如需审计另行设计） |
| 任意失败（除"提交后产物失败"） | 不变 | 不变 | 不变 | 不变 | 不变 | 不变 |

### 5.2 CAS 检查顺序（`nx_commands::apply` 内部）

`expected_revision` → `expected_generation` → revision/generation 溢出（`C_REVISION_OVERFLOW`）→ 执行与最终校验。Studio 在 dry-run 预检与真正提交各检查一次（同锁内，期间其它请求不能插入）。CAS 失败 → `409`，带 `current_revision` / `current_generation`。

### 5.3 为什么要两个 CAS

`undo`/`redo` 会恢复历史 revision 数字，仅用 `expected_revision` 的旧客户端可能被放行陈旧批；`generation` 单调 → 跨 undo/redo 仍能拒绝。**Studio v2 的所有编辑与 prompt 批必须同时带两者**（prompt 批由服务端注入，前端也可再次校验）。

### 5.4 分辨率修改

`ops` 改 `settings.width/height` 时：`before` 不能复用旧 `after.png`（尺寸不同）→ 服务端用当前场景 + 目标尺寸重新渲染 before；`after` = 预览场景渲染；`diff` 用同尺寸两图。`outcome.resolution_changed=true`、`before_rendered=true`。该流程已覆盖 640×360 → 1280×720 等场景；失败仍提交前失败、状态不变。

### 5.5 失败与"提交后"边界

| 阶段 | 失败 → 结果 |
|---|---|
| 解析/形状 | 400；无任何变化（无日志，或日志不变） |
| CAS | 409；无渲染、无提交、无日志、无图片 |
| ops/校验（dry-run） | 422（或 400 `C_PARSE`）；无变化 |
| 渲染 before/after、图像 diff | 500 `E_RENDER`/`E_IMAGE_DIFF`；无变化（临时文件清理） |
| 真正提交 | 409/409（二次 CAS）/C_*；无变化 |
| 提交后交换产物/写盘 | 500 `E_INTERNAL`，**场景已提交**，消息明确 revision/generation；图片可能仍是旧的；客户端刷新 state 后重试渲染（再次 apply/undo） |

## 6. 检查点语义（与 `DESIGN_V4.md` §6.4 一致）

1. checkpoint 是**内存快照**（场景克隆 + revision/generation + label）；不写磁盘；重启丢失；不进 undo 栈。
2. 容量 64，FIFO；`id` 单调不透明。
3. restore 走 `SceneStore::restore`：内容采纳、revision 当前+1、generation+1、redo 清空、被替换状态可 undo；成功后可立刻 undo 回 restore 前。
4. restore 不改检查点列表；可以重复 restore 同一个检查点（每次 revision/generation 都前进）。
5. 客户端不要假设 `checkpoint.revision` 是恢复后的 revision；它只表示"快照当时的版本"。

## 7. 客户端（Studio 前端）必须遵守的行为

1. 所有直接编辑经 `POST /api/apply`，带当前 `expected_revision` + `expected_generation`；成功后以响应中的 `state`（或 `GET /api/scene`）为准刷新；不要乐观自增。
2. `409 C_REVISION`/`C_GENERATION`：刷新 `/api/scene` + `/api/state` + 图片，保留输入，提示"场景已变化"；**不自动重放**；旧 pending 批标"已过期"。
3. 非 ready 模型禁用；`/api/model` 失败保留原 current 并显示 `reason`。
4. 分辨率改变后重新加载三张图（尺寸会变）。
5. 不在前端硬编码 mock 文案；模型/provider/模式从 `/api/state.model` + `/api/models` 读。
6. 接受 prompt 批时用 `tool_call.arguments.batch` 里的 `expected_revision`/`expected_generation`（或当前值，若用户确认过变更），并把 `prompt` 一并提交用于审计。
7. 不显示"引擎测试 未接入"之类的假状态；load 失败显示错误与重试。

## 8. 安全与限制（v2 全部端点适用）

- 只绑 `127.0.0.1`（`DEFAULT_HOST`），无公网/多用户模式；**无鉴权、无 CORS**——这是本机单用户工具的边界，不是 Gateway 替代品。
- 请求体 64 KiB、头 16 KiB；`ops ≤ 256`、`text ≤ 2000`、`label ≤ 120`、`id ≤ 128`；方法仅 GET/POST；静态/媒体白名单；路径穿越不可能（白名单文件名直接拼目录，无用户路径）。
- 密钥只来自启动时环境变量 `DEEPSEEK_API_KEY`（或 `NX_DEEPSEEK_*`）；`SensitiveKey` 的 Debug 脱敏；不写文件、不进日志/错误/响应；渲染子进程移除密钥环境变量；日志只记 `METHOD path → status (ms)` 与审计元数据。
- 模型输出视为不可信：`/api/prompt` 的批必须经 dry-run 预检与人工 `/api/apply`；`set` 拒绝写 `revision`/`version`；未知字段/路径拒绝。
- 所有错误 JSON 不得包含密钥/完整请求头。

## 9. 兼容与版本

- v1 的四个端点与字段全部保留；v2 只新增端点与可选字段。旧客户端（只用 `/api/state`、`/api/prompt`、`/api/apply`、`/api/undo`）不需要改。
- `GET /api/state.server.api_version = 2`；`server.contract = "studio-v0"` 保留（历史字段，不代表语义未变）。
- 任何破坏性变更 → `api_version` 递增 + 本 RFC 修订 + 迁移说明；新增可选字段/端点不升版本。
- 静态前端 `apps/studio` 与 Node mock（`apps/studio/server.mjs`）实现同一契约；`node smoke-test.mjs` 覆盖 mock；真实后端冒烟见 `crates/nx_studio_server/scripts/smoke.ps1`。

## 10. 验收清单（v2 合入必须通过）

- [ ] `GET /api/scene` 返回完整 scene、`generation`、history、checkpoints、limits。
- [ ] `POST /api/apply`（flat 与 batch 两种形状）接受 `expected_generation`；`expected_generation` 不符 → 409 `C_GENERATION` 且无渲染/无变化；`expected_revision` 不符 → 409 `C_REVISION`。
- [ ] 修改 `settings.width/height` 的批成功，`outcome.resolution_changed=true`、`before_rendered=true`，三图同尺寸。
- [ ] `POST /api/undo` → `POST /api/redo` 返回 `outcome.kind` 正确，revision/generation 语义正确；空栈 409。
- [ ] `POST /api/checkpoint`（有无 label）→ `GET /api/scene.checkpoints` 可见；`POST /api/restore` 成功且 revision 前进、可 undo；未知 id 404 且无变化。
- [ ] `GET /api/models` 含 mock、两个 DeepSeek、两个 local/*（`interface_only`）；`POST /api/model` 切 mock/deepseek 的 ready/not_ready/not_found 行为；不改变 scene/history。
- [ ] `GET /api/usage` 六字段；prompt 请求后 requests/attempts（必要时 tokens）增加；场景不变。
- [ ] 全部失败路径：错误形状（§1.2/1.3）、`current_revision`/`current_generation`、状态不变。
- [ ] 前端四区功能（直接编辑、redo、checkpoint/restore、模型下拉、usage、冲突刷新）与真实后端联调通过；Node mock 同步。
- [ ] 现有 v1 测试/冒烟不回归。

## 11. 之后（不在本 RFC）

- 运行控制（暂停/步进/重开/速度）→ `/api/run`、`/api/runtime`（P2-1 另立）。
- 资产上传/列表、动画/音频调试、UI 语义树查询 → 随 P2-2 能力追加。
- 多用户/鉴权/配额/审计导出 → Gateway（P3-1）。
