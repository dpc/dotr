//! Shared preflight and atomic file replacement for activation and checkout sync.

#![allow(clippy::unnecessary_debug_formatting)]

mod install;
mod report;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, DirBuilder, File, Permissions},
    io::{self, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, PermissionsExt},
    },
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use tempfile::NamedTempFile;
use tracing::info;

use super::{Links, absolute, check_directories, link_directory, lookup};
use crate::Dotr;
pub use install::{Comparison, Inspection};
pub use report::{Action, Report};

/// A selection of regular files and its private state directory.
pub struct Editable {
    /// Exact, normalized relative paths (no subtrees).
    pub paths: Vec<PathBuf>,
    /// Dedicated directory containing the destination identity and baselines.
    pub state_dir: PathBuf,
}

/// Operation to perform on editable dotfiles.
pub enum SyncMode {
    /// Apply safe updates, preserving edits.
    Sync,
    /// Inspect without writing.
    Status,
    /// Inspect with a content preview.
    Diff,
    /// Read one existing local file without writing.
    Show(PathBuf),
    /// Overwrite one existing source with the local file.
    Adopt(PathBuf),
    /// Overwrite one local file from the effective source.
    Restore(PathBuf),
}

/// Validated, non-overlapping paths shared by every file in a run.
pub(super) struct Batch {
    /// Absolute destination directory.
    dst: PathBuf,
    /// Private state root.
    state: PathBuf,
    /// Reference tree, including compatibility with pre-existing state.
    references: PathBuf,
    /// Selected paths, in deterministic order.
    paths: BTreeSet<PathBuf>,
    /// Successful generation merges, keyed by relative destination.
    merged: BTreeMap<PathBuf, String>,
}

fn disjoint(a: &Path, b: &Path) -> Result<()> {
    ensure!(
        !a.starts_with(b) && !b.starts_with(a),
        "overlapping paths: {a:?} and {b:?}"
    );
    Ok(())
}

fn read_regular(path: &Path) -> Result<Option<Vec<u8>>> {
    let Some(meta) = lookup(path)? else {
        return Ok(None);
    };
    ensure!(meta.is_file(), "expected a regular file at {path:?}");
    Ok(Some(
        fs::read(path).with_context(|| format!("reading {path:?}"))?,
    ))
}

// Preserve the old file until the new copy, including permissions, is ready.
fn replace(from: &Path, to: &Path, mode: u32) -> Result<()> {
    replace_with(to, mode, |output| copy_data(&mut File::open(from)?, output))
}

fn replace_with(
    to: &Path,
    mode: u32,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<()> {
    let parent = to.parent().context("expected file path")?;
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    write(temp.as_file_mut())?;
    temp.as_file()
        .set_permissions(Permissions::from_mode(mode))?;
    temp.persist(to)?;
    Ok(())
}

fn copy_data(input: &mut File, output: &mut File) -> io::Result<()> {
    #[cfg(all(
        target_os = "linux",
        not(any(target_arch = "sparc", target_arch = "sparc64"))
    ))]
    if rustix::fs::ioctl_ficlone(&*output, &*input).is_ok() {
        return Ok(());
    }
    io::copy(input, output)?;
    Ok(())
}

// Inspect from the root down even when an explicit selection bypasses scan().
fn source(root: &Path, rel: &Path) -> Result<PathBuf> {
    let mut dir = root.to_owned();
    for part in rel.parent().context("expected file path")? {
        dir.push(part);
        if let Some(meta) = lookup(&dir)? {
            ensure!(
                meta.is_dir() && !link_directory(&dir)?,
                "expected a traversable source directory at {dir:?}"
            );
        } else {
            break;
        }
    }
    Ok(root.join(rel))
}

impl Batch {
    fn new(dst: &Path, editable: &Editable) -> Result<Self> {
        let mut batch = Self::open(dst, &editable.state_dir)?;
        batch.select(&editable.paths)?;
        Ok(batch)
    }

