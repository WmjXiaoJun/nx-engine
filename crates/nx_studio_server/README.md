# nx_studio_server — Studio 的真实引擎后端 v2（`nx-studio-server`）

把 `engine/apps/studio/` 的四区 / Scene 面板 / 历史与检查点前端，从 Node mock 接到真实引擎：

- **场景/事务**：真 `nx_commands::SceneStore` —— revision + **generation** 双 CAS、原子批、校验、undo/redo、
  检查点 `restore`（revision 前进、generation 单调递增）；`GET /api/scene` 暴露完整场景、历史与检查点。
- **提示**：真 provider（DeepSeek `deepseek-flash` / `deepseek-v4-pro` 或离线流式 mock）；`/api/prompt`
  只做预检并返回待审核批（`expected_revision` + `expected_generation` 双守卫），**不提交**。
- **模型**：`GET /api/models` 模型目录（mock / DeepSeek ×2 / local ×2 占位，按 env key 标 ready/not_configured/
  interface_only）；`POST /api/model` 运行时切换；`GET /api/usage` 会话累计计数。
- **直接编辑 + 历史**：`POST /api/apply` 接受 `{ops, expected_revision?, expected_generation?}` 或 `{batch}`；
  `POST /api/redo`、`POST /api/checkpoint`、`POST /api/restore`；模型切换与检查点都不改 revision/undo。
- **渲染**：`nx_bevy_render` 子进程（`--render-only`）+ `nx_image_diff`；**分辨率修改**时 `before` 按新尺寸重渲染，
  before/after 同尺寸后正常出 diff。

> **前端归属**：`apps/studio/`（v2 前端、mock server、其 smoke）由 `studio-web` 并行维护，本 crate 不改它。
> 本后端按 task-8/task-9 的 v2 契约实现，并兼容 P1 前端：apply/undo/redo/restore/checkpoint 的响应同时带
> **顶层 state 字段**（P1 `applyServerState(payload)`）与**嵌套 `state` 副本**（v2 `payload.state`）；
> checkpoint/restore 另带 `checkpoint` / `outcome`。详见 §5.13。
>
> **写范围**：只改 `engine/crates/nx_studio_server/**` 与 `engine/out/studio/**`。未改其它 crate 与 `apps/studio`。
> 未引入新的外部依赖（HTTP 层仍是 std-only HTTP/1.1；`tokio`/`serde`/`async-trait`/`futures-util` 已在
> `nx_demo` 使用）。`nx_commands` 的 `expected_generation`、`SceneStore::generation/redo/restore/try_new` 等新 API
> 已按最新源码接入。

---

## 1. 文件清单

| 路径 | 作用 |
| --- | --- |
| `src/main.rs` | 二进制入口：CLI、`--render-only` 子进程模式、BOM 容错、加载场景、绑定、启动 |
| `src/config.rs` | CLI/env 解析、路径解析、`SensitiveKey`（`Debug` 脱敏）、常量（`CHECKPOINT_LIMIT=64` 等）、`ModelInfo` |
| `src/error.rs` | `StudioError` + `CommandError` → HTTP 状态映射（`C_*` / `E_*`；含 `C_GENERATION`/`C_NO_REDO`/`C_REVISION_OVERFLOW`） |
| `src/body.rs` | `prompt` / `apply`（含 `expected_generation`）/ `checkpoint` / `restore` / `model` 请求体校验 |
| `src/prompt.rs` | system prompt（revision + generation + 双 CAS 规则）、`apply` 工具 JSON Schema、op 中文描述 |
| `src/mock_provider.rs` | 离线 `ProviderAdapter`：流式发出 `apply` 工具调用（`warm_light_batch.json`） |
| `src/planner.rs` | provider 选择 + 审核门控 tool loop（在 store 克隆上真实 `apply` 预检；最多 3 次；token 累计） |
| `src/models.rs` | 模型目录 / readiness / 选择校验 / `?probe=1` provider `/models` 探测 / `model_info` |
| `src/usage.rs` | `UsageTotals`：requests / attempts / prompt/completion/reasoning/cached tokens |
| `src/media.rs` | 渲染子进程、场景 JSON 写盘、copy、`nx_image_diff`、输出裁剪 |
| `src/state.rs` | `StudioState`：store、日志、指标、usage、检查点、模型选择、apply/undo/redo/checkpoint/restore 编排 |
| `src/server.rs` | std-only HTTP/1.1 解析/路由/响应、静态与 `/files/*`、11 个 API 处理器、prompt 响应组装 |
| `scripts/smoke.ps1` | mock 模式 v2 契约冒烟（**171** 条断言；要求 fresh server） |
| `scripts/live.ps1` | 真实 DeepSeek v2 验证：models/probe → flash prompt→apply→undo/redo → checkpoint → 切 v4-pro prompt→apply → restore → undo/redo → 切 mock prompt → 切回 flash → usage（**38** 条断言，保存证据） |
| `scripts/browser-e2e.mjs` | headless Chrome（CDP，零 npm 依赖）驱动 v2 前端走完整 UI 流程（**58** 条断言 + 5 张截图） |
| `README.md` | 本文档 |

运行时产物（`--out-dir` 默认 `engine/out/studio`）：`before.png` / `after.png` / `diff.png` / `scene_after.json`；
验证证据在 `engine/out/studio/verify/`（见 §8）。

---

## 2. 快速开始

环境：Windows + Rust 1.97.1（`engine/` 内 rustup override 自动生效）、Bevy 0.20.1 可构建；live 模式需要
`DEEPSEEK_API_KEY`；渲染需要可用 wgpu 适配器（本机 RTX 3080 Ti / Vulkan）。

### 2.1 构建与运行（mock 模式，无需 key）

```powershell
cd engine
cargo build -p nx_studio_server --bin nx-studio-server          # 仅 debug；不跑 release
.\target\debug\nx-studio-server.exe --port 4180
# 或： cargo run -p nx_studio_server --bin nx-studio-server -- --port 4180
```

启动输出（实测）：

```text
  NX Studio · engine server (nx-studio-server 0.1.0, api v2)
  ────────────────────────────────────────────────────────────
  URL      http://127.0.0.1:4180
  Mode     mock — 当前模型 mock（未设置 DEEPSEEK_API_KEY，离线 mock 规划器）
  Models   mock(ready) · deepseek/deepseek-flash(not_configured) · deepseek/deepseek-v4-pro(not_configured) · local/qwen2.5-0.5b-instruct(interface_only) · local/deepseek-r1-distill-qwen-1.5b(interface_only)
  Scene    examples/nx/minimal_scene.json（revision 0 · generation 0，5 实体 / 3 材质）
  Static   apps/studio
  Out      out/studio（before.png / after.png / diff.png / scene_after.json）
  ...
```

- 打开 `http://127.0.0.1:4180/`；`GET /` 服务 `apps/studio` 的静态文件。
- 启动时先在子进程渲染初始 `before/after/diff`（约 3–4 s），随后打印 banner 并受理；期间 TCP 已绑定（请求排队）。
- 停止：`Ctrl+C` / `Stop-Process -Id <pid>`；无后台进程残留。
- 端口：`--port` 优先于 `PORT`；默认 **4180**（**不占用 4173**，该端口被本机无关服务占用）。被占用时明确报
  `EADDRINUSE` 并退出 1。
- 仅绑定 `127.0.0.1`（固定，无 `--host`；无鉴权，不要暴露）。
- 重启会重置：场景回到 `--scene` 初始文件（revision 取文件值、generation 0），清空并重渲染产物，清空
  undo/redo、日志、usage、检查点（都是内存态）。

### 2.2 CLI 与 env

```text
nx-studio-server [--port <1-65535>] [--scene <path>] [--static-dir <dir>]
                 [--out-dir <dir>] [--model <id>] [-h|--help]
```

| 选项 / env | 默认 | 说明 |
| --- | --- | --- |
| `--port` / `PORT` | `4180` | 监听端口；`--port` 优先 |
| `--scene` | `examples/nx/minimal_scene.json` | 初始场景；相对路径先按 cwd、再按 engine 根解析；容忍 UTF-8 BOM |
| `--static-dir` | `engine/apps/studio` | 静态 `index.html` / `style.css` / `app.js` 目录 |
| `--out-dir` | `engine/out/studio` | 渲染与审计产物目录 |
| `--model` / `NX_DEEPSEEK_MODEL` | `deepseek-flash` | 启动时 live 模式的默认 DeepSeek 模型；若不在内置两项中会作为额外 `deepseek/<model>` 条目列入目录 |
| `DEEPSEEK_API_KEY` | 未设置/空 → mock | **启动时**非空 → DeepSeek 条目 ready、默认模型 `deepseek/<model>`；否则 not_configured、默认 `mock`。运行中改 env 需重启 |
| 隐藏子模式 | — | `nx-studio-server --render-only <scene.json> <out.png>`：渲染单场景后退出 |

默认路径按编译时 `CARGO_MANIFEST_DIR/../..`（engine 根）解析，可在任意 cwd 运行二进制。

### 2.3 真实 DeepSeek 模式（可选）

`DEEPSEEK_API_KEY` 非空即 live；默认模型 `deepseek/deepseek-flash`；可用 `POST /api/model` 运行时切到
`deepseek/deepseek-v4-pro` 或 `mock`（本地 `local/*` 仅占位，不可切）。密钥只在启动时读取并保存在
`SensitiveKey`；**不打印、不写文件、不进日志/错误/证据**；渲染子进程 env 移除该变量。

```powershell
# 1) 从 DSH 凭据文件把 DEEPSEEK_API_KEY 放进当前会话环境变量（不打印值；只进子进程环境）
$raw = Get-Content 'C:\Users\Administrator\.dsh\.credentials.yaml' -Raw
$m = [regex]::Match($raw, '(?m)^[ \t]*DEEPSEEK_API_KEY:[ \t]*(.+?)[ \t]*\r?$')
if (-not $m.Success) { throw 'DEEPSEEK_API_KEY not found in refs' }
$env:DEEPSEEK_API_KEY = $m.Groups[1].Value.Trim().Trim('"').Trim("'")
$raw = $null; $m = $null

# 2) 从 engine 目录启动（子进程继承 env；banner 只显示 live/deepseek/deepseek-flash）
cd engine
.\target\debug\nx-studio-server.exe --port 4181

# 3) 另开终端跑 live v2 验证（脚本不接触 key）
powershell -NoProfile -ExecutionPolicy Bypass -File crates\nx_studio_server\scripts\live.ps1 -Base http://127.0.0.1:4181 -EngineRoot .

# 4) 结束后清掉会话环境变量
Remove-Item Env:\DEEPSEEK_API_KEY
```

