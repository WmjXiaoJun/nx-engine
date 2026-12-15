# NX Studio v0 — 极薄四区 Web 原型（mock）

> **这是 mock 原型，不是已接入真实引擎的 Studio。**
> `engine/apps/studio/` 按 `DESIGN_V3.md` §4「Studio（唯一的"编辑器"，极薄壳）」与
> `engine/docs/nx/README.md` 的 `apps/studio` 计划，交付零构建的静态 Web 应用 + Node 内置模块
> 服务器：固定四区（Viewport、提示/控制台、变更审核、状态），不接真实 LLM、不接 `nx_commands`、
> 不按 revision 渲染、不持久化。场景/命令批/渲染图来自 `examples/nx/` 与 `nx_demo` 的演示产物。
> **端点、请求体、状态字段就是未来真实引擎 API 的契约（保持同样端点）**，见 §6 与 §7。

> 界面为固定四区深色布局（1440×900 桌面 2×2；窄屏单列堆叠）。本轮已用 headless Chrome 在桌面与移动尺寸下
> 完整走查（结果见 §8.3）；走查截图属于一次性验证产物，按收尾要求**不随包交付**，运行 `node server.mjs` 即可查看。

---

## 1. 定位与边界

Studio 是**查看器 + 审批台**，不是创作主界面；创作主界面是「提示 + 文本」。本原型只验证：

- 四区固定布局与信息流：**提示 → 计划 / `apply` tool_call → 待审核 diff + 画面 → 接受 / 拒绝 / 撤销**；
- 一台本地 mock server 的 HTTP 契约与事务语义（CAS、原子提交、校验失败回滚、内存快照撤销）；
- 渲染资产缺失时的明确降级（`engine/out/demo` → `engine/out` 回退 → 占位 SVG）；
- 深色、紧凑、可读的视觉基线（1440×900 桌面四区；≤1180px 单列；≤760px 移动端）。

明确**不做**（与 `DESIGN_V3.md` §4 一致）：停靠/多窗口/主题/快捷键体系、插件面板、每种资产定制
编辑器、时间线/材质图/蓝图、多用户协同、文件级文本编辑器。也不做：真实 LLM 调用、Rust 侧改动、
npm 依赖、打包器、构建步骤。

> Studio 不保存"只存在于 UI 里"的场景状态：场景、revision、日志、撤销快照都以服务端为准；
> 浏览器只持有当前对话展示、待审核草稿（`pending`）与视口模式，刷新后这些 UI 态会重置，
> 服务端状态不受影响。

## 2. 快速开始

环境：**Node ≥ 18**（实测 `v24.15.0`）；零 npm 依赖、零构建、零 Rust 改动。需要浏览器（Chrome/Edge 实测）。

```powershell
cd engine/apps/studio
node server.mjs
# 启动后打印：
#   URL      http://127.0.0.1:4173
#   Mode     mock（本地演示数据；未连接真实引擎 / LLM / 渲染）
#   ...
```

- 打开 `http://127.0.0.1:4173/`。
- 改端口：`PORT=4174 node server.mjs`（PowerShell 用 `$env:PORT=4174; node server.mjs` 或 `$env:PORT='4174'; node server.mjs`）。
  `HOST` 也可覆盖，默认 `127.0.0.1`（仅本机可访问；mock 没有鉴权，不建议暴露到外网）。
- 端口被占用时会打印明确提示并退出 1，例如：
  `[studio] 无法监听 http://127.0.0.1:4173：端口已被占用（EADDRINUSE）。` + 建议 `PORT=4174`。
- 重置 mock：重启进程即可（状态只存在内存里；场景/命令批/渲染文件不会被写回）。
- 停止：`Ctrl+C`（SIGINT/SIGTERM 都会优雅关闭）。

不启动浏览器、只用命令行验证也可以：见 §8。

## 3. 四区与交互

固定四区（桌面 2×2：左上 Viewport、左下 提示/控制台、右上 变更审核、右下 状态；窄屏按
Viewport → 提示/控制台 → 变更审核 → 状态 单列堆叠）。顶栏只放品牌、当前场景、`MOCK` 标记、连接状态、刷新。

### 01 Viewport / 视口 / 运行

- 显示 `before` / `after` / `diff` 三张渲染图（URL 由 `/api/state` 的 `files` 给出），分段按钮切换；
- 覆盖层显示当前模式（BEFORE / AFTER / DIFF）与渲染来源（如 `out/demo/before.png`）；底部显示场景事实
  （实体/材质/分辨率/主光/主角）与渲染资产来源说明；
- **播放 / 暂停、重置是占位控件**：只切换"运行中（演示占位）"指示与进度扫光，不连接运行时、不产生帧；
- 加载失败 / 服务离线时显示明确占位（"无法连接 Studio 服务" / "图像加载失败"），不崩；
- 点击「变更审核」中的缩略图会把 Viewport 切到对应画面（移动端会滚回 Viewport）；切换 Viewport
  模式不会重建审核区，因此不会打断审核区滚动位置。

### 02 提示 / 控制台

- 单输入框（`maxlength=2000`、`Enter` 发送、`Shift+Enter` 换行、IME 组合输入安全、自动增高、字数计数）；
- 「示例提示」填入演示提示；"mock 规划器"标签与页内说明明确告知：**提示不会真正驱动 LLM**；
- 发送后：用户气泡 → "mock 规划器正在生成计划…" → 计划步骤逐条出现（客户端按 ~150ms 回放，
  `prefers-reduced-motion` 时一次性出现）→ `tool_call` 卡片（`apply({ expected_revision, dry_run, ops })`
  + 可展开完整参数）→ "等待审核" 状态；
