//! # `nx_llm_local` — local LLM runtime **interface** (interface-only placeholder)
//!
//! This crate reserves the integration surface for the engine's own local LLM
//! runtime. **The runtime itself is not implemented yet**: no tokenizer, KV
//! cache, sampler or quantized matmul kernels are wired, and — per the current
//! phase decision — local inference is not tested here.
//!
//! What *is* here:
//! * [`LocalProvider`] implements [`ProviderAdapter`], so the rest of the LLM
//!   layer (model list, probe, future router/catalog) can treat local models
//!   as a normal provider.
//! * [`default_models`] is the planned local model catalogue (ids shared with
//!   the Studio `local/*` entries, which are shown as `interface_only`).
//! * [`LocalProvider::chat_stream`] fails fast with a structured
//!   [`ErrorCode::UnsupportedCapability`] error. It never silently falls back
//!   to a remote provider or fakes a response.
//! * [`inspect_model_file`] is a small metadata-only bridge to `nx_gguf`, to
//!   prove the file-format foundation is usable before the runtime exists.
//!
//! The future implementation path (see `README.md` and
//! `docs/rfcs/0005-local-llm-interface.md`):
//! tokenizer + chat template → tensor upload/KV cache → quantized WGSL kernels
//! on Bevy's shared `RenderDevice` (`nx_llm_compute` spike) → sampler/loop →
//! streaming into this same [`ProviderAdapter`] interface.
//!
//! If you need local inference **today**, run an OpenAI-compatible server
//! (Ollama / vLLM / llama.cpp server) and use
//! `nx_llm_provider_openai::OpenAiCompatProvider`, or use DeepSeek via the
//! `deepseek` profile of the same adapter.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::path::Path;

use async_trait::async_trait;
use nx_llm_api::{
    ChatRequest, ChatStream, ErrorCode, LlmError, ModelCapabilities, ModelInfo, ProviderAdapter,
    StructuredSupport, ToolSupport,
};

/// Provider id used for the engine's own wgpu local runtime.
pub const PROVIDER_ID: &str = "local-wgpu";

/// Current state of the local runtime implementation.
///
/// Kept as an enum so a future runtime can add states without changing the
/// interface shape. At this stage only [`LocalRuntimeStatus::InterfaceOnly`]
/// exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LocalRuntimeStatus {
    /// The provider/catalogue/API surface exists; inference is not implemented
    /// and has not been tested.
    InterfaceOnly,
}

impl LocalRuntimeStatus {
    /// Stable lowercase tag for JSON/Studio display.
    pub fn as_str(self) -> &'static str {
        match self {
            LocalRuntimeStatus::InterfaceOnly => "interface_only",
        }
    }
}

impl std::fmt::Display for LocalRuntimeStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One local model that the runtime is planned to serve.
///
/// This is metadata only: no weights are bundled or downloaded. Paths and
/// context sizes must ultimately come from the GGUF file itself; the hints
/// here are for operators/UI.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalModelSpec {
    /// Stable catalogue id shared with Studio (`local/<name>`).
    pub id: String,
    /// Human readable name.
    pub display_name: String,
    /// Model family / architecture (for example `qwen2`).
    pub family: String,
    /// Planned quantization, e.g. `Q4_K_M` or `Q8_0`.
    pub quantization: String,
    /// Approximate parameter count, e.g. `0.5B`.
    pub params: String,
    /// Planned context window, if known. `None` means "read from GGUF metadata".
    pub context_window: Option<u32>,
    /// Planned maximum output tokens.
    pub max_output_tokens: Option<u32>,
    /// Suggested GGUF file name to place in the model cache directory.
    pub file_name_hint: String,
    /// Implementation notes / caveats shown to operators.
    pub notes: String,
}

impl LocalModelSpec {
    /// Declared capabilities of the planned runtime for this model.
    ///
    /// These describe the interface contract the runtime will satisfy; they do
    /// **not** mean inference currently works. `chat_stream` returns
    /// `UnsupportedCapability` in this phase.
    pub fn capabilities(&self) -> ModelCapabilities {
        ModelCapabilities {
            context_window: self.context_window,
            max_output_tokens: self.max_output_tokens,
            streaming: true,
            tools: ToolSupport::PromptedFallback,
            structured_output: StructuredSupport::Grammar,
            ..Default::default()
        }
    }

    /// Serialise this catalogue entry as an [`nx_llm_api::ModelInfo`].
    pub fn to_model_info(&self) -> ModelInfo {
        ModelInfo {
            id: self.id.clone(),
            provider: PROVIDER_ID.to_string(),
            display_name: Some(self.display_name.clone()),
            capabilities: self.capabilities(),
            pricing: None,
            raw: Some(serde_json::json!({
                "status": LocalRuntimeStatus::InterfaceOnly.as_str(),
                "runtime": "not_implemented",
                "family": self.family,
                "quantization": self.quantization,
                "params": self.params,
                "file_name_hint": self.file_name_hint,
                "notes": self.notes,
            })),
        }
    }
}