    fn open(dst: &Path, state: &Path) -> Result<Self> {
        let state = absolute(state)?;
        check_directories(&state)?;
        if let Some(meta) = lookup(&state)? {
            #[allow(clippy::verbose_bit_mask)]
            let private = meta.permissions().mode() & 0o077 == 0;
            ensure!(
                private,
                "expected private state directory (0700) at {state:?}"
            );
            if let Some(identity) = read_regular(&state.join("destination"))? {
                ensure!(
                    identity == dst.as_os_str().as_bytes(),
                    "wrong editable destination"
                );
            } else {
                ensure!(
                    state.read_dir()?.next().is_none(),
                    "unrecognized editable state at {state:?}"
                );
            }
        }
        let mut references = state.join("current");
        let legacy = state.join("base");
        if lookup(&legacy)?.is_some() {
            ensure!(lookup(&references)?.is_none(), "ambiguous reference trees");
            references = legacy;
        }
        check_directories(&references)?;
        Ok(Self {
            dst: dst.to_owned(),
            state,
            references,
            paths: BTreeSet::new(),
            merged: BTreeMap::new(),
        })
    }

    fn select(&mut self, selected: &[PathBuf]) -> Result<()> {
        let mut paths = BTreeSet::new();
        for rel in selected {
            ensure!(
                rel.as_os_str().as_bytes().split(|&b| b == b'/').all(|p| {
                    !matches!(p, b"" | b"." | b".." | b".git" | b".dotr") && !p.contains(&0)
                }),
                "invalid editable path: {rel:?}"
            );
            ensure!(paths.insert(rel.clone()), "duplicate editable path {rel:?}");
            disjoint(&self.state, &self.dst.join(rel))?;
        }

        for rel in &paths {
            ensure!(
                !rel.ancestors().skip(1).any(|p| paths.contains(p)),
                "nested editable path: {rel:?}"
            );
        }
        self.paths = paths;
        Ok(())
    }

    fn base(&self, rel: &Path) -> PathBuf {
        self.references.join(rel)
    }

    fn inspect(
        &self,
        rel: &Path,
        src: &Path,
        overlay: Option<&Path>,
        migration: Option<&Migration<'_>>,
    ) -> Result<Report> {
        let home = self.dst.join(rel);
        let base = self.base(rel);
        check_directories(home.parent().context("expected home path")?)?;
        check_directories(base.parent().context("expected baseline path")?)?;
        let base = read_regular(&base)?;
        let source_path = if let Some(host) = overlay
            && let candidate = source(host, rel)?
            && lookup(&candidate)?.is_some()
        {
            candidate
        } else {
            source(src, rel)?
        };
        let source = read_regular(&source_path)?;
        let local = if let Some(links) = migration
            && lookup(&home)?.is_some_and(|m| m.is_symlink())
        {
            let target = home.read_link()?;
            let matches = |p: &PathBuf| p.as_os_str() == target.as_os_str();
            ensure!(
                base.is_none()
                    && source.is_some()
                    && (links.old.get(rel).is_some_and(matches)
                        || links.new.get(rel).is_some_and(matches)
                        || links.legacy.is_some_and(|root| matches(&root.join(rel)))),
                "unexpected editable symlink at {home:?} pointing to {target:?}"
            );
            None
        } else {
            read_regular(&home)?
        };
        Ok(Report {
            path: rel.to_owned(),
            action: Action::classify(base.as_deref(), source.as_deref(), local.as_deref()),
            base,
            source,
            home: local,
            source_path,
        })
    }

