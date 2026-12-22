# Reliability and security model

`--force install` overwrites local edits. `--force uninstall` removes edited
installed files and their baselines.

Do not run dotr with elevated privileges or use paths writable by untrusted users.

`dotr` is a convenience tool for dotfiles in directory trees controlled by one
trusted user. It is not a security boundary. The trusted-path, quiescence,
and privilege requirements apply to all operations.

## Installation

Use real directories and byte-sensitive path lookup. Avoid bind mounts,
hard links between copies, and paths containing `..`. Keep the
state, checkout, and installed files disjoint. A checkout and the state
directory can be inside the destination, but never beneath a managed path.
Use one dedicated private state directory (0700) per destination. Trust its
contents: a saved baseline authorizes replacement or removal of a matching
file. This includes independently created files that match the source when
first installed. Losing state can turn a local deletion into a new install.

Use small files: `dotr` may hold file contents and diffs in memory. Logs
contain paths and link targets. `diff` and `sync` can disclose file contents on
stdout, even with `--dry-run`.

`install` replaces exact links into the source during migration. `uninstall`
may remove independently created matching symlinks. Check source symlink
targets and explicit directory links: an application editing through one can
modify files outside the destination. Use `--force` only if you are prepared to
replace or delete unrelated non-directory entries. `adopt` and `restore`
overwrite one side even on conflicts. Review diffs and back up first.

Keep all trees quiescent through scanning, reporting and application. Trust
nested `.dotr` files and any symlinks to them. Invalid nested configurations
and traversal errors fail the scan. `dotr` replaces installed regular files and
baselines one at a time. After an interruption, inspect both sides and retry
the same operation. There is no rollback.

## Reconcile

`reconcile` requires real directories throughout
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

If you cleared a traversal-mode conflict by hand and the operation failed
before replacing the manifest, clean up the partial changes before retrying
that generation:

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

Use one dedicated private `--state-dir` (`0700`) per destination, outside
the manifest and source trees. The state directory contains full file contents
and authorizes automatic updates. If you lose it,
`sync` can mistake a local deletion for a first installation. `sync` prints
potentially sensitive diffs to stdout, including with `--dry-run` or when
you redirect the output. Use `--status` to see paths and actions alone.
Before adopting private changes, check which checkout file will receive them.

`sync --show PATH` prints the raw bytes of the selected installed file to
stdout. Treat that output as sensitive if the file contains secrets.

`dotr` replaces each file atomically, but it does not group changes into
a transaction. After an interruption, inspect both sides and retry the same
operation. If interrupted between installing a merge and saving its baseline,
a retry may report a conflict (exit 3). Inspect the merged file and resolve
the conflict manually before switching generations.
Back up your files before `--adopt` or `--restore`; both overwrite
one side even when both sides changed. Neither `sync` nor `reconcile` accepts
`--force`.