本次实测 `/models` 探测返回 `[deepseek/deepseek-flash, deepseek/deepseek-v4-pro]`（官方当前模型名；两者
均 ready、均实测 prompt→apply 成功）。`--model deepseek-v4-pro` 也可作为启动默认。

---

## 3. 运行模型（内存态一览）

| 状态 | 归属 | 是否随 apply/undo/redo/restore 改变 |
| --- | --- | --- |
| 场景 `Scene{version,revision,settings,entities,materials}`、undo/redo 栈、generation | `SceneStore` | 是：apply+1/+1；undo/redo 恢复快照 revision 并 generation+1；restore 内容取自快照、revision=当前+1、generation+1、清 redo |
| 选中模型 `selected_model_id` | `StudioState` | 仅 `POST /api/model`；默认 `deepseek/<model>`（有 key）或 `mock` |
| 检查点 `Vec<Checkpoint>`（id `cp-N`、label、rev/gen、场景快照） | `StudioState` | 仅 `POST /api/checkpoint`（不改 rev/gen/undo）；容量 64 FIFO；restart 清空 |
| usage 计数（requests/attempts/tokens） | `StudioState` | 仅 `/api/prompt` 计数（唯一被 prompt 改变的状态）；模型切换不清零 |
| 审计日志（≤200 条）、指标、started_at | `StudioState` | apply/undo/redo/restore/checkpoint/model.switch 追加；prompt 不写日志 |
| `before/after/diff.png`、`scene_after.json` | 文件系统 | 启动、apply、undo/redo、restore 重渲染/写盘；prompt 不写 |

---

## 4. 端点总览

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| GET | `/`, `/index.html`, `/style.css`, `/app.js` | Studio 静态文件（白名单） |
| GET | `/api/state` | 状态：revision + generation + 场景摘要 + files + log + model + can_undo/can_redo/undo_depth + checkpoints + usage + metrics |
| GET | `/api/scene` | 完整场景 JSON + history + checkpoints（v2） |
| GET | `/api/models` | 模型目录 + current；`?probe=1` 可选探测 provider `/models`（v2） |
| GET | `/api/usage` | 会话累计使用量（v2） |
| POST | `/api/prompt` | 真实/mock provider → 待审核 `apply` 批（双 CAS 守卫；不提交；仅累计 usage） |
| POST | `/api/apply` | 直接编辑/提交批：CAS(revision+generation) → 渲染/diff → 提交（支持分辨率修改） |
| POST | `/api/undo` | `SceneStore::undo()` + 重渲染；空栈 409 `C_NO_UNDO` |
| POST | `/api/redo` | `SceneStore::redo()` + 重渲染；空栈 409 `C_NO_REDO`（v2） |
| POST | `/api/checkpoint` | 内存快照（`{label?}`）→ 201 `checkpoint`；不改 rev/gen/undo（v2） |
| POST | `/api/restore` | 恢复检查点（`{id}`）：revision 前进 +1、generation +1、可 undo、清 redo；重渲染/diff（v2） |
| POST | `/api/model` | 切换当前模型（`{id}`，仅 ready）；不改 scene/revision/generation/undo（v2） |
| GET | `/files/{before,after,diff}.png` | 最新渲染产物（缺失 404 JSON） |

通用：JSON UTF-8；响应带 `Cache-Control: no-store`、`X-Content-Type-Options: nosniff`、`Referrer-Policy: no-referrer`；
`Connection: close`；请求体上限 **64 KiB**、头 16 KiB、`ops ≤ 256`、prompt ≤ 2000 字符；仅 `Content-Length`
（`Transfer-Encoding: chunked` → 400）；无 CORS、无鉴权、`OPTIONS` → 405。未知路径/方法 → 404/405 JSON（`Allow`）。
错误形状与状态码见 §5.12。

---

## 5. HTTP 契约（v2）

### 5.1 `GET /api/state`

P1 字段全部保留，新增 v2 字段（前端忽略未知字段）：

```json
{
  "revision": 0,
  "generation": 0,
  "scene_summary": {"id":"examples/nx/minimal_scene.json","title":"Minimal Scene","revision":0,"entities":5,"materials":3,"entity_ids":[...],"material_ids":[...],"hero":"hero_cube","light":{"id":"sun","type":"directional","color":[1.0,0.93,0.84],"intensity":10000.0},"active_camera":"camera","resolution":{"width":640,"height":360}},
  "files": {"before":"/files/before.png","after":"/files/after.png","diff":"/files/diff.png"},
  "log": [ /* time-ascending; seq/at/level/event/message + optional revision/generation/ops/revision_before/revision_after/generation_before/generation_after/apply_ms/undo_ms/redo_ms/restore_ms/undo_depth/prompt/provider/model/checkpoint/render_ms/image_diff */ ],
  "model": {"id":"mock","provider":"mock","model":"nx-studio-mock","mode":"mock","label":"Offline Mock Planner","note":"..."},
  "can_undo": false,
  "can_redo": false,
  "undo_depth": 0,
  "undo_limit": 128,
  "checkpoints": [ /* [{id,label,revision,generation}] oldest -> newest */ ],
  "checkpoint_limit": 64,
  "usage": {"requests":0,"attempts":0,"prompt_tokens":0,"completion_tokens":0,"reasoning_tokens":0,"cached_tokens":0},
  "metrics": {"applies":0,"undos":0,"redos":0,"restores":0,"last_apply_ms":null,"last_undo_ms":null,"last_redo_ms":null,"last_restore_ms":null,"undo_depth":0,"uptime_s":12,"started_at":"...","last_render_ms":3917.32},
  "fixtures": {"scene":"examples/nx/minimal_scene.json","provider":"mock","warm_batch":"examples/nx/warm_light_batch.json"},
  "server": {"mode":"engine","api_version":2,"version":"0.1.0","contract":"studio-v0","host":"127.0.0.1","port":4180,"engine_root":"engine/","render":"nx_bevy_render (child process) + nx_image_diff","out_dir":"out/studio","static_dir":"apps/studio"}
}
```

说明：

- `model` 反映**当前选中模型**（`id` 为目录 id：`mock` / `deepseek/<model>`）；`fixtures.provider` 随当前
  provider 变化；`server.contract` 保持 `"studio-v0"` 兼容 P1，新增 `server.api_version: 2`。
- `checkpoints` 在 `/api/state` 也提供（方便 UI 更新）；权威完整场景在 `/api/scene`。
- `can_redo`、`generation` 为 v2 新增（前端 `normalizeState` 读取并缺省降级）。
- **`media` 有意省略**：`app.js` 无 `media` 时降级为 `渲染: files` / `files/before.png` / "无来源元数据"；
  真实来源在 `/files/*` 响应头（`X-Studio-Media-Key` / `X-Studio-Media-Source: nx_bevy_render` /
  `X-Studio-Media-File: out/studio/before.png`）。把 mock 的 `demo/out-fallback/placeholder` 语义硬套真实渲染
  会显示误导文案，故不带 `media`。
- `scene_summary.light` 的 f32 四舍五入到 6 位小数；`title` 由场景文件名推导；`undo_limit` 为 `SceneStore`
  实际上限 128；`checkpoint_limit` 64。

### 5.2 `GET /api/scene`

```json
{
  "revision": 1,
  "generation": 3,
  "scene": { /* 完整 nx_scene JSON：version/revision/settings/entities/materials（与 scene_after.json 同构） */ },
  "history": {"can_undo": true, "can_redo": false, "undo_depth": 1},
  "checkpoints": [{"id":"cp-1","label":"live-checkpoint","revision":1,"generation":3}],
  "undo_limit": 128,
  "checkpoint_limit": 64
}
```

- `scene` 为当前场景 canonical JSON（f32 用短表示如 `0.8`/`0.62`，经字符串序列化避免 `0.800000011920929`）。
- `checkpoints` 旧→新顺序（`cp-1`、`cp-2`…）；`id` 单调不复用。
- `history`：`can_undo` / `can_redo` / `undo_depth`。
- 方法非 GET → 405 `Allow: GET`。

### 5.3 `POST /api/prompt`

请求 `{"text":"..."}`（仅此字段；trim 后 1–2000 字符）。响应字段与 P1 相同并扩展：
`plan[]`、`tool_call{name:"apply", arguments:{batch}}`、`requires_review: true`、`assistant_message`、
`preview{revision_before, revision_after, generation_before, generation_after, diff, ops[], summary, files}`、
`model`（实际使用的模型）、`note`、`attempts`、`tool_call_id`、`timing{plan_ms, provider_ms}`、`usage?`。

**待审核批（`tool_call.arguments.batch`）固定 4 个字段**：
`{"expected_revision": R, "expected_generation": G, "dry_run": false, "ops": [...]}` —— `R`/`G` 为规划时快照的
revision/generation；模型乱写的 `expected_revision`/`expected_generation` 会被覆盖为快照值（待审核批始终相对
"给模型看的那个快照"做守卫）；`dry_run: true` 被规范成 `false`（人工审核即预览门）；任何额外字段被剥离。
前端把 batch 原样回传 `/api/apply`；若期间 store 前进（apply/undo/redo/restore 任一），将分别以
`409 C_REVISION` / `409 C_GENERATION` 拒绝 —— **包括 undo 使 revision 数值重新相等的情形**（generation 单调）。

流程（`planner.rs`）：

1. 锁内克隆 `SceneStore`（含 revision/generation/历史）与当前模型选择，立即释放锁（provider 调用不持锁）；
2. system prompt = 场景 JSON + revision + generation + `apply` 工具 JSON Schema（含 `expected_generation`）；
3. provider：当前模型 `mock` → `MockProvider`；`deepseek/<model>` → `OpenAiCompatProvider::deepseek(key)`；
4. `collect_chat` → 取 `apply` 调用 → `CommandBatch::parse` → 在**克隆的 store** 上真实 `apply`（双 CAS + ops +
   校验）；缺工具调用/解析失败/预检失败把结构化 JSON 错误（含 `current_revision` 与 `current_generation`）回喂
   模型重试，最多 **3** 次；provider 传输错误不重试（`502 E_PROVIDER`）；3 次预检失败 → `422 E_PLAN_FAILED`；