/// Planned local model catalogue (interface only — no runtime yet).
///
/// Ids match the Studio `local/*` model entries. They are deliberately kept
/// out of the default provider selection until a runtime is implemented.
pub fn default_models() -> Vec<LocalModelSpec> {
    vec![
        LocalModelSpec {
            id: "local/qwen2.5-0.5b-instruct".to_string(),
            display_name: "Qwen2.5-0.5B Instruct · Q4_K_M (local, interface only)".to_string(),
            family: "qwen2".to_string(),
            quantization: "Q4_K_M".to_string(),
            params: "0.5B".to_string(),
            context_window: Some(32_768),
            max_output_tokens: Some(2_048),
            file_name_hint: "qwen2.5-0.5b-instruct-q4_k_m.gguf".to_string(),
            notes: "Small tool-capable baseline. Q4_K_M needs Q4_K/Q6_K kernels (not yet in nx_gguf); the official Q8_0 file is an easier first target.".to_string(),
        },
        LocalModelSpec {
            id: "local/deepseek-r1-distill-qwen-1.5b".to_string(),
            display_name: "DeepSeek-R1-Distill-Qwen-1.5B · Q4_K_M (local, interface only)"
                .to_string(),
            family: "qwen2".to_string(),
            quantization: "Q4_K_M".to_string(),
            params: "1.5B".to_string(),
            context_window: None,
            max_output_tokens: Some(4_096),
            file_name_hint: "DeepSeek-R1-Distill-Qwen-1.5B-Q4_K_M.gguf".to_string(),
            notes: "Reasoning-distill candidate. Context length should be read from GGUF metadata; reasoning streaming and grammar-constrained decoding are planned interface capabilities, not implemented.".to_string(),
        },
    ]
}

/// The local provider surface.
///
/// In this phase it is a stub: it lists the planned models and fails
/// `chat_stream` with a clear structured error. The type and trait
/// implementation are the "interface left in place" for the future wgpu
/// runtime; swapping in the implementation must not change callers.
#[derive(Clone, Debug)]
pub struct LocalProvider {
    models: Vec<LocalModelSpec>,
    status: LocalRuntimeStatus,
}

impl Default for LocalProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl LocalProvider {
    /// Create the default local provider with the planned model catalogue.
    pub fn new() -> Self {
        Self::with_models(default_models())
    }

    /// Create a provider with a custom catalogue (for future model packs/tests).
    pub fn with_models(models: Vec<LocalModelSpec>) -> Self {
        Self {
            models,
            status: LocalRuntimeStatus::InterfaceOnly,
        }
    }

    /// Current implementation status.
    pub fn status(&self) -> LocalRuntimeStatus {
        self.status
    }

    /// Planned model catalogue.
    pub fn models(&self) -> &[LocalModelSpec] {
        &self.models
    }

    /// Find a catalogue entry by full id (`local/...`) or bare model name.
    pub fn find(&self, model: &str) -> Option<&LocalModelSpec> {
        let bare = model.strip_prefix("local/").unwrap_or(model);
        self.models
            .iter()
            .find(|entry| entry.id == model)
            .or_else(|| {
                self.models.iter().find(|entry| {
                    entry.id.strip_prefix("local/").unwrap_or(&entry.id) == bare
                })
            })
    }

    /// Structured "not implemented yet" error used by `chat_stream`.
    pub fn not_implemented(&self, model: &str) -> LlmError {
        LlmError::new(
            ErrorCode::UnsupportedCapability,
            format!(
                "local wgpu LLM runtime is interface-only in this phase; model `{model}` cannot be served yet. \
                 The tokenizer, KV cache, sampler and quantized WGSL kernels are not implemented or tested. \
                 Use DeepSeek via the `deepseek` provider, or an OpenAI-compatible local server (Ollama/vLLM/llama.cpp) \
                 through nx_llm_provider_openai."
            ),
        )
        .with_provider(PROVIDER_ID)
        .with_retryable(false)
        .with_raw(serde_json::json!({
            "reason": "interface_only",
            "model": model,
            "runtime_status": self.status.as_str(),
        }))
    }
}

#[async_trait(?Send)]
impl ProviderAdapter for LocalProvider {
    fn id(&self) -> &str {
        PROVIDER_ID
    }

    async fn chat_stream(&self, request: ChatRequest) -> Result<ChatStream, LlmError> {
        Err(self.not_implemented(&request.model))
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, LlmError> {
        Ok(self
            .models
            .iter()
            .map(LocalModelSpec::to_model_info)
            .collect())
    }

    async fn probe(&self, model: &str) -> Result<ModelCapabilities, LlmError> {
        self.find(model)
            .map(LocalModelSpec::capabilities)
            .ok_or_else(|| {
                LlmError::new(
                    ErrorCode::NotFound,
                    format!("unknown local model: {model}"),
                )
                .with_provider(PROVIDER_ID)
            })
    }
}

/// Metadata-only result of inspecting a GGUF file via `nx_gguf`.
///
/// This proves the model-file layer is reachable from the local-provider
/// interface; it does not imply the runtime can execute the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalModelFile {
    /// File path that was inspected.
    pub path: String,
    /// Architecture string from `general.architecture` (e.g. `qwen2`).
    pub architecture: String,
    /// Optional model name from `general.name`.
    pub name: Option<String>,
    /// Context length from the architecture metadata.
    pub context_length: u32,
    /// Embedding width.
    pub embedding_length: u32,
    /// Transformer block count.
    pub block_count: u32,
    /// Number of tensors in the file.
    pub tensor_count: usize,
}

/// Inspect a GGUF file with `nx_gguf` (metadata only; no weights loaded for
/// inference and no kernels run).
pub fn inspect_model_file(path: impl AsRef<Path>) -> Result<LocalModelFile, String> {
    let path = path.as_ref();
    let gguf = nx_gguf::Gguf::open(path).map_err(|error| error.to_string())?;
    let model = gguf.model().map_err(|error| error.to_string())?;
    let name = model.name().map_err(|error| error.to_string())?.map(str::to_owned);
    let context_length = model.context_length().map_err(|error| error.to_string())?;
    let embedding_length = model
        .embedding_length()
        .map_err(|error| error.to_string())?;
    let block_count = model.block_count().map_err(|error| error.to_string())?;
    Ok(LocalModelFile {
        path: path.display().to_string(),
        architecture: model.architecture().to_string(),
        name,
        context_length,
        embedding_length,
        block_count,
        tensor_count: gguf.tensor_infos().len(),
    })
}