- 提示不会改服务端状态；进入「待审核」后输入框与发送按钮禁用（先接受/拒绝再继续）；
- 错误（网络、4xx/5xx、响应形状不符）以红色系统行 + 状态区「最近错误」显示，输入内容保留；
- 首次发送后引导卡自动移除（避免挤占对话空间）；后续接受/拒绝/撤销/错误都以系统行追加。

### 03 变更审核

- **待审核**：`待审核` 药丸、`rev N → rev N+1`、`N ops · apply`、变更摘要、来源提示；
- **diff 摘要**：`entities` / `materials` 的 `+ added`、`− removed`、`~ changed` 与 `settings` 是否变化
  （形状与 `nx_scene::SceneDiff` 一致）；预览由 mock server 在 `/api/prompt` 中 dry-run 计算，**不落盘**；
- **before / after / diff 缩略图**（点击在 Viewport 查看；标注 demo/out/占位 来源）；
- **计划操作**与可展开的原始 batch JSON（接受时实际提交的 `batch`）；
- **按钮**：`接受并应用`（`POST /api/apply`，带 `expected_revision` 与来源 `prompt`）→ 更新状态、
  Viewport 切到 After、助手消息标为「已接受」；`拒绝`（仅丢弃浏览器里的 pending，不发请求、不改场景）；
  `撤销上一变更`（`POST /api/undo`，有待审核批次时禁用，避免制造过期批次）；
- **CAS 过期**：若服务端 revision 已领先于批次 `expected_revision`，接受前即禁用并给出黄色警告；
  若仍被服务端以 `409 C_REVISION` 拒绝，显示红色错误 + 刷新状态，保留 pending 供拒绝；
- 空态显示"当前没有待审核变更"、最近一次操作结果（已接受 / 已拒绝 / 已撤销）与流程提示；
- 离线时显示"无法连接 Studio 服务"与「重试连接」。

### 04 状态

- **revision** 大号显示、可撤销快照数、`待审核` / `撤销栈` chips；
- **自检**：API 在线/离线、渲染来源（demo / out 回退 / 占位 SVG / 离线）、校验模式（`形状校验`，mock 未接真实
  schema 校验）、引擎测试（`未接入`）；
- **指标**：`applies` / `undos` / 最近 `apply ms`（服务端实测内存事务耗时）/ 最近 `plan ms`
  （`/api/prompt` 响应中的 `timing.plan_ms`）；均为 mock 指标，不是引擎性能；
- **模型 / Provider**：`mock / nx-mock-planner` 与说明；
- **最近错误**：最近一次失败（含稳定 `code`、`hint`，可关闭）；
- **日志 / 审计**：来自 `state.log`（最新在上，含时间、`event`、`rev/ops/ms` 标签与消息；上限 200 条）。

## 4. 文件清单

| 文件 | 作用 |
| --- | --- |
| `index.html` | 静态页面骨架（顶栏 + 四区；不含任何内联脚本/样式） |
| `style.css` | 深色视觉、四区网格、响应式、动效与 `prefers-reduced-motion` 降级 |
| `app.js` | 全部客户端逻辑（fetch、分步回放、审核、撤销、错误/离线处理、DOM 渲染；vanilla JS，无框架） |
| `server.mjs` | mock server（Node 内置模块；静态/媒体/API；内存场景 + 事务 + 撤销；fixtures 与占位 SVG） |
| `smoke-test.mjs` | 零依赖冒烟测试（自起临时端口 + 起停 server；56 条断言） |
| `README.md` | 本文档：交互、mock 声明、API 契约、真实引擎映射与缺口、验证记录 |

**不修改** `engine/apps/studio/` 之外的任何文件；`engine/out/demo/*` 由 `nx_demo` 演示任务产出，
不归本应用写。`server.mjs` 启动时会读取 `engine/examples/nx/minimal_scene.json` 与
`warm_light_batch.json`（只读）；读不到时使用内嵌副本，页面仍可打开。

## 5. Mock 数据从哪来

| 数据 | 来源 | 说明 |
| --- | --- | --- |
| 场景 | `engine/examples/nx/minimal_scene.json` | 5 实体 / 3 材质；读不到或校验失败时用内嵌副本（`fixtures.scene` 会标明） |
| 演示命令批 | `engine/examples/nx/warm_light_batch.json` | `set_light sun`、`set_material ground`、`rename hero_cube → Ember Cube`；内嵌副本兜底 |
| mock 规划器 | `server.mjs` 内固定映射 | 任何非空提示都返回同一组暖光批；`plan` 会引用提示文本，但**提示不参与决策**；`note` 字段明示 |
| 预览 diff | mock 在内存里对当前场景 dry-run 后计算 | 与 `nx_scene::SceneDiff` 同形状；不修改状态/日志 |
| 场景事务 | `server.mjs` 内 JS 实现（镜像 `nx_commands` 子集） | 支持 `spawn/delete/set/set_transform/set_light/set_material/rename`；CAS、原子、校验、撤销栈 |
| 渲染图 | 优先 `engine/out/demo/{before,after,diff}.png`（`nx_demo` 产出）；否则 `engine/out/{before,after}.png` + `warm_diff.png` / `diff.png` 回退；再否则占位 SVG | 每张图独立判定；一套图必须三张齐全才采用，避免 before/after/diff 混搭 |
| 场景渲染 / 图像差异 | 不运行 | 画面是 `nx_demo` 的演示渲染对（before = rev 0，after = rev 1）；mock 不按每次 revision 重渲染 |

**与 `nx_commands` 对齐的语义**（mock 部分镜像，便于将来无痛换成真实引擎）：

- `expected_revision` 可选；提供且不等于当前 revision → `409 C_REVISION`，无副作用；
- 所有 op 在场景副本上执行；任一 op 失败或结果校验失败 → 整体不提交、不写日志、不压撤销栈；
- 成功 → `revision + 1`（即使 `ops: []`，与当前 `nx_commands` 行为一致：空 diff、revision +1）；
- 撤销 → 弹出最近一次提交前的快照（场景 + revision），**不**回滚审计日志；最多 32 层；无 redo；
- 校验错误码沿用 `C_*`（命令层）与 `E00x`（场景层 `details` 内）；HTTP 状态码见 §6.7；
- 命令批形状沿用 `deny_unknown_fields` 风格：未知字段 400 `C_PARSE`。