5. 成功：`attempts`、`usage`（最后一次）、`usage_totals`（所有尝试累计 token）返回给 HTTP 层；
6. HTTP 层记录 usage：`requests += 1`、`attempts += 实际 provider 调用次数`、tokens 累加（成功/`E_PLAN_FAILED`/
   `E_PROVIDER` 都计；body 校验失败不计）。

**不修改**：场景、revision、generation、undo/redo、检查点、日志、产物文件。**唯一副作用**：`/api/usage` 计数
（与 `state.usage`）——这是 v2 的设计（见 §5.9）。`E_PLAN_FAILED`/`E_PROVIDER` 也计入 requests/attempts。

### 5.4 `POST /api/apply`

请求体（二选一，不可混用）：

```json
{"batch": {"expected_revision": 0, "expected_generation": 0, "dry_run": false, "ops": [...]}, "prompt": "可选"}
{"ops": [...], "expected_revision": 0, "expected_generation": 0, "dry_run": false, "prompt": "可选"}
```

- 顶层与批次允许字段：`expected_revision`、`expected_generation`、`dry_run`、`ops`（+ 顶层 `batch`/`prompt`）。
  未知字段 → `400 C_PARSE`；`ops` 非数组/超 256/op 形状错 → `400 C_PARSE`（逐 op 预检带 `op_index`；
  `CommandBatch::parse` 仍为最终权威）；`dry_run: true` → `400 E_DRY_RUN`；`expected_revision`/
  `expected_generation` 必须是非负整数（整数值浮点如 `3.0` 归一为整数；`null` 视为未提供）。
- 两者都可选：只给 `expected_revision`（P1 批）仍可用；只给 `expected_generation` 也可；都给时
  `SceneStore::apply` 按 `expected_revision` → `expected_generation` 顺序检查。

真实顺序（`StudioState::apply_batch`，全程持状态锁）：

1. **预检**：`store.apply(batch{dry_run:true})` —— 真实双 CAS + 逐 op + 最终校验（不落状态），得 preview 场景、
   语义 `diff`、would-be generation；CAS 失败 → `409 C_REVISION` / `C_GENERATION`（带 `current_revision`、
   `current_generation`、`path`），无副作用；op/校验失败 → `422 C_*`（无副作用）；
2. **提交前渲染**：`after` = preview 场景渲染；`before` 来源：
   - 尺寸未变且旧 `after.png` 存在 → 复用旧 `after.png`（**0 次额外渲染**，`before_rendered:false`）；
   - **尺寸改变**（`settings.width/height` 变化）→ 把**当前场景**以**新分辨率**（覆盖 settings 宽高）渲染成
     `_pending_before.png`（`before_rendered:true`、`resolution_changed:true`），保证 before/after 同尺寸；
   - 旧 `after.png` 缺失（初始渲染失败/被删）→ 用当前 store 场景按目标尺寸补渲染；
   然后 `nx_image_diff` 生成 diff 与指标。任何渲染/差异失败 → `500 E_RENDER` / `E_IMAGE_DIFF`，**提交前失败**，
   场景/revision/generation/undo/redo/日志/检查点/已有产物全部不变；
3. **提交**：`store.apply(batch{dry_run:false})` —— 双 CAS 复核、`revision+1`、`generation+1`、入 undo 栈、清
   redo 栈；
4. **产物落盘**：`before.png ← before 来源`、`after.png ← preview 渲染`、`diff.png ← 差异高亮`、
   `scene_after.json ← 新场景`（提交后若仅文件 swap 失败：`500 E_INTERNAL` 并说明场景已提交，见 §9）；
5. 计数、写 `apply` 审计日志（含 prompt 截断 160、generation、分辨率变化说明、`image_diff`）、返回。

响应 = `/api/state` 全部顶层字段 + `outcome` + 嵌套 `state` 副本：

```json
{
  "revision": 1, "generation": 1,
  "outcome": {
    "kind": "apply", "dry_run": false, "applied_ops": 3,
    "revision_before": 0, "revision_after": 1,
    "generation_before": 0, "generation_after": 1,
    "diff": {"revision_before":0,"revision_after":1,"version_changed":false,"settings_changed":false,"added_entities":[],"removed_entities":[],"changed_entities":["hero_cube","sun"],"added_materials":[],"removed_materials":[],"changed_materials":["ground"]},
    "resolution_changed": false, "before_rendered": false,
    "apply_ms": 2733.29, "tx_ms": 0.04, "render_ms": 2731.6,
    "image_diff": {"width":640,"height":360,"total_pixels":230400,"changed_pixels":74054,"changed_ratio":0.3214,"mean_abs_error":7.64,"max_abs_error":100,"bbox":{"x":0,"y":200,"width":640,"height":160},"threshold":8},
    "artifacts": {"before":"out/studio/before.png","after":"out/studio/after.png","diff":"out/studio/diff.png","scene_after":"out/studio/scene_after.json"}
  }
}
```

- `apply_ms` 为整个请求（预检+渲染+diff+落盘）；`tx_ms` 预检/事务；`render_ms` 渲染与 diff（分辨率变化含
  额外 before 渲染，约 2×）；`image_diff.threshold=8`；`bbox` 仅在 `changed_pixels>0` 时出现。
- `resolution_changed` / `before_rendered` 为 v2 新增；只改分辨率时内容相同 → `changed_pixels=0`、`diff.settings_changed=true`、
  实体/材质无变化（正常成功）。
- 空 `ops`：revision+1、generation+1、空 diff（`nx_commands` 语义）。
- `expected_generation` 冲突示例：`{"ops":[...],"expected_revision":2,"expected_generation":3}`（当前 gen 4）→
  `409 {"code":"C_GENERATION","path":"expected_generation","current_revision":2,"current_generation":4,...}`。

### 5.5 `POST /api/undo` 与 `POST /api/redo`

- 请求体可省略/忽略（前端发 `{}`）。`undo` 空栈 → `409 C_NO_UNDO`；`redo` 空栈 → `409 C_NO_REDO`（带
  `current_revision`、`current_generation`、hint）。
- 顺序（`navigate_history`）：先 `store.clone()` 上探测 undo/redo + 渲染恢复/重放场景 + 空 diff 高亮 + 可选
  可视变化（旧 `after.png` → 新 `after.png`，尺寸不同则省略）；再真实 `store.undo()/redo()`（revision 恢复为
  目标快照值、**generation+1**、redo↔undo 栈互换）→ 产物 `before==after==当前场景`、`diff.png` 空差异 →
  `scene_after.json` → 日志（undo：`warn`；redo：`info`）→ 返回 state + outcome。
- `outcome`（redo 与 undo 同形）：`{kind:"undo"|"redo", revision_before, revision_after, generation_before,
  generation_after, diff, render_ms, undo_depth, can_redo, undo_ms|redo_ms, image_diff?, artifacts}`；
  `diff` 为 `SceneStore::undo/redo` 返回的语义 diff（undo：旧→恢复；redo：当前→重放）；`image_diff` 为旧
  after→新 after 的可视变化（分辨率改变时省略）。
- 响应 = `/api/state` 顶层字段 + `outcome` + 嵌套 `state`。
- undo/redo 后 `before.png == after.png == 当前场景`（前端在 rev>0 撤销后视口切 After；rev==0 切 Before）。

### 5.6 `POST /api/checkpoint`

- 请求体可选：`{}` / 空 / `{"label":"..."}`（`label` 可省略/null；trim；≤120 字符；其它字段/类型 → 400
  `E_BAD_REQUEST`）。非法 JSON → 400 `E_BAD_JSON`。
- 行为：内存快照（`store.scene().clone()`）→ `id = cp-<N>`（N 单调递增、不复用；重启从 1 重新开始）；
  `label` 缺省为 `rev <R> · gen <G>`；容量 **64**，满时 FIFO 淘汰最早检查点（日志说明）；**不改变**
  scene/revision/generation/undo/redo/模型；追加 `checkpoint` 审计日志（带 `checkpoint` id）。
- 响应 **201**：顶层 state 字段 + `state` 嵌套副本 + `checkpoint: {id, label, revision, generation}`。

### 5.7 `POST /api/restore`

- 请求体：`{"id":"cp-N"}`（仅 `id`；缺失/空/类型错/未知字段 → 400 `E_BAD_REQUEST`）。
- 未知 id → `404 E_CHECKPOINT_NOT_FOUND`（`checkpoint`、`current_revision`、`current_generation`、hint）；
  状态/日志/检查点不变。
- 行为（`SceneStore::restore` 语义）：在 `store.clone()` 上探测（校验快照、得到新 revision = 当前+1、
  generation+1、恢复场景）→ 提交前渲染 restored 场景；`before` 来源同 apply（尺寸不同则当前场景按目标分辨率
  重渲染；否则复用旧 `after.png` 或补渲染）→ diff；真实 `restore(snapshot)`：内容取自快照、
  **revision = 当前 revision + 1**（不倒退/不复用快照编号）、**generation + 1**、清 redo、旧状态入 undo 栈
  （可 undo）→ 产物按提交式交换（before=旧/重渲染 before、after=restored、diff=before vs after）→
  `scene_after.json` → `restore` 日志 → 返回。
- 响应 **200**：顶层 state 字段 + 嵌套 `state` + `outcome`：
  `{kind:"restore", checkpoint:{id,label,revision,generation}, checkpoint_label, revision_before, revision_after,
  generation_before, generation_after, diff, resolution_changed, before_rendered, restore_ms, tx_ms, render_ms,
  image_diff, artifacts}`；`diff` 为恢复前→恢复后（`revision_before` → `revision_after`）；`checkpoint.revision`
  是快照当时的 revision（历史上），`revision_after` 是新 revision；`checkpoint_label` 为前端消息便利别名。
- 恢复后：`can_undo=true`、`can_redo=false`、`undo_depth` +1；对 restore 再 undo 回到恢复前内容，再 redo
  回到恢复后内容（均 generation+1、revision 恢复对应快照值），已实测。
