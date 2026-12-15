# P0 Report �?LLM-native engine kickoff

- 日期�?026-12-15
- 基线：fork of `bevyengine/bevy` **v0.20.1**（commit `a0577b5`），分支 `nx/main`，`upstream` remote 指向上游�?*未修改任�?Bevy crate**，所有工作都是新�?`crates/nx_*`、`apps/studio`、文档与 CI�?- 工具链：Rust **1.97.1**（Bevy 0.20.1 MSRV；`rustup override` �?`engine/` 生效），wasm32 target 已加�?- 依据：`DESIGN_V3.md` / `MODEL_LAYER.md` / `DECISIONS.md`（工作区根目录）+ 本目�?`rfcs/0001..0003`�?
## 1. 完成度总览

| 计划�?| 状�?| 证据 |
|---|---|---|
| Fork + 仓库/工具�?| �?| `engine/`（Bevy 0.20.1 + nx crates �?workspace），`nx/main` 分支�? 个提交（�?§6�?|
| RFC | �?| `docs/rfcs/0001-engine-architecture.md`、`0002-command-transactions.md`、`0003-llm-model-layer.md` |
| CI | �?配置完成�?*尚未�?GitHub 实际运行** | `.github/workflows/nx.yml`：core tests（Ubuntu/Windows）、wasm check、Bevy integration tests、Studio smoke |
| 场景/命令/事务�?| �?| `nx_scene`、`nx_commands`（revision CAS、dry-run、原子回滚、undo/redo/restore、稳定错误码�?|
| 统一 LLM API + 首发 DeepSeek 适配 | �?代码 + mock 契约测试�?*真实 DeepSeek 未联�?*（环境无 `DEEPSEEK_API_KEY`�?| `nx_llm_api`、`nx_llm_provider_openai`（OpenAI 兼容/DeepSeek profile：reasoning_content、工具流、JSON、错�?usage 映射、`/models`�?|
| Bevy 无头渲染（JSON 场景 �?PNG�?| �?| `nx_bevy_render`（SubApps 手动驱动 + `Screenshot`），RTX 3080 Ti / Vulkan 实测 640×360�?7 �?|
| 渲染反馈（图�?diff�?| �?| `nx_image_diff`：changed 像素/比例、mean/max 误差、bbox、高亮图 |
| 共享 RenderDevice 计算 + 异步回读 spike | �?| `nx_llm_compute`：WGSL f32 GEMV�? �?帧分块，7 帧，对照 CPU 最大误�?2.98e-8 |
| LLM 工具闭环 demo | �?mock 端到端；真实 DeepSeek 路径编码就绪 | `nx_demo`：场�?�?provider �?`apply` 工具 �?事务 �?before/after 渲染 �?diff �?undo；默�?mock：revision 0�?�?2.5% 像素变化（阈�?8），undo 精确恢复 |
| Studio v0 | �?mock 原型（未接真实引擎） | `apps/studio`：四�?+ Node mock API + 56 �?smoke 断言全过 |
| 边界/健壮性测�?| �?84 个新增；发现的问题进 backlog | 三个 `tests/edge_cases.rs`；`docs/nx/KNOWN_ISSUES.md` |
| 真实本地 LLM 推理运行时（tokenizer/GGUF/KV/sampler 等） | �?**未开始（P0 只做了计�?回读 spike�?* | 下一�?P1 |
| Bevy wasm 实际构建 + 浏览器验�?| �?未做；仅验证了核�?crate �?wasm32 check | 下一�?P1（`bevy/webgpu`、体�?启动实测�?|
| 模型目录/路由/Gateway/成本账本 | �?未开�?| 下一�?P1 |

测试统计（本�?rustc 1.97.1）：`nx_scene` 32、`nx_commands` 49、`nx_llm_api` 31、`nx_llm_provider_openai` 10、`nx_image_diff` 4、`nx_demo` 21 = **147 tests，全部通过**；Studio `smoke-test.mjs` 56/56；`nx_llm_api`/`nx_scene`/`nx_commands` �?`wasm32-unknown-unknown` check 通过�?
## 2. 已实现的 P0 路径

```text
examples/nx/minimal_scene.json
  �?validate (nx_scene / `nx validate`)
  �?provider (MockProvider 离线；或 DeepSeek OpenAI 兼容 API)
      �?nx_llm_api::collect_chat (ToolCallDelta 聚合；reasoning 与文本分�?
  �?CommandBatch::parse �?SceneStore::apply (CAS + 校验 + 原子回滚 + revision+1)
  �?out/demo/scene_after.json
  �?nx_bevy_render (子进�? �?before.png / after.png
  �?nx_image_diff �?diff.png + 指标
  �?SceneStore::undo() �?精确恢复原场�?(revision 0)
```

