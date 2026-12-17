# P2-1 Report (first increment) — 持久化/诊断 + 公开 Demo 画廊 + GitHub 发布

- 日期：2026-12-17
- 用户指令："好的开始继续吧 然后帮我推送到github 然后你要帮我做几个demo也要放上去"
- 本次完成：**Studio 项目状态持久化与诊断**（P2-1 起步）、**公开 demo 画廊与 5 组 demo**、**GitHub 仓库 + GitHub Pages + README/设计/history 入库**。
- 仓库：<https://github.com/WmjXiaoJun/nx-engine>（public，默认分支 `main`；`upstream` 仍指向 `bevyengine/bevy`）
- 在线 Demo 画廊：<https://wmjxiaojun.github.io/nx-engine/>（由 `gh-pages` 分支托管 `demos/`）
- 操作指南：[USER_GUIDE.md](USER_GUIDE.md) · Demo 数据/复现：[../demos/README.md](../demos/README.md)
- 说明：本次只完成 P2-1 的**持久化/诊断**起步；运行时循环、渲染补强等仍按 DESIGN_V4 的 P2-1 后续推进。

## 1. Studio 状态持久化 + 诊断（`nx_studio_server`）

CLI 新增：`--state-file <path>`（默认 engine 根 `out/studio/project_state.json`）、`--fresh`（忽略并覆盖旧状态，从 `--scene` 开始）、`--no-persist`（不读不写，纯内存）。默认：state 文件存在且有效时启动恢复。

- **持久化内容**（state v1）：当前完整 `scene`（含 revision）、`checkpoints`（id/label/revision/generation/场景快照）、审计日志（最近 ≤200 条）、`usage` 计数、选中模型 `model_id`、`saved_at` / 版本信息。
- **恢复语义**：从持久化场景构造 `SceneStore`（revision 保留）；checkpoints 原 id/label/快照恢复，新 checkpoint 从最大 `cp-N` 后继续；日志/usage 恢复；模型仅当目录存在且 ready 才恢复，否则回退默认并记录 `persistence.model_fallback`。**不恢复**：undo/redo 栈、`generation`（从 0 重新开始）、待审核批、耗时/错误计数 → 恢复后 `can_undo=false`，旧 pending 批会 409 `C_GENERATION`（前端会显示恢复通知）。
- **自动保存**：成功 apply / undo / redo / restore / checkpoint / 模型切换后；prompt 记 usage 后（否则 usage 会跨重启丢失）与启动时也保存。原子写（同目录临时文件 + flush/sync + rename）。保存失败不会使已成功的请求失败：记录 `persistence.save_failed` 与 `last_save_error`，API 仍成功并继续内存状态。
- **损坏/不兼容状态**：不崩溃，记录 `persistence.load_failed`，回退到 `--scene`，启动时覆盖修复为有效 v1（无备份/迁移；需要保留请先拷贝；`--no-persist` 不删旧文件，只是不读不写）。
- **新端点**：
  - `GET /api/state` 增加 `persistence: {enabled, path, resumed_on_start, saved_at, note}`（精确 5 字段）与 `links`；UI 使用这些字段显示“自动保存：开/关”、保存时间、恢复横幅。
  - `GET /api/persistence`：上述 + `exists/state_version/save_count/last_save_error/last_load_error`。
  - `GET /api/diagnostics`：`server_version/api_version/pid/uptime_ms/build profile/OS/arch/scene info/state_file/resumed/model/history(含 redo_depth)/checkpoint_count/usage/timings/errors{total,last}` 等；不泄漏 key。
- 额外：`redo_depth` 正确跟踪；4xx/5xx 错误计数（仅内存）。README 更新了 CLI、端点、恢复/不恢复语义与限制。

**验证（Lead 复跑）**

