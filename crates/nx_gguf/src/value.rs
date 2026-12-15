//! GGUF metadata values, arrays and typed metadata accessors.
//!
//! Metadata is stored exactly as declared: every scalar type keeps its original width and
//! signedness, strings keep their raw bytes, and arrays keep their declared element type.
//! Typed accessors (`get_u32`, `get_str`, `get_string_array`, ...) are layered on top:
//!
//! * Integer getters widen between integer widths (the GGUF spec recommends readers accept
//!   either `uint32` or `uint64` for counts) and reject negatives / out-of-range values.
//! * Float getters accept `FLOAT32` or `FLOAT64`; `get_f32` narrows an `f64`.
//! * `get_str` validates UTF-8 on access. `get_bytes` returns the raw bytes, which is what
//!   tokenizer vocabularies may need in the wild.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::slice;

use crate::error::{Error, ErrorKind, Result};

/// A GGUF string: a length-prefixed byte sequence.
///
/// GGUF strings are nominally UTF-8, but tokenizer vocabularies in real models can contain
/// arbitrary bytes, so the raw bytes are preserved. Use [`GgufString::as_str`] to borrow it
/// as `&str` when the bytes are valid UTF-8, or [`GgufString::to_string_lossy`] for display.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct GgufString(Vec<u8>);

impl GgufString {
    /// Creates a string from raw bytes.
    pub fn from_bytes(bytes: impl Into<Vec<u8>>) -> Self {
        Self(bytes.into())
    }

    /// Borrows the raw bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Borrows the contents as UTF-8, if they are valid UTF-8.
    pub fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }

    /// Lossy UTF-8 view, replacing invalid sequences with `U+FFFD`.
    pub fn to_string_lossy(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.0)
    }

    /// Length in bytes.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the string has zero bytes.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Consumes the string and returns the raw bytes.
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

impl fmt::Debug for GgufString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GgufString({:?})", self.to_string_lossy())
    }
}

impl fmt::Display for GgufString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_string_lossy())
    }
}

impl From<&str> for GgufString {
    fn from(value: &str) -> Self {
        Self(value.as_bytes().to_vec())
    }
}

impl From<String> for GgufString {
    fn from(value: String) -> Self {
        Self(value.into_bytes())
    }
}

impl From<Vec<u8>> for GgufString {
    fn from(value: Vec<u8>) -> Self {
        Self(value)
    }
}

impl AsRef<[u8]> for GgufString {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// The on-disk type of a metadata value (`enum gguf_metadata_value_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum ValueType {
    /// Unsigned 8-bit integer (code 0).
    U8 = 0,
    /// Signed 8-bit integer (code 1).
    I8 = 1,
    /// Unsigned 16-bit integer (code 2).
    U16 = 2,
    /// Signed 16-bit integer (code 3).
    I16 = 3,
    /// Unsigned 32-bit integer (code 4).
    U32 = 4,
    /// Signed 32-bit integer (code 5).
    I32 = 5,
    /// 32-bit IEEE float (code 6).
    F32 = 6,
    /// Boolean stored as one byte, 0 or 1 (code 7).
    Bool = 7,
    /// Length-prefixed byte string (code 8).
    String = 8,
    /// Array of values with a declared element type (code 9).
    Array = 9,
    /// Unsigned 64-bit integer (code 10).
    U64 = 10,
    /// Signed 64-bit integer (code 11).
    I64 = 11,
    /// 64-bit IEEE float (code 12).
    F64 = 12,
}

impl ValueType {
    /// Every valid metadata value type.
    pub const ALL: [ValueType; 13] = [
        ValueType::U8,
        ValueType::I8,
        ValueType::U16,
        ValueType::I16,
        ValueType::U32,
        ValueType::I32,
        ValueType::F32,
        ValueType::Bool,
        ValueType::String,
        ValueType::Array,
        ValueType::U64,
        ValueType::I64,
        ValueType::F64,
    ];

