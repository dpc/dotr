# Reliability and security model

`dotr` is a convenience tool for dotfiles in directory trees controlled by one
trusted user. It is not a security boundary.

## Path assumptions

- Source and destination bases must not overlap. Equal or nested bases can
  replace or delete source data, especially with `--force`.
- Source and destination trees must remain quiescent for the duration of an
  operation. Filesystem checks and mutations are separate system calls, so
  concurrent changes can alter outcomes.
- Intermediate destination symlinks are followed. They can redirect link and
  unlink operations outside the destination base.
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

A missing `.dotr` file (including a dangling symlink) silently selects default
traversal. A configuration file that cannot be read or parsed is logged as a warning and also
falls back to default traversal. A root-level `.dotr` file is skipped and does
not change traversal. Treat source configuration as trusted input.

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
