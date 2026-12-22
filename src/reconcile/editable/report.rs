use std::path::PathBuf;

/// The outcome for a selected path, before any writes.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Action {
    /// Both files match the baseline.
    Clean,
    /// Create a new writable copy.
    Install,
    /// Refresh an unmodified copy.
    Update,
    /// Save the already converged contents as the baseline.
    Record,
    /// Preserve a local change (including deletion).
    Local,
    /// Both sides changed, or an existing file has no baseline.
    Conflict,
    /// No source is available; preserve local file and baseline.
    SourceMissing,
    /// Explicitly copy home to the checkout.
    Adopt,
    /// Explicitly copy the checkout to home.
    Restore,
}

/// Byte snapshots of a small dotfile. Treat these as sensitive.
pub struct Report {
    /// Path relative to the destination.
    pub path: PathBuf,
    /// Planned operation.
    pub action: Action,
    /// Last agreed contents.
    pub base: Option<Vec<u8>>,
    /// Current effective checkout contents.
    pub source: Option<Vec<u8>>,
    /// Current local contents.
    pub home: Option<Vec<u8>>,
    /// Effective checkout path, including overlay selection.
    pub source_path: PathBuf,
}

impl Action {
    pub(super) fn classify(
        base: Option<&[u8]>,
        source: Option<&[u8]>,
        home: Option<&[u8]>,
    ) -> Self {
        if source.is_none() {
            Self::SourceMissing
        } else if source == home {
            if source == base {
                Self::Clean
            } else {
                Self::Record
            }
        } else if home == base {
            if base.is_none() {
                Self::Install
            } else {
                Self::Update
            }
        } else if source == base {
            Self::Local
        } else {
            Self::Conflict
        }
    }
}
