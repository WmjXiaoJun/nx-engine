//! Model catalog, readiness and current-selection helpers for Studio v2.
//!
//! `/api/models` exposes a static builtin catalog (offline, deterministic):
//!
//! * `mock` — the offline streaming mock planner, always `ready`;
//! * `deepseek/deepseek-flash` and `deepseek/deepseek-v4-pro` — `ready` when
//!   `DEEPSEEK_API_KEY` was present at startup, otherwise `not_configured`
//!   with a `reason`;
//! * `local/qwen2.5-0.5b-instruct` and
//!   `local/deepseek-r1-distill-qwen-1.5b` — `interface_only` placeholders for
//!   the local wgpu runtime (not implemented, not tested; explicitly out of
//!   scope for now).
//!
//! `GET /api/models?probe=1` additionally calls the DeepSeek provider's
//! `list_models()` (6 s timeout) and merges any discovered model ids into the
//! list as `ready` entries. The default response never touches the network.
//!
//! `POST /api/model` only accepts `status == "ready"` entries; switching never
//! touches the scene, revision, generation, undo/redo or checkpoints.

use std::time::Duration;

use nx_llm_api::ProviderAdapter;
use serde_json::{json, Value};

use crate::config::{Config, ProviderMode, SensitiveKey};
pub use crate::config::ModelInfo;
use crate::error::StudioError;
use crate::mock_provider::MOCK_MODEL_ID;

/// Model id of the offline mock planner.
pub const MOCK_ID: &str = "mock";
/// Provider id for DeepSeek entries.
pub const DEEPSEEK_PROVIDER: &str = "deepseek";
/// Provider id for the local (interface-only) placeholders.
pub const LOCAL_PROVIDER: &str = "local-wgpu";

/// Status: selectable now.
pub const STATUS_READY: &str = "ready";
/// Status: needs `DEEPSEEK_API_KEY` at startup.
pub const STATUS_NOT_CONFIGURED: &str = "not_configured";
/// Status: local runtime is an interface-only placeholder.
pub const STATUS_INTERFACE_ONLY: &str = "interface_only";

const DEEPSEEK_STATIC_MODELS: [(&str, &str); 2] = [
    ("deepseek-flash", "DeepSeek Flash"),
    ("deepseek-v4-pro", "DeepSeek V4 Pro"),
];
const LOCAL_MODELS: [(&str, &str); 2] = [
    ("qwen2.5-0.5b-instruct", "Qwen2.5 0.5B Instruct (local)"),
    (
        "deepseek-r1-distill-qwen-1.5b",
        "DeepSeek R1 Distill Qwen 1.5B (local)",
    ),
];

const DEEPSEEK_NOT_CONFIGURED_REASON: &str =
    "未设置 DEEPSEEK_API_KEY（进程环境变量）；设置后启动服务器即可使用该模型（运行中设置 env 需重启生效）。";
const LOCAL_REASON: &str =
    "本地运行时仅接口占位（local-wgpu）：tokenizer/权重加载/推理内核/调度尚未实现，也未测试（用户明确本地暂不做测试）；当前不可切换。";

/// Timeout for the optional `GET /api/models?probe=1` provider `/models` call.
const PROBE_TIMEOUT: Duration = Duration::from_secs(6);

/// Advisory capability flags reported per model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelCapabilities {
    /// Provider streams responses / tool-call deltas.
    pub streaming: bool,
    /// Provider supports native tool calling.
    pub tools: bool,
    /// Provider supports constrained structured output (json_schema).
    pub structured_output: bool,
    /// Provider exposes reasoning/thinking content or budget controls.
    pub reasoning: bool,
}

impl ModelCapabilities {
    fn text(streaming: bool, tools: bool) -> Self {
        Self {
            streaming,
            tools,
            structured_output: false,
            reasoning: false,
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "streaming": self.streaming,
            "tools": self.tools,
            "structured_output": self.structured_output,
            "reasoning": self.reasoning,
        })
    }
}

/// One catalog entry.
#[derive(Clone, Debug)]
pub struct ModelEntry {
    /// Stable catalog id (`mock`, `deepseek/deepseek-flash`, `local/...`).
    pub id: String,
    /// Provider id (`mock`, `deepseek`, `local-wgpu`).
    pub provider: String,
    /// Provider-native model id (or the mock model id).
    pub model: String,
    /// Human-facing display name.
    pub display_name: Option<String>,
    /// `ready` | `not_configured` | `interface_only`.
    pub status: String,
    /// Why the model is not selectable (absent when ready).
    pub reason: Option<String>,
    /// Advisory capabilities.
    pub capabilities: ModelCapabilities,
}

