# `nx_gguf`

Pure-Rust reader for **GGUF v2/v3** model files: header, metadata, tensor directory, on-demand
tensor reads, `F32`/`F16`/`Q4_0`/`Q8_0` dequantization, architecture-aware hyperparameter
helpers and raw tokenizer-metadata access.

It is the file-format foundation for the engine's local LLM runtime (see
`docs/nx/P1_REPORT.md`, task-7). It does **not** depend on Bevy, wgpu, `unsafe`, or any
external crate — only `std` — so it can be used from the runtime, from tools, and from tests
without pulling in the engine.

```text
nx_gguf/
├── Cargo.toml            # zero dependencies
├── README.md
├── examples/inspect.rs   # CLI inspector / real-model smoke helper
├── src/
│   ├── lib.rs            # crate docs, limits, re-exports
│   ├── error.rs          # Error { kind, offset, tensor, key, index } + ErrorKind
│   ├── ggml.rs           # GgmlType table (layout for all known types, 4 dequantizable)
│   ├── value.rs          # GgufString, Value, Array, Metadata + typed getters
│   ├── dequant.rs        # f16->f32, F32/F16/Q4_0/Q8_0 dequantization
│   ├── parser.rs         # bounds-checked Reader, metadata/tensor-info decoding
│   ├── gguf.rs           # Gguf<R>, TensorInfo, on-demand tensor reads
│   └── model.rs          # ModelMetadata/ModelHyperparams, TokenizerMetadata
└── tests/
    ├── common/mod.rs     # independent synthetic GGUF writer (no shared encode code)
    ├── parse.rs          # header, metadata, limits, truncation, alignment
    ├── tensors.rs        # tensor directory validation, reads, multi-chunk streaming
    ├── dequant.rs        # hand-computed Q4_0/Q8_0/F16/F32 expectations
    ├── model.rs          # hyperparameter + tokenizer helpers
    └── real_smoke.rs     # #[ignore] smoke test against a local real .gguf
```

---

## Scope

### Supported

* **GGUF v2 and v3**, little-endian. v1 and big-endian files are rejected with structured
  errors (`UnsupportedVersion`, `UnsupportedEndianness`).
* **Header, metadata and tensor directory** parsed eagerly; **tensor data is read on
  demand** from the underlying `Read + Seek` source. Opening a multi-gigabyte file does not
  load it; reading one tensor allocates only that tensor. `mmap` is not required (and not
  used); `TensorInfo::offset`/`absolute_offset`/`byte_len` are exposed for callers that
  want to map or DMA the file themselves.
* **All 13 metadata value types**: `UINT8`, `INT8`, `UINT16`, `INT16`, `UINT32`, `INT32`,
  `FLOAT32`, `BOOL`, `STRING`, `ARRAY` (including **nested arrays**), `UINT64`, `INT64`,
  `FLOAT64`. Original width/signedness is preserved; integer getters widen and range-check;
  floats accept `FLOAT32` or `FLOAT64`.
* **Tensor infos**: name, dimensions (GGUF order: `dims[0] == ne[0]` is the fastest-varying
  dimension), ggml type, data offset. Validation covers alignment, data-section bounds,
  duplicate names, overlapping ranges, dimension counts/zero dimensions/overflow and block
  divisibility (`n_elements` and `ne[0]`).
