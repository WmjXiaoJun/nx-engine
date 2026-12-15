//! Low-level GGUF decoding: a position-tracking reader over `Read + Seek`, plus the
//! metadata-value and tensor-info readers.
//!
//! All multi-byte fields are little-endian. Every read is bounds-checked against the file
//! length before allocating, so truncated or malicious inputs produce structured errors
//! (`Truncated`, `LimitExceeded`, ...) instead of panics or huge allocations.

use std::io::{Read, Seek, SeekFrom};

use crate::error::{Error, ErrorKind, Result};
use crate::ggml::GgmlType;
use crate::gguf::TensorInfo;
use crate::value::{Array, GgufString, Value, ValueType};
use crate::{
    MAX_ARRAY_DEPTH, MAX_ARRAY_ELEMENTS, MAX_DIMS, MAX_METADATA_KEY_BYTES, MAX_STRING_BYTES,
    MAX_TENSOR_NAME_BYTES,
};

/// Rounds `offset` up to the next multiple of `alignment`.
///
/// Returns `None` if the aligned offset would overflow `u64`. `alignment` must be a non-zero
/// power of two (the parser validates `general.alignment` before calling this).
pub(crate) fn align_up(offset: u64, alignment: u64) -> Option<u64> {
    debug_assert!(alignment.is_power_of_two());
    let remainder = offset % alignment;
    if remainder == 0 {
        Some(offset)
    } else {
        offset.checked_add(alignment - remainder)
    }
}

/// A bounds-checked cursor over a `Read + Seek` source that also tracks absolute offsets.
pub(crate) struct Reader<R> {
    inner: R,
    pos: u64,
    len: u64,
}

impl<R: Read + Seek> Reader<R> {
    /// Wraps `inner`, determining its length by seeking to the end and then rewinding to 0.
    pub(crate) fn new(mut inner: R) -> Result<Self> {
        let len = inner
            .seek(SeekFrom::End(0))
            .map_err(|error| Error::io(None, error))?;
        inner
            .seek(SeekFrom::Start(0))
            .map_err(|error| Error::io(None, error))?;
        Ok(Self {
            inner,
            pos: 0,
            len,
        })
    }

    /// Current absolute position in the file.
    pub(crate) fn pos(&self) -> u64 {
        self.pos
    }

    /// Total length of the file in bytes.
    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    /// Bytes left before the end of the file.
    pub(crate) fn remaining(&self) -> u64 {
        self.len.saturating_sub(self.pos)
    }

    /// Seeks to an absolute file offset.
    pub(crate) fn seek_to(&mut self, pos: u64) -> Result<()> {
        if pos > self.len {
            return Err(Error::new(ErrorKind::Truncated {
                needed: 0,
                available: self.remaining(),
            })
            .at(self.pos));
        }
        self.inner
            .seek(SeekFrom::Start(pos))
            .map_err(|error| Error::io(None, error).at(pos))?;
        self.pos = pos;
        Ok(())
    }