**与真实 `nx_commands` 的差异**见 §7.2（校验子集、无持久化、无 redo/checkpoint 等）。

## 6. HTTP API 契约（mock 与未来真实引擎保持同样端点）

真实引擎接入时**保持以下 4 个端点 + 3 个图片 URL 不变**；`/api/state` 的 `revision`、`scene_summary`、
`files`、`log`、`model` 与 `/api/prompt` 的 `plan`、`tool_call`、`requires_review` 是核心字段，其余
（`media`、`preview`、`outcome`、`metrics`、`fixtures`、`server`、`timing`、`assistant_message`、`note`）
是 Studio 契约扩展，真实服务可缺省——UI 已按缺省降级（§6.8）。

### 6.1 通用约定

- 仅本机 `127.0.0.1`；JSON UTF-8；`Content-Type: application/json; charset=utf-8`；所有响应 `Cache-Control: no-store`、
  `X-Content-Type-Options: nosniff`、`Referrer-Policy: no-referrer`。
- 请求体上限 64 KiB（超过 → `413 E_BODY_TOO_LARGE`）；`ops` 上限 256；提示 1–2000 字符。
- 失败统一形状：`{ "error": "<人类可读消息>", "code": "<稳定错误码>", "hint"?: "...", "path"?: "...", "op_index"?: 0, "details"?: [...] }`
  （`error` 始终是字符串；`code` 稳定。真实引擎的 `CommandError.message` 映射到 `error`，其余字段保留）。
- 成功响应就是资源本身；`/api/apply`、`/api/undo` 额外带 `outcome` 顶层字段，其余字段与 `GET /api/state` 一致。
- 无鉴权、无 CORS 头（同源）；`OPTIONS` 返回 405。

### 6.2 `GET /api/state`

核心字段：

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `revision` | int ≥ 0 | 当前场景 revision（事务权威） |
| `scene_summary` | object | `id`, `title`, `revision`, `entities`, `materials`, `entity_ids[]`, `material_ids[]`, `hero`, `light{id,type,color,intensity}`, `active_camera`, `resolution{width,height}` |
| `files` | object | `{ before, after, diff }`：同源图片 URL（mock 固定 `/files/{before,after,diff}.png`） |
| `log` | array | 审计日志，**时间正序**；UI 反转为最新在上。条目：`seq, at(ISO), level(info/success/warn/error), event, message` + 可选 `revision, ops, revision_before, revision_after, apply_ms, undo_ms, undo_depth, prompt` |
| `model` | object | `provider, model, mode, label, note`；mock 为 `mock / nx-mock-planner` |

Studio 扩展（可缺省）：

| 字段 | 说明 |
| --- | --- |
| `media` | `{ before:{source,label,file,exists,bytes}, after, diff, expected, fallback }`；`source ∈ demo / out-fallback / placeholder`。缺省时 UI 以 `files` 为准、来源标签显示 `file` |
| `can_undo`, `undo_depth`, `undo_limit` | 撤销栈状态（UI 按钮与提示用；缺省时 `can_undo` 视为 `false`） |
| `metrics` | `applies, undos, last_apply_ms, last_undo_ms, undo_depth, uptime_s, started_at` |
| `fixtures` | `{ scene, batch }` 当前 fixture 来源（便于确认是否走了内嵌兜底） |
| `server` | `{ mode:"mock", version, contract:"studio-v0", host, port, engine_root }` |

### 6.3 `POST /api/prompt`

请求：`{ "text": "..." }`（仅此字段；1–2000 字符，trim 后非空）。

响应（**不修改任何状态、日志或 revision**）：

```json
{
  "plan": ["读取场景 …", "mock 规划器 …", "dry-run 预检通过 …", "调用 apply 工具 …"],
  "tool_call": {
    "name": "apply",
    "arguments": {
      "batch": {
        "expected_revision": 0,
        "dry_run": false,
        "ops": [
          { "op": "set_light", "id": "sun", "color": [1.0, 0.62, 0.3], "intensity": 12000.0 },
          { "op": "set_material", "material": "ground", "base_color": [0.3, 0.22, 0.12, 1.0] },
          { "op": "rename", "id": "hero_cube", "name": "Ember Cube" }
        ]
      }
    }
  },
  "requires_review": true,
  "assistant_message": "已生成 3 个操作的变更批：…",
  "preview": {
    "revision_before": 0,
    "revision_after": 1,
    "diff": {
      "revision_before": 0, "revision_after": 1, "settings_changed": false,
      "added_entities": [], "removed_entities": [], "changed_entities": ["hero_cube", "sun"],
      "added_materials": [], "removed_materials": [], "changed_materials": ["ground"]
    },
    "ops": [{ "index": 0, "op": "set_light", "summary": "sun · color [1, 0.62, 0.3] · intensity 12000" }],
    "summary": "暖色主光 + 暖色地面 + 主角重命名",
    "files": { "before": "/files/before.png", "after": "/files/after.png", "diff": "/files/diff.png" },
    "media": {}
  },
  "model": { "provider": "mock", "model": "nx-mock-planner", "mode": "mock", "note": "…" },
  "note": "mock：提示不会真正驱动 LLM；…",
  "timing": { "plan_ms": 0.48 }
}
```

- `plan`：面向人的计划步骤（UI 逐条回放）；`tool_call`：唯一支持的 `apply`，参数 `batch` 可直接作为
  `/api/apply` 的 `{"batch": …}` 提交；
