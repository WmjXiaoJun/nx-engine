//! The high-level [`Gguf`] reader: header, metadata, tensor directory and on-demand tensor
//! data access.

use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::path::Path;

use crate::dequant::dequantize;
use crate::error::{Error, ErrorKind, Result};
use crate::ggml::GgmlType;
use crate::model::{ModelMetadata, TokenizerMetadata};
use crate::parser::{Reader, align_up};
use crate::value::{Metadata, Value};
use crate::{
    DEFAULT_ALIGNMENT, GGUF_MAGIC, MAX_ALIGNMENT, MAX_METADATA_KV, MAX_TENSORS,
};

/// Size of the chunk used when dequantizing a tensor directly from the file (about 1 MiB of
/// raw data per chunk). This keeps peak memory close to the `f32` output size instead of
/// holding a full raw copy plus the output.
const DEQUANT_CHUNK_BYTES: u64 = 1 << 20;

/// Description of one tensor from the GGUF tensor directory.
///
/// `dims` are in GGUF/ggml order: `dims[0]` is the fastest-varying dimension (`ne[0]`), and
/// `n_elements` is the product of all dimensions. `byte_len` is the encoded size in the
/// file (for quantized types it is derived from the block layout, not from `n_elements * 4`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TensorInfo {
    /// Tensor name, e.g. `"blk.0.attn_q.weight"`.
    pub name: String,
    /// Dimensions in GGUF order (`dims[0]` == `ne[0]` is the fastest-varying dimension).
    pub dims: Vec<u64>,
    /// ggml element type of the stored data.
    pub ggml_type: GgmlType,
    /// Offset of the tensor data **relative to the start of the tensor data section**.
    pub offset: u64,
    /// Offset of the tensor data **relative to the start of the file**
    /// (`data_offset + offset`).
    pub absolute_offset: u64,
    /// Number of bytes the tensor occupies in the file.
    pub byte_len: u64,
    /// Product of `dims` (number of logical elements).
    pub n_elements: u64,
}

impl TensorInfo {
    /// Number of dimensions (`dims.len()`).
    pub fn n_dims(&self) -> usize {
        self.dims.len()
    }

    /// Whether [`Gguf::read_tensor_f32`] can dequantize this tensor.
    pub fn is_dequantizable(&self) -> bool {
        self.ggml_type.is_dequantizable()
    }
}

/// A parsed GGUF file: header, metadata and tensor directory plus the ability to read tensor
/// data on demand.
///
/// `R` is the underlying reader. [`Gguf::open`] returns `Gguf<File>`; [`Gguf::from_bytes`]
/// and [`Gguf::from_reader`] allow in-memory sources. Only the metadata/tensor directory is
/// kept in memory; tensor payloads are read lazily and never cached.
///
/// # Validation performed while opening
///
/// * magic (`GGUF`), version (2 or 3), little-endian only;
/// * `tensor_count` / `metadata_kv_count` limits, duplicate metadata keys, duplicate tensor
///   names;
/// * every metadata value type and array element type is known, `BOOL` is 0 or 1, string
///   and array lengths are within their limits and the remaining file size;
/// * tensor count/dimensions (1..=4 non-zero dims, no element-count overflow), known ggml
///   type, total element count and row length (`ne[0]`) divisible by the type's block size;
/// * `general.alignment` (default 32, must be a non-zero power of two);
/// * tensor data offset aligned to `general.alignment`, inside the data section, and not
///   overlapping another tensor's data.
pub struct Gguf<R = File> {
    reader: Reader<R>,
    version: u32,
    alignment: u64,
    data_offset: u64,
    metadata: Metadata,
    tensors: Vec<TensorInfo>,
    tensor_index: HashMap<String, usize>,
}

impl Gguf<File> {
    /// Opens a GGUF file from disk.
    ///
    /// Only the header, metadata and tensor directory are read here; tensor data is read on
    /// demand by [`Gguf::read_tensor_raw`] / [`Gguf::read_tensor_f32`].
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let file = File::open(path).map_err(|error| Error::io(Some(path.to_path_buf()), error))?;
        Self::from_reader(file)
    }
}

impl Gguf<Cursor<Vec<u8>>> {
    /// Parses a GGUF file that is already in memory (useful for tests and small embedded
    /// models). The bytes are copied once; tensor reads then slice from memory through the
    /// same `Read + Seek` path as file-backed models.
    pub fn from_bytes(bytes: impl AsRef<[u8]>) -> Result<Self> {
        Self::from_reader(Cursor::new(bytes.as_ref().to_vec()))
    }
}