    /// Looks up a value type by its on-disk code (0..=12).
    pub fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::U8),
            1 => Some(Self::I8),
            2 => Some(Self::U16),
            3 => Some(Self::I16),
            4 => Some(Self::U32),
            5 => Some(Self::I32),
            6 => Some(Self::F32),
            7 => Some(Self::Bool),
            8 => Some(Self::String),
            9 => Some(Self::Array),
            10 => Some(Self::U64),
            11 => Some(Self::I64),
            12 => Some(Self::F64),
            _ => None,
        }
    }

    /// The on-disk code of this type.
    pub fn code(self) -> u32 {
        self as u32
    }

    /// The spec's name for this type, e.g. `"uint32"`, `"float32"`, `"array"`.
    pub fn name(self) -> &'static str {
        match self {
            Self::U8 => "uint8",
            Self::I8 => "int8",
            Self::U16 => "uint16",
            Self::I16 => "int16",
            Self::U32 => "uint32",
            Self::I32 => "int32",
            Self::F32 => "float32",
            Self::Bool => "bool",
            Self::String => "string",
            Self::Array => "array",
            Self::U64 => "uint64",
            Self::I64 => "int64",
            Self::F64 => "float64",
        }
    }

    /// Smallest number of bytes one value of this type can occupy on disk.
    ///
    /// Used to reject impossible array counts before allocating: a `STRING` needs at least
    /// its 8-byte length prefix, an `ARRAY` at least its 8-byte count plus 4-byte element
    /// type, and the fixed-size types need exactly their width. This is a lower bound, not
    /// the encoded size.
    pub fn min_encoded_size(self) -> u64 {
        match self {
            Self::U8 | Self::I8 | Self::Bool => 1,
            Self::U16 | Self::I16 => 2,
            Self::U32 | Self::I32 | Self::F32 => 4,
            Self::U64 | Self::I64 | Self::F64 => 8,
            Self::String => 8,
            Self::Array => 12,
        }
    }
}

impl fmt::Display for ValueType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A metadata value, keeping the type it had on disk.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `UINT8` value.
    U8(u8),
    /// `INT8` value.
    I8(i8),
    /// `UINT16` value.
    U16(u16),
    /// `INT16` value.
    I16(i16),
    /// `UINT32` value.
    U32(u32),
    /// `INT32` value.
    I32(i32),
    /// `FLOAT32` value.
    F32(f32),
    /// `BOOL` value.
    Bool(bool),
    /// `STRING` value (raw bytes).
    String(GgufString),
    /// `ARRAY` value (possibly nested).
    Array(Array),
    /// `UINT64` value.
    U64(u64),
    /// `INT64` value.
    I64(i64),
    /// `FLOAT64` value.
    F64(f64),
}

impl Value {
    /// The on-disk type of this value.
    pub fn value_type(&self) -> ValueType {
        match self {
            Self::U8(_) => ValueType::U8,
            Self::I8(_) => ValueType::I8,
            Self::U16(_) => ValueType::U16,
            Self::I16(_) => ValueType::I16,
            Self::U32(_) => ValueType::U32,
            Self::I32(_) => ValueType::I32,
            Self::F32(_) => ValueType::F32,
            Self::Bool(_) => ValueType::Bool,
            Self::String(_) => ValueType::String,
            Self::Array(_) => ValueType::Array,
            Self::U64(_) => ValueType::U64,
            Self::I64(_) => ValueType::I64,
            Self::F64(_) => ValueType::F64,
        }
    }

    /// The value as `u64`: any unsigned integer, or a non-negative signed integer.
    ///
    /// Returns `None` for floats, strings, arrays, booleans and negative integers.
    pub fn as_u64(&self) -> Option<u64> {
        to_u64(self).ok()
    }

    /// The value as `i64`: any signed integer, or an unsigned integer that fits in `i64`.
    pub fn as_i64(&self) -> Option<i64> {
        to_i64(self).ok()
    }

    /// The value as `f64` for `FLOAT32` / `FLOAT64` values only.
    pub fn as_f64(&self) -> Option<f64> {
        to_f64(self).ok()
    }

    /// The value as `f32` for `FLOAT32` / `FLOAT64` values (`f64` is narrowed).
    pub fn as_f32(&self) -> Option<f32> {
        to_f32(self).ok()
    }

