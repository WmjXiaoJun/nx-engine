//! Hand-computed dequantization tests through the public API.
//!
//! Every expected `Q4_0`/`Q8_0`/`F16` value below is derived by hand from the layout
//! documented in the GGUF/ggml sources (`dequantize_row_q4_0`, `dequantize_row_q8_0`) and
//! written out literally where practical, so a layout regression (e.g. swapping nibble
//! halves) fails loudly.

mod common;

use common::{
    f16_bits_data, f32_data, q4_0_block, q8_0_block, sample_q4_0_data, sample_q4_0_expected,
    sample_q8_0_data, sample_q8_0_expected,
};
use nx_gguf::{
    ErrorKind, GgmlType, Q4_0_BLOCK_BYTES, Q8_0_BLOCK_BYTES, QK4_0, QK8_0, dequantize,
    dequantize_f16, dequantize_f32, dequantize_q4_0, dequantize_q8_0, f16_to_f32,
};

#[test]
fn q4_0_low_nibble_is_first_half_and_high_nibble_is_second_half() {
    // d = 0.5 (f16 bits 0x3800); qs[0] = 0x21 -> low nibble 1 (q = -7, index 0),
    // high nibble 2 (q = -6, index 16).
    let qs: [u8; 16] = [
        0x21, 0x00, 0x01, 0x12, 0x7f, 0x80, 0xf0, 0x88, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00,
    ];
    let block = q4_0_block(0x3800, qs);
    assert_eq!(block.len(), Q4_0_BLOCK_BYTES);

    let values = dequantize_q4_0(&block).expect("one Q4_0 block");
    assert_eq!(values.len(), QK4_0);
    // q = (nibble - 8), scaled by 0.5.
    let expected: [f32; 32] = [
        // j = 0..16 from the low nibbles: 1, 0, 1, 2, 15, 0, 0, 8, 8, 0..0
        -3.5, -4.0, -3.5, -3.0, 3.5, -4.0, -4.0, 0.0, 0.0, -4.0, -4.0, -4.0, -4.0, -4.0, -4.0,
        -4.0,
        // j = 16..32 from the high nibbles: 2, 0, 0, 1, 7, 8, 15, 8, 0..0
        -3.0, -4.0, -4.0, -3.5, -0.5, 0.0, 3.5, 0.0, -4.0, -4.0, -4.0, -4.0, -4.0, -4.0, -4.0,
        -4.0,
    ];
    assert_eq!(values, expected);

    // The low/high halves must not be swapped or interleaved.
    assert_eq!(values[0], -3.5); // low nibble of qs[0]
    assert_eq!(values[16], -3.0); // high nibble of qs[0]
    assert_eq!(values[1], -4.0); // low nibble of qs[1]
    assert_eq!(values[17], -4.0); // high nibble of qs[1]
    // A swapped-halves implementation would put -3.0 at index 0 and -3.5 at index 16.
    assert_ne!(values[0], values[16]);
}

#[test]
fn q4_0_blocks_are_packed_back_to_back_with_independent_scales() {
    // Block 0: d = 1.5, all nibbles 0x00 -> q = -8 -> -12.0.
    // Block 1: d = -1.0, all nibbles 0x77 -> q = -1 -> +1.0.
    // Block 2: d = 2.0, qs[j] = 0x0F -> low 15 (q = 7), high 0 (q = -8) -> 14.0 / -16.0.
    let mut data = Vec::new();
    data.extend_from_slice(&q4_0_block(0x3e00, [0x00; 16]));
    data.extend_from_slice(&q4_0_block(0xbc00, [0x77; 16]));
    data.extend_from_slice(&q4_0_block(0x4000, [0x0f; 16]));
    assert_eq!(data.len(), 3 * Q4_0_BLOCK_BYTES);

    let values = dequantize_q4_0(&data).expect("three Q4_0 blocks");
    assert_eq!(values.len(), 96);
    assert!(values[..32].iter().all(|&v| v == -12.0), "{:?}", &values[..32]);
    assert!(values[32..64].iter().all(|&v| v == 1.0), "{:?}", &values[32..64]);
    // Third block: low nibbles -> first 16 values = 7 * 2 = 14; high nibbles -> next 16 = -8 * 2.
    assert!(values[64..80].iter().all(|&v| v == 14.0), "{:?}", &values[64..80]);
    assert!(values[80..96].iter().all(|&v| v == -16.0), "{:?}", &values[80..96]);
}

