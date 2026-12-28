//! Stateful value scanning for live process memory.
use crate::error::{KernError, Result};
use crate::types::Address;
use crate::value::{FieldType, Value};
const CHUNK_SIZE: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum ScanFilter {
    Equal(Value),
    NotEqual(Value),
    Changed,
    Unchanged,
    Increased,
    Decreased,
}

#[derive(Debug, Clone)]
pub struct ScanCandidate {
    pub address: Address,
    previous: Vec<u8>,
}

// Results retain the previous bytes for each candidate, allowing repeated rescans.
#[derive(Debug, Clone)]
pub struct ScanResults {
    pub field_type: FieldType,
    width: usize,
    candidates: Vec<ScanCandidate>,
}
impl ScanResults {
    pub fn len(&self) -> usize {
        self.candidates.len()
    }
    pub fn is_empty(&self) -> bool {
        self.candidates.is_empty()
    }
    pub fn addresses(&self) -> impl Iterator<Item = Address> + '_ {
        self.candidates.iter().map(|c| c.address)
    }
    pub fn candidates(&self) -> &[ScanCandidate] {
        &self.candidates
    }
    pub fn value_at(&self, index: usize) -> Result<Value> {
        let candidate = self
            .candidates
            .get(index)
            .ok_or_else(|| KernError::InvalidScan("candidate index out of range".into()))?;
        Value::decode(self.field_type, &candidate.previous)
    }
    pub(crate) fn new(field_type: FieldType, width: usize, candidates: Vec<ScanCandidate>) -> Self {
        Self {
            field_type,
            width,
            candidates,
        }
    }
    pub(crate) fn retain_current<F>(&mut self, mut read: F, filter: ScanFilter) -> Result<usize>
    where
        F: FnMut(Address, usize) -> Result<Vec<u8>>,
    {
        let mut kept = Vec::with_capacity(self.candidates.len());
        for mut candidate in self.candidates.drain(..) {
            let Ok(current) = read(candidate.address, self.width) else {
                continue;
            };
            if current.len() != self.width {
                continue;
            }
            if compare_values(self.field_type, &candidate.previous, &current, &filter)? {
                candidate.previous = current;
                kept.push(candidate);
            }
        }
        self.candidates = kept;
        Ok(self.candidates.len())
    }
}

fn compare_values(ty: FieldType, before: &[u8], after: &[u8], filter: &ScanFilter) -> Result<bool> {
    let old = Value::decode(ty, before)?;
    let new = Value::decode(ty, after)?;
    use ScanFilter::*;
    Ok(match filter {
        Equal(expected) => {
            if !value_matches_type(ty, expected) || expected.encode().len() != after.len() {
                return Err(KernError::InvalidScan(format!(
                    "comparison value does not match {ty:?}"
                )));
            }
            new == *expected
        }
        NotEqual(expected) => {
            if !value_matches_type(ty, expected) || expected.encode().len() != after.len() {
                return Err(KernError::InvalidScan(format!(
                    "comparison value does not match {ty:?}"
                )));
            }
            new != *expected
        }
        Changed => old != new,
        Unchanged => old == new,
        Increased => numeric_cmp(&new, &old).is_some_and(|o| o.is_gt()),
        Decreased => numeric_cmp(&new, &old).is_some_and(|o| o.is_lt()),
    })
}

fn value_matches_type(ty: FieldType, value: &Value) -> bool {
    matches!(
        (ty, value),
        (FieldType::I8, Value::I8(_))
            | (FieldType::U8, Value::U8(_))
            | (FieldType::I16, Value::I16(_))
            | (FieldType::U16, Value::U16(_))
            | (FieldType::I32, Value::I32(_))
            | (FieldType::U32, Value::U32(_))
            | (FieldType::I64, Value::I64(_))
            | (FieldType::U64, Value::U64(_))
            | (FieldType::F32, Value::F32(_))
            | (FieldType::F64, Value::F64(_))
            | (FieldType::Bool, Value::Bool(_))
            | (FieldType::Bytes, Value::Bytes(_))
            | (FieldType::Utf8, Value::Utf8(_))
            | (FieldType::Pointer, Value::Pointer(_))
    )
}

