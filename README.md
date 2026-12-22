# dotr

Install dotfiles as writable files. Edit them in place, review local changes,
and bring selected edits back into your checkout. `dotr` compares three copies
of each managed regular file:

- **Source**: the file in your dotfiles checkout.
- **Installed**: the independent file your applications use.
- **Baseline**: a private copy of the last contents shared by source and
  installed files.

`dotr` uses Linux reflinks when available and copies bytes otherwise. Editing
one version leaves the other two unchanged. `dotr` compares file contents only.
New installed files have mode `0600`, or `0700` if the source is executable
by its owner.

## Get started

On Unix, run `cargo install --path .` from the `dotr` checkout. Back up your
files and read [SECURITY.md](SECURITY.md) before installing dotfiles. Run these
commands from a directory that contains only the files you want to manage:

```sh
cd ~/dotfiles
dotr --dst-dir "$HOME" --dry-run install
dotr --dst-dir "$HOME" install
```

The destination must exist. Pass `--src-dir DIR` before the command to use
another source instead of the current directory. To use a different private
state directory, pass `--state-dir DIR` after each command. By default dotr
stores baselines at `~/.state/dotr/<destination-hash>/current/<relative-path>`.
The hash stays the same for a given absolute destination path. `dotr` also
checks the destination identity. Existing state with a `base/` tree keeps using
that layout.

## Review and resolve changes

```sh
dotr --dst-dir "$HOME" status
dotr --dst-dir "$HOME" diff
dotr --dst-dir "$HOME" diff --source
```

`status` lists changed regular files without showing contents. `diff` compares
installed files against their baselines; it works without the checkout.
`diff --source` compares source files against the same baselines.
`dotr` shows unified diffs for text changes and lists binary changes by name.

Run `install` again to pull source changes into installed files that still
match their baselines. If source and installed contents match, `dotr` records
those contents as the baseline. It preserves local edits and deletions.
If both sides changed differently, or an unrelated file already occupies
the destination, dotr reports a conflict and exits with an error after
applying independent changes. Choose how to resolve each file:

```sh
# Keep local edits: overwrite the source file.
dotr --dst-dir "$HOME" adopt .config/helix/config.toml
# Alternatively, discard local edits: reinstall from source.
dotr --dst-dir "$HOME" restore .config/helix/config.toml
```

Both commands update the baseline. Use normalized relative paths to regular
files. `adopt` needs both files, `restore` needs the source. To merge manually,
edit the two files until they match, then run `install`.

`--force install` overwrites local edits. `--force uninstall` removes edited
installed files and their baselines.

`uninstall` removes installed files that still match their baselines and
forgets those baselines, including for files already deleted locally.
It leaves modified files and their baselines in place. It only visits paths
still present in the source. Retire files before removing them from the
checkout, or review and remove their installed copies and baselines by hand.
`--force` before `install` or `uninstall` can overwrite or delete unrelated
files. Preview with `--dry-run`.

## Traversal and migration

`install` and `uninstall` replace the old `link` and `unlink` operations.
See the `pre-three-way` tag for the old commands. On first install, `dotr`
replaces a symlink whose target exactly matches the absolute source file path
with a writable copy.
Source symlinks keep their original target bytes, even if a relative target
will now dangle. To link a directory instead of traversing it,
put `traverse = "link"` in that directory’s `.dotr` file. `uninstall` removes
matching links. Resolve changes of file type or traversal mode by hand.
`dotr` skips `.git` entries and `.dotr` control files. Root-level `.dotr`
has no effect. Invalid nested configuration fails the scan.

## Generation activation and checkout sync

If you manage your dotfiles in a checkout such as `~/nix` and deploy through
generations, use `reconcile` to manage links and install writable copies from
the approved generation. You can make temporary edits to those copies in your
home directory without changing the checkout. Use `sync --status` to check what
changed and `sync --show PATH` to capture the installed file for review before
bringing edits back into the checkout:

```sh
state="$HOME/.local/state/dotr"
dotr --src-dir /etc/dot --dst-dir "$HOME" reconcile \
  --manifest "$state/dot.json" --state-dir "$state/editable" \
  --all-editable --link-path bin --update-editable

# Use the real generation directory, not a symlink to it, as the sync source.
generation="$(realpath /etc/dot)"
dotr --src-dir "$generation" --dst-dir "$HOME" sync \
  --state-dir "$state/editable" --editable-from "$generation" \
  --link-path bin --status
dotr --src-dir "$generation" --dst-dir "$HOME" sync \
  --state-dir "$state/editable" --editable-from "$generation" \
  --link-path bin --show .config/helix/config.toml
```