- `preview` 是 Studio 扩展：mock 在内存里 dry-run 同一批次后返回 diff 摘要/ops 摘要；缺省时 UI 仍可审核
  （显示 ops 与图片，"diff 预览不可用"）；
- `requires_review: true` 为 v0 唯一支持模式；若返回 `false`，UI 报错并**不会**自动提交（自动权限档未接）；
- mock 对任何提示都返回同一组暖光批；`timing.plan_ms` 是 mock 规划耗时（非 LLM 延迟）。

错误：缺 `text` / 非字符串 / 空串 / 未知字段 / 超长 → `400 E_BAD_REQUEST`；非法 JSON → `400 E_BAD_JSON`；错误方法 → `405`。

### 6.4 `POST /api/apply`

接受的请求体（二选一，不能混用）：

```json
{ "batch": { "expected_revision": 0, "dry_run": false, "ops": [ /* ... */ ] }, "prompt": "可选：来源提示（写入审计）" }
```

```json
{ "ops": [ /* ... */ ], "expected_revision": 0, "dry_run": false, "prompt": "可选" }
```

- 顶层允许字段：`batch | ops | expected_revision | dry_run | prompt`；`batch` 内允许：`expected_revision | dry_run | ops`；
  其它字段 → `400 C_PARSE`；`batch` 与 `ops/expected_revision/dry_run` 同时出现 → `400 E_BAD_REQUEST`。
- `ops` 必须是数组（≤256）；`expected_revision` 若提供必须是非负整数；`dry_run` 若提供必须为布尔且**必须为 `false`**
  （`true` → `400 E_DRY_RUN`；预览由 `/api/prompt` 的 `preview` 完成。真实引擎可在 `/api/apply` 另行支持 dry-run，
  Studio v0 不发送）。
- 事务语义：先做 CAS（`expected_revision` 与当前 revision 比较，不一致 → `409 C_REVISION`、无副作用）；在副本上
  依次执行 ops；校验结果场景；全部成功才提交（`revision + 1`、压入撤销快照、写审计日志）。
- 成功：`200`，返回更新后的 state 字段 + `outcome`：

```json
{
  "outcome": {
    "kind": "apply", "dry_run": false, "applied_ops": 3,
    "revision_before": 0, "revision_after": 1,
    "diff": { /* SceneDiff */ }, "apply_ms": 0.28
  },
  "revision": 1,
  "scene_summary": { /* 更新后 */ },
  "can_undo": true,
  "undo_depth": 1,
  "log": [ /* 含最新 apply 条目 */ ]
}
```

- 失败：`400 C_PARSE`（形状/未知字段/未知 op）、`400 E_DRY_RUN`、`409 C_REVISION`、`422 C_*`（命令/校验失败，
  带 `path`/`op_index`/`details`）。**任何失败都不会改变场景、revision、日志或撤销栈。**

### 6.5 `POST /api/undo`

- 请求体可省略（mock 读取并忽略）；无参数。
- 弹出最近一次应用前保存的快照（场景 + revision），返回更新后的 state + `outcome{kind:"undo", revision_before, revision_after, diff, undo_ms}`；
- 回滚审计日志**不会**被撤销（日志追加一条 `undo`）；`undo` 本身不进入撤销栈（无 redo）；
- 撤销栈为空 → `409 C_NO_UNDO`（`hint` 提示先接受变更）；成功后可再次 apply；撤销多级按快照逐层回退；
- 与 `nx_commands::SceneStore::undo` 行为一致（除无 redo/restore 接口外）。

### 6.6 媒体与静态资源

| 路由 | 行为 |
| --- | --- |
| `GET /`、`/index.html`、`/style.css`、`/app.js` | 静态文件（正确 MIME；只服务这 4 个白名单文件，其余路径 404 JSON；不含目录遍历） |
| `GET /files/before.png`、`/files/after.png`、`/files/diff.png` | 优先真实渲染；缺失时返回**占位 SVG（HTTP 200，`image/svg+xml`）**，页面不崩且明确标注 |
| 其他 `/files/*` | `404 E_NOT_FOUND` JSON |

渲染资产解析顺序（每次请求实时判定，刷新即可发现新文件）：

1. `engine/out/demo/{before,after,diff}.png` 三张齐全 → 整套采用（`source: "demo"`）；
2. `engine/out/before.png` + `after.png` + `warm_diff.png`（或 `diff.png`）齐全 → 整套回退（`source: "out-fallback"`）；
3. 都不完整 → 逐张尽力寻找，缺失的用内置占位 SVG（`source: "placeholder"`）。

响应头：`X-Studio-Media-Key: before|after|diff`、`X-Studio-Media-Source`、`X-Studio-Media-File`；
占位时另有 `X-Studio-Media-Missing: true`，内容为 640×360 SVG，写明 `RENDER ASSET MISSING`、
期望路径 `engine/out/demo/<key>.png` 与"运行 nx_demo 生成演示渲染后，点击刷新"。

UI 对应表现：渲染来源 chip（`out/demo/before.png` / `placeholder svg`）、`渲染: demo | out 回退 | 占位 SVG`
chip 与底部说明；缺图时显示黄色提示"缺少 out/demo 与 out 回退 → 占位 SVG"；`/api/state` 的 `media`
提供逐张 `source/file/exists/bytes`。若真实服务不返回 `media`，UI 仅依据 `files` URL 显示 `file` 来源。

### 6.7 错误格式与状态码

```json
{ "error": "entity 'ghost' 不存在", "code": "C_MISSING", "path": "entities.ghost", "op_index": 0 }
```

