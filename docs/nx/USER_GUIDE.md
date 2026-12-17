# NX Studio v2 使用指南 —— 你能操作、能看效果的部分

> 一句话：在 `engine` 目录运行 `.\start-studio.ps1`，浏览器打开 `http://127.0.0.1:4180/`，即可**直接改场景**或**用自然语言让 DeepSeek 改场景**，看到 before/after/diff、撤销/重做/检查点、模型与用量。

![Studio v2（DSH key → DeepSeek 模式）](screenshots/studio-v2-deepseek.png)

![Studio v2（提示 → 待审核）](screenshots/studio-v2-review.png)

## 1. 启动

```powershell
cd D:\BaiduSyncdisk\wmj_work\XJ\Wgpu\engine
.\start-studio.ps1
```

或双击 `engine\start-studio.cmd`。脚本会：

1. 增量构建 `nx-studio-server`（debug）；
2. 若环境没有 `DEEPSEEK_API_KEY`，从本机 DSH 凭据（`%DSH_HOME%\.credentials.yaml` 或 `%USERPROFILE%\.dsh\.credentials.yaml` 的 `refs.DEEPSEEK_API_KEY`）读入，**只放进服务进程环境变量**，不打印、不写文件（你已授权使用这个 key）；
3. 后台启动 `nx-studio-server` 于 `127.0.0.1:4180`，等待端口就绪后打开浏览器；
4. 终端打印 URL / PID；停止用 `.\start-studio.ps1 -Stop`。

常用参数：

| 参数 | 作用 |
|---|---|
| `-NoKey` | 不读 DSH key，强制离线 mock（固定暖光 planning，不调用 LLM） |
| `-Port 4181` | 换端口（默认 4180；4173 可能被别的服务占用） |
| `-NoBuild` | 跳过 cargo build，直接用已有 exe |
| `-NoBrowser` | 不自动开浏览器 |
| `-Foreground` | 在当前终端前台运行（Ctrl+C 停） |
| `-Stop` | 停止由本脚本启动的服务器 |

> 安全：服务固定绑定 `127.0.0.1`，无鉴权/无 CORS，**不要暴露到公网**。屏幕共享/录屏时注意 `模型下拉` 不会显示 key（key 只在服务端环境变量里）。

首次启动、每次 apply/undo/redo/restore 需要重新渲染（约 2.7–3.8 秒；改分辨率约 5.4 秒），期间页面会显示“应用中…”并稍后刷新图像。若端口已被占用，脚本会提示并直接打开已有 URL。

## 2. 界面：四区

### 01 Viewport 视口 / 场景

- 左上图像：**Before / After / Diff** 三个切换按钮；`播放` 只是 before/after 静态图对比演示（不是实时 3D 运行），`重置` 回到 Before。
- 右侧 **SCENE 场景操作**（三个标签页，都是真正修改引擎场景）：
  - **实体**：搜索框（name / id / 标签）、类型筛选、实体列表（点选可编辑）；属性编辑：名称、transform 平移/旋转/缩放、light 颜色/强度、mesh primitive/material、camera fov/near/far/active_camera；底部 **应用更改**（提交这组编辑）/ **重置**。顶部按钮：`+ 立方体 / + 球 / + 平面 / + 方向光 / + 点光 / + 相机`；实体下方有 **复制**、**删除**。
  - **材质**：选择已有材质，编辑 `base_color / metallic / roughness / emissive`，**应用更改**；可**新建材质**（输入名称/参数；通过替换整个 `materials` 映射创建）。
  - **设置**：`width` / `height`（1..8192）、`active_camera`，**应用设置**。改分辨率时真实后端会用新尺寸重渲染 before/after（diff 同尺寸，不再报错）。
- 直接编辑**立即生效**（没有单独的审核步骤）；每次“应用更改”都会产生一条 revision，可撤销。
- 只要有**待审核的 LLM 变更**，直接编辑会被锁住：先在 03 接受/拒绝。
- 修改只在你点“应用更改/应用设置”时提交；409 冲突会提示并刷新场景（丢失过期草稿），其它错误保留草稿。

### 02 提示 / 控制台 Prompt & Console