    fn prepare_state(&self) -> Result<()> {
        DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&self.state)?;
        let identity = self.state.join("destination");
        if lookup(&identity)?.is_none() {
            // An interrupted initialization must leave an empty directory
            // that a later invocation can still recognize as fresh.
            let parent = self.state.parent().context("expected state directory")?;
            let mut temp = NamedTempFile::new_in(parent)?;
            temp.write_all(self.dst.as_os_str().as_bytes())?;
            temp.persist_noclobber(identity)?;
        }
        Ok(())
    }

    pub(super) fn report(
        &self,
        entries: &[Report],
        policy: &mut super::GenerationUpdate<'_>,
    ) -> Result<Vec<PathBuf>> {
        let mut conflicts = Vec::new();
        for entry in entries {
            let action = match entry.action {
                Action::Clean => continue,
                Action::Install => "install",
                Action::Update => "update",
                Action::Record => "record",
                Action::Local if entry.home.is_none() => "deleted",
                Action::Local => "local",
                Action::Conflict if self.merged.contains_key(&entry.path) => "merged",
                Action::Conflict => {
                    conflicts.push(entry.path.clone());
                    "conflict"
                }
                Action::Adopt | Action::Restore | Action::SourceMissing => {
                    unreachable!("not generation actions")
                }
            };
            (policy.report)(action, &entry.path)?;
        }
        Ok(conflicts)
    }

    pub(super) fn apply(&self, reports: &[Report]) -> Result<()> {
        if self.merged.is_empty()
            && !reports.iter().any(|entry| {
                matches!(
                    entry.action,
                    Action::Install
                        | Action::Update
                        | Action::Restore
                        | Action::Record
                        | Action::Adopt
                )
            })
        {
            return Ok(());
        }
        self.prepare_state()?;
        for entry in reports {
            let home = self.dst.join(&entry.path);
            let src = &entry.source_path;
            let mode = || -> io::Result<u32> {
                Ok(0o600 | (src.metadata()?.permissions().mode() & 0o100))
            };
            let baseline = match entry.action {
                Action::Conflict => {
                    let Some(text) = self.merged.get(&entry.path) else {
                        continue;
                    };
                    replace_with(&home, mode()?, |file| file.write_all(text.as_bytes()))
                        .with_context(|| format!("merging {home:?}"))?;
                    src
                }
                Action::Install | Action::Update | Action::Restore => {
                    replace(src, &home, mode()?).with_context(|| format!("installing {home:?}"))?;
                    &home
                }
                Action::Adopt => {
                    replace(&home, src, src.metadata()?.permissions().mode() & 0o777)
                        .with_context(|| format!("adopting into {src:?}"))?;
                    &home
                }
                Action::Record => src,
                _ => continue,
            };
            // Advance last. A merged copy still differs from its new baseline.
            replace(baseline, &self.base(&entry.path), 0o600)
                .with_context(|| format!("saving baseline for {home:?}"))?;
        }
        Ok(())
    }
}

pub(super) struct Migration<'a> {
    /// Previously recorded links.
    pub old: &'a Links,
    /// Desired generation links before splitting off editable files.
    pub new: &'a Links,
    /// Optional exact legacy link prefix.
    pub legacy: Option<&'a Path>,
}

fn merge(entry: &Report) -> Option<String> {
    let base = crate::as_text(entry.base.as_deref()?)?;
    let home = crate::as_text(entry.home.as_deref()?)?;
    let source = crate::as_text(entry.source.as_deref()?)?;
    let merged = diffy::merge(base, home, source).ok()?;
    // If interrupted before recording the source, retry must not
    // apply an ambiguous hunk twice. A conflict on retry is safe.
    if let Ok(retry) = diffy::merge(base, &merged, source)
        && retry != merged
    {
        return None;
    }
    Some(merged)
}

pub(super) fn plan(
    editable: &Editable,
    src: &Path,
    dst: &Path,
    manifest: &Path,
    links: &Migration<'_>,
    update: Option<&super::GenerationUpdate<'_>>,
) -> Result<(Batch, Vec<Report>)> {
    let mut batch = Batch::new(dst, editable)?;
    disjoint(&batch.state, manifest)?;
    for rel in links.old.keys().chain(links.new.keys()) {
        disjoint(&batch.state, &dst.join(rel))?;
    }
    let mut reports = Vec::new();
    for rel in &batch.paths {
        disjoint(manifest, &dst.join(rel))?;
        let entry = batch.inspect(rel, src, None, Some(links))?;
        if let Some(update) = update {
            ensure!(entry.source.is_some(), "missing editable source: {rel:?}");
            if update.merge
                && entry.action == Action::Conflict
                && let Some(text) = merge(&entry)
            {
                batch.merged.insert(rel.clone(), text);
            }

            reports.push(entry);
        } else if entry.base.is_none() && matches!(entry.action, Action::Install | Action::Record) {
            info!(?rel, action=?entry.action, "Seeding editable file");
            reports.push(entry);
        } else if entry.action == Action::Conflict && entry.base.is_none() {
            info!(?rel, "Keeping existing file; resolve with sync");
        }
    }
    Ok((batch, reports))
}