    /// The value as `bool`.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// The raw bytes of a `STRING` value, without UTF-8 validation.
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::String(value) => Some(value.as_bytes()),
            _ => None,
        }
    }

    /// The value as `&str` if it is a `STRING` with valid UTF-8 contents.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => value.as_str(),
            _ => None,
        }
    }

    /// The inner [`Array`] if this value is an `ARRAY`.
    pub fn as_array(&self) -> Option<&Array> {
        match self {
            Self::Array(value) => Some(value),
            _ => None,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::U8(value) => write!(f, "{value}"),
            Self::I8(value) => write!(f, "{value}"),
            Self::U16(value) => write!(f, "{value}"),
            Self::I16(value) => write!(f, "{value}"),
            Self::U32(value) => write!(f, "{value}"),
            Self::I32(value) => write!(f, "{value}"),
            Self::F32(value) => write!(f, "{value}"),
            Self::Bool(value) => write!(f, "{value}"),
            Self::String(value) => write!(f, "{value:?}"),
            Self::Array(value) => write!(f, "{value}"),
            Self::U64(value) => write!(f, "{value}"),
            Self::I64(value) => write!(f, "{value}"),
            Self::F64(value) => write!(f, "{value}"),
        }
    }
}

/// A metadata `ARRAY`: a declared element type plus the elements in order.
///
/// Every element has the declared [`Array::element_type`], including nested arrays whose
/// elements have their own declared type.
#[derive(Debug, Clone, PartialEq)]
pub struct Array {
    element_type: ValueType,
    values: Vec<Value>,
}

impl Array {
    pub(crate) fn from_parts(element_type: ValueType, values: Vec<Value>) -> Self {
        Self {
            element_type,
            values,
        }
    }

    /// The type declared for every element of this array.
    pub fn element_type(&self) -> ValueType {
        self.element_type
    }

    /// Number of elements.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether the array is empty.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// All elements as a slice.
    pub fn values(&self) -> &[Value] {
        &self.values
    }

    /// The element at `index`, if in bounds.
    pub fn get(&self, index: usize) -> Option<&Value> {
        self.values.get(index)
    }

    /// Iterates over the elements.
    pub fn iter(&self) -> slice::Iter<'_, Value> {
        self.values.iter()
    }
}

impl<'a> IntoIterator for &'a Array {
    type Item = &'a Value;
    type IntoIter = slice::Iter<'a, Value>;

    fn into_iter(self) -> Self::IntoIter {
        self.values.iter()
    }
}

impl fmt::Display for Array {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[")?;
        for (index, value) in self.values.iter().enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{value}")?;
        }
        f.write_str("]")
    }
}

/// The metadata key-value table of a GGUF file, in file order, with O(1) lookup by key.
#[derive(Clone, Default)]
pub struct Metadata {
    entries: Vec<(String, Value)>,
    index: HashMap<String, usize>,
}

impl Metadata {
    pub(crate) fn from_parts(entries: Vec<(String, Value)>, index: HashMap<String, usize>) -> Self {
        Self { entries, index }
    }

