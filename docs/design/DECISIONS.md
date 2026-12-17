# 决策记录（锁定）

- 日期：2026-12-15
- 依据：`DESIGN_V3.md`（无编辑器 LLM 引擎）、`MODEL_LAYER.md`（模型接入层）、`DESIGN_V1_BEVY.md`（推理内核）。
- 说明：用户拍板 **"首发支持 DeepSeek，其它按推荐"**。以下把已定事项与推荐默认值锁死，未决项列在最后。

## 1. 已锁定

| 项 | 决策 |
|---|---|
| 底座 | **Fork Bevy 0.20.1**（wgpu 30，edition 2024，MSRV 1.97.1+）。不改 Bevy crate 名，我们的 crate 放进同一个 workspace；补丁最小化、上游优先、跟上游 release 同步。 |
| 产品定位 | **LLM-native 通用引擎**："LLM 就是编辑器"，**不做传统编辑器**（无停靠面板/图编辑器/时间线/蓝图/内容浏览器等）。运行时能力完整，全部数据驱动、文本/命令/schema 可操作。 |
| 目标用户 | **技术型创作者 / AI 导演 / 小团队**（不是面向完全非技术用户的零门槛编辑器）。美术/动画/音频仍用 Blender 等 DCC 经标准格式导入。 |
| 人用界面 | 极薄 **Studio（四区）**：视口/运行、提示/控制台、变更审核（diff+画面 before/after+撤销/分支）、状态；做成**轻量 Web 应用**，Native/Web 共用；CLI 是 power user 与 CI 主入口。 |
| 主创作格式 | **JSON 为规范格式**；各领域配小 DSL/配置；文本即项目（git 源码）；schema/校验/formatter/`spec`/GBNF；可选 Sculta 式紧凑管道语法（P2，自动规范化成 JSON）。 |
| 模型接入 | 四类通道：**A 内置 wgpu 本地运行时**、**B 本地推理服务器**（Ollama/llama.cpp/vLLM/SGLang…）、**C 远程 API**、**D 自托管 Model Gateway**。统一 LLM API（chat/reasoning/tools/structured/embeddings/multimodal/speech），适配器可插拔，能力协商，**不静默降级/切换**；模型/提供商/协议都不写死。 |
| **首发 Tier 1 提供商** | **DeepSeek**（唯一第一方首发提供商，做真实模型评测）。其它：OpenAI 兼容通用适配器（Tier 2，可配置接入）+ 按路线图补 Anthropic/Gemini/Ollama/llama.cpp 等适配器。 |
| 默认数据策略 | **local-first**：默认不联网；调用云端（含 DeepSeek）需要项目/角色显式 `cloud-allowed` 策略或用户确认；支持离线模式。 |
| 密钥与 Gateway | Native 密钥进系统密钥链/环境变量；**浏览器与多用户一律走引擎 Gateway**（密钥在服务端/Gateway）；密钥不进工程文件、日志、前端。 |
| 本地运行时优先级 | **Qwen2.5 与 Llama 3.x 稠密家族为基线**（`Q4_0/Q8_0` 起步），**DeepSeek-R1 蒸馏模型**（Distill-Qwen/Llama，复用其底座架构）纳入首发本地验证；MoE/VLM 在 v1.0 不做（由本地服务器/远程适配器兜底）；浏览器 WebGPU 现实范围 ≤2B 量化。 |
| v1.0 模型能力范围 | **文本/推理/工具调用/结构化输出/embeddings 必须**；视觉理解/语音 TTS/STT/图像生成先走**远程适配器（P2）**，本地多模态 P3；不是 v1.0 阻塞项。 |
| 物理 / 网络 / 脚本 | 物理 **Avian** 优先（保留 Rapier 评估）；网络 **Lightyear 0.31**；脚本 VM（Rhai/Luau/JS/Wasm）与物理/网络方案做 1 周 spike 后定稿；未定前不可写死依赖。 |
| 许可（默认建议） | 我们新增 crate：**MIT OR Apache-2.0**（与 Bevy 兼容）；fork 保留 Bevy 原始许可；名称待定（需商标检索；不得使用已被占用的 `bevy_llm`）。 |
| 平台 | v1.0：Windows/Linux/macOS + **Web（WebGPU）**；WebGL2 仅作"仅渲染/远程模型"降级；移动/主机 P3 之后评估。 |
| 团队假设 | P0 2–4 人；P1 4–8 人；P2 8–15 人；P3 15–25 人。若实际不足，按 V3 优先级砍运行时范围（不砍 LLM 内核/工具闭环）。 |
| 工程原则 | 事务/撤销/审计/回放；结构化错误码+定位+修复提示；确定性/可评测；所有能力无 GUI 可测（CLI `--json`）；支持等级 Tier 1/2/3 与自动生成的矩阵。 |

## 2. "首发支持 DeepSeek"的具体范围

### 通道 C（远程 API，Tier 1）
- 使用 **DeepSeek 官方 API**（OpenAI 兼容协议）：base_url `https://api.deepseek.com`，认证 `Authorization: Bearer`；**模型 ID 不写死**，由模型目录维护（官方当前为 `deepseek-chat` / `deepseek-reasoner` 一类；实现时以官方文档为准并加探测/冒烟）。
- 适配器要处理：
  - 流式 SSE；**`reasoning_content`（思考内容）与 `content`（答案）分离** → 映射为 `ReasoningDelta` / `TextDelta`；思考 token 计入预算与用量；
  - 工具调用（function calling）与 JSON Output：能力按模型配置/探测（推理型模型的工具支持随版本不同）；不支持时代码里显式标记并给出 fallback 策略（不静默）；
  - 采样参数支持差异（如部分推理模型忽略 temperature/top_p）要在能力里标注；
  - 错误映射（401/402 余额不足/429 限流/上下文超长/内容过滤/中断）、重试与取消；
  - usage（含缓存命中/推理 token，如有）；价目表由目录维护（可用户覆盖），统计成本；
  - 上下文长度、最大输出等写进能力。
