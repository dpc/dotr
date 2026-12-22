//! Command-line interface for `dotr`.

mod opts;
mod report;

use std::{io, process};

use anyhow::Context;
use clap::Parser;
use dotr::{Dotr, Editable, Inspection, SyncMode};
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

fn transfer(
    dotr: Dotr,
    src: &std::path::Path,
    dst: &std::path::Path,
    args: opts::Transfer,
    mode: fn(std::path::PathBuf) -> SyncMode,
    preview: bool,
) -> anyhow::Result<()> {
    let dotr = dotr.set_state_dir(args.state_dir);
    let selection = dotr.selection(dst, args.path.clone())?;
    dotr.sync(src, dst, &selection, None, &mode(args.path), |item| {
        report::write(&mut io::stdout().lock(), item, false, preview).context("writing action")
    })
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

    dispatch(opts, dotr)
}

fn dispatch(opts: opts::Options, dotr: Dotr) -> anyhow::Result<()> {
    match opts.command {
        opts::Command::Install(settings) => dotr
            .set_state_dir(settings.state_dir)
            .install(&opts.src_dir, &opts.dst_dir)
            .context("install failed")?,
        opts::Command::Uninstall(settings) => dotr
            .set_state_dir(settings.state_dir)
            .uninstall(&opts.src_dir, &opts.dst_dir)
            .context("uninstall failed")?,
        opts::Command::Diff { state_dir, source } => {
            let mut out = io::stdout().lock();
            dotr.set_state_dir(state_dir).inspect(
                if source {
                    Inspection::Source(&opts.src_dir)
                } else {
                    Inspection::Installed
                },
                &opts.dst_dir,
                |item| {
                    let (side, data) = if source {
                        ("source", &item.source)
                    } else {
                        ("installed", &item.home)
                    };
                    report::diff(
                        &mut out,
                        &item.path,
                        item.base.as_deref(),
                        side,
                        data.as_deref(),
                    )
                    .context("writing diff")
                },
            )?;
        }
        opts::Command::Status { state_dir } => {
            let mut out = io::stdout().lock();
            dotr.set_state_dir(state_dir).inspect(
                Inspection::Status(&opts.src_dir),
                &opts.dst_dir,
                |item| report::status(&mut out, item).context("writing status"),
            )?;
        }
        opts::Command::Adopt(args) => {
            transfer(
                dotr,
                &opts.src_dir,
                &opts.dst_dir,
                args,
                SyncMode::Adopt,
                opts.dry_run,
            )?;
        }
        opts::Command::Restore(args) => {
            transfer(
                dotr,
                &opts.src_dir,
                &opts.dst_dir,
                args,
                SyncMode::Restore,
                opts.dry_run,
            )?;
        }
        opts::Command::Reconcile {
            all_editable,
            link_path,
            manifest,
            link_root,
            legacy_src_dir,
            editable,
            state_dir,
        } => {
            let editable = if all_editable {
                Editable::generation(&opts.src_dir, &link_path)?
            } else {
                editable
            };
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
        opts::Command::Sync { .. } => sync(opts, &dotr)?,
    }
    Ok(())
}

fn sync(opts: opts::Options, dotr: &Dotr) -> anyhow::Result<()> {
    let opts::Command::Sync {
        editable_from,
        link_path,
        editable,
        state_dir,
        overlay_dir,
        diff,
        status,
        adopt,
        restore,
    } = opts.command
    else {
        unreachable!()
    };
    let editable = if let Some(root) = editable_from {
        Editable::generation(&root, &link_path)?
    } else {
        editable
    };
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
