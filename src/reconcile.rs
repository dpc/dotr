//! Strict, manifest-backed reconciliation for quiescent destination trees.

// Keep path spelling and control characters unambiguous in collision reports.
#![allow(clippy::unnecessary_debug_formatting)]

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    os::unix::fs::symlink,
    path::{self, Component, Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use tracing::info;
use walkdir::WalkDir;

pub mod editable;
use editable::{Editable, Migration};

use crate::{DOTR_CONFIG_FILE, DirConfig, Dotr, Traverse};

type Links = BTreeMap<PathBuf, PathBuf>;

/// Generation refresh policy and preflight reporting.
pub struct GenerationUpdate<'a> {
    /// Files selected for update.
    pub editable: &'a Editable,
    /// Attempt three-way merges for divergent text files.
    pub merge: bool,
    /// Receive each non-clean planned action and relative path before writes.
    pub report: &'a mut dyn FnMut(&str, &Path) -> Result<()>,
}

enum EditableMode<'a> {
    Seed(&'a Editable),
    Update(GenerationUpdate<'a>),
}

/// Content conflicts left untouched during an editable generation update.
#[derive(Debug)]
pub struct EditableConflicts {
    /// Destination-relative paths whose contents need manual reconciliation.
    pub paths: Vec<PathBuf>,
}

impl std::fmt::Display for EditableConflicts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unresolved editable files: {:?}", self.paths)
    }
}

impl std::error::Error for EditableConflicts {}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    /// Absolute destination to which the records belong.
    destination: PathBuf,
    /// Relative paths and verbatim targets. A list preserves duplicate keys for validation.
    links: Vec<(PathBuf, PathBuf)>,
}

impl Manifest {
    fn read(file: &Path, dst: &Path) -> Result<Option<Links>> {
        check_directories(file.parent().context("expected a manifest path")?)?;
        let Some(meta) = lookup(file)? else {
            return Ok(None);
        };
        ensure!(meta.is_file(), "expected a regular manifest file");
        let state: Self = serde_json::from_slice(&fs::read(file)?)?;
        ensure!(
            state.destination.as_os_str() == dst.as_os_str(),
            "wrong manifest destination"
        );
        let mut links = Links::new();
        for (rel, target) in state.links {
            ensure!(
                rel.to_str().is_some_and(|s| s
                    .split('/')
                    .all(|part| !matches!(part, "" | "." | "..") && !part.contains('\0'))),
                "invalid manifest path: {rel:?}"
            );
            ensure!(
                target
                    .to_str()
                    .is_some_and(|s| !s.is_empty() && !s.contains('\0')),
                "invalid target for {rel:?}"
            );
            ensure!(
                links.insert(rel, target).is_none(),
                "duplicate manifest entry"
            );
        }
        for rel in links.keys() {
            ensure!(
                !rel.ancestors().skip(1).any(|p| links.contains_key(p)),
                "nested manifest entry: {rel:?}"
            );
        }
        Ok(Some(links))
    }
}

fn lookup(path: &Path) -> Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot inspect {path:?}")),
    }
}

// Always inspect parents from the top down: even lstat follows intermediate links.
fn check_directories(path: &Path) -> Result<()> {
    let mut parent = PathBuf::new();
    for part in path.components() {
        parent.push(part);
        if let Some(meta) = lookup(&parent)? {
            ensure!(meta.is_dir(), "expected a real directory at {parent:?}");
        } else {
            break;
        }
    }
    Ok(())
}

fn link_directory(dir: &Path) -> Result<bool> {
    let file = dir.join(DOTR_CONFIG_FILE);
    if lookup(&file)?.is_none() {
        return Ok(false);
    }
    ensure!(
        file.metadata()?.is_file(),
        "expected a regular configuration file"
    );
    let config: DirConfig = toml::from_str(&fs::read_to_string(file)?)?;
    Ok(config.traverse == Some(Traverse::Link))
}

