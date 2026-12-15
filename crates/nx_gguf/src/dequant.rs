//! Dequantization of ggml tensor data to `f32`, plus IEEE-754 half-float conversion.
//!
//! Supported layouts (all little-endian):
//!
//! | type | elements/block | bytes/block | layout |
//! |------|----------------|-------------|--------|
//! | `F32`  | 1  | 4  | `f32` |
//! | `F16`  | 1  | 2  | `f16` |
//! | `Q4_0` | 32 | 18 | `d: f16`, `qs: [u8; 16]`; `q[j] = (qs[j] & 0x0F) - 8`, `q[j + 16] = (qs[j] >> 4) - 8`; `y = q * d` |
//! | `Q8_0` | 32 | 34 | `d: f16`, `qs: [i8; 32]`; `y[j] = qs[j] * d` |
//!
//! The `Q4_0` nibble order is the one used by `dequantize_row_q4_0` in llama.cpp: the **low**
//! nibble of `qs[j]` is the value at index `j` and the **high** nibble is the value at index
//! `j + 16` (NOT interleaved `2j`/`2j+1`). Every element is offset by 8 before scaling.
//!
//! Blocks are packed back-to-back with no padding; a tensor is a flat sequence of blocks in
//! row-major order (`ne[0]` fastest). `n_elements` must therefore be a multiple of the block
//! size (the parser also checks that `ne[0]` is a multiple of it).
//!
//! All other ggml types are rejected by [`dequantize`] with
//! [`crate::ErrorKind::UnsupportedDequantization`]; their raw bytes remain accessible through
//! [`crate::Gguf::read_tensor_raw`].

use crate::error::{Error, ErrorKind, Result};
use crate::ggml::GgmlType;

/// Values per `Q4_0` block.
pub const QK4_0: usize = 32;
/// Bytes per `Q4_0` block: 2-byte f16 scale + 16 packed nibble bytes.
pub const Q4_0_BLOCK_BYTES: usize = 18;
/// Values per `Q8_0` block.
pub const QK8_0: usize = 32;
/// Bytes per `Q8_0` block: 2-byte f16 scale + 32 signed bytes.
pub const Q8_0_BLOCK_BYTES: usize = 34;

/// Converts the 16 bits of an IEEE-754 binary16 value into the equivalent `f32`.
///
/// The conversion is exact (every half-float value is representable as an `f32`): subnormals
/// are normalized, infinities keep their sign, and NaN payloads are shifted into the high
/// mantissa bits (the low 13 bits are zero). Signed zero is preserved.
pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits >> 15) << 31;
    let exponent = u32::from((bits >> 10) & 0x1f);
    let fraction = u32::from(bits & 0x03ff);

    let fp32_bits = if exponent == 0 {
        if fraction == 0 {
            // +0.0 / -0.0
            sign
        } else {
            // Subnormal half: fraction * 2^-24. Shift until the implicit 1 reaches bit 10,
            // which yields a normalized f32 whose exponent is 127 - 15 - shift_count + 1.
            let mut mantissa = fraction;
            let mut exp = 127 - 15 + 1;
            while mantissa & 0x0400 == 0 {
                mantissa <<= 1;
                exp -= 1;
            }
            mantissa &= 0x03ff;
            sign | (exp << 23) | (mantissa << 13)
        }
    } else if exponent == 0x1f {
        // Infinity (fraction == 0) or NaN (fraction != 0).
        sign | (0xff << 23) | (fraction << 13)
    } else {
        sign | ((exponent + 127 - 15) << 23) | (fraction << 13)
    };

    f32::from_bits(fp32_bits)
}

/// Dequantizes `F32` data. The data length must be a multiple of 4.
pub fn dequantize_f32(data: &[u8]) -> Result<Vec<f32>> {
    if !data.len().is_multiple_of(4) {
        return Err(block_length_error(4, data.len()));
    }
    Ok(data
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect())
}

/// Dequantizes `F16` data to `f32`. The data length must be a multiple of 2.
pub fn dequantize_f16(data: &[u8]) -> Result<Vec<f32>> {
    if !data.len().is_multiple_of(2) {
        return Err(block_length_error(2, data.len()));
    }
    Ok(data
        .chunks_exact(2)
        .map(|chunk| f16_to_f32(u16::from_le_bytes([chunk[0], chunk[1]])))
        .collect())
}