- 错误反馈重试闭环（≤3 次）已实现并有测试：`C_REVISION`、`C_PARSE`、校验失败、缺工具调用、`dry_run`�?- Provider 错误不自动重试（避免静默重复计费请求）�?- Studio：mock API 覆盖 `/api/state`、`/api/prompt`（不直接改状态）、`/api/apply`、`/api/undo`，强制审核后应用；READM 中写明与真实引擎的契约与 10 项缺口�?
## 3. 已修复的问题（由边界测试发现�?
1. `CommandError::from_scene_errors` 不再把缺�?path/hint 输出为空字符串�?2. `SceneStore::from_json_str` 把场景语法错误映射为 `C_PARSE`（E000），而不�?`C_VALIDATION`�?3. `Pricing::default().currency` �?`{}` 反序列化统一�?`"USD"`�?4. `collect_chat`：`ToolCallDone` 之后的同 index delta/Done 被忽略（已完成调用不可变）�?5. `assistant_message_from` 文档澄清：reasoning 故意不回传历史（DeepSeek 等不接受回传 `reasoning_content`）�?
## 4. 已知问题（open，详�?`docs/nx/KNOWN_ISSUES.md`�?
高优先级�?1. `set` dot-path 不能写入被序列化省略的默�?Option 字段 �?应改�?schema 感知（或使用 typed op；demo prompt 已要求用 typed op）�?2. 校验失败没有 `op_index`（批内定位弱）�?3. `restore`/`undo`/`redo` 可能�?revision 回退/复用 �?CAS 语义需 `generation` �?restore 递增 revision�?4. revision `u64::MAX` 饱和�?CAS 失效�?5. `nx_llm_api` 配置类型�?`deny_unknown_fields`；JSON 数组位置式填�?struct；重�?map key last-wins；`SceneStore::new` 不校验且 `apply` 静默�?version�?
## 5. 下一步（P1 建议顺序�?
1. **P1-1 真实闭环**：用户提�?`DEEPSEEK_API_KEY` 后跑通真�?`deepseek-chat` 工具调用；加 Gateway（密钥保�?+ 浏览器调用）与模型目�?角色/路由/预算账本（`nx_llm_catalog`/router/gateway）�?2. **P1-2 Studio 接真引擎**：把 Studio �?4 �?API 端点换成本地引擎服务（复�?`nx_scene`/`nx_commands`/`nx_llm_provider_*` 与真实渲�?diff）；prompt 走真�?provider�?3. **P1-3 �?backlog 高优�?*：schema 感知 `set` + 生成 `spec/schema`/GBNF；校�?op 归因；revision/generation；未知字段策略�?4. **P1-4 本地 LLM 运行�?*：GGUF + tokenizer/chat template + sampler + KV cache + Q4_0/Q8_0 WGSL 内核（先�?Qwen2.5-0.5B 跑在 Bevy RenderDevice 上），与 llama.cpp 对齐测试；模型下�?许可�?缓存；wasm WebGPU 构建 + 浏览器验证（`bevy/webgpu`，实测体�?首帧）�?5. **P1-5 工程**：修 CI（首次在 GitHub 跑一遍）、Bevy wasm 构建任务、性能基准（tok/s、TTFT、帧影响）、record/replay �?agent eval 基线�?
## 6. 提交记录（engine/，`nx/main`�?
- `bd44f29` P0: LLM-native engine foundation (scene/commands, LLM API + DeepSeek adapter, Bevy headless render + shared-device compute spikes)
- `ba7e694` P0: LLM tool-loop demo (mock/DeepSeek -> apply -> render -> image diff -> undo) + CI
- `be179da` P0: +84 edge-case tests; fix C_PARSE mapping, None hints, Pricing default, ToolCallDone immutability; document known issues
- 本报告与 Studio 原型提交见随�?commit�?
## 7. Team 执行记录

- `task-1`（agent-demo）：`nx_demo` LLM 工具闭环 demo �?completed；Lead 复核运行 + 21 tests�?- `task-2`（studio-web）：`apps/studio` 四区 mock 原型 �?completed；Lead 复核 smoke 56/56�?- `task-3`（core-tests）：84 个边界测�?�?completed；Lead 复核全绿并修�?4 个问题、整�?KNOWN_ISSUES�?- 共享任务�?3/3 completed；写范围互不重叠；集成由 Lead 审核后提交�?