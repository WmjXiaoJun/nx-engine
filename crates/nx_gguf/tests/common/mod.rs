//! Shared helpers for the integration tests: an **independent** synthetic GGUF writer.
//!
//! This encoder is written directly from the GGUF specification and deliberately shares no
//! encoding code with `nx_gguf`, so the tests cross-check the reader against a separate
//! implementation of the on-disk layout. Values are emitted little-endian.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

pub const MAGIC: [u8; 4] = *b"GGUF";
pub const DEFAULT_ALIGNMENT: u64 = 32;

/// A raw metadata value for the builder. `Raw` allows malformed type codes or payloads.
#[derive(Clone, Debug)]
pub enum Val {
    U8(u8),
    I8(i8),
    U16(u16),
    I16(i16),
    U32(u32),
    I32(i32),
    F32(f32),
    Bool(bool),
    /// Raw (possibly non-UTF-8) string bytes.
    Str(Vec<u8>),
    /// Array with explicit element type code and element payloads.
    Array { element_type: u32, items: Vec<Val> },
    U64(u64),
    I64(i64),
    F64(f64),
    /// Arbitrary type code plus already-encoded payload bytes (for malformed inputs).
    Raw { type_code: u32, payload: Vec<u8> },
}

impl Val {
    pub fn str(value: &str) -> Self {
        Val::Str(value.as_bytes().to_vec())
    }

    pub fn bytes(value: &[u8]) -> Self {
        Val::Str(value.to_vec())
    }

    pub fn strings(items: &[&str]) -> Self {
        Val::Array {
            element_type: 8,
            items: items.iter().map(|item| Val::str(item)).collect(),
        }
    }

    pub fn u32s(items: &[u32]) -> Self {
        Val::Array {
            element_type: 4,
            items: items.iter().map(|&item| Val::U32(item)).collect(),
        }
    }

    pub fn i32s(items: &[i32]) -> Self {
        Val::Array {
            element_type: 5,
            items: items.iter().map(|&item| Val::I32(item)).collect(),
        }
    }

    pub fn u64s(items: &[u64]) -> Self {
        Val::Array {
            element_type: 10,
            items: items.iter().map(|&item| Val::U64(item)).collect(),
        }
    }

    pub fn f32s(items: &[f32]) -> Self {
        Val::Array {
            element_type: 6,
            items: items.iter().map(|&item| Val::F32(item)).collect(),
        }
    }

    /// Array of arrays; each nested array carries its own element type in its payload.
    pub fn nested(items: Vec<Val>) -> Self {
        Val::Array {
            element_type: 9,
            items,
        }
    }

    pub fn type_code(&self) -> u32 {
        match self {
            Val::U8(_) => 0,
            Val::I8(_) => 1,
            Val::U16(_) => 2,
            Val::I16(_) => 3,
            Val::U32(_) => 4,
            Val::I32(_) => 5,
            Val::F32(_) => 6,
            Val::Bool(_) => 7,
            Val::Str(_) => 8,
            Val::Array { .. } => 9,
            Val::U64(_) => 10,
            Val::I64(_) => 11,
            Val::F64(_) => 12,
            Val::Raw { type_code, .. } => *type_code,
        }
    }
}

/// Writes the payload of `val` (no type code; arrays write their count + element type).
pub fn write_payload(out: &mut Vec<u8>, val: &Val) {
    match val {
        Val::U8(value) => out.push(*value),
        Val::I8(value) => out.push(*value as u8),
        Val::U16(value) => out.extend_from_slice(&value.to_le_bytes()),
        Val::I16(value) => out.extend_from_slice(&value.to_le_bytes()),
        Val::U32(value) => out.extend_from_slice(&value.to_le_bytes()),
        Val::I32(value) => out.extend_from_slice(&value.to_le_bytes()),
        Val::F32(value) => out.extend_from_slice(&value.to_le_bytes()),
        Val::Bool(value) => out.push(u8::from(*value)),
        Val::Str(bytes) => {
            out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
            out.extend_from_slice(bytes);
        }
        Val::Array {
            element_type,
            items,
        } => {
            // GGUF array payload on disk: element type (u32) first, then count (u64).
            out.extend_from_slice(&element_type.to_le_bytes());
            out.extend_from_slice(&(items.len() as u64).to_le_bytes());
            for item in items {
                write_payload(out, item);
            }
        }
        Val::U64(value) => out.extend_from_slice(&value.to_le_bytes()),
        Val::I64(value) => out.extend_from_slice(&value.to_le_bytes()),
        Val::F64(value) => out.extend_from_slice(&value.to_le_bytes()),
        Val::Raw { payload, .. } => out.extend_from_slice(payload),
    }
}