    /// Number of key-value pairs.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there are no key-value pairs.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Looks up a key, returning `None` if it is absent.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.index.get(key).map(|&index| &self.entries[index].1)
    }

    /// Whether `key` is present.
    pub fn contains_key(&self, key: &str) -> bool {
        self.index.contains_key(key)
    }

    /// All entries in file order.
    pub fn entries(&self) -> &[(String, Value)] {
        &self.entries
    }

    /// Iterates over `(key, value)` pairs in file order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.entries.iter().map(|(key, value)| (key.as_str(), value))
    }

    /// Iterates over keys in file order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(key, _)| key.as_str())
    }

    /// Returns the value for `key`, or [`ErrorKind::MissingMetadata`].
    pub fn value(&self, key: &str) -> Result<&Value> {
        self.get(key)
            .ok_or_else(|| Error::new(ErrorKind::MissingMetadata).with_key(key))
    }

    /// Reads an integer (any integer type, widened) and requires it to fit in `u32`.
    pub fn get_u32(&self, key: &str) -> Result<u32> {
        let value = self.value(key)?;
        let wide = to_u64(value).map_err(|kind| key_err(key, kind))?;
        u32::try_from(wide).map_err(|_| {
            key_err(
                key,
                ErrorKind::ValueOutOfRange {
                    value: wide.to_string(),
                    expected: "uint32",
                },
            )
        })
    }

    /// Reads an integer (any integer type, widened) as `u64`.
    pub fn get_u64(&self, key: &str) -> Result<u64> {
        let value = self.value(key)?;
        to_u64(value).map_err(|kind| key_err(key, kind))
    }

    /// Reads an integer (any integer type, widened) and requires it to fit in `i32`.
    pub fn get_i32(&self, key: &str) -> Result<i32> {
        let value = self.value(key)?;
        let wide = to_i64(value).map_err(|kind| key_err(key, kind))?;
        i32::try_from(wide).map_err(|_| {
            key_err(
                key,
                ErrorKind::ValueOutOfRange {
                    value: wide.to_string(),
                    expected: "int32",
                },
            )
        })
    }

    /// Reads an integer (any integer type, widened) as `i64`.
    pub fn get_i64(&self, key: &str) -> Result<i64> {
        let value = self.value(key)?;
        to_i64(value).map_err(|kind| key_err(key, kind))
    }

    /// Reads a `FLOAT32` or `FLOAT64` value as `f32` (`f64` is narrowed).
    pub fn get_f32(&self, key: &str) -> Result<f32> {
        let value = self.value(key)?;
        to_f32(value).map_err(|kind| key_err(key, kind))
    }

    /// Reads a `FLOAT32` or `FLOAT64` value as `f64`.
    pub fn get_f64(&self, key: &str) -> Result<f64> {
        let value = self.value(key)?;
        to_f64(value).map_err(|kind| key_err(key, kind))
    }

    /// Reads a `BOOL` value.
    pub fn get_bool(&self, key: &str) -> Result<bool> {
        let value = self.value(key)?;
        value.as_bool().ok_or_else(|| {
            key_err(
                key,
                ErrorKind::TypeMismatch {
                    expected: "bool",
                    found: value.value_type().name(),
                },
            )
        })
    }

    /// Reads a `STRING` value as `&str`; fails if the bytes are not valid UTF-8.
    pub fn get_str(&self, key: &str) -> Result<&str> {
        let value = self.value(key)?;
        match value {
            Value::String(string) => string.as_str().ok_or_else(|| {
                key_err(
                    key,
                    ErrorKind::InvalidUtf8 {
                        what: "metadata string value",
                    },
                )
            }),
            other => Err(key_err(
                key,
                ErrorKind::TypeMismatch {
                    expected: "string",
                    found: other.value_type().name(),
                },
            )),
        }
    }

    /// Reads a `STRING` value as raw bytes, without UTF-8 validation.
    pub fn get_bytes(&self, key: &str) -> Result<&[u8]> {
        let value = self.value(key)?;
        match value {
            Value::String(string) => Ok(string.as_bytes()),
            other => Err(key_err(
                key,
                ErrorKind::TypeMismatch {
                    expected: "string",
                    found: other.value_type().name(),
                },
            )),
        }
    }

    /// Reads an `ARRAY` value.
    pub fn get_array(&self, key: &str) -> Result<&Array> {
        let value = self.value(key)?;
        value.as_array().ok_or_else(|| {
            key_err(
                key,
                ErrorKind::TypeMismatch {
                    expected: "array",
                    found: value.value_type().name(),
                },
            )
        })
    }

    /// Reads a string array as UTF-8 `&str`s; fails if any element is not valid UTF-8.
    ///
    /// Use [`Metadata::get_array`] or [`Metadata::get_bytes`] if raw token bytes are needed.
    pub fn get_string_array(&self, key: &str) -> Result<Vec<&str>> {
        let array = self.get_array(key)?;
        if array.element_type() != ValueType::String {
            return Err(key_err(
                key,
                ErrorKind::ArrayElementTypeMismatch {
                    expected: "string",
                    found: array.element_type(),
                },
            ));
        }
        let mut out = Vec::with_capacity(array.len());
        for (index, value) in array.iter().enumerate() {
            match value {
                Value::String(string) => match string.as_str() {
                    Some(text) => out.push(text),
                    None => {
                        return Err(key_err(
                            key,
                            ErrorKind::InvalidUtf8 {
                                what: "string array element",
                            },
                        )
                        .with_index(index));
                    }
                },
                other => {
                    return Err(key_err(
                        key,
                        ErrorKind::TypeMismatch {
                            expected: "string",
                            found: other.value_type().name(),
                        },
                    )
                    .with_index(index));
                }
            }
        }
        Ok(out)
    }

    /// Reads an integer array as `u32`s (any integer element type is widened, then range
    /// checked; negatives are rejected).
    pub fn get_u32_array(&self, key: &str) -> Result<Vec<u32>> {
        let array = self.integer_array(key, "unsigned integer")?;
        let mut out = Vec::with_capacity(array.len());
        for (index, value) in array.iter().enumerate() {
            let wide = to_u64(value).map_err(|kind| key_err(key, kind).with_index(index))?;
            let narrowed = u32::try_from(wide).map_err(|_| {
                key_err(
                    key,
                    ErrorKind::ValueOutOfRange {
                        value: wide.to_string(),
                        expected: "uint32",
                    },
                )
                .with_index(index)
            })?;
            out.push(narrowed);
        }
        Ok(out)
    }

    /// Reads an integer array as `u64`s (any integer element type is widened; negatives are
    /// rejected).
    pub fn get_u64_array(&self, key: &str) -> Result<Vec<u64>> {
        let array = self.integer_array(key, "unsigned integer")?;
        let mut out = Vec::with_capacity(array.len());
        for (index, value) in array.iter().enumerate() {
            let wide = to_u64(value).map_err(|kind| key_err(key, kind).with_index(index))?;
            out.push(wide);
        }
        Ok(out)
    }

    /// Reads an integer array as `i32`s (any integer element type is widened, then range
    /// checked).
    pub fn get_i32_array(&self, key: &str) -> Result<Vec<i32>> {
        let array = self.integer_array(key, "integer")?;
        let mut out = Vec::with_capacity(array.len());
        for (index, value) in array.iter().enumerate() {
            let wide = to_i64(value).map_err(|kind| key_err(key, kind).with_index(index))?;
            let narrowed = i32::try_from(wide).map_err(|_| {
                key_err(
                    key,
                    ErrorKind::ValueOutOfRange {
                        value: wide.to_string(),
                        expected: "int32",
                    },
                )
                .with_index(index)
            })?;
            out.push(narrowed);
        }
        Ok(out)
    }

    /// Reads a `FLOAT32`/`FLOAT64` array as `f32`s (`f64` elements are narrowed).
    pub fn get_f32_array(&self, key: &str) -> Result<Vec<f32>> {
        let array = self.get_array(key)?;
        if !matches!(array.element_type(), ValueType::F32 | ValueType::F64) {
            return Err(key_err(
                key,
                ErrorKind::ArrayElementTypeMismatch {
                    expected: "float",
                    found: array.element_type(),
                },
            ));
        }
        let mut out = Vec::with_capacity(array.len());
        for (index, value) in array.iter().enumerate() {
            let float = to_f32(value).map_err(|kind| key_err(key, kind).with_index(index))?;
            out.push(float);
        }
        Ok(out)
    }

    fn integer_array(&self, key: &str, expected: &'static str) -> Result<&Array> {
        let array = self.get_array(key)?;
        if !matches!(
            array.element_type(),
            ValueType::U8
                | ValueType::I8
                | ValueType::U16
                | ValueType::I16
                | ValueType::U32
                | ValueType::I32
                | ValueType::U64
                | ValueType::I64
        ) {
            return Err(key_err(
                key,
                ErrorKind::ArrayElementTypeMismatch {
                    expected,
                    found: array.element_type(),
                },
            ));
        }
        Ok(array)
    }
}