/// Dequantizes `Q4_0` data. The data length must be a multiple of 18 ([`Q4_0_BLOCK_BYTES`]).
///
/// For each 18-byte block `[d: f16][qs: 16]` and each `j` in `0..16`:
///
/// ```text
/// out[base + j]      = ((qs[j] & 0x0F) - 8) * d
/// out[base + j + 16] = ((qs[j] >> 4)   - 8) * d
/// ```
pub fn dequantize_q4_0(data: &[u8]) -> Result<Vec<f32>> {
    if !data.len().is_multiple_of(Q4_0_BLOCK_BYTES) {
        return Err(block_length_error(Q4_0_BLOCK_BYTES as u64, data.len()));
    }
    let block_count = data.len() / Q4_0_BLOCK_BYTES;
    let mut out = Vec::with_capacity(block_count * QK4_0);
    for block in data.chunks_exact(Q4_0_BLOCK_BYTES) {
        let d = f16_to_f32(u16::from_le_bytes([block[0], block[1]]));
        let qs = &block[2..];
        let base = out.len();
        out.resize(base + QK4_0, 0.0);
        for j in 0..(QK4_0 / 2) {
            let lo = i32::from(qs[j] & 0x0f) - 8;
            let hi = i32::from(qs[j] >> 4) - 8;
            out[base + j] = lo as f32 * d;
            out[base + j + QK4_0 / 2] = hi as f32 * d;
        }
    }
    Ok(out)
}

/// Dequantizes `Q8_0` data. The data length must be a multiple of 34 ([`Q8_0_BLOCK_BYTES`]).
///
/// For each 34-byte block `[d: f16][qs: 32 x i8]`: `out[base + j] = qs[j] as f32 * d`.
pub fn dequantize_q8_0(data: &[u8]) -> Result<Vec<f32>> {
    if !data.len().is_multiple_of(Q8_0_BLOCK_BYTES) {
        return Err(block_length_error(Q8_0_BLOCK_BYTES as u64, data.len()));
    }
    let block_count = data.len() / Q8_0_BLOCK_BYTES;
    let mut out = Vec::with_capacity(block_count * QK8_0);
    for block in data.chunks_exact(Q8_0_BLOCK_BYTES) {
        let d = f16_to_f32(u16::from_le_bytes([block[0], block[1]]));
        for &byte in &block[2..] {
            out.push(f32::from(i8::from_le_bytes([byte])) * d);
        }
    }
    Ok(out)
}

/// Dequantizes `data` of the given ggml type into `n_elements` `f32` values.
///
/// Only `F32`, `F16`, `Q4_0` and `Q8_0` are supported; any other type returns
/// [`ErrorKind::UnsupportedDequantization`]. `n_elements` must be a multiple of the type's
/// block size and `data.len()` must equal the exact encoded byte size, otherwise
/// [`ErrorKind::TensorSizeNotBlockMultiple`] or [`ErrorKind::DataSizeMismatch`] is returned.
///
/// An empty tensor (`n_elements == 0`, `data` empty) yields an empty vector.
///
/// ```
/// use nx_gguf::{GgmlType, dequantize};
///
/// // One Q8_0 block: scale 0.5 (f16 bits 0x3800) and 32 signed bytes [-1, 0, 1, ...].
/// let mut block = vec![0x00, 0x38, 0xff, 0x00, 0x01];
/// block.resize(34, 0);
/// let values = dequantize(GgmlType::Q8_0, &block, 32).unwrap();
/// assert_eq!(values.len(), 32);
/// assert_eq!(&values[..3], &[-0.5, 0.0, 0.5]);
/// ```
pub fn dequantize(ggml_type: GgmlType, data: &[u8], n_elements: usize) -> Result<Vec<f32>> {
    if !ggml_type.is_dequantizable() {
        return Err(Error::new(ErrorKind::UnsupportedDequantization { ggml_type }));
    }

    let block_size = ggml_type.block_size();
    let n_elements_u64 = u64::try_from(n_elements)
        .map_err(|_| Error::new(ErrorKind::TensorDimensionOverflow))?;
    if !n_elements_u64.is_multiple_of(block_size) {
        return Err(Error::new(ErrorKind::TensorSizeNotBlockMultiple {
            n_elements: n_elements_u64,
            block_size,
        }));
    }
    let expected = (n_elements_u64 / block_size)
        .checked_mul(ggml_type.type_size())
        .ok_or_else(|| Error::new(ErrorKind::TensorDimensionOverflow))?;
    let actual = data.len() as u64;
    if actual != expected {
        return Err(Error::new(ErrorKind::DataSizeMismatch { expected, actual }));
    }

    match ggml_type {
        GgmlType::F32 => dequantize_f32(data),
        GgmlType::F16 => dequantize_f16(data),
        GgmlType::Q4_0 => dequantize_q4_0(data),
        GgmlType::Q8_0 => dequantize_q8_0(data),
        // `is_dequantizable` is the single source of truth; this arm is unreachable today.
        other => Err(Error::new(ErrorKind::UnsupportedDequantization {
            ggml_type: other,
        })),
    }
}

