# P0 Report 鈥?LLM-native engine kickoff

- 鏃ユ湡锛?026-12-15
- 鍩虹嚎锛歠ork of `bevyengine/bevy` **v0.20.1**锛坈ommit `a0577b5`锛夛紝鍒嗘敮 `nx/main`锛宍upstream` remote 鎸囧悜涓婃父锛?*鏈慨鏀逛换浣?Bevy crate**锛屾墍鏈夊伐浣滈兘鏄柊澧?`crates/nx_*`銆乣apps/studio`銆佹枃妗ｄ笌 CI銆?- 宸ュ叿閾撅細Rust **1.97.1**锛圔evy 0.20.1 MSRV锛沗rustup override` 鍦?`engine/` 鐢熸晥锛夛紝wasm32 target 宸插姞銆?- 渚濇嵁锛歚DESIGN_V3.md` / `MODEL_LAYER.md` / `DECISIONS.md`锛堝伐浣滃尯鏍圭洰褰曪級+ 鏈洰褰?`rfcs/0001..0003`銆?
## 1. 瀹屾垚搴︽€昏

| 璁″垝椤?| 鐘舵€?| 璇佹嵁 |
|---|---|---|
| Fork + 浠撳簱/宸ュ叿閾?| 鉁?| `engine/`锛圔evy 0.20.1 + nx crates 鍚?workspace锛夛紝`nx/main` 鍒嗘敮锛? 涓彁浜わ紙瑙?搂6锛?|
| RFC | 鉁?| `docs/rfcs/0001-engine-architecture.md`銆乣0002-command-transactions.md`銆乣0003-llm-model-layer.md` |
| CI | 鉁?閰嶇疆瀹屾垚锛?*灏氭湭鍦?GitHub 瀹為檯杩愯** | `.github/workflows/nx.yml`锛歝ore tests锛圲buntu/Windows锛夈€亀asm check銆丅evy integration tests銆丼tudio smoke |
| 鍦烘櫙/鍛戒护/浜嬪姟灞?| 鉁?| `nx_scene`銆乣nx_commands`锛坮evision CAS銆乨ry-run銆佸師瀛愬洖婊氥€乽ndo/redo/restore銆佺ǔ瀹氶敊璇爜锛?|
| 缁熶竴 LLM API + 棣栧彂 DeepSeek 閫傞厤 | 鉁?浠ｇ爜 + mock 濂戠害娴嬭瘯锛?*鐪熷疄 DeepSeek 鏈仈璋?*锛堢幆澧冩棤 `DEEPSEEK_API_KEY`锛?| `nx_llm_api`銆乣nx_llm_provider_openai`锛圤penAI 鍏煎/DeepSeek profile锛歳easoning_content銆佸伐鍏锋祦銆丣SON銆侀敊璇?usage 鏄犲皠銆乣/models`锛?|
| Bevy 鏃犲ご娓叉煋锛圝SON 鍦烘櫙 鈫?PNG锛?| 鉁?| `nx_bevy_render`锛圫ubApps 鎵嬪姩椹卞姩 + `Screenshot`锛夛紝RTX 3080 Ti / Vulkan 瀹炴祴 640脳360銆?7 甯?|
| 娓叉煋鍙嶉锛堝浘鍍?diff锛?| 鉁?| `nx_image_diff`锛歝hanged 鍍忕礌/姣斾緥銆乵ean/max 璇樊銆乥box銆侀珮浜浘 |
| 鍏变韩 RenderDevice 璁＄畻 + 寮傛鍥炶 spike | 鉁?| `nx_llm_compute`锛歐GSL f32 GEMV锛? 琛?甯у垎鍧楋紝7 甯э紝瀵圭収 CPU 鏈€澶ц宸?2.98e-8 |
| LLM 宸ュ叿闂幆 demo | 鉁?mock 绔埌绔紱鐪熷疄 DeepSeek 璺緞缂栫爜灏辩华 | `nx_demo`锛氬満鏅?鈫?provider 鈫?`apply` 宸ュ叿 鈫?浜嬪姟 鈫?before/after 娓叉煋 鈫?diff 鈫?undo锛涢粯璁?mock锛歳evision 0鈫?锛?2.5% 鍍忕礌鍙樺寲锛堥槇鍊?8锛夛紝undo 绮剧‘鎭㈠ |
| Studio v0 | 鉁?mock 鍘熷瀷锛堟湭鎺ョ湡瀹炲紩鎿庯級 | `apps/studio`锛氬洓鍖?+ Node mock API + 56 鏉?smoke 鏂█鍏ㄨ繃 |
| 杈圭晫/鍋ュ．鎬ф祴璇?| 鉁?84 涓柊澧烇紱鍙戠幇鐨勯棶棰樿繘 backlog | 涓変釜 `tests/edge_cases.rs`锛沗docs/nx/KNOWN_ISSUES.md` |
| 鐪熷疄鏈湴 LLM 鎺ㄧ悊杩愯鏃讹紙tokenizer/GGUF/KV/sampler 绛夛級 | 鈴?**鏈紑濮嬶紙P0 鍙仛浜嗚绠?鍥炶 spike锛?* | 涓嬩竴姝?P1 |
| Bevy wasm 瀹為檯鏋勫缓 + 娴忚鍣ㄩ獙璇?| 鈴?鏈仛锛涗粎楠岃瘉浜嗘牳蹇?crate 鐨?wasm32 check | 涓嬩竴姝?P1锛坄bevy/webgpu`銆佷綋绉?鍚姩瀹炴祴锛?|
| 妯″瀷鐩綍/璺敱/Gateway/鎴愭湰璐︽湰 | 鈴?鏈紑濮?| 涓嬩竴姝?P1 |

娴嬭瘯缁熻锛堟湰鏈?rustc 1.97.1锛夛細`nx_scene` 32銆乣nx_commands` 49銆乣nx_llm_api` 31銆乣nx_llm_provider_openai` 10銆乣nx_image_diff` 4銆乣nx_demo` 21 = **147 tests锛屽叏閮ㄩ€氳繃**锛汼tudio `smoke-test.mjs` 56/56锛沗nx_llm_api`/`nx_scene`/`nx_commands` 鐨?`wasm32-unknown-unknown` check 閫氳繃銆?
## 2. 宸插疄鐜扮殑 P0 璺緞

```text
examples/nx/minimal_scene.json
  鈫?validate (nx_scene / `nx validate`)
  鈫?provider (MockProvider 绂荤嚎锛涙垨 DeepSeek OpenAI 鍏煎 API)
      鈫?nx_llm_api::collect_chat (ToolCallDelta 鑱氬悎锛況easoning 涓庢枃鏈垎绂?
  鈫?CommandBatch::parse 鈫?SceneStore::apply (CAS + 鏍￠獙 + 鍘熷瓙鍥炴粴 + revision+1)
  鈫?out/demo/scene_after.json
  鈫?nx_bevy_render (瀛愯繘绋? 鈫?before.png / after.png
  鈫?nx_image_diff 鈫?diff.png + 鎸囨爣
  鈫?SceneStore::undo() 鈫?绮剧‘鎭㈠鍘熷満鏅?(revision 0)
```

- 閿欒鍙嶉閲嶈瘯闂幆锛堚墹3 娆★級宸插疄鐜板苟鏈夋祴璇曪細`C_REVISION`銆乣C_PARSE`銆佹牎楠屽け璐ャ€佺己宸ュ叿璋冪敤銆乣dry_run`銆?- Provider 閿欒涓嶈嚜鍔ㄩ噸璇曪紙閬垮厤闈欓粯閲嶅璁¤垂璇锋眰锛夈€?- Studio锛歮ock API 瑕嗙洊 `/api/state`銆乣/api/prompt`锛堜笉鐩存帴鏀圭姸鎬侊級銆乣/api/apply`銆乣/api/undo`锛屽己鍒跺鏍稿悗搴旂敤锛汻EADM 涓啓鏄庝笌鐪熷疄寮曟搸鐨勫绾︿笌 10 椤圭己鍙ｃ€?
## 3. 宸蹭慨澶嶇殑闂锛堢敱杈圭晫娴嬭瘯鍙戠幇锛?
1. `CommandError::from_scene_errors` 涓嶅啀鎶婄己澶?path/hint 杈撳嚭涓虹┖瀛楃涓层€?2. `SceneStore::from_json_str` 鎶婂満鏅娉曢敊璇槧灏勪负 `C_PARSE`锛圗000锛夛紝鑰屼笉鏄?`C_VALIDATION`銆?3. `Pricing::default().currency` 涓?`{}` 鍙嶅簭鍒楀寲缁熶竴涓?`"USD"`銆?4. `collect_chat`锛歚ToolCallDone` 涔嬪悗鐨勫悓 index delta/Done 琚拷鐣ワ紙宸插畬鎴愯皟鐢ㄤ笉鍙彉锛夈€?5. `assistant_message_from` 鏂囨。婢勬竻锛歳easoning 鏁呮剰涓嶅洖浼犲巻鍙诧紙DeepSeek 绛変笉鎺ュ彈鍥炰紶 `reasoning_content`锛夈€?
## 4. 宸茬煡闂锛坥pen锛岃瑙?`docs/nx/KNOWN_ISSUES.md`锛?
楂樹紭鍏堢骇锛?1. `set` dot-path 涓嶈兘鍐欏叆琚簭鍒楀寲鐪佺暐鐨勯粯璁?Option 瀛楁 鈫?搴旀敼涓?schema 鎰熺煡锛堟垨浣跨敤 typed op锛沝emo prompt 宸茶姹傜敤 typed op锛夈€?2. 鏍￠獙澶辫触娌℃湁 `op_index`锛堟壒鍐呭畾浣嶅急锛夈€?3. `restore`/`undo`/`redo` 鍙兘浣?revision 鍥為€€/澶嶇敤 鈫?CAS 璇箟闇€ `generation` 鎴?restore 閫掑 revision銆?4. revision `u64::MAX` 楗卞拰鍚?CAS 澶辨晥銆?5. `nx_llm_api` 閰嶇疆绫诲瀷鏈?`deny_unknown_fields`锛汮SON 鏁扮粍浣嶇疆寮忓～鍏?struct锛涢噸澶?map key last-wins锛沗SceneStore::new` 涓嶆牎楠屼笖 `apply` 闈欓粯鏀?version銆?
## 5. 涓嬩竴姝ワ紙P1 寤鸿椤哄簭锛?
1. **P1-1 鐪熷疄闂幆**锛氱敤鎴锋彁渚?`DEEPSEEK_API_KEY` 鍚庤窇閫氱湡瀹?`deepseek-chat` 宸ュ叿璋冪敤锛涘姞 Gateway锛堝瘑閽ヤ繚绠?+ 娴忚鍣ㄨ皟鐢級涓庢ā鍨嬬洰褰?瑙掕壊/璺敱/棰勭畻璐︽湰锛坄nx_llm_catalog`/router/gateway锛夈€?2. **P1-2 Studio 鎺ョ湡寮曟搸**锛氭妸 Studio 鐨?4 涓?API 绔偣鎹㈡垚鏈湴寮曟搸鏈嶅姟锛堝鐢?`nx_scene`/`nx_commands`/`nx_llm_provider_*` 涓庣湡瀹炴覆鏌?diff锛夛紱prompt 璧扮湡瀹?provider銆?3. **P1-3 瑙?backlog 楂樹紭椤?*锛歴chema 鎰熺煡 `set` + 鐢熸垚 `spec/schema`/GBNF锛涙牎楠?op 褰掑洜锛況evision/generation锛涙湭鐭ュ瓧娈电瓥鐣ャ€?4. **P1-4 鏈湴 LLM 杩愯鏃?*锛欸GUF + tokenizer/chat template + sampler + KV cache + Q4_0/Q8_0 WGSL 鍐呮牳锛堝厛鎶?Qwen2.5-0.5B 璺戝湪 Bevy RenderDevice 涓婏級锛屼笌 llama.cpp 瀵归綈娴嬭瘯锛涙ā鍨嬩笅杞?璁稿彲璇?缂撳瓨锛泈asm WebGPU 鏋勫缓 + 娴忚鍣ㄩ獙璇侊紙`bevy/webgpu`锛屽疄娴嬩綋绉?棣栧抚锛夈€?5. **P1-5 宸ョ▼**锛氫慨 CI锛堥娆″湪 GitHub 璺戜竴閬嶏級銆丅evy wasm 鏋勫缓浠诲姟銆佹€ц兘鍩哄噯锛坱ok/s銆乀TFT銆佸抚褰卞搷锛夈€乺ecord/replay 涓?agent eval 鍩虹嚎銆?
## 6. 鎻愪氦璁板綍锛坋ngine/锛宍nx/main`锛?
- `fd43609` P0: LLM-native engine foundation (scene/commands, LLM API + DeepSeek adapter, Bevy headless render + shared-device compute spikes)
- `f82ee5e` P0: LLM tool-loop demo (mock/DeepSeek -> apply -> render -> image diff -> undo) + CI
- `7dda784` P0: +84 edge-case tests; fix C_PARSE mapping, None hints, Pricing default, ToolCallDone immutability; document known issues
- 鏈姤鍛婁笌 Studio 鍘熷瀷鎻愪氦瑙侀殢鍚?commit銆?
## 7. Team 鎵ц璁板綍

- `task-1`锛坅gent-demo锛夛細`nx_demo` LLM 宸ュ叿闂幆 demo 鈥?completed锛汱ead 澶嶆牳杩愯 + 21 tests銆?- `task-2`锛坰tudio-web锛夛細`apps/studio` 鍥涘尯 mock 鍘熷瀷 鈥?completed锛汱ead 澶嶆牳 smoke 56/56銆?- `task-3`锛坈ore-tests锛夛細84 涓竟鐣屾祴璇?鈥?completed锛汱ead 澶嶆牳鍏ㄧ豢骞朵慨澶?4 涓棶棰樸€佹暣鐞?KNOWN_ISSUES銆?- 鍏变韩浠诲姟鏉?3/3 completed锛涘啓鑼冨洿浜掍笉閲嶅彔锛涢泦鎴愮敱 Lead 瀹℃牳鍚庢彁浜ゃ€?