    /// Reads exactly `buf.len()` bytes, advancing the position.
    ///
    /// The bounds check happens before the read: if the file does not contain enough bytes,
    /// `Truncated` is returned and nothing is allocated by this method.
    pub(crate) fn fill(&mut self, buf: &mut [u8]) -> Result<()> {
        let start = self.pos;
        let needed = buf.len() as u64;
        let available = self.remaining();
        if needed > available {
            return Err(Error::new(ErrorKind::Truncated { needed, available }).at(start));
        }
        match self.inner.read_exact(buf) {
            Ok(()) => {
                self.pos += needed;
                Ok(())
            }
            // The source shrank or lied about its length (e.g. a concurrent truncation);
            // present it as truncation rather than an opaque I/O error.
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                Err(Error::new(ErrorKind::Truncated {
                    needed,
                    available: 0,
                })
                .at(start))
            }
            Err(error) => Err(Error::io(None, error).at(start)),
        }
    }

    fn read_fixed<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut buf = [0u8; N];
        self.fill(&mut buf)?;
        Ok(buf)
    }

    pub(crate) fn read_u8(&mut self) -> Result<u8> {
        Ok(self.read_fixed::<1>()?[0])
    }

    fn read_i8(&mut self) -> Result<i8> {
        Ok(self.read_u8()? as i8)
    }

    fn read_u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.read_fixed::<2>()?))
    }

    fn read_i16(&mut self) -> Result<i16> {
        Ok(i16::from_le_bytes(self.read_fixed::<2>()?))
    }

    pub(crate) fn read_u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.read_fixed::<4>()?))
    }

    fn read_i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.read_fixed::<4>()?))
    }

    pub(crate) fn read_u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.read_fixed::<8>()?))
    }

    fn read_i64(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(self.read_fixed::<8>()?))
    }

    fn read_f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.read_fixed::<4>()?))
    }

    fn read_f64(&mut self) -> Result<f64> {
        Ok(f64::from_le_bytes(self.read_fixed::<8>()?))
    }

    fn read_bool(&mut self) -> Result<bool> {
        let offset = self.pos;
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            value => Err(Error::new(ErrorKind::InvalidBool { value }).at(offset)),
        }
    }

    /// Reads an `u64`-length-prefixed byte string and enforces `max` bytes.
    fn read_string(&mut self, max: u64, what: &'static str) -> Result<GgufString> {
        let length_offset = self.pos;
        let length = self.read_u64()?;
        if length > max {
            return Err(
                Error::new(ErrorKind::LimitExceeded {
                    what,
                    value: length,
                    limit: max,
                })
                .at(length_offset),
            );
        }
        let Ok(length_usize) = usize::try_from(length) else {
            return Err(
                Error::new(ErrorKind::LimitExceeded {
                    what,
                    value: length,
                    limit: max,
                })
                .at(length_offset),
            );
        };
        let available = self.remaining();
        if length > available {
            return Err(
                Error::new(ErrorKind::Truncated {
                    needed: length,
                    available,
                })
                .at(self.pos),
            );
        }
        let mut bytes = vec![0u8; length_usize];
        self.fill(&mut bytes)?;
        Ok(GgufString::from_bytes(bytes))
    }

    /// Reads one metadata `(key, value)` pair.
    pub(crate) fn read_metadata_kv(&mut self) -> Result<(String, Value)> {
        let key_offset = self.pos();
        let key_bytes = self.read_string(MAX_METADATA_KEY_BYTES, "metadata key length")?;
        let Ok(key) = std::str::from_utf8(key_bytes.as_bytes()) else {
            return Err(Error::new(ErrorKind::InvalidUtf8 {
                what: "metadata key",
            })
            .at(key_offset));
        };
        if key.is_empty() {
            return Err(
                Error::new(ErrorKind::InvalidMetadataKey {
                    reason: "metadata key must not be empty",
                })
                .at(key_offset),
            );
        }
        let key = key.to_owned();
        let value = self
            .read_value(0)
            .map_err(|error| error.with_key(key.clone()))?;
        Ok((key, value))
    }

    fn read_value(&mut self, depth: u32) -> Result<Value> {
        let type_offset = self.pos();
        let raw_type = self.read_u32()?;
        let value_type = ValueType::from_code(raw_type).ok_or_else(|| {
            Error::new(ErrorKind::UnknownValueType {
                value_type: raw_type,
            })
            .at(type_offset)
        })?;
        self.read_typed_value(value_type, depth)
    }

    fn read_typed_value(&mut self, value_type: ValueType, depth: u32) -> Result<Value> {
        Ok(match value_type {
            ValueType::U8 => Value::U8(self.read_u8()?),
            ValueType::I8 => Value::I8(self.read_i8()?),
            ValueType::U16 => Value::U16(self.read_u16()?),
            ValueType::I16 => Value::I16(self.read_i16()?),
            ValueType::U32 => Value::U32(self.read_u32()?),
            ValueType::I32 => Value::I32(self.read_i32()?),
            ValueType::F32 => Value::F32(self.read_f32()?),
            ValueType::Bool => Value::Bool(self.read_bool()?),
            ValueType::String => Value::String(
                self.read_string(MAX_STRING_BYTES, "metadata string length")?,
            ),
            ValueType::Array => Value::Array(self.read_array(depth)?),
            ValueType::U64 => Value::U64(self.read_u64()?),
            ValueType::I64 => Value::I64(self.read_i64()?),
            ValueType::F64 => Value::F64(self.read_f64()?),
        })
    }

    fn read_array(&mut self, depth: u32) -> Result<Array> {
        let array_offset = self.pos();
        if depth >= MAX_ARRAY_DEPTH {
            return Err(Error::new(ErrorKind::LimitExceeded {
                what: "array nesting depth",
                value: u64::from(depth) + 1,
                limit: u64::from(MAX_ARRAY_DEPTH),
            })
            .at(array_offset));
        }
        // GGUF array payload: element_type (u32) FIRST, then count (u64), then the elements.
        // (See the `gguf_metadata_value_t.array` struct in the spec and `_get_field_parts` in
        // llama.cpp's gguf-py reader: `raw_itype = get(u32); alen = get(u64)`.)
        let element_type_offset = self.pos();
        let raw_element_type = self.read_u32()?;
        let element_type = ValueType::from_code(raw_element_type).ok_or_else(|| {
            Error::new(ErrorKind::UnknownValueType {
                value_type: raw_element_type,
            })
            .at(element_type_offset)
        })?;
        let count_offset = self.pos();
        let count = self.read_u64()?;
        if count > MAX_ARRAY_ELEMENTS {
            return Err(Error::new(ErrorKind::LimitExceeded {
                what: "array element count",
                value: count,
                limit: MAX_ARRAY_ELEMENTS,
            })
            .at(count_offset));
        }
        // Every element needs at least `min_encoded_size` bytes, so a count that cannot
        // possibly fit in the remaining file is rejected before allocating anything. This
        // also catches truncated arrays early with a useful `needed`/`available` report.
        let min_bytes = count.saturating_mul(element_type.min_encoded_size());
        let available = self.remaining();
        if min_bytes > available {
            return Err(
                Error::new(ErrorKind::Truncated {
                    needed: min_bytes,
                    available,
                })
                .at(self.pos()),
            );
        }
        let count_usize = usize::try_from(count).map_err(|_| {
            Error::new(ErrorKind::LimitExceeded {
                what: "array element count",
                value: count,
                limit: MAX_ARRAY_ELEMENTS,
            })
            .at(array_offset)
        })?;
        let mut values: Vec<Value> = Vec::new();
        values.try_reserve_exact(count_usize).map_err(|_| {
            Error::new(ErrorKind::AllocationFailed {
                what: "metadata array",
                requested: (count_usize.saturating_mul(std::mem::size_of::<Value>())) as u64,
            })
            .at(array_offset)
        })?;
        for _ in 0..count {
            values.push(self.read_typed_value(element_type, depth + 1)?);
        }
        Ok(Array::from_parts(element_type, values))
    }

    /// Reads one tensor info, validating dimensions, block layout and offset alignment.
    ///
    /// Bounds inside the data section and overlap checks happen in
    /// [`crate::Gguf::from_reader`] once the data section start is known.
    pub(crate) fn read_tensor_info(&mut self, alignment: u64) -> Result<TensorInfo> {
        let name_offset = self.pos();
        let name_bytes = self.read_string(MAX_TENSOR_NAME_BYTES, "tensor name length")?;
        let Ok(name) = std::str::from_utf8(name_bytes.as_bytes()) else {
            return Err(Error::new(ErrorKind::InvalidUtf8 {
                what: "tensor name",
            })
            .at(name_offset));
        };
        let name = name.to_owned();
        if name.is_empty() {
            return Err(
                Error::new(ErrorKind::InvalidTensorName {
                    reason: "tensor name must not be empty",
                })
                .at(name_offset),
            );
        }

        let dims_offset = self.pos();
        let n_dims = self.read_u32()?;
        if n_dims == 0 || n_dims > MAX_DIMS {
            return Err(Error::new(ErrorKind::InvalidTensorDims { n_dims })
                .at(dims_offset)
                .with_tensor(name));
        }
        let mut dims = Vec::with_capacity(n_dims as usize);
        let mut n_elements: u64 = 1;
        for dim_index in 0..n_dims as usize {
            let dim_offset = self.pos();
            let dim = self.read_u64()?;
            if dim == 0 {
                return Err(
                    Error::new(ErrorKind::ZeroTensorDimension { dim: dim_index })
                        .at(dim_offset)
                        .with_tensor(name),
                );
            }
            match n_elements.checked_mul(dim) {
                Some(product) => n_elements = product,
                None => {
                    return Err(Error::new(ErrorKind::TensorDimensionOverflow)
                        .at(dim_offset)
                        .with_tensor(name));
                }
            }
            dims.push(dim);
        }

        let type_offset = self.pos();
        let raw_type = self.read_u32()?;
        let ggml_type = GgmlType::from_code(raw_type).ok_or_else(|| {
            Error::new(ErrorKind::UnknownTensorType {
                ggml_type: raw_type,
            })
            .at(type_offset)
            .with_tensor(name.clone())
        })?;
        let block_size = ggml_type.block_size();
        if !n_elements.is_multiple_of(block_size) {
            return Err(Error::new(ErrorKind::TensorSizeNotBlockMultiple {
                n_elements,
                block_size,
            })
            .at(type_offset)
            .with_tensor(name));
        }
        // Quantized blocks never cross a row boundary, so `ne[0]` (dims[0]) must be a
        // multiple of the block size as well, not just the total element count.
        if block_size > 1 && !dims[0].is_multiple_of(block_size) {
            let row_len = dims[0];
            return Err(Error::new(ErrorKind::TensorRowNotBlockMultiple {
                row_len,
                block_size,
            })
            .at(type_offset)
            .with_tensor(name));
        }
        let n_blocks = n_elements / block_size;
        let byte_len = match n_blocks.checked_mul(ggml_type.type_size()) {
            Some(byte_len) => byte_len,
            None => {
                return Err(Error::new(ErrorKind::TensorDimensionOverflow)
                    .at(type_offset)
                    .with_tensor(name));
            }
        };

        let offset_offset = self.pos();
        let offset = self.read_u64()?;
        if !offset.is_multiple_of(alignment) {
            return Err(Error::new(ErrorKind::TensorOffsetUnaligned { offset, alignment })
                .at(offset_offset)
                .with_tensor(name));
        }

        Ok(TensorInfo {
            name,
            dims,
            ggml_type,
            offset,
            absolute_offset: 0,
            byte_len,
            n_elements,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_up_rounds_and_detects_overflow() {
        assert_eq!(align_up(0, 32), Some(0));
        assert_eq!(align_up(1, 32), Some(32));
        assert_eq!(align_up(31, 32), Some(32));
        assert_eq!(align_up(32, 32), Some(32));
        assert_eq!(align_up(33, 32), Some(64));
        assert_eq!(align_up(24, 8), Some(24));
        assert_eq!(align_up(u64::MAX - 31, 32), Some(u64::MAX - 31)); // already aligned? no:
        // u64::MAX - 31 == 0xFFFF_FFFF_FFFF_FFE0, divisible by 32.
        assert_eq!(align_up(u64::MAX, 32), None);
        assert_eq!(align_up(u64::MAX - 1, 32), None);
    }
}
