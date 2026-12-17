# P2 Report 鈥?鍙搷浣?Studio v2 + 璁捐瀹屽杽 + 鏈湴 LLM 鎺ュ彛鍗犱綅

- 鏃ユ湡锛?026-12-17
- 鐢ㄦ埛瑕佹眰锛?涓嬩竴姝ワ紱鏈湴鍏堜笉鐢ㄦ祴璇曪紝鎺ュ彛鐣欏ソ浜嗗氨琛岋紱闇€瑕佸叏閮ㄧ殑鍔熻兘銆佹垜鑳芥搷浣滅湅鏁堟灉鐨勫姛鑳斤紱璁捐涓嶅畬鍠勮瀹屽杽銆?
- 缁撹锛?*P2-0 鍙搷浣滈棴鐜畬鎴?*銆係tudio 鐜版湁鐪熷疄鍚庣 + 鍙搷浣滃墠绔紙鐩存帴鍦烘櫙缂栬緫銆佸巻鍙?妫€鏌ョ偣銆佹ā鍨嬮潰鏉裤€乽sage锛夈€佹湰鍦?LLM 浠呮帴鍙ｅ崰浣嶃€佽璁℃枃妗ｈˉ榻愶紙`DESIGN_V4.md` + RFC-0004/0005锛夈€佷竴閿惎鍔ㄨ剼鏈彲鐢ㄣ€?
- 褰撳墠鍙疄鐜拌寖鍥达細瑙?`USER_GUIDE.md`锛涘畬鏁磋兘鍔?宸窛瑙?`DESIGN_V4.md` 搂1銆伮?銆?
- 鎻愪氦锛氳 搂10銆?

## 1. 鎴愭灉鎬昏

| 椤?| 缁撴灉 | 璇佹嵁 |
|---|---|---|
| Studio v2 鐪熷疄鍚庣锛坱ask-8锛宍studio-backend`锛?| 鉁?| `crates/nx_studio_server`锛歷2 绔偣 + 94 lib tests銆乻moke 171/171锛圠ead 澶嶈窇锛夈€丒2E 58/58锛圠ead 澶嶈窇锛夈€乴ive 38/38锛坱eammate 鐢?DSH key 璺戯級 |
| Studio v2 鍓嶇 + Node mock锛坱ask-9锛宍studio-web`锛?| 鉁?| `apps/studio`锛歋cene 鎿嶄綔闈㈡澘/鍘嗗彶/妯″瀷/usage锛沗node smoke-test.mjs` 141/141锛圠ead 澶嶈窇锛夛紱鐪熷疄鍚庣鐩存帴缂栬緫璧版煡 23/23銆乵ock Chrome 93/93锛坱eammate锛?|
| 璁捐瀹屽杽锛坱ask-10锛宍designer`锛?| 鉁?| 鏍圭洰褰?`DESIGN_V4.md`锛?33 琛岋級+ `engine/docs/rfcs/0004-studio-operable-api.md`锛?60 琛岋級+ `0005-local-llm-interface.md`锛?29 琛岋級 |
| 鏈湴 LLM 鎺ュ彛鍗犱綅 + 涓€閿惎鍔紙task-11锛孡ead锛?| 鉁?| `crates/nx_llm_local`锛坄cargo check` 閫氳繃锛?*涓嶅仛鏈湴鎺ㄧ悊娴嬭瘯**锛夈€乣start-studio.ps1/.cmd`锛坢ock 涓?DSH key 涓ゆ潯鍚姩璺緞瀹炴祴锛?|
| 鍏ㄩ儴 Rust 娴嬭瘯 | 鉁?**350 passed / 1 ignored** | 鏈疆澶嶈窇锛歯x_scene 32銆乶x_commands 51銆乶x_llm_api 31銆乸rovider 10銆乶x_image_diff 4銆乶x_gguf 107锛?1 ignored real_smoke锛夈€乶x_demo 21銆乶x_studio_server 94锛沶x_llm_local 浠?`cargo check`锛? tests锛宐y design锛?|

## 2. Studio v2 鍚庣锛坄nx_studio_server`锛岀鍙ｉ粯璁?4180锛?

鏂板/鎵╁睍锛圥1 鍥涚鐐逛繚鎸佸吋瀹癸級锛?