impl ModelEntry {
    /// Shape used in the `models` array of `/api/models`.
    pub fn to_json(&self) -> Value {
        let mut map = serde_json::Map::new();
        map.insert("id".to_string(), json!(self.id));
        map.insert("provider".to_string(), json!(self.provider));
        map.insert("model".to_string(), json!(self.model));
        if let Some(display_name) = &self.display_name {
            map.insert("display_name".to_string(), json!(display_name));
        }
        map.insert("status".to_string(), json!(self.status));
        if let Some(reason) = &self.reason {
            map.insert("reason".to_string(), json!(reason));
        }
        map.insert("capabilities".to_string(), self.capabilities.to_json());
        Value::Object(map)
    }

    /// Shape used in the `current` object of `/api/models`.
    pub fn current_json(&self) -> Value {
        let mut map = serde_json::Map::new();
        map.insert("id".to_string(), json!(self.id));
        map.insert("provider".to_string(), json!(self.provider));
        map.insert("model".to_string(), json!(self.model));
        if let Some(display_name) = &self.display_name {
            map.insert("display_name".to_string(), json!(display_name));
        }
        map.insert("status".to_string(), json!(self.status));
        Value::Object(map)
    }
}

/// Builds the builtin catalog for the current configuration.
///
/// In live mode (`DEEPSEEK_API_KEY` set at startup) the DeepSeek entries are
/// `ready`; otherwise `not_configured`. The local placeholders are always
/// `interface_only`. A non-default `--model` / `NX_DEEPSEEK_MODEL` is appended
/// as an extra DeepSeek entry so it can be listed and re-selected.
pub fn catalog(config: &Config) -> Vec<ModelEntry> {
    let mut entries = Vec::new();
    entries.push(ModelEntry {
        id: MOCK_ID.to_string(),
        provider: "mock".to_string(),
        model: MOCK_MODEL_ID.to_string(),
        display_name: Some("Offline Mock Planner".to_string()),
        status: STATUS_READY.to_string(),
        reason: None,
        capabilities: ModelCapabilities::text(true, true),
    });

    let key_ready = config.deepseek_key().is_some();
    let mut seen = Vec::new();
    for (model, display_name) in DEEPSEEK_STATIC_MODELS {
        seen.push(model.to_string());
        entries.push(deepseek_entry(model, display_name, key_ready));
    }
    let custom = config.model.trim();
    if !custom.is_empty() && !seen.iter().any(|known| known == custom) {
        entries.push(deepseek_entry(custom, custom, key_ready));
    }

    for (model, display_name) in LOCAL_MODELS {
        entries.push(ModelEntry {
            id: format!("local/{model}"),
            provider: LOCAL_PROVIDER.to_string(),
            model: model.to_string(),
            display_name: Some(display_name.to_string()),
            status: STATUS_INTERFACE_ONLY.to_string(),
            reason: Some(LOCAL_REASON.to_string()),
            capabilities: ModelCapabilities::text(false, false),
        });
    }
    entries
}

fn deepseek_entry(model: &str, display_name: &str, key_ready: bool) -> ModelEntry {
    ModelEntry {
        id: format!("{DEEPSEEK_PROVIDER}/{model}"),
        provider: DEEPSEEK_PROVIDER.to_string(),
        model: model.to_string(),
        display_name: Some(display_name.to_string()),
        status: if key_ready {
            STATUS_READY.to_string()
        } else {
            STATUS_NOT_CONFIGURED.to_string()
        },
        reason: if key_ready {
            None
        } else {
            Some(DEEPSEEK_NOT_CONFIGURED_REASON.to_string())
        },
        capabilities: ModelCapabilities {
            streaming: true,
            tools: true,
            structured_output: false,
            reasoning: model == "deepseek-v4-pro",
        },
    }
}

/// Finds an entry by id.
pub fn find<'a>(entries: &'a [ModelEntry], id: &str) -> Option<&'a ModelEntry> {
    entries.iter().find(|entry| entry.id == id)
}

/// The default model id for a configuration: `deepseek/<model>` when a key was
/// configured at startup, otherwise `mock`.
pub fn default_model_id(config: &Config) -> String {
    if config.is_live() {
        format!("{DEEPSEEK_PROVIDER}/{}", config.model.trim())
    } else {
        MOCK_ID.to_string()
    }
}