- `cargo test -q -p nx_studio_server --lib` → **111 passed**（原 94 + 17 个新测试：persistence 6、config 1、state 8、server 2）。
- `smoke.ps1`（隔离 state 文件 + 自启停 resume 端口）→ **228 / 228**，覆盖：持久化状态文件形状、自动保存、重启恢复（场景/revision/cp/usage/log/model）、generation 重置、恢复后新 cp 继续编号、恢复后 restore/undo/redo、损坏状态回退并修复、`--fresh`、`--no-persist` 字节不变、保存失败（state 路径是目录）不破坏成功请求、diagnostics 字段/秘密扫描。
- 浏览器 E2E（fresh、隔离 state）→ **58 / 58**。
- **Lead 亲自跑一遍 launcher 持久化闭环**：`-Fresh` 启动（rev0/gen0）→ `POST /api/apply` rename hero→`Persisted Hero` + translation [0.4,0.9,0.0]（rev1/gen1）→ `POST /api/checkpoint` `cp-1` → `-Stop` → 无 `-Fresh` 重启：`revision=1`、`generation=0`、`resumed_on_start=true`、hero=`Persisted Hero`、translation [0.4,0.9,0]、checkpoints=1、`can_undo=false` → `-Stop` → `-Fresh` 重启：`revision=0`、`generation=0`、`Hero Cube`、0 检查点。状态文件随后清理，默认目录保持干净。
- 模型回退实测（teammate）：带 key 切 v4-pro 保存 → 无 key 重启回退 mock 并记录 `persistence.model_fallback`；带 key 恢复 → v4-pro。证据 `out/studio/verify/live-persist-*`、`out/studio/verify/resume/`；默认状态文件未提交（`out/` ignored）。

## 2. Studio UI 配套（`apps/studio`）

- 状态区新增「自动保存」块：开/关、状态文件短路径（title 完整路径）、最近保存时间、note；本次从上次会话恢复时显示顶部可关闭横幅 + 状态区通知 + 控制台一行提示（撤销/重做栈与 generation 已重置）。
- 字段缺失/旧后端优雅降级（显示“不可用/旧后端”而不是报错）；`enabled:false`、`saved_at:null`、长路径折叠。
- 顶部/页脚新增外链：**在线 Demos ↗** (`https://wmjxiaojun.github.io/nx-engine/`) 与 **GitHub ↗**。
- Node mock 补 `state.persistence`（内存模拟、不落盘）与断言；`node smoke-test.mjs` **144/144**（Lead 复跑）；mock Chrome 走查 28/28（teammate，含恢复横幅/缺字段/禁用/移动端）。

## 3. 公开 Demo 画廊（`demos/` → GitHub Pages）

**在线站点：<https://wmjxiaojun.github.io/nx-engine/>**（从 `gh-pages` 分支提供；仓库中源文件在 `demos/`，以后更新 demo 后需重新复制到 `gh-pages`）。

站点：`demos/index.html` + `style.css` + `app.js`（零外部依赖/CDN/字体，深色、响应式、可键盘、before/after/diff 滑块、lightbox、复制命令、分镜 tab）。**所有图片均为引擎实际渲染**（`nx_bevy_render` 无头截图 + `nx_image_diff` 高亮）；不是 AI 生成或手绘占位。真实 DeepSeek 与 mock 明确标注。