impl fmt::Debug for Metadata {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map()
            .entries(self.entries.iter().map(|(key, value)| (key, value)))
            .finish()
    }
}

fn key_err(key: &str, kind: ErrorKind) -> Error {
    Error::new(kind).with_key(key)
}

fn to_u64(value: &Value) -> std::result::Result<u64, ErrorKind> {
    match value {
        Value::U8(value) => Ok(u64::from(*value)),
        Value::U16(value) => Ok(u64::from(*value)),
        Value::U32(value) => Ok(u64::from(*value)),
        Value::U64(value) => Ok(*value),
        Value::I8(value) => u64::try_from(*value).map_err(|_| ErrorKind::ValueOutOfRange {
            value: value.to_string(),
            expected: "unsigned integer",
        }),
        Value::I16(value) => u64::try_from(*value).map_err(|_| ErrorKind::ValueOutOfRange {
            value: value.to_string(),
            expected: "unsigned integer",
        }),
        Value::I32(value) => u64::try_from(*value).map_err(|_| ErrorKind::ValueOutOfRange {
            value: value.to_string(),
            expected: "unsigned integer",
        }),
        Value::I64(value) => u64::try_from(*value).map_err(|_| ErrorKind::ValueOutOfRange {
            value: value.to_string(),
            expected: "unsigned integer",
        }),
        other => Err(ErrorKind::TypeMismatch {
            expected: "unsigned integer",
            found: other.value_type().name(),
        }),
    }
}