/// One tensor to write: name bytes, dimensions, ggml type, payload and optional overrides.
#[derive(Clone, Debug)]
pub struct TensorSpec {
    pub name: Vec<u8>,
    pub dims: Vec<u64>,
    pub ggml_type: u32,
    pub data: Vec<u8>,
    /// Written instead of `dims.len()` when set (to test invalid dimension counts).
    pub n_dims_override: Option<u32>,
    /// Written instead of the natural aligned offset when set (for bad-offset tests).
    pub offset_override: Option<u64>,
}

impl TensorSpec {
    pub fn new(name: &str, dims: &[u64], ggml_type: u32, data: Vec<u8>) -> Self {
        Self {
            name: name.as_bytes().to_vec(),
            dims: dims.to_vec(),
            ggml_type,
            data,
            n_dims_override: None,
            offset_override: None,
        }
    }

    pub fn raw_name(mut self, name: &[u8]) -> Self {
        self.name = name.to_vec();
        self
    }

    pub fn n_dims_override(mut self, n_dims: u32) -> Self {
        self.n_dims_override = Some(n_dims);
        self
    }

    pub fn offset_override(mut self, offset: u64) -> Self {
        self.offset_override = Some(offset);
        self
    }
}

/// Builder for a complete synthetic GGUF file.
#[derive(Clone, Debug)]
pub struct Builder {
    pub version: u32,
    pub tensor_count_override: Option<u64>,
    pub metadata_count_override: Option<u64>,
    pub metadata: Vec<(Vec<u8>, Val)>,
    pub tensors: Vec<TensorSpec>,
    /// Layout alignment used for tensor offsets and the data section start.
    pub alignment: u64,
    /// Value written for `general.alignment`; `None` means the key is omitted (parser default).
    pub alignment_key: Option<Val>,
    pub trailing: Vec<u8>,
}

impl Builder {
    pub fn new() -> Self {
        Self {
            version: 3,
            tensor_count_override: None,
            metadata_count_override: None,
            metadata: Vec::new(),
            tensors: Vec::new(),
            alignment: DEFAULT_ALIGNMENT,
            alignment_key: None,
            trailing: Vec::new(),
        }
    }

    pub fn version(mut self, version: u32) -> Self {
        self.version = version;
        self
    }

    /// Sets the layout alignment and writes a matching `general.alignment` key.
    pub fn alignment(mut self, alignment: u64) -> Self {
        self.alignment = alignment;
        self.alignment_key = Some(Val::U32(u32::try_from(alignment).expect("alignment fits u32")));
        self
    }

    /// Writes an explicit `general.alignment` value without changing the layout.
    pub fn alignment_key(mut self, value: Val) -> Self {
        self.alignment_key = Some(value);
        self
    }

    pub fn meta(mut self, key: &str, value: Val) -> Self {
        self.metadata.push((key.as_bytes().to_vec(), value));
        self
    }

    pub fn meta_raw(mut self, key: &[u8], value: Val) -> Self {
        self.metadata.push((key.to_vec(), value));
        self
    }

    /// Adds `key`, replacing an existing entry with the same key (useful for overriding a
    /// base model's metadata without creating a duplicate).
    pub fn set_meta(mut self, key: &str, value: Val) -> Self {
        let key_bytes = key.as_bytes();
        if let Some(entry) = self
            .metadata
            .iter_mut()
            .find(|(existing, _)| existing.as_slice() == key_bytes)
        {
            entry.1 = value;
        } else {
            self.metadata.push((key_bytes.to_vec(), value));
        }
        self
    }

    /// Like [`Builder::set_meta`] but with raw key bytes.
    pub fn set_meta_raw(mut self, key: &[u8], value: Val) -> Self {
        if let Some(entry) = self
            .metadata
            .iter_mut()
            .find(|(existing, _)| existing.as_slice() == key)
        {
            entry.1 = value;
        } else {
            self.metadata.push((key.to_vec(), value));
        }
        self
    }

