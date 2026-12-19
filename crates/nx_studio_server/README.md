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
- **P2-1 项目状态持久化 + 诊断**：`--state-file`（默认 `engine/out/studio/project_state.json`）、`--fresh`、
  `--no-persist`；默认启动时若 state 文件存在且有效则**恢复**当前场景（含 revision）、checkpoints（原 id）、
  审计日志（最近 200 条）、usage 与选中的模型 id；**不恢复** generation 与 undo/redo 栈（恢复后 generation=0、
  历史清空，文档/API 明确）。成功 apply/undo/redo/restore/checkpoint/model.switch/prompt 与启动时**原子自动保存**
  （临时文件 + rename；写失败只记日志/状态、不影响已成功请求）。state 文件损坏/不兼容 → 明确日志并回退
  `--scene`。新端点 `GET /api/persistence`、`GET /api/diagnostics`；`/api/state` 增加**精确 5 字段**
  `persistence: {enabled, path, resumed_on_start, saved_at, note}`（saved_at 可为 null）与 `links`。详见 §5.10、§6.6。
- **P2-1 运行时预览（烘焙帧序列，task-17）**：`GET /api/runtime` 描述符（`available/reason/.../fps/duration_s/loop/
  frame_count/frames/rendered/dirty/rendered_revision/rendered_generation/rendered_at/preview_ms`）；
  `POST /api/runtime/preview` 用自子进程（`--render-sequence-only` → `nx_bevy_render::render_scene_sequence`，一个
  Bevy App、180 s 超时、子进程 env 去掉 key）把当前场景的 `runtime`/`motion`/`animations`（`entity_transform_at`）采样烘焙为 `<out-dir>/preview/
  frame-000.png…`；`GET /files/preview/frame-NNN.png` 只服务**当前有效**预览的帧；**不改** scene/revision/generation/
  undo/checkpoint；**不持久化**帧。任何场景变更（apply/undo/redo/restore）或重启后预览失效：`dirty=true`、
  `rendered=false`、`frames=[]`、旧帧被删/404；只有再次 `POST /api/runtime/preview` 才恢复。无 runtime/motion/animator 的
  场景 `available=false`，preview → `422 E_NO_RUNTIME`；渲染失败/超时/缺帧 → `500 E_RUNTIME_RENDER`。详见 §5.13、§6.7。
- **P2-2 属性动画（2026-12-19，RFC-0008）**：LLM prompt + `apply` schema 已涵盖
  `animations` / `animator` 数据模型、easing/loop/speed 语义、`set` 路径与 `E012`；animator-only
  （无 `runtime`/`motion`）场景的 `GET /api/runtime` 返回 `available=true, reason=null`（默认 8 fps /
  2 s / 16 帧），`POST /api/runtime/preview` 通过原先的 `E_NO_RUNTIME` gate 并走同一烘焙路径。
  新增 prompt/状态/HTTP 测试覆盖；动画浏览器 E2E：`scripts/browser-animation-e2e.mjs`。
- **P2-2 模型资产（2026-12-19，RFC-0009）**：prompt + `apply` schema 文档化 `Entity.model`
  （glTF/GLB `path`、`material` 覆盖、`cast_shadow`、`E013`/`E004`、`set` 整体/null/子路径、
  `spawn` 带 model）；真实渲染器预检并加载 `assets/` 下模型，场景变更/回滚/归因沿用
  `nx_commands`；新增 3 个 prompt/schema tests（server lib 126）。模型浏览器 E2E：
  `scripts/browser-model-e2e.mjs`（digital-twin-showcase，18/18）。
- **P2-2 scene-material 图片贴图（2026-12-20，RFC-0011）**：prompt + `apply` schema 文档化
  `Material.{base_color_texture, metallic_roughness_texture, normal_texture, occlusion_texture,
  emissive_texture}` 的 `assets/...` 路径规则、E013、pattern 冲突 E008、sRGB/linear 语义、
  `set`/null（不新增 op）；新增 3 个 prompt/schema tests（server lib **129**）。材质浏览器 E2E：
  `scripts/browser-material-texture-e2e.mjs`（digital-twin-showcase，23/23）。
- **P2-2 遥测通道 + 材质绑定（2026-12-20，RFC-0012）**：prompt + `apply` schema 文档化 `Scene.telemetry`
  （unit / samples linear·step）与 `Scene.bindings`（material baseColor/emissive/metallic/roughness、input、from/to、
  映射与 E014、set 子路径）；新增 3 个 prompt/schema tests；`supports_runtime_preview` 纳入 telemetry/bindings，
  `RUNTIME_UNAVAILABLE_REASON` 更新为 `scene has no runtime, motion, animation or telemetry` 并新增 telemetry-only
  状态测试（server lib **133**）。遥测浏览器 E2E：`scripts/browser-telemetry-e2e.mjs`（digital-twin-showcase，9/9）。

> **前端归属**：`apps/studio/`（v2 前端、mock server、其 smoke）由 `studio-web` 并行维护，本 crate 不改它。
> 后端按 task-8/task-9 的 v2 契约 + task-12 的 P2-1 持久化契约 + task-17 的 runtime 契约实现，并兼容 P1 前端：
> apply/undo/redo/restore/checkpoint 的响应同时带**顶层 state 字段**（P1 `applyServerState(payload)`）与**嵌套
> `state` 副本**（v2 `payload.state`）；checkpoint/restore 另带 `checkpoint` / `outcome`。详见 §5.12。P2-1 对现有
> 字段只做**增量**（`/api/state` 新增 `persistence`/`runtime`/`links`，新端点只读或只烘焙预览），不破坏 v2 前端与
> 既有脚本；`runtime` 预览不写 state 文件、不改 revision/undo。
>
> **写范围**：只改 `engine/crates/nx_studio_server/**` 与 `engine/out/studio/**`。未改其它 crate 与 `apps/studio`。
> 未引入新的外部依赖（HTTP 层仍是 std-only HTTP/1.1；`tokio`/`serde`/`async-trait`/`futures-util` 已在
> `nx_demo` 使用）。`nx_commands` 的 `expected_generation`、`SceneStore::generation/redo/restore/try_new` 等新 API
> 已按最新源码接入。

---

## 1. 文件清单

| 路径 | 作用 |
| --- | --- |
| `src/main.rs` | 二进制入口：CLI、`--render-only` / `--render-sequence-only` 子进程模式、BOM 容错、加载场景、绑定、启动 |
| `src/config.rs` | CLI/env 解析、路径解析、`SensitiveKey`（`Debug` 脱敏）、常量（`CHECKPOINT_LIMIT=64` 等）、`ModelInfo` |
| `src/error.rs` | `StudioError` + `CommandError` → HTTP 状态映射（`C_*` / `E_*`；含 `C_GENERATION`/`C_NO_REDO`/`C_REVISION_OVERFLOW`、`E_NO_RUNTIME` 422、`E_RUNTIME_RENDER` 500） |
| `src/body.rs` | `prompt` / `apply`（含 `expected_generation`）/ `checkpoint` / `restore` / `model` / `runtime/preview`（空 body 或 `{}`）请求体校验 |
| `src/prompt.rs` | system prompt（revision + generation + 双 CAS 规则）、`apply` 工具 JSON Schema、op 中文描述 |
| `src/mock_provider.rs` | 离线 `ProviderAdapter`：流式发出 `apply` 工具调用（`warm_light_batch.json`） |
| `src/planner.rs` | provider 选择 + 审核门控 tool loop（在 store 克隆上真实 `apply` 预检；最多 3 次；token 累计） |
| `src/models.rs` | 模型目录 / readiness / 选择校验 / `?probe=1` provider `/models` 探测 / `model_info` |
| `src/usage.rs` | `UsageTotals`：requests / attempts / prompt/completion/reasoning/cached tokens |
| `src/media.rs` | 渲染子进程（单图 + **序列帧**：临时 scene → `--render-sequence-only` → 180 s 超时/杀子进程/stderr 裁剪/清 key env；`clear_preview_frames`）、场景 JSON 写盘、copy、`nx_image_diff`、输出裁剪 |
| `src/persistence.rs` | **P2-1** state 文件 v1：`PersistedState`/`PersistedCheckpoint`、严格加载校验（版本/scene/snapshot/唯一 id/裁剪日志≤200、检查点≤64）、原子保存（临时文件 + rename）、`PersistenceInfo`（`/api/state.persistence` 5 字段 + `/api/persistence` 详情） |
| `src/state.rs` | `StudioState`：store、日志、指标、usage、检查点、模型选择、**持久化状态/恢复/自动保存/redo_depth/错误计数**、**runtime 预览状态/描述符/烘焙/失效**、apply/undo/redo/checkpoint/restore 编排、diagnostics |
| `src/server.rs` | std-only HTTP/1.1 解析/路由/响应、静态与 `/files/*`（含 `/files/preview/frame-NNN.png` 白名单）、15 个 API 处理器（+`/api/persistence`、`/api/diagnostics`、`/api/runtime`、`/api/runtime/preview`）、prompt 响应组装、错误诊断计数 |
| `scripts/smoke.ps1` | mock 模式 v2 + P2-1 契约冒烟：主流程 **247** 条断言（含 persistence/diagnostics/state 文件内容 + minimal 场景 runtime 不可用/422/白名单）+ 自起隔离服务器的 restart-resume 生命周期（默认/暂停/恢复/损坏/--fresh/--no-persist/写失败）。要求主 server 用 `--fresh --state-file out/studio/verify/smoke-state.json` 启动 |
| `scripts/runtime-smoke.ps1` | **P2-1 runtime 真 GPU 验证**（自起停隔离 server：orbit-showcase 16 帧烘焙、16 帧互异 640×360、apply→dirty→再 preview、checkpoint 保持/undo/redo/restore 失效、重启不恢复、minimal 422/白名单/405；**62** 条断言，见 §8.7）。`-Port 4187`（占用时自动找空闲端口，本轮用 4192）；不碰默认 state |
| `scripts/live.ps1` | 真实 DeepSeek v2 验证：models/probe → flash prompt→apply→undo/redo → checkpoint → 切 v4-pro prompt→apply → restore → undo/redo → 切 mock prompt → 切回 flash → usage（**38** 条断言，保存证据；P2 前实测；启动命令见 §8.4） |
| `scripts/browser-e2e.mjs` | headless Chrome（CDP，零 npm 依赖）驱动 v2 前端走完整 UI 流程（**58** 条断言 + 5 张截图；P2 后重跑通过） |
| `scripts/browser-animation-e2e.mjs` | headless Chrome（CDP，零 npm 依赖）跑 fresh 真实后端 + `animation-showcase.json`：scrub 烘焙/暂停在目标帧、改 animator speed→apply→dirty、dirty scrub 再烘焙、移除 animator；**13** 条断言 + 2 张截图（2026-12-19 通过） |
| `scripts/browser-model-e2e.mjs` | headless Chrome（CDP，零 npm 依赖）跑 fresh 真实后端 + `digital-twin-showcase.json`：MODEL 字段初值、material override 真实重渲染、非法 path E013 回滚、cast_shadow 切换、清空 path 移除 model；**18** 条断言 + 5 张截图（2026-12-19 通过） |
| `scripts/browser-material-texture-e2e.mjs` | headless Chrome（CDP，零 npm 依赖）跑 fresh 真实后端 + `digital-twin-showcase.json`：五贴图输入预填、pattern+texture E008 回滚、pattern→texture 切换（rev1，真实渲染变化）、emissive_texture 清除（rev2）、非法路径 E013 回滚；**23** 条断言 + 6 张截图（2026-12-20 通过） |
| `scripts/browser-telemetry-e2e.mjs` | headless Chrome（CDP，零 npm 依赖）跑 fresh 真实后端 + `digital-twin-showcase.json`：2 通道/3 绑定、runtime descriptor 20 帧、Settings 遥测计数、scrub → frame 10 / t 1.00 s、20 帧烘焙、峰值帧≠frame 0、无 JS/console 错误；**9** 条断言 + 2 张截图（2026-12-20 通过） |
| `README.md` | 本文档 |

运行时产物（`--out-dir` 默认 `engine/out/studio`）：`before.png` / `after.png` / `diff.png` / `scene_after.json`；
**项目状态文件**（`--state-file`，默认 `engine/out/studio/project_state.json`，与 `--out-dir` 独立）；验证证据在
`engine/out/studio/verify/`（见 §8）。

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
  State    out/studio/project_state.json（自动保存开启；启动未恢复；saved_at 2026-12-17T12:20:35.578Z）
           （state v1：scene/checkpoints/审计日志≤200/usage/模型 id；不存 generation 与 undo/redo 栈）
  ...
```

- 打开 `http://127.0.0.1:4180/`；`GET /` 服务 `apps/studio` 的静态文件。
- 启动时先在子进程渲染初始 `before/after/diff`（约 3–4 s），随后打印 banner 并受理；期间 TCP 已绑定（请求排队）。
- 停止：`Ctrl+C` / `Stop-Process -Id <pid>`；无后台进程残留。
- 端口：`--port` 优先于 `PORT`；默认 **4180**（**不占用 4173**，该端口被本机无关服务占用）。被占用时明确报
  `EADDRINUSE` 并退出 1。