fn to_i64(value: &Value) -> std::result::Result<i64, ErrorKind> {
    match value {
        Value::U8(value) => Ok(i64::from(*value)),
        Value::U16(value) => Ok(i64::from(*value)),
        Value::U32(value) => Ok(i64::from(*value)),
        Value::I8(value) => Ok(i64::from(*value)),
        Value::I16(value) => Ok(i64::from(*value)),
        Value::I32(value) => Ok(i64::from(*value)),
        Value::I64(value) => Ok(*value),
        Value::U64(value) => i64::try_from(*value).map_err(|_| ErrorKind::ValueOutOfRange {
            value: value.to_string(),
            expected: "int64",
        }),
        other => Err(ErrorKind::TypeMismatch {
            expected: "integer",
            found: other.value_type().name(),
        }),
    }
}

fn to_f64(value: &Value) -> std::result::Result<f64, ErrorKind> {
    match value {
        Value::F32(value) => Ok(f64::from(*value)),
        Value::F64(value) => Ok(*value),
        other => Err(ErrorKind::TypeMismatch {
            expected: "float32 or float64",
            found: other.value_type().name(),
        }),
    }
}

fn to_f32(value: &Value) -> std::result::Result<f32, ErrorKind> {
    match value {
        Value::F32(value) => Ok(*value),
        Value::F64(value) => Ok(*value as f32),
        other => Err(ErrorKind::TypeMismatch {
            expected: "float32 or float64",
            found: other.value_type().name(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_types_roundtrip_all_codes() {
        for value_type in ValueType::ALL {
            assert_eq!(ValueType::from_code(value_type.code()), Some(value_type));
        }
        for code in 13..=32u32 {
            assert_eq!(ValueType::from_code(code), None);
        }
        assert_eq!(ValueType::from_code(u32::MAX), None);
    }

    #[test]
    fn value_conversions_cover_every_variant() {
        assert_eq!(Value::U8(7).as_u64(), Some(7));
        assert_eq!(Value::I8(-1).as_u64(), None);
        assert_eq!(Value::I8(7).as_u64(), Some(7));
        assert_eq!(Value::I64(9).as_u64(), Some(9));
        assert_eq!(Value::U64(u64::MAX).as_i64(), None);
        assert_eq!(Value::U64(9).as_i64(), Some(9));
        assert_eq!(Value::I32(-9).as_i64(), Some(-9));
        assert_eq!(Value::F32(1.5).as_f64(), Some(1.5));
        assert_eq!(Value::F64(1.5).as_f32(), Some(1.5));
        assert_eq!(Value::F32(1.5).as_u64(), None);
        assert_eq!(Value::U32(1).as_f32(), None);
        assert_eq!(Value::Bool(true).as_bool(), Some(true));
        assert_eq!(Value::String("hi".into()).as_str(), Some("hi"));
        assert_eq!(Value::String(vec![0xff].into()).as_str(), None);
        assert_eq!(Value::String(vec![0xff].into()).as_bytes(), Some(&[0xffu8][..]));
        assert!(Value::Array(Array::from_parts(ValueType::U8, vec![Value::U8(1)])).as_array().is_some());
    }

    #[test]
    fn gguf_string_keeps_raw_bytes() {
        let bytes = vec![b'a', 0xff, b'b'];
        let string = GgufString::from_bytes(bytes.clone());
        assert_eq!(string.as_bytes(), &bytes[..]);
        assert_eq!(string.as_str(), None);
        assert_eq!(string.len(), 3);
        assert!(!string.is_empty());
        assert!(string.to_string_lossy().contains('\u{fffd}'));
        assert_eq!(string.into_bytes(), bytes);
        assert!(GgufString::default().is_empty());
    }
}
