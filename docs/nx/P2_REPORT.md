# P2 Report — 可操作 Studio v2 + 设计完善 + 本地 LLM 接口占位

- 日期：2026-12-17
- 用户要求："下一步；本地先不用测试，接口留好了就行；需要全部的功能、我能操作看效果的功能；设计不完善请完善。"
- 结论：**P2-0 可操作闭环完成**。Studio 现有真实后端 + 可操作前端（直接场景编辑、历史/检查点、模型面板、usage）、本地 LLM 仅接口占位、设计文档补齐（`DESIGN_V4.md` + RFC-0004/0005）、一键启动脚本可用。
- 当前可实现范围：见 `USER_GUIDE.md`；完整能力/差距见 `DESIGN_V4.md` §1、§3。
- 提交：见 §10。

## 1. 成果总览

| 项 | 结果 | 证据 |
|---|---|---|
| Studio v2 真实后端（task-8，`studio-backend`） | ✅ | `crates/nx_studio_server`：v2 端点 + 94 lib tests、smoke 171/171（Lead 复跑）、E2E 58/58（Lead 复跑）、live 38/38（teammate 用 DSH key 跑） |
| Studio v2 前端 + Node mock（task-9，`studio-web`） | ✅ | `apps/studio`：Scene 操作面板/历史/模型/usage；`node smoke-test.mjs` 141/141（Lead 复跑）；真实后端直接编辑走查 23/23、mock Chrome 93/93（teammate） |
| 设计完善（task-10，`designer`） | ✅ | 根目录 `DESIGN_V4.md`（733 行）+ `engine/docs/rfcs/0004-studio-operable-api.md`（460 行）+ `0005-local-llm-interface.md`（329 行） |
| 本地 LLM 接口占位 + 一键启动（task-11，Lead） | ✅ | `crates/nx_llm_local`（`cargo check` 通过；**不做本地推理测试**）、`start-studio.ps1/.cmd`（mock 与 DSH key 两条启动路径实测） |
| 全部 Rust 测试 | ✅ **350 passed / 1 ignored** | 本轮复跑：nx_scene 32、nx_commands 51、nx_llm_api 31、provider 10、nx_image_diff 4、nx_gguf 107（+1 ignored real_smoke）、nx_demo 21、nx_studio_server 94；nx_llm_local 仅 `cargo check`（0 tests，by design） |

## 2. Studio v2 后端（`nx_studio_server`，端口默认 4180）

新增/扩展（P1 四端点保持兼容）：

- `GET /api/scene` → `{revision, generation, scene:<完整场景 JSON>, history:{can_undo,can_redo,undo_depth}, checkpoints[], undo_limit, checkpoint_limit}`。
- `POST /api/apply`：`{ops,...}` / `{batch}` 都接受可选 `expected_generation`（真实 `SceneStore::apply`，双 CAS：revision + 单调 generation；`C_GENERATION`→409 且带 `current_revision/current_generation`）。**分辨率修改修复**：窗口尺寸变化时 before 用“当前场景 + 新尺寸”重渲染，before/after/diff 同尺寸；只改分辨率时 `changed_pixels=0, settings_changed=true`。仍保持“提交前失败 → 状态/日志/undo/产物不变”。
- `POST /api/redo`（响应同 undo；空栈 409 `C_NO_REDO`）。
- `POST /api/checkpoint {label?}` → **201**，内存快照（不改 rev/gen/undo），容量 64 FIFO，id `cp-N`；`POST /api/restore {id}` 用 `SceneStore::restore`（revision=当前+1、generation+1、可 undo）并刷新渲染/diff；未知 id 404 `E_CHECKPOINT_NOT_FOUND`。
- `GET /api/models`：mock（ready）、`deepseek/deepseek-flash`、`deepseek/deepseek-v4-pro`（按启动时 env key 为 ready / not_configured+reason）、`local/qwen2.5-0.5b-instruct`、`local/deepseek-r1-distill-qwen-1.5b`（provider `local-wgpu`，`interface_only`，不可切换）。`?probe=1` 才联网调用 provider `/models`（6s 超时）。
- `POST /api/model {id}`：仅 ready 可切；不改 scene/revision/generation/undo/checkpoint；写 `model.switch` 审计日志。未知 404 `E_MODEL_NOT_FOUND`；非 ready 409 `E_MODEL_NOT_READY`。
- `GET /api/usage`：`{requests, attempts, prompt_tokens, completion_tokens, reasoning_tokens, cached_tokens}` 会话累计；`/api/state.usage` 同步摘要；mock 请求计数、token 为 0。
- `/api/state` 新增 `generation/can_redo/checkpoints/checkpoint_limit/usage/model.id/server.api_version=2`；`/api/prompt` 生成的批固定 4 字段（`expected_revision + expected_generation + dry_run + ops`），待审核期间不改场景/revision/generation/undo/log，只累计 usage。

