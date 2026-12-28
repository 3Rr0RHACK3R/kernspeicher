# Kernspeicher

A cross-platform (Linux + Windows) process-memory inspection engine. Read
and write another process's memory through a human-readable JSON map
instead of hardcoded offsets scattered through application code.

This repository publishes two crates:

| Crate | What it is | Install |
|---|---|---|
| [`kernspeicher-lib`](crates/kernspeicher-lib) | the library -- what most people actually want | `cargo add kernspeicher-lib` |
| [`kernspeicher`](crates/kernspeicher) | a thin CLI built on the library, no Rust required | `cargo install kernspeicher` |

Each crate has its own README with install instructions and usage examples.
This file covers the parts shared between them: the map format, design
notes, and how to build/test/publish the workspace.

> Earlier releases were published under the names `kernspeicher-core` and
> `kernsp`. Those names are retired -- use `kernspeicher-lib` and
> `kernspeicher` going forward.

## Why a map file instead of hardcoded offsets

- An absolute address dies on ASLR and the next binary update.
- A byte **signature** (`48 8B 05 ?? ?? ?? ??`) survives recompiles as long
  as the compiler's instruction pattern doesn't change.
- A `.json` map is something you can read, diff in git, and hand to
  someone else -- unlike a blob of magic numbers buried in source.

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

`??` is a wildcard byte. `resolve: "direct"` uses the match address itself;
`"riprelative"` decodes an x86-64 RIP-relative displacement. `dereference`
is how many extra pointer hops to follow after resolving the root before
landing on the struct. Unknown JSON keys are rejected
(`deny_unknown_fields`) -- a typo is a parse error, not a silently-ignored
field. See `examples/example.json` for the full worked example.

## Design notes

- `Address`, `Offset`, and `Size` are distinct types -- an offset can't be
  passed where an address is expected; it won't compile.
- Pointer arithmetic is checked, never wrapping.
- `Process<ReadOnly>` has no write method at all. `into_read_write()` is
  the one explicit, named opt-in into the writable half of the API.
- All `unsafe`/OS-specific code lives in the platform backends
  (`process_vm_readv`/`writev` on Linux, `ReadProcessMemory`/
  `WriteProcessMemory` on Windows); everything above that is safe Rust.
- Signature resolution refuses to guess: zero matches or more than one
  match is a hard error, never "picks the first one."

## Development

```bash
cargo test --workspace
```

## Publishing

`kernspeicher` depends on `kernspeicher-lib`, so publish the library first:

```bash
cargo publish -p kernspeicher-lib
# once it's live on crates.io's index:
cargo publish -p kernspeicher
```

## Contact

Found a bug, have a question, or want to contribute?

**Email:** kernsp.mail@proton.me
