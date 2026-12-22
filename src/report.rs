use std::{borrow::Cow, io, path::Path};

use dotr::{Action, Report};
use similar::TextDiff;

/// Write one editable file's status and, when requested, its diffs.
pub fn write(
    out: &mut impl io::Write,
    report: &Report,
    show_diffs: bool,
    preview: bool,
) -> io::Result<()> {
    let action = match report.action {
        Action::Clean => "clean",
        Action::Install if preview => "would install",
        Action::Install => "install",
        Action::Update if preview => "would update",
        Action::Update => "update",
        Action::Record if preview => "would record baseline",
        Action::Record => "record baseline",
        Action::Local => "local change",
        Action::Conflict => "conflict (home and checkout differ)",
        Action::SourceMissing => "conflict (checkout file missing)",
        Action::Adopt if preview => "would adopt",
        Action::Adopt => "adopt",
        Action::Restore if preview => "would restore",
        Action::Restore => "restore",
    };

    let path = display_path(&report.path);
    if matches!(report.action, Action::Adopt) {
        writeln!(
            out,
            "{action}: {path} -> {}",
            display_path(&report.source_path)
        )?;
    } else {
        writeln!(out, "{action}: {path}")?;
    }

    if show_diffs {
        let base = report.base.as_deref();
        diff(out, &report.path, base, "home", report.home.as_deref())?;
        diff(
            out,
            &report.path,
            base,
            "checkout",
            report.source.as_deref(),
        )?;
    }
    Ok(())
}

/// Show one side against the saved bytes.
pub fn diff(
    out: &mut impl io::Write,
    path: &Path,
    base: Option<&[u8]>,
    side: &str,
    current: Option<&[u8]>,
) -> io::Result<()> {
    if base == current {
        return Ok(());
    }

    writeln!(out, "  {side} vs baseline:")?;
    let old_label = diff_label("baseline", path, base.is_some());
    let new_label = diff_label(side, path, current.is_some());
    let old = base.unwrap_or_default();
    let new = current.unwrap_or_default();

    // An empty file and an absent file need different labels even though they
    // produce identical line sequences.
    if old == new {
        return writeln!(out, "--- {old_label}\n+++ {new_label}");
    }

    match (as_text(old), as_text(new)) {
        (Some(old), Some(new)) => TextDiff::from_lines(old, new)
            .unified_diff()
            .header(&old_label, &new_label)
            .to_writer(out),
        _ => writeln!(out, "Binary files {old_label} and {new_label} differ"),
    }
}

fn diff_label(prefix: &str, path: &Path, present: bool) -> String {
    if !present {
        return "/dev/null".into();
    }

    display_path(&Path::new(prefix).join(path)).into_owned()
}

#[expect(
    clippy::unnecessary_debug_formatting,
    reason = "escape unusual paths so they cannot break the report layout"
)]
fn display_path(path: &Path) -> Cow<'_, str> {
    match path.to_str() {
        Some(text)
            if !text
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\\')) =>
        {
            text.into()
        }
        _ => format!("{path:?}").into(),
    }
}

fn as_text(bytes: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(bytes).ok()?;
    // Leave terminal control bytes out of the report. Tabs, newlines, and CRLF
    // line endings are ordinary text.
    text.split_inclusive('\n')
        .all(|line| {
            let line = line.strip_suffix("\r\n").unwrap_or(line);
            !line
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\t' | '\n'))
        })
        .then_some(text)
}

/// Show changes to both sides, omitting unchanged files.
pub fn status(out: &mut impl io::Write, item: &dotr::Comparison) -> io::Result<()> {
    let installed = item.home != item.base;
    let source = item.source != item.base;
    let label = match (installed, source) {
        _ if item.collision => "conflict",
        (false, false) => return Ok(()),
        (true, false) => "installed changed",
        (false, true) => "source changed",
        (true, true) if item.home == item.source => "both changed (identical)",
        (true, true) => "conflict",
    };
    writeln!(out, "{label}: {}", display_path(&item.path))
}
