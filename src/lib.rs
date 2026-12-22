//! Install writable dotfiles and compare source, installed files and baselines.

mod reconcile;
pub use reconcile::EditableConflicts;
pub use reconcile::editable::{Action, Comparison, Editable, Inspection, Report, SyncMode};

use std::path::PathBuf;

const DOTR_CONFIG_FILE: &str = ".dotr";

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Traverse {
    Link,
}

#[derive(Default, serde::Deserialize)]
struct DirConfig {
    traverse: Option<Traverse>,
}

#[derive(Clone, Copy)]
enum Operation {
    Install,
    Uninstall,
}

/// Manage dotfiles in trusted, quiescent trees. See SECURITY.md.
#[derive(Debug, Default)]
#[must_use]
pub struct Dotr {
    /// Whether filesystem mutations are suppressed. Operations are inspected
    /// and logged, but nothing is created or removed.
    dry_run: bool,
    /// Whether operations may replace destinations.
    force: bool,
    /// Optional private state root for writable copies.
    state_dir: Option<PathBuf>,
}

impl Dotr {
    /// Creates an instance with force and dry-run modes disabled.
    pub const fn new() -> Self {
        Self {
            dry_run: false,
            force: false,
            state_dir: None,
        }
    }

    /// Enables destructive handling of existing destinations.
    ///
    /// Force mode may remove entries that `dotr` did not create. It does not
    /// make overlapping or untrusted directory trees safe.
    pub const fn set_force(mut self) -> Self {
        self.force = true;
        self
    }

    /// Enables dry-run mode, which suppresses filesystem mutations.
    pub const fn set_dry_run(mut self) -> Self {
        self.dry_run = true;
        self
    }
}
