//! GGML tensor types (`enum ggml_type`) and their block layouts.
//!
//! The table mirrors `GGML_QUANT_SIZES` in llama.cpp's `gguf-py/gguf/constants.py` (checked
//! against llama.cpp master, 2026-12). It is used to validate tensor sizes and offsets for
//! *all* known types, even though this crate only dequantizes `F32`, `F16`, `Q4_0` and
//! `Q8_0` so far. That way a `Q4_K_M` model can be inspected, its metadata read and its raw
//! tensor bytes fetched, while [`crate::Gguf::read_tensor_f32`] fails cleanly with
//! [`crate::ErrorKind::UnsupportedDequantization`].

use std::fmt;

/// Number of elements in a K-quant super-block (`QK_K`).
pub const QK_K: u64 = 256;

/// A ggml tensor type as stored in a GGUF tensor info.
///
/// Marked `#[non_exhaustive]` because ggml keeps adding type codes; unknown codes are
/// rejected while parsing with [`crate::ErrorKind::UnknownTensorType`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[repr(u32)]
pub enum GgmlType {
    /// 32-bit IEEE float (1 element, 4 bytes).
    F32 = 0,
    /// 16-bit IEEE float (1 element, 2 bytes).
    F16 = 1,
    /// 4-bit quantized, block of 32 (f16 scale + 16 packed nibbles = 18 bytes).
    Q4_0 = 2,
    /// 4-bit quantized with min, block of 32 (20 bytes).
    Q4_1 = 3,
    /// 5-bit quantized, block of 32 (22 bytes).
    Q5_0 = 6,
    /// 5-bit quantized with min, block of 32 (24 bytes).
    Q5_1 = 7,
    /// 8-bit quantized, block of 32 (f16 scale + 32 i8 = 34 bytes).
    Q8_0 = 8,
    /// 8-bit quantized with per-block sum, block of 32 (36 bytes).
    Q8_1 = 9,
    /// 2-bit K-quant, super-block of 256 (84 bytes).
    Q2K = 10,
    /// 3-bit K-quant, super-block of 256 (110 bytes).
    Q3K = 11,
    /// 4-bit K-quant, super-block of 256 (144 bytes).
    Q4K = 12,
    /// 5-bit K-quant, super-block of 256 (176 bytes).
    Q5K = 13,
    /// 6-bit K-quant, super-block of 256 (210 bytes).
    Q6K = 14,
    /// 8-bit K-quant, super-block of 256 (292 bytes).
    Q8K = 15,
    /// IQ2_XXS, super-block of 256 (66 bytes).
    Iq2Xxs = 16,
    /// IQ2_XS, super-block of 256 (74 bytes).
    Iq2Xs = 17,
    /// IQ3_XXS, super-block of 256 (98 bytes).
    Iq3Xxs = 18,
    /// IQ1_S, super-block of 256 (50 bytes).
    Iq1S = 19,
    /// IQ4_NL, block of 32 (18 bytes).
    Iq4Nl = 20,
    /// IQ3_S, super-block of 256 (110 bytes).
    Iq3S = 21,
    /// IQ2_S, super-block of 256 (82 bytes).
    Iq2S = 22,
    /// IQ4_XS, super-block of 256 (136 bytes).
    Iq4Xs = 23,
    /// 8-bit integer (1 element, 1 byte).
    I8 = 24,
    /// 16-bit integer (1 element, 2 bytes).
    I16 = 25,
    /// 32-bit integer (1 element, 4 bytes).
    I32 = 26,
    /// 64-bit integer (1 element, 8 bytes).
    I64 = 27,
    /// 64-bit IEEE float (1 element, 8 bytes).
    F64 = 28,
    /// IQ1_M, super-block of 256 (56 bytes).
    Iq1M = 29,
    /// bfloat16 (1 element, 2 bytes).
    Bf16 = 30,
    /// TQ1_0, super-block of 256 (54 bytes).
    Tq1_0 = 34,
    /// TQ2_0, super-block of 256 (66 bytes).
    Tq2_0 = 35,
    /// MXFP4, block of 32 (17 bytes).
    Mxfp4 = 39,
    /// NVFP4, block of 64 (36 bytes).
    Nvfp4 = 40,
    /// Q1_0, block of 128 (18 bytes).
    Q1_0 = 41,
    /// Q2_0, block of 64 (18 bytes).
    Q2_0 = 42,
    /// 8-bit float E4M3 (1 element, 1 byte).
    F8E4M3 = 43,
    /// PTQ1_0, block of 128 (28 bytes).
    Ptq1_0 = 143,
}

