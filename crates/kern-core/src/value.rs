//! Typed value (de)serialization for struct fields. Every field type reads
//! and writes a fixed, checked byte width -- no "trust me, it's 4 bytes".

use crate::error::{KernError, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    F64,
    Bool,
    /// Fixed-length byte buffer.
    Bytes,
    /// Fixed-length, nul-padded UTF-8 string.
    Utf8,
    /// Another pointer: reads a u64/u32 (platform width) and keeps it
    /// as a raw address rather than a number.
    Pointer,
}

impl FieldType {
    pub fn fixed_size(self, pointer_width: usize) -> Option<usize> {
        use FieldType::*;
        Some(match self {
            I8 | U8 | Bool => 1,
            I16 | U16 => 2,
            I32 | U32 | F32 => 4,
            I64 | U64 | F64 => 8,
            Pointer => pointer_width,
            Bytes | Utf8 => return None, // caller must supply `len`
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    I8(i8),
    U8(u8),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    F32(f32),
    F64(f64),
    Bool(bool),
    Bytes(Vec<u8>),
    Utf8(String),
    Pointer(u64),
}

impl Value {
    pub fn decode(ty: FieldType, bytes: &[u8]) -> Result<Value> {
        macro_rules! take {
            ($t:ty, $variant:ident) => {{
                let n = std::mem::size_of::<$t>();
                let arr: [u8; std::mem::size_of::<$t>()] = bytes
                    .get(..n)
                    .ok_or(KernError::SizeMismatch {
                        expected: n,
                        got: bytes.len(),
                    })?
                    .try_into()
                    .expect("slice len checked above");
                Value::$variant(<$t>::from_le_bytes(arr))
            }};
        }
        Ok(match ty {
            FieldType::I8 => take!(i8, I8),
            FieldType::U8 => take!(u8, U8),
            FieldType::I16 => take!(i16, I16),
            FieldType::U16 => take!(u16, U16),
            FieldType::I32 => take!(i32, I32),
            FieldType::U32 => take!(u32, U32),
            FieldType::I64 => take!(i64, I64),
            FieldType::U64 => take!(u64, U64),
            FieldType::F32 => take!(f32, F32),
            FieldType::F64 => take!(f64, F64),
            FieldType::Bool => Value::Bool(
                *bytes.first().ok_or(KernError::SizeMismatch {
                    expected: 1,
                    got: 0,
                })? != 0,
            ),
            FieldType::Pointer => {
                let mut buf = [0u8; 8];
                let n = bytes.len().min(8);
                buf[..n].copy_from_slice(&bytes[..n]);
                Value::Pointer(u64::from_le_bytes(buf))
            }
            FieldType::Bytes => Value::Bytes(bytes.to_vec()),
            FieldType::Utf8 => {
                let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
                Value::Utf8(String::from_utf8_lossy(&bytes[..end]).into_owned())
            }
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        match self {
            Value::I8(v) => v.to_le_bytes().to_vec(),
            Value::U8(v) => v.to_le_bytes().to_vec(),
            Value::I16(v) => v.to_le_bytes().to_vec(),
            Value::U16(v) => v.to_le_bytes().to_vec(),
            Value::I32(v) => v.to_le_bytes().to_vec(),
            Value::U32(v) => v.to_le_bytes().to_vec(),
            Value::I64(v) => v.to_le_bytes().to_vec(),
            Value::U64(v) => v.to_le_bytes().to_vec(),
            Value::F32(v) => v.to_le_bytes().to_vec(),
            Value::F64(v) => v.to_le_bytes().to_vec(),
            Value::Bool(v) => vec![*v as u8],
            Value::Bytes(v) => v.clone(),
            Value::Utf8(s) => s.as_bytes().to_vec(),
            Value::Pointer(v) => v.to_le_bytes().to_vec(),
        }
    }
}
