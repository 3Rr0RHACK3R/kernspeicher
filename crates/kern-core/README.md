# Kernspeicher core engine (`kernspeicher-core`)

This package contains the internal engine used by the public **`kernsp`**
package. It provides the platform backends and typed process-memory API.

For normal application development, depend on `kernsp` instead:

```toml
[dependencies]
kernsp = "0.1"
```

The public `kernsp` package re-exports this engine's API and also provides the
`kernsp` command-line executable. See the main Kernspeicher repository README
for installation, API examples, map format, and development instructions.
