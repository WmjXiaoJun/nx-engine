# nx_studio_server — Studio 的真实引擎后端（`nx-studio-server`）

把 `engine/apps/studio/` 的四区前端从 `apps/studio/server.mjs` 的 mock API 接到真实引擎：
真 `SceneStore` 事务 / CAS / 校验 / undo、真 LLM provider（DeepSeek 或离线 mock）、
真无头渲染（`nx_bevy_render`）与图像差异（`nx_image_diff`）。

> **前端未改**：`apps/studio/` 的 `index.html` / `style.css` / `app.js` 一行未动。
> 端点、请求体、JSON 字段以 `apps/studio/README.md` §6 与 `app.js` 实际读取为准；
> 这里保持同样端点与字段（`media` 缺省降级，见 §3.1；`/files/*` 缺失改为 404 JSON，见 §3.5）。
>
> **源码边界**：只新增 `engine/crates/nx_studio_server/**`（本 crate、脚本、本 README），
> 运行产物只写 `engine/out/studio/**`；未改 `apps/studio` 与任何其它 crate。
> 新增 crate 由 workspace 的 `crates/*` 自动纳入；`Cargo.lock` 中的 `nx_studio_server` 条目已由并行
> 提交带入（当前工作树 `git status` 只显示未跟踪的 `crates/nx_studio_server/` 与另一 teammate 的
> `crates/nx_gguf/`）。未引入新的外部依赖（`tokio`/`serde`/`async-trait`/`futures-util` 均已在
> `nx_demo` 使用），HTTP 层是 std-only 的 HTTP/1.1 小服务器。

---

## 1. 文件清单

| 路径 | 作用 |
| --- | --- |
| `src/main.rs` | 二进制入口：CLI、`--render-only` 子进程模式、加载场景、绑定、启动 |
| `src/config.rs` | CLI/env 解析、路径解析（相对 engine 根）、`SensitiveKey`（`Debug` 脱敏）、常量 |
| `src/error.rs` | `StudioError` + `CommandError` → HTTP 状态映射（`C_*` / `E_*`） |
| `src/body.rs` | `/api/prompt` 与 `/api/apply` 请求体校验（`CommandBatch::parse` 为 op 形状唯一权威） |
| `src/prompt.rs` | system prompt、`apply` 工具 JSON Schema（与 `nx_demo` 同契约）、op 中文描述 |
| `src/mock_provider.rs` | 离线 `ProviderAdapter`：流式发出 `apply` 工具调用（`warm_light_batch.json`，`expected_revision` 自动对齐快照） |
| `src/planner.rs` | provider 选择 + 审核门控 tool loop（克隆 store 上 dry-run 预检、结构化错误回喂、最多 3 次） |
| `src/media.rs` | 渲染子进程、场景 JSON 写盘、copy、`nx_image_diff`、错误输出裁剪 |
| `src/state.rs` | `StudioState`：`SceneStore`、审计日志、指标、`apply`/`undo` 编排、产物不变量、启动渲染 |
| `src/server.rs` | std-only HTTP/1.1 解析/路由/响应、静态与 `/files/*`、`/api/*` 处理、prompt 响应组装 |
| `scripts/smoke.ps1` | mock 模式契约冒烟（74 条断言，依赖已启动的服务器） |
| `scripts/live.ps1` | 真实 DeepSeek 验证：prompt → apply → 渲染/diff → undo（17 条断言，保存证据 JSON） |
| `scripts/browser-e2e.mjs` | headless Chrome（CDP，零 npm 依赖）驱动未改前端走完整流程（29 条断言 + 截图） |
| `README.md` | 本文档 |

运行时产物（`--out-dir` 默认 `engine/out/studio`）：`before.png` / `after.png` / `diff.png` /
`scene_after.json`，以及测试证据 `verify/`（见 §7）。

---

## 2. 快速开始

环境：Windows + Rust 1.97.1（`engine/` 内 rustup override 自动生效）、Bevy 0.20.1 已可构建；
真实 provider 模式需要 `DEEPSEEK_API_KEY`；渲染需要可用的 wgpu 适配器（本机实测 NVIDIA RTX 3080 Ti / Vulkan）。

### 2.1 构建与运行（mock 模式，无需任何 key）

```powershell
cd engine
cargo build -p nx_studio_server --bin nx-studio-server          # 仅 debug；不跑 release
.\target\debug\nx-studio-server.exe --port 4180
# 或： cargo run -p nx_studio_server --bin nx-studio-server -- --port 4180
```

启动输出（实测）：

```text
  NX Studio · engine server (nx-studio-server 0.1.0)
  ────────────────────────────────────────────────────────────
  URL      http://127.0.0.1:4180
  Mode     mock — 未设置 DEEPSEEK_API_KEY，离线 mock 规划器（nx-studio-mock）
  Scene    examples/nx/minimal_scene.json（revision 0，5 实体 / 3 材质）
  Static   apps/studio
  Out      out/studio（before.png / after.png / diff.png / scene_after.json）
  ...
```

- 打开 `http://127.0.0.1:4180/`（四区页面；`GET /` 来自 `apps/studio`）。
- 启动时先在子进程渲染初始 `before/after/diff`（本机约 3–4 s），随后打印 banner 并开始受理；
  期间 TCP 已绑定（请求会排队到 banner 之后）。
- 停止：`Ctrl+C`（或 `Stop-Process -Id <pid>`）。无后台进程残留。
- `--port` 优先于环境变量 `PORT`；默认 **4180**（**刻意避开 4173**——本机 4173 被无关的
  openmotion 服务占用，见 `apps/studio/README.md` §8）。端口被占用时明确报
  `EADDRINUSE` 并退出 1，提示换端口。
- 仅绑定 `127.0.0.1`（固定，不提供 `--host`；无鉴权，不要暴露）。

### 2.2 CLI 与 env

```text
nx-studio-server [--port <1-65535>] [--scene <path>] [--static-dir <dir>]
                 [--out-dir <dir>] [--model <id>] [-h|--help]
```

| 选项 / env | 默认 | 说明 |
| --- | --- | --- |
| `--port` / `PORT` | `4180` | 监听端口；`--port` 优先 |
| `--scene` | `examples/nx/minimal_scene.json` | 初始场景 JSON；相对路径先按 cwd、再按 engine 根解析 |
| `--static-dir` | `engine/apps/studio` | `index.html` / `style.css` / `app.js` 所在目录 |
| `--out-dir` | `engine/out/studio` | 渲染与审计产物目录（`before/after/diff.png`、`scene_after.json`） |
| `--model` / `NX_DEEPSEEK_MODEL` | `deepseek-flash` | live 模式的模型 id；`--model` 优先 |
| `DEEPSEEK_API_KEY` | 未设置/空 → mock | 非空 → `OpenAiCompatProvider::deepseek(key)`；密钥**不打印、不落盘** |
| 隐藏子模式 | — | `nx-studio-server --render-only <scene.json> <out.png>`：渲染单场景后退出（内部使用） |

