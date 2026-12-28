# kernspeicher

The command-line tool for `kernspeicher-lib`: read and write another
process's memory through a JSON map, without writing any Rust.

If you're writing a Rust application and want the API directly, depend on
[`kernspeicher-lib`](../kernspeicher-lib) instead -- this crate is a
bin-only wrapper around it with no public library API of its own.

## Install

```bash
cargo install kernspeicher
```

```bash
kernspeicher --help
```

Building from a local checkout:

```bash
cargo build --release -p kernspeicher
```

## Quick tour

Start with a process you own. On Linux, for example:

```bash
sleep 60 &
```

Find a module's base address:

```bash
kernspeicher base --process sleep --module sleep
```

Resolve a named root from a map:

```bash
kernspeicher resolve --process target-process \
  --map examples/example.json --root local_player
```

Read a field at a known base address:

```bash
kernspeicher read --process target-process \
  --map examples/example.json \
  --struct Player --field health --base 0x7ff6a1b2c000
```

`write` explicitly opts into write access:

```bash
kernspeicher write --process target-process \
  --map examples/example.json \
  --struct Player --field health \
  --base 0x7ff6a1b2c000 --value 100
```

Only use these against processes and memory you own or are authorized to
inspect or modify -- OS permissions and process protections still apply.

See the repository root README for the map-format reference and
`kernspeicher-lib`'s README for the library API.
