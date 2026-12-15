# P1 Report (work in progress) — 真实 DeepSeek 闭环 + Studio 真引擎 + backlog

- 日期：2026-12-15（进行中，随任务完成更新）
- 目标（P1 第一阶段）：真实 DeepSeek 闭环验证并固化；Studio 四端点接真实引擎后端；清 KNOWN_ISSUES 高优项；产出 P1 报告。
- 本文件是**进行中**记录；最终状态以之后的 commit 与任务看板为准。

## 1. 真实 DeepSeek 闭环（已完成）

- 密钥：使用 DSH 当前配置的 `DEEPSEEK_API_KEY`（`.dsh/.credentials.yaml` 的 `refs.DEEPSEEK_API_KEY`），仅在本地进程环境变量里使用；**未写入仓库、未打印、未提交**。
- 端点：官方 `https://api.deepseek.com`（OpenAI 兼容）；`GET /models` 在 2026-12-15 返回的模型：**`deepseek-flash`、`deepseek-v4-pro`**。
- 真实运行：`nx_llm_loop_demo`（`nx_demo`）对 `examples/nx/minimal_scene.json`，模型 `deepseek-flash`：
  - provider=`deepseek`，model=`deepseek-flash`，attempts=**1**
  - 工具调用 `apply` 提交成功，revision **0 → 1**；changed entities `hero_cube, sun`，changed materials `ground`
  - 图像 diff（threshold 8）：`changed_pixels=66059 / 230400`（**28.67%**），`mean_abs_error=6.2548`，`max_abs_error=81`，bbox `640×160 @ (0,200)`
  - `undo` 后 `restored_original_scene=true`，revision 回到 0
  - 产物：`out/demo_deepseek/{before.png, after.png, diff.png, scene_after.json}`
- 固化改动：
  - `nx_demo` 默认 DeepSeek 模型从过时的 `deepseek-chat` 改为 **`deepseek-flash`**（可用 `NX_DEEPSEEK_MODEL` 覆盖；`GET /models` 可查当前模型）。
  - `OpenAiCompatConfig` 新增 `request_timeout_ms`（默认 300s）与 `connect_timeout_ms`（默认 15s），避免网络请求无限挂起。
  - 真实 HTTP 适配器已有 mock conformance tests；真实联调结果记录于本节。

## 2. nx_llm_api 严格性（进行中 → 完成见下）

- 给 API 契约结构/枚举加 `#[serde(deny_unknown_fields)]`：ContentPart、Message、ToolCall、ToolSpec、ResponseFormat、ReasoningConfig、Sampling、ChatRequest、Usage、StreamEvent、LlmError、Pricing、ModelCapabilities、ModelInfo、ChatResponse。
- 相应 edge test 从“未知字段被忽略”改为“未知字段被拒绝”。
- 验证：`cargo test -q -p nx_llm_api -p nx_llm_provider_openai` → 4 + 27 + 10 全过。

## 3. 进行中的 P1 任务（共享任务板）

| 任务 | 负责人 | 内容 | 状态（开始本文件时） |
|---|---|---|---|
| task-4 | `studio-backend` | `nx_studio_server`：Studio 四端点接真实引擎（SceneStore/provider/渲染/图像 diff） | completed（lead 复核 59 tests + 74 smoke） |
| task-5 | `core-fixes` | KNOWN_ISSUES 高优：schema 感知 set / 校验 op 归因 / revision-CAS / 未知字段 | completed（lead 复核全绿） |
| task-6 | lead | 真实 DeepSeek 固定 + API 严格性 + 本报告 | completed |
| task-7 | `local-llm` | `nx_gguf`：GGUF v2/v3 解析、Q4_0/Q8_0/F16 反量化、元数据 helper | in_progress |

### 3.1 core-fixes 结果摘要（task-5，已复核）