fn scan(src: &Path, root: &Path) -> Result<(Links, BTreeSet<PathBuf>)> {
    let mut regular = BTreeSet::new();
    let mut links = Links::new();
    let mut iter = WalkDir::new(src).min_depth(1).into_iter();
    while let Some(entry) = iter.next() {
        let entry = entry?;
        if entry.file_name() == DOTR_CONFIG_FILE || entry.file_name() == ".git" {
            if entry.file_type().is_dir() {
                iter.skip_current_dir();
            }
            continue;
        }
        let path = entry.path();
        let rel = path.strip_prefix(src)?;
        let kind = entry.file_type();
        if kind.is_dir() {
            if !link_directory(path)
                .with_context(|| format!("reading configuration in {path:?}"))?
            {
                continue;
            }
            iter.skip_current_dir();
        }
        let target = if kind.is_symlink() {
            path.read_link()?
        } else {
            ensure!(
                kind.is_file() || kind.is_dir(),
                "unsupported source: {path:?}"
            );
            if kind.is_file() {
                regular.insert(rel.to_owned());
            }
            root.join(rel)
        };
        links.insert(rel.to_owned(), target);
    }
    Ok((links, regular))
}

impl Editable {
    /// Select regular generation files outside explicitly linked subtrees.
    /// A prefix need not be present in this generation.
    ///
    /// # Errors
    ///
    /// Invalid prefixes and incomplete scans fail the selection.
    pub fn generation(root: &Path, linked: &[PathBuf]) -> Result<Vec<PathBuf>> {
        for prefix in linked {
            ensure!(
                prefix.to_str().is_some_and(|s| s
                    .split('/')
                    .all(|part| !matches!(part, "" | "." | "..") && !part.contains('\0'))),
                "invalid link prefix {prefix:?}"
            );
        }
        let root = absolute(root)?.canonicalize()?;
        ensure!(root.is_dir(), "expected generation directory {root:?}");
        let (_, files) = scan(&root, &root)?;
        Ok(files
            .into_iter()
            .filter(|rel| !linked.iter().any(|prefix| rel.starts_with(prefix)))
            .collect())
    }
}

enum Change {
    Create(PathBuf),
    Replace(PathBuf),
    Prune,
    Adopt,
}

fn plan(
    dst: &Path,
    file: &Path,
    old: &Links,
    new: &Links,
    legacy: Option<&Path>,
) -> Result<BTreeMap<PathBuf, Change>> {
    let mut changes = BTreeMap::new();
    let paths: BTreeSet<_> = old.keys().chain(new.keys()).collect();
    for rel in paths {
        let path = dst.join(rel);
        ensure!(
            !file.starts_with(&path) && !path.starts_with(file),
            "manifest overlaps {path:?}"
        );
        check_directories(path.parent().context("expected a link path")?)?;
        let target = new.get(rel);
        let change = if let Some(meta) = lookup(&path)? {
            ensure!(meta.is_symlink(), "expected a symlink at {path:?}");
            let actual = path.read_link()?;
            // Path equality normalizes interior dots and repeated separators.
            let matches = |p: &PathBuf| p.as_os_str() == actual.as_os_str();
            if target.is_some_and(matches) {
                if !old.get(rel).is_some_and(matches) {
                    changes.insert(path, Change::Adopt);
                }
                continue;
            }
            ensure!(
                old.get(rel).is_some_and(matches)
                    || (target.is_some() && legacy.is_some_and(|base| matches(&base.join(rel)))),
                "unexpected symlink at {path:?} pointing to {actual:?}"
            );
            target.cloned().map_or(Change::Prune, Change::Replace)
        } else if let Some(target) = target {
            Change::Create(target.clone())
        } else {
            continue;
        };
        changes.insert(path, change);
    }
    Ok(changes)
}

impl Change {
    const fn action(&self) -> &'static str {
        match self {
            Self::Create(_) => "link-create",
            Self::Replace(_) => "link-replace",
            Self::Prune => "link-prune",
            Self::Adopt => "link-adopt",
        }
    }

    fn target(&self) -> Option<&Path> {
        match self {
            Self::Create(target) | Self::Replace(target) => Some(target),
            Self::Prune | Self::Adopt => None,
        }
    }

    fn apply(&self, path: &Path) -> Result<()> {
        if matches!(self, Self::Replace(_) | Self::Prune) {
            fs::remove_file(path)?;
        }
        if let Some(target) = self.target() {
            fs::create_dir_all(path.parent().context("missing parent")?)?;
            symlink(target, path)?;
        }
        Ok(())
    }
}