默认路径按编译时 `CARGO_MANIFEST_DIR/../..`（engine 根）解析，因此在任意 cwd 运行
`target\debug\nx-studio-server.exe` 都能找到 `apps/studio`、`examples/nx` 与 `out/studio`。

### 2.3 真实 DeepSeek 模式（可选）

`DEEPSEEK_API_KEY` 非空即走真实 provider；模型默认 `deepseek-flash`（`NX_DEEPSEEK_MODEL` 或
`--model` 可覆盖；2026-12-15 官方模型名为 `deepseek-flash` / `deepseek-v4-pro`，本次实测
`deepseek-flash`）。

**密钥安全做法**（实测时使用；只进子进程环境，不打印、不写文件、不进日志）：

```powershell
# 1) 从 DSH 凭据文件提取到当前 PowerShell 会话（不打印值）
$raw = Get-Content 'C:\Users\Administrator\.dsh\.credentials.yaml' -Raw
$m = [regex]::Match($raw, '(?m)^[ \t]*DEEPSEEK_API_KEY:[ \t]*(.+?)[ \t]*\r?$')
if (-not $m.Success) { throw 'DEEPSEEK_API_KEY not found in refs' }
$env:DEEPSEEK_API_KEY = $m.Groups[1].Value.Trim().Trim('"').Trim("'")
$raw = $null; $m = $null

# 2) 从 engine 目录启动（子进程继承环境变量；banner 只显示 live/deepseek-flash）
cd engine
.\target\debug\nx-studio-server.exe --port 4181

# 3) 另开一个终端跑 live 验证脚本（脚本本身不接触 key）
powershell -NoProfile -ExecutionPolicy Bypass -File crates\nx_studio_server\scripts\live.ps1 -Base http://127.0.0.1:4181 -EngineRoot .

# 4) 结束后清掉会话环境变量
Remove-Item Env:\DEEPSEEK_API_KEY
```

也可用 `--model` 临时切模型（例如 `--model deepseek-v4-pro`；本次未实测该模型）。

---

## 3. HTTP 契约（与 `apps/studio/README.md` §6 对齐）

通用：`Content-Type: application/json; charset=utf-8`；所有响应带
`Cache-Control: no-store`、`X-Content-Type-Options: nosniff`、`Referrer-Policy: no-referrer`；
`Connection: close`；请求体上限 **64 KiB**（超 → `413 E_BODY_TOO_LARGE`，最多 drain 1 MiB 以便客户端读到响应）；
请求头上限 16 KiB；`ops` 上限 256；提示 1–2000 字符；仅 `Content-Length` 请求体（`Transfer-Encoding: chunked` → `400 E_BAD_REQUEST`）；
无 CORS、无鉴权、`OPTIONS` → 405（与 mock 一致）。

路由白名单：`/`、`/index.html`、`/style.css`、`/app.js`（静态）；`/files/{before,after,diff}.png`；
`/api/state`、`/api/prompt`、`/api/apply`、`/api/undo`。其余路径（含 `/server.mjs`、`/files/../server.mjs`、
`/api/unknown`）→ `404 E_NOT_FOUND` JSON；方法不符 → `405 E_METHOD_NOT_ALLOWED` + `Allow` 头。

### 3.1 `GET /api/state`

实测返回（mock，rev 0）：

```json
{
  "revision": 0,
  "scene_summary": {
    "id": "examples/nx/minimal_scene.json",
    "title": "Minimal Scene",
    "revision": 0,
    "entities": 5,
    "materials": 3,
    "entity_ids": ["camera", "ground", "hero_cube", "steel_sphere", "sun"],
    "material_ids": ["ground", "red_metal", "steel"],
    "hero": "hero_cube",
    "light": {"id": "sun", "type": "directional", "color": [1.0, 0.93, 0.84], "intensity": 10000.0},
    "active_camera": "camera",
    "resolution": {"width": 640, "height": 360}
  },
  "files": {"before": "/files/before.png", "after": "/files/after.png", "diff": "/files/diff.png"},
  "log": [ /* 时间正序；seq/at/level/event/message + 可选 revision/ops/revision_before/revision_after/apply_ms/render_ms/image_diff/undo_ms/undo_depth/prompt/provider/model */ ],
  "model": {"provider": "mock", "model": "nx-studio-mock", "mode": "mock", "label": "Offline Mock Planner", "note": "..."},
  "can_undo": false,
  "undo_depth": 0,
  "undo_limit": 128,
  "metrics": {"applies": 0, "undos": 0, "last_apply_ms": null, "last_undo_ms": null, "undo_depth": 0, "uptime_s": 12, "started_at": "...", "last_render_ms": 3917.32},
  "fixtures": {"scene": "examples/nx/minimal_scene.json", "provider": "mock", "warm_batch": "examples/nx/warm_light_batch.json"},
  "server": {"mode": "engine", "version": "0.1.0", "contract": "studio-v0", "host": "127.0.0.1", "port": 4180, "engine_root": "engine/", "render": "nx_bevy_render (child process) + nx_image_diff", "out_dir": "out/studio", "static_dir": "apps/studio"}
}
```

与 mock 的差异（有意）：

- **省略 `media`**：`app.js` 对 `media` 缺失有完整降级——渲染来源显示 `files`、路径显示
  `files/before.png`、`渲染资产：/files/*（由服务提供，无来源元数据）`（见 §6.3 截图）。真实产物仍在
  `/files/*` 的响应头（`X-Studio-Media-Key` / `X-Studio-Media-Source: nx_bevy_render` /
  `X-Studio-Media-File: out/studio/before.png`）里可查。若把 mock 的 `demo/out-fallback/placeholder`
  语义硬套到真实渲染上会显示误导文案，故不带 `media`。
- `undo_limit` 为 `SceneStore` 实际上限 **128**（mock 为 32）。
- `revision`/`scene_summary`/`log`/`model`/`metrics` 全部来自真实状态；`scene_summary.light`
  的 `f32` 值四舍五入到 6 位小数（避免 `0.9300000071525574`）。
- `title` 由场景文件名推导（`minimal_scene` → `Minimal Scene`）；`id` 为场景相对路径。