| HTTP | code（示例） | 触发 |
| --- | --- | --- |
| 200 | — | 成功（含占位 SVG） |
| 400 | `E_BAD_JSON` | 请求体不是合法 JSON |
| 400 | `E_BAD_REQUEST` | `/api/prompt` 形状错误；apply 混用 `batch` 与 `ops/...`；空 body 提示 |
| 400 | `C_PARSE` | 批次/op 形状错误、未知 op、未知字段、`ops` 非数组、`expected_revision`/`dry_run` 类型错误、空 apply body |
| 400 | `E_DRY_RUN` | `/api/apply` 收到 `dry_run: true` |
| 404 | `E_NOT_FOUND` | 未知 API / 静态路径 / 非白名单文件 / `/files/*` 未知名 |
| 405 | `E_METHOD_NOT_ALLOWED` | 方法不对（带 `Allow` 响应头） |
| 409 | `C_REVISION` | `expected_revision` 与当前 revision 不一致 |
| 409 | `C_NO_UNDO` | 没有可撤销快照 |
| 413 | `E_BODY_TOO_LARGE` | 请求体 > 64 KiB |
| 422 | `C_MISSING` / `C_EXISTS` / `C_ID` / `C_NO_CHANGES` / `C_NO_COMPONENT` / `C_FORBIDDEN_PATH` / `C_PATH_NOT_FOUND` / `C_VALIDATION` | 命令执行或场景校验失败；`C_VALIDATION` 的 `details` 为 `[{code,message,path?,hint?}]`（`E001`–`E009` 场景层错误码） |
| 500 | `E_ASSET_MISSING` / `E_INTERNAL` | 静态资源缺失 / 未预期异常（mock 正常不会触发） |

### 6.8 op 列表与校验（mock 镜像 `nx_commands` 子集）

| `op` | 字段 | 规则 |
| --- | --- | --- |
| `spawn` | `id`, `entity` | id 匹配 `[A-Za-z_][A-Za-z0-9_-]{0,63}`；已存在 → `C_EXISTS`；结果场景必须校验通过（如 `mesh.material` 引用存在） |
| `delete` | `id` | 不存在 → `C_MISSING` |
| `set` | `path`, `value` | 只能修改**已存在**字段（点路径可进数组下标，如 `entities.hero_cube.transform.translation.1`）；`revision`/`version` 根路径 → `C_FORBIDDEN_PATH`；赋值后必须通过场景校验 |
| `set_transform` | `id`, `translation?`, `rotation_euler_deg?`, `scale?` | 至少一个字段，否则 `C_NO_CHANGES`；向量须为 3 个有限数字 |
| `set_light` | `id`, `color?`, `intensity?` | 至少一个字段，否则 `C_NO_CHANGES`；目标须有 `light` 组件，否则 `C_NO_COMPONENT`；`intensity` 有限且 ≥ 0 |
| `set_material` | `material`, `base_color?`, `metallic?`, `roughness?`, `emissive?` | 至少一个字段，否则 `C_NO_CHANGES`；材质不存在 → `C_MISSING`；`base_color` 4 个 `[0,1]` 分量、`metallic` `[0,1]`、`roughness` `(0,1]`、`emissive` 3 个有限数字 |
| `rename` | `id`, `name` | 实体不存在 → `C_MISSING`；`name` 空串 → 结果校验失败 `C_VALIDATION` |

场景校验（mock 子集）：`version=1`；`revision` 非负整数；`settings.width/height ∈ 1..=8192`；
`clear_color` 3 个非负有限数；`active_camera` 存在且有 camera 组件；实体 id 合法、`name` 非空、`tags` 非空字符串；
`transform` 各向量 3 个有限数；`mesh.material` 引用存在；camera `fov_deg ∈ (0,180)`、`near > 0`、`far > near`；
light `type ∈ {directional, point}`、`color` 3 个有限数、`intensity ≥ 0`；material 取值如上。
**不是**完整 `nx_scene`：`spawn` 的 `entity` 未知字段等未全部拒绝，`file:line:col` 报错未接。

**UI 对真实引擎响应的降级**：`preview` 缺省 → 显示 ops 与图片、diff 显示"未包含预览"；`media` 缺省 → 来源显示 `file`；
`outcome` 缺省 → 时间/rev 用当前 state 兜底；`requires_review: false` → 明确报错不自动提交；`can_undo`/`undo_depth`
缺省 → 撤销禁用；`files` URL 必须是同源路径（`/` 开头）；以 `http(s)://` 或 `//` 开头的外部 URL 会被忽略并回退到
`/files/<key>.png`（避免把页面变成任意外链图片查看器）。

## 7. 接真实引擎：端点映射与缺口

### 7.1 端点映射（**端点保持不变**）

| Studio 端点 | 真实引擎实现（建议） | 契约注意点 |
| --- | --- | --- |
| `GET /api/state` | `nx_commands::SceneStore` 的当前场景/revision + 场景摘要；渲染产物 URL；审计日志；当前 provider/model/role 配置 | 必须保留 `revision`、`scene_summary`、`files`、`log`、`model`；`can_undo` 建议提供；`media`/`metrics` 可选 |
| `POST /api/prompt` | `nx_llm_api`（DeepSeek / OpenAI 兼容 provider，或 mock provider）→ tool loop（`apply` 工具，JSON Schema 同 §6.3）→ `CommandBatch::parse`；用 `SceneStore::apply(dry_run=true)` 生成 `preview.diff`；`requires_review` 按权限档 | 保持 `plan`、`tool_call{name:"apply",arguments:{batch}}`、`requires_review`；`plan` 可由模型推理/工具流生成；流式传输是后续扩展（SSE/WS），v0 是一次性 JSON + 客户端分步回放 |
| `POST /api/apply` | `CommandBatch::parse` → `SceneStore::apply` → 写回 scene 文件（git）→ 重渲染 before/after + `nx_image_diff` → 返回 state | `expected_revision` 走引擎 CAS；失败时把 `CommandError` 映射为 `{error:message, code, hint, path, op_index, details}` 与 §6.7 的 HTTP 状态；`dry_run` 若支持需另定（v0 禁 true） |
| `POST /api/undo` | `SceneStore::undo` → 重渲染 → 返回 state | 与 `nx_commands::SceneStore::undo` 对齐（无 redo/restore 时保持 409 `C_NO_UNDO`）；审计日志追加不回收 |
| `GET /files/{before,after,diff}.png` | 真实渲染产物（按 revision 的 before/after 帧 + `nx_image_diff` 差异图）；可由 `nx_bevy_render` + `nx_image_diff` 生成 | 缺图时继续返回占位 SVG（或 404；UI 对 404 会显示"图像加载失败"占位，不崩）；URL 保持 `/files/<key>.png` 或由 `files` 返回其它同源路径 |
| 新端点（可选，后续） | `/api/stream`（SSE）、`/api/validate`、`/api/test`、`/api/eval`、`/api/checkpoint`、`/api/restore`、`/api/redo`、`/api/explain`、`/api/artifacts`、`/api/traces` | 不改变 v0 的 4 个端点与 3 个图片 URL；Studio 可渐进接入 |

