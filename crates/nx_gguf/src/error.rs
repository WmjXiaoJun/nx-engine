//! Structured error type for GGUF parsing, tensor access and metadata helpers.
//!
//! [`Error`] separates the *cause* ([`ErrorKind`]) from the *context* (file offset, tensor
//! name, metadata key, array index). Callers can match on `err.kind()` and still render or
//! log `err` (its `Display` includes all available context).

use std::fmt;
use std::io;
use std::path::PathBuf;

use crate::ggml::GgmlType;
use crate::value::ValueType;

/// Convenience result alias used throughout this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// The specific cause of a failure.
///
/// Marked `#[non_exhaustive]`: new checks may add variants in the future, so downstream
/// matches should include a wildcard arm.
#[derive(Debug)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The underlying [`std::io::Read`]/[`std::io::Seek`] source failed.
    Io {
        /// File path, when the source came from [`crate::Gguf::open`].
        path: Option<PathBuf>,
        /// The original I/O error.
        source: io::Error,
    },
    /// The file does not start with the four bytes `GGUF`.
    BadMagic {
        /// The four bytes that were found instead.
        found: [u8; 4],
    },
    /// The format version is not 2 or 3.
    UnsupportedVersion {
        /// The version read from the header.
        version: u32,
    },
    /// The file is big-endian; only little-endian GGUF files are supported.
    UnsupportedEndianness {
        /// The version after byte-swapping the header field (2 or 3).
        version: u32,
    },
    /// The file ended before a field or payload could be read in full.
    Truncated {
        /// Bytes required for the field or payload.
        needed: u64,
        /// Bytes left in the file at the point the read started.
        available: u64,
    },
    /// A count or length exceeds the parser's safety limit.
    LimitExceeded {
        /// What was being read (e.g. `"tensor count"`, `"array element count"`).
        what: &'static str,
        /// The value found in the file.
        value: u64,
        /// The largest accepted value.
        limit: u64,
    },
    /// A metadata value type code is not one of the 13 known types (0..=12).
    UnknownValueType {
        /// The raw type code.
        value_type: u32,
    },
    /// A ggml tensor type code is not known to this crate.
    UnknownTensorType {
        /// The raw ggml type code.
        ggml_type: u32,
    },
    /// The tensor type is known (its layout can be validated) but dequantization is not
    /// implemented for it.
    UnsupportedDequantization {
        /// The tensor type that cannot be dequantized.
        ggml_type: GgmlType,
    },
    /// A key or name was not valid UTF-8.
    InvalidUtf8 {
        /// What was being decoded (e.g. `"metadata key"`, `"token string"`).
        what: &'static str,
    },
    /// A metadata `BOOL` value was neither 0 nor 1.
    InvalidBool {
        /// The offending byte.
        value: u8,
    },
    /// A metadata key was rejected (currently: it was empty).
    InvalidMetadataKey {
        /// Why the key was rejected.
        reason: &'static str,
    },
    /// A tensor name was rejected (currently: it was empty).
    InvalidTensorName {
        /// Why the name was rejected.
        reason: &'static str,
    },
    /// `n_dims` is zero or larger than [`crate::MAX_DIMS`].
    InvalidTensorDims {
        /// The dimension count from the file.
        n_dims: u32,
    },
    /// A tensor dimension is zero.
    ZeroTensorDimension {
        /// Index of the zero dimension (`0` is `ne[0]`).
        dim: usize,
    },
    /// The tensor's element count or byte size overflowed `u64`.
    TensorDimensionOverflow,
    /// The total element count is not a multiple of the type's block size.
    TensorSizeNotBlockMultiple {
        /// Total number of elements.
        n_elements: u64,
        /// Elements per block for this tensor type.
        block_size: u64,
    },
    /// A row length (`dims[0]`, i.e. `ne[0]`) is not a multiple of the block size.
    ///
    /// Quantized blocks never cross row boundaries, so such a tensor cannot be laid out.
    TensorRowNotBlockMultiple {
        /// Length of the fastest-varying dimension (`ne[0]`).
        row_len: u64,
        /// Elements per block for this tensor type.
        block_size: u64,
    },
    /// A tensor's data offset is not a multiple of `general.alignment`.
    TensorOffsetUnaligned {
        /// The offset stored in the tensor info (relative to the data section).
        offset: u64,
        /// The global alignment in bytes.
        alignment: u64,
    },
    /// A tensor's data range does not fit inside the data section.
    TensorOutOfBounds {
        /// Offset of the tensor within the data section.
        offset: u64,
        /// Declared size of the tensor in bytes.
        len: u64,
        /// Size of the data section (`file_len - data_offset`).
        data_len: u64,
    },
    /// Two tensors have overlapping data ranges.
    TensorOverlap {
        /// Name of the tensor that ends later.
        first: String,
        /// End offset of `first` within the data section.
        first_end: u64,
        /// Name of the tensor that starts inside `first`.
        second: String,
        /// Start offset of `second` within the data section.
        second_offset: u64,
    },
    /// `general.alignment` is not a non-zero power of two.
    InvalidAlignment {
        /// The offending alignment value.
        alignment: u64,
    },
    /// Aligning the tensor data section start overflowed `u64`.
    AlignmentOverflow {
        /// The alignment in effect.
        alignment: u64,
    },
    /// The same metadata key appears more than once.
    DuplicateMetadataKey,
    /// The same tensor name appears more than once.
    DuplicateTensorName,
    /// A required metadata key is missing.
    MissingMetadata,
    /// A metadata value has the wrong type for the requested accessor.
    TypeMismatch {
        /// Description of what the accessor expected.
        expected: &'static str,
        /// Name of the value type that was found.
        found: &'static str,
    },
    /// A metadata array has a different element type than the accessor requires.
    ArrayElementTypeMismatch {
        /// Description of the expected element type.
        expected: &'static str,
        /// The element type declared by the array.
        found: ValueType,
    },
    /// A numeric metadata value is outside the range of the requested type.
    ValueOutOfRange {
        /// The value, rendered as text.
        value: String,
        /// The requested type (e.g. `"uint32"`).
        expected: &'static str,
    },
    /// A tensor name was not found in the directory.
    TensorNotFound,
    /// A tensor index is out of range.
    TensorIndexOutOfBounds {
        /// The requested index.
        index: usize,
        /// Number of tensors in the file.
        count: usize,
    },
    /// The raw tensor data passed to [`crate::dequantize`] does not match `n_elements`.
    DataSizeMismatch {
        /// Expected number of bytes.
        expected: u64,
        /// Actual number of bytes.
        actual: u64,
    },
    /// Tensor data length is not a multiple of the type's block byte size.
    DataLengthNotBlockMultiple {
        /// Bytes per block for the type.
        block_bytes: u64,
        /// Actual data length in bytes.
        actual: u64,
    },
    /// Model metadata is internally inconsistent (e.g. `head_count == 0`).
    InconsistentMetadata {
        /// Human-readable explanation.
        detail: String,
    },
    /// A buffer could not be allocated (size overflow or allocator failure).
    AllocationFailed {
        /// What the buffer was for.
        what: &'static str,
        /// Requested size in bytes.
        requested: u64,
    },
}

