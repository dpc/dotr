# dotr

`dotr` manages dotfiles with symlinks and editable copies. Use `link` and `unlink` for individual
operations, or `reconcile` to manage links and seed editable copies across
activations. Use `sync` to compare and update editable copies against your checkout.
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
See [Editable files](#editable-files) for writable copies. `reconcile` never
removes real directories and rejects `--force`.

For files and directories with `traverse = "link"`, the target prefix defaults
to the absolute source path without resolving symlinks. To inspect a generation
at a different `--src-dir` while writing stable links, pass an absolute
`--link-root /etc/dot`. `reconcile` copies source symlink targets verbatim.

## Editable files

If a checkout file goes missing, recreate it before using `--adopt` or
`--restore`. Neither command propagates deletions.

Choose small regular files you want to edit in place. Pass the same selection
to `reconcile` and `sync`, repeating `--editable` for each exact relative path.
Exclude symlinks, `.git`, `.dotr`, and subtrees with `traverse = "link"`.

```sh
state="$HOME/.local/state/dotr"
dotr --src-dir /etc/dot --dst-dir "$HOME" reconcile \
  --manifest "$state/dot.json" --state-dir "$state/editable" \
  --editable .config/helix/config.toml

sync_dot() {
  dotr --src-dir "$HOME/nix/dot" --dst-dir "$HOME" sync \
    --state-dir "$state/editable" --editable .config/helix/config.toml "$@"
}
sync_dot --status
sync_dot --diff
sync_dot
```

`reconcile` seeds missing, untracked files and replaces links in place if
their targets exactly match the recorded, desired, or legacy targets. Run
`reconcile` before `sync` to migrate from links. It leaves tracked files alone,
even on rollback or after local deletion. If the generation lacks a selected
file, `reconcile` leaves its editable copy and baseline alone; resolve any
surviving link by hand first. Use the same selection for both commands and keep the same state directory
when changing it. If you drop
a path and the generation still contains its source, `reconcile` expects a
link there again.

`sync` reads your checkout without a rebuild. Pass
`--overlay-dir /path/to/host/dot` to prefer host overrides. For `reconcile`,
supply a merged tree.

- `--status` prints paths and actions; `--diff` adds unified diffs. Both are
  read-only. Plain `sync` shows diffs and applies safe changes.
- If the local bytes match the saved baseline, install checkout changes.
  If both copies agree, save their contents as the baseline.
- Keep local changes (including deletions) when only home changed.
  When both changed differently, show both diffs against the baseline and
  keep all three versions. A pre-existing different local file without a
  baseline also conflicts. Missing checkout files always conflict; dotr
  never propagates deletions. `sync` returns an error on conflicts after
  applying independent updates. Inspection commands still succeed.
- To resolve a conflict, edit the files until they match and run `sync` again,
  or choose a side. `sync_dot --adopt .config/helix/config.toml` copies your
  local contents over the host override if present, or over the shared checkout
  file otherwise. Both files must exist.
  `sync_dot --restore .config/helix/config.toml` overwrites or recreates the
  local copy from the checkout. Inspect `--diff` first: either command can
  discard changes.

`dotr` installs a new private file that you can write to and, if the source
is owner-executable, execute. It uses Linux reflinks where supported and
copies otherwise. `sync` compares file contents, not permissions, extended
attributes, or other metadata. Read [SECURITY.md](SECURITY.md) before use.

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
Source and destination bases must not overlap, except with `sync` as described in `SECURITY.md`.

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