- 检查点快照只是场景内容；restore 不删除检查点、不改它们的元数据。

### 5.8 产物不变量（`/files/*`）

| 时机 | `before.png` | `after.png` | `diff.png` | `scene_after.json` |
| --- | --- | --- | --- | --- |
| 启动 | 当前场景（rev R） | 当前场景（rev R） | 空差异高亮 | 当前场景（rev R） |
| apply（尺寸不变） | 上一 revision 场景（旧 `after.png`） | 新场景（R+1） | before vs after | 新场景（R+1） |
| apply（改分辨率） | 当前场景按**新尺寸**重渲染 | 新场景（新尺寸） | before vs after（同尺寸） | 新场景（R+1，新尺寸） |
| undo / redo | 当前（恢复/重放后）场景 | 同 before | 空差异高亮 | 当前场景（目标 revision） |
| restore | 恢复前场景（旧 `after.png`；尺寸不同则按目标尺寸重渲染） | 恢复后的场景（R+1） | before vs after | 恢复后的场景（新 revision） |

- 启动先清掉上次 `before/after/diff/scene_after.json` 与 `_pending*`，再渲染初始对。
- 每次 apply/undo/redo/restore 都**重渲染**（不是复用演示图）；渲染子进程 `--render-only` 内部调用
  `nx_bevy_render::render_scene_to_png`（一个进程一个 Bevy `App`），env 移除 `DEEPSEEK_API_KEY`。
- 本机实测：单次渲染约 2.6–2.8 s（640×360，RTX 3080 Ti / Vulkan）；启动 3–4 s；apply/undo/redo 约 2.6–2.8 s；
  restore 约 2.6 s；**改分辨率 apply 约 5.4 s**（before 重渲染 + after）；`--render-only` 27 帧。
- **改分辨率后 undo/redo**：目标场景尺寸与旧 `after.png` 不同 → 只渲染目标场景一次，`before==after==当前`；
  `outcome.image_diff` 省略（尺寸不可比）；`diff.png` 空差异高亮在目标尺寸。再次 apply/restore 时以当前
  `after.png`（新尺寸）为 before 复用。
- `/files/*` 缺失 → `404 E_NOT_FOUND` JSON（非占位 SVG）；先 apply/restore/undo/redo 或检查启动日志。

### 5.9 `GET /api/models`、`POST /api/model`、`GET /api/usage`

**模型目录**（静态、离线、确定性；顺序固定）：

| id | provider | model | status（mock 启动） | status（有 key 启动） | capabilities（advisory bool） |
| --- | --- | --- | --- | --- | --- |
| `mock` | `mock` | `nx-studio-mock` | `ready` | `ready` | streaming ✓ tools ✓ structured_output ✗ reasoning ✗ |
| `deepseek/deepseek-flash` | `deepseek` | `deepseek-flash` | `not_configured` + reason | `ready` | streaming ✓ tools ✓ structured_output ✗ reasoning ✗ |
| `deepseek/deepseek-v4-pro` | `deepseek` | `deepseek-v4-pro` | `not_configured` + reason | `ready` | streaming ✓ tools ✓ structured_output ✗ reasoning ✓ |
| `local/qwen2.5-0.5b-instruct` | `local-wgpu` | `qwen2.5-0.5b-instruct` | `interface_only` + reason | `interface_only` + reason | streaming ✗ tools ✗ structured_output ✗ reasoning ✗ |
| `local/deepseek-r1-distill-qwen-1.5b` | `local-wgpu` | `deepseek-r1-distill-qwen-1.5b` | `interface_only` + reason | `interface_only` + reason | streaming ✗ tools ✗ structured_output ✗ reasoning ✗ |

- `not_configured` 的 `reason`：未设置 `DEEPSEEK_API_KEY`（进程环境变量）；设置后启动服务器即可使用（运行中
  设置 env 需重启生效）。
- `interface_only` 的 `reason`：本地运行时仅接口占位（local-wgpu）：tokenizer/权重加载/推理内核/调度尚未实现，
  也未测试（用户明确本地暂不做测试）；当前不可切换。**本地模型仅接口占位、未实现、未测试。**
- `--model <custom>`（或 `NX_DEEPSEEK_MODEL` 非内置名）会追加 `deepseek/<custom>` 条目（有 key ready、无 key
  not_configured），并作为 live 默认 current。
- 响应：`{ "current": {id, provider, model, display_name?, status}, "models": [ {id, provider, model,
  display_name?, status, reason?, capabilities:{streaming,tools,structured_output,reasoning}} ] }`。
- **`GET /api/models?probe=1`**（可选扩展，默认**不**联网）：有 key 时用 `OpenAiCompatProvider::list_models()`
  （6 秒超时）探测 provider `/models`，把未知 id 追加为 `deepseek/<id>` ready 条目，并加
  `"probe": {"ok": true, "provider": "deepseek", "discovered": ["deepseek/...", ...]}`；无 key 或失败时
  `probe: {"ok": false, "error": "..."}`，静态目录不变。本次实测 discovered =
  `[deepseek/deepseek-flash, deepseek/deepseek-v4-pro]`。
- **`POST /api/model`** 请求 `{"id": "..."}`（仅 `id`）：
  - `ready` → 切换 `selected_model_id` 并返回与 `/api/models` 相同的 `{current, models}`（无 `probe`）；切换生效时
    追加 `model.switch` 日志；**不改** scene/revision/generation/undo/redo/检查点；同 id 为空操作（200、不写日志）。
  - 未知 id → `404 E_MODEL_NOT_FOUND`（`model`、hint 列出可用 id）。
  - 非 ready（DeepSeek 无 key / local 占位）→ `409 E_MODEL_NOT_READY`（`model`、`status`、`reason`、hint）。
  - 坏 body（缺失/空/非字符串/未知字段/超长/非对象）→ `400 E_BAD_REQUEST`。
  - 之后 `/api/prompt` 使用新模型；进行中的 prompt 用它开始时的选择快照；usage 累计不因切换清零。
- **`GET /api/usage`** 返回六个会话累计整数（`state.usage` 同值）：

  | 字段 | 含义 |
  | --- | --- |
  | `requests` | 到达规划器的 `/api/prompt` 请求数（成功/`E_PLAN_FAILED`/`E_PROVIDER` 都计；body 校验失败、405 不计） |
  | `attempts` | 实际 provider 调用次数（1 初始 + 重试；失败的那次 attempt 也计） |
  | `prompt_tokens` | 各 provider 响应 `Usage.input_tokens` 之和 |
  | `completion_tokens` | `Usage.output_tokens` 之和 |
  | `reasoning_tokens` | `Usage.reasoning_tokens` 之和 |
  | `cached_tokens` | `Usage.cached_input_tokens` 之和 |

  mock 请求计数、token 为 0；live 计真实 token（失败的尝试若已拿到 usage 也累计；流中断的尝试可能无 usage）；
  不持久化、重启清零、跨模型切换累计。

### 5.10 错误形状与状态码

```json
{"error": "expected generation 3, but the store is at generation 4", "code": "C_GENERATION", "path": "expected_generation", "hint": "...", "current_revision": 2, "current_generation": 4}
```

| HTTP | code | 触发 |
| --- | --- | --- |
| 400 | `E_BAD_JSON` | 请求体不是合法 JSON / UTF-8（含 apply/checkpoint/restore/model） |
| 400 | `E_BAD_REQUEST` | prompt 形状错；apply 混用 `batch` 与 `ops/expected_revision/expected_generation/dry_run`；prompt 类型/超长；checkpoint label 非法/超 120；restore/model 缺 id/多字段/空/超长；chunked |
| 400 | `C_PARSE` | 批次/op 形状错（未知 op/字段、ops 非数组/超 256、`expected_revision`/`expected_generation`/`dry_run` 类型、缺 ops、空 apply body）；逐 op 预检带 `op_index` |
| 400 | `E_DRY_RUN` | `/api/apply` 收到 `dry_run: true` |
| 404 | `E_NOT_FOUND` | 未知 API/静态/`/files/*`（含缺失 PNG） |
| 404 | `E_MODEL_NOT_FOUND` | `POST /api/model` 未知 id（`model`、hint） |
| 404 | `E_CHECKPOINT_NOT_FOUND` | `POST /api/restore` 未知 id（`checkpoint`、`current_revision`、`current_generation`） |
| 405 | `E_METHOD_NOT_ALLOWED` | 方法不符（带 `Allow`）；`OPTIONS` |
| 409 | `C_REVISION` / `C_GENERATION` / `C_NO_UNDO` / `C_NO_REDO` / `C_REVISION_OVERFLOW` | CAS 过期 / 空历史栈 / revision/generation 溢出；`C_*` 均带 `current_revision`、`current_generation` |
| 409 | `E_MODEL_NOT_READY` | 切换非 ready 模型（`model`、`status`、`reason`、hint） |
| 413 | `E_BODY_TOO_LARGE` | 请求体 > 64 KiB |
| 422 | `C_MISSING`/`C_EXISTS`/`C_ID`/`C_NO_CHANGES`/`C_NO_COMPONENT`/`C_FORBIDDEN_PATH`/`C_PATH_NOT_FOUND`/`C_VALIDATION`/`C_DESERIALIZE` | 命令执行/场景校验失败；`C_VALIDATION` 的 `details` 为 `[{code,message,path?,hint?}]`，`op_index` 由 `nx_commands` 归因；`set revision`/`version` → `C_FORBIDDEN_PATH`，`set generation` → `C_PATH_NOT_FOUND`（generation 是 store 本地量、不在场景 JSON 中，hint 说明） |
| 422 | `E_PLAN_FAILED` | 模型 3 次尝试都未给出可通过预检的批（`attempts`、`last_tool_result`、`details`、hint） |
| 500 | `E_ASSET_MISSING` | 静态白名单文件缺失 |
| 500 | `E_RENDER` / `E_IMAGE_DIFF` | 渲染子进程/差异计算失败（**提交前失败，状态不变**） |
| 500 | `E_INTERNAL` | 未预期错误；提交后产物 swap 失败（带说明）；provider 无法初始化 |
| 502 | `E_PROVIDER` | 真实 provider 调用失败（`provider`、`provider_code`、`provider_status?`、`retryable`、`attempts`；不含原始响应与 key） |