### 3.2 `POST /api/prompt`

请求 `{"text": "..."}`（仅此字段；trim 后 1–2000 字符）。响应字段与 mock 相同：
`plan[]`、`tool_call{name:"apply", arguments:{batch}}`、`requires_review: true`、
`assistant_message`、`preview{revision_before, revision_after, diff, ops[], summary, files}`、
`model`、`note`、`timing{plan_ms, provider_ms}`；另带 `attempts`、`tool_call_id`、`usage?`（扩展字段，前端忽略）。

**不修改** store / revision / log / undo 栈 / 产物文件；不写任何文件。流程（`planner.rs`）：

1. 在锁内克隆当前场景快照（revision `R`）后立刻释放锁（LLM 调用可能数秒，期间 `/api/state` 仍可读）；
2. system prompt = 场景 JSON + 当前 revision + `apply` 工具 JSON Schema（与 `nx_demo` 同契约，增加
   "人工审核后才会提交" 说明）；
3. provider：`DEEPSEEK_API_KEY` 非空 → 每次尝试构造 `OpenAiCompatProvider::deepseek(key)`，
   模型 `config.model`；否则 `MockProvider`（流式 reasoning/text/多段 `ToolCallDelta`，参数来自
   `examples/nx/warm_light_batch.json`，`expected_revision` 对齐当前快照）；
4. `collect_chat` → 找 `apply` 调用 → `CommandBatch::parse`；**在克隆的 `SceneStore` 上真实执行**
   （CAS/ops/校验）；失败/缺工具调用/参数坏时把结构化 JSON 错误回喂给模型重试，最多 **3** 次；
   provider 传输错误**不重试**（不重复付费请求）直接 `502 E_PROVIDER`；
5. 规范化待审核批：只保留 `expected_revision`/`dry_run`/`ops` 三个 Studio 契约字段，
   `expected_revision = Some(R)`、`dry_run = false`，再用 `CommandBatch::parse` 校验一遍
   （模型乱写 `expected_revision` 会被覆盖为快照 revision；模型给 `dry_run: true` 会被规范成
   `false`——人工审核就是预览门；`/api/apply` 仍拒绝 `dry_run: true`）；
6. 预检失败 3 次 → `422 E_PLAN_FAILED`（`attempts`、`last_tool_result`、`details`、`hint` 带最后反馈）。

`preview.diff` 是预检的真实 `SceneDiff`；`preview.ops[]` 为 `{index, op, summary}`。
**接受前若真实 revision 已变**，`/api/apply` 仍会以 `409 C_REVISION` 拒绝（CAS）。

### 3.3 `POST /api/apply`

请求体二选一（不能混用）：`{"batch": {...}, "prompt"?: "..."}` 或
`{"ops": [...], "expected_revision"?: n, "dry_run"?: false, "prompt"?: "..."}`。
顶层/批次未知字段、缺失/类型错误 → `400 C_PARSE`（逐 op 预检给出 `op_index`；`CommandBatch::parse`
仍是最终权威）；`dry_run: true` → `400 E_DRY_RUN`；`expected_revision` 接受非负整数与整数值浮点
（如 `3.0`，与 JS 语义一致，解析前归一成整数）。

真实事务顺序（`StudioState::apply_batch`，全程持状态锁）：

1. **预检**：`store.apply(batch{dry_run:true})` —— 真实 CAS + 逐 op 执行 + 最终场景校验（不落状态），
   得到 preview 场景与语义 `diff`；CAS 过期 → `409 C_REVISION`（无渲染、无副作用）；op/校验错 →
   `422 C_*`（无副作用）；
2. **提交前渲染**：把 preview 场景写成 `_pending_scene.json`，用子进程渲染 `_pending_after.png`；
   `before` 来源复用当前 `after.png`（不变量：`after.png` 始终是当前 revision 的渲染；若初始渲染失败
   则补渲染当前场景）；`nx_image_diff` 生成 `_pending_diff.png` 与指标。**任何渲染/差异失败都在提交前
   发生** → `500 E_RENDER` / `500 E_IMAGE_DIFF`，场景/revision/日志/undo/已有产物全部不变；
3. **提交**：`store.apply(batch{dry_run:false})` —— 真实 CAS 复核、`revision + 1`、压入 undo 栈
   （`SceneStore` 默认上限 128）；
4. **产物落盘**：`before.png ← 旧 after`、`after.png ← 预览渲染`、`diff.png ← 差异高亮`、
   `scene_after.json ← 新场景`；随后计数、写审计日志、返回 state + `outcome`。

`outcome` 实测字段：`kind:"apply"`、`dry_run:false`、`applied_ops`、`revision_before`、`revision_after`、
`diff`（`SceneDiff`）、`apply_ms`（整个请求：事务+渲染+diff+落盘）、`tx_ms`（预检/事务）、
`render_ms`（子进程渲染+diff）、`image_diff`（`nx_image_diff::ImageDiff`：`changed_pixels`/`total_pixels`/
`changed_ratio`/`mean_abs_error`/`max_abs_error`/`bbox`/`threshold`）、`artifacts{before,after,diff,scene_after}`。
日志 `apply` 条目带 `revision/revision_before/revision_after/ops/apply_ms/render_ms/image_diff/prompt(截断 160)`。

> 提交后若仅文件 swap 失败（极罕见，如磁盘满）：返回 `500 E_INTERNAL` 并明确提示
> "场景已提交到 revision N，但渲染产物写入失败"（`/api/state` 已是提交后状态；再次 apply/undo 会重渲染）。
> 这是唯一"报错但状态已前进"的情形；命令/校验/渲染/差异失败都不会改状态。

`apply_ms` 是含渲染的总耗时（本机约 2.7 s；mock 的"内存事务耗时"不可比）；状态区 `apply ms` 即它。
空 `ops` 批与 mock/`nx_commands` 语义一致：revision +1、空 diff、before==after。

### 3.4 产物不变量（`/files/*`）

| 时机 | `before.png` | `after.png` | `diff.png` | `scene_after.json` |
| --- | --- | --- | --- | --- |
| 启动 | 当前场景（rev R） | 当前场景（rev R） | 空差异高亮（before==after） | 当前场景（rev R） |
| apply 后 | 上一 revision 场景（旧 `after.png`） | 新场景（rev R+1） | before vs after 的差异高亮 | 新场景（rev R+1） |
| undo 后 | 恢复后的场景（rev 恢复） | 恢复后的场景（同 before） | 空差异高亮 | 恢复后的场景 |