fn absolute(path: &Path) -> Result<PathBuf> {
    let path = path::absolute(path)?;
    ensure!(
        !path.components().any(|p| p == Component::ParentDir),
        "unexpected '..' in {path:?}"
    );
    Ok(path.components().collect())
}

fn apply_generation(
    file: PathBuf,
    replace_manifest: bool,
    bytes: &[u8],
    copies: Option<(editable::Batch, Vec<editable::Report>)>,
    changes: BTreeMap<PathBuf, Change>,
) -> Result<()> {
    let parent = file.parent().context("missing manifest parent")?;
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    if let Some((batch, reports)) = copies {
        batch.apply(&reports)?;
    }
    for (path, change) in changes {
        change
            .apply(&path)
            .with_context(|| format!("updating {path:?}"))?;
    }
    if replace_manifest {
        temp.persist(file)?;
    } else {
        temp.persist_noclobber(file)?;
    }
    Ok(())
}

impl Dotr {
    /// Reconciles the source tree with managed symlinks at an existing destination.
    ///
    /// File and directory links use `link_root` (default: unresolved absolute
    /// source). Source symlinks retain their target bytes. Exact matches are
    /// adopted. Exact links into `legacy_src_dir` at desired paths may be replaced.
    /// Keep the same trusted JSON manifest across generations. Use quiescent,
    /// disjoint trees and byte-sensitive destination and manifest paths.
    /// Different manifests must manage disjoint paths.
    ///
    /// # Errors
    ///
    /// Rejects force, invalid state, incomplete scans and destination conflicts
    /// before applying changes. I/O failures during application can leave partial
    /// changes; only the manifest replacement is atomic.
    pub fn reconcile(
        &self,
        src: &Path,
        dst: &Path,
        manifest: &Path,
        link_root: Option<&Path>,
        legacy_src_dir: Option<&Path>,
    ) -> Result<()> {
        self.reconcile_editable(src, dst, manifest, link_root, legacy_src_dir, None)
    }

    /// Like [`Self::reconcile`], but seed selected writable copies instead of
    /// links, preserving existing files and never refreshing tracked paths.
    /// All participating trees must use byte-sensitive filename lookup.
    ///
    /// # Errors
    ///
    /// Also rejects unsafe editable paths, state and migration conflicts.
    pub fn reconcile_editable(
        &self,
        src: &Path,
        dst: &Path,
        manifest: &Path,
        link_root: Option<&Path>,
        legacy_src_dir: Option<&Path>,
        editable: Option<&Editable>,
    ) -> Result<()> {
        self.reconcile_generation(
            src,
            dst,
            manifest,
            link_root,
            legacy_src_dir,
            editable.map(EditableMode::Seed),
        )
    }

    /// Like [`Self::reconcile_editable`], but also refresh selected writable
    /// copies that still match their baselines. Local edits and deletions are
    /// preserved. Matching source and installed contents advance the baseline.
    ///
    /// # Errors
    ///
    /// Reports [`EditableConflicts`] after applying independent safe updates
    /// and saving the manifest (or after a dry run). Structural errors, such
    /// as an explicitly selected file missing from the source, fail preflight.
    pub fn reconcile_update_editable(
        &self,
        src: &Path,
        dst: &Path,
        manifest: &Path,
        link_root: Option<&Path>,
        legacy_src_dir: Option<&Path>,
        editable: &Editable,
    ) -> Result<()> {
        self.reconcile_generation(
            src,
            dst,
            manifest,
            link_root,
            legacy_src_dir,
            Some(EditableMode::Update(GenerationUpdate {
                editable,
                merge: false,
                report: &mut |_, _| Ok(()),
            })),
        )
    }