`CommandError.message` → `error`；`hint`/`path`/`op_index`/`details` 保留；命令类错误额外带 `current_revision`、
`current_generation`；405 带 `Allow`；404/405 的错误体 `{error, code, hint?}`。

### 5.11 与前端契约（P1 / v2 兼容）

- **mutating 端点响应**：`apply` / `undo` / `redo` / `restore` / `checkpoint` 都返回 **`/api/state` 的顶层字段**
  + **同内容嵌套 `state` 对象**；另带 `outcome`（apply/undo/redo/restore）或 `checkpoint`（checkpoint）。
  - P1 前端：`applyServerState(payload)` 读顶层字段（忽略 `state`/`outcome`）→ 兼容；
  - v2 前端（studio-web）：`apply`/`undo`/`redo` 读顶层 + `outcome`；`checkpoint` 读 `payload.checkpoint` +
    `payload.state`；`restore` 读 `payload.state ?? payload` + `payload.outcome` → 兼容。
- **`POST /api/prompt`**：P1 前端忽略新增的 `expected_generation`、`preview.generation_*`；v2 前端显示并使用。
- **`GET /api/state`**：P1 字段保留；v2 新增 `generation`/`can_redo`/`checkpoints`/`usage`/`model.id` 等；缺省时
  v2 前端有降级（`aux` 端点失败静默降级，仍可只读）。
- **`/api/scene`、`/api/models`、`/api/usage`、`/api/redo`、`/api/checkpoint`、`/api/restore`、`/api/model`** 为 v2
  新增；P1 前端不调用它们，无影响。
- **`checkpoint_label`**：restore `outcome` 额外带 `checkpoint_label`（v2 前端 `outcome.checkpoint_label ?? id` 用于
  消息展示）。
- 本次 v2 前端 E2E 针对 studio-web 的 v2 前端（`apps/studio/app.js` 2026-12-17 17:17 工作树版本）实测 58/58；
  前端仍在并行演进，若其选择器/文案变化，需同步 `scripts/browser-e2e.mjs`（后端契约不变）。

---

## 6. 真实引擎行为明细

### 6.1 场景 / 事务 / 历史

- 场景读入：`Scene::from_json_str` 校验（容忍 BOM）→ `SceneStore::new`（已校验）。`Store` 校验/事务/undo/redo/
  restore 全用 `nx_commands::SceneStore`，本 crate 不重写语义。
- `revision` 存在场景 JSON；`generation` 是 store 本地单调计数器（不写场景；重启从 0）。每次提交性操作
  （非 dry-run apply、restore、undo、redo）`generation+1`，永不回退/复用 → `expected_generation` 是严格 CAS。
- `apply` 检查顺序（`nx_commands`）：`expected_revision` → `expected_generation` → 溢出 → ops → 最终校验。
- `undo/redo` 恢复目标快照（含其 revision；数值可回退）；`restore` 采纳快照内容但 revision=当前+1、清 redo；
  三者 generation 均 +1。
- `undo_limit` 128（`set_undo_limit`）；redo 栈无单独上限；undo 后新 apply/restore 清 redo。
- 本 crate 只做 HTTP 适配：请求形状（`body.rs`）、`CommandError`→HTTP（`error.rs`）、`StudioState` 的日志/
  计数/产物/检查点/模型/usage。
- `CommandBatch` 一律经 `CommandBatch::parse` 构造/重建，只改公开字段 `expected_revision`/`expected_generation`/
  `dry_run`；不写结构体字面量，对 `nx_commands` 未来新增字段不敏感。

### 6.2 prompt / tool loop

- 选择：当前 `selected_model_id` → 目录条目 → `ready` 校验 → `ProviderMode`（mock 或 DeepSeek[key]）+ model。
  默认：启动有 key → `deepseek/<--model|NX_DEEPSEEK_MODEL|deepseek-flash>`；否则 `mock`。
- mock：`MockProvider::for_revision(R)` 流式 reasoning + 中文 text + 3 段 `ToolCallDelta` + `Finish(ToolCalls)`；
  参数为 `warm_light_batch.json`（`expected_revision` 对齐快照；`expected_generation` 由 planner 规范化注入）；
  批针对 `minimal_scene`（`sun`/`ground`/`hero_cube`）。mock 不发 `Usage`（token 0）。
- live：每次尝试新建 `OpenAiCompatProvider::deepseek(key)`（`reqwest` 客户端）；`ChatRequest{model, messages,
  tools:[apply], tool_choice: Auto}`；`collect_chat`；`reasoning_content` 不进入历史（`nx_llm_api` 约定）；
  `Usage` 计入 `usage_totals` 与最终 `usage`。
- 重试：最多 3 次；缺 `apply`/未知工具/`C_PARSE`/预检 `C_*` 以结构化 JSON 回喂
  （`ok:false, error:{code,message,path,hint,op_index}, current_revision, current_generation, hint`）；provider
  传输错误不重试。
- 预检在 `store.clone()` 上真实 `apply`：克隆携带相同 revision/generation/历史；**真实 store 完全不被 prompt 触碰**。
- 计时：`provider_ms` 各次 provider 流耗时之和；`plan_ms` 整个规划（含预检/响应组装）。

### 6.3 模型目录与切换

- 目录由 `Config`（启动时 key + `--model`）确定性构建（`models.rs`），无网络、无状态；`POST /api/model` 只校验
  并更新 `selected_model_id` + 写 `model.switch` 日志。
- 切换后 `GET /api/state.model`、`fixtures.provider`、prompt 响应 `model`、`/api/models.current` 一致反映新选择。
- 运行中不重新读取 env；`not_configured` → ready 需重启（带 key）。
- local 仅占位（`interface_only`），不参与 prompt；切它 → 409。

### 6.4 usage

- 见 §5.9 表。`GET /api/usage` 与 `state.usage` 同值；`/api/prompt` 每次到达规划器 +1 request、+attempts、
  +tokens（成功与失败均计）；body 校验失败不计。跨模型切换累计；重启清零；不落盘。

### 6.5 渲染与图像差异

- `render_via_subprocess`：`current_exe --render-only <scene> <png>` + `.env_remove("DEEPSEEK_API_KEY")`；
  成功需 PNG 非空；失败把子进程 stderr 尾部（700 字符）带入 `E_RENDER` 提示并写服务端 stderr，成功不转发
  Bevy 日志。子进程读场景 → `Scene::from_json_str` → `nx_bevy_render::render_scene_to_png`；退出码 2/3/4。
- 渲染失败（无 GPU、场景无相机等）→ `500 E_RENDER`，apply/restore/undo/redo 在提交前失败 → 状态不变；启动
  失败只记 `render.initial_failed` 警告，服务器仍启动（`/files/*` 404，之后操作会重试渲染并修复）。
- `nx_image_diff::diff_png_files(before, after, threshold=8, Some(diff))`；指标进 `outcome.image_diff` 与日志；
  `diff.png` 高亮图。
- 视觉无变化（如仅 `rename`）→ `changed_pixels=0`，仍成功、before/after 相同、`diff.png` 全暗。
- **改分辨率**：before 以新尺寸重渲染（见 §5.4/§5.8）；只改分辨率时内容逐像素相同 → `changed_pixels=0`、
  `settings_changed=true`；同时改内容则按新尺寸正常出差异。
- 仅支持 `nx_bevy_render` 可渲染场景（校验通过、有激活相机）；本 crate 不引入 wgpu 依赖。

---

## 7. 安全

- 只绑定 `127.0.0.1`；无鉴权/无 CORS/无 TLS（本机 Studio；任何本地进程可调 API，与 mock 相同，已文档化）。
- 密钥：只从启动时 `DEEPSEEK_API_KEY` 读取；`SensitiveKey` 的 `Debug` 输出 `<redacted>`；不写文件、不进日志/
  错误/响应/证据；渲染子进程 env 移除；模型目录 reason/note 不含 key；`E_PROVIDER` 不带 provider 原始响应。
- 请求日志只打印 `METHOD path → status (ms)`（不打印 prompt/响应/请求体/key）；错误不泄露堆栈；panic 被
  `catch_unwind` 捕获为 `500 E_INTERNAL`，锁中毒可恢复。
- 请求体 64 KiB（按 `Content-Length` 提前拒绝并有限 drain 1 MiB 以便客户端读 413）；头 16 KiB；`ops ≤ 256`；
  prompt ≤ 2000；checkpoint label ≤ 120；id ≤ 128；仅 `Content-Length`。
- 路径安全：静态/媒体仅白名单精确匹配，URL 片段从不拼进路径；`/files/../server.mjs`、`/server.mjs`、
  `/api/none` 均 404（有测试）。
- 实测：对 `out/studio` 全部文件扫描 `sk-[A-Za-z0-9_-]{20,}` → **0 命中**；live 服务 stdout/stderr 无 key；凭据
  提取只进会话 env 并立即从父进程移除（仅打印长度 35 与 `plausible=True` 自检）；live 服务器子进程继承后即
  清理会话 env。

---

## 8. 验证（本轮实际运行命令与结果）

环境：Windows 11 / PowerShell 5.1 / Rust 1.97.1 / Node v24.15.0 / Chrome 158 headless / RTX 3080 Ti。
所有验证结束后已停止 `nx-studio-server`；4180/4181 无监听、无残留进程；Chrome profile 已删除；`out/studio/verify/`
保留证据；key 扫描 0 命中。验证用前端为 studio-web 的 v2 前端（`apps/studio/app.js` 2026-12-17 17:17 工作树版本；
E2E 在该版本与其前一版 17:12 上均 58/58）。

### 8.1 单元测试（无需 GPU/网络）

```powershell
cd engine
cargo test -q -p nx_studio_server --lib
# running 94 tests ... test result: ok. 94 passed; 0 failed; 0 ignored
```