impl<R: Read + Seek> Gguf<R> {
    /// Parses the header, metadata and tensor directory from `reader`.
    ///
    /// The reader's current position is ignored: parsing starts at byte 0, and the reader's
    /// length is obtained by seeking to the end.
    pub fn from_reader(reader: R) -> Result<Self> {
        let mut reader = Reader::new(reader)?;

        // --- Header -------------------------------------------------------------
        let mut magic = [0u8; 4];
        reader.fill(&mut magic)?;
        if magic != GGUF_MAGIC {
            return Err(Error::new(ErrorKind::BadMagic { found: magic }).at(0));
        }

        let version_offset = reader.pos();
        let version = reader.read_u32()?;
        if !crate::SUPPORTED_VERSIONS.contains(&version) {
            let swapped = version.swap_bytes();
            if crate::SUPPORTED_VERSIONS.contains(&swapped) {
                // Bytes 00 00 00 03 read as little-endian give 0x03000000; a v3 big-endian
                // header is recognisable this way.
                return Err(
                    Error::new(ErrorKind::UnsupportedEndianness { version: swapped })
                        .at(version_offset),
                );
            }
            return Err(Error::new(ErrorKind::UnsupportedVersion { version }).at(version_offset));
        }

        let tensor_count_offset = reader.pos();
        let tensor_count = reader.read_u64()?;
        let metadata_count_offset = reader.pos();
        let metadata_count = reader.read_u64()?;

        if tensor_count > MAX_TENSORS {
            return Err(Error::new(ErrorKind::LimitExceeded {
                what: "tensor count",
                value: tensor_count,
                limit: MAX_TENSORS,
            })
            .at(tensor_count_offset));
        }
        if metadata_count > MAX_METADATA_KV {
            return Err(Error::new(ErrorKind::LimitExceeded {
                what: "metadata key-value count",
                value: metadata_count,
                limit: MAX_METADATA_KV,
            })
            .at(metadata_count_offset));
        }

        // --- Metadata -----------------------------------------------------------
        // Do not pre-trust the declared counts for allocation: a tiny file may claim a large
        // (but within-limit) count and fail on the first read. Capacity is capped and grows
        // only as entries are actually parsed.
        let initial_capacity = usize::try_from(metadata_count.min(1024)).unwrap_or(1024);
        let mut entries: Vec<(String, Value)> = Vec::with_capacity(initial_capacity);
        let mut index: HashMap<String, usize> = HashMap::with_capacity(initial_capacity);
        for _ in 0..metadata_count {
            let kv_offset = reader.pos();
            let (key, value) = reader.read_metadata_kv()?;
            if index.contains_key(&key) {
                return Err(
                    Error::new(ErrorKind::DuplicateMetadataKey)
                        .at(kv_offset)
                        .with_key(key),
                );
            }
            index.insert(key.clone(), entries.len());
            entries.push((key, value));
        }
        let metadata = Metadata::from_parts(entries, index);

        // --- Alignment ----------------------------------------------------------
        let alignment = match metadata.get("general.alignment") {
            None => DEFAULT_ALIGNMENT,
            Some(_) => {
                let alignment = u64::from(metadata.get_u32("general.alignment")?);
                if alignment == 0 || !alignment.is_power_of_two() {
                    return Err(
                        Error::new(ErrorKind::InvalidAlignment { alignment })
                            .with_key("general.alignment"),
                    );
                }
                if alignment > MAX_ALIGNMENT {
                    return Err(Error::new(ErrorKind::LimitExceeded {
                        what: "general.alignment",
                        value: alignment,
                        limit: MAX_ALIGNMENT,
                    })
                    .with_key("general.alignment"));
                }
                alignment
            }
        };

        // --- Tensor infos -------------------------------------------------------
        let initial_capacity = usize::try_from(tensor_count.min(4096)).unwrap_or(4096);
        let mut tensors: Vec<TensorInfo> = Vec::with_capacity(initial_capacity);
        let mut tensor_index: HashMap<String, usize> = HashMap::with_capacity(initial_capacity);
        for _ in 0..tensor_count {
            let info_offset = reader.pos();
            let info = reader.read_tensor_info(alignment)?;
            if tensor_index.contains_key(&info.name) {
                return Err(Error::new(ErrorKind::DuplicateTensorName)
                    .at(info_offset)
                    .with_tensor(info.name));
            }
            tensor_index.insert(info.name.clone(), tensors.len());
            tensors.push(info);
        }

        // --- Data section -------------------------------------------------------
        let info_end = reader.pos();
        let data_offset = align_up(info_end, alignment).ok_or_else(|| {
            Error::new(ErrorKind::AlignmentOverflow { alignment }).at(info_end)
        })?;
        let file_len = reader.len();
        // If there are no tensors the (possibly padded) data offset may lie beyond EOF; that
        // is harmless because nothing will read there. With tensors, the bounds check below
        // fails with `TensorOutOfBounds` since `data_len` is then 0.
        let data_len = file_len.saturating_sub(data_offset);

        for tensor in &mut tensors {
            let end = tensor.offset.checked_add(tensor.byte_len);
            let in_bounds = matches!(end, Some(end) if end <= data_len);
            if !in_bounds {
                let mut error = Error::new(ErrorKind::TensorOutOfBounds {
                    offset: tensor.offset,
                    len: tensor.byte_len,
                    data_len,
                });
                if let Some(absolute) = data_offset.checked_add(tensor.offset) {
                    error = error.at(absolute);
                }
                return Err(error.with_tensor(tensor.name.clone()));
            }
            // Safe: offset + byte_len <= data_len <= file_len - data_offset.
            tensor.absolute_offset = data_offset + tensor.offset;
        }

        // Overlap check: sort by offset and require each tensor to end where the next may
        // begin. The bounds check above guarantees `offset + byte_len` cannot overflow.
        let mut order: Vec<usize> = (0..tensors.len()).collect();
        order.sort_unstable_by_key(|&index| tensors[index].offset);
        for pair in order.windows(2) {
            let first = &tensors[pair[0]];
            let second = &tensors[pair[1]];
            let first_end = first.offset + first.byte_len;
            if first_end > second.offset {
                return Err(Error::new(ErrorKind::TensorOverlap {
                    first: first.name.clone(),
                    first_end,
                    second: second.name.clone(),
                    second_offset: second.offset,
                })
                .at(data_offset.saturating_add(second.offset)));
            }
        }

        Ok(Self {
            reader,
            version,
            alignment,
            data_offset,
            metadata,
            tensors,
            tensor_index,
        })
    }