/// Builds the `/api/models` response from an explicit entry list.
pub fn response_from(config: &Config, current_id: &str, entries: &[ModelEntry]) -> Value {
    let catalog_entries = if entries.iter().any(|entry| entry.id == current_id) {
        None
    } else {
        Some(catalog(config))
    };
    let current = find(entries, current_id)
        .or_else(|| catalog_entries.as_deref().and_then(|all| find(all, current_id)))
        .or_else(|| entries.first());
    let current_json = current
        .map(ModelEntry::current_json)
        .unwrap_or(Value::Null);
    json!({
        "current": current_json,
        "models": entries.iter().map(ModelEntry::to_json).collect::<Vec<_>>(),
    })
}

/// Builds the default `/api/models` response (static catalog, no network).
pub fn response(config: &Config, current_id: &str) -> Value {
    response_from(config, current_id, &catalog(config))
}

/// Validates a switch request and returns the provider selection to use.
///
/// * unknown id → `404 E_MODEL_NOT_FOUND`;
/// * non-ready entry (DeepSeek without key, local placeholders) →
///   `409 E_MODEL_NOT_READY` with `model`, `status`, `reason` extras;
/// * `mock` → [`ProviderMode::Mock`], `deepseek/<model>` → DeepSeek with the
///   startup key.
pub fn selection_for(config: &Config, id: &str) -> Result<(ProviderMode, String), StudioError> {
    let entries = catalog(config);
    let Some(entry) = find(&entries, id) else {
        return Err(StudioError::model_not_found(
            id,
            &entries.iter().map(|entry| entry.id.clone()).collect::<Vec<_>>(),
        ));
    };
    if entry.status != STATUS_READY {
        return Err(StudioError::model_not_ready(
            &entry.id,
            &entry.status,
            entry.reason.as_deref(),
        ));
    }
    match entry.provider.as_str() {
        "mock" => Ok((ProviderMode::Mock, MOCK_MODEL_ID.to_string())),
        DEEPSEEK_PROVIDER => match config.deepseek_key() {
            Some(key) => Ok((
                ProviderMode::DeepSeek {
                    api_key: SensitiveKey::new(key),
                },
                entry.model.clone(),
            )),
            None => Err(StudioError::model_not_ready(
                &entry.id,
                STATUS_NOT_CONFIGURED,
                Some(DEEPSEEK_NOT_CONFIGURED_REASON),
            )),
        },
        _ => Err(StudioError::model_not_ready(
            &entry.id,
            &entry.status,
            Some("该 provider 仅为接口占位，尚未实现，当前不可切换。"),
        )),
    }
}

/// Current model facts for `/api/state` → `model` and prompt responses.
pub fn model_info(config: &Config, current_id: &str) -> ModelInfo {
    let entries = catalog(config);
    let entry = find(&entries, current_id).cloned().unwrap_or_else(|| {
        entries
            .first()
            .cloned()
            .expect("the model catalog always contains the mock entry")
    });
    match entry.provider.as_str() {
        DEEPSEEK_PROVIDER => ModelInfo {
            id: entry.id.clone(),
            provider: DEEPSEEK_PROVIDER.to_string(),
            model: entry.model.clone(),
            mode: "live".to_string(),
            label: "DeepSeek".to_string(),
            note: format!(
                "已设置 DEEPSEEK_API_KEY：通过 OpenAiCompatProvider::deepseek 调用真实模型 {}；密钥只在进程内存中用于请求，不写入日志/文件、不回显。",
                entry.model
            ),
        },
        LOCAL_PROVIDER => ModelInfo {
            id: entry.id.clone(),
            provider: LOCAL_PROVIDER.to_string(),
            model: entry.model.clone(),
            mode: STATUS_INTERFACE_ONLY.to_string(),
            label: "Local LLM (interface only)".to_string(),
            note: LOCAL_REASON.to_string(),
        },
        _ => ModelInfo {
            id: MOCK_ID.to_string(),
            provider: "mock".to_string(),
            model: MOCK_MODEL_ID.to_string(),
            mode: "mock".to_string(),
            label: "Offline Mock Planner".to_string(),
            note: format!(
                "未设置 DEEPSEEK_API_KEY：使用离线 mock 规划器，流式发出内置 warm_light 演示批（{}）；不调用真实 LLM，不产生费用。",
                crate::config::WARM_BATCH_LABEL
            ),
        },
    }
}