覆盖：CLI/env/端口/路径/密钥脱敏、`CommandError`→状态映射（含 `C_GENERATION`/`C_NO_REDO`/`C_REVISION_OVERFLOW`）、
新错误构造（model/checkpoint）、body 校验（apply 双 CAS 字段/整数值浮点/混合形状/`E_DRY_RUN`/`op_index`；
checkpoint/restore/model 形状）、prompt（generation 占位/工具 schema）、mock provider、planner（revision+generation
对齐、模型乱写值归一、dry_run 归一、预检重试/耗尽/provider 不重试、**多尝试 token 累计**、不触碰真实 store）、
models（目录/readiness/reason/selection/model_info/probe 无 key/merge）、usage 累计、state（启动日志/state_json/
scene_json/checkpoint 默认标签/FIFO 64/restore 未知 id/空历史 409/apply CAS 失败在渲染前/模型切换/usage）、
HTTP 真实回环（state/scene/usage/prompt/apply 坏批含 `C_GENERATION`/checkpoint/restore 错误/models/model 切换/
live 模型切换/静态/媒体 404/405/413/chunked/prompt 响应形状）。

### 8.2 mock 模式契约冒烟（171 条断言）

```powershell
# 终端 A（从 engine 目录，fresh server；脚本要求 rev0/generation0/0 检查点）
.\target\debug\nx-studio-server.exe --port 4180
# 终端 B
powershell -NoProfile -ExecutionPolicy Bypass -File crates\nx_studio_server\scripts\smoke.ps1 -Base http://127.0.0.1:4180 -EngineRoot .
# RESULT pass=171 fail=0
```

日志：`out/studio/verify/smoke-mock.log`。覆盖（全部通过）：

- **P1 回归**：静态/`/files/*` PNG/媒体头；`/api/state`；prompt（批/预览/plan/不改 scene/log）；apply（rev+1、
  diff/image_diff、日志、`scene_after.json`、before/after 不同）；rev+1 再次 prompt；undo（回退、light 恢复、
  产物 before==after、scene_after 还原）；空 undo 409；15 类坏批（`C_PARSE`+op_index、`E_BAD_REQUEST`、
  `E_DRY_RUN`、`C_REVISION`、`C_GENERATION`、`C_MISSING`、`C_VALIDATION`+details、`C_FORBIDDEN_PATH`×2、
  `C_PATH_NOT_FOUND`（set generation）、`E_BAD_JSON`、缺 body）且状态/日志/undo/usage 不变；中途失败原子回滚；
  405+Allow（P1+v2 全部路由）；404（含 `/files/../server.mjs`、`/api/nope`）；413（prompt/model）；chunked。
- **v2 scene/generation**：`GET /api/scene` 完整场景 + history + checkpoints；`POST /api/checkpoint` 空 body
  默认标签 `rev R · gen G`、`{label}` 自定义、201、state+checkpoint、rev/gen/undo 不变、日志追加；
  prompt 批带 `expected_revision`+`expected_generation`；**stale batch 证明**：prompt→apply→undo 使 revision 回到
  旧值后重放旧批 → `409 C_GENERATION`（`path=expected_generation`、`current_revision` 相等、
  `current_generation` 不等）且状态/日志不变；直接编辑 ops（`rename`+`set_transform`，带
  `expected_revision`/`expected_generation`）→ 200、rev+1/gen+1、`/api/scene` 反映新名称/变换、日志带 prompt+
  generation、`scene_after.json` 一致；`expected_generation` 直接冲突 → `409 C_GENERATION`。
- **v2 redo**：`POST /api/redo` → rev 恢复 + generation+1、`outcome.kind=redo`、语义 diff、可视 delta、before==after
  产物、`scene_after.json`、日志；空栈 → `409 C_NO_REDO` 且日志不变。
- **v2 checkpoint/restore**：cp-1/cp-2/cp-3 顺序与元数据；`restore cp-1` → revision 从当前+1（不是快照 rev1）、
  generation+1、内容=快照（Hero Cube/0.93/10000/ground 0.22）、`outcome.checkpoint`/`checkpoint_label`/
  `image_diff`/`diff`、undo_depth、can_undo/can_redo、redo 清空、日志带 checkpoint id、检查点列表不变；
  **restore 后 undo** → 恢复前场景（rev-1/gen+1/redo 可用）；**再 redo** → 恢复后快照（rev+1/gen+1/redo 清空）；
  未知 id → `404 E_CHECKPOINT_NOT_FOUND`；坏 body（empty/`{}`/空 id/数字/多余字段/数组、label 数字/未知字段/
  数组）→ 400；错误后 rev/gen/log/checkpoints/undo 不变。
- **v2 models**：`GET /api/models` → current mock + 5 条（mock ready；DeepSeek×2 `not_configured`+reason+capabilities；
  local×2 `interface_only`+reason+capabilities false）；`?probe=1` 无 key → `probe.ok=false`、列表不变；
  `POST /api/model` deepseek 无 key → `409 E_MODEL_NOT_READY`（not_configured+reason）；local →
  `409 E_MODEL_NOT_READY`（interface_only）；未知 → `404 E_MODEL_NOT_FOUND`；坏 body×6 → 400；失败不改
  selection/scene/rev/gen/log；`mock` 空操作 → 200 同形、不写日志；GET models 不改状态/日志。
- **v2 usage**：本 run 3 次 prompt（prompt1、prompt2、prompt3）→ `requests`/`attempts` 增量=3、tokens=0（mock）；
  state.usage == `/api/usage`；失败批不增加 usage。
- **v2 分辨率**：`set settings.width=1280, settings.height=360`（带 expected_revision/generation）→ 200、
  `resolution_changed=true`、`before_rendered=true`、`image_diff.total_pixels=460800`、`changed_pixels=0`（内容相同）、
  `diff.settings_changed=true`、无实体/材质变化；**before/after/diff PNG 均 1280×360**、before 与 after 哈希相等
  （before 按新尺寸重渲染成功）；`scene_after.json` 1280×360；日志提到 1280；**undo** → 640×360、`image_diff`
  省略（尺寸不可比）、产物 640×360 且 before==after；`scene_after.json` 640×360。
- **最终一致**：undo×3 回 rev0；generation 全程 12 次递增（gen0→+12）；rev0、undo_depth 0、can_undo false、
  can_redo true、3 检查点、原始场景、640×360 before==after、`scene_after.json` rev0、日志/usage 一致。

### 8.3 浏览器 E2E（v2 前端 × 真后端，58 条断言 + 5 张截图）

```powershell
# fresh mock server @4180 后
node crates\nx_studio_server\scripts\browser-e2e.mjs http://127.0.0.1:4180
# RESULT E2E pass=58 fail=0
# INFO timings: initial=1039ms prompt=1558ms apply_ui=3842ms undo_ui=3642ms redo_ui=3445ms restore_ui=3194ms
```

证据：`out/studio/verify/{e2e.log, e2e-result.json, e2e-pending.png, e2e-accepted.png, e2e-checkpoint.png,
e2e-restored.png, e2e-final.png}`。流程与覆盖：

- **加载**：`服务在线`、Minimal Scene、`rev 0`、`渲染: files`、`files/before.png`、场景事实；模型选择器 5 项
  （mock 启用；DeepSeek 两项 disabled + `not_configured`；local 两项 disabled + `interface_only`）；`MOCK` 徽标、
  `ready`、状态区 generation 0 / requests 0 / `mock/nx-studio-mock` / `nx_scene 校验` / `engine · Rust`；
  Scene 面板实体列表（Hero Cube/Steel Sphere/ground/sun）与 实体/材质/设置 页签；审核空态；按钮禁用。
- **提示→待审核**：`待审核`；`rev 0`/`rev 1`、`3 ops · apply`、op 摘要、Ember Cube；diff 摘要 `~ hero_cube/~ sun/
  ~ ground`；原始 batch 含 `expected_revision:0`/`expected_generation:0`/`dry_run:false`；`PLAN OPS` 与可展开
  JSON；transcript 计划含 `expected_revision=0`、`expected_generation=0`、`dry-run 预检通过`；状态 `待审核 1 批`/
  `requests1`/`attempts1`/`applies0`；检查点表单可用、history `undo 0 · redo 无 · checkpoint 0`。
- **接受**：rev1/`已接受`/After 图；review `已接受并应用 · revision 1`、`rev 0 → 1 · gen 0 → 1`、diff、像素变化、
  apply ms；transcript `已应用`/`已接受`；状态 generation 1/applies1/undos0、undo 启用 redo 禁用；history
  `已应用变更批`；Scene 面板刷新为 Ember Cube。
- **undo**：rev0/`已撤销`/Before 图/viewport before；review `已撤销 · 当前 revision 0`、`rev 1 → 0 · gen 1 → 2`；
  history `已撤销` + `undo 0 · redo 可重做`；redo 启用；状态 generation 2/undos1。
- **redo**：rev1/`已重做`/After 图/viewport after；review `已重做 · 当前 revision 1`、`rev 0 → 1 · gen 2 → 3`；
  history `已重做` + `undo 1 · redo 无`；Snapshot 面板 Ember Cube；redo 禁用。
- **检查点（UI）**：再 undo 到 rev0/gen4；输入 `e2e-checkpoint` 点「创建检查点」→ `cp-1 · rev 0 · gen 4` 列表、
  history `undo 0 · redo 可重做 · checkpoint 1`、transcript `已创建检查点 e2e-checkpoint（cp-1 · rev 0 / gen 4）`、
  恢复按钮启用；`/api/scene` 也列出 cp-1（rev0/gen4/label），rev/gen 未变。