If you deploy directly from a live checkout, point `sync` at that checkout to
review and apply changes without rebuilding a generation:

```sh
sync_dot() {
  dotr --src-dir "$HOME/dotfiles" --dst-dir "$HOME" sync \
    --state-dir "$state/editable" --editable-from /etc/dot --link-path bin "$@"
}
sync_dot --status
sync_dot --diff
sync_dot
```

`--all-editable` selects regular files except paths under explicit
`--link-path` exceptions. Repeat that option for each relative file or subtree,
using the same list for both commands. A link-path prefix need not exist.
`--editable-from` scans the activated generation for the selection: it excludes
files that exist only in the checkout. Retire removed copies manually.
Alternatively pass repeated `--editable RELPATH` to both commands for an exact
selection. Without an editable selection `reconcile` manages only generation
links.

`reconcile` seeds missing untracked files and converts exact managed, desired
or legacy links. With `--update-editable`, it also refreshes unmodified copies
on every activation, including rollbacks. It preserves local edits and
deletions. If both sides changed differently, or a pre-existing file has no
baseline and differs from the generation, it reports the conflicting paths on
stderr and exits 3 after applying independent changes and saving the manifest.
A dry run reports the same conflicts without writing. Without
`--update-editable`, `reconcile` leaves tracked editable files alone.

Add `--merge-editable` to `--update-editable` to attempt a three-way line
merge when both sides have changed. The baseline, installed file, and
generation file must all exist and contain UTF-8 text. The only allowed
control characters are tabs and line endings (LF or CRLF). On success,
`dotr` installs the merged result and records the generation file as the
baseline so local changes remain visible. Review the result: nonoverlapping
edits can interact. If conflicts remain, `dotr` leaves the installed bytes
and baseline untouched and writes no conflict markers.

With `--update-editable`, `dotr` prints the plan to stdout after preflight,
including with `--dry-run` or `DOTR_LOG=off`. Each line has the form
`dotr: merged "relative/path"` and shows a Rust debug-quoted path, with no
file contents. Editable actions are `install`, `update`, `record` (baseline
only), `local`, `deleted` (local deletion preserved), `merged`, or
`conflict`. Link actions are `link-create`, `link-replace`, `link-adopt`,
and `link-prune`. `dotr` skips clean files in the listing. Check the exit
status: an I/O error can interrupt the plan.

`sync --status`, `sync --diff`, and `sync --show PATH` are read-only.
`--show` writes only the raw bytes of the selected installed file to stdout
and leaves the deployment baseline unchanged. Plain `sync` applies safe
changes like `install` and prints diffs. In the output, “home” is the installed
side and “checkout” is the source. Missing source files conflict.
Use `--adopt PATH` or `--restore PATH` to overwrite one side and advance the
baseline.
`--overlay-dir DIR` prefers a host checkout over the shared checkout, including
as the target of adoption.

Keep the same private state and trusted manifest across generations.
`reconcile` adopts matching links, updates and prunes links matching their
manifest records exactly, and rejects other collisions before applying changes.
`--legacy-src-dir DIR` permits replacing exact links to a former source
at desired paths. `--link-root DIR` sets the absolute target prefix for
generation-owned file and directory links instead of the unresolved source
path. Source symlinks retain their targets.

## Logging

`dotr` uses `tracing` to log to standard error at the `info` level by default.
Set `DOTR_LOG` to a
[`tracing-subscriber` filter](https://docs.rs/tracing-subscriber/latest/tracing_subscriber/filter/struct.EnvFilter.html)
to control filtering, for example:

```sh
DOTR_LOG=dotr=debug dotr --dst-dir "$HOME" install
```

When `DOTR_LOG` is unset, `-v` selects `debug` and `-vv` selects `trace`.
An empty `DOTR_LOG` uses that fallback; an invalid filter is a startup error.

## License

MPL-2.0

## AI usage disclosure

[I use LLMs when working on my
projects.](https://dpc.pw/posts/he-went-to-the-slop-side/)