    pub fn tensor(mut self, spec: TensorSpec) -> Self {
        self.tensors.push(spec);
        self
    }

    pub fn trailing(mut self, bytes: &[u8]) -> Self {
        self.trailing = bytes.to_vec();
        self
    }

    pub fn tensor_count_override(mut self, count: u64) -> Self {
        self.tensor_count_override = Some(count);
        self
    }

    pub fn metadata_count_override(mut self, count: u64) -> Self {
        self.metadata_count_override = Some(count);
        self
    }

    fn natural_offsets(&self) -> Vec<u64> {
        let mut offsets = Vec::with_capacity(self.tensors.len());
        let mut current: u64 = 0;
        for tensor in &self.tensors {
            current = align_up(current, self.alignment);
            offsets.push(current);
            current += tensor.data.len() as u64;
        }
        offsets
    }

    pub fn build(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&self.version.to_le_bytes());

        let mut metadata = self.metadata.clone();
        if let Some(value) = &self.alignment_key {
            metadata.push((b"general.alignment".to_vec(), value.clone()));
        }
        let tensor_count = self.tensor_count_override.unwrap_or(self.tensors.len() as u64);
        let metadata_count = self
            .metadata_count_override
            .unwrap_or(metadata.len() as u64);
        out.extend_from_slice(&tensor_count.to_le_bytes());
        out.extend_from_slice(&metadata_count.to_le_bytes());

        for (key, value) in &metadata {
            out.extend_from_slice(&(key.len() as u64).to_le_bytes());
            out.extend_from_slice(key);
            out.extend_from_slice(&value.type_code().to_le_bytes());
            write_payload(&mut out, value);
        }

        let offsets = self.natural_offsets();
        for (tensor, &natural_offset) in self.tensors.iter().zip(&offsets) {
            out.extend_from_slice(&(tensor.name.len() as u64).to_le_bytes());
            out.extend_from_slice(&tensor.name);
            let n_dims = tensor.n_dims_override.unwrap_or(tensor.dims.len() as u32);
            out.extend_from_slice(&n_dims.to_le_bytes());
            for dim in &tensor.dims {
                out.extend_from_slice(&dim.to_le_bytes());
            }
            out.extend_from_slice(&tensor.ggml_type.to_le_bytes());
            out.extend_from_slice(&tensor.offset_override.unwrap_or(natural_offset).to_le_bytes());
        }

        // Padding to the data section start, then tensors at their natural offsets.
        let data_start = align_up(out.len() as u64, self.alignment);
        out.resize(data_start as usize, 0);
        for (tensor, &natural_offset) in self.tensors.iter().zip(&offsets) {
            let target = data_start + natural_offset;
            out.resize(target as usize, 0);
            out.extend_from_slice(&tensor.data);
        }
        out.extend_from_slice(&self.trailing);
        out
    }
}

impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}

fn align_up(offset: u64, alignment: u64) -> u64 {
    debug_assert!(alignment.is_power_of_two());
    let remainder = offset % alignment;
    if remainder == 0 {
        offset
    } else {
        offset + (alignment - remainder)
    }
}

/// A ready-made synthetic `llama` model with one tensor per supported dequantization type
/// and a small tokenizer. Tensor values are identical to the hand-computed constants in
/// `tests/dequant.rs` so end-to-end expectations can be shared.
pub fn standard_model() -> Builder {
    Builder::new()
        .meta("general.architecture", Val::str("llama"))
        .meta("general.name", Val::str("nx_gguf synthetic"))
        .meta("general.file_type", Val::U32(2))
        .meta("general.tags", Val::strings(&["test", "synthetic"]))
        .meta("llama.context_length", Val::U32(512))
        .meta("llama.embedding_length", Val::U32(64))
        .meta("llama.block_count", Val::U32(2))
        .meta("llama.feed_forward_length", Val::U32(128))
        .meta("llama.attention.head_count", Val::U32(4))
        .meta("llama.attention.head_count_kv", Val::U32(2))
        .meta("llama.rope.dimension_count", Val::U32(16))
        .meta("llama.rope.freq_base", Val::F32(10_000.0))
        .meta("llama.attention.layer_norm_rms_epsilon", Val::F32(1e-5))
        .meta("tokenizer.ggml.model", Val::str("llama"))
        .meta(
            "tokenizer.ggml.tokens",
            Val::strings(&["<unk>", "<s>", "</s>", "▁hello", "world"]),
        )
        .meta(
            "tokenizer.ggml.scores",
            Val::f32s(&[0.0, 0.0, 0.0, -1.5, -2.25]),
        )
        .meta(
            "tokenizer.ggml.token_type",
            Val::i32s(&[2, 3, 3, 1, 1]),
        )
        .meta("tokenizer.ggml.merges", Val::strings(&["h e", "l l"]))
        .meta("tokenizer.ggml.bos_token_id", Val::U32(1))
        .meta("tokenizer.ggml.eos_token_id", Val::U32(2))
        .meta("tokenizer.ggml.unknown_token_id", Val::U32(0))
        .meta("tokenizer.ggml.padding_token_id", Val::U32(0))
        .meta(
            "tokenizer.chat_template",
            Val::str("{% for m in messages %}{{ m.content }}{% endfor %}"),
        )
}