    /// GGUF format version (2 or 3).
    pub fn version(&self) -> u32 {
        self.version
    }

    /// Total file length in bytes.
    pub fn file_len(&self) -> u64 {
        self.reader.len()
    }

    /// Effective `general.alignment` (default 32) in bytes.
    pub fn alignment(&self) -> u64 {
        self.alignment
    }

    /// Absolute file offset where the tensor data section starts.
    pub fn data_offset(&self) -> u64 {
        self.data_offset
    }

    /// The metadata table.
    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    /// All tensor infos in file order.
    pub fn tensor_infos(&self) -> &[TensorInfo] {
        &self.tensors
    }

    /// Number of tensors.
    pub fn tensor_count(&self) -> usize {
        self.tensors.len()
    }

    /// Looks up a tensor info by name, returning `None` if absent.
    pub fn tensor_info(&self, name: &str) -> Option<&TensorInfo> {
        let index = *self.tensor_index.get(name)?;
        self.tensors.get(index)
    }

    /// Looks up a tensor info by name, or returns [`ErrorKind::TensorNotFound`].
    pub fn tensor(&self, name: &str) -> Result<&TensorInfo> {
        let index = self.tensor_index_of(name)?;
        Ok(&self.tensors[index])
    }

    /// Looks up a tensor info by index, or returns [`ErrorKind::TensorIndexOutOfBounds`].
    pub fn tensor_info_at(&self, index: usize) -> Result<&TensorInfo> {
        self.tensors.get(index).ok_or_else(|| {
            Error::new(ErrorKind::TensorIndexOutOfBounds {
                index,
                count: self.tensors.len(),
            })
        })
    }

    /// Reads the raw bytes of a tensor by name, exactly as stored in the file (quantized
    /// tensors are returned quantized).
    pub fn read_tensor_raw(&mut self, name: &str) -> Result<Vec<u8>> {
        let index = self.tensor_index_of(name)?;
        self.read_tensor_raw_at(index)
    }

    /// Reads the raw bytes of a tensor by index, exactly as stored in the file.
    pub fn read_tensor_raw_at(&mut self, index: usize) -> Result<Vec<u8>> {
        let (name, absolute_offset, byte_len) = {
            let info = self.tensor_info_at(index)?;
            (info.name.clone(), info.absolute_offset, info.byte_len)
        };
        let len = usize::try_from(byte_len).map_err(|_| {
            Error::new(ErrorKind::LimitExceeded {
                what: "tensor byte length",
                value: byte_len,
                limit: usize::MAX as u64,
            })
            .with_tensor(name.clone())
        })?;
        let mut buf: Vec<u8> = Vec::new();
        buf.try_reserve_exact(len).map_err(|_| {
            Error::new(ErrorKind::AllocationFailed {
                what: "raw tensor buffer",
                requested: byte_len,
            })
            .with_tensor(name.clone())
        })?;
        buf.resize(len, 0);
        self.reader
            .seek_to(absolute_offset)
            .map_err(|error| error.with_tensor(name.clone()))?;
        self.reader
            .fill(&mut buf)
            .map_err(|error| error.with_tensor(name))?;
        Ok(buf)
    }