- 右上 **模型下拉**：来自 `/api/models`，只允许选 `ready` 的模型：
  - 配了 DSH key：默认 `DeepSeek Flash`（`deepseek/deepseek-flash`），也可切 `DeepSeek V4 Pro`（`deepseek/deepseek-v4-pro`）；
  - 没 key 或 `-NoKey`：`Offline Mock Planner`（离线确定性示例，仅适用于 minimal_scene）；
  - `local/*`：显示 `interface_only`（本地运行时仅接口占位、未实现、未测试），**不可选**（后端也会 409 拒绝）。
- 输入提示（Enter 发送 / Shift+Enter 换行；`示例提示` 可填入 warm-light 示例）→ 模型规划 → 工具调用 `apply` 出现在控制台与 03 审核区；**这一步不改场景**。
- 有 pending 时不能发下一条；先接受或拒绝。transport/provider 错误不自动重试；结构化错误回喂最多 3 次。
- 状态提示区：pending 的批包含 `expected_revision` 与 `expected_generation`（双 CAS 守卫）。

### 03 变更审核 Review & History

- **待审核**：显示模型计划、`apply` 批的 ops、受影响 entities/materials/settings、before/after/diff 小图与像素变化摘要；按钮 **接受并应用** / **拒绝**。
- **撤销上一变更 / 重做**：对应 `POST /api/undo` / `POST /api/redo`；撤销会重渲染并更新图像。
- **HISTORY / 历史与检查点**：输入标签（最多 80 字，可不填）→ **创建检查点**（保存当前场景快照，不改 revision/undo）；列表里每个检查点有 **恢复**。
  - **恢复语义**：采纳快照内容，但 `revision = 当前 + 1`、`generation + 1`、会进入 undo 栈（不是回到旧 revision）；恢复后可以再撤销/重做。
  - 有待审核变更时不能恢复（先处理审核）。
- 冲突（409）：说明有人/别的操作改了场景或历史；界面提示并刷新，请重新修改。

### 04 状态 Status

- `REVISION / GENERATION`、待审核数、撤销栈/重做栈深度；
- 服务状态：API 在线、渲染 files、校验 `nx_scene` 校验、服务端 engine·Rust（mock 模式会是 mock 规划器）；
- 指标：APPLIES / UNDOS / REDOS / RESTORES、APPLY MS、PLAN MS；
- USAGE：requests、attempts、prompt_tokens、completion_tokens、reasoning_tokens、cached_tokens（会话累计，重启清零）；
- 顶部 `刷新` 重新拉取 state/scene/models/usage/files。

## 3. 三个典型玩法

### A. 用自然语言让 LLM 改场景（真实 DeepSeek）

1. `.\start-studio.ps1`（终端应显示 provider = DeepSeek，key 从 DSH 凭据读取，不显示 key；页面右上角 LIVE + `deepseek/deepseek-flash`）。
2. 在 02 输入：`把主光调暖一点，地面也跟着偏暖，红方块改名为 Ember Cube。`（或点示例提示）；Enter 发送。
3. 等几秒：02 出现 `apply(...)` 工具调用，03 出现 **待审核**（ops、affected entities/materials、diff 小图）。
4. 点 **接受并应用** → 约 3 秒后：Before/After/Diff 更新、rev +1，Scene 面板同步；不满意点 **撤销上一变更**。
5. 也可先 **创建检查点**，改坏了点检查点的 **恢复**（会生成新 revision、可再撤销）。

> 真实 DeepSeek 调用会消耗你的 API 额度；离线体验请用 `.\start-studio.ps1 -NoKey` 或模型下拉选 mock。

### B. 纯手动改场景（不调用 LLM）

1. 01 右侧 Scene → **实体** → 点 `Hero Cube` → 改平移/缩放/颜色参数（或点 `+ 立方体` 等添加）→ **应用更改**。
2. 视口会重渲染：先看 After，再点 Diff 看变化；不满意在 03 点 **撤销上一变更**。
3. Scene → **材质** 改 metallic/roughness/emissive；**设置** 改 1280/720 再应用（约 5 秒）看更高分辨率效果。

