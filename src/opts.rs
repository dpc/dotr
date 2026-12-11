use std::path::PathBuf;

use clap::{Parser, Subcommand};

/// An operation to perform on a dotfile tree.
#[derive(Subcommand)]
pub enum Command {
    /// Create symlinks in the destination for every source entry
    Link,
    /// Remove the symlinks a previous link created
    Unlink,
}

/// Command-line options for `dotr`.
#[derive(Parser)]
#[command(version, about)]
pub struct Options {
    /// Destination base directory. Must not overlap the source directory.
    #[arg(long)]
    pub dst_dir: PathBuf,
    /// Source base directory. Must not overlap the destination directory.
    #[arg(long, default_value = ".")]
    pub src_dir: PathBuf,
    /// Operation to perform
    #[command(subcommand)]
    pub command: Command,
    /// Log what would change without creating or removing anything
    #[arg(long)]
    pub dry_run: bool,
    /// Replace or delete existing non-directory destinations
    #[arg(long)]
    pub force: bool,

    /// Increase logging verbosity when `DOTR_LOG` is unset or empty
    #[arg(short, long, action = clap::ArgAction::Count)]
    pub verbose: u8,
}