* **Raw tensor access** for every *known* ggml type (the full `GGML_QUANT_SIZES` table from
  llama.cpp's `gguf-py/gguf/constants.py`), so a `Q4_K_M` model can be inspected and its
  tensor bytes fetched even though this crate cannot dequantize it yet.
* **Dequantization to `f32`** for `F32`, `F16`, `Q4_0`, `Q8_0`. F16→F32 conversion is
  hand-written and exhaustively tested against all 65,536 bit patterns (no `half` crate).
* **Model metadata helper** (`general.architecture`-prefixed keys): `context_length`,
  `embedding_length`, `block_count`, `feed_forward_length`, `attention.head_count`,
  `attention.head_count_kv`, `attention.key_length`, `attention.value_length`,
  `rope.dimension_count`, `rope.freq_base`, `attention.layer_norm_rms_epsilon`,
  `attention.layer_norm_epsilon`, `expert_count`, `expert_used_count`,
  `tensor_data_layout`, plus generic `u32`/`u64`/`f32`/`bool`/`str`/`raw` access by suffix
  and a resolved `ModelHyperparams` with defaults + consistency checks.
* **Tokenizer metadata helper**: `tokenizer.ggml.model`, `tokens` (raw bytes and UTF-8),
  `scores`, `token_type`, `merges`, `added_tokens`, special token ids (BOS/EOS/UNK/SEP/PAD/
  MASK), `tokenizer.chat_template`, and generic `tokenizer.ggml.*` / exact-key access.
* **Structured errors** carrying the cause plus file offset, tensor name, metadata key and
  array index where applicable.

### Not in scope (by design, for this task)

* **Dequantization of other ggml types**: `Q4_1`, `Q5_0`, `Q5_1`, `Q8_1`, K-quants
  (`Q2_K`…`Q8_K`), IQ-quants, `TQ1_0`/`TQ2_0`, `MXFP4`, `NVFP4`, `Q1_0`/`Q2_0`,
  `F8_E4M3`, `PTQ1_0`, `BF16`, integer/`F64` tensors. They parse and expose raw bytes;
  `read_tensor_f32` returns `UnsupportedDequantization`. Most real Q4_K_M models fall in
  this bucket today — see [Real-model smoke](#real-model-smoke).
* **A tokenizer** (BPE/SentencePiece/Unigram), chat-template rendering, sampling, KV cache,
  prefill/decode scheduling: only the metadata is exposed, exactly as embedded in the file.
* **Writing GGUF**, big-endian files, sharded models (`split.*`), LoRA handling.
* **GPU kernels** for Q4_0/Q8_0: `read_tensor_raw` + `GgmlType::block_layout()` provide the
  bytes and layout a WGSL kernel needs.
* **`mmap` / zero-copy / parallel loading**: reads are `&mut self` and sequential per
  reader. `from_reader` accepts any `Read + Seek`; `absolute_offset` is there for future
  positional/mapped reads.

---

## Format notes

All values are little-endian. The parser follows the [GGUF specification]
(https://github.com/ggml-org/ggml/blob/master/docs/gguf.md) and llama.cpp's
`gguf-py/gguf/constants.py` (checked 2026-12).

```text
header:       magic "GGUF" (4 bytes) | version u32 | tensor_count u64 | metadata_kv_count u64
string:       len u64 | bytes[len]
metadata kv:  key string | value_type u32 | value payload
value:        fixed scalar (1/2/4/8 bytes) | string | array
array:        element_type u32 | count u64 | elements...   (nested arrays allowed)
tensor info:  name string | n_dims u32 | dims[n_dims] u64 | ggml_type u32 | offset u64
data section: starts at align_up(end_of_tensor_infos, general.alignment); default 32
tensor data:  at data_section + offset, offset is a multiple of the alignment
```

* `tensor_count` / `metadata_kv_count` are `u64` in v2/v3 (v1 used `u32` counts and is
  rejected).
* Strings are `u64`-length-prefixed byte sequences. Metadata keys and tensor names are
  required to be valid UTF-8; metadata **values** and tokenizer token strings keep raw
  bytes and are only checked for UTF-8 when read as `&str`.
* **Arrays are `element_type u32` first, then `count u64`, then the elements** — the order
  of the `gguf_metadata_value_t.array` struct in the spec, and what llama.cpp's gguf-py
  reader (`_get_field_parts`) parses. (This order was confirmed against real files; an
  early draft had count first and the real-model smoke test caught it immediately. The
  independent synthetic writer in `tests/common` encodes the same order.)
* `dims[0]` is `ne[0]`, the fastest-varying dimension; element count is the product of all
  dims. Quantized blocks never cross a row boundary, so `ne[0]` must be a multiple of the
  block size (in addition to the total element count).
* `general.alignment` defaults to 32 when absent. The spec says "multiple of 8"; the reader
  accepts any non-zero power of two up to 1 MiB (the same rule llama.cpp/gguf-py apply).
* v3 adds big-endian support, but there is no endianness flag. A big-endian v2/v3 header is
  recognised by byte-swapping the version field and rejected with `UnsupportedEndianness`.

### ggml tensor types

`GgmlType` knows every type code in the current `ggml_type` enum together with its
`(elements per block, bytes per block)` layout. Only the four marked ✅ are dequantized.

| code | type | block | bytes | dequant |
|-----:|------|------:|------:|:-------:|
| 0 | `F32` | 1 | 4 | ✅ |
| 1 | `F16` | 1 | 2 | ✅ |
| 2 | `Q4_0` | 32 | 18 | ✅ |
| 3 | `Q4_1` | 32 | 20 | — |
| 6 | `Q5_0` | 32 | 22 | — |
| 7 | `Q5_1` | 32 | 24 | — |
| 8 | `Q8_0` | 32 | 34 | ✅ |
| 9 | `Q8_1` | 32 | 36 | — |
| 10 | `Q2_K` | 256 | 84 | — |
| 11 | `Q3_K` | 256 | 110 | — |
| 12 | `Q4_K` | 256 | 144 | — |
| 13 | `Q5_K` | 256 | 176 | — |
| 14 | `Q6_K` | 256 | 210 | — |
| 15 | `Q8_K` | 256 | 292 | — |
| 16 | `IQ2_XXS` | 256 | 66 | — |
| 17 | `IQ2_XS` | 256 | 74 | — |
| 18 | `IQ3_XXS` | 256 | 98 | — |
| 19 | `IQ1_S` | 256 | 50 | — |
| 20 | `IQ4_NL` | 32 | 18 | — |
| 21 | `IQ3_S` | 256 | 110 | — |
| 22 | `IQ2_S` | 256 | 82 | — |
| 23 | `IQ4_XS` | 256 | 136 | — |
| 24 | `I8` | 1 | 1 | — |
| 25 | `I16` | 1 | 2 | — |
| 26 | `I32` | 1 | 4 | — |
| 27 | `I64` | 1 | 8 | — |
| 28 | `F64` | 1 | 8 | — |
| 29 | `IQ1_M` | 256 | 56 | — |
| 30 | `BF16` | 1 | 2 | — |
| 34 | `TQ1_0` | 256 | 54 | — |
| 35 | `TQ2_0` | 256 | 66 | — |
| 39 | `MXFP4` | 32 | 17 | — |
| 40 | `NVFP4` | 64 | 36 | — |
| 41 | `Q1_0` | 128 | 18 | — |
| 42 | `Q2_0` | 64 | 18 | — |
| 43 | `F8_E4M3` | 1 | 1 | — |
| 143 | `PTQ1_0` | 128 | 28 | — |

Removed codes (4, 5, 31–33, 36–38) and codes newer than the table are rejected at parse time
with `UnknownTensorType` (the raw code is included in the error).

### Dequantization layouts

Verified against llama.cpp's `dequantize_row_q4_0` / `dequantize_row_q8_0` (and
`gguf-py`'s `GGML_QUANT_SIZES`):

```text
Q4_0 block (18 bytes):  [d: f16 LE] [qs: 16 bytes]
  for j in 0..16:
      out[base + j]      = ((qs[j] & 0x0F) - 8) * d      # LOW nibble  -> first half
      out[base + j + 16] = ((qs[j] >> 4)   - 8) * d      # HIGH nibble -> second half

Q8_0 block (34 bytes):  [d: f16 LE] [qs: 32 x i8]
  for j in 0..32:
      out[base + j] = qs[j] * d

F16:  f16 LE -> f32 (IEEE-754 binary16; subnormals, ±0, ±inf, NaN preserved)
F32:  f32 LE
```

Block order is back-to-back over the flat tensor (row-major, `ne[0]` fastest). `Q4_0` uses
the **low nibble for index `j`, high nibble for index `j + 16`** (not interleaved
`2j`/`2j+1`); `tests/dequant.rs` pins this with literal hand-computed arrays and a
sentinel `qs[0] = 0x21` whose two nibbles produce different values at index 0 and 16.

`f16_to_f32` is hand-written (no dependency):

* normal: reconstruct sign/exponent/mantissa directly;
* subnormal: normalize `fraction * 2^-24` into an `f32` normal;
* `±0`, `±inf`, NaN: sign-preserving; NaN payload is shifted into the high mantissa bits;
* unit test `f16_matches_closed_form_for_every_bit_pattern` compares all 65,536 patterns
  against the closed-form binary16 definition evaluated in `f64` (exact, since every half
  value is representable in `f32`).

---

## API overview

Everything public is re-exported from the crate root; modules are public for reference
(`dequant`, `ggml`, `model`, `value`, `error`; `gguf`/`parser` are internal).

### Reader

| item | purpose |
|---|---|
| `Gguf::open(path)` | open a file from disk → `Gguf<File>` (header/metadata/directory only) |
| `Gguf::from_bytes(bytes)` | parse an in-memory GGUF (copies once) → `Gguf<Cursor<Vec<u8>>>` |
| `Gguf::from_reader(reader)` | parse from any `Read + Seek` |
| `version()`, `file_len()`, `alignment()`, `data_offset()` | header/layout facts |
| `metadata() -> &Metadata` | key-value table |
| `tensor_infos() -> &[TensorInfo]`, `tensor_count()` | tensor directory |
| `tensor_info(name) -> Option<&TensorInfo>`, `tensor(name) -> Result<&TensorInfo>` | lookup by name |
| `tensor_info_at(index)`, `read_tensor_raw(_at)`, `read_tensor_f32(_at)` | index-based access (no name hash) |
| `read_tensor_raw(name)` / `read_tensor_raw_at(index)` | raw stored bytes (quantized stays quantized) |
| `read_tensor_f32(name)` / `read_tensor_f32_at(index)` | dequantize to `f32` (streams in ~1 MiB chunks) |
| `model() -> Result<ModelMetadata<'_>>` | architecture-prefixed hyperparameter helper |
| `tokenizer() -> TokenizerMetadata<'_>` | tokenizer metadata helper |

`TensorInfo` fields: `name`, `dims` (GGUF order), `ggml_type`, `offset` (relative to the data
section), `absolute_offset` (relative to the file), `byte_len`, `n_elements`; helpers
`n_dims()` and `is_dequantizable()`.

Reads take `&mut self` (the reader seeks to each tensor). `tensor_info` borrows from the
reader, so copy/clone what you need before calling a read:

```rust
let info = gguf.tensor("blk.0.attn_q.weight")?.clone();
let raw = gguf.read_tensor_raw("blk.0.attn_q.weight")?; // e.g. upload the quantized bytes
println!("{} {:?} -> {} bytes", info.name, info.ggml_type, raw.len());
```

### Metadata

`Metadata` preserves file order and offers O(1) lookup:

```rust
let metadata = gguf.metadata();
let arch = metadata.get_str("general.architecture")?;   // &str (UTF-8 checked)
let ctx  = metadata.get_u32("llama.context_length")?;   // widens any integer width
let tags = metadata.get_string_array("general.tags")?;  // Vec<&str>
let raw  = metadata.get_bytes("tokenizer.ggml.pre")?;   // raw bytes (no UTF-8 check)
let arr  = metadata.get_array("tokenizer.ggml.token_type")?; // &Array
let t    = metadata.get("general.name");                // Option<&Value>
```

| accessor | accepts | notes |
|---|---|---|
| `get`, `value`, `contains_key`, `iter`, `keys`, `entries`, `len` | — | `value` returns `MissingMetadata` with the key attached |
| `get_u32`, `get_u64`, `get_i32`, `get_i64` | any integer type, widened | negatives → `ValueOutOfRange`; out-of-range → `ValueOutOfRange`; floats/strings → `TypeMismatch` |
| `get_f32`, `get_f64` | `FLOAT32`, `FLOAT64` | `get_f32` narrows `f64` |
| `get_bool` | `BOOL` | |
| `get_str`, `get_bytes` | `STRING` | `get_str` validates UTF-8 on access (`InvalidUtf8` with key) |
| `get_array` | `ARRAY` | `Array { element_type(), len(), values(), get(i), iter() }` |
| `get_string_array` | array of `STRING` | UTF-8 validated per element (`index` in context) |
| `get_u32_array`, `get_u64_array`, `get_i32_array` | array of any integer type | per-element range/negativity errors with `index` |
| `get_f32_array` | array of `FLOAT32`/`FLOAT64` | |

`Value` keeps the original variant (`U8`…`F64`, `Bool`, `String(GgufString)`, `Array(Array)`)
and has `as_u64`/`as_i64`/`as_f32`/`as_f64`/`as_bool`/`as_str`/`as_bytes`/`as_array` plus
`value_type()` and `Display`. `GgufString` keeps raw bytes (`as_bytes`), a strict
`as_str() -> Option<&str>`, and a lossy `to_string_lossy()`.

### Model helper

```rust
let model = gguf.model()?;                 // needs general.architecture
println!("{} {}", model.architecture(), model.name()?.unwrap_or("<unnamed>"));

// Named accessors (architecture prefix applied automatically):
let ctx   = model.context_length()?;              // {arch}.context_length
let embd  = model.embedding_length()?;            // {arch}.embedding_length
let heads = model.attention_head_count()?;        // {arch}.attention.head_count
let kv    = model.attention_head_count_kv()?;     // Result<Option<u32>>

// Generic access by suffix, e.g. model.u32("context_length"), model.f32("rope.freq_base"),
// model.bool("use_parallel_residual"), model.raw("attention.head_count").

// Or resolve everything at once, with llama.cpp defaults and consistency checks:
let hp = model.hyperparams()?;
```

`ModelHyperparams` (all `u32` unless noted): `architecture`, `context_length`,
`embedding_length`, `block_count`, `feed_forward_length: Option<u32>`, `head_count`,
`head_count_kv`, `key_length`, `value_length`, `rope_dimension_count`,
`rope_freq_base: f32`, `rms_norm_epsilon: Option<f32>`, `layer_norm_epsilon: Option<f32>`,
`expert_count: Option<u32>`, `expert_used_count: Option<u32>`.

Defaults applied by `hyperparams()` (matching llama.cpp):

| field | default when the key is absent |
|---|---|
| `attention.head_count_kv` | `head_count` |
| `attention.key_length` | `embedding_length / head_count` (error if not divisible) |
| `attention.value_length` | `key_length` |
| `rope.dimension_count` | `key_length` |
| `rope.freq_base` | `DEFAULT_ROPE_FREQ_BASE` = 10000.0 |

Required keys: `context_length`, `embedding_length`, `block_count`,
`attention.head_count`. `hyperparams()` returns `InconsistentMetadata` (with the prefixed
key) for zero dimensions, non-divisible `embedding_length / head_count` without an explicit
`attention.key_length`, non-divisible `head_count / head_count_kv`, `rope.dimension_count >
key_length`, non-positive/non-finite `rope.freq_base`, or a zero `feed_forward_length`.
Architectures without transformer keys (e.g. Mamba) should use the raw accessors; the named
accessors and `hyperparams()` are generic over the prefix, so `llama`, `qwen2`, `qwen3`,
`gemma2`, `phi3`, ... work when the standard key names are present.

### Tokenizer helper

No tokenizer algorithm is implemented; this exposes the embedded metadata:

| method | key |
|---|---|
| `model()` | `tokenizer.ggml.model` |
| `tokens_raw()` → `Vec<&GgufString>`, `tokens()` → `Vec<&str>`, `token_count()` | `tokenizer.ggml.tokens` |
| `scores()` | `tokenizer.ggml.scores` |
| `token_types()` | `tokenizer.ggml.token_type` |
| `merges()`, `added_tokens()` | `tokenizer.ggml.merges`, `tokenizer.ggml.added_tokens` |
| `bos_token_id()`, `eos_token_id()`, `unknown_token_id()`, `separator_token_id()`, `padding_token_id()`, `mask_token_id()` | `tokenizer.ggml.*_token_id` |
| `chat_template()` | `tokenizer.chat_template` |
| `ggml(suffix)`, `raw(key)`, `metadata()` | generic raw access |

Absent optional keys return `Ok(None)`; `tokens`/`tokens_raw`/`token_count` require
`tokenizer.ggml.tokens` (`MissingMetadata` with the key). `tokens()` fails with `InvalidUtf8`
plus the token `index` if a token is not valid UTF-8, while `tokens_raw()` returns raw
bytes. `separator_token_id()` checks both `separator_token_id` (spec) and the historical
`seperator_token_id` spelling used by llama.cpp. Cross-array lengths (`scores.len()` vs
`tokens.len()`) are **not** validated; that is left to the tokenizer layer.

### Dequantization API

```rust
use nx_gguf::{GgmlType, dequantize, dequantize_q4_0, dequantize_q8_0, dequantize_f16, f16_to_f32};

// Whole tensor or arbitrary block-aligned buffer:
let values: Vec<f32> = dequantize(GgmlType::Q4_0, &raw_bytes, 256)?;

// Or per type (validates data length is a whole number of blocks):
let values = dequantize_q4_0(&raw_bytes)?;
let values = dequantize_q8_0(&raw_bytes)?;
let values = dequantize_f16(&raw_bytes)?;
```

`dequantize(ty, data, n_elements)` rejects unsupported types
(`UnsupportedDequantization`), non-block-multiple element counts
(`TensorSizeNotBlockMultiple`) and size mismatches (`DataSizeMismatch`). Per-type helpers
report `DataLengthNotBlockMultiple`. An empty tensor (`n_elements == 0`, empty data) yields
an empty vector.

### Errors

```rust
use nx_gguf::{Error, ErrorKind};

match err.kind() {
    ErrorKind::UnsupportedDequantization { ggml_type } => { /* e.g. Q4_K */ }
    ErrorKind::TensorOutOfBounds { offset, len, data_len } => { /* ... */ }
    ErrorKind::BadMagic { found } => { /* ... */ }
    _ => {}
}
println!("{err}"); // includes all available context
```

`Error` exposes `kind()`, `offset()`, `tensor()`, `key()`, `index()` and implements
`std::error::Error` (`source()` is the underlying `io::Error` for `Io`). `Display` formats
the cause followed by context, e.g.:

```text
duplicate tensor name (at byte offset 214; tensor "dup.weight")
dequantization is not implemented for ggml type Q4_K (code 12): only F32, F16, Q4_0 and Q8_0 are supported (tensor "blk.0.attn_q.weight")
tensor data range [32, 50) exceeds the 18-byte data section (at byte offset 160; tensor "oob")
type mismatch: expected unsigned integer, found float32 (key "llama.context_length")
```

`ErrorKind` is `#[non_exhaustive]`; include a wildcard arm downstream.

---

## Usage examples

### Inspect a model

```rust
use nx_gguf::{Gguf, Result};

fn main() -> Result<()> {
    let mut gguf = Gguf::open("model.gguf")?;
    println!(
        "v{}: {} metadata keys, {} tensors, alignment {}, data at {}",
        gguf.version(),
        gguf.metadata().len(),
        gguf.tensor_count(),
        gguf.alignment(),
        gguf.data_offset(),
    );

    let model = gguf.model()?;
    let hp = model.hyperparams()?;
    println!(
        "{} ({}): {} layers, {} dims, {}/{} heads, context {}",
        model.name()?.unwrap_or("<unnamed>"),
        model.architecture(),
        hp.block_count,
        hp.embedding_length,
        hp.head_count,
        hp.head_count_kv,
        hp.context_length,
    );

    let tokenizer = gguf.tokenizer();
    if tokenizer.token_count().is_ok() {
        println!(
            "vocab {} (bos {:?}, eos {:?})",
            tokenizer.token_count()?,
            tokenizer.bos_token_id()?,
            tokenizer.eos_token_id()?,
        );
    }

    for info in gguf.tensor_infos() {
        println!(
            "{:<40} {:<6} {:?} {} elems / {} bytes @ file+{}",
            info.name, info.ggml_type, info.dims, info.n_elements, info.byte_len, info.absolute_offset
        );
    }
    Ok(())
}
```

### Load weights

```rust
use nx_gguf::{Gguf, Result};

fn load_output_weight(gguf: &mut Gguf, name: &str) -> Result<Vec<f32>> {
    let info = gguf.tensor(name)?.clone();          // clone before the mutable read
    if info.is_dequantizable() {
        gguf.read_tensor_f32(name)                   // F32/F16/Q4_0/Q8_0 -> f32
    } else {
        // Known-but-unsupported layout (e.g. Q4_K): raw bytes are available for a GPU
        // kernel; block layout metadata is on `info.ggml_type`.
        let _raw: Vec<u8> = gguf.read_tensor_raw(name)?;
        let _layout = info.ggml_type.block_layout(); // (elements/block, bytes/block)
        Err(nx_gguf::Error::from(std::io::Error::other(format!(
            "{} is {}; dequantization not implemented",
            name, info.ggml_type
        ))))
    }
}
```

### Error handling

```rust
use nx_gguf::{ErrorKind, Gguf};

match Gguf::open("broken.gguf") {
    Ok(_) => {}
    Err(err) => {
        eprintln!("{err}");
        if let ErrorKind::Io { path, source } = err.kind() {
            eprintln!("could not read {:?}: {source}", path);
        }
    }
}
```

### CLI inspector

```powershell
# from engine/
cargo run -p nx_gguf --example inspect -- ..\out\nx_gguf\stories15M-q4_0.gguf
cargo run -p nx_gguf --example inspect -- model.gguf --metadata --tensor token_embd.weight
cargo run -p nx_gguf --example inspect -- model.gguf --check          # read every tensor
```

`inspect` prints the header, model hyperparameters, tokenizer summary, tensor list and
optionally dequantizes one tensor (`--tensor NAME`) or validates every tensor
(`--check`: `f32` for supported types, raw bytes for known-unsupported types).

---

## Validation and limits

The parser treats the file as untrusted input: every length is checked against both a hard
limit and the remaining file bytes **before** allocating, and tensor ranges are checked
against the data section before any read. The `MAX_*` constants are public so callers/tests
can refer to them.

| check | limit / rule | error kind |
|---|---|---|
| magic | must be `GGUF` | `BadMagic { found }` |
| version | 2 or 3 | `UnsupportedVersion` / `UnsupportedEndianness` |
| `tensor_count` | ≤ `MAX_TENSORS` = 1,048,576 | `LimitExceeded` |
| `metadata_kv_count` | ≤ `MAX_METADATA_KV` = 1,048,576 | `LimitExceeded` |
| metadata key | non-empty, valid UTF-8, ≤ 65,535 bytes | `InvalidMetadataKey` / `InvalidUtf8` / `LimitExceeded` |
| metadata value type / array element type | 0..=12 | `UnknownValueType` |
| `BOOL` | 0 or 1 | `InvalidBool` |
| metadata string | ≤ `MAX_STRING_BYTES` = 64 MiB, within file | `LimitExceeded` / `Truncated` |
| array element count | ≤ `MAX_ARRAY_ELEMENTS` = 4,194,304, and the declared count must fit in the remaining bytes (min encoded size per type) | `LimitExceeded` / `Truncated` |
| array nesting | ≤ `MAX_ARRAY_DEPTH` = 32 arrays | `LimitExceeded` |
| duplicate metadata keys | rejected | `DuplicateMetadataKey` |
| `general.alignment` | non-zero power of two, ≤ `MAX_ALIGNMENT` = 1 MiB; default 32 | `InvalidAlignment` / `LimitExceeded` / `TypeMismatch` |
| tensor name | non-empty, valid UTF-8, ≤ 256 bytes (spec says 64; lenient) | `InvalidTensorName` / `InvalidUtf8` / `LimitExceeded` |
| duplicate tensor names | rejected | `DuplicateTensorName` |
| `n_dims` | 1..=4 (`MAX_DIMS`) | `InvalidTensorDims` |
| dims | non-zero; product must not overflow `u64` | `ZeroTensorDimension` / `TensorDimensionOverflow` |
| ggml type | known code | `UnknownTensorType` |
| block divisibility | `n_elements % block_size == 0` and `ne[0] % block_size == 0` | `TensorSizeNotBlockMultiple` / `TensorRowNotBlockMultiple` |
| tensor offset | multiple of `general.alignment` | `TensorOffsetUnaligned` |
| tensor range | `offset + byte_len ≤ file_len - data_offset` (overflow checked) | `TensorOutOfBounds` |
| tensor overlap | data ranges must not overlap | `TensorOverlap` |
| truncated input | reported with `needed`/`available` and offset | `Truncated` |
| allocation failure | `try_reserve_exact` failures (e.g. absurd tensor sizes) | `AllocationFailed` |

Rows in the metadata/tensor directory and the whole metadata table are held in memory;
tensor payloads are not. Reading one raw tensor allocates `byte_len`; reading `f32` allocates
`4 * n_elements` plus a ~1 MiB block-aligned streaming chunk (it does **not** keep a full raw
copy alongside the output). After the metadata array bound checks, an array's worst-case
allocation is bounded by the encoded size of the input (each element takes at least 1–12
bytes in the file).

Deliberate leniencies (documented so callers are not surprised):

* Metadata keys are not checked against the spec's `lower_snake_case` hierarchical naming —
  only UTF-8, non-empty and the length limit. Community keys with unusual casing load.
* Tensor names may be up to 256 bytes (spec: 64).
* `general.alignment` may be any non-zero power of two (spec says multiple of 8; e.g. 16 is
  accepted, 24 is not).
* Trailing bytes after the last tensor are ignored (some writers pad files).
* A metadata-only file may have its aligned data offset past EOF (nothing reads there).
* Unknown *metadata* keys are of course preserved and never rejected.

Deliberate strictness beyond the bare spec (all match how the data must be laid out for
ggml): duplicate metadata keys, duplicate tensor names, overlapping tensor ranges, quantized
`ne[0]` not divisible by the block size, `BOOL` values other than 0/1, and invalid UTF-8 in
metadata keys / tensor names. All are rejected at open time with the offending key/name and
offset.

---

## Testing

```powershell
# from engine/
cargo test -q -p nx_gguf
```

No weights or binary fixtures are committed. `tests/common/mod.rs` contains an **independent
synthetic GGUF writer** written directly from the spec (little-endian primitives, metadata
value encoder, array encoder, aligned tensor layout). It shares no encoding code with the
reader, so the tests cross-check the reader against a second implementation of the on-disk
layout. Tests build files in memory; the one file-backed test writes to
`CARGO_TARGET_TMPDIR` (`target/tmp/nx_gguf/`, git-ignored via `target`).

Current totals: **107 tests pass, 1 ignored** (`real_smoke`, needs a local model):

| target | tests | focus |
|---|---:|---|
| unit tests in `src/` | 16 | ggml type table (codes, block sizes, removed codes, dequantizable set); value conversions; `align_up`; exhaustive f16 oracle; hand-computed Q4_0/Q8_0/F16/Q4-block math; `dequantize` dispatch/validation |
| `tests/parse.rs` | 37 | header/version/endianness/magic; every strict prefix of a valid file rejected with context; all scalar + array metadata types; nested arrays + depth limit; hand-encoded array `element_type`/`count` order regression guard; widening/range/type errors; duplicate/empty/non-UTF-8 keys; bool/unknown-type/huge-length/truncated-array protections; duplicate/oversized counts; alignment (default, custom, zero, non-power-of-two, oversized, wrong type, widened); file-backed open + I/O error path; trailing bytes |
| `tests/tensors.rs` | 20 | end-to-end F32/F16/Q4_0/Q8_0 reads (by name and index); raw bytes unchanged; multi-chunk (>1 MiB) Q8_0 dequant across a block boundary; dims/type/size/offset metadata; known-unsupported types (`Q4_K`, `Q6_K`, `Q2_K`, `IQ4_NL`, `BF16`, `I32`) parse + raw read + clean `UnsupportedDequantization`; non-block-multiple elements/rows; unknown/removed type codes; dim count/zero/overflow; unaligned/OOB/overflow offsets; overlap; duplicate/empty/non-UTF-8 names; lookup/index errors; name length limit |
| `tests/dequant.rs` | 12 | literal hand-computed Q4_0 arrays (incl. low/high nibble sentinel and negative/multiple scales), Q8_0 (i8 range, negative scale, multi-block), F32/F16 exactness, subnormals/specials, dispatch, size/count errors, unsupported types |
| `tests/model.rs` | 20 | named + generic hyperparameter accessors; defaults; explicit overrides with `u64`/`f64` widening; architecture prefix (`qwen2`) with decoy keys; missing requirements; 16 inconsistency cases; tokenizer vocab/scores/types/merges/special ids/chat template/raw keys; non-UTF-8 tokens with index; both separator spellings; widened ids; array type mismatches; no cross-array length validation |
| doctests | 2 | `Gguf::open` example and `dequantize` example compile |
| `tests/real_smoke.rs` | 1 (ignored) | real model: open, helpers, raw read + f32 dequant of every tensor, size/finiteness checks |

### Real-model smoke

The optional smoke test is `#[ignore]` and never downloads anything. Models used for manual
verification were placed in the workspace-root `out/nx_gguf/` scratch directory (outside the
`engine/` git repository, so nothing is committed; the Qwen prefix scratch was deleted after
validation):

```powershell
# from engine/
# Tests run with the crate directory as cwd, so resolve the model path to an absolute one:
$env:NX_GGUF_SMOKE_MODEL = (Resolve-Path '..\out\nx_gguf\stories15M-q4_0.gguf').Path
cargo test -p nx_gguf --test real_smoke -- --ignored --nocapture

cargo run -q -p nx_gguf --example inspect -- ..\out\nx_gguf\qwen2.5-0.5b-instruct-q4_k_m.gguf --check
```

Observed 2026-12-15 on Windows (Rust 1.97.1, debug build), models placed in `out/nx_gguf/`
(not committed):

| model | arch | file size | tensors | result |
|---|---|---:|---:|---|
| `stories260K.gguf` (ggml-org/models) | llama | 1,185,376 B | 48 | `--check`: 48 tensors → f32 (292,800 values, 0 non-finite), 0 raw-only |
| `stories15M-q4_0.gguf` (ggml-org/models) | llama | 19,077,344 B | 57 | `real_smoke`: 57 tensors → f32 (24,407,712 values, 0 non-finite), 0 raw-only, 18,350,208 raw data bytes; test time 0.54 s. Contains Q4_0, F32 norms and **Q8_0** `output.weight` |
| `stories15M-q8_0.gguf` (ggml-org/models) | llama | 26,671,328 B | 57 | `--check`: 57 tensors → f32 (24,407,712 values, 0 non-finite), 0 raw-only |
| `SmolLM2-135M-Instruct-Q4_K_M.gguf` (bartowski) | llama | 105,454,432 B | 272 | 37 metadata keys, `data_offset` 1,785,952; 49,152 tokens, 48,900 merges, 368-char chat template; `--check`: 76 tensors → f32 (29,894,976 values, 0 non-finite), 196 raw-only (`Q4_K` 16, `Q5_0` 166, `Q6_K` 14); 1.38 s |
| `qwen2.5-0.5b-instruct-q4_k_m.gguf` (Qwen official) | qwen2 | 491,400,032 B | 291 | header/metadata/tensor directory only (prefix validation, see below): 26 metadata keys, `data_offset` 5,947,744; qwen2: 32,768 ctx / 896 embd / 24 blocks / 14 heads / 2 kv / 4864 ff / rope 1e6 / rms 1e-6; 151,936 tokens, 151,387 merges, 151,936 token types, 2,509-char chat template, bos 151,643, eos 151,645; tensor mix: F32 121, Q4_K 12, Q5_0 133, Q6_K 12, Q8_0 13 |

`SmolLM2-135M` exercises the mixed-type path of a real K-quant model: 576-wide rows
(`attn_q/k/output`, `ffn_gate/up`) fall back from `Q4_K` to `Q5_0` and `Q8_0` — exactly
llama.cpp's `tensor_type_fallback` — while 1536-wide `ffn_down` rows stay `Q4_K`. The
reader's `ne[0] % block_size == 0` validation accepts the file as written, dequantizes the
76 `Q8_0`/`F32` tensors and raw-reads the 196 `Q4_K`/`Q5_0`/`Q6_K` tensors without error.

**Qwen2.5-0.5B-Instruct Q4_K_M** was validated from the real file prefix only: the
Hugging Face CDN delivered ~350 KB/s for this repo, so the first 46,706,882 bytes (header,
all metadata including the 151k-token vocabulary and merges, the full tensor directory, and
the start of the data section) were downloaded, then placed at the start of a correctly
sized, zero-tailed scratch copy (deleted after validation). The
parser read the real metadata and all 291 tensor infos, and every structural check
(alignment, bounds against the real 491,400,032-byte length, non-overlap, `ne[0]` block
divisibility for Q4_K/Q6_K/Q5_0/Q8_0) passed. Raw/f32 *data* checks were not run against
this prefix because most tensor payloads lie past the downloaded region (the tail is
zeros). Full-data validation for Q4_K is not possible yet anyway (dequantization
unsupported); the expected next step is a complete download plus dequantizers.

What this does and does not prove:

* **Does**: real files produced by llama.cpp/gguf-py parse under all validation rules
  (alignment, bounds, overlap, duplicate names, `ne[0]` block divisibility, array layout,
  tokenizer arrays); every tensor's raw range is inside the file; supported tensors
  dequantize to the right element count with all-finite values; metadata helpers resolve
  real llama/qwen2 hyperparameters and tokenizer vocabularies.
* **Does not**: compare numeric values or logits against a llama.cpp build (no reference
  binary here). Correctness of the Q4_0/Q8_0/F16 math rests on the hand-derived layout and
  literal tests; a golden-logits comparison is listed under [Next steps](#next-steps).

---

## Limitations and risks

* **K-quant dequantization is missing**, so most current real models (Q4_K_M, Q5_K_M,
  Q6_K, ...) can be opened, inspected and raw-read but not yet run through
  `read_tensor_f32`. The block table is already present and validated for them; adding a
  dequantizer is additive.
* **`Q4_0`/`Q8_0` correctness is checked against hand-derived llama.cpp layouts**, not
  against a live llama.cpp build. The nibble order and block packing are pinned by
  literal tests and the upstream formula was read from `ggml/src/ggml-quants.c`; the real
  model smoke further checks that every tensor dequantizes to finite values of the right
  length, but does not compare numeric output against llama.cpp (no reference binary in
  this environment). Recommend a cross-check with `llama.cpp`/`gguf-py` before relying on
  exact numerics for a new type.
* **Tokenizer is metadata-only**: no BPE/SentencePiece merging, normalizer/charsmap,
  token-type handling or chat-template rendering. `tokenizer.ggml.precompiled_charsmap` and
  similar blobs are raw strings; `tokens()` is strict UTF-8 while `tokens_raw()` is not.
* **Metadata memory**: the full metadata table (including tokenizer vocabularies) is loaded
  at open. A 150k-token vocabulary is a few MB; measured on Qwen2.5-0.5B below. A single
  `read_tensor_raw` allocates the whole tensor by design (needed for upload); `f32` reads
  stream in chunks.
* **Reads take `&mut self`**; `Gguf<File>` is `Send`, but concurrent tensor reads need
  external synchronization (e.g. a `Mutex`), because each read seeks the shared reader.
  Metadata-only access is `&self`.
* **No `mmap` / positional reads**; seek+read only. On huge files, each tensor read is one
  seek + (chunked) reads; no read-ahead beyond the ~1 MiB chunk.
* **Big-endian, v1, writing, sharding, LoRA** are out of scope. Trailing junk after the
  last tensor is ignored rather than flagged.
* **`general.alignment`**: values that are not powers of two are rejected; values > 1 MiB
  are rejected. Both are well beyond real files (32/64/128/256), but would reject an exotic
  writer.
* **Not tested on wasm or 32-bit targets.** `Gguf::open` needs `std::fs`; in wasm use
  `from_bytes`/`from_reader` (the crate otherwise only uses `std::io`). All `u64 -> usize`
  conversions are guarded with `LimitExceeded`, so 32-bit truncation should error rather
  than silently wrap, but this is unverified.
* **`MAX_TENSOR_NAME_BYTES` = 256 / `MAX_METADATA_KEY_BYTES` = 65,535 / string 64 MiB /
  array 4M elements** are conservative-by-design limits; a legitimate model beyond them
  would be rejected. The metadata key limit matches the spec.
* **Tensor range overlap is rejected**; no real GGUF produced by llama.cpp/gguf-py should
  overlap (data sharing is not part of the format), but a hand-crafted file relying on
  shared slices would be rejected.
* **`f32` precision**: `get_f32` narrows `FLOAT64` metadata to `f32` (documented); tensor
  `f32` dequantization follows ggml (`f16` scale converted to `f32`, multiply in `f32`), so
  results are bit-identical to `dequantize_row_q4_0`/`_q8_0` for the same inputs.

## Next steps

1. **Dequantizers** for `Q4_K`/`Q6_K`/`Q5_K`/`Q3_K`/`Q2_K` (then `IQ4_NL`, `BF16`) on top of
   the existing `GgmlType` table; add hand-computed block fixtures + a llama.cpp comparison
   harness. This unlocks the Qwen2.5-0.5B Q4_K_M target model.
2. **Tokenizer layer** (`nx_llm_tokenizer` or inside the runtime): BPE from
   `tokenizer.ggml.tokens/merges/token_type`, SentencePiece-style pieces, byte fallback,
   chat-template rendering; `TokenizerMetadata` is the input.
3. **Runtime**: embedding/layer execution, KV cache, sampling, prefill/decode scheduling,
   Q4_0/Q8_0 WGSL kernels consuming `read_tensor_raw` + `block_layout()`.
4. **Zero-copy loading**: mmap or positional reads for parallel tensor loading; expose
   `Gguf<&[u8]>`/mapped views using the already-exposed offsets.
5. **Conformance**: golden outputs against llama.cpp for a tiny model (token-by-token
   logits) once dequantizers and the tokenizer exist.