| Demo | 参与方式 | 实测数据 |
|---|---|---|
| 01 Warm Edit（`live-warm/`） | 真实 DeepSeek `deepseek-flash`，attempts=1（Lead 运行） | 74,263 / 230,400 px（**32.23%**），MAE 7.87，max 108，bbox 640×160@y200；changed hero_cube,sun + ground；rev 0→1 |
| 02 Cool Makeover（`live-cool/`） | 真实 DeepSeek `deepseek-v4-pro`，attempts=1（Lead 运行） | 77,490 / 230,400 px（**33.63%**），MAE 7.75，max 130，bbox 640×164@y196；changed ground,hero_cube,sun；rev 0→1 |
| 03 Tidal Shift（`direct-edit/`） | 手写 7 ops 批，无 LLM（`batches/direct-edit-batch.json`） | 84,474 / 230,400 px（**36.66%**），MAE 18.36，max 242；新增 tide_orb/lantern/glacier，修改 hero_cube/steel_sphere/sun + 材质；rev 0→1 |
| 04 原创场景（`scenes/`） | 3 个离线原创 `960×540` 场景，无 LLM | amber-atelier（13 实体/8 材质）、neon-tidal（18/7）、daylight-study（11/7）；`nx validate` 通过 + 真实渲染 |
| 04D Daylight→Dusk（`daylight-to-dusk/`） | 手写 6 ops 批，无 LLM | 518,070 / 518,400 px（**99.94%**），MAE 116.83；settings + 灯光/材质/实体变化 |
| 05 History Story（`history/`） | Studio 真实后端 + mock planner 的 headless Chrome 分镜（pending→accepted→checkpoint→restored→final） | 非真实 DeepSeek 截图；rev 0→1→…→0、gen 0→10；applies 2 / undos 5 / redos 2 / restores 1；cp-1@rev0/gen4 |

- Demo 验收（Lead 复跑）：`node demos/verify/check.mjs` → **42/42 PASS**，0 console error/异常/失败请求；覆盖 1440×900 与 390×844 无横向溢出、20 张可见图片加载+alt、4 个对比器（split/after/diff、拖拽/键盘）、5 个历史 tab 方向键、lightbox/Esc/焦点返回、复制按钮、`file://` 直接双击、零外部脚本/样式/图片。
- Demo 文件约 10 MB（含 `demos/verify/` 17 张验收截图；页面加载资源约 4.5MB）；`live-warm/`、`live-cool/` 由 Lead 用 DSH key 真实运行（2 次付费请求，key 只在进程环境，不打印/不落盘/不提交）；页面/仓库扫描无 key。
- 可复现命令（详见 [demos/README.md](../demos/README.md)）：`nx_cli validate/apply` + `nx_render_scene` + `nx_image_diff`；live 用 `nx_llm_loop_demo`；History 用 `start-studio.ps1 -NoKey` + `browser-e2e.mjs`。
- 在 Studio 中玩 demo 场景：`.\start-studio.ps1 -Scene demos\scenes\neon-tidal.json`（`-Scene` 隐含 `-Fresh`）。

## 4. GitHub 发布（历史处理）

- 仓库：**public** `WmjXiaoJun/nx-engine`（默认分支 `main`；设置 homepage 为 Pages；附 repo description）。`gh-pages` 分支托管静态 demo 站点（已设为 Pages source；`gh-pages` 由当前 `demos/` 复制，含 `.nojekyll`）。
- **发布历史说明**：开发仓库是 Bevy 的 shallow clone（边界 commit `a0577b5` 的父对象不在本地），直接 `git push` 会被 GitHub 以 `remote: fatal: did not receive expected object …` 拒绝（多次重试、`--no-thin`、HTTP/1.1 均同一错误）。因此发布时：
  1. 以 Bevy v0.20.1 的树创建一个**无父快照 commit**（*Import Bevy v0.20.1 base snapshot…*）；
  2. 用 `git rebase --onto` 将 NX 的 14 个提交重放到该根上（内容树与开发分支完全一致）；
  3. 推送 `main`（成功）；更新了 P0/P2 报告里的提交哈希为本发布历史；
  4. README 加了 Publication note。Bevy 自身在快照之前的 git 历史不在仓库里；`upstream` remote 仍可用于获取。
- 已推送：完整代码 + `docs/design/`（DESIGN_V4 等设计文档入库）+ RFC/各阶段报告 + demos + README + `start-studio.*`。GitHub Pages 已构建并验证 HTTP 200（<https://wmjxiaojun.github.io/nx-engine/>）。

## 5. 全量验证汇总（本次 Lead 复跑）