- 启动时先清掉上次运行遗留的 `before/after/diff/scene_after.json`，再渲染初始对，避免旧图错配新场景。
- 每次 apply/undo **重渲染**（不是复用演示图）；渲染在子进程 `--render-only` 中调用
  `nx_bevy_render::render_scene_to_png`（一个进程只创建一个 Bevy `App`）；子进程 env 移除
  `DEEPSEEK_API_KEY`。
- `undo` 时 `after.png` 必须是当前（恢复后）场景，因为前端在 rev>0 撤销后会把视口切到 After；
  因此 undo 后 `before==after==当前场景`、`diff.png` 为空差异；`outcome.image_diff` 额外给出
  "旧 after → 恢复场景" 的可视变化指标，`outcome.diff` 是恢复的语义 diff。
- 本机实测：单个渲染约 2.65–2.7 s（640×360，RTX 3080 Ti / Vulkan）；启动 3–4 s；apply/undo 各约 2.7 s。
  apply 复用了旧 `after.png` 作为 before，只渲染 after（每次 apply 一次渲染）；undo 渲染一次恢复场景。

### 3.5 `GET /files/{before,after,diff}.png`

- 存在且非空 → `200 image/png` + `X-Studio-Media-Key` / `X-Studio-Media-Source: nx_bevy_render` / `X-Studio-Media-File`。
- 缺失（初始渲染失败、被外部删除）→ **`404 E_NOT_FOUND` JSON**（不再是 mock 的占位 SVG；前端会显示
  "图像加载失败"占位，不崩）。先执行一次 apply 或查看启动日志 `render.initial_failed`。
- 其它 `/files/*` → `404 E_NOT_FOUND` JSON。

### 3.6 `POST /api/undo`

- 请求体可省略/忽略（前端发 `{}`）。真实 `SceneStore::undo()`；空栈 → `409 C_NO_UNDO`
  （带 `current_revision`、hint）。
- 顺序：先 `store.clone().undo()` 探测恢复场景并**在提交前**渲染/算 diff（失败则原 store 不动），
  再真实 `store.undo()`、写产物、写日志、计数；返回 state + `outcome{kind:"undo", revision_before,
  revision_after, diff, undo_ms, render_ms, image_diff?(reverted visual delta), artifacts}`。
- 不回滚审计日志（追加 `undo` 条目，level `warn`）；undo 不进入 undo 栈（无 redo 接口）；可连续 undo
  多级；撤销后 revision 回到快照记录的数值（`nx_commands` 语义）。
- 撤销后再次 apply 正常；`expected_revision` 用新 revision。

### 3.7 错误形状与状态码

```json
{"error": "entity 'ghost' does not exist", "code": "C_MISSING", "path": "entities.ghost", "op_index": 0, "current_revision": 0}
```

| HTTP | code | 触发 |
| --- | --- | --- |
| 400 | `E_BAD_JSON` | 请求体不是合法 JSON / UTF-8 |
| 400 | `E_BAD_REQUEST` | `/api/prompt` 形状错；apply 混用 `batch` 与 `ops/...`；空 prompt 提示；chunked；`prompt` 类型/超长 |
| 400 | `C_PARSE` | 批次/op 形状错（未知 op/字段、ops 非数组/超 256、`expected_revision`/`dry_run` 类型、缺 ops、空 apply body）；逐 op 预检带 `op_index` |
| 400 | `E_DRY_RUN` | `/api/apply` 收到 `dry_run: true` |
| 404 | `E_NOT_FOUND` | 未知 API/静态/`/files/*`（含缺失 PNG） |
| 405 | `E_METHOD_NOT_ALLOWED` | 方法不符（带 `Allow`）；`OPTIONS` |
| 409 | `C_REVISION` / `C_NO_UNDO` | CAS 过期 / 无快照可撤；`C_GENERATION`、`C_REVISION_OVERFLOW` 亦映射 409（前向兼容） |
| 413 | `E_BODY_TOO_LARGE` | 请求体 > 64 KiB |
| 422 | `C_MISSING` / `C_EXISTS` / `C_ID` / `C_NO_CHANGES` / `C_NO_COMPONENT` / `C_FORBIDDEN_PATH` / `C_PATH_NOT_FOUND` / `C_VALIDATION` / `C_DESERIALIZE` | 命令执行或场景校验失败；`C_VALIDATION` 的 `details` 为 `[{code,message,path?,hint?}]`（`E001`–`E009`），`op_index` 由 `nx_commands` 尽量归因 |
| 422 | `E_PLAN_FAILED` | 模型 3 次尝试都未给出可通过预检的 `apply` 批；带 `attempts`/`last_tool_result`/`details` |
| 500 | `E_ASSET_MISSING` | 静态白名单文件缺失 |
| 500 | `E_RENDER` / `E_IMAGE_DIFF` | 渲染子进程失败 / 差异计算失败（**状态不变**） |
| 500 | `E_INTERNAL` | 未预期错误；提交后产物 swap 失败（带说明） |
| 502 | `E_PROVIDER` | 真实 provider 调用失败（带 `provider`/`provider_code`/`provider_status`/`retryable`/`attempts`；**不含原始响应、不含 key**） |

`CommandError.message` → `error`；`hint`/`path`/`op_index`/`details` 保留；命令类错误额外带
`current_revision`。前端只依赖 `error`/`code`/`hint`。

---

## 4. 真实引擎行为明细

### 4.1 场景 / 事务 / undo

- 场景：`--scene` 读入 → `Scene::from_json_str` 校验 → `SceneStore::new`；`revision` 来自场景文件。
- 校验/事务/undo 全部用 `nx_commands::SceneStore`（未在本 crate 重写）：CAS、逐 op 在副本上执行、
  最终场景校验、原子提交、撤销栈（`set_undo_limit(128)`）、`sync` 的 `apply`/`undo` 语义。
- 本 crate 只做 HTTP 适配：请求形状校验（`body.rs`）、`CommandError` → HTTP 状态映射（`error.rs`）、
  `SceneStore` 之外的状态（日志/计数/产物/提供者）在 `StudioState`。
- `nx_commands` 正在并行演进（`expected_generation`、schema-aware `set`、校验 `op_index` 归因、
  `C_REVISION_OVERFLOW` 等）：本 crate 只依赖稳定 API（`SceneStore::{new,from_json_str,apply,undo,
  can_undo,undo_depth,clone,scene,revision}`, `CommandBatch::parse`, `CommandError` 字段,
  `Command` 的可序列化形态）；`CommandBatch` 一律通过 `parse` 构造/重建、只改
  `expected_revision`/`dry_run` 字段，不写结构体字面量，因此对新增字段不敏感。当前未使用
  `expected_generation`（见 §8）。