/// An error from parsing a GGUF file or accessing its data.
///
/// The `Display` implementation renders the [`ErrorKind`] followed by any context in
/// parentheses, e.g. `unexpected end of file: needed 8 byte(s), only 3 available (at byte
/// offset 40)`. The context can also be read programmatically through [`Error::offset`],
/// [`Error::tensor`], [`Error::key`] and [`Error::index`].
#[derive(Debug)]
pub struct Error {
    kind: ErrorKind,
    offset: Option<u64>,
    tensor: Option<String>,
    key: Option<String>,
    index: Option<usize>,
}

impl Error {
    pub(crate) fn new(kind: ErrorKind) -> Self {
        Self {
            kind,
            offset: None,
            tensor: None,
            key: None,
            index: None,
        }
    }

    pub(crate) fn io(path: Option<PathBuf>, source: io::Error) -> Self {
        Self::new(ErrorKind::Io { path, source })
    }

    /// Attaches the file offset at which the problem was detected.
    pub(crate) fn at(mut self, offset: u64) -> Self {
        self.offset = Some(offset);
        self
    }

    /// Attaches the name of the tensor involved.
    pub(crate) fn with_tensor(mut self, name: impl Into<String>) -> Self {
        self.tensor = Some(name.into());
        self
    }

    /// Attaches the metadata key involved.
    pub(crate) fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Attaches the index of an array element (or similar item) involved.
    pub(crate) fn with_index(mut self, index: usize) -> Self {
        self.index = Some(index);
        self
    }

