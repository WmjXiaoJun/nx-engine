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
| task-4 | `studio-backend` | `nx_studio_server`：Studio 四端点接真实引擎（SceneStore/provider/渲染/图像 diff） | in_progress |
| task-5 | `core-fixes` | KNOWN_ISSUES 高优：schema 感知 set / 校验 op 归因 / revision-CAS / 未知字段 | in_progress |
| task-6 | lead | 真实 DeepSeek 固定 + API 严格性 + 本报告 | in_progress |
| task-7 | `local-llm` | `nx_gguf`：GGUF v2/v3 解析、Q4_0/Q8_0/F16 反量化、元数据 helper | in_progress |

## 4. 下一步（未开始）

- P1-4 本地 LLM 运行时：在 nx_gguf 之上做 tokenizer/chat template、KV cache、sampler、Q4/Q8 WGSL 内核与 token 生成，跑在 Bevy RenderDevice 上。
- P1-5 Bevy wasm 构建（`bevy/webgpu`）+ 浏览器端体积/启动实测；CI 首次真实运行；性能基准；record/replay 与 agent eval 基线。