/// Every ggml type known to this crate, in code order.
pub const ALL_GGML_TYPES: &[GgmlType] = &[
    GgmlType::F32,
    GgmlType::F16,
    GgmlType::Q4_0,
    GgmlType::Q4_1,
    GgmlType::Q5_0,
    GgmlType::Q5_1,
    GgmlType::Q8_0,
    GgmlType::Q8_1,
    GgmlType::Q2K,
    GgmlType::Q3K,
    GgmlType::Q4K,
    GgmlType::Q5K,
    GgmlType::Q6K,
    GgmlType::Q8K,
    GgmlType::Iq2Xxs,
    GgmlType::Iq2Xs,
    GgmlType::Iq3Xxs,
    GgmlType::Iq1S,
    GgmlType::Iq4Nl,
    GgmlType::Iq3S,
    GgmlType::Iq2S,
    GgmlType::Iq4Xs,
    GgmlType::I8,
    GgmlType::I16,
    GgmlType::I32,
    GgmlType::I64,
    GgmlType::F64,
    GgmlType::Iq1M,
    GgmlType::Bf16,
    GgmlType::Tq1_0,
    GgmlType::Tq2_0,
    GgmlType::Mxfp4,
    GgmlType::Nvfp4,
    GgmlType::Q1_0,
    GgmlType::Q2_0,
    GgmlType::F8E4M3,
    GgmlType::Ptq1_0,
];

/// The ggml types this crate can currently dequantize to `f32`.
pub const DEQUANTIZABLE_GGML_TYPES: &[GgmlType] =
    &[GgmlType::F32, GgmlType::F16, GgmlType::Q4_0, GgmlType::Q8_0];

impl GgmlType {
    /// Looks up a type by its on-disk `ggml_type` code.
    ///
    /// Codes that were removed from ggml (e.g. 4, 5, 31..=33) and codes added in newer ggml
    /// versions than this table return `None`.
    pub fn from_code(code: u32) -> Option<Self> {
        let ty = match code {
            0 => Self::F32,
            1 => Self::F16,
            2 => Self::Q4_0,
            3 => Self::Q4_1,
            6 => Self::Q5_0,
            7 => Self::Q5_1,
            8 => Self::Q8_0,
            9 => Self::Q8_1,
            10 => Self::Q2K,
            11 => Self::Q3K,
            12 => Self::Q4K,
            13 => Self::Q5K,
            14 => Self::Q6K,
            15 => Self::Q8K,
            16 => Self::Iq2Xxs,
            17 => Self::Iq2Xs,
            18 => Self::Iq3Xxs,
            19 => Self::Iq1S,
            20 => Self::Iq4Nl,
            21 => Self::Iq3S,
            22 => Self::Iq2S,
            23 => Self::Iq4Xs,
            24 => Self::I8,
            25 => Self::I16,
            26 => Self::I32,
            27 => Self::I64,
            28 => Self::F64,
            29 => Self::Iq1M,
            30 => Self::Bf16,
            34 => Self::Tq1_0,
            35 => Self::Tq2_0,
            39 => Self::Mxfp4,
            40 => Self::Nvfp4,
            41 => Self::Q1_0,
            42 => Self::Q2_0,
            43 => Self::F8E4M3,
            143 => Self::Ptq1_0,
            _ => return None,
        };
        Some(ty)
    }

    /// The on-disk `ggml_type` code.
    pub fn code(self) -> u32 {
        self as u32
    }

