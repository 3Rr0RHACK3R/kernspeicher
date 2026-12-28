# kernspeicher-lib

The library most people want: a cross-platform (Linux + Windows)
process-memory inspection engine. Read and write another process's memory
through a human-readable JSON map instead of hardcoded offsets scattered
through application code.

If you just want a command-line tool, see the sibling `kernspeicher` crate
(`cargo install kernspeicher`) instead -- it's a thin CLI built on this
library. Add *this* crate when you're writing Rust code that needs the API
directly.

## Install

```toml
[dependencies]
kernspeicher-lib = "0.1"
```

```bash
cargo add kernspeicher-lib
```

## Why a map file instead of hardcoded offsets

- An absolute address dies on ASLR and the next binary update.
- A byte **signature** (`48 8B 05 ?? ?? ?? ??`) survives recompiles as long
  as the compiler's instruction pattern doesn't change.
- A `.json` map is something you can read, diff in git, and hand to someone
  else -- unlike a blob of magic numbers buried in source.

## Quick start

```rust
use kernspeicher_lib::{Map, Process};

fn main() -> kernspeicher_lib::Result<()> {
    let map = Map::load("examples/example.json")?;
    let process = Process::attach_by_name("target-process")?;

    let player = process.resolve(&map, "local_player")?;
    let health = process.read_field(&map, "Player", "health", player)?;

    println!("Player health: {health:?}");
    Ok(())
}
```

The library starts read-only. Writing is an explicit, separate step:

```rust
use kernspeicher_lib::{Map, Process, Value};

let map = Map::load("examples/example.json")?;
let process = Process::attach_by_name("target-process")?.into_read_write();
let base = process.resolve(&map, "local_player")?;

process.write_field(&map, "Player", "health", base, Value::I32(100))?;
```

## Map format

```json
{
  "target": { "module": "target-process" },
  "structs": {
    "Player": {
      "fields": {
        "health": { "offset": "0x10", "type": "i32" },
        "ammo": { "offset": "0x14", "type": "i32", "xor": "0x5A5A5A5A" },
        "name": { "offset": "0x20", "type": "utf8", "len": 32 }
      }
    }
  },
  "roots": {
    "local_player": {
      "struct": "Player",
      "signature": "48 8B 05 ?? ?? ?? ?? 48 85 C0",
      "resolve": "riprelative",
      "displacement_at": 3,
      "instruction_length": 7,
      "dereference": 1
    }
  }
}
```

`??` is a wildcard byte. `resolve: "direct"` means the match address itself
is the pointer; `"riprelative"` decodes an x86-64 RIP-relative displacement.
`dereference` is how many extra pointer hops to follow after resolving the
root before landing on the struct. Unknown JSON keys are rejected
(`deny_unknown_fields`) -- a typo is a parse error, not a silently-ignored
field.

## Value scanning

The other half of "find anything, not just what's already mapped" -- scan
for an unknown address by the value it holds, then narrow by what changes:

```rust
use kernspeicher_lib::{FieldType, Process, ScanFilter, Value};

let process = Process::attach_by_name("target-process")?;
let mut results = process.scan_value(FieldType::I32, &Value::I32(100))?;
println!("initial candidates: {}", results.len());

// After the value changes in the target process:
let remaining = process.rescan_values(&mut results, ScanFilter::Increased)?;
println!("remaining candidates: {remaining}");
```

Filters: `Equal`, `NotEqual`, `Changed`, `Unchanged`, `Increased`,
`Decreased`. Numeric direction filters need a numeric type; equality/change
filters work on any fixed-width type.

## Lua scripting (optional)

```toml
[dependencies]
kernspeicher-lib = { version = "0.1", features = ["lua"] }
```

```lua
local map = kern.load_map("examples/example.json")
local proc = kern.attach("target-process")
local base = proc:resolve(map, "local_player")
print(proc:read_field(map, "Player", "health", base))
```

## Design notes

- `Address`, `Offset`, and `Size` are distinct types -- an offset can't be
  passed where an address is expected; it won't compile.
- Pointer arithmetic is checked, never wrapping.
- `Process<ReadOnly>` has no write method at all. `into_read_write()` is the
  one explicit, named opt-in into the writable half of the API.
- All `unsafe`/OS-specific code lives in the platform backends
  (`process_vm_readv`/`writev` on Linux, `ReadProcessMemory`/
  `WriteProcessMemory` on Windows); everything above that is safe Rust.
- Signature resolution refuses to guess: zero matches or more than one
  match is a hard error, never "picks the first one."

See the repository root README for the full map-format reference, the
`kernspeicher` CLI, and development/publishing notes.