#[test]
fn q8_0_signed_bytes_are_scaled_by_the_f16_scale() {
    let qs: [i8; 32] = [
        -128, -127, -64, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 127, -128, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0,
    ];
    let block = q8_0_block(0x3800, qs); // d = 0.5
    assert_eq!(block.len(), Q8_0_BLOCK_BYTES);

    let values = dequantize_q8_0(&block).expect("one Q8_0 block");
    assert_eq!(values.len(), QK8_0);
    let expected: [f32; 32] = [
        -64.0, -63.5, -32.0, -0.5, 0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 63.5,
        -64.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
    ];
    assert_eq!(values, expected);
}

#[test]
fn q8_0_multiple_blocks_and_negative_scale() {
    // Block 0: d = 0.5, q = [1, -1, 2, -2, 0, ...].
    // Block 1: d = -2.0, q = [1, 0, ..., -3 at index 31].
    let mut data = Vec::new();
    let mut qs0 = [0i8; 32];
    qs0[..4].copy_from_slice(&[1, -1, 2, -2]);
    data.extend_from_slice(&q8_0_block(0x3800, qs0));
    let mut qs1 = [0i8; 32];
    qs1[0] = 1;
    qs1[31] = -3;
    data.extend_from_slice(&q8_0_block(0xc000, qs1)); // -2.0
    assert_eq!(data.len(), 2 * Q8_0_BLOCK_BYTES);

    let values = dequantize_q8_0(&data).expect("two Q8_0 blocks");
    assert_eq!(values.len(), 64);
    assert_eq!(&values[..6], &[0.5, -0.5, 1.0, -1.0, 0.0, 0.0]);
    assert_eq!(values[32], -2.0);
    assert_eq!(values[63], 6.0);
    assert!(values[33..63].iter().all(|&value| value == 0.0));
}

#[test]
fn f32_values_roundtrip_bit_for_bit() {
    let inputs: [f32; 6] = [1.0, -2.5, 0.0, -0.0, 3.141_592_5, f32::MIN_POSITIVE];
    let data = f32_data(&inputs);
    let values = dequantize_f32(&data).expect("F32 values");
    assert_eq!(values, inputs);
    assert_eq!(
        values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        inputs.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
    );
    assert!(values[3].is_sign_negative(), "-0.0 preserves its sign");
}

#[test]
fn f16_tensor_values_are_decoded_exactly() {
    // 1.0, -2.0, 0.333251953125 (0x3555), smallest subnormal (0x0001), max finite (0x7bff),
    // -0.0 (0x8000), +inf (0x7c00), NaN (0x7e00).
    let bits: [u16; 8] = [0x3c00, 0xc000, 0x3555, 0x0001, 0x7bff, 0x8000, 0x7c00, 0x7e00];
    let values = dequantize_f16(&f16_bits_data(&bits)).expect("F16 values");
    assert_eq!(values[0], 1.0);
    assert_eq!(values[1], -2.0);
    assert_eq!(values[2], 0.333_251_953_125);
    assert_eq!(values[3], 2.0f32.powi(-24));
    assert_eq!(values[4], 65504.0);
    assert_eq!(values[5], 0.0);
    assert!(values[5].is_sign_negative());
    assert!(values[6].is_infinite() && values[6] > 0.0);
    assert!(values[7].is_nan());
}

#[test]
fn f16_to_f32_handles_subnormals_and_specials() {
    assert_eq!(f16_to_f32(0x0000), 0.0);
    assert!(f16_to_f32(0x0000).is_sign_positive());
    assert!(f16_to_f32(0x8000).is_sign_negative());
    // Subnormal: fraction * 2^-24; 0x03ff is the largest subnormal, 0x0400 the smallest normal.
    assert_eq!(f16_to_f32(0x0001), 2.0f32.powi(-24));
    assert_eq!(f16_to_f32(0x0200), 2.0f32.powi(-15));
    assert_eq!(f16_to_f32(0x03ff), 1023.0 * 2.0f32.powi(-24));
    assert_eq!(f16_to_f32(0x0400), 2.0f32.powi(-14));
    assert_eq!(f16_to_f32(0x8001), -2.0f32.powi(-24));
    assert_eq!(f16_to_f32(0x7800), 32768.0);
    assert_eq!(f16_to_f32(0x7bff), 65504.0);
    assert!(f16_to_f32(0x7c00).is_infinite() && f16_to_f32(0x7c00) > 0.0);
    assert!(f16_to_f32(0xfc00).is_infinite() && f16_to_f32(0xfc00) < 0.0);
    assert!(f16_to_f32(0x7c01).is_nan());
    assert!(f16_to_f32(0x7e00).is_nan());
    assert!(f16_to_f32(0xfe00).is_nan());
}