### 4.2 provider / tool loop

- 选择：`DEEPSEEK_API_KEY` trim 后非空 → live（`OpenAiCompatProvider::deepseek`，模型
  `--model` > `NX_DEEPSEEK_MODEL` > `deepseek-flash`）；否则 mock。
- mock：`MockProvider::for_revision(R)` 流式发 reasoning + 中文 text + 3 段 `ToolCallDelta` +
  `Finish(ToolCalls)`；参数为 `warm_light_batch.json`，`expected_revision` 覆盖为快照 revision；
  `dry_run` 覆盖 false。批针对 `minimal_scene`（`sun` / `ground` / `hero_cube`）。
- live：每次尝试新建 provider（`reqwest` 客户端），`ChatRequest{model, messages, tools:[apply],
  tool_choice: Auto}`；`collect_chat` 汇总流；`reasoning_content` 不进入历史（`nx_llm_api` 约定）。
- 重试：最多 3 次；缺 `apply` 调用 / 未知工具 / `C_PARSE` / 预检 `C_*` 都以结构化 JSON 回喂
  （`ok:false, error:{code,message,path,hint,op_index}, current_revision, hint`）后重试；成功即返回待审核批。
- 预检在 `SceneStore::new(snapshot.clone())` 上真实 `apply`；**真实 store 完全不被 prompt 触碰**。
- 计时：`timing.provider_ms` 为各次 provider 流耗时之和；`timing.plan_ms` 为整个规划（含预检与响应组装）。

### 4.3 渲染

- `media::render_via_subprocess`：`current_exe --render-only <scene> <png>` +
  `.env_remove("DEEPSEEK_API_KEY")`；成功需 PNG 非空；失败把子进程 stderr 尾部（700 字符）带入
  `E_RENDER` 提示并写服务端 stderr 日志，成功时不转发 Bevy 日志（只在失败时体现）。
- 子进程：读场景 → `Scene::from_json_str` → `nx_bevy_render::render_scene_to_png`；退出码 2/3/4
  区分用法/场景/渲染失败。
- 渲染失败（无 GPU、场景无相机等）→ `500 E_RENDER`，`apply`/`undo` 在提交前失败因此状态不变；
  启动时失败只记 `render.initial_failed` 警告，服务器仍启动（`/files/*` 404，apply 时重试渲染并修复）；
- 仅支持能由 `nx_bevy_render` 渲染的场景（`nx_scene` 校验通过、有激活相机）。本 crate 不引入 wgpu 依赖。

### 4.4 图像差异

- `nx_image_diff::diff_png_files(before, after, threshold=8, Some(diff))`；指标进
  `outcome.image_diff` 与日志；`diff.png` 为高亮图。
- 视觉无变化（如仅 `rename`）→ `changed_pixels == 0`，仍成功、`before/after` 相同、`diff.png` 全暗；
  日志仍写 `changed_pixels` 数值，不误报失败。
- **改 `settings.width/height` 的批**：before/after 尺寸不同，`nx_image_diff` 报
  `dimensions differ` → `500 E_IMAGE_DIFF`，状态不变（提交前失败）。当前请避免在 Studio 批里改分辨率
  （见 §8）。

---

## 5. 安全

- **只绑定 `127.0.0.1`**；无鉴权、无 CORS、无 TLS（本机 Studio 壳；任何本地进程可直接调用 API——与 mock 相同，已文档化）。
- **密钥**：只从 `DEEPSEEK_API_KEY` 读取；保存在 `SensitiveKey`，`Debug` 输出 `<redacted>`；不写文件、
  不进日志、不进错误体、不进响应；子进程（渲染）env 移除该变量；启动 banner 只显示 `live — deepseek / <model>`。
  服务端请求日志只打印 `METHOD path → status (ms)`（不打印 prompt/响应/请求体/key）。错误响应不包含
  provider 原始响应（`LlmError.raw` 被丢弃）。
- 实测：对 `out/studio` 全部日志/证据 JSON 扫描 `sk-[A-Za-z0-9_-]{20,}` → 0 命中；服务端 stdout/stderr
  无 key。凭据文件提取命令只把值放进会话环境变量，不打印（仅打印长度 35 与 `plausible=True` 做自检）。
- 请求体限制 64 KiB（读前按 `Content-Length` 拒绝并有限 drain）；请求头 16 KiB；`ops` ≤ 256；prompt ≤ 2000 字符。
- 路径安全：静态/媒体只用白名单精确匹配，从不把 URL 片段拼进文件路径；`/files/../server.mjs`、
  `/server.mjs`、`/api/none` 均 404（有测试）。
- 错误不泄露内部堆栈；panic 被 `catch_unwind` 捕获为 `500 E_INTERNAL`，锁中毒可恢复继续服务。
- 请求方法严格校验（GET 路由只 GET、POST 路由只 POST；`Allow` 头）。

---

## 6. 验证（本轮实际运行命令与结果）

环境：Windows 11 / PowerShell 5.1 / Rust 1.97.1 / Node v24.15.0 / Chrome 158（headless）/ RTX 3080 Ti。
所有验证结束后已停止 `nx-studio-server`；4180/4181 无监听、无残留进程；Chrome profile 已删除。

### 6.1 单元测试（无需 GPU/网络）

```powershell
cd engine
cargo test -p nx_studio_server --lib
# test result: ok. 59 passed; 0 failed; 0 ignored
```

覆盖：CLI/env/端口/路径/密钥脱敏（Debug 不含 key）、`CommandError`→状态映射、`/api/apply` 与
`/api/prompt` 形状校验（含 `E_DRY_RUN`、`op_index`、整数值浮点、空 ops）、mock provider 流式/修订对齐/
自适应、planner 预检/重试/耗尽/不落状态、`expected_revision` 归一、dry_run 归一、provider 错误不重试、
HTTP 解析/路由/405/404/413/chunked/prompt 不改状态/坏批不改状态/静态白名单/媒体缺失 404（通过真实
`handle_connection` + 临时端口回环请求）、场景摘要/时间格式/日志上限/产物工具。

### 6.2 mock 模式契约冒烟（74 条断言）

```powershell
# 终端 A（从 engine 目录）
.\target\debug\nx-studio-server.exe --port 4180
# 终端 B
powershell -NoProfile -ExecutionPolicy Bypass -File crates\nx_studio_server\scripts\smoke.ps1 -Base http://127.0.0.1:4180 -EngineRoot .
# RESULT pass=74 fail=0
```