**验证**

- `cargo test -q -p nx_studio_server --lib` → **94 passed**（Lead 复跑）。
- 真实 mock server + `scripts/smoke.ps1` → **171/171**（Lead 在 4183 复跑；服务器用 `start-studio.ps1 -NoKey` 启动）。
- v2 前端 × 真实后端 headless Chrome `scripts/browser-e2e.mjs` → **58/58**（Lead 在 4184 复跑；截图 `out/studio/verify/e2e-*.png`）。
- 真实 DeepSeek `scripts/live.ps1` → **38/38**（teammate 执行，使用 DSH key；Lead 未重复付费调用）：
  - `deepseek-flash`：attempts=1，provider_ms≈1126；ops `[set_light, set_material, rename]`；apply rev 0→1/gen 0→1，image_diff **74054/230400 (32.141%)**、MAE 7.6398；
  - 切 `deepseek/deepseek-v4-pro`：attempts=1，provider_ms≈3748；apply rev 1→2；image_diff **75154/230400 (32.619%)**、MAE 11.6293；
  - restore cp-1：rev 2→3（当前+1，不是回到快照 rev）、gen 4→5，场景内容与快照全等，undo/redo 正常；
  - 切 mock 再切回 flash；usage 累计 `requests=3, attempts=3, prompt_tokens=5812, completion_tokens=647, reasoning_tokens=327, cached_tokens=0`。
