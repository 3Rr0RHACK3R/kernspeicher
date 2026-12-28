//! The user-facing API: attach, resolve a named root through a `Map`, read
//! and write typed struct fields. Everything below here is safe Rust; the
//! only `unsafe` in the whole engine lives in `platform::{linux,windows}`.

use crate::error::{KernError, Result};
use crate::map::{Map, ResolveKind, RootDef};
use crate::platform::{NativeProcess, PlatformProcess};
use crate::scan::Signature;
use crate::types::{Address, Offset, Size};
use crate::value::Value;
use crate::value_scan::{scan_regions, validate_value_width, ScanFilter, ScanResults};

/// Attach mode. `ReadOnly` has no write method at all -- not a runtime
/// check, a type-level one -- so a read-only handle literally cannot
/// corrupt the target's memory, by construction rather than convention.
pub struct ReadOnly;
pub struct ReadWrite;

pub struct Process<Mode = ReadOnly> {
    inner: NativeProcess,
    _mode: std::marker::PhantomData<Mode>,
}

impl Process<ReadOnly> {
    pub fn attach_by_name(name: &str) -> Result<Self> {
        Ok(Process {
            inner: NativeProcess::attach_by_name(name)?,
            _mode: std::marker::PhantomData,
        })
    }

    pub fn attach_by_pid(pid: u32) -> Result<Self> {
        Ok(Process {
            inner: NativeProcess::attach_by_pid(pid)?,
            _mode: std::marker::PhantomData,
        })
    }

    /// Upgrades to a handle that can write. Separate and explicit on
    /// purpose: you opt into the dangerous half of the API by name.
    pub fn into_read_write(self) -> Process<ReadWrite> {
        Process {
            inner: self.inner,
            _mode: std::marker::PhantomData,
        }
    }
}

impl<Mode> Process<Mode> {
    pub fn pid(&self) -> u32 {
        self.inner.pid()
    }

    pub fn read_bytes(&self, addr: Address, len: usize) -> Result<Vec<u8>> {
        self.inner.read_vec(addr, len)
    }

    pub fn module_base(&self, module: &str) -> Result<Address> {
        self.inner.module_base(module)
    }

    /// Find every readable address currently containing an exact typed value.
    pub fn scan_value(&self, ty: crate::value::FieldType, value: &Value) -> Result<ScanResults> {
        let needle = validate_value_width(ty, value, self.inner.pointer_width())?;
        let regions = self.inner.regions()?;
        scan_regions(&self.inner, ty, &needle, regions)
    }

    /// Re-read candidates and filter them against their previous snapshots.
    pub fn rescan_values(&self, results: &mut ScanResults, filter: ScanFilter) -> Result<usize> {
        results.retain_current(|address, len| self.inner.read_vec(address, len), filter)
    }

    /// Scans a module's memory for a signature and resolves it to a
    /// concrete, typed pointer as described by a `RootDef` from a `Map`.
    pub fn resolve(&self, map: &Map, root_name: &str) -> Result<Address> {
        let root = map.get_root(root_name)?;
        let regions = self.inner.regions()?;
        let module_suffix = map.target.module.to_ascii_lowercase();
        let sig = Signature::parse(&root.signature)?;
        let mut matches = Vec::new();
        for region in regions.into_iter().filter(|r| {
            r.readable
                && r.name
                    .as_deref()
                    .map(|name| name.to_ascii_lowercase().ends_with(module_suffix.as_str()))
                    .unwrap_or(false)
        }) {
            let bytes = self.inner.read_vec(region.base, region.size)?;
            for offset in sig.find_all(&bytes) {
                matches.push(region.base.add_size(Size(offset))?);
            }
        }
        let match_addr = match matches.len() {
            0 => return Err(KernError::SignatureNotFound),
            1 => matches[0],
            n => return Err(KernError::SignatureAmbiguous(n)),
        };

        let mut resolved = self.resolve_kind(root, match_addr)?;
        for _ in 0..root.dereference {
            let mut buf = [0u8; 8];
            let width = self.inner.pointer_width();
            self.inner.read(resolved, &mut buf[..width])?;
            resolved = Address(u64::from_le_bytes(buf));
        }
        Ok(resolved)
    }