### 7.2 缺口清单（mock → 真实引擎必须补的）

1. **LLM / Agent**：mock 规划器是固定映射，没有 DeepSeek/OpenAI 调用、没有真实 `plan` 生成、没有多轮工具错误回喂与重试、
   没有 streaming（当前是客户端 150ms 分步回放）、没有 token/延迟/成本、没有上下文选择（当前场景/选中实体/最近错误）、
   没有 GBNF/约束解码与工具白名单/预算。对应 `nx_llm_api`、`nx_llm_provider_openai`、`nx_llm_agent`/`nx_proto`。
2. **事务与持久化**：mock 只镜像 `nx_commands` 子集（无 redo/restore/checkpoint/branch/undo_limit 配置/文件写回/git 集成）；
   状态全在内存，重启即回到示例场景；无并发/多客户端锁（仅单进程 + 请求内 CAS）；审批失败不落审计；空 `ops` 允许
   （与当前引擎一致）但真实场景校验更严格。
3. **校验**：只做场景规则子集（§6.8），没有完整 schema/`deny_unknown_fields`、没有 `file:line:col` 与修复建议、
   没有 WESL/着色器编译、材质/动画/UI/行为等其它格式校验。
4. **渲染与图像差异**：画面是静态演示对（`nx_demo` 的 before/after/diff），**不随当前 revision 或任意场景修改重渲染**；
   无实时视口/相机轨道/单步/帧序列；播放/暂停只是占位；`nx_image_diff` 的数值指标（差异像素、均方误差等）
   未进入 `state`（只显示图像）；`engine/out/demo` 缺失时回退到旧 `out/` 或占位 SVG。
5. **审核完整性**：只有结构化场景 diff，没有文件级/行级文本 diff；没有"受影响测试"（`tests/evals` 未接，状态区明确
   "引擎测试 未接入"）；没有 checkpoint/branch/历史浏览；拒绝只发生在浏览器（服务端无拒绝审计）；没有审核评论。
6. **状态 / 诊断**：没有真实运行统计、GPU/显存/推理耗时、构建状态、trace/explain、测试/评测结果；`metrics`
   是 mock 的内存事务耗时与规划耗时；日志仅内存 200 条。
7. **权限与安全**：无鉴权、无权限档（只读/建议/需确认/自动）、无 Gateway/密钥保管/预算/限流/审计；仅绑定 `127.0.0.1`；
   `requires_review=false`（自动档）会被 UI 明确拒绝；任何本地调用方可直接 `/api/apply`；无 CSP。
8. **会话 / 展示**：客户端对话记录、pending、视口模式不持久化（刷新丢失）；服务端不保存 pending；无多用户/协同；
   无音频/资产上传/资源搜索/拖入；无 WebGPU/嵌入式视口（Studio 是独立 Web 壳，符合"不进入引擎核心依赖图"）。
9. **与引擎错误对齐**：HTTP 状态与 `C_*`/`E00x` 映射是 mock 约定；真实引擎需要把 `CommandError`/`SceneErrors` 统一适配为
   §6.7 形状（尤其 400 vs 422 的边界、`details` 数组、`op_index` 在哪个 op 上报）。
10. **测试**：`smoke-test.mjs` 只覆盖 mock 契约与语义；没有与 `nx_commands`/`nx_llm_api` 的一致性对拍测试
    （同一批输入在 mock 与 Rust 引擎上的 outcome 是否一致），上真实引擎时应补。

## 8. 验证

环境：Windows 11 / PowerShell 5.1 / **Node v24.15.0** / Chrome headless（本机 `C:\Program Files\Google\Chrome\Application\chrome.exe`）。
未运行 Rust、未改 Rust 文件；`engine/out/demo/*` 是 `nx_demo` 演示任务生成的（本应用只读）。

> **端口备注**：本环境中默认端口 `4173` 被无关的本地服务占用（`node --experimental-strip-types ...\openmotion\server.ts`，
> PID 6008）。没有停止/触碰它；验证使用 `PORT=4175`（浏览器走查）、`4176`（缺图回退验证）与随机空闲端口（smoke-test）。
> 应用默认仍为 `127.0.0.1:4173`；`PORT` 可覆盖；端口占用时退出 1 并给出提示（已验证）。

### 8.1 自动化冒烟测试（随包交付）

```powershell
cd engine/apps/studio
node smoke-test.mjs
```

脚本用 Node 内置模块在随机空闲端口自起 `server.mjs`，跑完自动停止；**56 条断言全部通过**（`RESULT pass=56 fail=0`），覆盖：
静态资源/媒体、state 契约、prompt 不改状态、apply（CAS/revision/diff/日志/场景变更）、stale 409、undo（含空栈 409）、
ops-only 请求体、空 `ops` 批（revision +1、空 diff）、9 类形状/命令错误、原子回滚（中途失败不改 revision/日志/撤销栈）、多级 undo、`spawn`/`set_transform`/`set`、
非法 id、禁止 `set revision`、405/404、`server.mjs` 与路径穿越不可读、最终清理回 rev 0。