### C. 切换模型 / 对比

- 02 右上模型下拉：有 key 时可在 `DeepSeek Flash`、`DeepSeek V4 Pro` 间切（`POST /api/model`，不改场景/历史）。
- 切到 `Offline Mock Planner` 后，prompt 会返回固定的暖光示例批（仅 minimal_scene 场景有意义）；适合离线验证 UI。
- 切模型不会自动清空场景；想从头来：`.\start-studio.ps1 -Stop` 再启动（初始场景来自 `examples/nx/minimal_scene.json`；当前没有页面内 save/load）。

## 4. 现在能做到 / 还不能做到

**能（已实测）**：场景 JSON 实体/材质/灯光/相机/分辨率直接编辑；Before/After/Diff PNG 渲染与像素差异；prompt → 审核 → apply 闭环（真实 DeepSeek / 离线 mock / DeepSeek V4 Pro）；undo/redo；检查点创建/恢复；模型列表与切换（local 仅占位不可选）；usage 统计；409 冲突处理；完整四区响应式页面（桌面 + 移动窄屏）。

**不能（下一步 P2-1 起，见 `DESIGN_V4.md`）**：

- 没有实时 3D / 游戏运行循环：`播放` 只是 before/after 静态图对比；没有 PIE、暂停/单步、输入、物理、脚本、动画、音频、运行时 UI、网络。
- 没有资产管线（glTF/贴图/字体/音频）、没有 2D/VFX/粒子/地形/后处理/IBL；渲染仅 cube/sphere/plane + 标准材质 + 方向/点光 + 透视相机。
- 没有持久化/多场景/多用户/鉴权/公网 Gateway；重启会回到初始场景，检查点/usage/历史全部清零。
- 没有流式输出（prompt 等整段返回）；没有本地 LLM 推理（`nx_llm_local` 仅接口占位，`local/*` 不可选；按你的要求本轮不测试本地）；没有 wasm 实测；CI 尚未在 GitHub 真跑。
- 模型 readiness 在服务启动时确定：先启动再设置 key 不会生效，需 `-Stop` 后重新 `.\start-studio.ps1`。新增 key 不会在页面输入（避免浏览器侧存密钥）。

## 5. 故障排查

- **端口 4180 被占用**：`.\start-studio.ps1 -Port 4181`；如果只是已有 Studio 监听，脚本会直接打开已有 URL。`-Stop` 只停本脚本 pidfile 记录的进程。
- **页面显示 mock / 模型下拉全是 not_configured**：确认你是在 `engine` 目录用 `.\start-studio.ps1` 启动（不加 `-NoKey`），终端应显示 provider DeepSeek；或手动设 `$env:DEEPSEEK_API_KEY` 后重新启动。请勿把 key 写进项目文件/提交。
- **改了没生效**：Scene 面板要点“应用更改/应用设置”；检查 409 冲突提示；顶部 `刷新` 或刷新页面重读。
- **渲染很慢/失败**：需要可用 wgpu 适配器（本机 RTX 3080 Ti / Vulkan 实测）；失败时状态不变并在界面/服务端 stderr 给错误；当前不支持改分辨率以外的高负载设置。
- **想彻底重置**：`.\start-studio.ps1 -Stop` 后重新启动；如需重置到干净输出，可删 `engine/out/studio/` 下生成的 before/after/diff 与日志（不影响 git）。
- **Node 离线 mock**（无需 Rust/GPU）：`cd engine\apps\studio; $env:PORT='4174'; node server.mjs; node smoke-test.mjs`。注意 Node mock **没有渲染器**（图像是演示静态图，`image_diff=null`，只有 mock 模型 ready）；真效果请用 `nx-studio-server`。

## 6. 相关文档

- 本阶段报告：`P2_REPORT.md`
- 设计基线：`../design/DESIGN_V4.md`（仓库内副本；工作区根也有同一份）
- 契约：`../rfcs/0004-studio-operable-api.md`、`../rfcs/0005-local-llm-interface.md`
- 后端：`../crates/nx_studio_server/README.md`；前端：`../apps/studio/README.md`；本地接口：`../crates/nx_llm_local/README.md`