fn block_length_error(block_bytes: u64, actual: usize) -> Error {
    Error::new(ErrorKind::DataLengthNotBlockMultiple {
        block_bytes,
        actual: actual as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// F16 bits for the given value, for the handful of exact test constants used below.
    fn f16_bits(expected: f32) -> u16 {
        // Only used with exactly representable half values.
        match expected {
            0.5 => 0x3800,
            1.0 => 0x3c00,
            1.5 => 0x3e00,
            2.0 => 0x4000,
            -1.0 => 0xbc00,
            -2.0 => 0xc000,
            other => panic!("no test constant for {other}"),
        }
    }

    #[test]
    fn f16_known_values() {
        assert_eq!(f16_to_f32(0x0000), 0.0);
        assert!(f16_to_f32(0x0000).is_sign_positive());
        assert_eq!(f16_to_f32(0x8000), 0.0);
        assert!(f16_to_f32(0x8000).is_sign_negative(), "-0.0 keeps its sign");
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0xbc00), -1.0);
        assert_eq!(f16_to_f32(0x4000), 2.0);
        assert_eq!(f16_to_f32(0x3555), 0.333_251_953_125);
        assert_eq!(f16_to_f32(0x7bff), 65504.0);
        assert_eq!(f16_to_f32(0x7800), 32768.0);
        // Subnormals: fraction * 2^-24.
        assert_eq!(f16_to_f32(0x0001), 2.0f32.powi(-24));
        assert_eq!(f16_to_f32(0x8001), -2.0f32.powi(-24));
        assert_eq!(f16_to_f32(0x0200), 2.0f32.powi(-15));
        assert_eq!(f16_to_f32(0x03ff), 1023.0 * 2.0f32.powi(-24));
        // Smallest normal: 2^-14.
        assert_eq!(f16_to_f32(0x0400), 2.0f32.powi(-14));
        // Specials.
        assert!(f16_to_f32(0x7c00).is_infinite() && f16_to_f32(0x7c00) > 0.0);
        assert!(f16_to_f32(0xfc00).is_infinite() && f16_to_f32(0xfc00) < 0.0);
        assert!(f16_to_f32(0x7e00).is_nan());
        assert!(f16_to_f32(0xfe00).is_nan());
        assert!(f16_to_f32(0x7c01).is_nan());
    }

    #[test]
    fn f16_matches_closed_form_for_every_bit_pattern() {
        // Independent oracle: decode with the mathematical definition of binary16 and compare
        // as f64. Every half value is exactly representable as f32, so equality is exact.
        for bits in 0..=u16::MAX {
            let sign = if bits & 0x8000 != 0 { -1.0f64 } else { 1.0f64 };
            let exp = (bits >> 10) & 0x1f;
            let frac = bits & 0x03ff;
            let got = f16_to_f32(bits);
            if exp == 0x1f {
                if frac == 0 {
                    assert!(got.is_infinite(), "bits {bits:#06x}");
                    assert_eq!(got.is_sign_negative(), sign < 0.0, "bits {bits:#06x}");
                } else {
                    assert!(got.is_nan(), "bits {bits:#06x}");
                }
            } else {
                let magnitude = if exp == 0 {
                    f64::from(frac) * 2.0f64.powi(-24)
                } else {
                    (1.0 + f64::from(frac) / 1024.0) * 2.0f64.powi(i32::from(exp) - 15)
                };
                let expected = sign * magnitude;
                assert_eq!(f64::from(got), expected, "bits {bits:#06x}");
                assert_eq!(
                    got.is_sign_negative(),
                    sign < 0.0,
                    "sign of bits {bits:#06x}"
                );
            }
        }
    }

    fn f16_bytes(value: f32) -> [u8; 2] {
        f16_bits(value).to_le_bytes()
    }

    #[test]
    fn q4_0_single_block_hand_computed() {
        // d = 0.5; nibbles chosen so that low nibble -> first half (index j), high nibble ->
        // second half (index j + 16). If the two halves were swapped or interleaved, the
        // expected values below would not match.
        let qs: [u8; 16] = [
            0x21, 0x00, 0x01, 0x12, 0x7f, 0x80, 0xf0, 0x88, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ];
        let mut block = Vec::with_capacity(18);
        block.extend_from_slice(&f16_bytes(0.5));
        block.extend_from_slice(&qs);

        let values = dequantize_q4_0(&block).expect("18-byte block");
        let mut expected = Vec::with_capacity(32);
        // q[j] = (qs[j] & 0x0f) - 8, scaled by 0.5.
        expected.extend_from_slice(&[
            -3.5, -4.0, -3.5, -3.0, 3.5, -4.0, -4.0, 0.0, 0.0, -4.0, -4.0, -4.0, -4.0, -4.0, -4.0,
            -4.0,
        ]);
        // q[j + 16] = (qs[j] >> 4) - 8, scaled by 0.5.
        expected.extend_from_slice(&[
            -3.0, -4.0, -4.0, -3.5, -0.5, 0.0, 3.5, 0.0, -4.0, -4.0, -4.0, -4.0, -4.0, -4.0, -4.0,
            -4.0,
        ]);
        assert_eq!(values, expected);
    }

    #[test]
    fn q8_0_single_block_hand_computed() {
        // d = 0.5, signed bytes covering the i8 range.
        let qs: [i8; 32] = [
            -128, -127, -64, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 127, -128, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        let mut block = Vec::with_capacity(34);
        block.extend_from_slice(&f16_bytes(0.5));
        block.extend(qs.iter().map(|&value| value as u8));

        let values = dequantize_q8_0(&block).expect("34-byte block");
        let expected: Vec<f32> = qs.iter().map(|&q| f32::from(q) * 0.5).collect();
        assert_eq!(values, expected);
        assert_eq!(values.len(), 32);
        assert_eq!(values[0], -64.0);
        assert_eq!(values[15], 63.5);
        assert_eq!(values[16], -64.0);
    }

    #[test]
    fn multiple_blocks_use_block_stride_and_scale() {
        // Two Q4_0 blocks: first with d = 1.5 and all-zero nibbles (q = -8), second with
        // d = -1.0 and all-0x77 nibbles (q = -1). Expected: -12.0 x32 then +1.0 x32.
        let mut data = Vec::new();
        data.extend_from_slice(&f16_bytes(1.5));
        data.extend_from_slice(&[0x00; 16]);
        data.extend_from_slice(&f16_bytes(-1.0));
        data.extend_from_slice(&[0x77; 16]);
        let q4 = dequantize_q4_0(&data).expect("two Q4_0 blocks");
        assert_eq!(q4.len(), 64);
        assert!(q4[..32].iter().all(|&value| value == -12.0), "{:?}", &q4[..32]);
        assert!(q4[32..].iter().all(|&value| value == 1.0), "{:?}", &q4[32..]);

        // Two Q8_0 blocks: d = 0.5 with q = [1, -1, 2, ...] then d = -2.0 with q = [1, 0, ..., -3].
        let mut data = Vec::new();
        data.extend_from_slice(&f16_bytes(0.5));
        data.extend_from_slice(&[1, 255, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        data.extend_from_slice(&f16_bytes(-2.0));
        let mut qs = [0u8; 32];
        qs[0] = 1;
        qs[31] = (-3i8) as u8;
        data.extend_from_slice(&qs);
        let q8 = dequantize_q8_0(&data).expect("two Q8_0 blocks");
        assert_eq!(q8.len(), 64);
        assert_eq!(&q8[..4], &[0.5, -0.5, 1.0, 0.0]);
        assert_eq!(q8[32], -2.0);
        assert_eq!(q8[63], 6.0);
        assert!(q8[33..63].iter().all(|&value| value == 0.0));
    }

    #[test]
    fn f32_and_f16_dequantize_exactly() {
        let f32_input: [f32; 5] = [1.0, -2.5, 0.0, -0.0, 3.141_592_5];
        let mut bytes = Vec::new();
        for value in f32_input {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let decoded = dequantize_f32(&bytes).expect("f32 data");
        assert_eq!(decoded, f32_input);
        assert!(decoded[3].is_sign_negative(), "-0.0 preserved");

        // F16: 1.0, -2.0, 0.333251953125 (bits 0x3555), smallest subnormal, max finite, -0.0.
        let f16_bits_input: [u16; 6] = [0x3c00, 0xc000, 0x3555, 0x0001, 0x7bff, 0x8000];
        let mut bytes = Vec::new();
        for bits in f16_bits_input {
            bytes.extend_from_slice(&bits.to_le_bytes());
        }
        let decoded = dequantize_f16(&bytes).expect("f16 data");
        let expected = [
            1.0,
            -2.0,
            0.333_251_953_125,
            2.0f32.powi(-24),
            65504.0,
            -0.0,
        ];
        assert_eq!(decoded.len(), expected.len());
        for (got, want) in decoded.iter().zip(expected) {
            assert_eq!(*got, want);
        }
        assert!(decoded[5].is_sign_negative());
    }

    #[test]
    fn dequantize_dispatches_and_validates() {
        // F32
        let data: Vec<u8> = [1.0f32, -2.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(
            dequantize(GgmlType::F32, &data, 2).unwrap(),
            vec![1.0, -2.0]
        );
        // Empty tensors are valid and produce no values.
        for ty in [GgmlType::F32, GgmlType::F16, GgmlType::Q4_0, GgmlType::Q8_0] {
            assert_eq!(dequantize(ty, &[], 0).unwrap(), Vec::<f32>::new());
        }
        // Element count that is not a block multiple.
        let err = dequantize(GgmlType::Q4_0, &[0u8; 18], 33).unwrap_err();
        assert!(
            matches!(
                err.kind(),
                ErrorKind::TensorSizeNotBlockMultiple {
                    n_elements: 33,
                    block_size: 32
                }
            ),
            "{err}"
        );
        // Size mismatch: two f32 values need 8 bytes.
        let err = dequantize(GgmlType::F32, &[0u8; 4], 2).unwrap_err();
        assert!(
            matches!(
                err.kind(),
                ErrorKind::DataSizeMismatch {
                    expected: 8,
                    actual: 4
                }
            ),
            "{err}"
        );
        // Data length not a block multiple in the per-type helpers.
        for (err, block_bytes, actual) in [
            (dequantize_f32(&[0u8; 6]).unwrap_err(), 4u64, 6u64),
            (dequantize_f16(&[0u8; 3]).unwrap_err(), 2, 3),
            (dequantize_q4_0(&[0u8; 17]).unwrap_err(), 18, 17),
            (dequantize_q8_0(&[0u8; 33]).unwrap_err(), 34, 33),
        ] {
            assert!(
                matches!(
                    err.kind(),
                    ErrorKind::DataLengthNotBlockMultiple {
                        block_bytes: b,
                        actual: a
                    } if *b == block_bytes && *a == actual
                ),
                "{err}"
            );
        }
    }

    #[test]
    fn unsupported_types_fail_with_a_clear_error() {
        // A well-formed Q4_K blob (256 elements, 144 bytes) still cannot be dequantized.
        let err = dequantize(GgmlType::Q4K, &[0u8; 144], 256).unwrap_err();
        assert!(
            matches!(
                err.kind(),
                ErrorKind::UnsupportedDequantization {
                    ggml_type: GgmlType::Q4K
                }
            ),
            "{err}"
        );
        let message = err.to_string();
        assert!(message.contains("Q4_K"), "{message}");
        assert!(message.contains("only F32, F16, Q4_0 and Q8_0"), "{message}");
        // The unsupported check comes first, even for empty input.
        let err = dequantize(GgmlType::Q6K, &[], 0).unwrap_err();
        assert!(matches!(
            err.kind(),
            ErrorKind::UnsupportedDequantization {
                ggml_type: GgmlType::Q6K
            }
        ));
    }
}
