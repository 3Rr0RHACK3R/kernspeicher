//! The human-readable "memory map" format: one JSON file that describes a
//! stripped/obfuscated binary's internals -- struct layouts and how to find
//! them at runtime (signature scan + pointer chain) -- without needing debug
//! symbols. This is the artifact you'd actually share or commit to git.

use crate::error::{KernError, Result};
use crate::value::FieldType;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldDef {
    pub offset: String, // hex string, e.g. "0x10"
    #[serde(rename = "type")]
    pub ty: FieldType,
    /// Required for `bytes` / `utf8` fields; ignored (and should be
    /// omitted) for fixed-width types.
    #[serde(default)]
    pub len: Option<usize>,
    /// Optional XOR mask applied/removed on read/write, as a hex string.
    /// Handles the "baby's first obfuscation" case; anything fancier
    /// belongs in a custom transform, not this field.
    #[serde(default)]
    pub xor: Option<String>,
}

impl FieldDef {
    pub fn offset_value(&self) -> Result<i64> {
        parse_hex_i64(&self.offset)
            .ok_or_else(|| KernError::NoSuchField(format!("bad offset literal: {}", self.offset)))
    }

    pub fn xor_mask(&self) -> Result<Option<u64>> {
        match &self.xor {
            None => Ok(None),
            Some(s) => parse_hex_u64(s)
                .map(Some)
                .ok_or_else(|| KernError::NoSuchField(format!("bad xor literal: {s}"))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StructDef {
    pub fields: HashMap<String, FieldDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "lowercase")]
pub enum ResolveKind {
    /// The byte pattern itself IS the address (e.g. a known static table).
    Direct,
    /// x86-64 RIP-relative lea/mov: address = next_instruction + i32 displacement.
    RipRelative,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootDef {
    #[serde(rename = "struct")]
    pub struct_name: String,
    /// Space-separated hex bytes, `??` as a wildcard, e.g. "48 8B 05 ?? ?? ?? ??".
    pub signature: String,
    pub resolve: ResolveKind,
    /// Byte offset within the match where the displacement/address starts.
    #[serde(default)]
    pub displacement_at: usize,
    /// Total instruction length, used to compute the "next instruction"
    /// address for rip-relative resolution.
    #[serde(default)]
    pub instruction_length: usize,
    /// How many extra pointer dereferences to follow after resolving the
    /// base address (0 = the resolved address already IS the struct).
    #[serde(default)]
    pub dereference: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetDef {
    pub module: String,
    #[serde(default)]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Map {
    pub target: TargetDef,
    pub structs: HashMap<String, StructDef>,
    #[serde(default)]
    pub roots: HashMap<String, RootDef>,
}

impl Map {
    pub fn load(path: impl AsRef<Path>) -> Result<Map> {
        let text = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&text)?)
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(path, text)?;
        Ok(())
    }

    pub fn get_struct(&self, name: &str) -> Result<&StructDef> {
        self.structs
            .get(name)
            .ok_or_else(|| KernError::NoSuchStruct(name.to_string()))
    }

    pub fn get_root(&self, name: &str) -> Result<&RootDef> {
        self.roots
            .get(name)
            .ok_or_else(|| KernError::NoSuchRoot(name.to_string()))
    }
}

impl StructDef {
    pub fn get_field(&self, name: &str) -> Result<&FieldDef> {
        self.fields
            .get(name)
            .ok_or_else(|| KernError::NoSuchField(name.to_string()))
    }
}

fn parse_hex_i64(s: &str) -> Option<i64> {
    let (neg, s) = s.strip_prefix('-').map_or((false, s), |rest| (true, rest));
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))?;
    let v = i64::from_str_radix(s, 16).ok()?;
    Some(if neg { -v } else { v })
}

fn parse_hex_u64(s: &str) -> Option<u64> {
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))?;
    u64::from_str_radix(s, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_a_minimal_map() {
        let json = r#"{
            "target": { "module": "game.exe" },
            "structs": {
                "Player": {
                    "fields": {
                        "health": { "offset": "0x10", "type": "i32" },
                        "name": { "offset": "0x20", "type": "utf8", "len": 32 }
                    }
                }
            },
            "roots": {}
        }"#;
        let map: Map = serde_json::from_str(json).unwrap();
        let player = map.get_struct("Player").unwrap();
        assert_eq!(
            player.get_field("health").unwrap().offset_value().unwrap(),
            0x10
        );
    }

    #[test]
    fn rejects_unknown_fields_instead_of_silently_ignoring_typos() {
        let json = r#"{
            "target": { "module": "game.exe" },
            "structs": {
                "Player": {
                    "fields": {
                        "health": { "ofset": "0x10", "type": "i32" }
                    }
                }
            },
            "roots": {}
        }"#;
        assert!(serde_json::from_str::<Map>(json).is_err());
    }
}
