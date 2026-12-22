use std::path::PathBuf;

use clap::{ArgGroup, Parser, Subcommand};

/// Installation settings shared by install and uninstall.
#[derive(clap::Args)]
pub struct Install {
    /// Private destination state (default: ~/.state/dotr/<destination-hash>)
    #[arg(long)]
    pub state_dir: Option<PathBuf>,
}

/// Settings for generation reconciliation.
#[derive(clap::Args)]
#[command(group(ArgGroup::new("selection").args(["editable", "all_editable"])))]
pub struct Reconcile {
    /// Select every regular file except explicit link paths
    #[arg(long, requires = "state_dir")]
    pub all_editable: bool,
    /// Keep this relative file or subtree linked (repeatable)
    #[arg(long, requires = "all_editable", value_name = "PREFIX")]
    pub link_path: Vec<PathBuf>,
    /// Refresh unmodified editable copies; exit 3 on content conflicts
    #[arg(long, requires = "selection")]
    pub update_editable: bool,
    /// Merge divergent editable text against the saved baseline
    #[arg(long, requires = "update_editable")]
    pub merge_editable: bool,
    /// JSON state file for this destination and dotfile tree
    #[arg(long)]
    pub manifest: PathBuf,
    /// Absolute target prefix instead of the unresolved source path
    #[arg(long)]
    pub link_root: Option<PathBuf>,
    /// Also replace exact links into this absolute legacy root at desired paths
    #[arg(long)]
    pub legacy_src_dir: Option<PathBuf>,
    /// Install this source-relative file as an editable copy (repeatable)
    #[arg(long, value_name = "RELPATH", requires = "state_dir")]
    pub editable: Vec<PathBuf>,
    /// Directory for saved editable-file baselines
    #[arg(long, value_name = "DIR", requires = "selection")]
    pub state_dir: Option<PathBuf>,
}

/// An operation to perform on a dotfile tree.
#[derive(Subcommand)]
pub enum Command {
    /// Install writable copies and refresh unmodified files
    Install(Install),
    /// Remove unmodified tracked copies and matching links
    Uninstall(Install),
    /// Compare installed files with saved references, without a source checkout
    Diff {
        /// Compare source instead of installed files with the baseline
        #[arg(long)]
        source: bool,
        /// Private destination state (default: ~/.state/dotr/<destination-hash>)
        #[arg(long)]
        state_dir: Option<PathBuf>,
    },
    /// Show which files changed without printing their contents
    Status {
        /// Private destination state (default: ~/.state/dotr/<destination-hash>)
        #[arg(long)]
        state_dir: Option<PathBuf>,
    },
    /// Overwrite one source file with its installed version and record the baseline
    Adopt(Transfer),
    /// Overwrite one installed file from source and record the baseline
    Restore(Transfer),
    /// Synchronize managed links and install editable files for this generation
    Reconcile(Reconcile),
    /// Update editable dotfiles from a checkout and report local changes
    #[command(
        group(ArgGroup::new("sync_mode").args(["diff", "status", "show", "adopt", "restore"])),
        after_help = "Activate editable files with reconcile first. Sync updates unmodified home \
            files and leaves conflicting files untouched. Diffs print file contents to stdout."
    )]
    Sync {
        /// Select regular files from this activated generation
        #[arg(long, conflicts_with = "editable", value_name = "GENERATION")]
        editable_from: Option<PathBuf>,
        /// Exclude this relative file or subtree (repeatable)
        #[arg(long, requires = "editable_from", value_name = "PREFIX")]
        link_path: Vec<PathBuf>,
        /// Track this source-relative file (repeat for each editable file)
        #[arg(
            long,
            value_name = "RELPATH",
            required_unless_present = "editable_from"
        )]
        editable: Vec<PathBuf>,
        /// Directory for saved editable-file baselines
        #[arg(long, value_name = "DIR")]
        state_dir: PathBuf,
        /// Prefer files in this directory over the source checkout
        #[arg(long, value_name = "DIR")]
        overlay_dir: Option<PathBuf>,
        /// Show status and diffs without updating any files
        #[arg(long)]
        diff: bool,
        /// Show status without printing diffs or updating any files
        #[arg(long)]
        status: bool,
        /// Print the installed file's raw bytes without changing any files
        #[arg(long, value_name = "RELPATH")]
        show: Option<PathBuf>,
        /// Copy this home file back to its checkout location
        #[arg(long, value_name = "RELPATH")]
        adopt: Option<PathBuf>,
        /// Replace this home file with the checkout version
        #[arg(long, value_name = "RELPATH")]
        restore: Option<PathBuf>,
    },
}

#[derive(clap::Args)]
pub struct Transfer {
    /// Source-relative regular file
    pub path: PathBuf,
    /// Private destination state (default: ~/.state/dotr/<destination-hash>)
    #[arg(long)]
    pub state_dir: Option<PathBuf>,
}

/// Command-line options for `dotr`.
#[derive(Parser)]
#[command(version, about)]
pub struct Options {
    /// Destination base directory. Typically your home directory.
    #[arg(long)]
    pub dst_dir: PathBuf,
    /// Source base directory.
    #[arg(long, default_value = ".")]
    pub src_dir: PathBuf,
    /// Operation to perform
    #[command(subcommand)]
    pub command: Command,
    /// Run without writing anything
    #[arg(long)]
    pub dry_run: bool,
    /// Install or uninstall even over local edits and unrelated files
    #[arg(long)]
    pub force: bool,

    /// Increase logging verbosity when `DOTR_LOG` is unset or empty
    #[arg(short, long, action = clap::ArgAction::Count)]
    pub verbose: u8,
}