    /// The canonical ggml name, e.g. `"Q4_0"` or `"Q4_K"`.
    pub fn name(self) -> &'static str {
        match self {
            Self::F32 => "F32",
            Self::F16 => "F16",
            Self::Q4_0 => "Q4_0",
            Self::Q4_1 => "Q4_1",
            Self::Q5_0 => "Q5_0",
            Self::Q5_1 => "Q5_1",
            Self::Q8_0 => "Q8_0",
            Self::Q8_1 => "Q8_1",
            Self::Q2K => "Q2_K",
            Self::Q3K => "Q3_K",
            Self::Q4K => "Q4_K",
            Self::Q5K => "Q5_K",
            Self::Q6K => "Q6_K",
            Self::Q8K => "Q8_K",
            Self::Iq2Xxs => "IQ2_XXS",
            Self::Iq2Xs => "IQ2_XS",
            Self::Iq3Xxs => "IQ3_XXS",
            Self::Iq1S => "IQ1_S",
            Self::Iq4Nl => "IQ4_NL",
            Self::Iq3S => "IQ3_S",
            Self::Iq2S => "IQ2_S",
            Self::Iq4Xs => "IQ4_XS",
            Self::I8 => "I8",
            Self::I16 => "I16",
            Self::I32 => "I32",
            Self::I64 => "I64",
            Self::F64 => "F64",
            Self::Iq1M => "IQ1_M",
            Self::Bf16 => "BF16",
            Self::Tq1_0 => "TQ1_0",
            Self::Tq2_0 => "TQ2_0",
            Self::Mxfp4 => "MXFP4",
            Self::Nvfp4 => "NVFP4",
            Self::Q1_0 => "Q1_0",
            Self::Q2_0 => "Q2_0",
            Self::F8E4M3 => "F8_E4M3",
            Self::Ptq1_0 => "PTQ1_0",
        }
    }

    /// `(elements per block, bytes per block)` for this type.
    ///
    /// A "block" is the unit the type is laid out in; `F32`/`F16` have one element per block.
    pub fn block_layout(self) -> (u64, u64) {
        match self {
            Self::F32 => (1, 4),
            Self::F16 => (1, 2),
            Self::Q4_0 => (32, 2 + 16),
            Self::Q4_1 => (32, 2 + 2 + 16),
            Self::Q5_0 => (32, 2 + 4 + 16),
            Self::Q5_1 => (32, 2 + 2 + 4 + 16),
            Self::Q8_0 => (32, 2 + 32),
            Self::Q8_1 => (32, 2 + 2 + 32),
            Self::Q2K => (QK_K, 2 + 2 + QK_K / 16 + QK_K / 4),
            Self::Q3K => (QK_K, 2 + QK_K / 4 + QK_K / 8 + 12),
            Self::Q4K => (QK_K, 2 + 2 + QK_K / 2 + 12),
            Self::Q5K => (QK_K, 2 + 2 + QK_K / 2 + QK_K / 8 + 12),
            Self::Q6K => (QK_K, 2 + QK_K / 2 + QK_K / 4 + QK_K / 16),
            Self::Q8K => (QK_K, 4 + QK_K + QK_K / 8),
            Self::Iq2Xxs => (QK_K, 2 + QK_K / 4),
            Self::Iq2Xs => (QK_K, 2 + QK_K / 4 + QK_K / 32),
            Self::Iq3Xxs => (QK_K, 2 + QK_K / 4 + QK_K / 8),
            Self::Iq1S => (QK_K, 2 + QK_K / 8 + QK_K / 16),
            Self::Iq4Nl => (32, 2 + 16),
            Self::Iq3S => (QK_K, 2 + QK_K / 4 + QK_K / 8 + QK_K / 32 + 4),
            Self::Iq2S => (QK_K, 2 + QK_K / 4 + QK_K / 16),
            Self::Iq4Xs => (QK_K, 2 + 2 + QK_K / 2 + QK_K / 64),
            Self::I8 => (1, 1),
            Self::I16 => (1, 2),
            Self::I32 => (1, 4),
            Self::I64 => (1, 8),
            Self::F64 => (1, 8),
            Self::Iq1M => (QK_K, QK_K / 8 + QK_K / 16 + QK_K / 32),
            Self::Bf16 => (1, 2),
            Self::Tq1_0 => (QK_K, 2 + 4 * 13),
            Self::Tq2_0 => (QK_K, 2 + 64),
            Self::Mxfp4 => (32, 1 + 16),
            Self::Nvfp4 => (64, 4 + 32),
            Self::Q1_0 => (128, 2 + 16),
            Self::Q2_0 => (64, 2 + 16),
            Self::F8E4M3 => (1, 1),
            Self::Ptq1_0 => (128, 2 + 24 + 2),
        }
    }

    /// Elements per block for this type.
    pub fn block_size(self) -> u64 {
        self.block_layout().0
    }

    /// Bytes per block for this type.
    pub fn type_size(self) -> u64 {
        self.block_layout().1
    }

    /// Whether [`crate::dequantize`] can convert this type to `f32`.
    pub fn is_dequantizable(self) -> bool {
        matches!(self, Self::F32 | Self::F16 | Self::Q4_0 | Self::Q8_0)
    }
}

