# dotr

`dotr` manages dotfiles with symlinks. Use `link` and `unlink` for individual
operations, or `reconcile` to record and update managed links across activations.
The `link` and `unlink` operations support `--force`.

## Installation

* [Install Rust](https://www.rustup.rs/)

```
cargo install dotr
```

## Usage

```
dotr help
```

All operations take a destination base `--dst-dir <DIR>` and an optional source
base `--src-dir <DIR>` (default `.`). Add `--dry-run` to run without
creating or removing anything.

## Reconcile managed links

Run `reconcile` each time you activate a changed source tree. Preview the
changes with `--dry-run`:

```sh
dotr --dry-run --src-dir /etc/dot --dst-dir "$HOME" reconcile \
  --manifest "$HOME/.local/state/dotr/dot.json" --legacy-src-dir "$HOME/old-dot"
```

Run the same command without `--dry-run` to apply the changes. Use a dedicated,
trusted JSON manifest for each source tree and destination pair, and keep the
same manifest across generations. If different manifests share a destination,
assign them disjoint sets of managed paths. If the manifest doesn't exist,
`reconcile` starts with no recorded links.

`reconcile` adopts existing links that match the desired targets. It updates or
prunes a recorded link only if its target still matches the recorded target
exactly. At a path where it wants to place a link, it can also replace a link
whose target is exactly `--legacy-src-dir/<relative path>`. The legacy tree need
not exist. Other collisions cause `reconcile` to fail before making changes.
`reconcile` never removes real directories and rejects `--force`.

For files and directories with `traverse = "link"`, the target prefix defaults
to the absolute source path without resolving symlinks. To inspect a generation
at a different `--src-dir` while writing stable links, pass an absolute
`--link-root /etc/dot`. `reconcile` copies source symlink targets verbatim.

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
not generally confine operations beneath `--dst-dir`: symlinks in intermediate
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
A missing nested `.dotr` file selects default traversal. For `link` and
`unlink`, a dangling `.dotr` symlink also selects default traversal without a
warning. If a nested `.dotr` file is unreadable or malformed, those commands
warn and use default traversal. `reconcile` fails on a nested `.dotr` file
that is dangling, unreadable, or malformed.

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