### 8.2 手动验证（PowerShell / curl，本轮实际执行）

启动后台进程并记录 PID（可改用任意空闲端口）：

```powershell
cd engine/apps/studio
$env:PORT='4174'
$out = Join-Path (Get-Location) '.run.out.log'
$p = Start-Process -FilePath node -ArgumentList 'server.mjs' -WorkingDirectory (Get-Location) `
  -PassThru -RedirectStandardOutput $out -RedirectStandardError '.run.err.log' -WindowStyle Hidden
Start-Sleep -Milliseconds 900
Write-Host "PID=$($p.Id)"
```

基础读取与提示（PowerShell 5.1 的 `-Body` 对非 ASCII 会变 `?`：中文提示请写入 UTF-8 文件后用 `curl --data-binary @file`，
或直接用 Python/Node 客户端；下面用 ASCII 足够验证契约）：

```powershell
$base = 'http://127.0.0.1:4174'
Invoke-RestMethod "$base/api/state" | ConvertTo-Json -Depth 4
$body = '{"text":"warm key light, warmer ground, rename the red cube"}'
$prompt = Invoke-RestMethod "$base/api/prompt" -Method Post -ContentType 'application/json' -Body $body
$prompt.plan; $prompt.tool_call.name; $prompt.requires_review; $prompt.preview.diff
# 取 tool_call.arguments.batch 提交（建议用 curl 以保留嵌套 JSON 形状）：
$json = $prompt.tool_call.arguments.batch | ConvertTo-Json -Depth 12 -Compress
$payload = '{"batch":' + $json + '}'
[System.IO.File]::WriteAllText((Join-Path (Get-Location) '.batch.json'), $payload)
curl.exe -s -X POST "$base/api/apply" -H "Content-Type: application/json" --data-binary "@.batch.json"
curl.exe -s -X POST "$base/api/undo"
Stop-Process -Id $p.Id   # 结束时务必停止后台服务
```

本轮用临时 PowerShell 脚本（UTF-8 BOM；已删除，不随包交付）对 `PORT=4175` 的全新实例执行了 **57 条断言，全部通过**：

- `GET /` 200 html（含四区）、`/style.css`、`/app.js` 200、`/files/{before,after,diff}.png` 200（`image/png`，`X-Studio-Media-Source: demo`）；
- `GET /api/state`：字段齐全、`revision=0`、5 实体/3 材质、`provider=mock`、`media` 全部 demo；
- `POST /api/prompt`：200、`plan` 4 步（UTF-8 提示原样保留）、`tool_call.arguments.batch.ops=3`、`expected_revision=0`、`requires_review=true`；
  **随后 state 的 revision/日志条数/`can_undo` 均未变**；
- `POST /api/apply`：200、rev 0→1、`outcome.diff` 含 `hero_cube/sun/ground`、`scene_summary.light = [1,0.62,0.3]@12000`、日志新增 `apply`、`can_undo=true`；
- `POST /api/undo`：200、rev→0、light 恢复 `[1,0.93,0.84]@10000`、日志新增 `undo`、`can_undo=false`；再次 undo → `409 C_NO_UNDO`；
- 错误：prompt 空/未知字段/坏 JSON（400）；ops 非数组/未知 op/未知字段/dry_run=true（400）；`C_NO_CHANGES`、`C_MISSING(op_index=0)`、
  `C_VALIDATION(details)`（422）；CAS 过期（409）；中途失败原子回滚（op_index=1，revision/日志/撤销栈不变）；
- 路由：`GET /api/apply` → 405；未知 API/静态、`/server.mjs`、`/files/../server.mjs` → 404；
- 扩展 op 与多级 undo：`spawn + set_transform` → rev1；`rename` → rev2；undo 两次 → rev0 且 marker 移除；`set` 嵌套数组路径成功；
  非法 spawn id `C_ID`、坏材质引用 `C_VALIDATION`、`set revision` `C_FORBIDDEN_PATH`；最终回到 rev0，日志含 apply/undo 审计。

### 8.3 浏览器走查（headless Chrome + 内置 CDP；脚本为一次性工具，不随包交付）

在 1440×900 与 390×844 下真实加载、点击、截图；**无 JS 异常**（控制台仅有测试主动触发的 409 与离线网络错误）。结果：

| 场景 | 观察到的结果 |
| --- | --- |
| 初始 | `服务在线`、rev 0、四区标题齐全、Before 图加载（`/files/before.png?v=0-…`）、`渲染: demo`、接受/拒绝/撤销均禁用、空审核态 |
| 填示例 + 发送 | 计划 4 步依次出现、`tool_call` 行 `apply({expected_revision: 0, dry_run: false, ops: 3 })`、"等待审核"、审核 chip=待审核、接受/拒绝启用、输入禁用、undo 禁用 |
| 审核内容 | 待审核卡（rev 0 → 1、3 ops、摘要、来源提示）、diff（`~ hero_cube`、`~ sun`、`~ ground`、settings 无变化）、3 张缩略图、3 条 ops、原始 batch 可展开 |
| 视口交互 | 分段按钮 After → 图片切 after、审核区滚动位置保持；点 Diff 缩略图 → Viewport=DIFF；播放 → "暂停"/运行中 chip/进度条；重置 → Before 且停止 |
| 接受 | rev 1、Viewport 自动 After、助手消息「已接受」/工具「已应用」、审核 chip=已接受、最近操作卡、日志新增 apply、撤销启用、输入恢复 |
| 撤销 | rev 0、Viewport 自动 Before、助手消息「已撤销」、审核 chip=已撤销、最近操作卡、日志新增 undo、撤销禁用 |
| CAS 冲突 | 绕过 UI 直接 `fetch('/api/apply')` 提交同批（rev→1）后点接受：显示 `应用失败 C_REVISION` + `revision 已变化` 警告；state 刷新为 rev 1；接受禁用、拒绝可用；拒绝后 pending 清空、rev 保持 1，随后可正常撤销回 0 |
| 离线/恢复 | CDP 断网后点刷新：顶栏"服务离线"、Viewport 占位"无法连接 Studio 服务"、审核"重试连接"、状态"最近错误 E_NETWORK"、输入/发送禁用；恢复网络后点刷新 → 全部恢复（在线、图片可见、错误清除、输入可用） |
| 移动端 390×844 | 无横向溢出（`scrollWidth=390`）；四区按 Viewport → 提示 → 审核 → 状态堆叠；审核区 3 张缩略图与 3 条 ops 全可见；接受/拒绝整行、撤销换行 |

走查截图属一次性验证产物，按收尾要求未随包保留；上述界面状态可由 `node server.mjs` + 示例提示直接复现。

### 8.4 媒体缺失回退验证

把 `server.mjs / index.html / style.css / app.js` 临时复制到一个没有 `examples/` 与 `out/` 的子目录并启动（`PORT=4176`，
验证后已删除临时目录并停止进程）：

- `GET /` 200（页面可打开）；`fixtures` 显示内嵌场景/批；启动日志含 `fixture.fallback`；
- `GET /api/state`：`media.*.source = placeholder`；`GET /files/before.png` → `200 image/svg+xml`，
  `X-Studio-Media-Source: placeholder`、`X-Studio-Media-Missing: true`，内容为 `RENDER ASSET MISSING` 占位 SVG；
- `POST /api/prompt`（4 步计划/3 ops）、`POST /api/apply`（rev→1）、`POST /api/undo`（rev→0）均正常；
- 页面走查确认（临时副本，未留图）：Viewport 显示占位 SVG、`渲染: 占位 SVG`、底部黄色提示"缺少 out/demo 与 out 回退 → 占位 SVG；运行 nx_demo 后刷新"、
  状态自检"渲染 占位 SVG"、日志有 fixture.fallback 警告。**未崩、未白屏。**

### 8.5 端口占用行为

在 `4173` 被上述无关服务占用时直接执行 `node server.mjs`：退出码 1，输出
`[studio] 无法监听 http://127.0.0.1:4173：端口已被占用（EADDRINUSE）。` 与 `PORT=4174` 建议；`4173` 上原服务不受影响。
验证用的 `4175` / `4176` 进程与 smoke-test 子进程均已停止，无残留监听。