impl Dotr {
    /// Synchronize selected checkout files with a trusted, quiescent destination.
    /// All participating trees must use byte-sensitive filename lookup.
    ///
    /// A host overlay takes precedence over the shared checkout. The callback
    /// receives each selected file before any changes, including sensitive bytes.
    /// Keep all inputs unchanged until this call returns. Adopt and restore
    /// deliberately overwrite one side, even on conflict.
    ///
    /// # Errors
    ///
    /// Rejects force, invalid inputs, symlinks and unsafe overlaps. Sync applies
    /// independent safe updates before reporting unresolved conflicts. I/O errors
    /// may leave partial updates. Retry against the same checkout.
    pub fn sync(
        &self,
        src: &Path,
        dst: &Path,
        editable: &Editable,
        overlay: Option<&Path>,
        mode: &SyncMode,
        mut report: impl FnMut(&Report) -> Result<()>,
    ) -> Result<()> {
        ensure!(!self.force, "sync does not support --force");
        let dst = absolute(dst)?;
        check_directories(&dst)?;
        ensure!(
            dst.metadata()?.is_dir(),
            "expected destination directory {dst:?}"
        );
        let batch = Batch::new(&dst, editable)?;
        let src = absolute(src)?;
        let overlay = overlay.map(absolute).transpose()?;
        if let Some(host) = &overlay {
            disjoint(host, &src)?;
        }
        for root in std::iter::once(&src).chain(&overlay) {
            check_directories(root)?;
            ensure!(
                root.metadata()?.is_dir(),
                "expected source directory {root:?}"
            );
            disjoint(root, &batch.state)?;
            for rel in &batch.paths {
                disjoint(root, &dst.join(rel))?;
            }
        }
        let mut reports = Vec::new();
        let mut conflicts = false;
        let selected = match mode {
            SyncMode::Adopt(path) | SyncMode::Restore(path) | SyncMode::Show(path) => {
                let Some(rel) = batch.paths.get(path) else {
                    anyhow::bail!("not editable: {path:?}")
                };
                ensure!(
                    rel.as_os_str() == path.as_os_str(),
                    "invalid selection {path:?}"
                );
                vec![rel]
            }
            _ => batch.paths.iter().collect(),
        };
        for rel in selected {
            let mut entry = batch.inspect(rel, &src, overlay.as_deref(), None)?;
            match mode {
                SyncMode::Adopt(_) => {
                    ensure!(
                        entry.source.is_some() && entry.home.is_some(),
                        "adopt requires both files: {rel:?}"
                    );
                    entry.action = Action::Adopt;
                }
                SyncMode::Restore(_) => {
                    ensure!(entry.source.is_some(), "restore requires a source: {rel:?}");
                    entry.action = Action::Restore;
                }
                SyncMode::Show(_) => {
                    ensure!(entry.home.is_some(), "missing installed file: {rel:?}");
                }
                _ => conflicts |= matches!(entry.action, Action::Conflict | Action::SourceMissing),
            }
            report(&entry)?;
            reports.push(entry);
        }
        if matches!(mode, SyncMode::Status | SyncMode::Diff | SyncMode::Show(_)) {
            return Ok(());
        }
        if !self.dry_run {
            batch.apply(&reports)?;
        }
        ensure!(
            !conflicts,
            "unresolved editable files; inspect with sync --diff"
        );
        Ok(())
    }
}
