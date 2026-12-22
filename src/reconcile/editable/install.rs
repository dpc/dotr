//! Standalone writable copies, indexed by destination rather than checkout.

use std::{
    collections::BTreeSet,
    env, fs,
    os::unix::{ffi::OsStrExt, fs::symlink},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use tracing::{info, warn};
use walkdir::WalkDir;

use super::{Action, Batch, Report, absolute, check_directories, disjoint, lookup, read_regular};
use crate::{Dotr, Operation, reconcile::scan};

fn default_state(dst: &Path) -> Result<PathBuf> {
    // Stable FNV-1a directory key. Batch separately checks the exact destination bytes.
    let hash = dst
        .as_os_str()
        .as_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        });
    let home = PathBuf::from(env::var_os("HOME").context("set HOME or specify --state-dir")?);
    ensure!(home.is_absolute(), "expected absolute HOME");
    Ok(home.join(".state/dotr").join(format!("{hash:016x}")))
}

/// Sides to compare against saved baselines.
#[derive(Clone, Copy)]
pub enum Inspection<'a> {
    /// Only installed files; no checkout required.
    Installed,
    /// Only files from this checkout.
    Source(&'a Path),
    /// Both installed files and this checkout.
    Status(&'a Path),
}

/// Contents for the sides requested by an inspection.
pub struct Comparison {
    /// Destination-relative path.
    pub path: PathBuf,
    /// Baseline bytes, absent on first installation.
    pub base: Option<Vec<u8>>,
    /// Source bytes if requested and present.
    pub source: Option<Vec<u8>>,
    /// Installed regular file bytes if requested and present.
    pub home: Option<Vec<u8>>,
    /// A non-regular destination blocks installation during status inspection.
    pub collision: bool,
}

impl Dotr {
    /// Override the private state root for install, uninstall and inspection.
    pub fn set_state_dir(mut self, state: Option<PathBuf>) -> Self {
        self.state_dir = state;
        self
    }

    fn installation(&self, dst: &Path) -> Result<Batch> {
        let dst = absolute(dst)?;
        check_directories(&dst)?;
        ensure!(dst.is_dir(), "expected destination directory {dst:?}");
        let state = match &self.state_dir {
            Some(path) => path.clone(),
            None => default_state(&dst)?,
        };
        let batch = Batch::open(&dst, &state)?;
        ensure!(!dst.starts_with(&batch.state), "state contains destination");
        Ok(batch)
    }

    /// Select a file for standalone adoption or restoration via sync.
    ///
    /// # Errors
    ///
    /// Rejects invalid destination trees and state.
    pub fn selection(&self, dst: &Path, path: PathBuf) -> Result<super::Editable> {
        Ok(super::Editable {
            paths: vec![path],
            state_dir: self.installation(dst)?.state,
        })
    }

    /// Install writable copies, refreshing only unchanged files unless forced.
    /// Preserve source symlinks and explicit directory links.
    ///
    /// # Errors
    ///
    /// Invalid trees and unsafe paths fail preflight. Conflicting files cause
    /// an error after independent updates. I/O errors can leave partial updates.
    pub fn install(&self, src: &Path, dst: &Path) -> Result<()> {
        self.apply_tree(src, dst, Operation::Install)
    }

    /// Remove matching copies, references and links for entries still in the source.
    /// Force also removes unrelated files at those paths.
    ///
    /// # Errors
    ///
    /// Invalid trees and unsafe paths fail preflight. I/O errors can leave partial changes.
    pub fn uninstall(&self, src: &Path, dst: &Path) -> Result<()> {
        self.apply_tree(src, dst, Operation::Uninstall)
    }

    fn apply_tree(&self, src: &Path, dst: &Path, op: Operation) -> Result<()> {
        let batch = self.installation(dst)?;
        let src = absolute(src)?;
        check_directories(&src)?;
        ensure!(src.is_dir(), "expected source directory {src:?}");
        ensure!(!batch.dst.starts_with(&src), "source contains destination");
        disjoint(&src, &batch.state)?;
        info!(?src, dst=?batch.dst, "Inspecting installation");
        let (entries, files) = scan(&src, &src)?;
        let mut reports = Vec::new();
        let mut removals = Vec::new();
        let mut links = Vec::new();
        let mut conflicts = false;
        for (rel, target) in entries {
            tracing::trace!(?rel, "Walking path");
            let home = batch.dst.join(&rel);
            disjoint(&batch.state, &home)?;
            disjoint(&src, &home)?;
            check_directories(home.parent().context("expected home path")?)?;
            let meta = lookup(&home)?;
            ensure!(
                !meta.as_ref().is_some_and(fs::Metadata::is_dir),
                "refusing to replace directory {home:?}"
            );
            let is_link = meta.as_ref().is_some_and(fs::Metadata::is_symlink);
            let matches = is_link && home.read_link()?.as_os_str() == target.as_os_str();
            let base = batch.base(&rel);
            check_directories(base.parent().context("expected reference path")?)?;
            let reference = read_regular(&base)?;
            if !files.contains(&rel) {
                ensure!(reference.is_none(), "tracked copy at link path {home:?}");
                if meta.is_some() && !matches && !self.force {
                    warn!(?home, "Keeping conflicting destination");
                    conflicts = true;
                    continue;
                }
                if matches && matches!(op, Operation::Install) {
                    continue;
                }
                if meta.is_some() {
                    removals.push(home.clone());
                }
                if matches!(op, Operation::Install) {
                    links.push((home, target));
                }
                continue;
            }
            let local = if is_link || self.force {
                None
            } else {
                read_regular(&home)?
            };
            match op {
                Operation::Uninstall => {
                    if meta.is_some()
                        && !(self.force || matches || (local.is_some() && local == reference))
                    {
                        warn!(?home, "Keeping modified or untracked file");
                        continue;
                    }
                    if meta.is_some() {
                        removals.push(home);
                    }
                    if reference.is_some() {
                        removals.push(base);
                    }
                }
                Operation::Install => {
                    let source = fs::read(&target)?;
                    let action = if self.force {
                        Action::Restore
                    } else if is_link && (!matches || reference.is_some()) {
                        Action::Conflict
                    } else {
                        Action::classify(reference.as_deref(), Some(&source), local.as_deref())
                    };
                    if action == Action::Conflict {
                        warn!(?home, "Keeping conflicting file");
                        conflicts = true;
                    } else if action != Action::Clean {
                        info!(?home, ?action, dry_run = self.dry_run);
                    }
                    tracing::debug!(?home, ?action, "Classified file");
                    reports.push(Report {
                        path: rel,
                        action,
                        base: reference,
                        source: Some(source),
                        home: local,
                        source_path: target,
                    });
                }
            }
        }
        self.apply_links(removals, links)?;
        if !self.dry_run {
            batch.apply(&reports)?;
        }
        ensure!(!conflicts, "unresolved destination conflicts");
        Ok(())
    }

    fn apply_links(&self, removals: Vec<PathBuf>, links: Vec<(PathBuf, PathBuf)>) -> Result<()> {
        for path in removals {
            info!(?path, dry_run = self.dry_run, "Removing");
            if !self.dry_run {
                fs::remove_file(path)?;
            }
        }
        for (path, target) in links {
            info!(?path, dry_run = self.dry_run, "Creating link");
            if !self.dry_run {
                fs::create_dir_all(path.parent().context("expected link path")?)?;
                symlink(target, path)?;
            }
        }
        Ok(())
    }

    /// Compare installed files to saved baselines, optionally including the source tree.
    /// The callback receives sensitive contents. Without a source only tracked files
    /// are inspected.
    ///
    /// # Errors
    ///
    /// Rejects force, invalid trees, symlinks and read or callback failures.
    pub fn inspect(
        &self,
        inspection: Inspection<'_>,
        dst: &Path,
        mut report: impl FnMut(&Comparison) -> Result<()>,
    ) -> Result<()> {
        ensure!(!self.force, "inspection does not support --force");
        let batch = self.installation(dst)?;
        let mut paths = BTreeSet::new();
        if lookup(&batch.references)?.is_some() {
            for entry in WalkDir::new(&batch.references).min_depth(1) {
                let entry = entry?;
                if !entry.file_type().is_dir() {
                    paths.insert(entry.path().strip_prefix(&batch.references)?.to_owned());
                }
            }
        }
        let src = match inspection {
            Inspection::Installed => None,
            Inspection::Source(root) | Inspection::Status(root) => Some(absolute(root)?),
        };
        let mut files = BTreeSet::new();
        if let Some(root) = &src {
            check_directories(root)?;
            ensure!(
                root.is_dir() && !batch.dst.starts_with(root),
                "expected separate source tree"
            );
            disjoint(root, &batch.state)?;
            (_, files) = scan(root, root)?;
            paths.extend(files.iter().cloned());
        }
        for path in paths {
            let base = batch.base(&path);
            check_directories(base.parent().context("expected reference path")?)?;
            let base = read_regular(&base)?;
            let source_path = src
                .as_ref()
                .filter(|_| files.contains(&path))
                .map(|root| root.join(&path));
            let source = source_path
                .as_deref()
                .map(read_regular)
                .transpose()?
                .flatten();
            let mut collision = false;
            let home = if matches!(inspection, Inspection::Source(_)) {
                None
            } else {
                let home = batch.dst.join(&path);
                disjoint(&batch.state, &home)?;
                check_directories(home.parent().context("expected home path")?)?;
                if matches!(inspection, Inspection::Status(_))
                    && let Some(meta) = lookup(&home)?
                    && !meta.is_file()
                {
                    // An exact legacy link is eligible for first installation.
                    collision = !(meta.is_symlink()
                        && base.is_none()
                        && source.is_some()
                        && Some(home.read_link()?.as_os_str())
                            == source_path.as_deref().map(Path::as_os_str));
                    None
                } else {
                    read_regular(&home)?
                }
            };
            report(&Comparison {
                path,
                base,
                source,
                home,
                collision,
            })?;
        }
        Ok(())
    }
}