    /// The specific cause of the failure.
    pub fn kind(&self) -> &ErrorKind {
        &self.kind
    }

    /// Consumes the error and returns its cause.
    pub fn into_kind(self) -> ErrorKind {
        self.kind
    }

    /// Byte offset in the file where the problem was detected, when known.
    pub fn offset(&self) -> Option<u64> {
        self.offset
    }

    /// Name of the tensor involved, when known.
    pub fn tensor(&self) -> Option<&str> {
        self.tensor.as_deref()
    }

    /// Metadata key involved, when known.
    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }

    /// Index of the array element (or other item) involved, when known.
    pub fn index(&self) -> Option<usize> {
        self.index
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.kind)?;
        let mut sep = " (";
        if let Some(offset) = self.offset {
            write!(f, "{sep}at byte offset {offset}")?;
            sep = "; ";
        }
        if let Some(tensor) = &self.tensor {
            write!(f, "{sep}tensor {tensor:?}")?;
            sep = "; ";
        }
        if let Some(key) = &self.key {
            write!(f, "{sep}key {key:?}")?;
            sep = "; ";
        }
        if let Some(index) = self.index {
            write!(f, "{sep}index {index}")?;
            sep = "; ";
        }
        if sep != " (" {
            write!(f, ")")?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            ErrorKind::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(source: io::Error) -> Self {
        Error::io(None, source)
    }
}