    /// Reads a tensor by name and dequantizes it to `f32` values in GGML element order
    /// (`dims[0]` fastest).
    ///
    /// Supports `F32`, `F16`, `Q4_0` and `Q8_0`. Other known ggml types (e.g. `Q4_K`) return
    /// [`ErrorKind::UnsupportedDequantization`]; use [`Gguf::read_tensor_raw`] for those.
    ///
    /// The raw data is streamed from the file in block-aligned chunks, so peak memory is the
    /// `f32` output (4 bytes per element) plus a small chunk buffer rather than the whole raw
    /// tensor on top of the output.
    pub fn read_tensor_f32(&mut self, name: &str) -> Result<Vec<f32>> {
        let index = self.tensor_index_of(name)?;
        self.read_tensor_f32_at(index)
    }

    /// Dequantizes a tensor by index to `f32`. See [`Gguf::read_tensor_f32`].
    pub fn read_tensor_f32_at(&mut self, index: usize) -> Result<Vec<f32>> {
        let (name, ggml_type, n_elements, absolute_offset) = {
            let info = self.tensor_info_at(index)?;
            (
                info.name.clone(),
                info.ggml_type,
                info.n_elements,
                info.absolute_offset,
            )
        };

        if !ggml_type.is_dequantizable() {
            return Err(Error::new(ErrorKind::UnsupportedDequantization { ggml_type })
                .at(absolute_offset)
                .with_tensor(name));
        }

        let n = usize::try_from(n_elements).map_err(|_| {
            Error::new(ErrorKind::LimitExceeded {
                what: "tensor element count",
                value: n_elements,
                limit: usize::MAX as u64,
            })
            .with_tensor(name.clone())
        })?;
        let mut out: Vec<f32> = Vec::new();
        out.try_reserve_exact(n).map_err(|_| {
            Error::new(ErrorKind::AllocationFailed {
                what: "f32 tensor buffer",
                requested: (n as u64).saturating_mul(4),
            })
            .with_tensor(name.clone())
        })?;

        let block_size = ggml_type.block_size();
        let type_size = ggml_type.type_size();
        let total_blocks = n_elements / block_size;
        let max_blocks_per_chunk = (DEQUANT_CHUNK_BYTES / type_size).max(1);

        self.reader
            .seek_to(absolute_offset)
            .map_err(|error| error.with_tensor(name.clone()))?;

        let mut buf: Vec<u8> = Vec::new();
        let mut done_blocks: u64 = 0;
        while done_blocks < total_blocks {
            let blocks = max_blocks_per_chunk.min(total_blocks - done_blocks);
            // blocks <= DEQUANT_CHUNK_BYTES / type_size + 1, so this is a small, bounded
            // chunk (about 1 MiB). All products fit in u64 by the parse-time validation.
            let chunk_bytes = blocks * type_size;
            let chunk_elements = blocks * block_size;
            buf.resize(chunk_bytes as usize, 0);
            self.reader
                .fill(&mut buf)
                .map_err(|error| error.with_tensor(name.clone()))?;
            let values = dequantize(ggml_type, &buf, chunk_elements as usize)
                .map_err(|error| error.with_tensor(name.clone()))?;
            out.extend_from_slice(&values);
            done_blocks += blocks;
        }
        debug_assert_eq!(out.len(), n);
        Ok(out)
    }

    /// Returns the architecture-aware metadata helper.
    ///
    /// Fails with [`ErrorKind::MissingMetadata`] if `general.architecture` is absent.
    pub fn model(&self) -> Result<ModelMetadata<'_>> {
        ModelMetadata::new(&self.metadata)
    }

    /// Returns the tokenizer metadata helper. Never fails: individual accessors inspect the
    /// `tokenizer.*` keys as needed.
    pub fn tokenizer(&self) -> TokenizerMetadata<'_> {
        TokenizerMetadata::new(&self.metadata)
    }

    fn tensor_index_of(&self, name: &str) -> Result<usize> {
        self.tensor_index
            .get(name)
            .copied()
            .ok_or_else(|| Error::new(ErrorKind::TensorNotFound).with_tensor(name))
    }
}

impl<R: Read + Seek> fmt::Debug for Gguf<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gguf")
            .field("version", &self.version)
            .field("file_len", &self.reader.len())
            .field("alignment", &self.alignment)
            .field("data_offset", &self.data_offset)
            .field("metadata_count", &self.metadata.len())
            .field("tensor_count", &self.tensors.len())
            .finish()
    }
}
