//! # Kernspeicher Library (`kernspeicher-lib`)
//!
//! A small, cross-platform engine for reading and writing another process's
//! memory through a human-readable map instead of hardcoded offsets.
//!
//! Core idea: a `Map` is a JSON file describing struct layouts and how to
//! find them at runtime (byte-signature scan + pointer chain), so a
//! stripped/obfuscated/no-debug-info binary becomes something you can read
//! in plain fields instead of raw hex. The map is the artifact you write
//! once, share, and keep across binary updates (signatures survive
//! recompiles; absolute addresses don't).
//!
//! Layered so each piece is independently testable:
//! - `platform`: the only place with OS-specific/`unsafe` code (Linux via
//!   `process_vm_readv`/`writev`, Windows via `ReadProcessMemory`/`WriteProcessMemory`).
//! - `scan`: signature (byte-pattern with wildcards) scanning.
//! - `map`: the JSON map format (`serde`, `deny_unknown_fields`).
//! - `value`: typed decode/encode for struct fields.
//! - `process`: the safe, typed, public API (`Process<ReadOnly>` / `Process<ReadWrite>`).
//! - `lua` (feature = "lua"): native scripting bindings via `mlua`.

pub mod error;
pub mod map;
pub mod platform;
pub mod process;
pub mod scan;
pub mod types;
pub mod value;
pub mod value_scan;

#[cfg(feature = "lua")]
pub mod lua;

pub use error::{KernError, Result};
pub use map::Map;
pub use process::{Process, ReadOnly, ReadWrite};
pub use scan::Signature;
pub use types::{Address, Offset, Size};
pub use value::{FieldType, Value};
pub use value_scan::{ScanCandidate, ScanFilter, ScanResults};