- `GET /api/scene` 鈫?`{revision, generation, scene:<瀹屾暣鍦烘櫙 JSON>, history:{can_undo,can_redo,undo_depth}, checkpoints[], undo_limit, checkpoint_limit}`銆?
- `POST /api/apply`锛歚{ops,...}` / `{batch}` 閮芥帴鍙楀彲閫?`expected_generation`锛堢湡瀹?`SceneStore::apply`锛屽弻 CAS锛歳evision + 鍗曡皟 generation锛沗C_GENERATION`鈫?09 涓斿甫 `current_revision/current_generation`锛夈€?*鍒嗚鲸鐜囦慨鏀逛慨澶?*锛氱獥鍙ｅ昂瀵稿彉鍖栨椂 before 鐢ㄢ€滃綋鍓嶅満鏅?+ 鏂板昂瀵糕€濋噸娓叉煋锛宐efore/after/diff 鍚屽昂瀵革紱鍙敼鍒嗚鲸鐜囨椂 `changed_pixels=0, settings_changed=true`銆備粛淇濇寔鈥滄彁浜ゅ墠澶辫触 鈫?鐘舵€?鏃ュ織/undo/浜х墿涓嶅彉鈥濄€?
- `POST /api/redo`锛堝搷搴斿悓 undo锛涚┖鏍?409 `C_NO_REDO`锛夈€?
- `POST /api/checkpoint {label?}` 鈫?**201**锛屽唴瀛樺揩鐓э紙涓嶆敼 rev/gen/undo锛夛紝瀹归噺 64 FIFO锛宨d `cp-N`锛沗POST /api/restore {id}` 鐢?`SceneStore::restore`锛坮evision=褰撳墠+1銆乬eneration+1銆佸彲 undo锛夊苟鍒锋柊娓叉煋/diff锛涙湭鐭?id 404 `E_CHECKPOINT_NOT_FOUND`銆?
- `GET /api/models`锛歮ock锛坮eady锛夈€乣deepseek/deepseek-flash`銆乣deepseek/deepseek-v4-pro`锛堟寜鍚姩鏃?env key 涓?ready / not_configured+reason锛夈€乣local/qwen2.5-0.5b-instruct`銆乣local/deepseek-r1-distill-qwen-1.5b`锛坧rovider `local-wgpu`锛宍interface_only`锛屼笉鍙垏鎹級銆俙?probe=1` 鎵嶈仈缃戣皟鐢?provider `/models`锛?s 瓒呮椂锛夈€?
- `POST /api/model {id}`锛氫粎 ready 鍙垏锛涗笉鏀?scene/revision/generation/undo/checkpoint锛涘啓 `model.switch` 瀹¤鏃ュ織銆傛湭鐭?404 `E_MODEL_NOT_FOUND`锛涢潪 ready 409 `E_MODEL_NOT_READY`銆?
- `GET /api/usage`锛歚{requests, attempts, prompt_tokens, completion_tokens, reasoning_tokens, cached_tokens}` 浼氳瘽绱锛沗/api/state.usage` 鍚屾鎽樿锛沵ock 璇锋眰璁℃暟銆乼oken 涓?0銆?
- `/api/state` 鏂板 `generation/can_redo/checkpoints/checkpoint_limit/usage/model.id/server.api_version=2`锛沗/api/prompt` 鐢熸垚鐨勬壒鍥哄畾 4 瀛楁锛坄expected_revision + expected_generation + dry_run + ops`锛夛紝寰呭鏍告湡闂翠笉鏀瑰満鏅?revision/generation/undo/log锛屽彧绱 usage銆?

**楠岃瘉**

- `cargo test -q -p nx_studio_server --lib` 鈫?**94 passed**锛圠ead 澶嶈窇锛夈€?
- 鐪熷疄 mock server + `scripts/smoke.ps1` 鈫?**171/171**锛圠ead 鍦?4183 澶嶈窇锛涙湇鍔″櫒鐢?`start-studio.ps1 -NoKey` 鍚姩锛夈€?
- v2 鍓嶇 脳 鐪熷疄鍚庣 headless Chrome `scripts/browser-e2e.mjs` 鈫?**58/58**锛圠ead 鍦?4184 澶嶈窇锛涙埅鍥?`out/studio/verify/e2e-*.png`锛夈€?
- 鐪熷疄 DeepSeek `scripts/live.ps1` 鈫?**38/38**锛坱eammate 鎵ц锛屼娇鐢?DSH key锛汱ead 鏈噸澶嶄粯璐硅皟鐢級锛?
  - `deepseek-flash`锛歛ttempts=1锛宲rovider_ms鈮?126锛沷ps `[set_light, set_material, rename]`锛沘pply rev 0鈫?/gen 0鈫?锛宨mage_diff **74054/230400 (32.141%)**銆丮AE 7.6398锛?
  - 鍒?`deepseek/deepseek-v4-pro`锛歛ttempts=1锛宲rovider_ms鈮?748锛沘pply rev 1鈫?锛沬mage_diff **75154/230400 (32.619%)**銆丮AE 11.6293锛?
  - restore cp-1锛歳ev 2鈫?锛堝綋鍓?1锛屼笉鏄洖鍒板揩鐓?rev锛夈€乬en 4鈫?锛屽満鏅唴瀹逛笌蹇収鍏ㄧ瓑锛寀ndo/redo 姝ｅ父锛?
  - 鍒?mock 鍐嶅垏鍥?flash锛泆sage 绱 `requests=3, attempts=3, prompt_tokens=5812, completion_tokens=647, reasoning_tokens=327, cached_tokens=0`銆?
- 闅旂楠岃瘉锛歴tale prompt 鎵瑰湪 undo 鍚庨噸鏀?鈫?`409 C_GENERATION`锛涒€滃垏 local/*鈥?鈫?409 `E_MODEL_NOT_READY`锛涙敼鍒嗚鲸鐜?640脳360鈫?280脳360 杩斿洖 200 涓?before/after/diff 鍧?1280脳360锛坆efore 鎸夋柊灏哄閲嶆覆鏌擄紝changed_pixels=0锛夈€?
- **Lead 鐢?DSH key 澶嶆牳 v2 妯″瀷灞?*锛歚start-studio.ps1`锛堣嚜鍔ㄥ姞杞?DSH key锛夆啋 `/api/models` current=`deepseek/deepseek-flash` ready锛宖lash/v4-pro ready锛宭ocal/* interface_only锛沗POST /api/model` 鍒?v4-pro 鎴愬姛銆佸垏鍥?flash 鎴愬姛锛涘垏 local 鈫?409 `E_MODEL_NOT_READY`锛泆sage 浠嶄负 0锛堟湰娆℃湭鍙?prompt锛夈€?

## 3. Studio v2 鍓嶇 + Node mock锛坄apps/studio`锛?

- 浠嶆槸鍥涘尯锛圴iewport / 鎻愮ず / 鍙樻洿瀹℃牳 / 鐘舵€侊級+ 鍙楃害鏉?Scene 鎿嶄綔闈㈡澘锛屼笉鏄ぇ缂栬緫鍣紱鎴浘瑙?`docs/nx/screenshots/`銆?
- **鐩存帴鍦烘櫙鎿嶄綔**锛堝叏閮ㄧ粍瑁呮爣鍑?ops 缁?`POST /api/apply`锛屾惡甯?`expected_revision + expected_generation`锛夛細
  - 瀹炰綋鍒楄〃锛堟悳绱?/ 绫诲瀷 / 鏍囩锛夛紱缂栬緫鍚嶇О銆乼ransform 骞崇Щ/鏃嬭浆/缂╂斁銆乴ight 棰滆壊/寮哄害銆乵esh primitive/material銆乧amera fov/near/far/active锛涙坊鍔?6 绉嶏紙绔嬫柟浣?鐞?骞抽潰/鏂瑰悜鍏?鐐瑰厜/鐩告満锛夛紱澶嶅埗 / 鍒犻櫎銆?
  - 鏉愯川 tab锛氱紪杈戝凡鏈夋潗璐紙base_color/metallic/roughness/emissive锛夛紱鏂板缓鏉愯川锛坄set` 鏁翠釜 `materials` 鏄犲皠锛夈€?
  - 璁剧疆 tab锛歸idth/height锛?..8192锛夈€乤ctive_camera锛涘簲鐢ㄥ悗鐪熷疄閲嶆覆鏌撱€?
  - 琛ㄥ崟鏈夆€滃簲鐢ㄦ洿鏀?搴旂敤璁剧疆/閲嶇疆鈥濓紱`409` 鍐茬獊鎻愮ず骞跺埛鏂般€佷涪寮冭繃鏈熻崏绋匡紱闈炲啿绐佸け璐ヤ繚鐣欒崏绋裤€?
- **鍘嗗彶**锛歶ndo / redo锛涘垱寤烘鏌ョ偣锛坙abel锛屾渶澶?80 瀛楋級銆佸垪琛ㄣ€佹仮澶嶏紱寰呭鏍告湡闂撮攣瀹氱洿鎺ョ紪杈?鎭㈠骞舵彁绀哄厛澶勭悊瀹℃牳銆?
- **鎻愮ず涓庢ā鍨?*锛氭ā鍨嬩笅鎷夋潵鑷?`/api/models`锛堟樉绀?status/reason锛岄潪 ready 绂佺敤锛夛紝`POST /api/model` 鍒囨崲锛涘綋鍓嶆ā鍨嬪窘鏍囷紱淇濇寔鈥減rompt 鈫?pending apply 鈫?浜哄鏍?鈫?apply鈥濋棬鎺с€?
- **鐘舵€?鐢ㄩ噺**锛歳evision/generation銆佸緟瀹℃牳銆佹挙閿€/閲嶅仛銆乤pplies/undos/redos/restores銆乤pply_ms/plan_ms銆? 涓?usage 璁℃暟銆丄PI/鏂囦欢/鏍￠獙/寮曟搸鍦ㄧ嚎鐘舵€侊紱涓嶅啀纭紪鐮?MOCK/鈥滄湭鎺ュ叆鈥濈瓑鍋囨枃妗堛€?
- **Node mock** `apps/studio/server.mjs` 鍚屾瀹炵幇 v2 濂戠害锛堝唴瀛樺満鏅?蹇収/redo/checkpoint/restore/models/model/usage锛夛紱`node smoke-test.mjs` **141/141**锛圠ead 澶嶈窇锛夈€俶ock 鏃犳覆鏌撳櫒锛氫笉鏀规紨绀哄浘銆乣image_diff=null`锛屼粎 mock ready锛涚湡瀹炴晥鏋滆鐢?Rust `nx-studio-server`銆?
- teammate 鐨勯獙璇侊細mock Chrome 璧版煡 93/93锛?440脳900 + 390脳844锛夛紱鐪熷疄鍚庣鐩存帴缂栬緫璧版煡 23/23锛坱ransform 閲嶆覆鏌撱€乻pawn銆佹潗璐ㄣ€佹柊寤?glass銆?00脳450 鍒嗚鲸鐜囥€乤ctive_camera銆佸鍒?鍒犻櫎銆?09 鍒锋柊锛夈€?

## 4. 璁捐鏂囨。锛坄designer`锛?

- `DESIGN_V4.md`锛堝伐浣滃尯鏍癸級锛氱姸鎬佸彛寰勶紙implemented / interface / planned锛夈€佸綋鍓嶇湡瀹炲熀绾裤€佷笌鏃ц璁?15 鏉″亸宸籂姝ｃ€佸畬鏁村紩鎿庤兘鍔涘湴鍥撅紙13 瀛愮郴缁燂細鏁版嵁/鍛戒护/鎵ц/瑙傚療/鍏ュ彛/鍥為€€鍏欢濂?+ L0鈥揕4 绾у埆 + P2/P3 闃舵锛夈€佹湰鍦?LLM 鎺ュ彛璁捐銆佹ā鍨嬬洰褰?瑙掕壊/璺敱/Gateway/鎴愭湰/瀹夊叏銆丼tudio v2 瑙勬牸銆佹祴璇?璇勬祴/鎬ц兘/CI銆侀闄?閲岀▼纰?寰呭喅绛栥€?
- `engine/docs/rfcs/0004-studio-operable-api.md`锛歋tudio v2 API 鍐荤粨濂戠害锛堢鐐广€佽姹?鍝嶅簲绀轰緥銆侀敊璇爜鈫扝TTP銆佺姸鎬佸奖鍝嶃€丆AS銆乧heckpoint/restore銆乵odels/probe銆佸鎴风涔夊姟銆佸畨鍏ㄩ檺鍒躲€侀獙鏀舵竻鍗曪級銆?
- `engine/docs/rfcs/0005-local-llm-interface.md`锛氭湰鍦?LLM 鎺ュ彛鐜扮姸锛坄nx_gguf` / `nx_llm_compute` / `nx_llm_local`锛夈€佸喕缁撻」銆乼okenizer/chat/KV/sampler/閲忓寲 kernel/璋冨害璺嚎銆佸叡浜?RenderDevice 鍏崇郴銆丟0鈥揋6 娴嬭瘯闂ㄧ涓庘€滄湰杞笉娴嬭瘯鈥濆０鏄庛€?
- 閲嶈绾犳锛歅1 鑼冨洿閲嶅熀绾匡紱DeepSeek 妯″瀷 ID 鏇存柊涓?`deepseek-flash`/`deepseek-v4-pro`锛汼tudio = 鈥滃彲鎿嶄綔钖勬帶鍒跺彴鈥濓紱local-first 褰撳墠涓嶅彲鐢紙鏈?key鈫扗eepSeek锛屽惁鍒?mock锛夛紱ProviderAdapter 浠ュ疄闄呬负鍑嗭紱Gateway 灏氭棤锛涘弻 CAS锛涘垎杈ㄧ巼鏂拌涔夛紱娓叉煋鍙湁 3 primitive 绛夈€?
- 鍏抽敭鎻愰啋锛歚DESIGN_V4.md` 鍦?workspace 鏍圭洰褰曪紙涓嶅湪 engine git 浠撳簱锛夛紱RFC-0004/0005 鍦?git 鍐呫€?

## 5. 鏈湴 LLM 鎺ュ彛锛堜粎鎺ュ彛锛屼笉娴嬭瘯锛変笌涓€閿惎鍔?

- 鏂板 `crates/nx_llm_local`锛堥浂 unsafe锛涗緷璧?`nx_llm_api`銆乣nx_gguf`锛夛細
  - `LocalProvider` 瀹炵幇 `ProviderAdapter`锛坄id="local-wgpu"`锛夛細`list_models()` 杩斿洖 `local/qwen2.5-0.5b-instruct`銆乣local/deepseek-r1-distill-qwen-1.5b`锛坄raw.status=interface_only`锛夛紱`probe` 杩斿洖璁″垝鑳藉姏锛沗chat_stream` 绔嬪嵆杩斿洖 `UnsupportedCapability`锛坄raw.reason=interface_only`锛屼笉闈欓粯鍥為€€浜戠銆佷笉浼€犲搷搴旓級銆?
  - `inspect_model_file` 鐢?`nx_gguf` 璇?GGUF 鍏冩暟鎹紙浠呭厓鏁版嵁锛夛紱`LocalRuntimeStatus::InterfaceOnly`銆?
  - 鎸夌敤鎴疯姹?*涓嶅仛鏈湴鎺ㄧ悊娴嬭瘯**锛歚cargo check -p nx_llm_local` 閫氳繃锛? tests锛夛紱鏈笅杞芥潈閲嶃€佹湭璺戠敓鎴愩€佹湭鏍?ready銆?
  - 璁捐璺嚎瑙?RFC-0005/README锛歵okenizer/chat template 鈫?鏉冮噸鍔犺浇锛堝厛 Q8_0锛孮4_K 鍚庤ˉ锛夆啋 WGSL kernels锛堝叡浜?RenderDevice锛夆啋 KV/sampler/寰幆 鈫?鏇挎崲 `LocalProvider::chat_stream` 鍐呴儴銆?
- Studio 妯″瀷鐩綍宸插寘鍚?local/* 鍗犱綅锛坄interface_only`锛宍POST /api/model` 杩斿洖 409锛夛紱Lead 宸插疄娴嬨€?
- `engine/start-studio.ps1`锛? `start-studio.cmd`锛夛細`cd engine; .\start-studio.ps1` 鈫?澧為噺鏋勫缓銆佽鍙栨湰鏈?DSH 鍑嵁鐨?`DEEPSEEK_API_KEY` 鍙繘鏈嶅姟杩涚▼ env锛堜笉鎵撳嵃/涓嶈惤鐩橈紱`-NoKey` 寮哄埗 mock锛夈€佸悗鍙板惎鍔?127.0.0.1:4180銆佺瓑寰呯鍙ｃ€佹墦寮€娴忚鍣紱`-Stop` 鍋滄锛沗-Port/-NoBuild/-NoBrowser/-Foreground` 鍙敤銆侺ead 瀹炴祴锛歮ock 妯″紡锛坧rovider=mock锛変笌 key 妯″紡锛坧rovider=deepseek, model=deepseek-flash锛夊惎鍔?鍋滄鎴愬姛銆?

## 6. 褰撳墠楠岃瘉杈圭晫锛堣瘹瀹炶鏄庯級

- Lead 鏈疆鐙珛澶嶈窇锛歊ust 鍏ㄥ 350 passed / 1 ignored锛沗nx_studio_server` 94锛汵ode mock smoke 141锛涚湡瀹炴湇鍔″櫒 smoke 171锛涚湡瀹炴湇鍔″櫒 脳 鍓嶇 Chrome E2E 58锛沗start-studio.ps1` mock 涓?DSH key 涓ゆ潯璺緞锛泇2 妯″瀷鍒楄〃/鍒囨崲/local 鎷掔粷銆?
- **鏈敱 Lead 閲嶈窇**锛氱湡瀹?DeepSeek live 38 鏉★紙teammate 鎵ц骞剁暀涓?`out/studio/verify/live-*` 璇佹嵁锛汱ead 鍋氫簡 key 妯″紡妯″瀷鍒楄〃/鍒囨崲浣嗕笉鍙戜粯璐?prompt锛夛紱mock Chrome 93銆佺湡瀹炵洿鎺ョ紪杈?23锛坱eammate 鎵ц锛夈€?
- **浠嶆湭鍋?*锛欱evy wasm 鏋勫缓/娴忚鍣ㄥ疄娴嬶紱CI 鍦?GitHub 涓婂疄闄呰繍琛岋紱鏈湴 LLM 鎺ㄧ悊锛堟寜鐢ㄦ埛瑕佹眰浠呮帴鍙ｏ級锛汫ateway/澶氱敤鎴凤紱鎸佷箙鍖栵紱杩愯鏃跺惊鐜笌璧勪骇/鍔ㄧ敾/鐗╃悊/闊抽/UI/缃戠粶/鑴氭湰銆?

## 7. 宸茬煡闄愬埗

- 鐘舵€佸叏鍐呭瓨锛氶噸鍚洖鍒?`--scene` 鍒濆鍦烘櫙锛宺evision/generation/undo/redo/妫€鏌ョ偣/usage 娓呴浂锛涙棤 save/load銆佹鏌ョ偣鍒犻櫎/閲嶅懡鍚嶃€?
- 127.0.0.1銆佹棤閴存潈/鏃?CORS/鏃犲鐢ㄦ埛锛涗笉鑳芥毚闇插叕缃戯紙Gateway 灞?P3锛夈€?
- prompt 闈炴祦寮忥紱apply/undo/redo/restore 鎸侀攣娓叉煋绾?2.7鈥?.8s锛堟敼鍒嗚鲸鐜?apply 绾?5.4s锛? 娆℃覆鏌擄級锛涘墠绔搷浣滀細绛夊緟銆?
- 妯″瀷 readiness 鍙栬嚜鍚姩鏃?env锛堣繍琛屼腑鍔?key 闇€閲嶅惎锛夛紱`--model` 鑷畾涔夋ā鍨嬪悕鏈妫€锛沗?probe=1` 鎵嶈仈缃戙€?
- Node mock 鏃犳覆鏌撳櫒銆佸彧鏈?mock ready锛沵ock 鎵逛粎閽堝 minimal_scene锛涚湡瀹炲悗绔彲浠绘剰鍚堟硶鍦烘櫙銆?
- 娓叉煋鑳藉姏浠嶆渶灏忥細cube/sphere/plane + 鏍囧噯鏉愯川 + 鏂瑰悜鍏?鐐瑰厜 + 閫忚鐩告満锛涙棤璐村浘/IBL/鍚庡鐞?2D/绮掑瓙/鍦板舰锛涙挱鏀炬寜閽彧鏄?before/after 闈欐€佸浘鍒囨崲婕旂ず锛屼笉鏄繍琛屾椂寰幆銆?
- `browser-e2e.mjs` 渚濊禆 v2 褰撳墠閫夋嫨鍣?鏂囨锛屽墠绔啀婕旇繘闇€鍚屾锛涙棫 `KNOWN_ISSUES` 閮ㄥ垎椤逛粛 open锛堥噸澶?map key銆丣SON 搴忓垪寮?struct銆乸er-error 褰掑洜銆佹樉寮?add_material op 绛夛級銆?
- `nx_llm_local::capabilities()` 鏄鍒掑绾︼紱Studio 瀵?interface_only 涓€寰嬫樉绀?false锛圧FC-0005 宸茶鏄庯紝浠?Studio 鐩綍涓哄噯锛夈€?
- 鎻愪氦鍚庝粎浜х墿 swap 澶辫触浼氳繑鍥?500 浣嗙姸鎬佸凡鍓嶈繘锛圧EADME 璇存槑锛夛紱`set generation` 涓嶅彲鐢紙generation 闈炲満鏅瓧娈碉級銆?

## 8. 涓嬩竴姝ワ紙P2-1 璧凤紝瑙?DESIGN_V4 搂8锛?

1. **P2-1 鍙搷浣滄牳蹇?*锛氳繍琛屾椂寰幆锛圥lay/Pause/Step锛? 鐩告満/杈撳叆锛涘満鏅?save/load 涓庢鏌ョ偣鎸佷箙鍖栵紱璇婃柇鏈€灏忛泦锛涙覆鏌撹ˉ寮猴紙璐村浘/鏇村鏉愯川/shadow 璐ㄩ噺绛夛級銆?
2. **P2-2 鍐呭涓庤〃鐜?*锛歡lTF/璐村浘/闊抽/瀛椾綋璧勪骇绠＄嚎锛涘姩鐢伙紙灞炴€?clip锛夛紱闊抽锛涜繍琛屾椂 UI锛?D/VFX銆?
3. **P2-3 琛屼负**锛氳剼鏈?VM銆佺墿鐞嗐€佸鑸?浼犵粺 AI銆乶ative 鏋勫缓銆佸洖鏀撅紱妯″瀷鐩綍/瑙掕壊璺敱/Gateway/鎴愭湰璐︽湰锛汣I 鐪熻窇 + wasm 鏋勫缓瀹炴祴銆?
4. **鏈湴 LLM**锛堝彲閫夐噸鍚級锛氭寜 RFC-0005 鍏堝仛 Q8_0 Qwen2.5-0.5B on shared RenderDevice锛屽啀 Q4_K 绛夈€?

## 9. 浜や粯鏂囦欢绱㈠紩

- 浣跨敤鎸囧崡锛歔`USER_GUIDE.md`](USER_GUIDE.md)锛堟湰娆℃搷浣滄楠?鍔熻兘/闄愬埗/鎺掗殰锛?
- 璁捐锛歔`../design/DESIGN_V4.md`](../design/DESIGN_V4.md)锛堜粨搴撳唴鍓湰锛泈orkspace 鏍逛篃鏈夊悓涓€浠斤級锛孾`../rfcs/0004-studio-operable-api.md`](../rfcs/0004-studio-operable-api.md)锛孾`../rfcs/0005-local-llm-interface.md`](../rfcs/0005-local-llm-interface.md)
- 鍚庣锛歔`../crates/nx_studio_server/README.md`](../crates/nx_studio_server/README.md)
- 鍓嶇锛歔`../apps/studio/README.md`](../apps/studio/README.md)
- 鏈湴鎺ュ彛锛歔`../crates/nx_llm_local/README.md`](../crates/nx_llm_local/README.md)
- 鍚姩鑴氭湰锛歚../start-studio.ps1`銆乣../start-studio.cmd`
- 鎴浘锛歚screenshots/studio-v2-deepseek.png`锛圖SH key 鈫?DeepSeek 妯″紡锛夈€乣screenshots/studio-v2-review.png`锛堝緟瀹℃牳 + 鍥涘尯锛?

## 10. 鎻愪氦

- `014a7b6` P2: Studio v2 real backend 鈥?/api/scene, direct-edit ops with expected_generation, redo, checkpoint/restore, models/model, usage; resolution-change diff (94 tests, smoke 171, E2E 58, live 38)
- `5925690` P2: Studio v2 operable UI + Node mock 鈥?Scene panel direct edits, history/checkpoints, model picker, usage, dynamic copy (mock smoke 141)
- `937380b` P2: DESIGN_V4 companion RFCs (Studio v2 API, local LLM interface), user guide + P2 report, screenshots; CI covers nx_llm_local
- `3c4a5fd` P2: nx_llm_local interface stub (interface-only, untested by design) + one-command Studio launcher with DSH key loader
- `DESIGN_V4.md` exists at the workspace root and as a committed copy at `engine/docs/design/DESIGN_V4.md`; the two RFCs and this report are committed.