    fn resolve_kind(&self, root: &RootDef, match_addr: Address) -> Result<Address> {
        match root.resolve {
            ResolveKind::Direct => Ok(match_addr),
            ResolveKind::RipRelative => {
                let disp_addr = match_addr.add_size(Size(root.displacement_at))?;
                let mut disp_bytes = [0u8; 4];
                self.inner.read(disp_addr, &mut disp_bytes)?;
                let disp = i32::from_le_bytes(disp_bytes);
                let next_instruction = match_addr.add_size(Size(root.instruction_length))?;
                next_instruction.add_offset(Offset(disp as i64))
            }
        }
    }

    /// Reads one named field of `struct_name` located at `base`.
    pub fn read_field(
        &self,
        map: &Map,
        struct_name: &str,
        field: &str,
        base: Address,
    ) -> Result<Value> {
        let def = map.get_struct(struct_name)?.get_field(field)?;
        let offset = Offset(def.offset_value()?);
        let addr = base.add_offset(offset)?;
        let size = def
            .ty
            .fixed_size(self.inner.pointer_width())
            .or(def.len)
            .ok_or_else(|| {
                KernError::NoSuchField(format!("{field}: missing `len` for a variable-width type"))
            })?;

        let mut bytes = self.inner.read_vec(addr, size)?;
        if let Some(mask) = def.xor_mask()? {
            apply_xor(&mut bytes, mask);
        }
        Value::decode(def.ty, &bytes)
    }
}

impl Process<ReadWrite> {
    pub fn write_field(
        &self,
        map: &Map,
        struct_name: &str,
        field: &str,
        base: Address,
        value: Value,
    ) -> Result<()> {
        let def = map.get_struct(struct_name)?.get_field(field)?;
        let offset = Offset(def.offset_value()?);
        let addr = base.add_offset(offset)?;
        let mut bytes = value.encode();
        let expected = def
            .ty
            .fixed_size(self.inner.pointer_width())
            .or(def.len)
            .ok_or_else(|| {
                KernError::NoSuchField(format!("{field}: missing `len` for a variable-width type"))
            })?;
        if def.ty == crate::value::FieldType::Utf8 && bytes.len() <= expected {
            bytes.resize(expected, 0);
        }
        if def.ty == crate::value::FieldType::Pointer && self.inner.pointer_width() == 4 {
            if let Value::Pointer(pointer) = &value {
                if *pointer > u32::MAX as u64 {
                    return Err(KernError::InvalidScan(
                        "pointer does not fit the target's 32-bit address width".into(),
                    ));
                }
                bytes.truncate(4);
            }
        }
        let type_matches = matches!(
            (def.ty, &value),
            (crate::value::FieldType::I8, Value::I8(_))
                | (crate::value::FieldType::U8, Value::U8(_))
                | (crate::value::FieldType::I16, Value::I16(_))
                | (crate::value::FieldType::U16, Value::U16(_))
                | (crate::value::FieldType::I32, Value::I32(_))
                | (crate::value::FieldType::U32, Value::U32(_))
                | (crate::value::FieldType::I64, Value::I64(_))
                | (crate::value::FieldType::U64, Value::U64(_))
                | (crate::value::FieldType::F32, Value::F32(_))
                | (crate::value::FieldType::F64, Value::F64(_))
                | (crate::value::FieldType::Bool, Value::Bool(_))
                | (crate::value::FieldType::Bytes, Value::Bytes(_))
                | (crate::value::FieldType::Utf8, Value::Utf8(_))
                | (crate::value::FieldType::Pointer, Value::Pointer(_))
        );
        if !type_matches {
            return Err(KernError::InvalidScan(format!(
                "value variant does not match field type {:?}",
                def.ty
            )));
        }
        if bytes.len() != expected {
            return Err(KernError::SizeMismatch {
                expected,
                got: bytes.len(),
            });
        }
        if let Some(mask) = def.xor_mask()? {
            apply_xor(&mut bytes, mask);
        }
        self.inner.write(addr, &bytes)
    }

    pub fn write_bytes(&self, addr: Address, data: &[u8]) -> Result<()> {
        self.inner.write(addr, data)
    }
}

fn apply_xor(bytes: &mut [u8], mask: u64) {
    let mask_bytes = mask.to_le_bytes();
    for (i, b) in bytes.iter_mut().enumerate() {
        *b ^= mask_bytes[i % 8];
    }
}