fn magic_display(found: &[u8; 4]) -> String {
    let hex = found
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ");
    let text: String = found
        .iter()
        .map(|&byte| {
            if byte.is_ascii_graphic() || byte == b' ' {
                char::from(byte)
            } else {
                '.'
            }
        })
        .collect();
    format!("0x{hex} ({text:?})")
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorKind::Io { path, source } => match path {
                Some(path) => write!(f, "I/O error for {}: {source}", path.display()),
                None => write!(f, "I/O error: {source}"),
            },
            ErrorKind::BadMagic { found } => write!(
                f,
                "invalid GGUF magic: expected \"GGUF\" (0x47 0x47 0x55 0x46), found {}",
                magic_display(found)
            ),
            ErrorKind::UnsupportedVersion { version } => write!(
                f,
                "unsupported GGUF version {version}: only versions 2 and 3 are supported"
            ),
            ErrorKind::UnsupportedEndianness { version } => write!(
                f,
                "big-endian GGUF v{version} is not supported; only little-endian files can be read"
            ),
            ErrorKind::Truncated { needed, available } => write!(
                f,
                "unexpected end of file: needed {needed} byte(s), only {available} available"
            ),
            ErrorKind::LimitExceeded { what, value, limit } => {
                write!(f, "{what} too large: {value} exceeds the parser limit of {limit}")
            }
            ErrorKind::UnknownValueType { value_type } => {
                write!(f, "unknown metadata value type {value_type}")
            }
            ErrorKind::UnknownTensorType { ggml_type } => {
                write!(f, "unknown ggml tensor type {ggml_type}")
            }
            ErrorKind::UnsupportedDequantization { ggml_type } => write!(
                f,
                "dequantization is not implemented for ggml type {} (code {}): only F32, F16, Q4_0 and Q8_0 are supported",
                ggml_type.name(),
                ggml_type.code()
            ),
            ErrorKind::InvalidUtf8 { what } => write!(f, "invalid UTF-8 in {what}"),
            ErrorKind::InvalidBool { value } => {
                write!(f, "invalid boolean value {value} in metadata (must be 0 or 1)")
            }
            ErrorKind::InvalidMetadataKey { reason } => write!(f, "invalid metadata key: {reason}"),
            ErrorKind::InvalidTensorName { reason } => write!(f, "invalid tensor name: {reason}"),
            ErrorKind::InvalidTensorDims { n_dims } => write!(
                f,
                "invalid tensor dimension count {n_dims}: must be between 1 and {}",
                crate::MAX_DIMS
            ),
            ErrorKind::ZeroTensorDimension { dim } => {
                write!(f, "tensor dimension {dim} is zero")
            }
            ErrorKind::TensorDimensionOverflow => {
                write!(f, "tensor element count or byte size overflows u64")
            }
            ErrorKind::TensorSizeNotBlockMultiple { n_elements, block_size } => write!(
                f,
                "tensor element count {n_elements} is not a multiple of the {block_size}-element block size"
            ),
            ErrorKind::TensorRowNotBlockMultiple { row_len, block_size } => write!(
                f,
                "tensor row length {row_len} (ne[0]) is not a multiple of the {block_size}-element block size"
            ),
            ErrorKind::TensorOffsetUnaligned { offset, alignment } => write!(
                f,
                "tensor data offset {offset} is not a multiple of alignment {alignment}"
            ),
            ErrorKind::TensorOutOfBounds { offset, len, data_len } => write!(
                f,
                "tensor data range [{offset}, {}) exceeds the {data_len}-byte data section",
                offset.saturating_add(*len)
            ),
            ErrorKind::TensorOverlap {
                first,
                first_end,
                second,
                second_offset,
            } => write!(
                f,
                "tensor data overlaps: {first:?} ends at offset {first_end} but {second:?} starts at offset {second_offset}"
            ),
            ErrorKind::InvalidAlignment { alignment } => write!(
                f,
                "invalid general.alignment {alignment}: must be a non-zero power of two"
            ),
            ErrorKind::AlignmentOverflow { alignment } => write!(
                f,
                "aligning the tensor data section to {alignment} bytes overflows the 64-bit file offset range"
            ),
            ErrorKind::DuplicateMetadataKey => write!(f, "duplicate metadata key"),
            ErrorKind::DuplicateTensorName => write!(f, "duplicate tensor name"),
            ErrorKind::MissingMetadata => write!(f, "missing required metadata key"),
            ErrorKind::TypeMismatch { expected, found } => {
                write!(f, "type mismatch: expected {expected}, found {found}")
            }
            ErrorKind::ArrayElementTypeMismatch { expected, found } => write!(
                f,
                "type mismatch: expected array of {expected}, found array of {}",
                found.name()
            ),
            ErrorKind::ValueOutOfRange { value, expected } => {
                write!(f, "value {value} is out of range for {expected}")
            }
            ErrorKind::TensorNotFound => write!(f, "tensor not found"),
            ErrorKind::TensorIndexOutOfBounds { index, count } => write!(
                f,
                "tensor index {index} is out of bounds: the file has {count} tensor(s)"
            ),
            ErrorKind::DataSizeMismatch { expected, actual } => write!(
                f,
                "tensor data size mismatch: expected {expected} byte(s), got {actual}"
            ),
            ErrorKind::DataLengthNotBlockMultiple { block_bytes, actual } => write!(
                f,
                "tensor data length {actual} is not a multiple of the {block_bytes}-byte block size"
            ),
            ErrorKind::InconsistentMetadata { detail } => {
                write!(f, "inconsistent model metadata: {detail}")
            }
            ErrorKind::AllocationFailed { what, requested } => write!(
                f,
                "could not allocate {requested} byte(s) for {what}"
            ),
        }
    }
}