impl fmt::Display for GgmlType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_roundtrip_and_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for &ty in ALL_GGML_TYPES {
            assert!(seen.insert(ty.code()), "duplicate code {} for {ty}", ty.code());
            assert_eq!(GgmlType::from_code(ty.code()), Some(ty));
        }
    }

    #[test]
    fn block_layout_matches_known_ggml_sizes() {
        // (code, name, block_size, type_size)
        let expected = [
            (0, "F32", 1, 4),
            (1, "F16", 1, 2),
            (2, "Q4_0", 32, 18),
            (3, "Q4_1", 32, 20),
            (6, "Q5_0", 32, 22),
            (7, "Q5_1", 32, 24),
            (8, "Q8_0", 32, 34),
            (9, "Q8_1", 32, 36),
            (10, "Q2_K", 256, 84),
            (11, "Q3_K", 256, 110),
            (12, "Q4_K", 256, 144),
            (13, "Q5_K", 256, 176),
            (14, "Q6_K", 256, 210),
            (15, "Q8_K", 256, 292),
            (16, "IQ2_XXS", 256, 66),
            (17, "IQ2_XS", 256, 74),
            (18, "IQ3_XXS", 256, 98),
            (19, "IQ1_S", 256, 50),
            (20, "IQ4_NL", 32, 18),
            (21, "IQ3_S", 256, 110),
            (22, "IQ2_S", 256, 82),
            (23, "IQ4_XS", 256, 136),
            (24, "I8", 1, 1),
            (25, "I16", 1, 2),
            (26, "I32", 1, 4),
            (27, "I64", 1, 8),
            (28, "F64", 1, 8),
            (29, "IQ1_M", 256, 56),
            (30, "BF16", 1, 2),
            (34, "TQ1_0", 256, 54),
            (35, "TQ2_0", 256, 66),
            (39, "MXFP4", 32, 17),
            (40, "NVFP4", 64, 36),
            (41, "Q1_0", 128, 18),
            (42, "Q2_0", 64, 18),
            (43, "F8_E4M3", 1, 1),
            (143, "PTQ1_0", 128, 28),
        ];
        assert_eq!(expected.len(), ALL_GGML_TYPES.len());
        for (code, name, block_size, type_size) in expected {
            let ty = GgmlType::from_code(code).unwrap_or_else(|| panic!("code {code} missing"));
            assert_eq!(ty.name(), name);
            assert_eq!(ty.block_layout(), (block_size, type_size), "{name}");
            assert_eq!(ty.code(), code);
        }
    }

    #[test]
    fn removed_and_unknown_codes_are_rejected() {
        for code in [4u32, 5, 31, 32, 33, 36, 37, 38, 44, 100, 142, 144, u32::MAX] {
            assert_eq!(GgmlType::from_code(code), None, "code {code}");
        }
    }

    #[test]
    fn only_four_types_are_dequantizable() {
        let dequantizable: Vec<_> = ALL_GGML_TYPES
            .iter()
            .copied()
            .filter(|ty| ty.is_dequantizable())
            .collect();
        assert_eq!(dequantizable, DEQUANTIZABLE_GGML_TYPES);
        assert_eq!(
            dequantizable,
            vec![GgmlType::F32, GgmlType::F16, GgmlType::Q4_0, GgmlType::Q8_0]
        );
    }
}