日志：`out/studio/verify/smoke-mock.log`。覆盖（全部实测通过）：静态 `/`、`/style.css`、`/app.js`；
`/files/{before,after,diff}.png` 200 + PNG 签名 + 媒体头；`/api/state` 全部核心字段；
`/api/prompt`（apply 批、3 ops、`expected_revision`=当前、`requires_review`、preview diff/ops、`plan` 4 步、
mock model、**revision/log/can_undo 不变**）；`/api/apply`（rev+1、outcome、diff、light 值、`image_diff`
指标、日志、`scene_after.json` 真值、before/after 图改变且不同）；rev+1 再次 prompt（`expected_revision`
跟随真实 store）；`/api/undo`（rev 回退、light 恢复、`outcome.diff`/`image_diff`、日志、产物
`before==after`、`scene_after.json` 还原）；空栈 undo 409；11 类坏批（`C_PARSE`+`op_index`、
`E_BAD_REQUEST`、`E_DRY_RUN`、`C_REVISION`、`C_MISSING`、`C_VALIDATION`+`details`、`C_FORBIDDEN_PATH`、
`E_BAD_JSON`、缺 body）且**状态/日志/undo 不变**；中途失败原子回滚（`op_index=1`，`scene_after.json` 未变）；
405+Allow（`GET /api/apply`、`POST /`、`POST /files/before.png`、`OPTIONS`）；404（`/server.mjs`、
`/files/nope.png`、`/api/nope`、`/files/../server.mjs`）；prompt 未知字段 400；70 KB 体 413；最终回到
原 revision、undo 栈空、仅审计日志增长。

### 6.3 浏览器 E2E（未改前端 × 真后端，29 条断言）

```powershell
# 服务器以 mock 模式在 4180 启动后
node crates\nx_studio_server\scripts\browser-e2e.mjs http://127.0.0.1:4180
# RESULT E2E pass=29 fail=0
# INFO timings: initial=323ms prompt=658ms apply_ui=2819ms undo_ui=2801ms
```

日志/结果/截图：`out/studio/verify/e2e.log`、`e2e-result.json`、`e2e-pending.png`、`e2e-accepted.png`、
`e2e-undone.png`（1440×900 布局，headless Chrome 158；截图可直观看到四区加载真实 `after.png` 渲染、
待审核卡、diff chips、审计日志与真实 `apply 2737.4 ms` / `rev 1`）。

覆盖：初始 `服务在线`、`Minimal Scene`、`rev 0`、`渲染: files`、`files/before.png`、场景事实
`5 实体 · 3 材质 · 640×360 · 主光 sun · 主角 hero_cube`、空审核态、按钮禁用、状态区 `nx-studio-mock`/
`studio.start`/`render.initial`/`mock` chip；发送提示 → 4 步计划回放 + `apply({expected_revision: 0, ...})`
tool_call → `待审核`、`rev 0 → rev 1`、`3 ops · apply`、`hero_cube/sun/ground`、3 条 op 摘要、3 张缩略图、
来源提示、接受启用/发送禁用；接受 → `rev 1`、`已接受`、After 图加载、视口切 After、`已应用 3 个操作`、
日志含 apply、撤销启用、pending 清空、transcript 标记已应用/已接受；撤销 → `rev 0`、`已撤销`、Before 图、
视口回 Before、撤销禁用、日志含 undo；**无未捕获 JS 异常、无 console error**；服务端 `revision=0`、
`can_undo=false`、日志含 apply+undo、`metrics applies=1 undos=1`。

> 截图中顶栏 `MOCK` 徽标、引导卡/空态里 "mock 规划器…"、自检 `校验 形状校验` / `引擎测试 未接入`
> 是 `apps/studio/app.js` 硬编码文案（本次不改前端）；数据、状态、渲染、事务、日志均为真实后端。
> `渲染: files` 与 `渲染资产：/files/*（由服务提供，无来源元数据）` 是省略 `media` 后的前端降级文案。

### 6.4 真实 DeepSeek 验证（live 模式，17 条断言 × 2 次连续运行，均通过）

```powershell
# 按 §2.3 把 DEEPSEEK_API_KEY 放进会话环境变量（不打印/不落盘）
cd engine
.\target\debug\nx-studio-server.exe --port 4181      # banner: Mode live — deepseek / deepseek-flash
# 另开终端：
powershell -NoProfile -ExecutionPolicy Bypass -File crates\nx_studio_server\scripts\live.ps1 -Base http://127.0.0.1:4181 -EngineRoot .
# RESULT LIVE pass=17 fail=0
```

证据：`out/studio/verify/live-prompt.json`、`live-apply.json`、`live-undo.json`、`live-state-before.json`、
`live-run.log`（第二次运行的完整原始 JSON/日志，无 key）。

**最终运行（证据文件对应，最终二进制）实测**：

| 项 | 值 |
| --- | --- |
| provider / model | `deepseek` / `deepseek-flash`（mode `live`） |
| attempts | **1**（一次成功，无需重试） |
| tool_call_id | `call_00_UgPSnY4UgxKfxsEYVrc25252` |
| timing | `provider_ms=927.99`，`plan_ms=929.12`（HTTP 端到端 1304 ms） |
| usage | input 2692 / output 263 / reasoning 87 tokens |
| model 返回的 ops | `set_light sun`、`set_material ground`、`rename hero_cube → Ember Cube` |
| preview.diff | entities `changed=[hero_cube, sun]`，materials `changed=[ground]`，`settings_changed=false` |
| apply | revision **0 → 1**，`applied_ops=3`，`apply_ms=2579.34`，`tx_ms=0.06`，`render_ms=2577.27` |
| changed（apply outcome） | `changed_entities=[hero_cube, sun]`，`changed_materials=[ground]`，`settings_changed=false` |
| image_diff | `changed_pixels=74287 / 230400`（**32.243%**），`mean_abs_error=8.4695`，`max_abs_error=111`，`bbox={x:0,y:200,w:640,h:160}`，`threshold=8` |
| 产物 | `out/studio/{before,after,diff}.png`（均 200）、`scene_after.json`（rev 1，hero=`Ember Cube`） |
| undo | revision **1 → 0**，`undo_ms=2563.89`，`render_ms=2562.39`；恢复的可视变化 `changed_pixels=74287`（32.243%）；`scene_after.json` 回到 `Hero Cube` / sun 强度 10000 |
| 终态 | `revision=0`，`can_undo=false`，`applies=1`、`undos=1`，日志 5 条 |

