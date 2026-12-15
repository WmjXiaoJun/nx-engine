//! Helpers for model hyperparameters (`general.architecture`-prefixed keys) and tokenizer
//! metadata.
//!
//! GGUF stores transformer hyperparameters under keys prefixed by the architecture name from
//! `general.architecture`, e.g. `llama.context_length`, `qwen2.attention.head_count`. This
//! module provides:
//!
//! * [`ModelMetadata`]: raw access by suffix (`u32("context_length")`), named accessors for
//!   the common keys, and [`ModelMetadata::hyperparams`] which resolves defaults and
//!   validates consistency into a [`ModelHyperparams`] value.
//! * [`TokenizerMetadata`]: raw and typed access to `tokenizer.ggml.*` (tokens, scores,
//!   token types, merges, special token ids) and `tokenizer.chat_template`. No tokenizer
//!   algorithm is implemented here; token strings are exposed as raw bytes and as UTF-8
//!   `&str`s.
//!
//! The named accessors are architecture-agnostic: they use whatever prefix
//! `general.architecture` contains, so `llama`, `qwen2`, `qwen3`, `gemma2`, `phi3`, ... work
//! as long as the model follows the standard key names. [`ModelMetadata::hyperparams`]
//! targets transformer-style models (LLaMA-family layouts); architectures without attention
//! (e.g. Mamba, RWKV) can still use the raw accessors.

use crate::error::{Error, ErrorKind, Result};
use crate::value::{GgufString, Metadata, Value, ValueType};

/// Default `{arch}.rope.freq_base` used by [`ModelMetadata::hyperparams`] when the key is
/// absent (the llama.cpp default).
pub const DEFAULT_ROPE_FREQ_BASE: f32 = 10_000.0;

const ARCHITECTURE_KEY: &str = "general.architecture";
const GENERAL_NAME_KEY: &str = "general.name";

/// Resolved transformer hyperparameters, with defaults applied and consistency checked.
///
/// Produced by [`ModelMetadata::hyperparams`]. Defaults follow llama.cpp:
///
/// * `head_count_kv` → `head_count` when `attention.head_count_kv` is absent;
/// * `key_length` → `embedding_length / head_count` when `attention.key_length` is absent;
/// * `value_length` → `key_length` when `attention.value_length` is absent;
/// * `rope_dimension_count` → `key_length` when `rope.dimension_count` is absent;
/// * `rope_freq_base` → 10000.0 when `rope.freq_base` is absent.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelHyperparams {
    /// `general.architecture` (e.g. `"llama"`, `"qwen2"`).
    pub architecture: String,
    /// `{arch}.context_length` (training context length in tokens).
    pub context_length: u32,
    /// `{arch}.embedding_length` (`n_embd`).
    pub embedding_length: u32,
    /// `{arch}.block_count` (number of transformer blocks).
    pub block_count: u32,
    /// `{arch}.feed_forward_length` (`n_ff`), if present.
    pub feed_forward_length: Option<u32>,
    /// `{arch}.attention.head_count` (`n_head`).
    pub head_count: u32,
    /// `{arch}.attention.head_count_kv` (`n_head_kv`), defaulting to `head_count`.
    pub head_count_kv: u32,
    /// Per-head key dimension (`{arch}.attention.key_length` or `embedding_length / head_count`).
    pub key_length: u32,
    /// Per-head value dimension (`{arch}.attention.value_length` or `key_length`).
    pub value_length: u32,
    /// Number of rotary dimensions (`{arch}.rope.dimension_count` or `key_length`).
    pub rope_dimension_count: u32,
    /// RoPE base frequency (`{arch}.rope.freq_base` or [`DEFAULT_ROPE_FREQ_BASE`]).
    pub rope_freq_base: f32,
    /// `{arch}.attention.layer_norm_rms_epsilon`, if present (LLaMA-style RMSNorm).
    pub rms_norm_epsilon: Option<f32>,
    /// `{arch}.attention.layer_norm_epsilon`, if present (GPT-style LayerNorm).
    pub layer_norm_epsilon: Option<f32>,
    /// `{arch}.expert_count`, if present (MoE models).
    pub expert_count: Option<u32>,
    /// `{arch}.expert_used_count`, if present (MoE models).
    pub expert_used_count: Option<u32>,
}

