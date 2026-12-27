# Kernspeicher (`kernsp`)

Kernspeicher is a cross-platform (Linux + Windows) process-memory inspection
engine. **`kernsp`** is its short name, published Rust package name, library
crate name, and command-line executable name.

It reads and writes another process's memory through a human-readable JSON
map rather than hardcoded offsets scattered through application code. A map
describes struct fields and how to find a root pointer at runtime, using byte
signatures and pointer resolution instead of relying only on absolute
addresses.

Kernspeicher is distributed as one public Rust package with two interfaces:

- **CLI:** install and run the `kernsp` command.
- **Library:** add the `kernsp` crate to a Rust application and call the API
  directly.

Both interfaces use the same `kernspeicher-core` engine internally.

## Installation

### Command-line tool

Install the published CLI:

```bash
cargo install kernsp
```

Then check the available commands:

```bash
kernsp --help
```

To build from a local checkout instead:

```bash
cargo build --release -p kernsp
```

The executable is written to `target/release/kernsp`.

### Rust library

Add the public package to your application:

```bash
cargo add kernsp
```

Or add it manually to `Cargo.toml`:

```toml
[dependencies]
kernsp = "0.1"
```

The `kernsp` package exposes the library API and the CLI binary. A basic
library example looks like this:

```rust
use kernsp::{Map, Process};

fn main() -> kernsp::Result<()> {
    let map = Map::load("examples/example.json")?;
    let process = Process::attach_by_name("target-process")?;

    let player = process.resolve(&map, "local_player")?;
    let health = process.read_field(&map, "Player", "health", player)?;

    println!("Player health: {health:?}");
    Ok(())
}
```

The example map is included in the source repository at
`examples/example.json`. Replace its illustrative target module and signature
with values that match the process you are inspecting.

## Quick CLI tour

Start with a process you own. On Linux, for example:

```bash
sleep 60 &
```

Find a module base address:

```bash
kernsp base --process sleep --module sleep
```

Resolve a named root from a map:

```bash
kernsp resolve --process target-process \
  --map examples/example.json --root local_player
```

Read a field at a known base address:

```bash
kernsp read --process target-process \
  --map examples/example.json \
  --struct Player --field health --base 0x7ff6a1b2c000
```

The `write` command explicitly opts into write access:

```bash
kernsp write --process target-process \
  --map examples/example.json \
  --struct Player --field health \
  --base 0x7ff6a1b2c000 --value 100
```

Use these operations only with processes and memory you own or are authorized
to inspect or modify. Operating-system permissions and process protections
still apply.

## Library API

The library starts in read-only mode:

```rust
use kernsp::{Map, Process};

let map = Map::load("examples/example.json")?;
let process = Process::attach_by_name("target-process")?;
let base = process.resolve(&map, "local_player")?;
let value = process.read_field(&map, "Player", "health", base)?;
println!("{value:?}");
```

Writing requires an explicit conversion to `ReadWrite`:

```rust
use kernsp::{Map, Process, Value};

let map = Map::load("examples/example.json")?;
let process = Process::attach_by_name("target-process")?.into_read_write();
let base = process.resolve(&map, "local_player")?;

process.write_field(
    &map,
    "Player",
    "health",
    base,
    Value::I32(100),
)?;
```

The public API also exposes `Process::attach_by_pid`, `read_bytes`,
`module_base`, `scan_value`, and `rescan_values`. The main types are re-exported
from `kernsp`, including `Map`, `Process`, `ReadOnly`, `ReadWrite`, `Address`,
`Offset`, `Size`, `FieldType`, `Value`, `Signature`, and the value-scan types.

## Map format

A map describes the target module, struct fields, and how to resolve a root
pointer. This is a simplified example:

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

`??` is a wildcard byte. `resolve: "direct"` uses the match address
itself; `"riprelative"` decodes an x86-64 RIP-relative displacement.
`dereference` controls the additional pointer hops after resolving the root.

Unknown JSON keys are rejected, so a misspelled property does not silently
become an ignored setting. See `examples/example.json` for the full example
file and its supported fields.

## Typed values and scanning

Field types include signed and unsigned integers, `f32`, `f64`, booleans,
byte arrays, UTF-8 strings, and pointers. Field offsets are represented as
hexadecimal strings in the map. Optional XOR masks are applied on reads and
writes; fixed-width byte and string fields use their declared lengths.

The library also supports stateful value scanning. For example:

```rust
use kernsp::{FieldType, Process, ScanFilter, Value};

let process = Process::attach_by_name("target-process")?;
let mut results = process.scan_value(FieldType::I32, &Value::I32(100))?;

println!("initial candidates: {}", results.len());

// After the value changes in the target process:
let remaining = process.rescan_values(&mut results, ScanFilter::Increased)?;
println!("increased candidates: {remaining}");
```

Available filters include `Equal`, `NotEqual`, `Changed`, `Unchanged`,
`Increased`, and `Decreased`. Numeric direction filters apply to numeric
values; equality and change filters also support non-numeric values.

## Lua feature

Lua support is optional. Enable it through the public `kernsp` package:

```toml
[dependencies]
kernsp = { version = "0.1", features = ["lua"] }
```

For a local workspace build, use:

```bash
cargo build -p kernsp --features lua
```

## Design notes

- `Address`, `Offset`, and `Size` are distinct types, preventing accidental
  interchange of addresses and offsets at compile time.
- Pointer arithmetic uses checked operations rather than wrapping.
- `Process<ReadOnly>` has no write methods. Calling `into_read_write()` is an
  explicit opt-in to the writable API.
- OS-specific and unsafe operations are isolated in the platform backends.
- Signature resolution reports zero or multiple matches instead of silently
  choosing an arbitrary result.

## Development and publishing

Run the workspace tests from the repository root:

```bash
cargo test --workspace
```

The workspace contains two publishable packages. `kernspeicher-core` is the engine
implementation dependency; `kernsp` is the public package users install and
add to their applications. Publish the dependency first:

```bash
cargo package -p kernspeicher-core
cargo publish -p kernspeicher-core

# After kernspeicher-core is available from the crates.io index:
cargo package -p kernsp
cargo publish -p kernsp
```

The `kernspeicher-core` package must be available on crates.io before publishing
`kernsp`, because `kernsp` depends on it.

## Contact

Found a bug, have a question, or want to contribute?

**Email:** hypernovaf2004v10slicks@gmail.com