本轮共 **3 次** live 运行（均 `deepseek-flash`、`attempts=1`、17/17 通过，模型返回的都是
`set_light + set_material + rename` 三元组，颜色/数值略有差异）：前两次分别测得
`changed_pixels=74013/230400`（32.124%，`mean_abs_error=7.4795`，`max_abs_error=100`，`apply_ms=2659.62`）
与 `changed_pixels=70304/230400`（30.514%，`mean_abs_error=6.6466`，`max_abs_error=89`，`apply_ms=2676.47`）；
最终运行即上表（证据文件已更新为最终运行）。`preview.diff` 与 `apply` 的 `changed` 完全一致。

> 说明：本轮共发起 3 次 `deepseek-flash` 请求（每次 1 次 tool-loop attempt，无重试、无自动重试付费请求）；
> 只把 key 放进服务器子进程环境；验证后已停止服务器、清理会话 env。没有把 key 写入任何文件/日志/证据；
> 对 `out/studio` 全部文件扫描 `sk-[A-Za-z0-9_-]{20,}` → 0 命中。前两次运行在最终二进制的
> BOM 容错/缺图回退两处非 provider 路径改动之前；最终运行用最终二进制复验通过。

### 6.5 边界与错误路径实测（补充）

| 场景 | 命令 / 请求 | 实测结果 |
| --- | --- | --- |
| 子进程渲染模式 | `nx-studio-server.exe --render-only examples/nx/minimal_scene.json out/studio/_probe.png` | exit 0；`rendered 640x360 scene in 27 frames -> out/studio/_probe.png`（81824 bytes） |
| 端口被占用 | 已有实例占 4180 时再启动一个 | 第二实例 exit 1；stderr：`[studio] 无法监听 http://127.0.0.1:4180：端口已被占用（EADDRINUSE）。请换一个端口，例如：--port 4181 或 $env:PORT=4181`；原实例不受影响 |
| 改分辨率批（提交前失败） | `POST /api/apply {"ops":[{"op":"set","path":"settings.width","value":1280}]}` | HTTP **500** `E_IMAGE_DIFF`；`state.revision=0`、`width=640`、`log=3`、`can_undo=false`（无副作用） |
| 自定义 `--scene` + mock 批不适用 | 去掉 `sun` 的场景（且带 UTF-8 BOM）启动 `--scene out/studio/_custom_scene.json` 后 `POST /api/prompt {"text":"make it warm"}` | 服务器正常启动（BOM 容错）；HTTP **422** `E_PLAN_FAILED`，`attempts=3`，`last_tool_result.error.code=C_MISSING`；`state.revision=0`、`log=3`、`can_undo=false` |
| 场景文件缺失 / 非法 | `--scene does/not/exist.json` 或坏 JSON | 启动前 exit 2，stderr 明确报 `scene file not found` / 场景校验错误（含 `E00x`） |

### 6.6 清理

- 验证结束后：`Get-NetTCPConnection -LocalPort 4180,4181 -State Listen` → 无；`nx-studio-server` 进程 → 无；
  无我们启动的 headless Chrome/profile 残留（`out/studio/verify/chrome-profile` 已删除）；
  `out/studio` 临时日志已清理，仅保留当前产物与 `verify/` 证据。

---

## 7. 已知限制

1. **无鉴权/权限档**：仅 `127.0.0.1`、无 token；任何本地进程可 `POST /api/apply`。`requires_review` 恒为
   `true`；自动执行档未实现（前端也明确拒绝）。未来由 Gateway 承担鉴权/预算/限流/审计。
2. **CAS 只用 `expected_revision`**：`nx_commands` 现已提供 `expected_generation`（撤销/恢复后可严格防陈旧批），
   但 Studio 前端契约的 batch 只有 `expected_revision`/`dry_run`/`ops`，故未接入 generation。**已知边缘情形**：
   prompt 得到待审核批（`expected_revision=R`）后，若别处 apply 又 undo 使 revision 回到 R，再接受该陈旧批仍会
   通过 CAS。前端在 pending 期间禁用 undo、单用户下不易触发；未来可把 `expected_generation` 透传到
   batch/state（并在 `body.rs` 白名单放行）。
3. **状态/历史不持久化**：重启回到 `--scene` 的初始场景（revision 取文件值），清空并重渲染产物；undo 栈、
   日志、计数、pending 全在内存。`scene_after.json` 是输出副本，不会自动作为下次启动场景；手工
   `--scene out/studio/scene_after.json` 可看上次结果但 revision 从文件值开始、undo 栈为空。
4. **单场景、单进程**：无多场景/项目切换、无多用户协同；apply/undo 持状态锁贯穿渲染（约 2.7 s），期间
   `GET /api/state` 会等待（前端 busy 时不轮询）；prompt 在 provider 调用期间不持锁。并发 apply 被串行化，
   第二个通常因 CAS 过期 409。
5. **prompt 非流式**：一次性返回 `plan` + `tool_call`（前端 150 ms 逐条回放）；无 SSE/WS、无 token 流式展示；
   无上下文选择/预算/速率限制；system prompt 携带完整场景 JSON（场景大时 token 多）。
6. **mock 批只针对 `minimal_scene`**：自定义 `--scene` 若没有 `sun`/`ground`/`hero_cube`，mock 预检会失败并在
   3 次后返回 `422 E_PLAN_FAILED`（真实 provider 会按嵌入场景生成合法批，不受此限；或扩充 mock fixture）。
7. **渲染依赖 GPU/wgpu 与可渲染场景**：无 GPU、场景无激活相机等 → `E_RENDER`；启动渲染失败时服务器仍启动，
   `/files/*` 404，apply 会再尝试渲染。渲染不可取消；子进程崩溃只影响当次请求。渲染耗时约 2.7 s/张
   （640×360 本机），高分辨率场景更慢。
8. **改 `settings.width/height` 的批会被 `E_IMAGE_DIFF` 拒绝**（before/after 尺寸不同，提交前失败、状态不变）。
   后续可在尺寸变化时改用新尺寸重渲染 before 或跳过 diff。
9. **`/files/*` 缺失返回 404 JSON**（按任务要求；mock 返回占位 SVG）。正常情况下启动/apply/undo 都会生成；
   仅在初始渲染失败或被外部删除时出现。
10. **省略 `media`**：前端显示 `渲染: files` / "无来源元数据"；真实来源信息在响应头。若未来前端支持
    `source:"render"` 之类的真实来源，可在 `state_json` 补 `media`（`server.js` 的 mock 降级逻辑已兼容缺省）。