/// Architecture-aware view over the metadata of a model file.
///
/// Obtained from [`crate::Gguf::model`]. Holds only a reference to the metadata table, so it
/// is cheap to create. The generic accessors (`u32`, `f32`, `str`, ...) take the key
/// *without* the architecture prefix, e.g. `model.u32("context_length")` reads
/// `llama.context_length` for a `llama` model. [`ModelMetadata::metadata`] and
/// [`ModelMetadata::raw`] remain available for everything else.
#[derive(Debug, Clone, Copy)]
pub struct ModelMetadata<'a> {
    metadata: &'a Metadata,
    architecture: &'a str,
}

impl<'a> ModelMetadata<'a> {
    pub(crate) fn new(metadata: &'a Metadata) -> Result<Self> {
        let key = ARCHITECTURE_KEY;
        if metadata.get(key).is_none() {
            return Err(Error::new(ErrorKind::MissingMetadata).with_key(key));
        }
        let architecture = metadata.get_str(key)?;
        if architecture.is_empty() {
            return Err(
                Error::new(ErrorKind::InconsistentMetadata {
                    detail: "general.architecture must not be empty".to_owned(),
                })
                .with_key(key),
            );
        }
        Ok(Self {
            metadata,
            architecture,
        })
    }

    /// The metadata table this view was created from.
    pub fn metadata(&self) -> &'a Metadata {
        self.metadata
    }

    /// The value of `general.architecture` (e.g. `"llama"`, `"qwen2"`).
    pub fn architecture(&self) -> &'a str {
        self.architecture
    }

    /// The full metadata key for an architecture-prefixed suffix,
    /// e.g. `"llama.context_length"` for suffix `"context_length"`.
    pub fn arch_key(&self, suffix: &str) -> String {
        format!("{}.{suffix}", self.architecture)
    }

    /// Looks up an architecture-prefixed key, returning `None` if absent.
    pub fn raw(&self, suffix: &str) -> Option<&'a Value> {
        self.metadata.get(&self.arch_key(suffix))
    }

    /// Reads an architecture-prefixed integer as `u64` (any integer width is accepted).
    pub fn u64(&self, suffix: &str) -> Result<u64> {
        self.metadata.get_u64(&self.arch_key(suffix))
    }

    /// Reads an architecture-prefixed integer as `u32` (any integer width is accepted, then
    /// range-checked).
    pub fn u32(&self, suffix: &str) -> Result<u32> {
        self.metadata.get_u32(&self.arch_key(suffix))
    }

    /// Reads an architecture-prefixed `FLOAT32`/`FLOAT64` as `f32`.
    pub fn f32(&self, suffix: &str) -> Result<f32> {
        self.metadata.get_f32(&self.arch_key(suffix))
    }

    /// Reads an architecture-prefixed `BOOL`.
    pub fn bool(&self, suffix: &str) -> Result<bool> {
        self.metadata.get_bool(&self.arch_key(suffix))
    }

    /// Reads an architecture-prefixed `STRING` as `&str`.
    pub fn str(&self, suffix: &str) -> Result<&'a str> {
        self.metadata.get_str(&self.arch_key(suffix))
    }

    fn opt_u32(&self, suffix: &str) -> Result<Option<u32>> {
        let key = self.arch_key(suffix);
        if self.metadata.get(&key).is_none() {
            return Ok(None);
        }
        self.metadata.get_u32(&key).map(Some)
    }

    fn opt_f32(&self, suffix: &str) -> Result<Option<f32>> {
        let key = self.arch_key(suffix);
        if self.metadata.get(&key).is_none() {
            return Ok(None);
        }
        self.metadata.get_f32(&key).map(Some)
    }

    fn opt_str(&self, suffix: &str) -> Result<Option<&'a str>> {
        let key = self.arch_key(suffix);
        if self.metadata.get(&key).is_none() {
            return Ok(None);
        }
        self.metadata.get_str(&key).map(Some)
    }

    /// `general.name`, if present.
    pub fn name(&self) -> Result<Option<&'a str>> {
        if self.metadata.get(GENERAL_NAME_KEY).is_none() {
            return Ok(None);
        }
        self.metadata.get_str(GENERAL_NAME_KEY).map(Some)
    }

    /// `{arch}.context_length`.
    pub fn context_length(&self) -> Result<u32> {
        self.u32("context_length")
    }

    /// `{arch}.embedding_length` (`n_embd`).
    pub fn embedding_length(&self) -> Result<u32> {
        self.u32("embedding_length")
    }

    /// `{arch}.block_count` (number of transformer blocks).
    pub fn block_count(&self) -> Result<u32> {
        self.u32("block_count")
    }

    /// `{arch}.feed_forward_length` (`n_ff`), if present.
    pub fn feed_forward_length(&self) -> Result<Option<u32>> {
        self.opt_u32("feed_forward_length")
    }

    /// `{arch}.attention.head_count` (`n_head`).
    pub fn attention_head_count(&self) -> Result<u32> {
        self.u32("attention.head_count")
    }

    /// `{arch}.attention.head_count_kv` (`n_head_kv`), if present; defaults to
    /// [`ModelMetadata::attention_head_count`] in [`ModelMetadata::hyperparams`].
    pub fn attention_head_count_kv(&self) -> Result<Option<u32>> {
        self.opt_u32("attention.head_count_kv")
    }

    /// `{arch}.attention.key_length` (`d_k`), if present.
    pub fn attention_key_length(&self) -> Result<Option<u32>> {
        self.opt_u32("attention.key_length")
    }

    /// `{arch}.attention.value_length` (`d_v`), if present.
    pub fn attention_value_length(&self) -> Result<Option<u32>> {
        self.opt_u32("attention.value_length")
    }

    /// `{arch}.rope.dimension_count`, if present.
    pub fn rope_dimension_count(&self) -> Result<Option<u32>> {
        self.opt_u32("rope.dimension_count")
    }

    /// `{arch}.rope.freq_base`, if present.
    pub fn rope_freq_base(&self) -> Result<Option<f32>> {
        self.opt_f32("rope.freq_base")
    }

    /// `{arch}.attention.layer_norm_rms_epsilon`, if present.
    pub fn rms_norm_epsilon(&self) -> Result<Option<f32>> {
        self.opt_f32("attention.layer_norm_rms_epsilon")
    }

    /// `{arch}.attention.layer_norm_epsilon`, if present.
    pub fn layer_norm_epsilon(&self) -> Result<Option<f32>> {
        self.opt_f32("attention.layer_norm_epsilon")
    }

    /// `{arch}.expert_count`, if present (MoE models).
    pub fn expert_count(&self) -> Result<Option<u32>> {
        self.opt_u32("expert_count")
    }

    /// `{arch}.expert_used_count`, if present (MoE models).
    pub fn expert_used_count(&self) -> Result<Option<u32>> {
        self.opt_u32("expert_used_count")
    }

    /// `{arch}.tensor_data_layout`, if present (e.g. `"reference"`).
    pub fn tensor_data_layout(&self) -> Result<Option<&'a str>> {
        self.opt_str("tensor_data_layout")
    }

    /// Resolves the common transformer hyperparameters into a [`ModelHyperparams`].
    ///
    /// Required keys: `context_length`, `embedding_length`, `block_count`,
    /// `attention.head_count`. Everything else is optional and receives the documented
    /// default. Errors:
    ///
    /// * [`ErrorKind::MissingMetadata`] (with the full prefixed key) if a required key is
    ///   absent;
    /// * [`ErrorKind::TypeMismatch`] / [`ErrorKind::ValueOutOfRange`] if a key has the wrong
    ///   type;
    /// * [`ErrorKind::InconsistentMetadata`] for zero/negative dimensions, a non-divisible
    ///   `embedding_length / head_count`, or `head_count` not divisible by `head_count_kv`.
    pub fn hyperparams(&self) -> Result<ModelHyperparams> {
        let context_length = self.context_length()?;
        let embedding_length = self.embedding_length()?;
        let block_count = self.block_count()?;
        let head_count = self.attention_head_count()?;

        if context_length == 0 {
            return Err(self.inconsistent("context_length", "context_length must be greater than zero"));
        }
        if embedding_length == 0 {
            return Err(self.inconsistent(
                "embedding_length",
                "embedding_length must be greater than zero",
            ));
        }
        if block_count == 0 {
            return Err(self.inconsistent("block_count", "block_count must be greater than zero"));
        }
        if head_count == 0 {
            return Err(self.inconsistent(
                "attention.head_count",
                "attention.head_count must be greater than zero",
            ));
        }

        let head_count_kv = self.attention_head_count_kv()?.unwrap_or(head_count);
        if head_count_kv == 0 {
            return Err(self.inconsistent(
                "attention.head_count_kv",
                "attention.head_count_kv must be greater than zero",
            ));
        }
        if !head_count.is_multiple_of(head_count_kv) {
            return Err(self.inconsistent(
                "attention.head_count_kv",
                format!(
                    "attention.head_count ({head_count}) must be divisible by attention.head_count_kv ({head_count_kv})"
                ),
            ));
        }

        let key_length = match self.attention_key_length()? {
            Some(key_length) => {
                if key_length == 0 {
                    return Err(self.inconsistent(
                        "attention.key_length",
                        "attention.key_length must be greater than zero",
                    ));
                }
                key_length
            }
            None => {
                if !embedding_length.is_multiple_of(head_count) {
                    return Err(self.inconsistent(
                        "attention.key_length",
                        format!(
                            "embedding_length ({embedding_length}) is not divisible by attention.head_count ({head_count}); set attention.key_length explicitly"
                        ),
                    ));
                }
                embedding_length / head_count
            }
        };

        let value_length = match self.attention_value_length()? {
            Some(value_length) => {
                if value_length == 0 {
                    return Err(self.inconsistent(
                        "attention.value_length",
                        "attention.value_length must be greater than zero",
                    ));
                }
                value_length
            }
            None => key_length,
        };

        let rope_dimension_count = match self.rope_dimension_count()? {
            Some(count) => {
                if count == 0 {
                    return Err(self.inconsistent(
                        "rope.dimension_count",
                        "rope.dimension_count must be greater than zero",
                    ));
                }
                if count > key_length {
                    return Err(self.inconsistent(
                        "rope.dimension_count",
                        format!(
                            "rope.dimension_count ({count}) must not exceed key_length ({key_length})"
                        ),
                    ));
                }
                count
            }
            None => key_length,
        };

        let rope_freq_base = self.rope_freq_base()?.unwrap_or(DEFAULT_ROPE_FREQ_BASE);
        if !rope_freq_base.is_finite() || rope_freq_base <= 0.0 {
            return Err(self.inconsistent(
                "rope.freq_base",
                format!("rope.freq_base ({rope_freq_base}) must be finite and greater than zero"),
            ));
        }

        let feed_forward_length = self.feed_forward_length()?;
        if feed_forward_length == Some(0) {
            return Err(self.inconsistent(
                "feed_forward_length",
                "feed_forward_length must be greater than zero when present",
            ));
        }

        let rms_norm_epsilon = self.rms_norm_epsilon()?;
        let layer_norm_epsilon = self.layer_norm_epsilon()?;
        let expert_count = self.expert_count()?;
        let expert_used_count = self.expert_used_count()?;

        Ok(ModelHyperparams {
            architecture: self.architecture.to_owned(),
            context_length,
            embedding_length,
            block_count,
            feed_forward_length,
            head_count,
            head_count_kv,
            key_length,
            value_length,
            rope_dimension_count,
            rope_freq_base,
            rms_norm_epsilon,
            layer_norm_epsilon,
            expert_count,
            expert_used_count,
        })
    }

    fn inconsistent(&self, suffix: &str, detail: impl Into<String>) -> Error {
        Error::new(ErrorKind::InconsistentMetadata {
            detail: detail.into(),
        })
        .with_key(self.arch_key(suffix))
    }
}

