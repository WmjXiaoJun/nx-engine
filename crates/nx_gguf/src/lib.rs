//! `nx_gguf` is a small, dependency-free, pure-Rust reader for GGUF v2 and v3 model files.
//!
//! It is the file-format foundation for the engine's local LLM runtime: the header, the
//! metadata table and the tensor directory are parsed eagerly, while tensor data is read on
//! demand from the underlying `Read + Seek` source (a [`std::fs::File`], a
//! [`std::io::Cursor`], ...). Opening a multi-gigabyte model therefore never loads the whole
//! file into memory, and reading one tensor only allocates that tensor.
//!
//! # What is supported
//!
//! * GGUF **v2 and v3**, little-endian. v1 and big-endian files are rejected with a
//!   structured error.
//! * All metadata value types: `UINT8`, `INT8`, `UINT16`, `INT16`, `UINT32`, `INT32`,
//!   `FLOAT32`, `BOOL`, `STRING`, `ARRAY` (including nested arrays), `UINT64`, `INT64`,
//!   `FLOAT64`.
//! * Tensor infos: name, dimensions (GGUF order: `dims[0]` is the fastest-varying dimension,
//!   i.e. `ne[0]`), ggml type and data offset. Validation covers alignment, bounds, duplicate
//!   names, overlapping data ranges, malformed dimensions and block divisibility.
//! * On-demand tensor access: [`Gguf::read_tensor_raw`] returns the raw (possibly quantized)
//!   bytes; [`Gguf::read_tensor_f32`] dequantizes to `f32` for `F32`, `F16`, `Q4_0` and
//!   `Q8_0` tensors. Other known ggml types (e.g. `Q4_K`, `Q6_K`) can be inspected and read
//!   as raw bytes, but are not dequantized yet.
//! * Helpers for `general.architecture`-prefixed hyperparameters ([`ModelMetadata`],
//!   [`ModelHyperparams`]) and raw access to tokenizer metadata ([`TokenizerMetadata`]).
//!
//! # What is intentionally not here
//!
//! * Quantized formats beyond `Q4_0`/`Q8_0` (K-quants, IQ-quants, ...): no dequantization.
//! * A BPE/SentencePiece tokenizer, chat templates, sampling and KV cache.
//! * Writing GGUF files, and big-endian files.
//! * `mmap`: tensor data is read with `Read + Seek` on demand. Callers that want zero-copy
//!   mapping can use the exposed offsets ([`TensorInfo::absolute_offset`]).
//!
//! # Example
//!
//! ```no_run
//! use nx_gguf::{Gguf, Result};
//!
//! fn main() -> Result<()> {
//!     let mut gguf = Gguf::open("stories15M-q4_0.gguf")?;
//!
//!     let model = gguf.model()?;
//!     println!(
//!         "{} ({}): {} layers, {} dims, {} heads",
//!         model.name()?.unwrap_or("<unnamed>"),
//!         model.architecture(),
//!         model.block_count()?,
//!         model.embedding_length()?,
//!         model.attention_head_count()?,
//!     );
//!
//!     let tokenizer = gguf.tokenizer();
//!     println!("vocab: {} tokens", tokenizer.token_count()?);
//!
//!     for info in gguf.tensor_infos() {
//!         println!(
//!             "{}: {:?} {:?} ({} bytes)",
//!             info.name, info.ggml_type, info.dims, info.byte_len
//!         );
//!     }
//!
//!     // Raw quantized bytes (e.g. to upload to a GPU) or dequantized `f32` values.
//!     let _raw = gguf.read_tensor_raw("token_embd.weight")?;
//!     let _weights = gguf.read_tensor_f32("token_embd.weight")?;
//!     Ok(())
//! }
//! ```
//!
//! # Errors and limits
//!
//! Every error is an [`Error`] carrying a structured [`ErrorKind`] plus optional context
//! (file offset, tensor name, metadata key, array index); see [`Error`]. Untrusted input is
//! defended against with the public `MAX_*` limits and with bounds checks before any
//! allocation. Oversized payloads are rejected instead of crashing or reading the whole
//! file.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod dequant;
pub mod error;
pub mod ggml;
mod gguf;
pub mod model;
mod parser;
pub mod value;

pub use dequant::{
    Q4_0_BLOCK_BYTES, Q8_0_BLOCK_BYTES, QK4_0, QK8_0, dequantize, dequantize_f16, dequantize_f32,
    dequantize_q4_0, dequantize_q8_0, f16_to_f32,
};
pub use error::{Error, ErrorKind, Result};
pub use ggml::{DEQUANTIZABLE_GGML_TYPES, GgmlType};
pub use gguf::{Gguf, TensorInfo};
pub use model::{DEFAULT_ROPE_FREQ_BASE, ModelHyperparams, ModelMetadata, TokenizerMetadata};
pub use value::{Array, GgufString, Metadata, Value, ValueType};

/// The four bytes at the start of every GGUF file: `GGUF` (`0x47 0x47 0x55 0x46`).
pub const GGUF_MAGIC: [u8; 4] = *b"GGUF";

/// GGUF versions understood by this crate (v1 used 32-bit counts and is not supported).
pub const SUPPORTED_VERSIONS: [u32; 2] = [2, 3];

/// Default `general.alignment` when the key is absent, in bytes.
pub const DEFAULT_ALIGNMENT: u64 = 32;

/// Maximum number of tensor dimensions accepted per tensor (`GGML_MAX_DIMS`).
pub const MAX_DIMS: u32 = 4;

/// Maximum `tensor_count` accepted from the header.
pub const MAX_TENSORS: u64 = 1 << 20;

/// Maximum `metadata_kv_count` accepted from the header.
pub const MAX_METADATA_KV: u64 = 1 << 20;

/// Maximum metadata key length, in bytes (the GGUF spec requires at most `2^16 - 1`).
pub const MAX_METADATA_KEY_BYTES: u64 = 65_535;

/// Maximum tensor name length, in bytes.
///
/// The spec says tensor names are at most 64 bytes; this reader is deliberately more lenient
/// so that unusual community models still load, while still bounding the allocation.
pub const MAX_TENSOR_NAME_BYTES: u64 = 256;

/// Maximum length of a single metadata string value, in bytes (64 MiB).
pub const MAX_STRING_BYTES: u64 = 64 << 20;

/// Maximum number of elements in a single metadata array.
pub const MAX_ARRAY_ELEMENTS: u64 = 4 << 20;

/// Maximum nesting depth of metadata arrays.
pub const MAX_ARRAY_DEPTH: u32 = 32;

/// Maximum accepted value of `general.alignment`, in bytes (1 MiB).
pub const MAX_ALIGNMENT: u64 = 1 << 20;