11. **前端硬编码文案**：`MOCK` 徽标、mock 引导卡、`校验 形状校验`、`引擎测试 未接入`、空态"mock 规划器…"
    无法由后端覆盖（本次不改前端）。真实数据在 `model`/`metrics`/`log`/`scene_summary`/`server` 中。
12. **HTTP 细节**：HTTP/1.1、每连接一请求（`Connection: close`）、仅 `Content-Length`（拒绝 chunked）、
    无压缩/keep-alive/TLS/CORS；64 KiB 请求体上限（对普通场景批足够；`spawn` 大 entity 批可能触顶）。
13. **错误/状态边界**：提交后仅产物 swap 失败会返回 `500 E_INTERNAL` 但状态已前进（带明确说明）；
    其它失败（校验/CAS/渲染/diff/模型）均不改状态。`C_GENERATION`/`C_REVISION_OVERFLOW` 已按 409 映射（前向兼容）。
14. **`set` 语义**：跟随当前 `nx_commands`（schema-aware：可写被省略的可选/默认字段）；prompt 文案仍沿用
    "path must already exist" 的旧描述，模型若用 `set` 写 `transform.rotation_euler_deg` 等新语义也能工作，属无害偏差。
15. **`scene_after.json` / 批 JSON 的 f32 表示**：`nx_scene` 序列化把 `f32` 扩成 `f64`（如
    `0.7400000095367432`）；`state.scene_summary.light` 已四舍五入 6 位，`preview.ops` 描述用 `f32` 最短表示
    （`0.74`），原始 batch JSON 仍显示长尾（语义等价，回传解析为同一 `f32`）。`scene_after.json` 由
    `nx_scene` 序列化，长尾同引擎其它产物。
16. **未做**：redo/restore/checkpoint/branch、文件级 diff、受影响测试/评测、GPU/耗时深度指标、断点续渲染、
    多场景/项目、`/models` 代理、审批评论、拒绝审计（拒绝只在浏览器发生，与 mock 相同）。
17. **场景文件 BOM**：`--scene` 读取时容忍 UTF-8 BOM（Windows 编辑器/`Set-Content -Encoding UTF8` 常见），
    `scene_after.json` 无 BOM；`--render-only` 同样容忍。

---

## 8. 与未来 Gateway 的关系

- 本服务是**本机引擎侧的执行端**：持有 `SceneStore`、渲染器与（当前）`DEEPSEEK_API_KEY` 环境变量。
  未来 Gateway 可负责：凭据保管与轮换（不把 key 交给 Studio 后端，而是 Gateway 代理 provider 调用，或
  下发短时 token）、预算/限流/用量审计、身份与权限档（决定 `requires_review` 是否可自动执行）、
  多客户端/会话、SSE/WS 流式。接入方式：
  - 由 Gateway 设置 `DEEPSEEK_API_KEY` 或替换 `planner.rs` 的 provider 构造（`ProviderMode::DeepSeek`
    只是 `OpenAiCompatProvider` 的一个实例；`run_prompt_loop` 接受任意 `ProviderAdapter`）；
  - 在 Gateway 前加一层鉴权/路由，保留本服务 4 个端点 + 3 个 `/files/*` 不变；
  - `plan`/`tool_call`/`preview`/`outcome`/`error` 形状稳定，可继续作为 Studio 契约；
  - `expected_generation`（见限制 2）、`/api/stream`、`/api/validate`、`/api/checkpoint` 等可作为后续增量。
- 本 crate 不依赖 Bevy 的 runtime/核心依赖图以外的 App 启动：服务器进程本身不创建 Bevy `App`，只在
  `--render-only` 子进程里用 `nx_bevy_render`；删掉 Studio/本 crate 不影响引擎本体构建。

---

## 9. 排查速查

| 现象 | 原因 / 处理 |
| --- | --- |
| 启动报 `EADDRINUSE` | 端口被占（默认 4180；4173 是本机别家的服务）；用 `--port 4181` |
| `GET /api/state` 在渲染期间无响应 | apply/undo 持锁渲染约 2.7 s；等待或改用 prompt（不持锁） |
| `/files/*` 404 | 初始渲染失败（看启动日志 `render.initial_failed` 与 stderr）；执行一次 apply 重渲染；确认 GPU/驱动 |
| 启动 3–4 s 才出 banner | 正常：先渲染初始 before/after/diff 再开始受理 |
| mock 提示返回 `422 E_PLAN_FAILED` | 自定义 `--scene` 不含 `sun`/`ground`/`hero_cube`；换回 `minimal_scene` 或设置 `DEEPSEEK_API_KEY` |
| live 提示 `502 E_PROVIDER` | key 无效/网络/模型名；检查 `DEEPSEEK_API_KEY`、`NX_DEEPSEEK_MODEL`；未设 key 会自动回 mock |
| `500 E_IMAGE_DIFF`（dimensions differ） | 批改了 `settings.width/height`；避免在 Studio 批里改分辨率 |
| `400 C_PARSE` / `op_index` | 批/op 形状错；`error`/`hint` 有具体字段；`op_index` 指向首个坏 op |
| 前端显示 `渲染: files` / "无来源元数据" | 预期：真实后端省略 `media`（见 §3.1 与 §7 第 10 条） |
| 前端仍显示 `MOCK` / `形状校验` / `引擎测试 未接入` | 前端硬编码文案，未改 `app.js`（见 §7 第 11 条） |
| 前端 "应用失败 C_REVISION" | 待审批的 `expected_revision` 落后于真实 revision（如别处已 apply）；拒绝后重新提示 |
| 测试脚本 `GetRequestStream` 报 "Cannot send a content-body..." | 仅脚本问题：`[string]` 参数默认 `$null` 变 `''`；已在脚本中用 `IsNullOrEmpty` 处理 |

---

## 10. 交付 / 证据索引

- 源码：`engine/crates/nx_studio_server/`（`src/`、`Cargo.toml`、`scripts/`、`README.md`）。
- 运行产物：`engine/out/studio/{before,after,diff}.png`、`scene_after.json`。
- 验证证据：`engine/out/studio/verify/`
  - `smoke-mock.log`（74/74）、`e2e.log` + `e2e-result.json` + `e2e-{pending,accepted,undone}.png`（29/29）、
    `live-{state-before,prompt,apply,undo}.json` + `live-run.log`（17/17 ×2 次，`deepseek-flash`）。
- 测试命令：`cargo test -p nx_studio_server --lib`（59/59）；脚本见 §6。