/// Access to tokenizer-related metadata (`tokenizer.ggml.*` and `tokenizer.chat_template`).
///
/// Obtained from [`crate::Gguf::tokenizer`]; holds only a reference to the metadata table.
/// No tokenization algorithm is implemented: this view exposes the vocabulary and
/// configuration exactly as stored so a tokenizer layer can be built on top.
///
/// Token strings are available both as raw bytes ([`TokenizerMetadata::tokens_raw`]) and as
/// UTF-8 `&str`s ([`TokenizerMetadata::tokens`]); the former never fails on non-UTF-8 bytes,
/// while the latter reports the offending token index. Tokenizer arrays are not validated
/// against each other (e.g. `scores.len() == tokens.len()` is the caller's concern).
#[derive(Debug, Clone, Copy)]
pub struct TokenizerMetadata<'a> {
    metadata: &'a Metadata,
}

impl<'a> TokenizerMetadata<'a> {
    pub(crate) fn new(metadata: &'a Metadata) -> Self {
        Self { metadata }
    }

    /// The metadata table this view was created from.
    pub fn metadata(&self) -> &'a Metadata {
        self.metadata
    }

    /// Looks up an exact metadata key (e.g. `"tokenizer.chat_template"` or
    /// `"tokenizer.huggingface.json"`).
    pub fn raw(&self, key: &str) -> Option<&'a Value> {
        self.metadata.get(key)
    }

    /// Looks up `tokenizer.ggml.{suffix}` (e.g. `"add_bos_token"`, `"pre"`).
    pub fn ggml(&self, suffix: &str) -> Option<&'a Value> {
        self.metadata.get(&format!("tokenizer.ggml.{suffix}"))
    }

    fn opt_string(&self, key: &str) -> Result<Option<&'a str>> {
        if self.metadata.get(key).is_none() {
            return Ok(None);
        }
        self.metadata.get_str(key).map(Some)
    }

    fn opt_u32(&self, suffix: &str) -> Result<Option<u32>> {
        let key = format!("tokenizer.ggml.{suffix}");
        if self.metadata.get(&key).is_none() {
            return Ok(None);
        }
        self.metadata.get_u32(&key).map(Some)
    }

    fn opt_string_array(&self, key: &str) -> Result<Option<Vec<&'a str>>> {
        if self.metadata.get(key).is_none() {
            return Ok(None);
        }
        self.metadata.get_string_array(key).map(Some)
    }

    fn opt_f32_array(&self, key: &str) -> Result<Option<Vec<f32>>> {
        if self.metadata.get(key).is_none() {
            return Ok(None);
        }
        self.metadata.get_f32_array(key).map(Some)
    }

    fn opt_i32_array(&self, key: &str) -> Result<Option<Vec<i32>>> {
        if self.metadata.get(key).is_none() {
            return Ok(None);
        }
        self.metadata.get_i32_array(key).map(Some)
    }

    fn tokens_array(&self) -> Result<&'a crate::value::Array> {
        const KEY: &str = "tokenizer.ggml.tokens";
        let array = self.metadata.get_array(KEY)?;
        if array.element_type() != ValueType::String {
            return Err(Error::new(ErrorKind::ArrayElementTypeMismatch {
                expected: "string",
                found: array.element_type(),
            })
            .with_key(KEY));
        }
        Ok(array)
    }

    /// `tokenizer.ggml.model` (e.g. `"llama"`, `"gpt2"`), if present.
    pub fn model(&self) -> Result<Option<&'a str>> {
        self.opt_string("tokenizer.ggml.model")
    }

    /// The vocabulary as raw [`GgufString`]s (`tokenizer.ggml.tokens`).
    ///
    /// Fails with [`ErrorKind::MissingMetadata`] if the key is absent; non-UTF-8 token bytes
    /// are returned as-is.
    pub fn tokens_raw(&self) -> Result<Vec<&'a GgufString>> {
        const KEY: &str = "tokenizer.ggml.tokens";
        let array = self.tokens_array()?;
        let mut out = Vec::with_capacity(array.len());
        for (index, value) in array.iter().enumerate() {
            match value {
                Value::String(string) => out.push(string),
                other => {
                    return Err(Error::new(ErrorKind::TypeMismatch {
                        expected: "string",
                        found: other.value_type().name(),
                    })
                    .with_key(KEY)
                    .with_index(index));
                }
            }
        }
        Ok(out)
    }

    /// The vocabulary as UTF-8 `&str`s (`tokenizer.ggml.tokens`).
    ///
    /// Fails with [`ErrorKind::InvalidUtf8`] (and the token index) if a token is not valid
    /// UTF-8; use [`TokenizerMetadata::tokens_raw`] for raw bytes.
    pub fn tokens(&self) -> Result<Vec<&'a str>> {
        const KEY: &str = "tokenizer.ggml.tokens";
        let raw = self.tokens_raw()?;
        let mut out = Vec::with_capacity(raw.len());
        for (index, token) in raw.iter().enumerate() {
            match token.as_str() {
                Some(text) => out.push(text),
                None => {
                    return Err(Error::new(ErrorKind::InvalidUtf8 {
                        what: "token string",
                    })
                    .with_key(KEY)
                    .with_index(index));
                }
            }
        }
        Ok(out)
    }

    /// Number of tokens in `tokenizer.ggml.tokens` (fails if the key is absent).
    pub fn token_count(&self) -> Result<usize> {
        Ok(self.tokens_array()?.len())
    }

    /// Per-token scores (`tokenizer.ggml.scores`), if present.
    pub fn scores(&self) -> Result<Option<Vec<f32>>> {
        self.opt_f32_array("tokenizer.ggml.scores")
    }

    /// Per-token types (`tokenizer.ggml.token_type`), if present.
    ///
    /// Values follow llama.cpp: 1 = normal, 2 = unknown, 3 = control, 4 = user defined,
    /// 5 = unused, 6 = byte.
    pub fn token_types(&self) -> Result<Option<Vec<i32>>> {
        self.opt_i32_array("tokenizer.ggml.token_type")
    }

    /// BPE merges (`tokenizer.ggml.merges`), if present.
    pub fn merges(&self) -> Result<Option<Vec<&'a str>>> {
        self.opt_string_array("tokenizer.ggml.merges")
    }

    /// Added tokens (`tokenizer.ggml.added_tokens`), if present.
    pub fn added_tokens(&self) -> Result<Option<Vec<&'a str>>> {
        self.opt_string_array("tokenizer.ggml.added_tokens")
    }

    /// `tokenizer.ggml.bos_token_id`, if present.
    pub fn bos_token_id(&self) -> Result<Option<u32>> {
        self.opt_u32("bos_token_id")
    }

    /// `tokenizer.ggml.eos_token_id`, if present.
    pub fn eos_token_id(&self) -> Result<Option<u32>> {
        self.opt_u32("eos_token_id")
    }

    /// `tokenizer.ggml.unknown_token_id`, if present.
    pub fn unknown_token_id(&self) -> Result<Option<u32>> {
        self.opt_u32("unknown_token_id")
    }

    /// `tokenizer.ggml.separator_token_id` (or the `seperator` spelling used by llama.cpp),
    /// if present.
    pub fn separator_token_id(&self) -> Result<Option<u32>> {
        // llama.cpp's constants use the historical typo `seperator_token_id`; the GGUF spec
        // says `separator_token_id`. Accept either.
        if let Some(value) = self.opt_u32("separator_token_id")? {
            return Ok(Some(value));
        }
        self.opt_u32("seperator_token_id")
    }

    /// `tokenizer.ggml.padding_token_id`, if present.
    pub fn padding_token_id(&self) -> Result<Option<u32>> {
        self.opt_u32("padding_token_id")
    }

    /// `tokenizer.ggml.mask_token_id`, if present.
    pub fn mask_token_id(&self) -> Result<Option<u32>> {
        self.opt_u32("mask_token_id")
    }

    /// `tokenizer.chat_template` (Jinja template), if present.
    pub fn chat_template(&self) -> Result<Option<&'a str>> {
        self.opt_string("tokenizer.chat_template")
    }
}
