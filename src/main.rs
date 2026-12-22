//! Command-line interface for `dotr`.

mod opts;
mod report;

use std::{io, process};

use anyhow::Context;
use clap::Parser;
use dotr::{Dotr, Editable, SyncMode};
use tracing_subscriber::{EnvFilter, FmtSubscriber, filter::LevelFilter};

fn init_tracing(verbosity: u8) -> anyhow::Result<()> {
    let level = match verbosity {
        0 => LevelFilter::INFO,
        1 => LevelFilter::DEBUG,
        _ => LevelFilter::TRACE,
    };
    let filter = EnvFilter::builder()
        .with_default_directive(level.into())
        .with_env_var("DOTR_LOG")
        .from_env()
        .context("invalid DOTR_LOG filter")?;

    let subscriber = FmtSubscriber::builder()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .finish();

    tracing::subscriber::set_global_default(subscriber)?;

    Ok(())
}

fn run() -> anyhow::Result<()> {
    let opts = opts::Options::parse();

    init_tracing(opts.verbose)?;

    let mut dotr = Dotr::new();
    if opts.force {
        dotr = dotr.set_force();
    }
    if opts.dry_run {
        dotr = dotr.set_dry_run();
    }

    match opts.command {
        opts::Command::Link => dotr
            .link(&opts.src_dir, &opts.dst_dir)
            .context("link failed")?,
        opts::Command::Unlink => dotr
            .unlink(&opts.src_dir, &opts.dst_dir)
            .context("unlink failed")?,
        opts::Command::Reconcile {
            manifest,
            link_root,
            legacy_src_dir,
            editable,
            state_dir,
        } => {
            let editable = state_dir.map(|state_dir| Editable {
                paths: editable,
                state_dir,
            });
            dotr.reconcile_editable(
                &opts.src_dir,
                &opts.dst_dir,
                &manifest,
                link_root.as_deref(),
                legacy_src_dir.as_deref(),
                editable.as_ref(),
            )
            .context("reconcile failed")?;
        }
        opts::Command::Sync {
            editable,
            state_dir,
            overlay_dir,
            diff,
            status,
            adopt,
            restore,
        } => {
            let mode = match (adopt, restore, diff, status) {
                (Some(path), _, _, _) => SyncMode::Adopt(path),
                (_, Some(path), _, _) => SyncMode::Restore(path),
                (_, _, true, _) => SyncMode::Diff,
                (_, _, _, true) => SyncMode::Status,
                _ => SyncMode::Sync,
            };
            let show_diffs = !status;
            let preview = opts.dry_run || diff || status;
            let editable = Editable {
                paths: editable,
                state_dir,
            };
            let mut out = io::stdout().lock();

            dotr.sync(
                &opts.src_dir,
                &opts.dst_dir,
                &editable,
                overlay_dir.as_deref(),
                &mode,
                |item| {
                    report::write(&mut out, item, show_diffs, preview)
                        .context("could not write sync report")
                },
            )
            .context("sync failed")?;
        }
    }

    Ok(())
}

fn main() {
    if let Err(error) = run() {
        // `{:#}` prints the whole context chain; plain `{error}` would show only
        // the outermost context and hide the filesystem error underneath.
        eprintln!("Error: {error:#}");
        process::exit(-1);
    }
}

#[cfg(test)]
mod tests;