- 默认 local-first：DeepSeek 角色默认 `cloud-allowed` 需显式配置或 Studio 确认；网关持有密钥。
- DeepSeek 目前不提供（或不保证提供）官方 embedding / 视觉 / 语音端点：v1.0 的 embeddings 用**本地嵌入模型**（如 BGE/Qwen3-Embedding 小模型 GGUF，走本地运行时）补齐；需要其它模态时按能力走相应适配器（P2 接入其它提供商），不阻塞首发。

### 通道 A（本地运行时，首发验证）
- **DeepSeek-R1 蒸馏模型**（Distill-Qwen-1.5B/7B、Distill-Llama-8B 等）纳入本地运行时验收：架构由 Qwen2/Llama 适配器覆盖（新增对应 chat template/tool 格式与对齐测试）；量化起步 `Q4_0/Q8_0`。
- 浏览器：DeepSeek-R1-Distill-Qwen-1.5B（Q4）作为首个"浏览器可跑 DeepSeek 蒸馏模型"验证之一（与 Qwen2.5-0.5B/1.5B 基线并列）。
- 本地完整 DeepSeek-V3/R1（MoE 671B）**不在内置运行时范围**；只能通过本地推理服务器（vLLM/SGLang/llama.cpp）或远程 API 使用（适配器已覆盖）。

### 通道 B / D
- 通道 B：任何 OpenAI 兼容端点（vLLM/SGLang/Ollama/第三方云）托管的 DeepSeek 模型，走通用适配器（Tier 2，配置即可用）。
- 通道 D：Gateway 首发即支持 DeepSeek（provider 配置 + 密钥保管 + 浏览器调用 + 审计/限额）。

### 测试与评测（首发门禁）
- Mock 夹具：DeepSeek 流式（content + reasoning_content）、工具调用流式参数、JSON 输出、usage、401/402/429/上下文超长/断流/取消；进 CI。
- 可选真实冒烟：`DEEPSEEK_API_KEY` 环境变量（CI secret 可选；失败只告警或按发布流程开启）。
- 引擎任务集（对话、工具调用编辑场景、结构化输出、代码修复）在 DeepSeek `deepseek-chat`（及 reasoner 可用时）上跑，记录成功率/轮次/延迟/token/成本；作为首发 Tier 1 证据。
- 本地蒸馏模型：greedy 与 llama.cpp 对齐（≥95% token 一致）、固定种子可复现、TTFT/tok/s 报告。

### 配置示意
```toml
[llm.providers.deepseek]
kind = "openai_compatible"
base_url = "https://api.deepseek.com"
auth = "keychain:deepseek"            # Native；Gateway 模式下用服务端密钥
models = ["deepseek/deepseek-chat", "deepseek/deepseek-reasoner"]  # 以目录/官方为准

[llm.models."deepseek/deepseek-chat"]
provider = "deepseek"
capabilities = { tools = true, json = true, reasoning = false, context = 0 }  # 以探测/目录为准

[llm.roles.authoring]
candidates = ["deepseek/deepseek-chat"]
policy = "cloud-allowed"             # 显式允许云端

[llm.roles.npc_dialogue]
candidates = ["local/deepseek-r1-distill-qwen-1.5b", "deepseek/deepseek-chat"]
policy = "local-first"               # 默认本地；本地不可用按策略回退/询问
```

## 3. 其它提供商的路线图（按推荐执行）

- **P0**：统一接口 + 适配器 trait；**DeepSeek**（OpenAI 兼容 profile，Tier 1）；OpenAI 兼容通用适配器（Tier 2 配置接入）；Ollama/llama.cpp server（P0 后段或 P1 初）；内置 wgpu 本地运行时（Qwen2.5-0.5B/1.5B、DeepSeek-R1-Distill-Qwen-1.5B）。
- **P1**：Anthropic Messages、Google Gemini、Azure OpenAI；Gateway 最小多用户鉴权/限流；能力探测、目录刷新、成本账本、缓存、Record/Replay；模型矩阵评测；浏览器经 Gateway。
- **P2**：AWS Bedrock Converse、Vertex AI、Mistral/Cohere 等；embeddings/rerank/TTS/STT/图像生成适配器；Provider 插件 SDK 与声明式端点；本地 VLM / MoE 逐步；真实 API 冒烟与发布门禁。
- **P3**：本地架构/量化覆盖面扩展、性能优化（f16/subgroups/投机解码）、目录自动更新、生态插件。

## 4. 仍未决（后续确认，不阻塞开工）

1. 产品名 / 商标检索结果（暂用 `nx_*` 占位）与最终许可证确认（建议 MIT OR Apache-2.0）。
2. 团队/预算与时间是否按第 1 节假设。
3. 目标品类（先做 3D RPG/冒险/叙事/沙盒？Web？决定 P1 运行时优先级与 P1 模板内容）。
4. 首个本地基线模型组合与嵌入模型选型（Qwen2.5-0.5B/1.5B + DeepSeek-R1-Distill-Qwen-1.5B；embedding 用 BGE/Qwen3-Embedding 小模型，待定）。
5. 脚本 VM / 物理 / 网络 spike 结果（Rhai/Luau/JS/Wasm；Avian/Rapier；Lightyear）。
6. 是否需要给 Gateway 提供托管部署形态（团队/云）——P2 再定。