- 隔离验证：stale prompt 批在 undo 后重放 → `409 C_GENERATION`；“切 local/*” → 409 `E_MODEL_NOT_READY`；改分辨率 640×360→1280×360 返回 200 且 before/after/diff 均 1280×360（before 按新尺寸重渲染，changed_pixels=0）。
- **Lead 用 DSH key 复核 v2 模型层**：`start-studio.ps1`（自动加载 DSH key）→ `/api/models` current=`deepseek/deepseek-flash` ready，flash/v4-pro ready，local/* interface_only；`POST /api/model` 切 v4-pro 成功、切回 flash 成功；切 local → 409 `E_MODEL_NOT_READY`；usage 仍为 0（本次未发 prompt）。 

## 3. Studio v2 前端 + Node mock（`apps/studio`）

- 仍是四区（Viewport / 提示 / 变更审核 / 状态）+ 受约束 Scene 操作面板，不是大编辑器；截图见 `docs/nx/screenshots/`。
- **直接场景操作**（全部组装标准 ops 经 `POST /api/apply`，携带 `expected_revision + expected_generation`）：
  - 实体列表（搜索 / 类型 / 标签）；编辑名称、transform 平移/旋转/缩放、light 颜色/强度、mesh primitive/material、camera fov/near/far/active；添加 6 种（立方体/球/平面/方向光/点光/相机）；复制 / 删除。
  - 材质 tab：编辑已有材质（base_color/metallic/roughness/emissive）；新建材质（`set` 整个 `materials` 映射）。
  - 设置 tab：width/height（1..8192）、active_camera；应用后真实重渲染。
  - 表单有“应用更改/应用设置/重置”；`409` 冲突提示并刷新、丢弃过期草稿；非冲突失败保留草稿。
- **历史**：undo / redo；创建检查点（label，最多 80 字）、列表、恢复；待审核期间锁定直接编辑/恢复并提示先处理审核。
- **提示与模型**：模型下拉来自 `/api/models`（显示 status/reason，非 ready 禁用），`POST /api/model` 切换；当前模型徽标；保持“prompt → pending apply → 人审核 → apply”门控。
- **状态/用量**：revision/generation、待审核、撤销/重做、applies/undos/redos/restores、apply_ms/plan_ms、6 个 usage 计数、API/文件/校验/引擎在线状态；不再硬编码 MOCK/“未接入”等假文案。
- **Node mock** `apps/studio/server.mjs` 同步实现 v2 契约（内存场景/快照/redo/checkpoint/restore/models/model/usage）；`node smoke-test.mjs` **141/141**（Lead 复跑）。mock 无渲染器：不改演示图、`image_diff=null`，仅 mock ready；真实效果请用 Rust `nx-studio-server`。
- teammate 的验证：mock Chrome 走查 93/93（1440×900 + 390×844）；真实后端直接编辑走查 23/23（transform 重渲染、spawn、材质、新建 glass、800×450 分辨率、active_camera、复制/删除、409 刷新）。

## 4. 设计文档（`designer`）

- `DESIGN_V4.md`（工作区根）：状态口径（implemented / interface / planned）、当前真实基线、与旧设计 15 条偏差纠正、完整引擎能力地图（13 子系统：数据/命令/执行/观察/入口/回退六件套 + L0–L4 级别 + P2/P3 阶段）、本地 LLM 接口设计、模型目录/角色/路由/Gateway/成本/安全、Studio v2 规格、测试/评测/性能/CI、风险/里程碑/待决策。
- `engine/docs/rfcs/0004-studio-operable-api.md`：Studio v2 API 冻结契约（端点、请求/响应示例、错误码→HTTP、状态影响、CAS、checkpoint/restore、models/probe、客户端义务、安全限制、验收清单）。
- `engine/docs/rfcs/0005-local-llm-interface.md`：本地 LLM 接口现状（`nx_gguf` / `nx_llm_compute` / `nx_llm_local`）、冻结项、tokenizer/chat/KV/sampler/量化 kernel/调度路线、共享 RenderDevice 关系、G0–G6 测试门禁与“本轮不测试”声明。
- 重要纠正：P1 范围重基线；DeepSeek 模型 ID 更新为 `deepseek-flash`/`deepseek-v4-pro`；Studio = “可操作薄控制台”；local-first 当前不可用（有 key→DeepSeek，否则 mock）；ProviderAdapter 以实际为准；Gateway 尚无；双 CAS；分辨率新语义；渲染只有 3 primitive 等。
- 关键提醒：`DESIGN_V4.md` 在 workspace 根目录（不在 engine git 仓库）；RFC-0004/0005 在 git 内。

## 5. 本地 LLM 接口（仅接口，不测试）与一键启动

- 新增 `crates/nx_llm_local`（零 unsafe；依赖 `nx_llm_api`、`nx_gguf`）：
  - `LocalProvider` 实现 `ProviderAdapter`（`id="local-wgpu"`）：`list_models()` 返回 `local/qwen2.5-0.5b-instruct`、`local/deepseek-r1-distill-qwen-1.5b`（`raw.status=interface_only`）；`probe` 返回计划能力；`chat_stream` 立即返回 `UnsupportedCapability`（`raw.reason=interface_only`，不静默回退云端、不伪造响应）。
  - `inspect_model_file` 用 `nx_gguf` 读 GGUF 元数据（仅元数据）；`LocalRuntimeStatus::InterfaceOnly`。
  - 按用户要求**不做本地推理测试**：`cargo check -p nx_llm_local` 通过（0 tests）；未下载权重、未跑生成、未标 ready。
  - 设计路线见 RFC-0005/README：tokenizer/chat template → 权重加载（先 Q8_0，Q4_K 后补）→ WGSL kernels（共享 RenderDevice）→ KV/sampler/循环 → 替换 `LocalProvider::chat_stream` 内部。
- Studio 模型目录已包含 local/* 占位（`interface_only`，`POST /api/model` 返回 409）；Lead 已实测。 
- `engine/start-studio.ps1`（+ `start-studio.cmd`）：`cd engine; .\start-studio.ps1` → 增量构建、读取本机 DSH 凭据的 `DEEPSEEK_API_KEY` 只进服务进程 env（不打印/不落盘；`-NoKey` 强制 mock）、后台启动 127.0.0.1:4180、等待端口、打开浏览器；`-Stop` 停止；`-Port/-NoBuild/-NoBrowser/-Foreground` 可用。Lead 实测：mock 模式（provider=mock）与 key 模式（provider=deepseek, model=deepseek-flash）启动/停止成功。

## 6. 当前验证边界（诚实说明）

- Lead 本轮独立复跑：Rust 全套 350 passed / 1 ignored；`nx_studio_server` 94；Node mock smoke 141；真实服务器 smoke 171；真实服务器 × 前端 Chrome E2E 58；`start-studio.ps1` mock 与 DSH key 两条路径；v2 模型列表/切换/local 拒绝。
- **未由 Lead 重跑**：真实 DeepSeek live 38 条（teammate 执行并留下 `out/studio/verify/live-*` 证据；Lead 做了 key 模式模型列表/切换但不发付费 prompt）；mock Chrome 93、真实直接编辑 23（teammate 执行）。
- **仍未做**：Bevy wasm 构建/浏览器实测；CI 在 GitHub 上实际运行；本地 LLM 推理（按用户要求仅接口）；Gateway/多用户；持久化；运行时循环与资产/动画/物理/音频/UI/网络/脚本。

## 7. 已知限制

- 状态全内存：重启回到 `--scene` 初始场景，revision/generation/undo/redo/检查点/usage 清零；无 save/load、检查点删除/重命名。
- 127.0.0.1、无鉴权/无 CORS/无多用户；不能暴露公网（Gateway 属 P3）。
- prompt 非流式；apply/undo/redo/restore 持锁渲染约 2.7–3.8s（改分辨率 apply 约 5.4s，2 次渲染）；前端操作会等待。
- 模型 readiness 取自启动时 env（运行中加 key 需重启）；`--model` 自定义模型名未预检；`?probe=1` 才联网。
- Node mock 无渲染器、只有 mock ready；mock 批仅针对 minimal_scene；真实后端可任意合法场景。
- 渲染能力仍最小：cube/sphere/plane + 标准材质 + 方向光/点光 + 透视相机；无贴图/IBL/后处理/2D/粒子/地形；播放按钮只是 before/after 静态图切换演示，不是运行时循环。
- `browser-e2e.mjs` 依赖 v2 当前选择器/文案，前端再演进需同步；旧 `KNOWN_ISSUES` 部分项仍 open（重复 map key、JSON 序列式 struct、per-error 归因、显式 add_material op 等）。
- `nx_llm_local::capabilities()` 是计划契约；Studio 对 interface_only 一律显示 false（RFC-0005 已说明，以 Studio 目录为准）。
- 提交后仅产物 swap 失败会返回 500 但状态已前进（README 说明）；`set generation` 不可用（generation 非场景字段）。

## 8. 下一步（P2-1 起，见 DESIGN_V4 §8）

1. **P2-1 可操作核心**：运行时循环（Play/Pause/Step）+ 相机/输入；场景 save/load 与检查点持久化；诊断最小集；渲染补强（贴图/更多材质/shadow 质量等）。
2. **P2-2 内容与表现**：glTF/贴图/音频/字体资产管线；动画（属性 clip）；音频；运行时 UI；2D/VFX。
3. **P2-3 行为**：脚本 VM、物理、导航/传统 AI、native 构建、回放；模型目录/角色路由/Gateway/成本账本；CI 真跑 + wasm 构建实测。
4. **本地 LLM**（可选重启）：按 RFC-0005 先做 Q8_0 Qwen2.5-0.5B on shared RenderDevice，再 Q4_K 等。

## 9. 交付文件索引

- 使用指南：[`USER_GUIDE.md`](USER_GUIDE.md)（本次操作步骤/功能/限制/排障）
- 设计：[`../design/DESIGN_V4.md`](../design/DESIGN_V4.md)（仓库内副本；workspace 根也有同一份），[`../rfcs/0004-studio-operable-api.md`](../rfcs/0004-studio-operable-api.md)，[`../rfcs/0005-local-llm-interface.md`](../rfcs/0005-local-llm-interface.md)
- 后端：[`../crates/nx_studio_server/README.md`](../crates/nx_studio_server/README.md)
- 前端：[`../apps/studio/README.md`](../apps/studio/README.md)
- 本地接口：[`../crates/nx_llm_local/README.md`](../crates/nx_llm_local/README.md)
- 启动脚本：`../start-studio.ps1`、`../start-studio.cmd`
- 截图：`screenshots/studio-v2-deepseek.png`（DSH key → DeepSeek 模式）、`screenshots/studio-v2-review.png`（待审核 + 四区）

## 10. 提交

- `11002a8` P2: Studio v2 real backend — /api/scene, direct-edit ops with expected_generation, redo, checkpoint/restore, models/model, usage; resolution-change diff (94 tests, smoke 171, E2E 58, live 38)
- `93778b7` P2: Studio v2 operable UI + Node mock — Scene panel direct edits, history/checkpoints, model picker, usage, dynamic copy (mock smoke 141)
- `3cc0677` P2: DESIGN_V4 companion RFCs (Studio v2 API, local LLM interface), user guide + P2 report, screenshots; CI covers nx_llm_local
- `02f3012` P2: nx_llm_local interface stub (interface-only, untested by design) + one-command Studio launcher with DSH key loader
- `DESIGN_V4.md` exists at the workspace root and as a committed copy at `engine/docs/design/DESIGN_V4.md`; the two RFCs and this report are committed.