- Rust：**367 passed / 1 ignored**（nx_studio_server 111、nx_gguf 107+1 ignored、nx_scene 32、nx_commands 51、nx_llm_api 31、provider 10、nx_image_diff 4、nx_demo 21、nx_cli 构建通过）；`cargo check -p nx_llm_local` 通过（接口占位 0 tests，按用户要求不做本地推理测试）。
- `nx_studio_server`：lib 111；隔离 smoke **228/228**；浏览器 E2E **58/58**；持久化重启闭环（见 §1）。
- Node mock：`node smoke-test.mjs` **144/144**；mock Chrome 28/28（teammate）。
- Demo：`node demos/verify/check.mjs` **42/42**；真实 DeepSeek demo 2 次（flash + v4-pro，各 attempts=1，见 §3）。
- **GitHub Actions 真跑成功**：推送后 `.github/workflows/nx.yml` 在 GitHub 上运行（run 50054228554，commit 03e2116）：5 个 job 全部 success —— Studio mock smoke、nx core tests（Ubuntu + Windows）、nx Bevy integration crates（无 GPU 测试）、wasm32 check（core + model API）。**上游 Bevy 的 CI/自动化 workflow 已移到 `.github/bevy-workflows/`（不激活）**，只保留 NX 的 `nx.yml`；已取消本次触发的上游 Bevy runs。
- 未由 Lead 本轮重跑：Studio live DeepSeek 38 条（P2-0 时 teammate 跑过）、mock Chrome 28、demo 可复现命令（teammate 验过 before/after 逐字节一致）；Bevy 引擎本体 wasm 构建/浏览器验证仍未做。

## 6. 已知限制 / 未完成

- **持久化范围有限**：不保存 undo/redo 栈、generation、redo_depth、metrics、errors、待审核批；恢复后 generation=0 / can_undo=false（UI 有提示）。无多存档槽/项目切换、无检查点删除/重命名、无备份/迁移；损坏或不兼容 state 会被启动保存覆盖。单进程单写者、整文件重写（检查点越多文件越大）、无目录 fsync/加密；state 含场景/日志/usage/模型 id，**不含 key**。
- `--no-persist` 是不读不写（不是只禁写）；`--scene` 路径必须存在且校验通过（即使 state 可恢复，它仍是回退/`--fresh` 的源）；默认 `--state-file` 不随 `--out-dir` 变化。
- `prompt` 成功后会保存 usage（否则跨重启丢）；恢复旧 `--scene` 不能替代读 state。
- P2-1 其余仍未做：运行时循环（Play/Pause/Step）、相机/输入、渲染补强（贴图/更多材质/阴影质量等）、完整 undo 历史持久化、replay/更完整诊断。
- Demo 是静态图/分镜（`播放` 不是运行时动画）；History Story 用 mock planner 截图（已标注）；live demo 是 `nx_llm_loop_demo` 的一次工具闭环（演示了 undo，但发布素材只含 after 场景，不是 Studio 会话）。
- `demos/` 与 `gh-pages` 是拷贝关系：以后更新 demo 需重新复制到 `gh-pages` 分支；本报告编写时已同步。
- 本地 LLM 仍仅接口占位（`local/*` interface_only，不可选）；Bevy wasm 未构建；CI 未在 GitHub 实跑；Gateway/多用户/鉴权未做。
- 其余见 [KNOWN_ISSUES.md](KNOWN_ISSUES.md)、[DESIGN_V4.md](../design/DESIGN_V4.md) §8。

## 7. 下一步

1. P2-1 续：运行时循环（Play/Pause/Step）、相机/输入、渲染补强；持久化增强（undo/redo 栈或项目快照、备份/迁移、显式项目文件）；完整 diagnostics/回放。
2. P2-2：资产管线（glTF/贴图/音频/字体）、动画、音频、运行时 UI、2D/VFX。
3. P2-3：脚本 VM、物理、导航/传统 AI、native 构建；模型目录/角色路由/Gateway/成本；GitHub Actions 真跑 + wasm 验证。
4. 更新 demo 页面与 `gh-pages`（如添加运行时/动画 demo）。