## 9. 设计取舍

- **四区固定，不做编辑器框架**：没有 dock/tab/主题/布局持久化；窄屏只重排四区，不隐藏功能。
- **查看器 + 审批台**：命令/计划/工具调用是主要信息；画面与 diff 用于审核；没有拖拽、gizmo、时间线、属性面板。
- **状态以服务端为准**：UI 不计算 revision/diff/undo 状态；`pending` 只是审核草稿；撤销/刷新后与 `/api/state` 重新对齐。
- **mock 显式化**：`MOCK` 徽标、规划器标签、`note`、页内引导、图片占位、`引擎测试 未接入`、`形状校验` 等不做"假装已接引擎"的包装。
- **零依赖、零构建**：`fetch` + 原生 DOM；没有 React/Vite/打包器；`server.mjs` 只用 `node:http/fs/path/url`。
- **错误优先可见**：网络失败/4xx/409/校验失败均在触发处（对话行、审核区、状态区）显示，并保留可恢复状态（pending 不丢、
  输入不丢、可刷新重连）；不清空用户输入或已读状态。
- **安全基线**：只绑定回环地址、静态文件白名单、媒体路由白名单、API 错误不泄露内部堆栈（除非 `STUDIO_DEBUG=1`）、
  动态文本一律 `textContent`（不拼 `innerHTML`）、`files` 仅接受同源路径；mock 无鉴权，仅用于本机演示。

## 10. 与 `DESIGN_V3.md` §4 对照

| §4 要求 | 本原型 | 说明 |
| --- | --- | --- |
| 视口/运行：运行/暂停/单步/重开、相机、点选、画面/序列帧 | 只做 before/after/diff 切换 + 播放/暂停占位 + 重置 | 真实运行/相机/点选/序列帧需运行时与 WebGPU/嵌入视口；当前明确标注"演示占位" |
| 提示/控制台：输入框（自然语言或命令）、流式计划与工具调用、上下文选择、粘贴代码 | 输入框 + 客户端分步回放计划与 `apply` tool_call；无流式传输/上下文选择/代码粘贴模式 | 见 §7.2 第 1 条；`plan`/`tool_call` 是真实契约，回放只是展示 |
| 变更审核：文件 diff + 画面 before/after + 受影响测试；接受/拒绝/回滚/检查点/分支；历史与审计 | 结构化场景 diff（`SceneDiff`）+ before/after/diff 图 + ops/原始 batch；接受/拒绝/撤销；日志与最近操作；无文本 diff/受影响测试/检查点/分支/redo | 目前是"极薄"最小闭环；历史以 `log` 呈现 |
| 状态：错误、日志、统计、测试、模型/显存/推理耗时、构建 | revision、错误、日志、mock 自检与指标、provider/model、场景事实 | 测试/构建/显存/推理耗时未接，界面显式标"未接入" |
| 网页应用、轻量、独立于引擎核心 | 静态 Web 壳 + Node 内置模块 mock server；不写 Rust、不依赖引擎 | 符合"删掉 Studio 不影响构建/运行"；未来由引擎本地起服务或嵌入 WebView |
| 不做停靠/多窗口/主题/插件面板/定制编辑器 | 未做 | 固定四区、单一深色主题 |