/// Raw little-endian bytes of an `F32` tensor payload.
pub fn f32_data(values: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 4);
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

/// Raw little-endian bytes of an `F16` tensor payload, from raw half bit patterns.
pub fn f16_bits_data(bits: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bits.len() * 2);
    for bits in bits {
        out.extend_from_slice(&bits.to_le_bytes());
    }
    out
}

/// One `Q4_0` block: f16 scale bits, then 16 packed nibble bytes.
pub fn q4_0_block(scale_bits: u16, qs: [u8; 16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(18);
    out.extend_from_slice(&scale_bits.to_le_bytes());
    out.extend_from_slice(&qs);
    out
}

/// One `Q8_0` block: f16 scale bits, then 32 signed bytes.
pub fn q8_0_block(scale_bits: u16, qs: [i8; 32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(34);
    out.extend_from_slice(&scale_bits.to_le_bytes());
    out.extend_from_slice(&qs.map(|value| value as u8));
    out
}

/// A directory under `target/` for file-backed tests (git-ignored, per-test binary).
pub fn temp_dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("nx_gguf");
    fs::create_dir_all(&dir).expect("create test temp dir");
    dir
}

/// Writes `bytes` to a file under the test temp directory and returns its path.
pub fn write_temp(name: &str, bytes: &[u8]) -> PathBuf {
    let path = temp_dir().join(name);
    fs::write(&path, bytes).expect("write synthetic gguf");
    path
}

/// The hand-computed Q4_0 block used by the dequantization and end-to-end tests.
///
/// Scale = 0.5 (f16 bits `0x3800`). Nibbles: low -> first half, high -> second half.
pub fn sample_q4_0_data() -> Vec<u8> {
    let qs: [u8; 16] = [
        0x21, 0x00, 0x01, 0x12, 0x7f, 0x80, 0xf0, 0x88, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00,
    ];
    q4_0_block(0x3800, qs)
}

/// Expected values for [`sample_q4_0_data`], hand-computed in `tests/dequant.rs`.
pub fn sample_q4_0_expected() -> Vec<f32> {
    let mut expected = Vec::with_capacity(32);
    expected.extend_from_slice(&[
        -3.5, -4.0, -3.5, -3.0, 3.5, -4.0, -4.0, 0.0, 0.0, -4.0, -4.0, -4.0, -4.0, -4.0, -4.0,
        -4.0,
    ]);
    expected.extend_from_slice(&[
        -3.0, -4.0, -4.0, -3.5, -0.5, 0.0, 3.5, 0.0, -4.0, -4.0, -4.0, -4.0, -4.0, -4.0, -4.0,
        -4.0,
    ]);
    expected
}

/// The hand-computed Q8_0 block used by the dequantization and end-to-end tests.
///
/// Scale = 0.5 (f16 bits `0x3800`); signed bytes cover the i8 range.
pub fn sample_q8_0_data() -> Vec<u8> {
    let qs: [i8; 32] = [
        -128, -127, -64, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 127, -128, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0,
    ];
    q8_0_block(0x3800, qs)
}

/// Expected values for [`sample_q8_0_data`].
pub fn sample_q8_0_expected() -> Vec<f32> {
    let mut expected = Vec::with_capacity(32);
    for value in [
        -128i8, -127, -64, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 127, -128, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0,
    ] {
        expected.push(f32::from(value) * 0.5);
    }
    expected
}