fn numeric_cmp(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    use Value::*;
    match (a, b) {
        (I8(a), I8(b)) => Some(a.cmp(b)),
        (U8(a), U8(b)) => Some(a.cmp(b)),
        (I16(a), I16(b)) => Some(a.cmp(b)),
        (U16(a), U16(b)) => Some(a.cmp(b)),
        (I32(a), I32(b)) => Some(a.cmp(b)),
        (U32(a), U32(b)) => Some(a.cmp(b)),
        (I64(a), I64(b)) => Some(a.cmp(b)),
        (U64(a), U64(b)) => Some(a.cmp(b)),
        (F32(a), F32(b)) => a.partial_cmp(b),
        (F64(a), F64(b)) => a.partial_cmp(b),
        _ => None,
    }
}

pub(crate) fn validate_value_width(
    ty: FieldType,
    value: &Value,
    pointer_width: usize,
) -> Result<Vec<u8>> {
    let mut bytes = value.encode();
    let expected = ty.fixed_size(pointer_width).unwrap_or(bytes.len());
    if ty == FieldType::Pointer && pointer_width == 4 {
        if let Value::Pointer(pointer) = value {
            if *pointer > u32::MAX as u64 {
                return Err(KernError::InvalidScan(
                    "pointer does not fit the target's 32-bit address width".into(),
                ));
            }
            bytes.truncate(4);
        }
    }
    let type_matches = matches!(
        (ty, value),
        (FieldType::I8, Value::I8(_))
            | (FieldType::U8, Value::U8(_))
            | (FieldType::I16, Value::I16(_))
            | (FieldType::U16, Value::U16(_))
            | (FieldType::I32, Value::I32(_))
            | (FieldType::U32, Value::U32(_))
            | (FieldType::I64, Value::I64(_))
            | (FieldType::U64, Value::U64(_))
            | (FieldType::F32, Value::F32(_))
            | (FieldType::F64, Value::F64(_))
            | (FieldType::Bool, Value::Bool(_))
            | (FieldType::Bytes, Value::Bytes(_))
            | (FieldType::Utf8, Value::Utf8(_))
            | (FieldType::Pointer, Value::Pointer(_))
    );
    if bytes.is_empty() || bytes.len() != expected || !type_matches {
        return Err(KernError::InvalidScan(format!(
            "value does not match {ty:?} width {expected}"
        )));
    }
    Value::decode(ty, &bytes)?;
    Ok(bytes)
}

pub(crate) fn scan_regions<P: crate::platform::PlatformProcess>(
    process: &P,
    ty: FieldType,
    needle: &[u8],
    regions: impl IntoIterator<Item = crate::platform::MemoryRegion>,
) -> Result<ScanResults> {
    let width = needle.len();
    let mut candidates = Vec::new();
    for region in regions
        .into_iter()
        .filter(|r| r.readable && r.size >= width)
    {
        let mut offset = 0usize;
        while offset < region.size {
            let primary = (region.size - offset).min(CHUNK_SIZE);
            let read_len = primary.saturating_add(width - 1).min(region.size - offset);
            let start = region.base.add_size(crate::types::Size(offset))?;
            let Ok(bytes) = process.read_vec(start, read_len) else {
                offset += primary;
                continue;
            };
            if bytes.len() >= width {
                for pos in 0..=bytes.len() - width {
                    if pos >= primary {
                        break;
                    }
                    if bytes[pos..pos + width] == *needle {
                        candidates.push(ScanCandidate {
                            address: start.add_size(crate::types::Size(pos))?,
                            previous: bytes[pos..pos + width].to_vec(),
                        });
                    }
                }
            }
            offset += primary;
        }
    }
    Ok(ScanResults::new(ty, width, candidates))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn increased_filter_updates_snapshot_then_changed_drops_equal() {
        let mut r = ScanResults::new(
            FieldType::I32,
            4,
            vec![ScanCandidate {
                address: Address(0x1000),
                previous: 10i32.to_le_bytes().to_vec(),
            }],
        );
        assert_eq!(
            r.retain_current(
                |_, _| Ok(12i32.to_le_bytes().to_vec()),
                ScanFilter::Increased
            )
            .unwrap(),
            1
        );
        assert_eq!(r.value_at(0).unwrap(), Value::I32(12));
        assert_eq!(
            r.retain_current(|_, _| Ok(12i32.to_le_bytes().to_vec()), ScanFilter::Changed)
                .unwrap(),
            0
        );
    }
    #[test]
    fn rejects_wrong_initial_value_width() {
        assert!(validate_value_width(FieldType::I32, &Value::U64(1), 8).is_err());
    }
}
