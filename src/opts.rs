use std::path::PathBuf;

use clap::{ArgGroup, Parser, Subcommand};

/// An operation to perform on a dotfile tree.
#[derive(Subcommand)]
pub enum Command {
    /// Create symlinks in the destination for every source entry
    Link,
    /// Remove matching destination symlinks
    Unlink,
    /// Synchronize managed links and install editable files for this generation
    Reconcile {
        /// JSON state file for this destination and dotfile tree
        #[arg(long)]
        manifest: PathBuf,
        /// Absolute target prefix instead of the unresolved source path
        #[arg(long)]
        link_root: Option<PathBuf>,
        /// Also replace exact links into this absolute legacy root at desired paths
        #[arg(long)]
        legacy_src_dir: Option<PathBuf>,
        /// Install this source-relative file as an editable copy (repeatable)
        #[arg(long, value_name = "RELPATH", requires = "state_dir")]
        editable: Vec<PathBuf>,
        /// Directory for saved editable-file baselines
        #[arg(long, value_name = "DIR", requires = "editable")]
        state_dir: Option<PathBuf>,
    },
    /// Update editable dotfiles from a checkout and report local changes
    #[command(
        group(ArgGroup::new("sync_mode").args(["diff", "status", "adopt", "restore"])),
        after_help = "Activate editable files with reconcile first. Sync updates unmodified home \
            files and leaves conflicting files untouched. Diffs print file contents to stdout."
    )]
    Sync {
        /// Track this source-relative file (repeat for each editable file)
        #[arg(long, value_name = "RELPATH", required = true)]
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
        /// Copy this home file back to its checkout location
        #[arg(long, value_name = "RELPATH")]
        adopt: Option<PathBuf>,
        /// Replace this home file with the checkout version
        #[arg(long, value_name = "RELPATH")]
        restore: Option<PathBuf>,
    },
}

/// Command-line options for `dotr`.
#[derive(Parser)]
#[command(version, about)]
pub struct Options {
    /// Destination base directory. Typically your home directory.
    #[arg(long)]
    pub dst_dir: PathBuf,
    /// Source base directory. Only sync permits a source inside the destination.
    #[arg(long, default_value = ".")]
    pub src_dir: PathBuf,
    /// Operation to perform
    #[command(subcommand)]
    pub command: Command,
    /// Run without writing anything
    #[arg(long)]
    pub dry_run: bool,
    /// Replace or delete existing non-directory destinations for symlink operations
    #[arg(long)]
    pub force: bool,

    /// Increase logging verbosity when `DOTR_LOG` is unset or empty
    #[arg(short, long, action = clap::ArgAction::Count)]
    pub verbose: u8,
}
