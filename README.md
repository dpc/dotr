# dotr

`dotr` is a very simple dotfile manager.

It supports `link` and `unlink` operations and couple
of basic flags like `force`.

## Installation

* [Install Rust](https://www.rustup.rs/)

```
cargo install dotr
```

## Usage

```
dotr help
```

Both operations take a destination base `--dst-dir <DIR>` and an optional source
base `--src-dir <DIR>` (default `.`). Add `--dry-run` to inspect what an
operation would do without creating or removing anything.

## Symlinks

Source symlinks are copied verbatim: the destination link receives exactly the
target string of the source link, and `dotr` never rewrites it. Absolute targets
keep working unchanged. Relative targets are resolved against the destination
link's own location, so a target that pointed at a sibling outside the linked
subtree can dangle once it lands in the destination. Shaping the destination
tree like the source tree gives relative targets the best chance of resolving.

## Logging

Logs use `tracing`, are written to standard error, and default to the `info`
level. Set `DOTR_LOG` to a
[`tracing-subscriber` filter](https://docs.rs/tracing-subscriber/latest/tracing_subscriber/filter/struct.EnvFilter.html)
to control filtering, for example:

```sh
DOTR_LOG=dotr=debug dotr --dst-dir "$HOME" link
```

When `DOTR_LOG` is unset, `-v` selects `debug` and `-vv` selects `trace`.
An empty `DOTR_LOG` uses that fallback; an invalid filter is a startup error.

## Safety

`dotr` is a convenience tool for trusted, quiescent directory trees. It does
not confine operations beneath `--dst-dir`: symlinks in intermediate
destination path components can redirect writes and removals elsewhere.
Source and destination bases must not overlap.

`--force` may replace or delete entries that `dotr` did not create. Operations
are non-transactional and provide no rollback, so review paths and keep
recoverable backups before using force mode. Do not run `dotr` with elevated
privileges or on paths writable by untrusted users. See [`SECURITY.md`](SECURITY.md)
for the complete reliability model.

## `.dotr` directory config

A `.dotr` file (TOML format) can be placed in a non-root directory within the
source tree to control how that directory is handled. Root-level configuration
files are skipped but do not alter traversal.

### `traverse`

Controls how the directory is traversed during link/unlink operations.

- `traverse = "link"` — Instead of traversing the directory and linking its contents individually, create a symlink to the directory itself. This is useful when new files created in the destination should automatically appear in the source (e.g. for revision control).

The `.dotr` file itself is never linked to the destination.
A directory with no `.dotr` file is not reported. A configuration file that
cannot be read or parsed is logged as a warning and treated as default
traversal.

Changing a directory's traversal mode does not undo the earlier operation. See
[`SECURITY.md`](SECURITY.md) for both transition hazards: adding
`traverse = "link"` strands the per-file links an earlier normal link created,
and removing it leaves a directory symlink that `unlink --force` follows back
into the source tree.

Example `.dotr` file:

```toml
traverse = "link"
```

## License

dotr is licensed under: MPL-2.0

## AI usage disclosure

[I use LLMs when working on my projects.](https://dpc.pw/posts/he-went-to-the-slop-side/)