    /// Refresh editable copies with optional text merges and a path-only plan.
    /// Merged copies retain the generation contents as their baseline.
    ///
    /// # Errors
    ///
    /// As for [`Self::reconcile_update_editable`]. Reporting errors abort before writes.
    pub fn reconcile_generation_update(
        &self,
        src: &Path,
        dst: &Path,
        manifest: &Path,
        link_root: Option<&Path>,
        legacy_src_dir: Option<&Path>,
        update: GenerationUpdate<'_>,
    ) -> Result<()> {
        self.reconcile_generation(
            src,
            dst,
            manifest,
            link_root,
            legacy_src_dir,
            Some(EditableMode::Update(update)),
        )
    }

    fn reconcile_generation(
        &self,
        src: &Path,
        dst: &Path,
        manifest: &Path,
        link_root: Option<&Path>,
        legacy_src_dir: Option<&Path>,
        editable: Option<EditableMode<'_>>,
    ) -> Result<()> {
        ensure!(!self.force, "reconcile does not support --force");
        let root = match link_root {
            Some(root) => root.to_owned(),
            None => path::absolute(src)?,
        };
        ensure!(
            root.is_absolute() && legacy_src_dir.is_none_or(Path::is_absolute),
            "link and legacy roots must be absolute"
        );
        let source_path = absolute(src)?;
        let src = source_path.canonicalize()?;
        ensure!(
            src.metadata()?.is_dir(),
            "expected source directory {src:?}"
        );
        let dst = absolute(dst)?;
        check_directories(&dst)?;
        ensure!(
            dst.metadata()?.is_dir(),
            "expected destination directory {dst:?}"
        );
        ensure!(
            manifest
                .as_os_str()
                .as_encoded_bytes()
                .rsplit(|b| *b == b'/')
                .next()
                .is_some_and(|name| !matches!(name, b"" | b"." | b"..")),
            "expected a manifest filename"
        );
        let file = absolute(manifest)?;
        let (selection, mut update) = match editable {
            Some(EditableMode::Seed(selection)) => (Some(selection), None),
            Some(EditableMode::Update(policy)) => (Some(policy.editable), Some(policy)),
            None => (None, None),
        };
        // An unresolved alias could itself be a stale link about to be pruned.
        for base in [&src, &source_path, &absolute(&root)?] {
            if let Some(selection) = selection {
                let state = absolute(&selection.state_dir)?;
                ensure!(
                    !state.starts_with(base) && !base.starts_with(&state),
                    "source or link root {base:?} overlaps editable state"
                );
            }
            ensure!(
                !base.starts_with(&dst)
                    && !dst.starts_with(base)
                    && !file.starts_with(base)
                    && !base.starts_with(&file),
                "source or link root {base:?} overlaps destination or manifest"
            );
        }
        let old =
            Manifest::read(&file, &dst).with_context(|| format!("reading manifest {file:?}"))?;
        let replace_manifest = old.is_some();
        let mut old = old.unwrap_or_default();
        let (mut new, _) = scan(&src, &root)?;
        let copies = if let Some(selection) = selection {
            let links = Migration {
                old: &old,
                new: &new,
                legacy: legacy_src_dir,
            };
            let copies = editable::plan(selection, &src, &dst, &file, &links, update.as_ref())?;
            for path in &selection.paths {
                old.remove(path);
                new.remove(path);
            }
            Some(copies)
        } else {
            None
        };
        let changes = plan(&dst, &file, &old, &new, legacy_src_dir)?;
        let state = Manifest {
            destination: dst.clone(),
            links: new.into_iter().collect(),
        };
        let bytes = serde_json::to_vec_pretty(&state)?;
        let conflicts = match (&mut update, &copies) {
            (Some(policy), Some((batch, entries))) => batch.report(entries, policy)?,
            _ => Vec::new(),
        };
        for (path, change) in &changes {
            if let Some(policy) = &mut update {
                (policy.report)(change.action(), path.strip_prefix(&dst)?)?;
            }
            info!(?path, target = ?change.target(), dry_run = self.dry_run, "Reconciling link");
        }
        if !self.dry_run {
            apply_generation(file, replace_manifest, &bytes, copies, changes)?;
        }
        if !conflicts.is_empty() {
            return Err(EditableConflicts { paths: conflicts }.into());
        }
        Ok(())
    }
}