- 仅绑定 `127.0.0.1`（固定，无 `--host`；无鉴权，不要暴露）。
- **项目状态默认持久化**：启动时若 `--state-file`（默认 `engine/out/studio/project_state.json`）存在且有效，
  会恢复场景（含 revision）、checkpoints、审计日志（最近 200 条）、usage 与选中的模型 id；**generation 从 0、
  undo/redo 栈为空**（不持久化），模型仅在仍 ready 时恢复否则回退默认并记日志。state 文件缺失/损坏/不兼容 →
  从 `--scene` 开始（损坏时记 `persistence.load_failed`，启动保存会覆盖旧文件）；`--fresh` 忽略并覆盖旧状态；
  `--no-persist` 不读不写。`out/studio` 的渲染产物每次启动都会按恢复后的场景重新生成（清旧图）。
- `engine/start-studio.ps1`（lead 维护）默认不带 `--fresh` → 自动恢复；`-Fresh`/`-Scene` → `--fresh`（+`--scene`）；
  `-NoPersist` → `--no-persist`。

### 2.2 CLI 与 env

```text
nx-studio-server [--port <1-65535>] [--scene <path>] [--static-dir <dir>]
                 [--out-dir <dir>] [--state-file <path>] [--fresh] [--no-persist]
                 [--model <id>] [-h|--help]
```

| 选项 / env | 默认 | 说明 |
| --- | --- | --- |
| `--port` / `PORT` | `4180` | 监听端口；`--port` 优先 |
| `--scene` | `examples/nx/minimal_scene.json` | 初始场景 / 回退场景；相对路径先按 cwd、再按 engine 根解析；容忍 UTF-8 BOM。**即使恢复成功也必须可读**（作为损坏回退与 `--fresh` 源，启动时始终校验） |
| `--static-dir` | `engine/apps/studio` | 静态 `index.html` / `style.css` / `app.js` 目录 |
| `--out-dir` | `engine/out/studio` | 渲染与审计产物目录 |
| **`--state-file <path>`** | `engine/out/studio/project_state.json` | **P2-1** 项目状态 JSON（state v1）。默认固定在 engine 根 `out/studio/` 下，**不随 `--out-dir` 改变**；显式相对路径先按 cwd（存在时）再按 engine 根解析；绝对路径原样。隔离测试请显式指定（如 `out/studio/verify/smoke-state.json`） |
| **`--fresh`** | 关 | 忽略已有 state 文件，从 `--scene` 开始（revision 取文件值、generation 0、无检查点/日志/usage）；启动保存会**覆盖**旧 state 文件（若同时 `--no-persist` 则只忽略不写）。日志 `persistence.fresh` |
| **`--no-persist`** | 关 | **完全禁用持久化**：不读取/不恢复 state 文件，也不写入；`persistence.enabled=false`、`saved_at=null`；日志 `persistence.disabled`。可与 `--fresh` 同用 |
| `--model` / `NX_DEEPSEEK_MODEL` | `deepseek-flash` | 启动时 live 模式的默认 DeepSeek 模型；若不在内置两项中会作为额外 `deepseek/<model>` 条目列入目录 |
| `DEEPSEEK_API_KEY` | 未设置/空 → mock | **启动时**非空 → DeepSeek 条目 ready、默认模型 `deepseek/<model>`；否则 not_configured、默认 `mock`。运行中改 env 需重启。**key 永不写入 state 文件** |
| 隐藏子模式 | — | `nx-studio-server --render-only <scene.json> <out.png>`：渲染单场景后退出；`--render-only` 子进程不读写 state 文件 |

默认路径按编译时 `CARGO_MANIFEST_DIR/../..`（engine 根）解析，可在任意 cwd 运行二进制。`--help` 也列出上述
持久化选项与语义。**恢复语义**详见 §6.6（恢复什么/不恢复什么）。

> 隔离验证示例：`.\target\debug\nx-studio-server.exe --port 4180 --fresh --state-file out/studio/verify/smoke-state.json`
> 不会触碰默认 `out/studio/project_state.json`。诊断/测试结束后删掉隔离 state 文件即可。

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

# 2) 从 engine 目录启动（子进程继承 env；banner 只显示 live/Model/State 摘要）
#    持久化默认开启；live 验证用 --fresh + 隔离 state 文件，避免覆盖默认项目状态
cd engine
.\target\debug\nx-studio-server.exe --port 4181 --fresh --state-file out/studio/verify/live-state.json

# 3) 另开终端跑 live v2 验证（脚本不接触 key；要求 fresh server）
powershell -NoProfile -ExecutionPolicy Bypass -File crates\nx_studio_server\scripts\live.ps1 -Base http://127.0.0.1:4181 -EngineRoot .