#[test]
fn dequantize_dispatches_on_the_ggml_type() {
    assert_eq!(
        dequantize(GgmlType::F32, &f32_data(&[1.0, -2.5]), 2).unwrap(),
        vec![1.0, -2.5]
    );
    assert_eq!(
        dequantize(GgmlType::F16, &f16_bits_data(&[0x3c00, 0xbc00]), 2).unwrap(),
        vec![1.0, -1.0]
    );
    assert_eq!(
        dequantize(GgmlType::Q4_0, &sample_q4_0_data(), 32).unwrap(),
        sample_q4_0_expected()
    );
    assert_eq!(
        dequantize(GgmlType::Q8_0, &sample_q8_0_data(), 32).unwrap(),
        sample_q8_0_expected()
    );
}

#[test]
fn empty_tensors_dequantize_to_no_values() {
    for ty in [GgmlType::F32, GgmlType::F16, GgmlType::Q4_0, GgmlType::Q8_0] {
        assert_eq!(dequantize(ty, &[], 0).unwrap(), Vec::<f32>::new());
    }
    assert_eq!(dequantize_f32(&[]).unwrap(), Vec::<f32>::new());
    assert_eq!(dequantize_f16(&[]).unwrap(), Vec::<f32>::new());
    assert_eq!(dequantize_q4_0(&[]).unwrap(), Vec::<f32>::new());
    assert_eq!(dequantize_q8_0(&[]).unwrap(), Vec::<f32>::new());
}

#[test]
fn dequantize_rejects_mismatched_element_counts_and_data_lengths() {
    // Q4_0 requires a multiple of 32 elements.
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
    // F32: 2 elements need 8 bytes, not 4.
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
    // Q8_0: 32 elements need 34 bytes, not 32.
    let err = dequantize(GgmlType::Q8_0, &[0u8; 32], 32).unwrap_err();
    assert!(
        matches!(
            err.kind(),
            ErrorKind::DataSizeMismatch {
                expected: 34,
                actual: 32
            }
        ),
        "{err}"
    );
    // Zero elements with non-empty data is also a size mismatch.
    let err = dequantize(GgmlType::F32, &[0u8; 4], 0).unwrap_err();
    assert!(
        matches!(
            err.kind(),
            ErrorKind::DataSizeMismatch {
                expected: 0,
                actual: 4
            }
        ),
        "{err}"
    );
}

#[test]
fn per_type_helpers_reject_partial_blocks() {
    for (err, block_bytes, actual) in [
        (dequantize_f32(&[0u8; 6]).unwrap_err(), 4u64, 6u64),
        (dequantize_f16(&[0u8; 3]).unwrap_err(), 2, 3),
        (dequantize_q4_0(&[0u8; 17]).unwrap_err(), 18, 17),
        (dequantize_q4_0(&[0u8; 19]).unwrap_err(), 18, 19),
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
fn unsupported_ggml_types_produce_a_clear_error() {
    // Q4_K is a known layout (256 elements / 144 bytes), so it parses and has a valid size,
    // but it is not dequantizable yet.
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
    // Unsupported-type detection happens before any data-size check.
    let err = dequantize(GgmlType::Q6K, &[], 0).unwrap_err();
    assert!(matches!(
        err.kind(),
        ErrorKind::UnsupportedDequantization {
            ggml_type: GgmlType::Q6K
        }
    ));
    let err = dequantize(GgmlType::Bf16, &[0u8; 2], 1).unwrap_err();
    assert!(matches!(
        err.kind(),
        ErrorKind::UnsupportedDequantization {
            ggml_type: GgmlType::Bf16
        }
    ));
}