- **schema 感知 `set`**（选 A）：按 `nx_scene` 的 serde 定义解析路径；缺省可选/默认字段可创建（`name`/`description`、`camera`/`light`/`mesh`、`camera.aspect`、point light `range`、`settings.active_camera`、`transform.rotation_euler_deg` 及其元素路径），`null` 可清除 Option/整个组件；子路径不能穿过缺失组件（hint 提示先整体 set 组件）；新 map 条目仍需 `spawn`/整体替换；revision/version 仍禁止 set。JSON 契约、序列化与 typed op 不变。
- **校验错误归因**：保持“仅最终状态校验、允许中间瞬态”。失败时按 op 前缀重放，从后往前找最近一次引入该 surfaced 错误的 op；预存或无法安全归因时为 None。`op_index` 对应 surfaced 错误，不保证是最小下标；`details` 形状不变（per-error 归因未做）。
- **revision/CAS**：`restore` 采纳内容但 revision = current+1（不倒退/复用）；`apply`/`restore` 使用 `checked_add`，溢出新错误码 `C_REVISION_OVERFLOW`；新增 store 本地单调 `generation`（`SceneStore::generation()`、`ApplyOutcome.generation`、`CommandBatch.expected_generation` 严格 CAS，`C_GENERATION`）；undo/redo 仍恢复历史 revision（保持 nx_demo 语义），跨历史严格 CAS 用 generation（文档化）。旧客户端仅用 `expected_revision` 的行为不变。
- **构造与版本**：新增 `SceneStore::try_new`（校验，`C_VALIDATION`）；`apply` 不再静默改写 version（非法 version 报 `E001`）；空批/无变化批仍计一次提交（revision+1、generation+1、占 undo 槽），已文档化。
- **验证**：`cargo test -q -p nx_scene -p nx_commands -p nx_cli -p nx_demo` 全绿（核心回归 116 tests：nx_commands edge 38 + transactions 13、nx_scene 21+11、nx_demo 17+4；nx_cli 构建通过）。与 `nx_llm_api`（task-6）的严格性改动兼容。
- 未完成（仍 open）：JSON 数组位置式填充 struct、重复 map key（需自定义反序列化，影响面大）；per-error op 归因；显式材质创建 op；`nx_studio_server` 的 `/api/apply` 白名单暂未接受 `expected_generation`（不影响现有功能）。

### 3.2 studio-backend 结果摘要（task-4，已复核）

- 新增 `crates/nx_studio_server`（二进制 `nx-studio-server`，std-only HTTP/1.1，无新增外部依赖），把未改动的 `apps/studio` 前端接到真实引擎：
  - `GET /api/state`、`POST /api/prompt`、`POST /api/apply`、`POST /api/undo`、`GET /files/{before,after,diff}.png` 与 4 个静态白名单文件。
  - 真 `SceneStore`（revision/CAS/事务/校验/undo）、真 provider（`DEEPSEEK_API_KEY` → DeepSeek，默认 `deepseek-flash`；否则离线 mock）、真无头渲染（`nx_bevy_render` 子进程一次渲染，避免多 Bevy App）与 `nx_image_diff`。
  - **apply 顺序**：先 dry-run 预检 → 子进程渲染 preview → 与当前 after 做图像 diff → 才提交（revision+1、undo 栈）；校验/渲染/差异失败时状态、日志、undo、产物全不变。
  - **undo**：先探测恢复场景并渲染，再 `store.undo()`；撤销后 before==after 且 diff 为空差异。
  - **prompt**：不持锁调用 provider，不修改 store/log/revision/不写文件；审核门控 + 结构化错误回喂 + 最多 3 次；传输错误不重试。
  - **安全**：固定 127.0.0.1，默认端口 4180（避开 4173）；请求体 64 KiB、头 16 KiB、ops ≤ 256；静态/媒体白名单；密钥 `SensitiveKey` 脱敏、不进日志/文件/错误、渲染子进程 env 移除；日志仅 `METHOD path → status (ms)`。
- 验证（lead 复核 + teammate 报告）：`cargo test -q -p nx_studio_server --lib` **59 passed**；mock 契约冒烟 **74/74**（lead 复跑）；未改前端 × 真后端 headless Chrome E2E **29/29**；真实 DeepSeek live 脚本 **17/17**（3 次运行 attempts=1；证据在 `out/studio/verify/`）。真实运行：`deepseek-flash`，rev 0→1，image diff 32.243% 像素变化（阈值 8），undo rev 1→0 并精确恢复；无 key 泄漏（扫描 `sk-…` 0 命中）。
- 已知限制（详见 crate README §7）：Studio 批只用 `expected_revision`（`expected_generation` 未接入，前端约定 3 字段）；前端硬编码的 mock 文案无法由后端覆盖；改分辨率批会被 `E_IMAGE_DIFF` 拒绝（提交前失败）；状态全内存；无鉴权/流式/多用户；`apply`/`undo` 持锁渲染约 2.6s；mock 批仅针对 minimal_scene。

## 4. 下一步（未开始）

- P1-4 本地 LLM 运行时：在 nx_gguf 之上做 tokenizer/chat template、KV cache、sampler、Q4/Q8 WGSL 内核与 token 生成，跑在 Bevy RenderDevice 上。
- P1-5 Bevy wasm 构建（`bevy/webgpu`）+ 浏览器端体积/启动实测；CI 首次真实运行；性能基准；record/replay 与 agent eval 基线。