# 4) 结束后清掉会话环境变量
Remove-Item Env:\DEEPSEEK_API_KEY
```

本次实测 `/models` 探测返回 `[deepseek/deepseek-flash, deepseek/deepseek-v4-pro]`（官方当前模型名；两者
均 ready、均实测 prompt→apply 成功）。`--model deepseek-v4-pro` 也可作为启动默认。

---

## 3. 运行模型（状态归属 + 是否持久化）

| 状态 | 归属 | 是否随 apply/undo/redo/restore 改变 | 持久化（state v1） |
| --- | --- | --- | --- |
| 场景 `Scene{version,revision,settings,entities,materials}` | `SceneStore` | 是：apply+1/+1；undo/redo 恢复快照 revision 并 generation+1；restore 内容取自快照、revision=当前+1、generation+1、清 redo | **是**（含 revision） |
| undo/redo 栈、`generation`、`redo_depth` | `SceneStore` / 跟踪 | 同上 | **否**：恢复后 generation=0、历史栈为空（redo_depth=0） |
| 选中模型 `selected_model_id` | `StudioState` | 仅 `POST /api/model`；默认 `deepseek/<model>`（有 key）或 `mock` | **是**（仅 ready 时恢复，否则回退默认+日志） |
| 检查点 `Vec<Checkpoint>`（id `cp-N`、label、rev/gen、场景快照） | `StudioState` | 仅 `POST /api/checkpoint`（不改 rev/gen/undo）；容量 64 FIFO | **是**（原 id/标签/rev/gen/snapshot；新 id 从最大 `cp-N` 之后继续并跳过冲突） |
| usage 计数（requests/attempts/tokens） | `StudioState` | 仅 `/api/prompt` 计数（唯一被 prompt 改变的状态）；模型切换不清零 | **是** |
| 审计日志（≤200 条） | `StudioState` | apply/undo/redo/restore/checkpoint/model.switch 追加 + 启动/持久化日志；prompt 不写日志（成功保存也不写） | **是**（最近 200 条） |
| 指标（applies/undos/redos/restores/…）、`errors_total`、`last_error`、`started_at`、`redo_depth` | `StudioState` | 计数/诊断 | **否**（进程内诊断；重启归零） |
| 持久化元数据（`enabled/path/resumed_on_start/saved_at/note/last_save_error/last_load_error/save_count`） | `StudioState.persistence` | 启动与保存时更新 | 文件里只存 `saved_at`（其余为运行态） |
| `before/after/diff.png`、`scene_after.json` | 文件系统 | 启动、apply、undo/redo、restore 重渲染/写盘；prompt 不写 | 否（每次启动按当前场景重新生成） |

> `state_version = 1`；state 文件**不含** key、环境变量或 provider 原始响应。审计日志里的提示文本截断到 160 字符
> 会随日志持久化。**state 文件不是事务日志**：只保存最新场景 + 检查点快照等，不重放历史。**单进程单写者**；
> 两个同时运行的服务器共享同一 state 文件是 last-writer-wins（未加锁）。

---

## 4. 端点总览

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| GET | `/`, `/index.html`, `/style.css`, `/app.js` | Studio 静态文件（白名单） |
| GET | `/api/state` | 状态：revision + generation + 场景摘要 + files + log + model + can_undo/can_redo/undo_depth + checkpoints + usage + metrics |
| GET | `/api/scene` | 完整场景 JSON + history + checkpoints（v2） |
| GET | `/api/models` | 模型目录 + current；`?probe=1` 可选探测 provider `/models`（v2） |
| GET | `/api/usage` | 会话累计使用量（v2） |
| GET | `/api/persistence` | **P2-1** state 文件：`{enabled, path, exists, resumed_on_start, saved_at, note}` + 诊断附加字段 `state_version/save_count/last_save_error/last_load_error` |
| GET | `/api/diagnostics` | **P2-1** 最小运行诊断：版本/api/pid/uptime/build/场景/state 文件/模型/历史深度（含 redo_depth）/checkpoint_count/usage/timings/errors/notes（不含 key）；含 `runtime` 摘要 |
| GET | `/api/runtime` | **P2-1 runtime** 运行时预览描述符（15 字段；不渲染、只读；`available=false` 时 reason） |
| POST | `/api/runtime/preview` | **P2-1 runtime** 烘焙当前场景的预览帧序列（空 body 或 `{}`）→ 200 描述符；422 `E_NO_RUNTIME`；500 `E_RUNTIME_RENDER` |
| GET | `/files/preview/frame-NNN.png` | **P2-1 runtime** 当前有效预览的单帧（3 位数字白名单、GET-only；无效/缺失 → 404 JSON） |
| POST | `/api/prompt` | 真实/mock provider → 待审核 `apply` 批（双 CAS 守卫；不提交；仅累计 usage，并自动保存 usage） |
| POST | `/api/apply` | 直接编辑/提交批：CAS(revision+generation) → 渲染/diff → 提交（支持分辨率修改） |
| POST | `/api/undo` | `SceneStore::undo()` + 重渲染；空栈 409 `C_NO_UNDO` |
| POST | `/api/redo` | `SceneStore::redo()` + 重渲染；空栈 409 `C_NO_REDO`（v2） |
| POST | `/api/checkpoint` | 场景快照（`{label?}`；P2-1 起随 state 文件持久化、原 id 跨重启保留）→ 201 `checkpoint`；不改 rev/gen/undo（v2） |
| POST | `/api/restore` | 恢复检查点（`{id}`）：revision 前进 +1、generation +1、可 undo、清 redo；重渲染/diff（v2） |
| POST | `/api/model` | 切换当前模型（`{id}`，仅 ready）；不改 scene/revision/generation/undo（v2） |
| GET | `/files/{before,after,diff}.png` | 最新渲染产物（缺失 404 JSON） |

通用：JSON UTF-8；响应带 `Cache-Control: no-store`、`X-Content-Type-Options: nosniff`、`Referrer-Policy: no-referrer`；
`Connection: close`；请求体上限 **64 KiB**、头 16 KiB、`ops ≤ 256`、prompt ≤ 2000 字符；仅 `Content-Length`
（`Transfer-Encoding: chunked` → 400）；无 CORS、无鉴权、`OPTIONS` → 405。未知路径/方法 → 404/405 JSON（`Allow`）。
错误形状与状态码见 §5.11。**P2-1**：成功 apply/undo/redo/restore/checkpoint/非空 model.switch 及 prompt（usage）后会
自动保存 state 文件（§6.6；响应形状不变、成功保存不写日志）；`/api/persistence`、`/api/diagnostics` 见 §5.10。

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
  "persistence": {"enabled":true,"path":"out/studio/project_state.json","resumed_on_start":false,"saved_at":"2026-12-17T12:20:35.578Z","note":"已启用自动保存；..."},
  "links": {"persistence":"/api/persistence","diagnostics":"/api/diagnostics"},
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
- **P2-1**：`persistence` 是**精确 5 字段**摘要 `{enabled, path, resumed_on_start, saved_at, note}`（供前端
  studio-web 显示；`saved_at` 可为 `null`（`--no-persist` 或从未成功保存）；`path` 是相对 engine 根的 label，避免
  暴露任意绝对路径；`note` 随启动/恢复/失败状态变化，含 "最近一次自动保存失败：…" 后缀）。`links` 指向两个只读
  诊断端点。`persistence.enabled=false`（`--no-persist`）时 `saved_at=null`、`resumed_on_start=false`。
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
- 行为：场景快照（`store.scene().clone()`；**P2-1 起随 state 文件持久化**）→ `id = cp-<N>`（N 单调递增、不复用；
  重启恢复原 id，新 id 从最大 `cp-N` 之后继续并跳过已占用；`--fresh`/无 state 才从 1 开始）；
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
  跨模型切换累计；**P2-1 起随 state 文件持久化并恢复**（prompt 记录后自动保存；`--fresh`/`--no-persist`/新 state
  从 0 开始；重启恢复后为旧值，不是 0）。

### 5.10 `GET /api/persistence` 与 `GET /api/diagnostics`（P2-1）

两个端点都是 **GET-only、只读、无副作用**（不写日志/不改 state/不保存）；方法不符 → 405 `E_METHOD_NOT_ALLOWED`
（带 `Allow: GET`，并计入 diagnostics 的 `errors`）。

**`GET /api/persistence`**（200）：

```json
{
  "enabled": true,
  "path": "out/studio/project_state.json",
  "exists": true,
  "resumed_on_start": false,
  "saved_at": "2026-12-17T12:20:35.578Z",
  "note": "已启用自动保存；未找到 state 文件，从 --scene 开始并在启动时写入；不恢复 generation 与 undo/redo 栈（generation 从 0、历史清空）。",
  "state_version": 1,
  "save_count": 3,
  "last_save_error": null,
  "last_load_error": null
}
```

| 字段 | 含义 |
| --- | --- |
| `enabled` | 持久化开启（`--no-persist` → `false`；不读不写） |
| `path` | state 文件 label：engine 根内为相对路径（如 `out/studio/project_state.json`），否则绝对路径；`/api/state.persistence.path` 同值 |
| `exists` | 当前磁盘上 `path` 是否为文件（实时 `is_file()`；路径是目录 → `false`） |
| `resumed_on_start` | 本次启动是否**成功从 state 文件恢复**（`--fresh`/`--no-persist`/无文件/损坏回退 → `false`） |
| `saved_at` | 最近一次成功保存的 ISO 8601 UTC（恢复后、下次保存前是文件里的 `saved_at`；启动保存通常立即更新）；`--no-persist` 或从未成功保存 → `null` |
| `note` | 人类可读的持久化模式/结果摘要（中文）；若最近一次保存失败追加 `；最近一次自动保存失败：<原因>`；**不含 key** |
| `state_version`（附加） | 本服务写出的 state 格式版本 = 1 |
| `save_count`（附加） | 本进程成功保存次数（含启动保存；失败不计） |
| `last_save_error`（附加） | 最近一次自动保存失败原因（成功后清空；供诊断） |
| `last_load_error`（附加） | state 文件存在但无法恢复的原因（损坏/版本不兼容/scene 校验失败等；成功恢复或没有文件时为 `null`；回退修复后仍保留供诊断） |

- **`/api/state.persistence` 是精确的 5 字段摘要** `{enabled, path, resumed_on_start, saved_at, note}`（没有
  `exists`/错误字段；前端 studio-web 显示用）。`saved_at` 可为 `null`。
- `/api/state.links = {"persistence": "/api/persistence", "diagnostics": "/api/diagnostics"}`。

**`GET /api/diagnostics`**（200；字段只增不删，均可选消费）：

```json
{
  "server_version": "0.1.0",
  "api_version": 2,
  "contract": "studio-v0",
  "pid": 12345,
  "uptime_ms": 1234,
  "started_at": "2026-12-17T12:20:32.000Z",
  "build": {"profile": "debug", "debug_assertions": true},
  "os": "windows",
  "arch": "x86_64",
  "scene": {"path": "examples/nx/minimal_scene.json", "revision": 2, "generation": 0, "entities": 5, "materials": 3, "resolution": {"width": 640, "height": 360}},
  "state_file": {"path": "out/studio/project_state.json", "enabled": true, "exists": true, "resumed_on_start": true, "saved_at": "2026-12-17T12:24:39.236Z", "save_count": 2, "last_save_error": null, "last_load_error": null},
  "resumed_on_start": true,
  "persistence": { /* 与 GET /api/persistence 相同（含 exists + 附加字段） */ },
  "model": {"id": "mock", "provider": "mock", "model": "nx-studio-mock", "mode": "mock", "status": "ready", "ready": true},
  "history": {"can_undo": false, "can_redo": false, "undo_depth": 0, "redo_depth": 0, "undo_limit": 128},
  "checkpoint_count": 1,
  "checkpoint_limit": 64,
  "usage": {"requests": 1, "attempts": 1, "prompt_tokens": 0, "completion_tokens": 0, "reasoning_tokens": 0, "cached_tokens": 0},
  "timings": {"last_apply_ms": null, "last_undo_ms": null, "last_redo_ms": null, "last_restore_ms": null, "last_render_ms": 4000.0, "applies": 0, "undos": 0, "redos": 0, "restores": 0},
  "errors": {"total": 2, "last": {"at": "2026-12-17T12:24:40.000Z", "status": 405, "code": "E_METHOD_NOT_ALLOWED", "message": "method GET is required ...", "path": null}},
  "paths": {"out_dir": "out/studio", "static_dir": "apps/studio", "engine_root": "engine/"},
  "notes": ["generation 与 undo/redo 栈不持久化：重启后 generation 从 0、历史栈为空。", "..."]
}
```

- `history.redo_depth`：`SceneStore` 没有公开 redo-depth getter，本服务在真实历史调用旁**跟踪**：每次成功 undo +1、
  redo −1、apply/restore/恢复启动后为 0；`can_redo` 等价于 redo 栈非空。`undo_depth` 来自 store。
- `timings`：`last_apply_ms` / `last_undo_ms` / `last_redo_ms` / `last_restore_ms` / `last_render_ms`（首次前为
  `null`；来自最近成功操作）与计数器 `applies/undos/redos/restores`（**进程内**，重启归零；不持久化）。
- `errors`：本进程返回的错误响应计数 + 最近一次错误摘要 `{at,status,code,message(≤200 字符),path?}`；包含 404/405/
  409/413/400/422…（含畸形请求），**只进内存诊断**、不写审计日志、不持久化。`errors.total` 是错误**响应**数，
  不含服务器内部吞掉并记录的自动保存失败（那在 `persistence.last_save_error` 与 `persistence.save_failed` 日志）。
- `model.status` / `ready` 来自模型目录（`ModelInfo` 本身无 status）；`state_file` 为 persistence 详情子集；
  `build.profile` 为 `debug`（`debug_assertions` 真）或 `release`。
- 安全：不含 key/DEEPSEEK 值/provider 原始响应；只有版本、pid、计数、耗时、模型 id、engine 相对路径、截断的
  错误消息与提示文本；**无敏感环境信息**。

### 5.11 错误形状与状态码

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
| 422 | `E_NO_RUNTIME` | `POST /api/runtime/preview` 当前场景既无 `runtime` 块，也无实体 `motion` / `animator` / `telemetry` / `bindings`（`reason: "scene has no runtime, motion, animation or telemetry"`；不渲染、不写日志、不改状态） |
| 500 | `E_RUNTIME_RENDER` | 预览序列渲染失败：子进程非 0 退出/超时（180 s 杀子进程）/帧缺失或为空；`error` 为截断摘要、`detail` 为截断 stderr；scene/rev/gen/undo/cp 不变，旧帧已清、`dirty=true` |
| 500 | `E_ASSET_MISSING` | 静态白名单文件缺失 |
| 500 | `E_RENDER` / `E_IMAGE_DIFF` | 渲染子进程/差异计算失败（**提交前失败，状态不变**） |
| 500 | `E_INTERNAL` | 未预期错误；提交后产物 swap 失败（带说明）；provider 无法初始化 |
| 502 | `E_PROVIDER` | 真实 provider 调用失败（`provider`、`provider_code`、`provider_status?`、`retryable`、`attempts`；不含原始响应与 key） |

`CommandError.message` → `error`；`hint`/`path`/`op_index`/`details` 保留；命令类错误额外带 `current_revision`、
`current_generation`；405 带 `Allow`；404/405 的错误体 `{error, code, hint?}`。

### 5.12 与前端契约（P1 / v2 兼容）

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
- **P2-1 runtime（task-17）**：`/api/state` 新增 `runtime`（与 `GET /api/runtime` 相同的描述符）与
  `links.runtime: "/api/runtime"`；`/api/diagnostics.runtime` 为精简摘要（无 frames URL 数组，给 `frame_urls` 计数）。
  均为纯增量；现有前端/脚本忽略即可。前端由 studio-web 的 task-18 消费。

### 5.13 运行时预览：`GET /api/runtime`、`POST /api/runtime/preview`、`/files/preview/frame-NNN.png`（P2-1 runtime）

**`GET /api/runtime`**（200，只读、不渲染）返回**冻结的 15 字段**描述符：

```json
{
  "available": true,
  "reason": null,
  "scene_revision": 0,
  "scene_generation": 0,
  "fps": 8,
  "duration_s": 2.0,
  "loop": true,
  "frame_count": 16,
  "frames": ["/files/preview/frame-000.png", "…", "/files/preview/frame-015.png"],
  "rendered": true,
  "dirty": false,
  "rendered_revision": 0,
  "rendered_generation": 0,
  "rendered_at": "2026-12-17T14:12:34.567Z",
  "preview_ms": 12345.6
}
```

| 字段 | 含义 |
| --- | --- |
| `available` | `scene.supports_runtime_preview()`：场景有 `runtime` 块**或**任一实体有 `motion` / `animator`，**或**存在 `telemetry` / `bindings` |
| `reason` | `available=false` 时为字符串 `"scene has no runtime, motion, animation or telemetry"`；可用时 `null` |
| `scene_revision` / `scene_generation` | 当前 store 的 revision / generation |
| `fps` / `duration_s` / `loop` | 来自 `scene.runtime_settings()`（缺省 8 / 2.0 / true；`duration_s` 用 f32 短表示 JSON 数字，`2.0` 可能输出 `2`） |
| `frame_count` | `runtime_settings().frame_count()` = `ceil(duration_s * fps).max(2)`（1..=4 s × 1..=12 fps → 2..=48 帧；orbit-showcase 16） |
| `frames` | 仅当 `rendered=true` 时为 `["/files/preview/frame-000.png", … "/files/preview/frame-{frame_count-1:03}.png"]`；否则 `[]` |
| `rendered` | **当前 revision+generation 是否有有效帧**（内存中 preview active 且渲染时的 rev/gen == 当前） |
| `dirty` | `available && !rendered`：可用但当前状态尚无有效预览（未生成、已失效、刚重启/恢复）。不可用时 `dirty=false` |
| `rendered_revision` / `rendered_generation` | **本进程最近一次成功 preview** 时的 scene revision/generation；可能落后于当前（dirty 时仍保留作诊断）；不可用/从未 preview → `null` |
| `rendered_at` | 最近一次成功 preview 的 ISO 8601 UTC 时间；同上 |
| `preview_ms` | 最近一次成功 preview 的墙钟耗时（ms，含子进程）；同上 |

**状态语义**（`available=false` 时 `frames=[]`、`rendered=false`、`dirty=false`、`rendered_*`/`preview_ms` 均为
`null`）：

| 时机 | available | rendered | dirty | frames | 说明 |
| --- | --- | --- | --- | --- | --- |
| 启动/恢复/`--fresh`，可用场景 | true | false | **true** | [] | 预览不持久化；启动会清掉旧帧目录（旧帧 404） |
| `POST /api/runtime/preview` 成功 | true | **true** | false | 16 条 URL | rendered_* = 当前 rev/gen；`rendered_at`/`preview_ms` 更新 |
| `apply` / `undo` / `redo` / `restore` 提交（rev 或 gen 改变） | true | false | **true** | [] | 旧帧被删除 → `/files/preview/*` 404；`rendered_*`/`rendered_at`/`preview_ms` 保留“上次成功”值（可能与当前 rev/gen 不同） |
| `checkpoint` / `model.switch` / 成功 `prompt` / 失败的 apply 等（不改场景） | true | 不变（有效则仍 true） | 不变 | 不变 | checkpoint 不改变场景，预览保持有效 |
| `POST /api/runtime/preview` 失败/超时/缺帧 | true | false | **true** | [] | 先清旧帧；`500 E_RUNTIME_RENDER`；`rendered_*` 保留上次成功值；scene/rev/gen/undo/cp 不变 |
| 场景变为不可用（移除 runtime/motion 的 apply） | false | false | false | [] | `rendered_*`/`preview_ms` 返回 null（不显示） |
| 预览失败后 fix + 再 preview | true | true | false | 16 条 URL | 重试即可；`preview_failed` 日志保留 |

- **`POST /api/runtime/preview`**：请求体必须是**空**或 `{}`（`parse_runtime_preview_body`；非空对象/数组/`null`/
  标量 → `400 E_BAD_REQUEST`，非法 JSON → `400 E_BAD_JSON`，>64 KiB → `413 E_BODY_TOO_LARGE`）。成功 → `200` +
  与 GET 相同的描述符（已渲染）。**不改变** scene/revision/generation/undo/redo/checkpoint/usage；只改预览状态、
  `<out-dir>/preview/` 帧文件与审计日志：成功 `runtime.preview`（info，含帧数/尺寸/fps/duration/loop/耗时 +
  revision/generation，`render_ms` 同时写入），失败 `runtime.preview_failed`（warn，含截断错误）。`422 E_NO_RUNTIME`
  **不**写日志、不渲染（`reason` extra 字段）。渲染失败/超时/缺帧 → `500 E_RUNTIME_RENDER`，`error` 为截断摘要、
  `detail` 为截断 stderr/原因；**旧帧已清、dirty=true**。渲染在状态锁内进行（与 apply/undo/redo/restore 串行）。
  每次 preview 开始前会先清空 `preview/` 旧文件（`clear_preview_frames`），渲染后再校验 `frame-000..N-1` 全部
  存在且非空，缺一帧即失败并清除残留帧。
- **`GET /files/preview/frame-NNN.png`**：`NNN` 必须**恰好 3 位 ASCII 数字**（`000..`），GET-only。仅当预览**当前有效**
  （`rendered=true`）且 `index < frame_count` 且文件存在非空时返回 `200 image/png`（带 `X-Studio-Media-Key:
  preview-NNN`、`X-Studio-Media-Source: nx_bevy_render`、`X-Studio-Media-File`）；否则 `404 E_NOT_FOUND`。
  `frame-016`（越界）、`frame-abc`、`frame-0000`、`frame-16`、`frame-000.PNG`、`frame-000.png/extra`、
  `/files/preview/`、`/files/preview`、`/files/preview/../before.png`、`%2e%2e` 路径等一律 404 JSON；POST/HEAD
  等非 GET → `405 E_METHOD_NOT_ALLOWED` + `Allow: GET`（帧路由是 GET-only）。失效/重启后旧帧不服务（同时被删）。
- `GET /api/state.runtime` = 完整描述符；`GET /api/state.links.runtime = "/api/runtime"`；`GET /api/diagnostics.runtime`
  = `{available,reason,dirty,rendered,frame_count,frame_urls,scene_revision,scene_generation,rendered_revision,
  rendered_generation,rendered_at,preview_ms}`（无 URL 数组）。`GET /api/runtime` 同时支持 `GET /api/runtime`
  （POST → 405 Allow GET）；`GET /api/runtime/preview` → 405 Allow POST。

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
  +tokens（成功与失败均计）；body 校验失败不计。跨模型切换累计。
- **P2-1**：usage 随 state 文件持久化并恢复（`/api/prompt` 记录后自动保存）；`--fresh`/新 state 文件/重启后
  从 0 开始（除非恢复）；`--no-persist` 不写。重启后 `state.usage` 即恢复值，`/api/usage` 同步。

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

### 6.6 项目状态持久化（P2-1，state file v1）

**state 文件**（`--state-file`，默认 `engine/out/studio/project_state.json`）是**工作区快照**，不是事务日志：

```json
{
  "state_version": 1,
  "saved_at": "2026-12-17T12:24:39.236Z",
  "server_version": "0.1.0",
  "api_version": 2,
  "model_id": "deepseek/deepseek-v4-pro",
  "scene": { /* 完整 nx_scene JSON（含 revision） */ },
  "checkpoints": [
    { "id": "cp-1", "label": "resume-cp", "revision": 1, "generation": 1, "scene": { /* 快照场景 */ } }
  ],
  "log": [ /* 最近 ≤200 条 LogEntry（seq/at/level/event/message + 可选字段） */ ],
  "usage": { "requests": 1, "attempts": 1, "prompt_tokens": 0, "completion_tokens": 0, "reasoning_tokens": 0, "cached_tokens": 0 }
}
```

- **持久化**：当前 scene（含 `revision`）、checkpoints（`id/label/revision/generation/snapshot scene`）、审计日志最近
  **200** 条、usage 六计数、当前 `model_id`、`saved_at`、`state_version`（`server_version/api_version` 仅参考）。
  **不持久化**：undo/redo 栈、`generation`、`redo_depth`、指标计数器（applies/undos/…）、`started_at`、`errors`、
  `save_count`/`last_*`、渲染产物（启动重渲染）、待审核批。**恢复后 generation=0、undo/redo 空**。
- **校验（load 严格）**：`state_version` 必须为 1（未知版本 → 视为不兼容，回退）；`saved_at`/`model_id` 非空；
  `scene.validate()` 通过；checkpoints 的 `id` 非空且**唯一**、每个 snapshot `scene.validate()` 通过、空 label 归一为
  `rev R · gen G`；超长列表自动裁剪（checkpoint 保留最新 64、日志保留最新 200）而非报损坏；`scene`/snapshot 的
  JSON 结构严格（未知字段 → `JSON 解析失败`）。顶层未知字段被忽略（前向兼容）。
- **启动策略**（`init_persistence`，在 bootstrap 渲染之前；调用一次）：
  1. `--no-persist` → 不读不写；日志 `persistence.disabled`；`enabled=false`、`saved_at=null`、`resumed_on_start=false`。
  2. `--fresh` → 忽略已有文件，从 `--scene` 开始；日志 `persistence.fresh`；启动保存**覆盖**旧状态（除非同时
     `--no-persist`）。
  3. 无 state 文件 → 从 `--scene` 开始；日志 `persistence.start`；启动保存创建文件。
  4. 文件存在且有效 → **恢复**（见下）；`resumed_on_start=true`、`saved_at`=文件值、日志
     `persistence.resumed`（`studio.start/mode/models` 的 source 为"已从状态文件恢复"）。
  5. 文件存在但无法读取/解析/校验 → `persistence.load_failed`（**warn**，message 含原因与"回退到 --scene"）、
     `resumed_on_start=false`、`last_load_error=原因`、`note` 说明回退；继续用 `--scene` 启动；启用持久化时**启动保存
     会覆盖损坏文件**（修复为有效 v1）；不崩。
- **恢复细节**：`SceneStore::new(persisted.scene)` → revision 保留、generation=0、undo/redo 空、undo_limit 128；
  `checkpoint_seq = max(cp-N)`，新建检查点从其后继续且跳过已占用 id（如恢复 `cp-1` 后新检查点 `cp-2`；恢复
  `cp-1,cp-5` 后新 `cp-6`）；`log` = 恢复的旧日志 + 3 条启动日志 + `persistence.resumed`（+ 可选 fallback 警告），
  再按 200 截断（`log_seq` 从旧最大 seq 继续；被截断的旧 seq 保留原值）；`usage` 原值；`redo_depth=0`。
  **模型 id** 仅当目录中存在且 `status=="ready"` 才恢复；否则回退默认（有 key → `deepseek/<model>`；无 key →
  `mock`）并写 `persistence.model_fallback`（warn，含旧 id/原因/新 id）；`note` 说明回退。恢复启动后照常 bootstrap
  渲染（清旧图重渲染恢复场景）、随后启动保存写回（`saved_at` 更新、恢复日志入文件）。
- **自动保存触发**（成功提交/完成后，状态锁内的同步原子写）：
  - 启动初始化（bootstrap 之后；无文件/`--fresh`/恢复均保存一次；`--no-persist` 除外）；
  - apply / undo / redo / restore 实际推进了 revision 或 generation（含"已提交但产物 swap 失败"的错误路径；
    验证/CAS/渲染失败不保存）；
  - checkpoint（每次成功创建）；
  - 非空操作的 `POST /api/model` 切换（no-op 不保存）；
  - `/api/prompt` 记 usage 后（使 requests/attempts/tokens 跨重启保留；成功保存**不追加审计日志**，prompt 仍不改
    scene/rev/gen/log/undo/checkpoint）。
  - 校验失败、409、渲染失败、未知/未就绪模型、空 undo/redo 栈等**不触发保存**。
- **原子写**：同目录临时文件 `.<name>.tmp-<pid>-<seq>` → 写入 + flush + `sync_all` → `rename` 覆盖目标（Windows
  `MoveFileEx` 替换）；父目录按需创建；失败时清理临时文件、旧目标保持完整。成功：`saved_at=now`、
  `save_count+=1`、`last_save_error=None`、`exists=true`；**不写审计日志**。
- **写失败不致命**：`persist_now` 返回 false 但不 panic、不把已成功请求变成错误；`last_save_error` 置位、`note`
  追加"最近一次自动保存失败：…"、审计日志追加一条 `error` 级 `persistence.save_failed`（含 trigger 与原因，截断）；
  内存状态照常可用；后续触发会重试保存，成功即清 `last_save_error`。启动保存失败时服务器照常启动、`saved_at`
  为 null（或原来已加载的值）、`exists` 反映真实磁盘。
- **`--fresh` 验证**：重置为 `--scene`（rev 取文件值、gen 0、无检查点/usage/旧日志）；旧 state 被启动保存覆盖。
- **模型恢复实测**（无付费 prompt）：有 key 切到 `deepseek/deepseek-v4-pro` → 停 → **无 key** 重启 → 回退 `mock` +
  `persistence.model_fallback` warn（`note` 说明回退、state 被写回 mock）→ 恢复 v4-pro 状态文件 + **有 key** 重启 →
  `model.id=deepseek/deepseek-v4-pro`、`status=ready`、`resumed_on_start=true`、无 fallback 日志（见 §8.4b）。
- **与 generation/批的关系**：恢复后 generation 从 0，重启前拿到的待审核批 `expected_generation` 是旧进程值（>0），
  而 `expected_revision` 可能仍相等 → 提交得到 `409 C_GENERATION`（`current_generation=0`）；这是有意语义：待审核批
  不跨进程有效，恢复后重新 `/api/prompt` 取新批（新批 `expected_generation=0`）。
- **不保证**：非原子多进程访问（无锁，last-writer-wins）；掉电瞬间的最坏情况额外靠文末 `sync_all` + rename 降低
  风险（未做目录 fsync）；state 文件不是备份/审计不可篡改存储（本地用户可改；手改坏 = 回退 `--scene`）；默认路径
  不随 `--out-dir` 变；`--scene` 始终必须先存在并校验通过；未实现 `POST /api/reset`（用 `--fresh` 或 `--no-persist`
  即可）；默认 state 文件不含 key，但含场景/日志（提示截断 160 字）/usage——按项目数据看待。

### 6.7 运行时预览实现（P2-1 runtime，烘焙帧序列）

- **前置**：`nx_scene`（commit `399423a`）提供 `runtime: Option<RuntimeSettings>{fps,duration_s,loop}`、实体
  `motion{spin_deg_per_s, orbit{center,speed_deg_per_s}}`，以及 `Scene::supports_runtime_preview / has_motion /
  runtime_settings / preview_times / entity_transform_at(id,t)`；`demos/scenes/orbit-showcase.json` 为示例
  （7 实体/5 材质，640×360，fps 8，2 s → 16 帧，相机 orbit+spin、cube spin、sphere/ice/lantern orbit）。
- **渲染器**（由 runtime-renderer 在 `nx_bevy_render` 提供；本 crate 不改它）：
  `pub fn render_scene_sequence(scene: &Scene, out_dir: impl AsRef<Path>) -> Result<Vec<PathBuf>, String>` —— 一个
  headless Bevy App 复用全部帧，逐采样 `t=k/fps` 把每个实体的 Bevy Transform 替换为 `entity_transform_at(id,t)`
  （t=0 == authored），写出 `out_dir/frame-000.png…`（3 位、与 `preview_times().len()` 一致，640×360 等场景尺寸）；
  自己会删除旧的严格 `frame-NNN.png` 并保留其它文件；失败时清理本次已写帧并返回带帧号的错误。
- **本 crate 子进程**：`nx-studio-server --render-sequence-only <scene.json> <out_dir>`（隐藏模式，`main.rs`）读
  场景 → `Scene::from_json_str`（BOM 容错）→ `nx_bevy_render::render_scene_sequence(&scene, out_dir)`；成功打印一行
  `rendered N preview frames -> <out_dir>` 并 exit 0；读/解析/校验失败 exit 2/3，渲染失败 exit 4（stderr 含错误；
  Bevy 日志走 stderr）。
- **`media::render_sequence_via_subprocess(scene, temp_scene, out_dir)`**：写临时场景
  `<out-dir>/_pending_sequence.scene.json` → `current_exe --render-sequence-only <temp> <preview/>`，`.env_remove(
  "DEEPSEEK_API_KEY")`、stdin null、stdout/stderr 用线程并发排空（避免管道写满死锁）→ 每 50 ms `try_wait` + 墙钟
  **180 s 超时**（超时 `kill` + `wait` 子进程）→ 非 0 退出/超时把 stderr 尾部 700 字符（错误）裁剪进原因；无论成败都删
  临时场景；返回后由 state 校验 `frame-000..N-1` **全部存在且非空**，缺任一帧 → `E_RUNTIME_RENDER` 并清理残留帧。
- **`StudioState.runtime_preview: RuntimePreview`**（纯内存）：`active`、`frame_count`、`rendered_revision`、
  `rendered_generation`、`rendered_at`、`preview_ms`。`runtime_preview_matches()` = `active && frame_count>0 &&
  supports_runtime_preview() && rendered_revision==当前 rev && rendered_generation==当前 gen`（即使 invalidation 被
  绕过，generation 不等也绝不会把旧帧当有效）。`runtime_json()` 按 §5.13 生成描述符；`runtime_frame_state()` 给
  帧路由 `(valid, frame_count)`。
- **失效（invalidation）**：`invalidate_runtime_preview()` → `active=false`、`frame_count=0`、删除
  `<out-dir>/preview/*` 普通文件；保留 `rendered_*`/`preview_ms`“上次成功”元数据（诊断用）。调用点：`apply_batch`
  包装器（revision 或 generation 实际改变时；含“已提交但产物 swap 失败”的错误路径）、`history_wrapper`（undo/redo
  实际改变时）、`restore` 包装器（改变时）；**失败/409/渲染失败不改 scene 的路径不失效**。`checkpoint`（不改场景）、
  `model.switch`、成功/失败的 `prompt` 都不失效。启动 `bootstrap`（清 `preview/`、重置状态）与 `init_persistence`
  重置；恢复/`--fresh`/无 state 后 `dirty=true`、`rendered_*` null。
- **preview 流程**（`runtime_preview` → `runtime_preview_with`）：锁内取当前场景 → 不支持 → `422 E_NO_RUNTIME`
  （不渲染、不写日志）→ 先 `invalidate_runtime_preview()` 清旧帧 → 写临时 scene → 子进程 → 校验帧 → 成功设置
  active/metadata/`rendered_at`/`preview_ms`、写 `runtime.preview` 日志（info；`.with_render_ms(preview_ms)`）、返回
  `runtime_json()`；失败清残留帧、写 `runtime.preview_failed`（warn）、返回 `500 E_RUNTIME_RENDER`。**不调用
  `persist_now`**（预览不是自动保存触发；不写 state 文件；若之后有 apply 等保存，内存日志里的 runtime 条目会随
  日志持久化，但帧/元数据永不进 state 文件）。
- **帧目录**：`<out-dir>/preview/`（默认 `out/studio/preview/`）。启动、每次 preview 前、每次失效都会清理；因此
  `out/studio/preview/` 只在当前有效预览期间存在帧（不持久化）。`GET /files/preview/frame-NNN.png` 先查内存有效性
  与帧号范围再读文件（双重保护）。
- **锁/串行**：preview 全程持 `StudioState` 锁（与 apply/undo/redo/restore 同一锁）；烘焙期间 `/api/state` 等请求
  等待；并发 preview 串行。`GET /api/runtime` 只是读描述符（很快）。
- **审计日志**：成功 `runtime.preview`（info；消息含帧数/尺寸/fps/duration/loop/耗时/rev/gen，`render_ms` 字段）；
  失败 `runtime.preview_failed`（warn；截断原因）；`E_NO_RUNTIME`、400、405 不写日志（错误只计入 diagnostics）。
  两者都不改 scene/rev/gen/undo/cp/usage；不触发保存。
- **性能/限制**：烘焙帧是**离线预览**，不是实时 60 fps 视口；每帧 = 同步 headless 截图 + PNG 编码，debug 构建
  每帧约数百 ms 到数秒；16 帧实测耗时见 §8.7（`preview_ms` 同时记录在描述符与日志）。`frame_count` 2..=48
  （fps 1..=12、duration 1..=4 s），`frame-NNN` 三位足够（≤047）。超时 180 s（`SEQUENCE_RENDER_TIMEOUT_SECONDS`）；
  超时/失败后旧帧已清、需重试。没有逐帧进度/取消端点（同一锁内完成或 180 s 超时）；预览不进入 undo 历史、
  不持久化、不参与 checkpoint。
- **已知渲染器问题（实测记录）**：首次 22:05 的 renderer 版本在 orbit-showcase 的 frame 2 触发 Bevy 0.20.1 渲染线程
  panic（`bevy_pbr ... Failed to get point light visible entities: QueryDoesNotMatch`，源于逐帧移动 point light
  `lantern`），子进程 exit 4、60 s 帧超时；本后端按设计返回 `500 E_RUNTIME_RENDER`、旧帧清空、状态不变（证据
  `verify/runtime-after-failed-preview*.json`）。runtime-renderer 修复/规避后重新实测通过（见 §8.7）。这是渲染器
  侧问题，本 crate 不改 `nx_bevy_render`。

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
- **P2-1 state 文件不含 key**（只存 scene/checkpoints/log/usage/model_id/saved_at/version）；`/api/persistence`、
  `/api/diagnostics`、`/api/state.persistence` 只暴露 engine 相对路径 label、模型 id、计数与截断错误文本；**不**
  回显 `DEEPSEEK_API_KEY` 值、原始 provider 响应或环境转储。state 文件按 OS 默认权限落在 `out/studio`（本地用户可读）；
  不加密、未做共享机器隔离；显式 `--state-file` 可指向任意本地路径（由调用者负责）；损坏/手改 → 回退 `--scene`，
  不会执行其中内容（纯 JSON 解析 + `Scene::validate`）。`--fresh`/`--no-persist` 是清理/隔离手段。诊断 `errors.last`
  只存 message 前缀 200 字符（可能含 prompt 片段），不存请求体全文或 key。
- **P2-1 runtime**：序列渲染子进程与单图渲染一样 `.env_remove("DEEPSEEK_API_KEY")`、stdin null；临时场景文件只含
  当前场景 JSON（`<out-dir>/_pending_sequence.scene.json`，结束即删）；`E_RUNTIME_RENDER` 的 `detail` 为截断
  stderr/原因（900 字符，Bevy/渲染器输出，不含 key；仍按潜在敏感做截断）；帧路由只接受 3 位 ASCII 数字白名单，
  磁盘文件名由解析后的数字重建（请求路径从不拼进文件系统），只服务**内存中当前有效**预览的帧；`preview/` 不提供
  目录列表；`--render-sequence-only` 是隐藏子模式（不读 state 文件/不监听端口；仍不接触 key）；`runtime.preview`
  日志只含帧数/尺寸/fps/时长/耗时/rev/gen。预览不写 state 文件。

---

## 8. 验证（本轮实际运行命令与结果）

环境：Windows 11 / PowerShell 5.1 / Rust 1.97.1 / Node v24.15.0 / Chrome 158 headless / RTX 3080 Ti。

**本轮追加 = P2-1 runtime 预览（task-17）**：单元测试 **118**、smoke **247**、`runtime-smoke.ps1` 真 GPU 生命周期
（§8.7）。P2-1 持久化/诊断轮的数据（持久化 smoke 228、E2E 58、live 模型持久化）仍保留在 §8.2–§8.4b；E2E/浏览器与
付费 prompt 本轮未重跑（无前端/planner 改动；App 的 runtime 预览由 studio-web task-18 接入）。§8.4 的 live prompt
实测表来自 task-8 轮。**默认 `out/studio/project_state.json` 未被创建**；所有验证用 `out/studio/verify/` 下的隔离
state/out-dir（`smoke-state.json`、`resume/`、`runtime/`、`runtime-lead-state.json`、`runtime-out/` 等），默认项目
状态保持干净。验证后我的 `nx-studio-server` 全部已停（4180/4181/4187/4188 无监听）；`_unit_tests` 与临时日志已清；
`out/studio` 全文件 key 扫描 0 命中。

### 8.1 单元测试（无需 GPU/网络）

```powershell
cd engine
cargo test -q -p nx_studio_server --lib
# running 118 tests ... test result: ok. 118 passed; 0 failed; 0 ignored
```

覆盖（原有 94 + P2-1 持久化/诊断 17 + **runtime 7**）：CLI/env/端口/路径/密钥脱敏、`CommandError`→状态映射（含 `C_GENERATION`/`C_NO_REDO`/`C_REVISION_OVERFLOW`）、
新错误构造（model/checkpoint）、body 校验（apply 双 CAS 字段/整数值浮点/混合形状/`E_DRY_RUN`/`op_index`；
checkpoint/restore/model 形状）、prompt（generation 占位/工具 schema）、mock provider、planner（revision+generation
对齐、模型乱写值归一、dry_run 归一、预检重试/耗尽/provider 不重试、**多尝试 token 累计**、不触碰真实 store）、
models（目录/readiness/reason/selection/model_info/probe 无 key/merge）、usage 累计、state（启动日志/state_json/
scene_json/checkpoint 默认标签/FIFO 64/restore 未知 id/空历史 409/apply CAS 失败在渲染前/模型切换/usage）、
HTTP 真实回环（state/scene/usage/prompt/apply 坏批含 `C_GENERATION`/checkpoint/restore 错误/models/model 切换/
live 模型切换/静态/媒体 404/405/413/chunked/prompt 响应形状）。
**P2-1 新增（`persistence.rs` 6 + `config.rs` 1 + `state.rs` 8 + `server.rs` 2）**：state 文件 v1 原子保存/覆盖/父目录/
失败清理/目标为目录；加载拒绝缺失/空/坏 JSON/数组/截断/未知 `state_version`/缺字段/坏 scene/重复 cp id/坏 snapshot，
超长 log（230→200）与 checkpoints（70→64）裁剪、空 label 归一、`cp-N` hint；`PersistenceInfo` 摘要**精确 5 字段**、
`note` 追加/清除 `last_save_error`、detail `exists`；`--state-file`/`--fresh`/`--no-persist`/默认路径解析与 USAGE；
**恢复**（scene+revision、cp 原 id/label/rev/gen/snapshot、usage、model 仅 ready 才恢复否则回退+日志、log 原样+启动+
`persistence.resumed`、`generation=0`、undo/redo 空、新 cp 从 max+1 且跳过冲突）；log 250 条恢复后 200 截断/seq 继续；
mock/live/v4-pro/mock-over-default/未知 model 的恢复与 fallback；`--fresh` 忽略+覆盖+修坏文件；损坏回退（坏 JSON/
scene 无效/版本不支持）与启动保存修复；`--no-persist` 不读不写（SHA/字节对比）；启动保存与**写失败不致命**（目录
路径→`persistence.save_failed`/`last_save_error`/note/成功后清除）；诊断字段（build/pid/scene/state_file/history/
redo_depth/usage/timings/errors/notes）与 `record_error` 不改日志；HTTP `/api/persistence` 形状/附加字段、`/api/diagnostics`、
`/api/state.persistence` 5 字段+`links`、405+错误计入、checkpoint 自动保存计数、resume+新 cp-2、`--fresh` 覆盖、
错误计数；`shared_with`/测试 helper 用 `--no-persist` 保证单测永不读写 workspace state 文件。
**P2-1 runtime 新增（body 1 + state 4 + server 2）**：`parse_runtime_preview_body`（空/`{}` 接受；非空对象/数组/
null/标量 → 400 E_BAD_REQUEST）；描述符 15 字段精确（minimal：available=false/reason/defaults/null 字段；
state.runtime + links.runtime + diagnostics.runtime）；orbit：dirty=true/frames=[]/元数据 null、模拟 preview 后
rendered=true/16 URL/元数据、generation 不匹配即失效（安全网）、显式 invalidate 后保留最后成功元数据、仅 motion
（无 runtime 块 → 默认 8/2/true/16）与仅 runtime（4 fps / 1.5 s / loop=false → 6 帧）；fake-renderer 成功（16 URL、
rev/gen/undo/usage/checkpoints 不变、log +1 `runtime.preview`、state.runtime/diagnostics 更新）、失败（500
`E_RUNTIME_RENDER` + detail、旧帧清除、dirty=true、log `runtime.preview_failed`、最后成功元数据保留）、缺帧（错误
提 `frame-003.png`、残留清理）、不支持场景（422 且不调用 renderer、不写日志）；**预览不持久化**（state 文件无
rendered_revision/preview_ms/frame URL；同 state 恢复后 available=true/dirty=true/frames=[]/meta null，旧帧即使
留在磁盘也不算有效；日志可含旧 runtime.preview 但不代表有效）；HTTP：GET /api/runtime 15 字段/不可用/405、
POST preview 空/`{}`→422、非空对象 400、坏 JSON 400、413、状态/日志/usage 不变、错误计数；帧白名单
（frame-016/999/abc/0000/16/PNG/extra/空/`../before`/`%2e%2e`/`%00` → 404；POST/HEAD → 405 Allow GET）；模拟有效
预览（frame-000 200 bytes+headers；frame-001 存在但越界 → 404；invalidate 后 404 + 文件删除 + 元数据保留）；
orbit HTTP 描述符可用/初始 dirty；`/api/state.runtime` 镜像。**真 GPU 16 帧烘焙见 §8.7 的 `runtime-smoke.ps1`。**

### 8.2 mock 模式契约冒烟（247 条断言，含 restart-resume 生命周期与 minimal runtime 检查）

```powershell
# 终端 A（从 engine 目录；fresh + 隔离 state 文件，避免触碰默认 out/studio/project_state.json）
.\target\debug\nx-studio-server.exe --port 4180 --fresh --state-file out/studio/verify/smoke-state.json
# 终端 B（-StateFile 可选，提供后额外校验 state 文件内容；脚本会自己起停 4188 上的隔离服务器）
powershell -NoProfile -ExecutionPolicy Bypass -File crates\nx_studio_server\scripts\smoke.ps1 -Base http://127.0.0.1:4180 -EngineRoot . -StateFile out/studio/verify/smoke-state.json -ResumePort 4188
# RESULT pass=247 fail=0   (旧 v2 171 条 + P2-1 持久化/诊断 57 条 + runtime minimal/白名单/405 19 条)
```

日志：`out/studio/verify/smoke-mock.log`；生命周期证据：`out/studio/verify/resume/`（`project_state.json`、`out/`、
`server-{a,b,fresh,corrupt,nopersist,failing}.out.log`、`blocked_state_dir/`）。覆盖（全部通过）：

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
- **最终一致**：undo×3 回 rev0；generation 全程 **14** 次递增（gen0→+14）；rev0、undo_depth 0、can_undo false、
  can_redo true、3 检查点、原始场景、640×360 before==after、`scene_after.json` rev0、日志/usage 一致。
- **P2-1（主 server）**：`state.persistence` 精确 5 字段（`enabled,note,path,resumed_on_start,saved_at`）+ `links`；
  `/api/persistence`：enabled/exists/resumed false/saved_at/note/state_version 1/save_count ≥1/无错误；`-StateFile` 给出时
  path 尾匹配、启动 state 文件 v1（saved_at==state、model mock、scene rev0、0 cp、usage 0、log 含
  `persistence.fresh`+`studio.start`）；`/api/diagnostics`：server_version/api_version/pid/uptime/build(debug 或
  release)/scene(path,rev,gen,entities,resolution)/state_file/resumed/model(id,provider,status,ready)/history
  (can_undo,can_redo,undo_depth,redo_depth,undo_limit)/checkpoint_count/usage/timings(5 个 last_*)/errors/notes；
  diagnostics 无 secret 样式串；**undo 后** `redo_depth=1`、undo_depth 0、last_undo_ms+last_apply_ms 非空；**redo 后**
  `redo_depth=0`、undo_depth 1、last_redo_ms 非空、checkpoint_count 1；空 undo 409 被记入 `errors.last`
  （code `C_NO_UNDO`, status 409）而日志不变；POST `/api/persistence`、`/api/diagnostics` → 405+Allow GET 且计入
  errors；最终 `/api/persistence.save_count ≥ 10`、saved_at==state、无错误；最终 diagnostics：rev0/gen=14、can_redo
  true、redo_depth > 0、undo_depth 0、3 cps、usage==/api/usage、errors.total>0、last.code 非空、state_file enabled/exists、
  last_restore_ms>0；**最终 state 文件**：v1、saved_at==state、scene rev0 原场景（Hero Cube/0.93/640×360）、3 cps
  （cp-1..cp-3）、usage.requests 3、model_id mock、log 22 条 == live `$logCount`（≤200）且含
  apply/undo/redo/checkpoint/restore/persistence.fresh。
- **P2-1 生命周期（smoke 自起停隔离 server：端口 4188，`out/studio/verify/resume/`，独立 state/out-dir；6 个进程共 33 条）**：
  - **A（首次）**：启动即保存（`save_count≥1`、diagnostics.pid==进程、resumed false）；prompt（批 rev0/gen0）→ apply
    暖光 rev1/gen1 → checkpoint `resume-cp`=cp-1@rev1/gen1 → 直接编辑（rename→`Persisted Hero`、translation
    [0.4,0.9,0]）rev2/gen2；state 文件：scene rev2、cp-1 快照仍为 Ember Cube@rev1、usage.requests 1、log 有
    apply/checkpoint、saved_at==state；diagnostics undo_depth 2 / redo_depth 0 / cp 1 / errors 0。
  - **B（同 state 重启）**：restore rev2、**generation 0**、can_undo/can_redo false、undo_depth 0；cp-1 原 id/label/
    rev1/gen1；usage 1/1；model mock；log 恢复（旧 checkpoint/apply）+ `persistence.resumed` + startup entries（≤200）；
    `/api/scene` 内容恢复（Persisted Hero、translation 0.4/0.9、light 0.62）；resumed_on_start true / saved_at 匹配 /
    diagnostics checkpoint_count 1 / depths 0。**重启后 prompt** 批 `expected_revision=2` + `expected_generation=0`
    （generation 归零的直接证据）；新建检查点→**cp-2**（label `post-resume`，无冲突）；**restore cp-1** →
    rev 2→3、gen 0→1、image_diff>0、内容=cp-1 快照（Ember Cube、translation 0.75、light 0.62）、cp 列表 [cp-1,cp-2]、
    undo_depth 1；diagnostics restores=1/last_restore_ms>0；state 文件 scene rev3、usage 2、log 有 resumed/restore/
    checkpoint。restore 后 **undo** → rev2/gen2（Persisted Hero）、redo_depth 1；**redo** → rev3/gen3（Ember Cube）、
    redo_depth 0、undo_depth 1。
  - **C `--fresh`**：rev0/gen0、0 cp、usage 0、resumed false、note 含 `--fresh`、log 有 `persistence.fresh` 且无旧
    checkpoint/apply/resumed；state 文件被改写为 rev0/0 cp/usage 0；隔离 out-dir 的 `scene_after.json` 为 rev0
    Hero Cube。
  - **D 损坏**（写入非法 JSON）：不崩，从 `--scene` 启动（rev0/gen0、0 cp、usage 0、Hero Cube）；log 有
    `persistence.load_failed`（warn）、无 `persistence.resumed`；`last_load_error` 非空、note 含 `--scene`；
    **启动保存把损坏文件修成有效 v1**（rev0、0 cp、saved_at 置位）。
  - **E `--no-persist`**：enabled false、resumed false、saved_at null、note 含 `--no-persist`、log 含
    `persistence.disabled`；从 `--scene` 开始；prompt+apply 成功（rev1/gen1）但 **state 文件 SHA256 不变**、仍 rev0。
  - **F state 路径是目录（写失败）**：服务器照常启动，log 有 `persistence.save_failed`（error）、`last_save_error`
    非空且 `note` 含该错误、saved_at null、`/api/persistence.exists=false`；**prompt 200 + checkpoint 201 仍成功**
    （内存 usage 1、cp-1），saved_at 仍 null、diagnostics state_file.exists=false/last_save_error 非空、≥2 条
    `persistence.save_failed`。
- **P2-1 runtime（主 server = minimal 场景，只读/不可用路径；19 条）**：`GET /api/runtime` 15 字段（available=false、
  reason="scene has no runtime or motion"、frames=[]、dirty=false、rendered=false、rendered_* null、defaults 8/2/true/16、
  scene rev0/gen=$gen）；`state.runtime` 镜像 + `links.runtime`；空 body 与 `{}` → 422 `E_NO_RUNTIME`（含 reason）、
  `{"fps":8}`/`[]` → 400 `E_BAD_REQUEST`、坏 JSON → 400 `E_BAD_JSON`；全部不改 scene/rev/gen/log/checkpoints/usage、
  无 `runtime.*` 日志；`/files/preview/frame-000.png` → 404 `E_NOT_FOUND`；`frame-abc.png`/`frame-0000.png`/
  `frame-000.png/extra`/`nope.png`/`/files/preview/` → 404；POST frame → 405+Allow GET；GET /api/runtime/preview → 405+
  Allow POST；POST /api/runtime → 405+Allow GET；diagnostics.runtime available=false；errors 计数增加。真 GPU 的
  16 帧烘焙在 `scripts/runtime-smoke.ps1`（§8.7），不放进此主流程（避免因环境无 GPU 使 v2 契约冒烟失败）。

### 8.3 浏览器 E2E（v2 前端 × 真后端，58 条断言 + 5 张截图）

```powershell
# fresh mock server @4180 后（P2-1 后需 --fresh + 隔离 state 文件；E2E 脚本自身要求 rev0/gen0）
.\target\debug\nx-studio-server.exe --port 4180 --fresh --state-file out/studio/verify/e2e-state.json
node crates\nx_studio_server\scripts\browser-e2e.mjs http://127.0.0.1:4180
# RESULT E2E pass=58 fail=0   （P2-1 后重跑）
# INFO timings: initial=1016ms prompt=1583ms apply_ui=3642ms undo_ui=3104ms redo_ui=3128ms restore_ui=3107ms
```

证据：`out/studio/verify/{e2e.log, e2e-result.json, e2e-pending.png, e2e-accepted.png, e2e-checkpoint.png,
e2e-restored.png, e2e-final.png, e2e-state.json}`。流程与覆盖（P2-1 后全部通过；新增的 `persistence`/`links` 字段对
前端是增量，前端显示无回归；`e2e-state.json` 为 E2E 结束时自动保存的最终 state：rev0/gen10、cp-1、usage 2）：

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

### 8.4 真实 DeepSeek v2 验证（live 模式，38 条断言；task-8 轮实测；P2-1 未重跑付费 prompt）

> P2-1 未改变 planner/provider 逻辑；为避免重复付费，本轮没有再次发起真实 prompt。下表的 prompt/apply/restore
> 数字来自 task-8 轮的真实 DeepSeek 运行（当时 94 单测、无持久化）。P2-1 的 live 验证是无 prompt 的模型持久化
> 检查（§8.4b）。重新验证完整 live 流程请用下面命令（现在需要 `--fresh` + 隔离 state 文件；`live.ps1` 要求 fresh server）。

```powershell
# 按 §2.3：key 只进启动子进程 env；banner 显示 live — 当前模型 deepseek/deepseek-flash
cd engine
.\target\debug\nx-studio-server.exe --port 4181 --fresh --state-file out/studio/verify/live-state.json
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

> 该轮 live 共 3 次 prompt（2 次真实 DeepSeek：flash、v4-pro；1 次 mock），每次 1 attempt、无重试/无自动重发付费请求。
> 只把 key 放进服务器子进程环境（提取后即从会话移除）；key 只打印过长度 35；`out/studio` 全文件扫描
> `sk-[A-Za-z0-9_-]{20,}` → 0 命中；服务端 stdout/stderr、证据 JSON/日志均无 key。

### 8.4b 真实 DeepSeek 的模型 id 持久化检查（P2-1；**无 prompt、无付费**）

真实 key 下验证「持久化模型 id 只在 ready 时恢复，否则回退默认并记日志」：

| 步骤 | 操作 | 实测 |
| --- | --- | --- |
| 1 | 带 key：`--port 4181 --fresh --state-file out/studio/verify/live-persist-state.json --out-dir out/studio/verify/live-persist-out` | live/flash ready；启动保存；`POST /api/model {"id":"deepseek/deepseek-v4-pro"}` → 200、current v4-pro ready、`saved_at` 更新；**state 文件 `model_id="deepseek/deepseek-v4-pro"`**（拷贝 `live-persist-state-v4pro.json`）；停服 |
| 2 | **不带 key**：同 state/out-dir 重启（无 `--fresh`） | 恢复成功：`resumed_on_start=true`、rev0/gen0、`model.id=mock`、provider mock；日志 **`persistence.model_fallback`（warn）**："持久化模型 `deepseek/deepseek-v4-pro` 当前不可用（status=not_configured）；已回退到默认模型 `mock`（provider mock）。"；`note` 同时说明回退与不恢复 generation/undo；state 被启动保存写回 `model_id="mock"`（`live-persist-fallback-state.json`）；停服，恢复 v4-pro 的 state 副本 |
| 3 | **带 key**：同 state 重启 | 恢复：**`model.id=deepseek/deepseek-v4-pro`、provider deepseek、`status=ready`、`resumed_on_start=true`**；日志有 `persistence.resumed`、**无** `model_fallback`；diagnostics `model.id/status` 一致；state 文件 `model_id` 仍 v4-pro（`live-persist-resumed-state.json`）；停服 |

证据：`out/studio/verify/live-persist-*.json`（switch / state-v4pro / fallback-state / resumed-state / state）与
`live-persist-*.out.log`、`.err.log`。全程无 prompt（usage requests 0，无付费）；key 只进步骤 1/3 的服务器子进程 env；
key 扫描 0 命中；三次服务器均已停止（4181 无监听）。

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
| state 文件损坏/不支持的 `state_version`/scene 或 snapshot 无效/重复 cp id | `persistence.load_failed` warn + 回退 `--scene`（rev 取文件值、gen 0）；`last_load_error`；启动保存修复文件；不崩（§8.2 D） |
| 停服 → 同 state 重启 | 恢复 scene（含 revision）、checkpoints 原 id、usage、log（≤200）、model id；**generation=0、undo/redo 空**；resumed_on_start=true（§8.2 B） |
| `--fresh` | 忽略并覆盖旧 state：rev 取 `--scene` 文件值、0 cp、usage 0、旧日志清空；`persistence.fresh`（§8.2 C） |
| `--no-persist` | 不读不写：enabled false、saved_at null、state 文件字节不变（§8.2 E） |
| state 路径不可写（目录） | 启动/操作仍成功；`persistence.save_failed` + `last_save_error`；请求不崩溃；后续可重试（§8.2 F） |
| 损坏/手改 state 里的 `model_id` | 目录里不存在或非 ready → 回退默认 + `persistence.model_fallback`；未知 id 也回退（单测） |
| 重启后使用旧待审核批 | `expected_generation` 不匹配（旧值>0 vs 新 0）→ 409 `C_GENERATION`；重新 `/api/prompt` 取 gen0 批（§6.6） |

### 8.6 清理

- 验证后：`Get-NetTCPConnection -LocalPort 4180,4181,4187,4188,4192 -State Listen` → 无（**我**启动的服务器均已停；
  包括 smoke 自起停的 6 个隔离服务器与 runtime-smoke 的 2 个隔离服务器）。无我启动的 headless Chrome/profile 残留；
  `out/studio` 临时日志（`_server.*`、`_smoke.log`、`_e2e.log`、`_check.log`、`_test.log`、`_build.log`）与
  `_unit_tests` 已清理。**默认 `out/studio/project_state.json` 未创建**；隔离 state/日志保留在
  `out/studio/verify/`（`smoke-state.json`、`e2e-state.json`、`live-persist-*.json`、`resume/`、`runtime/`、
  `runtime-*.json/.log`、`runtime-cli-out/`）。`out/studio` 顶层渲染产物（`before/after/diff.png`、`scene_after.json`）
  仍是 E2E 结束后的 rev0 原场景（runtime 验证全用隔离 out-dir）。lead 的 `start-studio.*`/`_lead_server.*`、
  `studio-v2-deepseek.png` 与其它 agent 的进程/文件未动（studio-web 自己的 4187 联调 server 属于其进程，不在
  “我的进程”内；最终状态以交付时实际检查为准，详见交付报告）。

### 8.7 runtime 预览真 GPU 验证（`scripts/runtime-smoke.ps1`，**62 条断言全过**）

```powershell
cd engine
powershell -NoProfile -ExecutionPolicy Bypass -File crates\nx_studio_server\scripts\runtime-smoke.ps1 -Port 4192
# RESULT pass=62 fail=0
```

（默认 `-Port 4187`，被占用时自动 +1；本轮用 4192 避开 studio-web 并行联调的 4187 —— 第一次用 4187 时被其 UI 的
并发 preview 干扰，初始 descriptor 已 rendered、日志多出一条 `runtime.preview`，故换隔离端口重跑，62/62 干净
通过。脚本自起停隔离 server，state/out/log 在 `out/studio/verify/runtime/`（`orbit-state.json`、`orbit-out/`、
`minimal-state.json`、`minimal-out/`、`orbit.out.log`、`minimal.out.log`）；不触碰默认 state。）

证据：`verify/runtime-smoke.log`、`runtime-smoke-result.json`（checks/耗时/16 个 hash）、
`runtime-orbit-initial.json`、`runtime-preview-orbit-1.json`、`runtime-preview-orbit-2.json`、
`runtime-frames.json`、`runtime-after-apply.json`、`runtime-after-restart.json`、`runtime-minimal.json`；
直接子进程 CLI 另测：`nx-studio-server.exe --render-sequence-only demos/scenes/orbit-showcase.json
out/studio/verify/runtime-cli-out` → exit 0、**16 帧 / 8.8 s / 16 distinct hashes**（`runtime-cli.out.log` /
`runtime-cli.err.log` / `runtime-cli-out/`）。

实测（RTX 3080 Ti / Vulkan / debug build 22:18:32 = renderer 22:17:24 修复版；orbit-showcase 7 实体 / 5 材质 / 640×360）：

| 项 | 实测 |
| --- | --- |
| 启动后 `GET /api/runtime` | available=true、reason=null、**dirty=true**、rendered=false、frames=[]、fps=8、duration_s=2、loop=true、frame_count=16、scene_rev=0 / scene_gen=0、rendered_* 与 preview_ms 全 null；`/api/state.runtime` 相同；log 无 `runtime.preview` |
| **preview #1** | HTTP 200，**4655 ms**（描述符 `preview_ms=4285.8`）；rendered=true、dirty=false、frames=16 条（`frame-000.png`…`frame-015.png`）；rendered_revision/generation=0/0；`rendered_at=2026-12-17T14:20:35.350Z`；rev0/gen0/undo 空/undo_depth 0/cp 0/usage 0 均不变；log **+1 `runtime.preview`**（info，render_ms=4285.8）；preview 目录 16 个文件 |
| 16 帧取回 | 全部 `GET /files/preview/frame-NNN.png` → 200 image/png；均 **640×360**；**16 个互异 SHA-256**；总 **1,614,137 bytes**（≈1.54 MiB，~100.9 KB/帧）；frame-000 / frame-008 / frame-015 两两不同；headers `X-Studio-Media-Key: preview-000` 等 |
| 白名单/方法 | `frame-016`、`frame-999`、`frame-abc`、`frame-0000`、`frame-000.png/extra`、`/files/preview/` → 404 `E_NOT_FOUND`；POST frame → 405 Allow GET；GET `/api/runtime/preview` → 405 Allow POST；POST `/api/runtime` → 405 Allow GET |
| **apply** `set_transform hero_cube` `[1.2,0.9,0.3]`（expected rev0/gen0） | 200 → rev1/gen1；GET /api/runtime：**dirty=true、rendered=false、frames=[]**、scene rev1/gen1；上一轮元数据保留（rendered_rev/gen 0/0、rendered_at、preview_ms=4285.8）；旧 `frame-000.png` → **404**；preview 目录 0 文件；undo_depth 1 |
| **preview #2** | HTTP 200，**4282 ms**（`preview_ms=4280.5`）；rendered=true、dirty=false、16 帧；rendered_revision/generation=1/1；`rendered_at=2026-12-17T14:20:42.433Z`；16 个互异 hash；frame-000、frame-008 的 hash 均与 preview #1 不同（新场景已重烘） |
| checkpoint `cp-1` @ rev1/gen1 | 201；`runtime.rendered=true`、frames=16、dirty=false（**checkpoint 不改场景 → 预览仍有效**）；frame-008 仍 200 |
| **undo** → rev0/gen2 | dirty=true、rendered=false、frames=[]；rendered_* 仍 1/1（last）；`frame-000` → 404；preview 目录 0 文件 |
| **redo** → rev1/gen3 | dirty=true、rendered=false、frames=[]；scene rev1/gen3 |
| **restore cp-1** → rev2/gen4 | dirty=true、rendered=false、frames=[]；`frame-000` → 404；rendered_* 仍 1/1；cp-1 保留；usage 0；log 含 runtime.preview ×2 + checkpoint/undo/redo/restore |
| **重启**（同 state，无 `--fresh`） | 恢复 rev2 / gen0 / cp-1；runtime：available=true、**dirty=true**、rendered=false、frames=[]；rendered_rev/gen、rendered_at、preview_ms **全 null**；旧 `frame-000` → 404；preview 目录被启动清空；恢复的 log 含旧 `runtime.preview` ×2（仅日志，不代表有效）；resumed_on_start=true |
| **minimal 场景** | GET /api/runtime：available=false、reason=`scene has no runtime or motion`、frames=[]、dirty=false、rendered=false、rendered_* 全 null、defaults fps8/duration 2/loop true/frame_count 16；`POST preview` 空 body 与 `{}` → **422 `E_NO_RUNTIME`**（reason）；`{"fps":8}`/`[]` → 400 `E_BAD_REQUEST`；坏 JSON → 400 `E_BAD_JSON`；state/log/usage 不变、无 `runtime.*` 日志；frame-000 → 404；405 守卫；diagnostics errors 计数增加、runtime.available=false |

**失败路径实测（旧 renderer 22:05，22:06 build）**：orbit-showcase `POST /api/runtime/preview` → **500
`E_RUNTIME_RENDER` after 62.6 s**（child exit 4；detail: `failed to render frame 2 (t=0.25s …): screenshot was not
written within 60s`；stderr 内有 Bevy Render thread panic `Failed to get point light visible entities:
QueryDoesNotMatch(...)`）；之后 `GET /api/runtime`：available=true、**dirty=true、rendered=false、frames=[]**、
metadata null；state rev0/gen0/undo 0/cp 0/usage 0 不变；log 有 `runtime.preview_failed`（warn）；preview 目录空。
证据：`runtime-after-failed-preview.json`、`runtime-after-failed-preview-state.json`、
`runtime-preview-failed-note.txt`。runtime-renderer 先试了主世界手动 `set_changed`（22:12）仍失败（CLI exit 4，
65.2 s），最终改为 sequence app 内每帧对灯 `set_changed()` 的 system（22:17:24）后通过（本表）。`runtime-cli.err.log`
为修复后成功版本（不含 panic）；失败细节见上述 note 与 `runtime-after-failed-preview*.json`。
**demo 数据注意**：runtime-renderer 发现 `orbit-showcase.json` 的相机 spin 方向疑似反了（中段帧可能只看到地面/
背景）并报给 lead；lead 已在 22:18:29 把相机 `spin_deg_per_s` 从 `[0,90,0]` 改为 `[0,-90,0]`。上表 22:20 的
runtime-smoke 用的是**修正后的 demo**（16 帧均有效且互异）；若之后 demo 再变，以 `runtime-smoke.ps1` 重跑为准，
不影响本后端 API 语义。

---

## 9. 已知限制

1. **无鉴权/权限档**：仅 `127.0.0.1`、无 token；任何本地进程可 `POST /api/apply` 等。`requires_review` 恒 true；
   自动执行档未实现。未来由 Gateway 承担鉴权/预算/限流/审计。
2. **持久化是快照，不是事务日志（P2-1）**：默认仅持久化 scene（含 revision）、checkpoints、日志最近 200 条、usage、
   模型 id；**generation、undo/redo 栈、redo_depth、指标计数器、errors、started_at 不持久化** → 重启后 generation=0、
   历史栈为空（旧待审核批会 `C_GENERATION`），指标从 0 计；`scene_after.json` 只是输出副本，不自动作为下次启动场景
   （state 文件才是；手工 `--scene out/studio/scene_after.json` 仍可但 rev 取文件值、历史空）。**损坏/不支持版本/校验失败
   的 state 文件在回退 `--scene` 后会被启动保存覆盖（无自动备份/归档）**：若其中有需要保留的内容请先复制；没有
   state 格式迁移（仅 `state_version=1`；更高/更低版本按"无法恢复"回退）。`--no-persist` 不删除已有文件，只是不读
   不写（之后默认启动仍会恢复旧 state）；`POST /api/reset` 未实现（用 `--fresh`）。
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
   可计）；`requests` 含失败规划；跨模型累计、**P2-1 起随 state 文件持久化并恢复**（prompt 记录后自动保存）；
   `--fresh`/`--no-persist`/新 state 文件从 0 开始；不按模型/时间分桶、不持久化每请求明细；无费用估算
   （未来 Gateway 可加价目）。重启恢复后 `state.usage` 即旧值（不是 0）。
7. **渲染依赖 GPU/wgpu 与可渲染场景**：无 GPU/无激活相机 → `E_RENDER`；启动渲染失败服务器仍启动、`/files/*` 404、
   之后操作重试渲染；渲染不可取消（杀掉服务器时子进程可能短暂残留）；高分辨率场景更慢；改分辨率 apply 需 2 次
   渲染；undo/redo 一次 1 次渲染；restore 通常 1 次（尺寸变化时 2 次）。
8. **改分辨率后的历史产物**：undo/redo 目标尺寸与旧 `after.png` 不同 → `outcome.image_diff` 省略（不可比），
   `diff.png` 为当前尺寸的空差异；restore 若目标尺寸不同 → before 按目标尺寸重渲染（`before_rendered=true`）。
   分辨率变化只记录 `settings_changed`；`before.png` 是"当前场景按新尺寸重渲染"（不是旧图），这是保证同尺寸 diff
   的代价（文档化）。
9. **检查点细节**：只存场景内容快照（不含选中的模型/usage/日志）；容量 64 FIFO（满时淘汰最早，日志说明）；
   未做检查点删除/重命名；restore 未知 id 404；`cp-N` 在同进程不复用；**P2-1 起检查点随 state 持久化**：恢复保留
   原 id/label/revision/generation/snapshot，新检查点从最大 `cp-N` 之后继续并跳过已占用 id（重启不再从 1 开始，
   除非 `--fresh`/无 state）；restore 会清空 redo；快照的 `revision/generation` 是历史元数据（restore 用当前+1）。
   检查点快照会让 state 文件随检查点数量增长（≤64 × 场景），没有单文件大小上限/压缩。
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
15. **未做**：undo/redo 栈与 generation 持久化（有意不做）、检查点删除/重命名、`POST /api/reset`（用 `--fresh`）、
    多场景/项目、流式 prompt、自动执行权限档、文件级 diff、评测/测试面板、GPU/耗时深度指标、本地 wgpu 推理（仅
    接口占位，未实现/未测试）、`/models` 结果缓存、价格/费用估算、审批评论、拒绝审计（拒绝只在浏览器发生）。
16. **持久化并发/健壮性**：单进程单写者；**无文件锁**（两个服务器共享同一 state 文件时 last-writer-wins，可能丢
    更新）；每次保存是整文件重写（含全部检查点快照），场景/检查点大时写放大；只用同目录 temp+rename + `sync_all`，
    没有目录 fsync/掉电一致性保证，也没有历史版本/备份；写失败被记录并重试，但不会回滚已提交的内存状态；启动
    保存发生在 bootstrap 之后（渲染失败也会保存场景/usage 等；`render.initial_failed` 记录在日志中）；state 文件
    含场景、检查点、最近 200 条日志（提示文本截断 160 字，含用户 prompt 片段）、usage、模型 id——**不含 key**，但
    按项目数据保护（不加密、无访问控制，随 `out/studio` 的 OS 权限）；显式 `--state-file` 可放任意路径。
17. **`--fresh`/`--no-persist`/`--scene`**：`--fresh` 不清除隔离 out-dir 的旧图，但启动 bootstrap 会清并重渲染当前场景；
    `--fresh` 覆盖 state 文件（无备份）；`--no-persist` 仍要求 `--scene` 存在并校验通过（始终是回退/起始源）；即使
    恢复成功启动时也会先读取并校验 `--scene`（scene 文件删了不能只靠 state 启动）。默认 state 路径固定在
    `engine/out/studio/project_state.json`，**不随 `--out-dir` 改变**（隔离测试请显式 `--state-file`）。
18. **`/api/diagnostics` 的口径**：`history.redo_depth` 是本服务跟踪（+1/undo、−1/redo、apply/restore/恢复归零；
    `SceneStore` 无公开 getter），与 `can_redo` 一致；`timings.*` 是最近成功操作的耗时（重启后为 null、计数从 0）；
    `errors.total` 只数**错误响应**（含 404/405/413/畸形请求），不含自动保存失败（见 `persistence.last_save_error`）；
    `errors.last.message` 截断 200 字符；`build.profile` 为 debug/release（本机 debug）。`/api/persistence` 的
    `exists`/`note`/`save_count`/`last_*_error` 为运行态，`/api/state.persistence` 只给精确 5 字段摘要。
19. **状态文件位置与文档**：默认 `project_state.json` 位于 `out/studio/`（通常被仓库忽略）；不要把它当 source of truth
    提交或跨机器搬运（含本机产物的 rev/检查点）；跨机/跨版本用 `--scene` + `--fresh` 或导出的场景 JSON。
20. **runtime 预览是烘焙帧，不是实时播放器（P2-1 runtime）**：`POST /api/runtime/preview` 串行烘焙 ≤48 帧（每帧一次
    同步 headless 截图 + PNG 编码）；16 帧实测耗时见 §8.7（`preview_ms`，几十秒级）；没有 60 fps 实时循环/物理/
    动画播放头；无逐帧进度、无取消端点（同一状态锁内完成或 180 s 超时杀子进程）；烘焙期间 `/api/state` 等请求等待；
    `GET /api/runtime` 与 `/files/preview/*` 很快。超时 180 s（`SEQUENCE_RENDER_TIMEOUT_SECONDS`）对很慢的机器可能
    仍需放宽（当前仅文档/常量，无 CLI 覆盖）；无手动取消。帧仅在当前进程有效、不持久化。
21. **预览失效语义**：启动/恢复/`--fresh` 后必为 `dirty=true`、`frames=[]`、`rendered=false`、`rendered_*`/`preview_ms`
    为 null；`apply`/`undo`/`redo`/`restore` 提交（rev 或 gen 改变）→ 旧帧删除、`dirty=true`、`frames=[]`；
    `checkpoint`/`model.switch`/`prompt`/失败的操作不失效；`rendered_revision/generation/rendered_at/preview_ms` 是
    **最近一次成功** preview（dirty 时可能落后于当前 scene_revision/generation，仅作诊断/显示“上次渲染”）；权威
    字段是 `rendered`/`frames`/`dirty`。`rendered=false` 时旧帧被删且 `/files/preview/*` 一律 404。失败的 preview
    会清旧帧并使 `dirty=true`（即使此前有有效预览）；`--no-persist` 与预览无关（预览从不写 state 文件）。
22. **预览渲染的限制/历史**：需要可用的 GPU 与可渲染场景（无 active camera → `E_RUNTIME_RENDER`）；实际渲染由
    runtime-renderer 的 `nx_bevy_render::render_scene_sequence` 完成（本 crate 不改/不重写它）；已知 Bevy 0.20.1
    point-light 可见实体 query 问题曾使 orbit-showcase frame 2 在首次实现中 panic/超时（本后端正确返回
    `E_RUNTIME_RENDER`、清旧帧、状态不变；见 `verify/runtime-after-failed-preview*.json`），runtime-renderer 修复后
    实测通过（§8.7）；若以后更换/升级 Bevy，请重跑 `runtime-smoke.ps1`。`preview/` 目录在 out-dir 下（默认
    `out/studio/preview/`）；启动、每次 preview 前与每次失效都会清空它；不提供目录列表；帧名 3 位（最多 48 帧）。
    预览成功只写内存日志（之后若发生 apply 等保存，`runtime.preview` 日志条目会随审计日志进入 state 文件；帧 URL/
    元数据永不进 state 文件）。`--render-sequence-only` 是隐藏内部子模式（不读 state/不监听端口；子进程 env 去掉
    key）；`GET /api/runtime`、`POST /api/runtime/preview` 无鉴权（与其它 API 一样仅 loopback，任何本地进程可触发
    烘焙/占用 GPU）。
23. **runtime 是纯增量契约**：`/api/state.runtime` = 与 `GET /api/runtime` 相同的 15 字段（含 16 条 URL）；`links.runtime`；
    `diagnostics.runtime` 摘要（`frame_urls` 计数，不含 URL 数组）；错误码 `E_NO_RUNTIME`(422)/`E_RUNTIME_RENDER`(500)
    计入 diagnostics `errors`（422 记一次；成功 preview 不记错误）；成功/失败 preview 各写一条审计日志（`runtime.preview`/
    `runtime.preview_failed`），因此会影响日志条数与（若之后保存）日志内容；不改变 scene/revision/generation/undo/
    checkpoint/usage。旧前端/脚本不读这些字段不受影响；消费端由 studio-web 的 task-18 实现（本 crate 未改 `apps/studio`）。

---

## 10. 与未来 Gateway 的关系

- 本服务是**本机引擎侧执行端**：持有 `SceneStore`、渲染器、检查点、本机项目 state 文件与（当前）`DEEPSEEK_API_KEY`
  环境变量。v2 已把 generation 严格 CAS、模型目录/切换、检查点/恢复、usage 计数纳入契约；**P2-1 起**本机项目状态
  （scene+revision、checkpoints、日志 200、usage、模型 id）跨重启持久化 + 诊断端点。Gateway 可在此之上负责：
  凭据保管/轮换（不把 key 交给本服务，而由 Gateway 代理 provider 调用或下发短时 token）、多模型目录与
  `/models` 发现、预算/限流/费用账本（基于 `/api/usage` 或自身计量）、身份与权限档（决定 `requires_review`
  是否可自动执行）、多客户端/会话（**本机 state 文件是单写者、无锁、无鉴权**）、SSE/WS 流式、跨用户/远程的
  检查点与项目持久化/共享（本机 state 文件不是多用户存储）。
- 接入方式：Gateway 可设置 `DEEPSEEK_API_KEY` 或在 `planner.rs` 替换 provider 构造（`run_prompt_loop` 接受任意
  `ProviderAdapter`；`models.rs` 的目录是静态构建，可替换为 Gateway 下发目录）；在本服务前加鉴权/路由，保留
  13 个 API + 3 个 `/files/*`；`state`/`scene`/`models`/`usage`/`outcome`/`error`/`persistence`/`diagnostics`
  形状稳定，可继续作为 Studio 契约。Gateway 可把 `GET /api/persistence`、`GET /api/diagnostics` 汇总为健康/状态面板。
- 后续增量：`/api/stream`、`/api/validate`、`/api/eval`、`DELETE /api/checkpoint`、`POST /api/reset`、state 版本迁移/
  备份/锁（多实例）、多项目切换与远程存储、`expected_generation` 已接入（P1 遗留限制已解决）、本地
  `nx_llm_local` 运行时接入（当前仅目录占位）。**runtime 预览**在本机同步烘焙（自己起 `--render-sequence-only`
  子进程、GPU、180 s 超时、不持久化帧）；Gateway/远程部署若要多人共享/后台任务，可把 `POST /api/runtime/preview`
  作为渲染 worker 作业排队、用 `GET /api/runtime` 轮询，并把帧 URL 代理/缓存到 CDN——本服务的帧 URL 只在当前进程
  有效（`dirty`/重启后 404），不是持久媒体存储。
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
| `404 E_CHECKPOINT_NOT_FOUND` | 检查点 id 不存在（正常重启恢复后旧 id 仍有效；`--fresh`/新 state 才重置）；`GET /api/scene` 看列表 |
| `409 C_NO_REDO` / `C_NO_UNDO` | redo/undo 栈空；apply 会清 redo；**重启后 undo/redo 栈本来为空**（不持久化） |
| 重启后 `generation` 变成 0 / 指标计数变 0 | 预期：generation、undo/redo、metrics 不持久化（§6.6）；旧待审核批 → `409 C_GENERATION`，重新 prompt 取 gen0 批 |
| 启动后看到「旧」场景/检查点，而不是 `--scene` | 默认自动恢复 state 文件（预期）；要从头开始用 `--fresh`（覆盖旧 state）或 `--no-persist`（不读不写） |
| 想清空项目状态 | `--fresh` 启动一次（从 `--scene` 覆盖 state 文件）；或停服删除 state 文件；`--no-persist` 不清文件 |
| 日志 `persistence.load_failed` / 回退到 `--scene` | state 文件损坏/版本不支持/scene 或 snapshot 校验失败：看 `last_load_error` 与日志；启动保存会把坏文件修成有效 v1（旧内容不保留，先备份） |
| 日志 `persistence.save_failed` / `last_save_error` | state 路径不可写（权限/目录/磁盘）；请求仍成功，内存状态可用；修路径/权限后下次保存成功会清错（`note` 后缀消失） |
| `/api/state.persistence` 缺字段 / 前端显示 undefined | 应为**精确 5 字段** `enabled,path,resumed_on_start,saved_at,note`（`saved_at` 可 null）；前端别把 `exists` 当 state 字段（在 `/api/persistence`） |
| 恢复后模型不是重启前那个 | 持久化模型 id 仅在当前 ready（如带 key）才恢复；无 key/未知 → 默认模型 + `persistence.model_fallback` warn（`note` 有说明） |
| `--fresh` 或 `--no-persist` 没生效 | 核对启动参数：launcher 的 `-Fresh`/`-Scene` → `--fresh`，`-NoPersist` → `--no-persist`；`--state-file` 是否与之前相同（默认 `out/studio/project_state.json`，不随 `--out-dir`） |
| `set generation` 报 `C_PATH_NOT_FOUND` | 正常：generation 不在场景 JSON；由 `expected_generation` CAS 管理 |
| 前端显示 `渲染: files` / "无来源元数据" | 预期：真实后端省略 `media`（见 §5.1/§9.10） |
| 改分辨率 apply 变慢 | 正常：before 按新尺寸重渲染（`before_rendered=true`、`resolution_changed=true`） |
| 前端仍显示旧文案/选择器变化 | 前端由 studio-web 维护；后端契约见 §5；若 E2E 选择器失效需同步 `scripts/browser-e2e.mjs` |
| `smoke.ps1` 报 "starts at revision 0" / cp-1 / persistence 检查失败 | 主 server 必须用 **`--fresh --state-file out/studio/verify/smoke-state.json`** 启动（不能带旧状态/不能 `--no-persist`）；`-StateFile` 与启动参数一致；`browser-e2e.mjs` 同样要用 `--fresh`（+隔离 state） |
| `GET /api/runtime` `available=false` | 场景既无 `runtime` 块也无实体 `motion`（minimal 场景默认如此）；`POST /api/runtime/preview` → `422 E_NO_RUNTIME` 是预期；用 `demos/scenes/orbit-showcase.json` 或给场景加 runtime/motion |
| `dirty=true` 但 `frames=[]` | 还没烘焙或已失效（apply/undo/redo/restore、重启/恢复、上次失败）→ 重新 `POST /api/runtime/preview`；checkpoint/model 切换/prompt 不会让它 dirty |
| `GET /files/preview/frame-NNN.png` → 404 | 帧路由 GET-only（POST/HEAD 405）；仅当 `rendered=true` 且 `NNN < frame_count` 且文件存在才 200；失效/重启后旧帧被删；先 `GET /api/runtime` 看 `rendered/dirty/frames`；`NNN` 必须恰好 3 位数字 |
| `POST /api/runtime/preview` → 500 `E_RUNTIME_RENDER` | 看 `error`（摘要）/`detail`（截断 stderr）与服务器日志、`out/studio/preview`；常见：无 GPU/无 active camera、子进程 exit 4、180 s 超时、缺帧；scene/rev/gen/undo/cp 未变、旧帧已清（dirty=true）；修好后重试。orbit-showcase 的第一次 Bevy point-light panic 已由 runtime-renderer 修复（§6.7/§8.7） |
| 烘焙 preview 时 `/api/state` 等待、耗时数十秒 | 正常：preview 持状态锁串行烘焙（16 帧，见 §8.7），是离线烘焙不是实时流；等 `POST` 返回后 `rendered=true` 再播帧 |
| 重启/恢复后要重新点播放/生成 | 预期：预览帧与元数据不持久化；启动清 `preview/`，`available=true` 场景为 `dirty=true/frames=[]/rendered=false`；重新 `POST /api/runtime/preview` |
| 有有效预览时创建 checkpoint 后还能播吗 | 能：checkpoint 不改场景/rev/gen，预览保持有效；`apply`/`undo`/`redo`/`restore` 后失效（旧帧 404） |
| `runtime-smoke.ps1` 失败/找不到端口 | 需要可用的 GPU 与 debug 二进制 `target/debug/nx-studio-server.exe`；脚本自起停隔离 server（默认 4187，占用自动 +1..）；看 `verify/runtime/*.out.log/.err.log` 与 `runtime-smoke.log` |

**证据索引**（`engine/out/studio/verify/`）：

- **mock 冒烟（runtime 后 247/247）**：`smoke-mock.log`；隔离生命周期证据在 `resume/`（`project_state.json`、`out/`、
  `server-{a,b,fresh,corrupt,nopersist,failing}.out.log`、`blocked_state_dir/`、`out_blocked/`）；主 server 的隔离
  state 文件 `smoke-state.json`（运行结束：rev0、cp-1..3、usage 3、log 22 条、model mock）。
- **runtime 真 GPU（62/62，task-17）**：`runtime-smoke.log`、`runtime-smoke-result.json`（62 checks + 耗时 + 16×2 hashes）、
  `runtime-orbit-initial.json`、`runtime-preview-orbit-1.json`、`runtime-preview-orbit-2.json`、`runtime-frames.json`、
  `runtime-after-apply.json`、`runtime-after-restart.json`、`runtime-minimal.json`、`runtime/`（隔离 server 的
  `orbit-state.json`、`orbit-out/`、`minimal-state.json`、`minimal-out/`、`orbit.out.log`、`minimal.out.log`）；
  直接 CLI：`runtime-cli.out.log`、`runtime-cli.err.log`、`runtime-cli-out/`（16 帧 / 8.8 s）；
  **失败路径证据（旧 renderer）**：`runtime-after-failed-preview.json`、`runtime-after-failed-preview-state.json`、
  `runtime-preview-failed-note.txt`。
- **浏览器 E2E（58/58，P2-1 后重跑；runtime 轮未重跑）**：`e2e.log`、`e2e-result.json`、`e2e-pending.png`、
  `e2e-accepted.png`、`e2e-checkpoint.png`、`e2e-restored.png`、`e2e-final.png`、`e2e-state.json`（v2 前端）。
- **真实 DeepSeek v2 prompt 流程（38/38，task-8 轮）**：`live-run.log`、`live-state-before.json`、`live-models.json`、
  `live-models-probe.json`、`live-prompt-flash.json`、`live-apply-flash.json`、`live-scene-after-flash.json`、
  `live-undo.json`、`live-redo.json`、`live-checkpoint.json`、`live-model-switch.json`、`live-prompt-v4.json`、
  `live-apply-v4.json`、`live-scene-after-v4.json`、`live-restore.json`、`live-undo-after-restore.json`、
  `live-redo-after-restore.json`、`live-model-switch-mock.json`、`live-prompt-mock.json`、
  `live-model-switch-flash.json`、`live-usage.json`、`live-final-state.json`（flash + v4-pro + mock）。
- **P2-1 live 模型持久化（无付费 prompt）**：`live-persist-switch.json`、`live-persist-state-v4pro.json`、
  `live-persist-fallback-state.json`、`live-persist-resumed-state.json`、`live-persist-state.json`、
  `live-persist-{a,fallback,resumed}.out.log/.err.log`（v4-pro 有 key → 无 key 回退 mock+fallback 日志 → 有 key 恢复
  v4-pro ready）。
- 运行产物：`engine/out/studio/{before,after,diff}.png`、`scene_after.json`；**默认 `project_state.json` 未创建**。
- 测试命令：`cargo test -q -p nx_studio_server --lib`（**118/118**）；`smoke.ps1`（247/247）；`runtime-smoke.ps1`
  （62/62）；脚本见 §8；`_unit_tests` 与临时日志已清，`out/studio` key 扫描 0 命中。
- 非本 crate 文件（其他 agent 生成，未动）：`apps/studio/**`（studio-web）、`start-studio.*`/`_lead_server.*`、
  `studio-v2-deepseek.png`、`demos/`。
