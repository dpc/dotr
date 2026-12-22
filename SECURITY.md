# Reliability and security model

`dotr` is a convenience tool for dotfiles in directory trees controlled by one
trusted user. It is not a security boundary. The trusted-path, quiescence,
and privilege requirements apply to all operations.

## Path assumptions

- Source and destination bases must not overlap (see exception for `sync` below). Equal or nested bases can
  replace or delete source data, especially with `--force`.
- Source and destination trees must remain quiescent for the duration of an
  operation. Filesystem checks and mutations are separate system calls, so
  concurrent changes can alter outcomes.
- `link` and `unlink` follow intermediate destination symlinks. Those symlinks
  can redirect operations outside the destination base.
- Do not use paths writable by untrusted users and do not run `dotr` with
  elevated privileges.

## Destructive operations

`--force` may replace or remove a same-name non-directory destination without
proving that `dotr` created it. A normal unlink removes only a matching symlink,
but force unlink also removes unrelated files and symlinks. Real directories
receive limited protection, but that protection does not confine operations
when an intermediate path component is a symlink.

"Matching" means different things for different source types. For a source
*file*, the destination symlink must point at the absolute source path. For a
source *symlink*, the comparison uses Rust path equality, with no
check that `dotr` placed the destination link there. An independently created
destination symlink whose target happens to equal the source link's target is
therefore removed by a plain unlink.

Operations are incremental and non-transactional. An error can leave a
partially updated destination, and `dotr` provides no rollback. Keep
recoverable backups and review both base paths before running destructive
operations.

Walk errors below the source root are logged and skipped. Destination lookup
failures may be treated as missing entries, so a successful operation does not
prove that every requested path was inspected or changed.

## Configuration

A missing nested `.dotr` file selects default traversal. For `link` and
`unlink`, a dangling `.dotr` symlink also selects default traversal without a
warning. If a nested `.dotr` file is unreadable or malformed, those commands
warn and use default traversal. `reconcile` fails on a nested `.dotr` file
that is dangling, unreadable, or malformed.
A root-level `.dotr` file is skipped and does not change traversal.
Treat source configuration as trusted input.

Changing a directory's `traverse` setting between runs does not undo the earlier
operation, and both directions are hazardous:

- Adding `traverse = "link"` after a normal link leaves the per-file links that
  the normal link created behind. `unlink` then sees a real directory where it
  expects a directory symlink, warns once, exits successfully, and leaves the
  subtree in place. Remove the `.dotr` file and unlink again to clean up.
- Removing `traverse = "link"` leaves the directory symlink in place while
  traversal falls back to per-file handling. Walk paths below it resolve through
  that surviving symlink, so `unlink --force` removes the *source* files. A
  non-force unlink preserves regular files but can remove source symlinks:
  through the directory link, each source symlink matches its own target.

## Logging

Default `info` logs include source and destination base paths. `debug` and
`trace` logs include individual filesystem paths. Treat captured standard error
as potentially sensitive.

## Reconcile

Unlike `link` and `unlink`, `reconcile` requires real directories throughout
the destination and manifest ancestry. It rejects `..` components in the
source, link root, destination, and manifest paths. Keep the source (including
its aliases) and link root disjoint from the destination and manifest.
`reconcile` does not resolve symlinks in the link root, so check that aliases
won't redirect links into the destination or manifest. Use filesystems with
byte-sensitive path lookup for both the destination and manifest. Case folding
or name normalization can make different paths refer to the same entry and
defeat collision checks during preflight.

`reconcile` requires UTF-8 manifest data and fails on traversal errors and on
unreadable or malformed nested configurations. Resolve directory/link conflicts
by hand before changing traversal modes. `reconcile` logs planned changes,
including paths and targets, at the `info` level.

Trust the manifest as authority for link removal. `reconcile` can adopt a
symlink you created outside `dotr` if its target matches byte for byte, then
remove it in a later run. Keep the same manifest across generations. If
different manifests share a destination, give each a disjoint set of managed
paths. Otherwise two manifests can adopt the same exact link, and either
can later prune it.

Keep the trees quiescent during preflight and application. `reconcile`
atomically replaces the manifest as its last step, but an I/O failure can leave
the destination partially updated. After any partial apply, retry the same
generation before switching. Switching first can leave newly created links
untracked. A retry usually recovers from an I/O error.

If you manually cleared a traversal-mode conflict
and the operation failed before replacing the manifest, clean up the partial
changes before retrying that generation:

1. Back up the destination and manifest.
2. Inspect the affected paths. Remove any links the failed run created there
   and any empty parent directories it created there. If the old directory
   link was `a` and the new layout has a link at `a/b`, remove the new
   `a/b` and then the empty directory `a` if the failed run created them.
   If the old link was `a/b` and the failed run created a directory link at
   `a`, remove only the link `a`; never descend through it.
3. Retry the same generation.

## Editable files

Use byte-sensitive filename lookup throughout the generation, checkout,
overlay, destination and state trees. Case folding or Unicode normalization
can make two selected paths alias one file and defeat overlap checks.
State initialization stages the destination identity in the parent of
`--state-dir`; use a writable parent on the same filesystem.

Keep using the same state directory when adding or removing paths: each
baseline belongs to one path at that destination. Pass matching selections
to `reconcile` and `sync` so they agree on which files are editable.

Use trusted paths and keep checkout, overlay, home, and state quiescent
during `sync`, as you would for `reconcile`. You can put the checkout and
overlay inside the destination. `sync` requires real directories throughout
the paths and rejects overlaps with selected destination files or state.
Keep the checkout and overlay separate, and avoid aliases such as bind
mounts. Choose small files: `sync` may hold their contents and diffs in memory.

Use one dedicated private `--state-dir` (0700, outside the manifest and
source trees) per destination. Keep it private: it contains
full file contents and authorizes automatic updates. If you lose it,
`sync` can mistake a local deletion for a first installation. `sync` prints
potentially sensitive diffs to stdout, including with `--dry-run` or when
you redirect the output. Use `--status` to see paths and actions alone.
Before adopting private changes, check which checkout file will receive them.

`dotr` replaces each file atomically, but it does not group changes into
a transaction. After an interruption, inspect both sides and retry the same
operation. Back up your files before `--adopt` or `--restore`; both overwrite
one side even when both sides changed. Neither `sync` nor `reconcile` accepts
`--force`.