- **提示 #2 + 接受**：待审核批 `expected_revision:0` + `expected_generation:4`；接受 → rev1/gen5、`undo 1 · redo 无 ·
  checkpoint 1`、恢复按钮启用。
- **restore（UI）**：点 cp-1「恢复」→ rev2/`已恢复`/After 图；review `已恢复检查点 · revision 2`、`e2e-checkpoint`、
  `rev 1 → 2 · gen 5 → 6`、diff、像素变化；transcript `已恢复到检查点 e2e-checkpoint（cp-1）`、`revision 1 → 2`；
  history `已恢复检查点` + `undo 2 · redo 无 · checkpoint 1`；状态 generation 6 / undos2；Scene 面板回到
  Hero Cube（原始场景）。
- **restore 后 undo**：rev1/`已撤销`、`rev 2 → 1 · gen 6 → 7`、Ember Cube（暖场景）、redo 启用、history
  `undo 1 · redo 可重做`。
- **再 redo**：rev2/`已重做`、`rev 1 → 2 · gen 7 → 8`、Hero Cube（恢复后快照）、redo 禁用、history `undo 2 · redo 无`。
- **清理+刷新**：API undo×2 → rev0/gen10；点刷新 → UI rev0、`undo 0 · redo 可重做 · checkpoint 1`、Hero Cube、
  当前帧加载。
- **服务端一致性**：state rev0/gen10、can_undo false/can_redo true；metrics `applies=2, undos=5, redos=2,
  restores=1`；日志事件含 apply/undo/redo/checkpoint/restore；checkpoints=[cp-1 e2e-checkpoint rev0/gen4]；
  usage `requests=2, attempts=2`, tokens 0；`/api/scene` rev0/gen10、Hero Cube、can_undo false/can_redo true、1 checkpoint。
- **JS 健康**：无未捕获异常、无 console error。

### 8.4 真实 DeepSeek v2 验证（live 模式，38 条断言，全部通过）

```powershell
# 按 §2.3：key 只进启动子进程 env；banner 显示 live — 当前模型 deepseek/deepseek-flash
cd engine
.\target\debug\nx-studio-server.exe --port 4181
# 另开终端（脚本不接触 key）：
powershell -NoProfile -ExecutionPolicy Bypass -File crates\nx_studio_server\scripts\live.ps1 -Base http://127.0.0.1:4181 -EngineRoot .
# RESULT LIVE v2 pass=38 fail=0
```

证据：`out/studio/verify/live-*.json`（state/models/models-probe/prompt-flash/apply-flash/scene-after-flash/undo/
redo/checkpoint/model-switch/prompt-v4/apply-v4/scene-after-v4/restore/undo-after-restore/redo-after-restore/
model-switch-mock/prompt-mock/model-switch-flash/usage/final-state）与 `live-run.log`。**无 key**。

| 阶段 | 实测结果 |
| --- | --- |
| 启动 | `Mode live — 当前模型 deepseek/deepseek-flash`；`Models mock(ready) · deepseek/deepseek-flash(ready) · deepseek/deepseek-v4-pro(ready) · local/*(interface_only)`；state rev0/gen0、can_undo false/can_redo false |
| `GET /api/models` | current `deepseek/deepseek-flash`、ready；flash/v4-pro ready（无 reason）、mock ready、local interface_only+reason；5 条内置条目 |
| `GET /api/models?probe=1` | **probe.ok=true；discovered = `[deepseek/deepseek-flash, deepseek/deepseek-v4-pro]`**（真实 provider `/models`）；列表仍含 current/models |
| **flash prompt** | `model=deepseek-flash`、**attempts=1**、`provider_ms=1126.35`、`plan_ms=1127.31`（HTTP 1501 ms）；ops `[set_light, set_material, rename]`；usage in/out/reasoning = 2874/341/173；批 `expected_revision=0` + `expected_generation=0`、`dry_run=false`；preview rev 0→1 / gen 0→1；prompt 不改 rev/gen/log（usage requests 1、attempts 1） |
| **flash apply** | rev **0→1**、gen **0→1**、`applied_ops=3`、`apply_ms=2733.29`、`render_ms=2731.6`；changed `[hero_cube, sun]`；**image_diff `changed_pixels=74054/230400 (32.141%)`、`mean_abs_error=7.6398`、`max_abs_error=100`、threshold 8**；暖场景 `hero=Ember Cube`、`sun=[1.0, 0.74, 0.48]`、`intensity=10000`、ground base `[0.34, 0.26, 0.18, 1]` |
| undo / redo | undo → rev0/gen2、can_redo true、image_diff 可视 delta >0；redo → rev1/gen3、内容=暖场景（entities/materials/settings 全等）、redo 清空、image_diff >0 |
| checkpoint | cp-1 `live-checkpoint` @ rev1/gen3；201；rev/gen/checkpoint 列表不变；`cp-1` 快照 hero=Ember Cube、sun=[1,0.74,0.48] |
| **切 v4-pro** | `POST /api/model deepseek/deepseek-v4-pro` → 200 current v4-pro ready；state model=deepseek/deepseek-v4-pro；rev1/gen3/检查点不变；日志 +1 `model.switch`（provider deepseek） |
| **v4 prompt** | `model=deepseek-v4-pro`、**attempts=1**、`provider_ms=3747.87`、`plan_ms=3748.9`；ops `[set_light, rename]`；usage in/out/reasoning = 2938/306/154；批 `expected_revision=1` + `expected_generation=3`、`dry_run=false` |
| **v4 apply** | rev **1→2**、gen **3→4**、`apply_ms=2636.7`、`render_ms=2635.11`；changed `[hero_cube, sun]`；**image_diff `changed_pixels=75154/230400 (32.619%)`、`mean_abs_error=11.6293`、`max_abs_error=130`**；冷场景 `hero=Frost Cube`、`sun=[0.45, 0.65, 1.0]` |
| **restore cp-1** | rev **2→3**（当前+1，不是快照 rev1）、gen **4→5**、`restore_ms=2605.57`、`render_ms=2603.96`；`outcome.checkpoint=cp-1`、`checkpoint_label=live-checkpoint`、`image_diff=75154/230400 (32.619%)`；**恢复后场景 entities/materials/settings 与 cp-1 快照全等**；can_undo true/can_redo false/undo_depth 3 |
| restore 后 undo/redo | undo → rev2/gen6，内容=v4 冷场景、redo 可用；redo → rev3/gen7，内容=cp-1 快照、redo 清空 |
| 清理 | undo×3 → rev2/gen8、rev1/gen9、rev0/gen10；原始场景（Hero Cube、sun 0.93/10000）；can_undo false/can_redo true；cp-1 保留 |
| **切 mock + mock prompt** | `POST /api/model mock` → 200 current mock、state provider mock；mock prompt → 200、`model=mock/nx-studio-mock`、批 `expected_revision=0` + `expected_generation=10`、3 ops、**不 apply**；rev0/gen10/log 不变，usage requests=3；切回 `deepseek/deepseek-flash` → 200 ready |
| 模型切换副作用 | 3 次 `model.switch` 日志；全程 rev0/gen10（最终）、检查点仍 1 个；未改 scene/undo |
| **usage** | `requests=3, attempts=3`（= flash 1 + v4 1 + mock 1），`prompt_tokens=5812, completion_tokens=647, reasoning_tokens=327, cached_tokens=0`；state.usage == `/api/usage` |
| 最终 | state rev0/gen10、model flash、checkpoints 1、原场景；`/api/scene` 同；`scene_after.json` rev0/Hero Cube/0.93/10000/640×360；日志含 apply/undo/redo/checkpoint/restore/model.switch |

> 本轮 live 共 3 次 prompt（2 次真实 DeepSeek：flash、v4-pro；1 次 mock），每次 1 attempt、无重试/无自动重发付费请求。
> 只把 key 放进服务器子进程环境（提取后即从会话移除）；key 只打印过长度 35；`out/studio` 全文件扫描
> `sk-[A-Za-z0-9_-]{20,}` → 0 命中；服务端 stdout/stderr、证据 JSON/日志均无 key。

### 8.5 边界/错误路径

| 场景 | 实测结果 |
| --- | --- |
| 改分辨率（成功路径） | 见 §8.2：apply 200、before 按 1280×360 重渲染、before/after/diff 均 1280×360、changed_pixels 0；undo 回 640×360 |
| `--render-only`（P1 实测） | exit 0；`rendered 640x360 scene in 27 frames -> out/studio/_probe.png`（81824 bytes） |
| 端口占用（P1 实测） | 第二实例 exit 1；`[studio] 无法监听 http://127.0.0.1:4180：端口已被占用（EADDRINUSE）…` |
| 自定义 `--scene` 去 `sun` + mock 批（P1 实测；v2 代码路径相同） | prompt → `422 E_PLAN_FAILED`，attempts=3，`last_tool_result.error.code=C_MISSING`；rev/gen/log 不变 |
| 场景文件 BOM（P1 实测） | `--scene` 容忍 UTF-8 BOM；坏 JSON → 启动前 exit 2 并报 `E00x` |
| `set revision` / `version` | `422 C_FORBIDDEN_PATH`，op_index 0 |
| `set generation` | `422 C_PATH_NOT_FOUND`（generation 不在场景 JSON；hint 说明 revision/version 由事务系统管理） |
| 坏批（未知 op/字段/混合形状/坏 generation 类型/dry_run/空 body/坏 JSON） | 400 `C_PARSE`/`E_BAD_REQUEST`/`E_DRY_RUN`/`E_BAD_JSON`，结构化、状态不变（见 §8.2） |

### 8.6 清理

- 验证后：`Get-NetTCPConnection -LocalPort 4180,4181 -State Listen` → 无；无 `nx-studio-server` 进程；无我们启动的
  headless Chrome/profile 残留；`out/studio` 临时日志/`_unit_tests` 已清理，仅保留当前产物、`verify/` 证据与
  lead 的 `start-studio.*`/`_lead_server.*` 文件（非本 crate 生成，未动）。

---

## 9. 已知限制

1. **无鉴权/权限档**：仅 `127.0.0.1`、无 token；任何本地进程可 `POST /api/apply` 等。`requires_review` 恒 true；
   自动执行档未实现。未来由 Gateway 承担鉴权/预算/限流/审计。
2. **状态/历史/检查点/usage 全内存**：重启回到 `--scene`（rev 取文件值、gen 0），清空 undo/redo/日志/检查点/usage；
   不持久化检查点（`cp-N` 重启从 1 重新开始）；`scene_after.json` 只是输出副本，不自动作为下次启动场景（手工
   `--scene out/studio/scene_after.json` 可看内容但 rev 从文件值、undo 栈空）。
3. **单场景、单进程**：无多场景/项目切换、无多用户协同；apply/undo/redo/restore 持状态锁贯穿渲染
   （约 2.7 s；改分辨率 apply 约 5.4 s），期间 `GET /api/state` 等待（前端 busy 时不轮询）；prompt 在 provider
   调用期间不持锁，但用量记录会短暂持锁；并发 apply 被串行化，后到的通常 CAS 409。模型切换/检查点也短暂持锁。
4. **prompt 非流式**：一次性返回 `plan` + `tool_call`（前端逐条回放）；无 SSE/WS；无上下文选择/预算/速率限制；
   system prompt 携带完整场景 JSON；mock 批只针对 `minimal_scene`（自定义场景若缺 `sun`/`ground`/`hero_cube`
   会 3 次后 `422 E_PLAN_FAILED`；真实 provider 会按嵌入场景适配）。
5. **模型 readiness 来自启动时 env**：运行中把 `DEEPSEEK_API_KEY` 加进环境不会让条目变 ready（需重启）；`--model`
   指向内置两项之外的模型会作为额外 `deepseek/<model>` ready 条目（未针对该名字做可用性预检，prompt 失败会是
   `502 E_PROVIDER`）；`?probe=1` 需网络、6 秒超时、默认不调用；local 占位**仅接口、未实现、未测试**（用户明确
   本地暂不做测试），切它永远 409 `E_MODEL_NOT_READY`；目录 `capabilities` 为 advisory bool（`deepseek-v4-pro`
   的 reasoning 标 true 为目录声明，不改变调用参数）。
6. **usage 统计口径**：见 §5.9；tokens 以 provider 返回的 `Usage` 为准（mock 0；失败/流中断的尝试可能无 usage
   可计）；`requests` 含失败规划；不持久化、跨模型累计、重启清零；无费用估算（未来 Gateway 可加价目）。
7. **渲染依赖 GPU/wgpu 与可渲染场景**：无 GPU/无激活相机 → `E_RENDER`；启动渲染失败服务器仍启动、`/files/*` 404、
   之后操作重试渲染；渲染不可取消（杀掉服务器时子进程可能短暂残留）；高分辨率场景更慢；改分辨率 apply 需 2 次
   渲染；undo/redo 一次 1 次渲染；restore 通常 1 次（尺寸变化时 2 次）。
8. **改分辨率后的历史产物**：undo/redo 目标尺寸与旧 `after.png` 不同 → `outcome.image_diff` 省略（不可比），
   `diff.png` 为当前尺寸的空差异；restore 若目标尺寸不同 → before 按目标尺寸重渲染（`before_rendered=true`）。
   分辨率变化只记录 `settings_changed`；`before.png` 是"当前场景按新尺寸重渲染"（不是旧图），这是保证同尺寸 diff
   的代价（文档化）。
9. **检查点细节**：只存场景内容快照（不含选中的模型/usage/日志）；容量 64 FIFO（满时淘汰最早，日志说明）；
   未做检查点删除/重命名/持久化；restore 未知 id 404；restore 快照若被外部篡改不会发生（内存对象）；`cp-N`
   不复用但重启重置；restore 会清空 redo。
10. **`/files/*` 缺失返回 404 JSON**（按 P1 要求；正常启动/操作都会生成）；**省略 `media`**（前端降级为 `files`；
    真实来源在响应头）；**前端硬编码/文案**（MOCK 徽标等）由 studio-web 的 v2 前端自行处理，本后端不覆盖；
    `browser-e2e.mjs` 的断言依赖该前端当前的选择器/文案，前端演进后需同步（后端契约不变）。
11. **HTTP 细节**：HTTP/1.1、每连接一请求（`Connection: close`）、仅 `Content-Length`（拒绝 chunked）、无压缩/
    keep-alive/TLS/CORS；64 KiB 请求体；`GET /api/models?probe=1` 是唯一可触发外网请求的 GET（6 秒超时）。
12. **错误/状态边界**：提交后仅产物 swap 失败会返回 `500 E_INTERNAL` 但状态已前进（带说明、日志
    `artifacts.write_failed`）；其它失败（CAS/校验/渲染/diff/模型/检查点）均不改状态。`C_GENERATION`、
    `C_REVISION_OVERFLOW`、`C_NO_REDO` 已映射 409。`E_PROVIDER` 不重试；`E_PLAN_FAILED` 的 `last_tool_result`
    为最后一次结构化反馈。
13. **`set` 语义**：跟随 `nx_commands`（schema-aware；可写被省略的可选/默认字段；不创建新的 map 条目/实体，新建
    用 `spawn` 或替换整张映射）；prompt 文案沿用 "path must already exist" 的旧描述（无害偏差）；`set revision`/
    `version` 禁止，`set generation` 为 `C_PATH_NOT_FOUND`（generation 不是场景字段）。
14. **序列化**：`/api/scene`、batch JSON、`scene_after.json` 经字符串序列化器输出 f32 短表示（`0.8`/`0.62`）；
    `state.scene_summary.light` 四舍五入 6 位；`outcome.image_diff` 为 f64 指标。`scene_after.json` 由
    `nx_scene` 序列化（canonical pretty，无 BOM）。
15. **未做**：redo/undo/checkpoint 持久化、检查点删除/重命名、多场景/项目、流式 prompt、自动执行权限档、
    文件级 diff、评测/测试面板、GPU/耗时深度指标、本地 wgpu 推理（仅接口占位，未实现/未测试）、`/models` 结果
    缓存、价格/费用估算、审批评论、拒绝审计（拒绝只在浏览器发生）。

---

## 10. 与未来 Gateway 的关系

- 本服务是**本机引擎侧执行端**：持有 `SceneStore`、渲染器、检查点与（当前）`DEEPSEEK_API_KEY` 环境变量。
  v2 已把 generation 严格 CAS、模型目录/切换、检查点/恢复、usage 计数纳入契约；Gateway 可在此之上负责：
  凭据保管/轮换（不把 key 交给本服务，而由 Gateway 代理 provider 调用或下发短时 token）、多模型目录与
  `/models` 发现、预算/限流/费用账本（基于 `/api/usage` 或自身计量）、身份与权限档（决定 `requires_review`
  是否可自动执行）、多客户端/会话、SSE/WS 流式、检查点与历史的持久化/共享。
- 接入方式：Gateway 可设置 `DEEPSEEK_API_KEY` 或在 `planner.rs` 替换 provider 构造（`run_prompt_loop` 接受任意
  `ProviderAdapter`；`models.rs` 的目录是静态构建，可替换为 Gateway 下发目录）；在本服务前加鉴权/路由，保留
  11 个 API + 3 个 `/files/*`；`state`/`scene`/`models`/`usage`/`outcome`/`error` 形状稳定，可继续作为 Studio 契约。
- 后续增量：`/api/stream`、`/api/validate`、`/api/eval`、检查点持久化与 `DELETE /api/checkpoint`、`expected_generation`
  已接入（P1 遗留限制已解决）、本地 `nx_llm_local` 运行时接入（当前仅目录占位）。
- 本 crate 不依赖 Bevy runtime/App 启动：服务器进程不创建 Bevy `App`，只在 `--render-only` 子进程调用
  `nx_bevy_render`；删掉 Studio/本 crate 不影响引擎本体构建。

---

## 11. 排查速查 & 证据索引

| 现象 | 原因 / 处理 |
| --- | --- |
| 启动报 `EADDRINUSE` | 端口被占（默认 4180；4173 是别家服务）；`--port 4181` |
| `GET /api/state` 渲染期间无响应 | apply/undo/redo/restore 持锁渲染约 2.7 s（改分辨率 apply 约 5.4 s）；等待即可；prompt 不持锁 |
| `/files/*` 404 | 初始渲染失败（看 `render.initial_failed` 与 stderr）；执行一次 apply/restore/undo/redo 重渲染；确认 GPU |
| mock 提示 `422 E_PLAN_FAILED` | 自定义 `--scene` 不含 `sun`/`ground`/`hero_cube`；换回 `minimal_scene` 或设置 key |
| `502 E_PROVIDER` | 模型不可用/key 无效/网络/模型名；`GET /api/models` 看 readiness；`POST /api/model` 切 mock 重试 |
| `409 C_GENERATION` | 待审核批/直接编辑的 generation 已过期（apply/undo/redo/restore 都会推进）；刷新 `/api/scene` 取新 rev+gen 重试 |
| `409 C_REVISION` | revision 已变；同上 |
| `409 E_MODEL_NOT_READY` | 目标模型 not_configured（无 key）或 interface_only（local 占位）；看 `reason` |
| `404 E_CHECKPOINT_NOT_FOUND` | 检查点 id 不存在（重启会清空；id 只在当前进程有效）；`GET /api/scene` 看列表 |
| `409 C_NO_REDO` / `C_NO_UNDO` | redo/undo 栈空；apply 会清 redo |
| `set generation` 报 `C_PATH_NOT_FOUND` | 正常：generation 不在场景 JSON；由 `expected_generation` CAS 管理 |
| 前端显示 `渲染: files` / "无来源元数据" | 预期：真实后端省略 `media`（见 §5.1/§9.10） |
| 改分辨率 apply 变慢 | 正常：before 按新尺寸重渲染（`before_rendered=true`、`resolution_changed=true`） |
| 前端仍显示旧文案/选择器变化 | 前端由 studio-web 维护；后端契约见 §5；若 E2E 选择器失效需同步 `scripts/browser-e2e.mjs` |
| `smoke.ps1` 报 "starts at revision 0" 或 cp-1 不存在 | 必须用 fresh server（重启后重跑）；`browser-e2e.mjs` 同理 |

**证据索引**（`engine/out/studio/verify/`）：

- mock 冒烟：`smoke-mock.log`（171/171）。
- 浏览器 E2E：`e2e.log`、`e2e-result.json`、`e2e-pending.png`、`e2e-accepted.png`、`e2e-checkpoint.png`、
  `e2e-restored.png`、`e2e-final.png`（58/58；v2 前端）。
- 真实 DeepSeek v2：`live-run.log`、`live-state-before.json`、`live-models.json`、`live-models-probe.json`、
  `live-prompt-flash.json`、`live-apply-flash.json`、`live-scene-after-flash.json`、`live-undo.json`、
  `live-redo.json`、`live-checkpoint.json`、`live-model-switch.json`、`live-prompt-v4.json`、`live-apply-v4.json`、
  `live-scene-after-v4.json`、`live-restore.json`、`live-undo-after-restore.json`、`live-redo-after-restore.json`、
  `live-model-switch-mock.json`、`live-prompt-mock.json`、`live-model-switch-flash.json`、`live-usage.json`、
  `live-final-state.json`（38/38；flash + v4-pro + mock）。
- 运行产物：`engine/out/studio/{before,after,diff}.png`、`scene_after.json`。
- 测试命令：`cargo test -q -p nx_studio_server --lib`（94/94）；脚本见 §8。