/// Provider label used in error messages for a selection.
pub fn provider_label(mode: &ProviderMode) -> &'static str {
    match mode {
        ProviderMode::Mock => "mock",
        ProviderMode::DeepSeek { .. } => DEEPSEEK_PROVIDER,
    }
}

/// Merges provider-discovered entries into a catalog, returning every
/// discovered id (for the `probe.discovered` summary).
pub fn merge_discovered(entries: &mut Vec<ModelEntry>, discovered: Vec<ModelEntry>) -> Vec<String> {
    let mut ids = Vec::new();
    for entry in discovered {
        ids.push(entry.id.clone());
        if !entries.iter().any(|existing| existing.id == entry.id) {
            entries.push(entry);
        }
    }
    ids
}

/// Optional live probe: calls the DeepSeek provider's `list_models()` and maps
/// the result to ready catalog entries. Never called by default.
pub fn probe(config: &Config) -> Result<Vec<ModelEntry>, String> {
    let Some(key) = config.deepseek_key() else {
        return Err("未设置 DEEPSEEK_API_KEY，跳过 provider /models 探测".to_string());
    };
    let provider = nx_llm_provider_openai::OpenAiCompatProvider::deepseek(key)
        .map_err(|error| format!("无法初始化 DeepSeek provider：{error}"))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("无法创建 Tokio runtime：{error}"))?;
    let result = runtime.block_on(async {
        tokio::time::timeout(PROBE_TIMEOUT, provider.list_models()).await
    });
    match result {
        Ok(Ok(models)) => Ok(models
            .into_iter()
            .filter(|model| !model.id.trim().is_empty())
            .map(|model| ModelEntry {
                id: format!("{DEEPSEEK_PROVIDER}/{}", model.id),
                provider: DEEPSEEK_PROVIDER.to_string(),
                model: model.id,
                display_name: None,
                status: STATUS_READY.to_string(),
                reason: None,
                capabilities: ModelCapabilities::text(true, true),
            })
            .collect()),
        Ok(Err(error)) => {
            let message = error.message.chars().take(300).collect::<String>();
            Err(format!("provider /models 失败：{message}"))
        }
        Err(_) => Err(format!(
            "provider /models 超时（{}s）",
            PROBE_TIMEOUT.as_secs()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{parse_cli, CliParse, EnvInputs};

    fn config_with(env: EnvInputs, args: &[&str]) -> Config {
        let args: Vec<String> = args.iter().map(|item| item.to_string()).collect();
        match parse_cli(&args, &env).expect("config parses") {
            CliParse::Run(config) => config,
            CliParse::Help => panic!("unexpected help"),
        }
    }

    fn live_env() -> EnvInputs {
        EnvInputs {
            deepseek_api_key: Some("sk-test-only".to_string()),
            ..Default::default()
        }
    }

    fn live_config() -> Config {
        config_with(live_env(), &[])
    }

    fn ids(entries: &[ModelEntry]) -> Vec<String> {
        entries.iter().map(|entry| entry.id.clone()).collect()
    }

    #[test]
    fn mock_mode_catalog_has_required_entries_and_readiness() {
        let config = config_with(EnvInputs::default(), &[]);
        let entries = catalog(&config);
        assert_eq!(
            ids(&entries),
            vec![
                "mock",
                "deepseek/deepseek-flash",
                "deepseek/deepseek-v4-pro",
                "local/qwen2.5-0.5b-instruct",
                "local/deepseek-r1-distill-qwen-1.5b",
            ]
        );
        assert_eq!(default_model_id(&config), "mock");

        let mock = find(&entries, "mock").expect("mock entry");
        assert_eq!(mock.provider, "mock");
        assert_eq!(mock.model, MOCK_MODEL_ID);
        assert_eq!(mock.status, STATUS_READY);
        assert!(mock.reason.is_none());
        assert!(mock.capabilities.streaming && mock.capabilities.tools);

        for id in ["deepseek/deepseek-flash", "deepseek/deepseek-v4-pro"] {
            let entry = find(&entries, id).expect("deepseek entry");
            assert_eq!(entry.provider, "deepseek");
            assert_eq!(entry.status, STATUS_NOT_CONFIGURED);
            assert!(entry.reason.as_deref().unwrap_or("").contains("DEEPSEEK_API_KEY"));
            assert!(entry.capabilities.streaming && entry.capabilities.tools);
        }
        assert!(find(&entries, "deepseek/deepseek-v4-pro").unwrap().capabilities.reasoning);
        assert!(!find(&entries, "deepseek/deepseek-flash").unwrap().capabilities.reasoning);

        for id in ["local/qwen2.5-0.5b-instruct", "local/deepseek-r1-distill-qwen-1.5b"] {
            let entry = find(&entries, id).expect("local entry");
            assert_eq!(entry.provider, "local-wgpu");
            assert_eq!(entry.status, STATUS_INTERFACE_ONLY);
            let reason = entry.reason.as_deref().unwrap_or("");
            assert!(reason.contains("接口占位"), "reason: {reason}");
            assert!(reason.contains("未测试"), "reason: {reason}");
            assert!(!entry.capabilities.streaming && !entry.capabilities.tools);
        }
    }

    #[test]
    fn live_mode_marks_deepseek_ready_and_prefers_deepseek_flash_by_default() {
        let config = config_with(live_env(), &[]);
        let entries = catalog(&config);
        assert_eq!(default_model_id(&config), "deepseek/deepseek-flash");
        for id in ["deepseek/deepseek-flash", "deepseek/deepseek-v4-pro"] {
            let entry = find(&entries, id).expect("deepseek entry");
            assert_eq!(entry.status, STATUS_READY);
            assert!(entry.reason.is_none());
        }
        assert_eq!(find(&entries, "mock").unwrap().status, STATUS_READY);
        assert_eq!(
            find(&entries, "local/qwen2.5-0.5b-instruct").unwrap().status,
            STATUS_INTERFACE_ONLY
        );

        let response = response(&config, &default_model_id(&config));
        assert_eq!(response["current"]["id"], "deepseek/deepseek-flash");
        assert_eq!(response["current"]["provider"], "deepseek");
        assert_eq!(response["current"]["model"], "deepseek-flash");
        assert_eq!(response["current"]["status"], "ready");
        assert_eq!(response["current"]["display_name"], "DeepSeek Flash");
        assert_eq!(response["models"].as_array().map(Vec::len), Some(5));
    }

    #[test]
    fn custom_model_flag_is_listed_and_selected_by_default() {
        let config = config_with(live_env(), &["--model", "deepseek-chat"]);
        assert_eq!(default_model_id(&config), "deepseek/deepseek-chat");
        let entries = catalog(&config);
        let custom = find(&entries, "deepseek/deepseek-chat").expect("custom entry");
        assert_eq!(custom.model, "deepseek-chat");
        assert_eq!(custom.status, STATUS_READY);
        assert_eq!(find(&entries, "deepseek/deepseek-flash").unwrap().status, STATUS_READY);
        let response = response(&config, &default_model_id(&config));
        assert_eq!(response["current"]["id"], "deepseek/deepseek-chat");
        assert_eq!(response["models"].as_array().map(Vec::len), Some(6));

        // Without a key the custom entry is listed but not selectable.
        let mock_config = config_with(EnvInputs::default(), &["--model", "deepseek-chat"]);
        let entries = catalog(&mock_config);
        assert_eq!(find(&entries, "deepseek/deepseek-chat").unwrap().status, STATUS_NOT_CONFIGURED);
        assert_eq!(default_model_id(&mock_config), "mock");
    }

    #[test]
    fn selection_for_ready_mock_and_deepseek_entries() {
        let mock_config = config_with(EnvInputs::default(), &[]);
        let (mode, model) = selection_for(&mock_config, "mock").expect("mock is ready");
        assert!(matches!(mode, ProviderMode::Mock));
        assert_eq!(model, MOCK_MODEL_ID);

        let live_config = config_with(live_env(), &[]);
        let (mode, model) = selection_for(&live_config, "deepseek/deepseek-v4-pro").expect("deepseek ready");
        assert!(matches!(mode, ProviderMode::DeepSeek { .. }));
        assert_eq!(model, "deepseek-v4-pro");
        let (mode, model) = selection_for(&live_config, "mock").expect("mock ready in live mode");
        assert!(matches!(mode, ProviderMode::Mock));
        assert_eq!(model, MOCK_MODEL_ID);
    }

    #[test]
    fn selection_for_not_ready_and_unknown_entries_is_structured() {
        let mock_config = config_with(EnvInputs::default(), &[]);

        let error = selection_for(&mock_config, "deepseek/deepseek-flash").unwrap_err();
        assert_eq!(error.status, 409);
        assert_eq!(error.code, "E_MODEL_NOT_READY");
        let body = error.to_json();
        assert_eq!(body["model"], "deepseek/deepseek-flash");
        assert_eq!(body["status"], "not_configured");
        assert!(body["reason"].as_str().unwrap_or("").contains("DEEPSEEK_API_KEY"));
        assert!(body["hint"].as_str().is_some());

        let error = selection_for(&mock_config, "local/qwen2.5-0.5b-instruct").unwrap_err();
        assert_eq!(error.status, 409);
        assert_eq!(error.code, "E_MODEL_NOT_READY");
        let body = error.to_json();
        assert_eq!(body["status"], "interface_only");
        assert!(body["reason"].as_str().unwrap_or("").contains("接口占位"));

        let error = selection_for(&live_config(), "local/deepseek-r1-distill-qwen-1.5b").unwrap_err();
        assert_eq!(error.status, 409);
        assert_eq!(error.code, "E_MODEL_NOT_READY");

        let error = selection_for(&mock_config, "nope/nothing").unwrap_err();
        assert_eq!(error.status, 404);
        assert_eq!(error.code, "E_MODEL_NOT_FOUND");
        let body = error.to_json();
        assert_eq!(body["model"], "nope/nothing");
        assert!(body["hint"].as_str().unwrap_or("").contains("mock"));
    }

    #[test]
    fn model_info_reflects_the_selected_entry() {
        let mock_config = config_with(EnvInputs::default(), &[]);
        let info = model_info(&mock_config, "mock");
        assert_eq!(info.id, "mock");
        assert_eq!(info.provider, "mock");
        assert_eq!(info.model, MOCK_MODEL_ID);
        assert_eq!(info.mode, "mock");
        assert!(info.note.contains("warm_light_batch.json"));

        let live_config = config_with(live_env(), &[]);
        let info = model_info(&live_config, "deepseek/deepseek-v4-pro");
        assert_eq!(info.id, "deepseek/deepseek-v4-pro");
        assert_eq!(info.provider, "deepseek");
        assert_eq!(info.model, "deepseek-v4-pro");
        assert_eq!(info.mode, "live");
        assert!(info.note.contains("DEEPSEEK_API_KEY"));
        assert!(!info.note.contains("sk-test-only"), "note must never contain the key");

        // Unknown ids fall back to the first catalog entry (mock) instead of panicking.
        let info = model_info(&live_config, "does/not-exist");
        assert_eq!(info.provider, "mock");
    }

    #[test]
    fn probe_without_key_fails_fast_without_network() {
        let config = config_with(EnvInputs::default(), &[]);
        let error = probe(&config).unwrap_err();
        assert!(error.contains("DEEPSEEK_API_KEY"), "error: {error}");
    }

    #[test]
    fn merge_discovered_appends_only_unknown_ids() {
        let config = config_with(EnvInputs::default(), &[]);
        let mut entries = catalog(&config);
        let before = entries.len();
        let discovered = vec![
            ModelEntry {
                id: "deepseek/deepseek-flash".to_string(),
                provider: "deepseek".to_string(),
                model: "deepseek-flash".to_string(),
                display_name: None,
                status: STATUS_READY.to_string(),
                reason: None,
                capabilities: ModelCapabilities::text(true, true),
            },
            ModelEntry {
                id: "deepseek/deepseek-chat".to_string(),
                provider: "deepseek".to_string(),
                model: "deepseek-chat".to_string(),
                display_name: None,
                status: STATUS_READY.to_string(),
                reason: None,
                capabilities: ModelCapabilities::text(true, true),
            },
        ];
        let ids = merge_discovered(&mut entries, discovered);
        assert_eq!(ids, vec!["deepseek/deepseek-flash", "deepseek/deepseek-chat"]);
        assert_eq!(entries.len(), before + 1);
        assert_eq!(find(&entries, "deepseek/deepseek-chat").unwrap().status, STATUS_READY);
        // The static entry keeps its builtin display name.
        assert_eq!(
            find(&entries, "deepseek/deepseek-flash").unwrap().display_name.as_deref(),
            Some("DeepSeek Flash")
        );
    }

    #[test]
    fn provider_label_matches_mode() {
        assert_eq!(provider_label(&ProviderMode::Mock), "mock");
        assert_eq!(
            provider_label(&ProviderMode::DeepSeek {
                api_key: SensitiveKey::new("sk-test")
            }),
            "deepseek"
        );
    }
}
