//! End-to-end characterization tests for the `dotr` command-line interface.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

struct Sandbox {
    _root: TempDir,
    home: PathBuf,
    src: PathBuf,
    dst: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let root = TempDir::new().unwrap();
        let root_path = root.path().canonicalize().unwrap();
        let home = root_path.join("home");
        let src = root_path.join("source");
        let dst = root_path.join("destination");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();

        Self {
            _root: root,
            home,
            src,
            dst,
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_dotr"));
        command
            .env_clear()
            // Log assertions match on plain text. Without this the formatter
            // wraps levels in ANSI escapes whenever stderr is not a terminal,
            // and those matches stop working without failing.
            .env("NO_COLOR", "1")
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .current_dir(&self.src);
        command
    }

    fn run(&self, operation: &str, flags: &[&str]) -> Output {
        self.run_with_paths(operation, flags, &self.src, &self.dst)
    }

    fn run_with_paths(&self, operation: &str, flags: &[&str], src: &Path, dst: &Path) -> Output {
        self.operation_command(operation, flags, src, dst)
            .output()
            .unwrap()
    }

    fn operation_command(
        &self,
        operation: &str,
        flags: &[&str],
        src: &Path,
        dst: &Path,
    ) -> Command {
        let mut command = self.command();
        command
            .arg("--src-dir")
            .arg(src)
            .arg("--dst-dir")
            .arg(dst)
            .args(flags)
            .arg(operation);
        command
    }

    fn manifest(&self) -> PathBuf {
        self.dst.join("state/links.json")
    }

    fn reconcile(&self, flags: &[&str]) -> Command {
        let mut command = self.operation_command("reconcile", flags, &self.src, &self.dst);
        command.arg("--manifest").arg(self.manifest());
        command
    }
}

fn write(path: impl AsRef<Path>, content: &str) {
    fs::write(path, content).unwrap();
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "command failed with {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        stderr(output)
    );
}

fn assert_error(output: &Output, message: &str) {
    assert_runtime_error(output);
    assert!(
        stderr(output).contains(message),
        "expected stderr to contain {message:?}, got:\n{}",
        stderr(output)
    );
}

fn assert_runtime_error(output: &Output) {
    assert_eq!(
        output.status.code(),
        Some(255),
        "stderr:\n{}",
        stderr(output)
    );
}

fn assert_symlink(path: impl AsRef<Path>, target: impl AsRef<Path>) {
    assert_eq!(fs::read_link(path).unwrap(), target.as_ref());
}

fn assert_missing(path: impl AsRef<Path>) {
    assert!(fs::symlink_metadata(path).is_err());
}

#[test]
fn help_describes_the_command_line_interface() {
    let sandbox = Sandbox::new();
    let output = sandbox.command().arg("--help").output().unwrap();

    assert_success(&output);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Usage: dotr [OPTIONS] --dst-dir <DST_DIR> <COMMAND>"));
    assert!(stdout.contains("install"));
    assert!(stdout.contains("uninstall"));
    assert!(stdout.contains("--dry-run"));
    assert!(stdout.contains("--force"));
    assert!(
        stdout.contains("Destination base directory."),
        "--dst-dir has no description:\n{stdout}"
    );
    assert!(
        stdout.contains("Install writable copies"),
        "link has no description:\n{stdout}"
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn version_reports_the_package_version() {
    let sandbox = Sandbox::new();
    let output = sandbox.command().arg("--version").output().unwrap();

    assert_success(&output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "dotr 0.4.0\n");
    assert!(output.stderr.is_empty());
}

#[test]
fn missing_required_destination_is_a_clap_error() {
    let sandbox = Sandbox::new();
    let output = sandbox.command().arg("install").output().unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("--dst-dir <DST_DIR>"));
    assert!(stderr(&output).contains("required arguments were not provided"));
}

#[test]
fn unknown_subcommand_is_a_clap_error() {
    let sandbox = Sandbox::new();
    let output = sandbox
        .command()
        .arg("--dst-dir")
        .arg(&sandbox.dst)
        .arg("link")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("unrecognized subcommand 'link'"));
}

#[test]
fn options_after_the_subcommand_are_rejected() {
    let sandbox = Sandbox::new();
    let output = sandbox
        .command()
        .arg("install")
        .arg("--dst-dir")
        .arg(&sandbox.dst)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("unexpected argument '--dst-dir'"));
}

#[test]
fn default_source_is_the_current_directory() {
    let sandbox = Sandbox::new();
    write(sandbox.src.join("from-cwd"), "content");
    let output = sandbox
        .command()
        .arg("--dst-dir")
        .arg(&sandbox.dst)
        .arg("install")
        .output()
        .unwrap();

    assert_success(&output);
    assert_eq!(fs::read(sandbox.dst.join("from-cwd")).unwrap(), b"content");
}

#[test]
fn install_preserves_absolute_source_symlink_target() {
    let sandbox = Sandbox::new();
    write(sandbox.src.join("target"), "target");
    symlink(sandbox.src.join("target"), sandbox.src.join("install")).unwrap();

    let output = sandbox.run("install", &[]);

    assert_success(&output);
    assert_symlink(sandbox.dst.join("install"), sandbox.src.join("target"));
}

#[test]
fn install_preserves_relative_source_symlink_target() {
    let sandbox = Sandbox::new();
    write(sandbox.src.join("target"), "target");
    symlink(OsStr::new("target"), sandbox.src.join("install")).unwrap();

    let output = sandbox.run("install", &[]);

    assert_success(&output);
    assert_symlink(sandbox.dst.join("install"), Path::new("target"));
}

#[test]
fn install_duplicates_dangling_source_symlink() {
    let sandbox = Sandbox::new();
    symlink(OsStr::new("missing-target"), sandbox.src.join("dangling")).unwrap();

    let output = sandbox.run("install", &[]);

    assert_success(&output);
    assert_symlink(sandbox.dst.join("dangling"), Path::new("missing-target"));
    assert!(!sandbox.dst.join("dangling").exists());
}

#[test]
fn install_supports_non_utf8_file_names() {
    let sandbox = Sandbox::new();
    let name = OsString::from_vec(b"non-utf8-\xff".to_vec());
    write(sandbox.src.join(&name), "content");

    let output = sandbox.run("install", &[]);

    assert_success(&output);
    assert_eq!(fs::read(sandbox.dst.join(&name)).unwrap(), b"content");
}

#[test]
fn empty_source_is_a_successful_no_op() {
    let sandbox = Sandbox::new();

    let output = sandbox.run("install", &[]);

    assert_success(&output);
    assert_eq!(fs::read_dir(&sandbox.dst).unwrap().count(), 0);
}

#[test]
fn git_directories_are_skipped_at_every_depth() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(sandbox.src.join(".git")).unwrap();
    fs::create_dir_all(sandbox.src.join("nested/.git")).unwrap();
    write(sandbox.src.join(".git/config"), "root");
    write(sandbox.src.join("nested/.git/config"), "nested");
    write(sandbox.src.join("nested/kept"), "kept");

    let output = sandbox.run("install", &[]);

    assert_success(&output);
    assert_missing(sandbox.dst.join(".git"));
    assert_missing(sandbox.dst.join("nested/.git"));
    assert_eq!(fs::read(sandbox.dst.join("nested/kept")).unwrap(), b"kept");
}

#[test]
fn dotr_control_files_are_never_linked() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(sandbox.src.join("nested")).unwrap();
    write(sandbox.src.join(".dotr"), "traverse = \"link\"");
    write(sandbox.src.join("nested/.dotr"), "");
    write(sandbox.src.join("nested/file"), "content");

    let output = sandbox.run("install", &[]);

    assert_success(&output);
    assert_missing(sandbox.dst.join(".dotr"));
    assert_missing(sandbox.dst.join("nested/.dotr"));
    assert_eq!(
        fs::read(sandbox.dst.join("nested/file")).unwrap(),
        b"content"
    );
}

#[test]
fn traverse_link_config_links_a_whole_directory() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(sandbox.src.join("configured/nested")).unwrap();
    write(sandbox.src.join("configured/.dotr"), "traverse = \"link\"");
    write(sandbox.src.join("configured/nested/file"), "content");

    let output = sandbox.run("install", &[]);

    assert_success(&output);
    assert_symlink(
        sandbox.dst.join("configured"),
        sandbox.src.join("configured"),
    );
}

#[test]
fn dry_run_creates_no_links_or_parent_directories() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(sandbox.src.join("nested/deep")).unwrap();
    write(sandbox.src.join("nested/deep/file"), "content");

    let output = sandbox.run("install", &["--dry-run"]);

    assert_success(&output);
    assert_missing(sandbox.dst.join("nested"));
}

#[test]
fn force_dry_run_preserves_existing_destination() {
    let sandbox = Sandbox::new();
    write(sandbox.src.join("file"), "source");
    write(sandbox.dst.join("file"), "destination");

    let output = sandbox.run("install", &["--force", "--dry-run"]);

    assert_success(&output);
    assert_eq!(
        fs::read_to_string(sandbox.dst.join("file")).unwrap(),
        "destination"
    );
}

#[test]
fn uninstall_removes_duplicated_source_symlink() {
    let sandbox = Sandbox::new();
    write(sandbox.src.join("target"), "target");
    symlink(OsStr::new("target"), sandbox.src.join("install")).unwrap();
    assert_success(&sandbox.run("install", &[]));

    let output = sandbox.run("uninstall", &[]);

    assert_success(&output);
    assert_missing(sandbox.dst.join("target"));
    assert_missing(sandbox.dst.join("install"));
}

#[test]
fn uninstall_configured_directory_link_round_trips() {
    let sandbox = Sandbox::new();
    fs::create_dir(sandbox.src.join("configured")).unwrap();
    write(sandbox.src.join("configured/.dotr"), "traverse = \"link\"");
    write(sandbox.src.join("configured/file"), "content");
    assert_success(&sandbox.run("install", &[]));

    let output = sandbox.run("uninstall", &[]);

    assert_success(&output);
    assert_missing(sandbox.dst.join("configured"));
}

#[test]
fn logs_default_to_info_on_stderr_and_verbosity_increases_detail() {
    let sandbox = Sandbox::new();
    write(sandbox.src.join("file"), "content");
    symlink(sandbox.src.join("file"), sandbox.dst.join("file")).unwrap();

    let default = sandbox.run("install", &[]);
    assert_success(&default);
    assert!(default.stdout.is_empty());
    assert!(stderr(&default).contains("Inspecting installation"));
    assert!(!stderr(&default).contains("Classified file"));
    assert!(!stderr(&default).contains("Walking path"));

    let debug = sandbox.run("install", &["-v"]);
    assert_success(&debug);
    assert!(debug.stdout.is_empty());
    assert!(stderr(&debug).contains("Classified file"));
    assert!(!stderr(&debug).contains("Walking path"));

    let trace = sandbox.run("install", &["-vv"]);
    assert_success(&trace);
    assert!(trace.stdout.is_empty());
    assert!(stderr(&trace).contains("Walking path"));
}

#[test]
fn dotr_log_environment_controls_filtering() {
    let sandbox = Sandbox::new();
    write(sandbox.src.join("file"), "content");
    let quiet = sandbox
        .operation_command("install", &["-vv"], &sandbox.src, &sandbox.dst)
        .env("DOTR_LOG", "error")
        .output()
        .unwrap();

    assert_success(&quiet);
    assert!(quiet.stdout.is_empty());
    assert!(quiet.stderr.is_empty());

    assert_success(&sandbox.run("uninstall", &[]));
    let trace = sandbox
        .operation_command("install", &[], &sandbox.src, &sandbox.dst)
        .env("DOTR_LOG", "trace")
        .output()
        .unwrap();

    assert_success(&trace);
    assert!(trace.stdout.is_empty());
    assert!(stderr(&trace).contains("Walking path"));
}

#[test]
fn empty_dotr_log_uses_the_default_filter() {
    let sandbox = Sandbox::new();
    write(sandbox.src.join("file"), "content");
    let output = sandbox
        .operation_command("install", &[], &sandbox.src, &sandbox.dst)
        .env("DOTR_LOG", "")
        .output()
        .unwrap();

    assert_success(&output);
    assert!(output.stdout.is_empty());
    assert!(stderr(&output).contains("Inspecting installation"));
}

#[test]
fn invalid_dotr_log_reports_a_startup_error() {
    let sandbox = Sandbox::new();
    write(sandbox.src.join("file"), "content");
    let output = sandbox
        .operation_command("install", &[], &sandbox.src, &sandbox.dst)
        .env("DOTR_LOG", "[invalid")
        .output()
        .unwrap();

    assert_error(&output, "invalid DOTR_LOG filter");
    assert_missing(sandbox.dst.join("file"));
}

#[test]
fn rust_log_does_not_override_the_default_filter() {
    let sandbox = Sandbox::new();
    write(sandbox.src.join("file"), "content");
    let output = sandbox
        .operation_command("install", &[], &sandbox.src, &sandbox.dst)
        .env("RUST_LOG", "off")
        .output()
        .unwrap();

    assert_success(&output);
    assert!(output.stdout.is_empty());
    assert!(stderr(&output).contains("Inspecting installation"));
}

#[test]
fn reconcile_activates_changes_and_prunes_across_generations() {
    let s = Sandbox::new();
    let stable = s.home.join("current");
    let legacy = s.home.join("missing");
    symlink(&s.src, &stable).unwrap();
    write(s.src.join(".dotr"), "ignored");
    write(s.src.join("file"), "");
    fs::create_dir(s.src.join("bundle")).unwrap();
    write(s.src.join("bundle/.dotr"), "traverse = 'link'");
    symlink("../raw//./item", s.src.join("copy")).unwrap();
    symlink(legacy.join("file"), s.dst.join("file")).unwrap();
    symlink(legacy.join("other"), s.dst.join("other")).unwrap();
    let run = |flags: &[&str]| {
        s.reconcile(flags)
            .arg("--legacy-src-dir")
            .arg(&legacy)
            .arg("--link-root")
            .arg(&stable)
            .output()
            .unwrap()
    };

    assert_success(&run(&["--dry-run"]));
    assert_missing(s.dst.join("state"));
    assert_missing(s.dst.join("bundle"));
    assert_symlink(s.dst.join("file"), legacy.join("file"));
    assert_success(&run(&[]));
    assert_symlink(s.dst.join("file"), stable.join("file"));
    assert_symlink(s.dst.join("bundle"), stable.join("bundle"));
    assert_eq!(
        s.dst.join("copy").read_link().unwrap().as_os_str(),
        "../raw//./item"
    );
    let before = fs::read(s.manifest()).unwrap();

    fs::remove_dir_all(s.src.join("bundle")).unwrap();
    fs::remove_file(s.src.join("copy")).unwrap();
    symlink("new", s.src.join("copy")).unwrap();
    write(s.src.join("another"), "");
    let activate = |flags: &[&str]| {
        s.operation_command("reconcile", flags, &stable, &s.dst)
            .arg("--manifest")
            .arg(s.manifest())
            .output()
            .unwrap()
    };
    assert_success(&activate(&["--dry-run"]));
    assert_eq!(before, fs::read(s.manifest()).unwrap());
    assert_symlink(s.dst.join("bundle"), stable.join("bundle"));
    assert_success(&activate(&[]));
    assert_success(&activate(&[]));
    assert_missing(s.dst.join("bundle"));
    assert_symlink(s.dst.join("another"), stable.join("another"));
    assert_symlink(s.dst.join("copy"), "new");
    fs::remove_file(s.src.join("copy")).unwrap();
    assert_success(&activate(&[]));
    assert_missing(s.dst.join("copy"));
    assert_symlink(s.dst.join("other"), legacy.join("other"));
}

#[test]
fn reconcile_preflights_even_stale_links_and_compares_raw_targets() {
    let s = Sandbox::new();
    symlink("a//b", s.src.join("z")).unwrap();
    symlink("a//b", s.dst.join("z")).unwrap();
    assert_success(&s.reconcile(&[]).output().unwrap());
    let before = fs::read(s.manifest()).unwrap();
    fs::remove_file(s.src.join("z")).unwrap();
    fs::remove_file(s.dst.join("z")).unwrap();
    symlink("a/b", s.dst.join("z")).unwrap();
    write(s.src.join("first"), "");
    for flags in [&[][..], &["--dry-run"]] {
        assert_runtime_error(&s.reconcile(flags).output().unwrap());
        assert_missing(s.dst.join("first"));
        assert_eq!(before, fs::read(s.manifest()).unwrap());
        assert_symlink(s.dst.join("z"), "a/b");
    }
}

#[test]
fn reconcile_rejects_conflicts_before_writing_any_links() {
    let s = Sandbox::new();
    write(s.src.join("first"), "");
    fs::create_dir(s.src.join("z")).unwrap();
    write(s.src.join("z/item"), "");
    let reject = || {
        assert_runtime_error(&s.reconcile(&[]).output().unwrap());
        assert_missing(s.dst.join("first"));
        assert_missing(s.manifest());
    };
    symlink(&s.home, s.dst.join("z")).unwrap();
    reject();
    assert_missing(s.home.join("item"));
    fs::remove_file(s.dst.join("z")).unwrap();
    fs::create_dir(s.dst.join("z")).unwrap();
    write(s.dst.join("z/item"), "valuable");
    reject();
    assert_eq!(
        fs::read_to_string(s.dst.join("z/item")).unwrap(),
        "valuable"
    );
    fs::remove_file(s.dst.join("z/item")).unwrap();
    symlink("/legacy/wrong", s.dst.join("z/item")).unwrap();
    assert_runtime_error(
        &s.reconcile(&[])
            .args(["--legacy-src-dir", "/legacy"])
            .output()
            .unwrap(),
    );
    assert_missing(s.dst.join("first"));
    fs::remove_file(s.dst.join("z/item")).unwrap();
    write(s.src.join("z/.dotr"), "traverse = 'invalid'");
    reject();
}

#[test]
fn reconcile_protects_manifest_paths_and_rejects_escaping_records() {
    let s = Sandbox::new();
    write(s.src.join("first"), "");
    write(s.src.join("state"), "");
    assert_runtime_error(&s.reconcile(&[]).output().unwrap());
    assert_missing(s.dst.join("first"));
    fs::remove_file(s.src.join("state")).unwrap();
    symlink(&s.home, s.dst.join("state")).unwrap();
    assert_runtime_error(&s.reconcile(&[]).output().unwrap());
    assert_missing(s.home.join("links.json"));
    fs::remove_file(s.dst.join("state")).unwrap();
    fs::create_dir(s.dst.join("state")).unwrap();
    symlink("valuable", s.home.join("item")).unwrap();
    let manifest = serde_json::json!({"destination": s.dst, "links":[["../home/item","valuable"]]});
    write(s.manifest(), &manifest.to_string());
    assert_runtime_error(&s.reconcile(&[]).output().unwrap());
    assert_symlink(s.home.join("item"), "valuable");
    assert_missing(s.dst.join("first"));
}

#[test]
fn reconcile_rejects_force_and_preserves_managed_source_aliases() {
    let s = Sandbox::new();
    let alias = s.dst.join("current");
    symlink(&s.home, s.src.join("current")).unwrap();
    write(s.home.join("item"), "");
    assert_error(
        &s.reconcile(&["--force"]).output().unwrap(),
        "does not support --force",
    );
    assert_missing(s.manifest());
    assert_success(&s.reconcile(&[]).output().unwrap());

    for src in [&alias, &s.home] {
        let mut command = s.operation_command("reconcile", &[], src, &s.dst);
        if src == &s.home {
            command.arg("--link-root").arg(&alias);
        }
        let output = command
            .arg("--manifest")
            .arg(s.manifest())
            .output()
            .unwrap();
        assert_error(&output, "overlaps destination");
        assert_symlink(&alias, &s.home);
        assert_missing(s.dst.join("item"));
    }
}

#[test]
fn reconcile_requires_manual_cleanup_after_interrupted_directory_transition() {
    let s = Sandbox::new();
    let bundle = s.src.join("bundle");
    fs::create_dir(&bundle).unwrap();
    write(bundle.join(".dotr"), "traverse = 'link'");
    write(bundle.join("item"), "");
    let run = || s.reconcile(&[]).output().unwrap();
    assert_success(&run());
    let old = fs::read(s.manifest()).unwrap();
    fs::remove_file(bundle.join(".dotr")).unwrap();
    assert_runtime_error(&run());
    let dst = s.dst.join("bundle");
    fs::remove_file(&dst).unwrap();
    assert_success(&run());
    // Model a failed manifest rename: new topology but old ownership records.
    fs::write(s.manifest(), old).unwrap();
    assert_runtime_error(&run());
    assert_symlink(dst.join("item"), bundle.join("item"));
    fs::remove_file(dst.join("item")).unwrap();
    fs::remove_dir(&dst).unwrap();
    assert_success(&run());
    assert_symlink(dst.join("item"), bundle.join("item"));
}

impl Sandbox {
    fn editable(&self, op: &str, flags: &[&str]) -> Command {
        let mut command = if op == "reconcile" {
            self.reconcile(flags)
        } else {
            self.operation_command(op, flags, &self.src, &self.dst)
        };
        command
            .arg("--state-dir")
            .arg(self.dst.join("state/editable"))
            .args(["--editable", "config"]);
        command
    }

    fn sync(&self, args: &[&str]) -> Output {
        self.editable("sync", &[]).args(args).output().unwrap()
    }

    fn activate(&self) {
        assert_success(&self.editable("reconcile", &[]).output().unwrap());
    }
}

#[test]
fn activation_converts_a_recorded_link_once_and_preserves_local_deletions() {
    use std::os::unix::fs::PermissionsExt;
    let s = Sandbox::new();
    let src = s.src.join("config");
    let home = s.dst.join("config");
    write(&src, "old");
    fs::set_permissions(&src, fs::Permissions::from_mode(0o555)).unwrap();
    symlink("target", s.src.join("special")).unwrap();
    assert_success(
        &s.reconcile(&[])
            .args(["--link-root", "/old"])
            .output()
            .unwrap(),
    );
    assert_success(&s.editable("reconcile", &["--dry-run"]).output().unwrap());
    assert_eq!(home.read_link().unwrap(), Path::new("/old/config"));
    assert!(!s.dst.join("state/editable").exists());
    s.activate();
    assert!(!home.is_symlink());
    assert_eq!(home.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(
        s.dst.join("special").read_link().unwrap(),
        Path::new("target")
    );
    assert!(!fs::read_to_string(s.manifest()).unwrap().contains("config"));
    assert_eq!(
        s.dst
            .join("state/editable")
            .metadata()
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );

    fs::remove_file(&src).unwrap();
    write(&src, "new generation");
    s.activate();
    assert_eq!(fs::read(&home).unwrap(), b"old");
    assert_success(&s.sync(&[]));
    assert_eq!(fs::read(&home).unwrap(), b"new generation");
    fs::remove_file(&home).unwrap();
    s.activate();
    assert_success(&s.sync(&[]));
    assert!(!home.exists());
    assert_runtime_error(&s.sync(&["--adopt", "config"]));
    assert_success(&s.sync(&["--restore", "config"]));
    assert_eq!(fs::read(&home).unwrap(), b"new generation");
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verify conflict preflight, partial apply, and rollback on the same state"
)]
fn generation_update_preserves_edits_and_deletions_and_commits_safe_changes() {
    let s = Sandbox::new();
    let state = s.dst.join("state/editable");
    let alias = s.home.join("generation");
    symlink(&s.src, &alias).unwrap();
    let run = |flags: &[&str]| {
        s.operation_command("reconcile", flags, &alias, &s.dst)
            .env("DOTR_LOG", "off")
            .arg("--manifest")
            .arg(s.manifest())
            .arg("--state-dir")
            .arg(&state)
            .args(["--all-editable", "--update-editable"])
            .output()
            .unwrap()
    };
    for rel in ["clean", "edited", "deleted", "converged", "retired"] {
        write(s.src.join(rel), "original generation");
    }
    symlink("first", s.src.join("link")).unwrap();
    let first = run(&[]);
    assert_success(&first);
    assert!(first.stdout.ends_with(b"dotr: link-create \"link\"\n"));
    // Older state directories remain usable across generation updates.
    fs::rename(state.join("current"), state.join("base")).unwrap();
    write(s.dst.join("edited"), "private local edit");
    fs::remove_file(s.dst.join("deleted")).unwrap();
    let local = run(&[]);
    assert_success(&local);
    assert_eq!(
        local.stdout,
        b"dotr: deleted \"deleted\"\ndotr: local \"edited\"\n"
    );
    assert_missing(s.dst.join("deleted"));

    let manifest = fs::read(s.manifest()).unwrap();
    write(s.dst.join("converged"), "same independently");
    write(s.src.join("converged"), "same independently");
    for rel in ["clean", "edited", "deleted"] {
        write(s.src.join(rel), "new generation");
    }
    fs::remove_file(s.src.join("retired")).unwrap();
    fs::remove_file(s.src.join("link")).unwrap();
    symlink("second", s.src.join("link")).unwrap();
    let assert_conflicts = |result: &Output| {
        assert_eq!(result.status.code(), Some(3), "{}", stderr(result));
        assert_eq!(
            stderr(result).matches("unresolved editable files").count(),
            1
        );
        assert!(stderr(result).contains(r#"["deleted", "edited"]"#));
        assert!(!stderr(result).contains("private local edit"));
        assert_eq!(result.stdout,b"dotr: update \"clean\"\ndotr: record \"converged\"\ndotr: conflict \"deleted\"\ndotr: conflict \"edited\"\ndotr: link-replace \"link\"\n");
    };
    assert_conflicts(&run(&["--dry-run"]));
    assert_eq!(fs::read(s.manifest()).unwrap(), manifest);
    assert_eq!(
        fs::read(s.dst.join("clean")).unwrap(),
        b"original generation"
    );
    assert_eq!(
        fs::read(state.join("base/converged")).unwrap(),
        b"original generation"
    );
    assert_symlink(s.dst.join("link"), "first");

    symlink("unexpected", s.dst.join("outside")).unwrap();
    write(s.src.join("outside"), "cannot migrate this link");
    assert_error(&run(&[]), "unexpected editable symlink");
    assert_eq!(fs::read(s.manifest()).unwrap(), manifest);
    assert_eq!(
        fs::read(s.dst.join("clean")).unwrap(),
        b"original generation"
    );
    fs::remove_file(s.src.join("outside")).unwrap();
    fs::remove_file(s.dst.join("outside")).unwrap();

    assert_conflicts(&run(&[]));
    assert_ne!(fs::read(s.manifest()).unwrap(), manifest);
    assert_symlink(s.dst.join("link"), "second");
    assert_eq!(fs::read(s.dst.join("clean")).unwrap(), b"new generation");
    assert_eq!(
        fs::read(state.join("base/clean")).unwrap(),
        b"new generation"
    );
    assert_eq!(
        fs::read(state.join("base/converged")).unwrap(),
        b"same independently"
    );
    assert_eq!(
        fs::read(s.dst.join("edited")).unwrap(),
        b"private local edit"
    );
    assert_missing(s.dst.join("deleted"));
    assert_missing(state.join("current"));
    for rel in ["edited", "deleted", "retired"] {
        assert_eq!(
            fs::read(state.join("base").join(rel)).unwrap(),
            b"original generation"
        );
    }
    assert_eq!(
        fs::read(s.dst.join("retired")).unwrap(),
        b"original generation"
    );

    // Rolling back restores the unmodified copy but still preserves local changes.
    for rel in ["clean", "edited", "deleted"] {
        write(s.src.join(rel), "original generation");
    }
    assert_success(&run(&[]));
    assert_eq!(
        fs::read(s.dst.join("clean")).unwrap(),
        b"original generation"
    );
    assert_eq!(
        fs::read(s.dst.join("edited")).unwrap(),
        b"private local edit"
    );
    assert_missing(s.dst.join("deleted"));
}

#[test]
fn sync_show_reads_only_the_exact_selected_regular_file_without_advancing_state() {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::Stdio;

    let s = Sandbox::new();
    let src = s.src.join("config");
    let home = s.dst.join("config");
    write(&src, "approved bytes");
    s.activate();
    let baseline = s.dst.join("state/editable/current/config");
    let edited = b"outside the sandbox\0\xff";
    fs::write(&home, edited).unwrap();
    write(s.dst.join("other"), "unmanaged");
    let shown = s.sync(&["--show", "config"]);
    assert_success(&shown);
    assert_eq!(shown.stdout, edited);
    // A short capture without a newline must still report a flush failure.
    let (reader, writer) = UnixStream::pair().unwrap();
    drop(reader);
    let broken_output = s
        .editable("sync", &[])
        .args(["--show", "config"])
        .stdout(Stdio::from(OwnedFd::from(writer)))
        .output()
        .unwrap();
    assert_error(&broken_output, "could not write installed contents");
    assert_eq!(fs::read(&src).unwrap(), b"approved bytes");
    assert_eq!(fs::read(&baseline).unwrap(), b"approved bytes");
    assert_eq!(fs::read(&home).unwrap(), edited);
    assert_success(
        &s.editable("reconcile", &[])
            .arg("--update-editable")
            .output()
            .unwrap(),
    );
    assert_eq!(fs::read(&home).unwrap(), edited);
    assert_error(&s.sync(&["--show", "other"]), "not editable");
    assert_error(&s.sync(&["--show", "config/."]), "invalid selection");
    fs::remove_file(&home).unwrap();
    assert_error(&s.sync(&["--show", "config"]), "missing installed file");
    symlink(&src, &home).unwrap();
    let output = s.sync(&["--show", "config"]);
    assert_error(&output, "expected a regular file");
    assert!(output.stdout.is_empty());
}

#[test]
fn checkout_reports_both_sides_and_adopts_only_into_the_effective_source() {
    let s = Sandbox::new();
    let src = s.src.join("config");
    let home = s.dst.join("config");
    let overlay = s.dst.join("checkout");
    fs::create_dir(&overlay).unwrap();
    let host = overlay.join("config");
    write(&src, "base\n");
    s.activate();
    write(&home, "local\n");
    let output = s.sync(&[]);
    assert_success(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("+local"));
    assert!(!stderr(&output).contains("+local"));
    assert_eq!(fs::read(&src).unwrap(), b"base\n");
    write(&host, "host\n");
    write(s.src.join("other"), "before");
    let run = |args: &[&str]| {
        s.editable("sync", &[])
            .arg("--overlay-dir")
            .arg(&overlay)
            .args(["--editable", "other"])
            .args(args)
            .output()
            .unwrap()
    };
    let status = run(&["--status"]);
    assert_success(&status);
    assert!(!String::from_utf8_lossy(&status.stdout).contains("+local"));
    let diff = run(&["--diff"]);
    assert_success(&diff);
    let text = String::from_utf8_lossy(&diff.stdout);
    assert!(
        text.contains("+local") && text.contains("+host") && text.matches("-base").count() == 2,
        "{text}"
    );
    assert!(!s.dst.join("other").exists());
    assert_runtime_error(&run(&[]));
    assert_eq!(fs::read(s.dst.join("other")).unwrap(), b"before");
    assert_eq!(fs::read(&home).unwrap(), b"local\n");
    assert_eq!(fs::read(&host).unwrap(), b"host\n");
    write(s.src.join("other"), "after");
    assert_success(&run(&["--adopt", "config"]));
    assert_eq!(fs::read(s.dst.join("other")).unwrap(), b"before");
    assert_eq!(fs::read(&src).unwrap(), b"base\n");
    assert_eq!(fs::read(&host).unwrap(), b"local\n");
    write(&host, "next");
    assert_success(&run(&[]));
    assert_eq!(fs::read(&home).unwrap(), b"next");
}

#[test]
fn untracked_collision_convergence_and_source_removal() {
    let s = Sandbox::new();
    let src = s.src.join("config");
    let home = s.dst.join("config");
    write(&src, "source");
    write(&home, "mine");
    s.activate();
    assert_runtime_error(&s.sync(&[]));
    assert_eq!(fs::read(&home).unwrap(), b"mine");
    write(&src, "mine");
    assert_success(&s.sync(&[]));
    fs::remove_file(&src).unwrap();
    s.activate();
    assert_runtime_error(&s.sync(&[]));
    assert_runtime_error(&s.sync(&["--restore", "config"]));
    assert_eq!(fs::read(&home).unwrap(), b"mine");
    fs::write(&src, b"new\0bytes").unwrap();
    let preview = s.editable("sync", &["--dry-run"]).output().unwrap();
    assert_success(&preview);
    assert!(String::from_utf8_lossy(&preview.stdout).contains("Binary files"));
    assert_eq!(fs::read(&home).unwrap(), b"mine");
    assert_success(&s.sync(&[]));
    assert_eq!(fs::read(&home).unwrap(), b"new\0bytes");
}

#[test]
fn editable_preflight_rejects_unexpected_links_and_overlaps_before_writing() {
    let s = Sandbox::new();
    write(s.src.join("config"), "new");
    let home = s.dst.join("config");
    symlink("/etc/dot//config", &home).unwrap();
    let activate = || {
        s.editable("reconcile", &[])
            .args(["--link-root", "/etc/dot"])
            .output()
            .unwrap()
    };
    assert_runtime_error(&activate());
    assert_runtime_error(&s.sync(&["--restore", "config"]));
    assert_eq!(
        home.read_link().unwrap().as_os_str(),
        OsStr::new("/etc/dot//config")
    );
    fs::remove_file(&home).unwrap();
    for (rel, message) in [
        ("../escape", "invalid editable path"),
        ("/absolute", "invalid editable path"),
        ("config/nested", "nested editable path"),
        ("state/editable/child", "overlapping paths"),
        (".dotr", "invalid editable path"),
    ] {
        assert_error(&s.sync(&["--status", "--editable", rel]), message);
    }
    assert_runtime_error(&s.editable("sync", &["--force"]).output().unwrap());
    symlink(&s.src, s.dst.join("redirect")).unwrap();
    assert_error(
        &s.sync(&["--editable", "redirect/config"]),
        "expected a real directory",
    );
    fs::remove_file(s.dst.join("redirect")).unwrap();
    symlink(&s.dst, s.src.join("redirect")).unwrap();
    assert_error(
        &s.sync(&["--editable", "redirect/config"]),
        "expected a traversable source directory",
    );
    let tree = s.src.join("tree");
    fs::create_dir(&tree).unwrap();
    write(tree.join(".dotr"), "traverse = \"link\"");
    write(tree.join("leaf"), "value");
    assert_runtime_error(&s.sync(&["--editable", "tree/leaf"]));
    assert_runtime_error(
        &s.editable("reconcile", &[])
            .args(["--editable", "tree/leaf"])
            .output()
            .unwrap(),
    );
    symlink(&s.home, s.dst.join("state")).unwrap();
    assert_runtime_error(&s.sync(&[]));
    assert!(!home.exists());
}

#[test]
fn host_override_masks_a_non_traversable_shared_path() {
    let s = Sandbox::new();
    let host = s.dst.join("checkout");
    fs::create_dir_all(host.join("dir")).unwrap();
    write(host.join("dir/file"), "host");
    write(s.src.join("dir"), "shared");
    write(s.src.join("config"), "fallback");
    let output = s
        .editable("sync", &[])
        .arg("--overlay-dir")
        .arg(host)
        .args(["--editable", "dir/file"])
        .output()
        .unwrap();
    assert_success(&output);
    assert_eq!(fs::read(s.dst.join("dir/file")).unwrap(), b"host");
    assert_eq!(fs::read(s.dst.join("config")).unwrap(), b"fallback");
}

impl Sandbox {
    fn standalone(&self, op: &str, args: &[&str]) -> Output {
        self.operation_command(op, &[], &self.src, &self.dst)
            .args(args)
            .output()
            .unwrap()
    }
    fn baseline(&self, rel: &str) -> PathBuf {
        let mut states = self.home.join(".state/dotr").read_dir().unwrap();
        let dir = states.next().unwrap().unwrap().path();
        assert!(states.next().is_none());
        dir.join("current").join(rel)
    }
}

#[test]
fn three_way_installation_compares_independent_files_and_resolves_one_path() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let s = Sandbox::new();
    let src = s.src.join("config");
    let dst = s.dst.join("config");
    write(&src, "original\n");
    fs::set_permissions(&src, fs::Permissions::from_mode(0o500)).unwrap();
    symlink(&src, &dst).unwrap();
    assert_success(&s.run("install", &["--dry-run"]));
    assert_symlink(&dst, &src);
    assert_missing(s.home.join(".state"));
    assert_success(&s.run("install", &[]));
    let base = s.baseline("config");
    assert!(dst.symlink_metadata().unwrap().is_file());
    assert!(base.symlink_metadata().unwrap().is_file());
    assert_eq!(dst.metadata().unwrap().mode() & 0o777, 0o700);
    assert_ne!(dst.metadata().unwrap().ino(), src.metadata().unwrap().ino());
    assert_ne!(
        dst.metadata().unwrap().ino(),
        base.metadata().unwrap().ino()
    );
    fs::set_permissions(&src, fs::Permissions::from_mode(0o600)).unwrap();
    write(&src, "new\n");
    assert_eq!(fs::read(&base).unwrap(), b"original\n");
    assert_success(&s.run("install", &[]));
    assert_eq!(fs::read(&dst).unwrap(), b"new\n");
    write(&dst, "local\n");
    assert_success(&s.run("install", &[]));
    write(&src, "upstream\n");
    assert_runtime_error(&s.run("install", &[]));
    assert_eq!(fs::read(&base).unwrap(), b"new\n");
    for (op, args, expected) in [
        ("status", &[][..], "conflict: config"),
        ("diff", &[][..], "-new\n+local"),
        ("diff", &["--source"][..], "-new\n+upstream"),
    ] {
        let out = s.standalone(op, args);
        assert_success(&out);
        assert!(String::from_utf8(out.stdout).unwrap().contains(expected));
    }
    assert_success(&s.standalone("adopt", &["config"]));
    assert_eq!(fs::read(&src).unwrap(), b"local\n");
    assert_eq!(fs::read(&base).unwrap(), b"local\n");
    fs::remove_file(&dst).unwrap();
    assert_success(&s.run("install", &[]));
    assert_missing(&dst);
    let out = s.run("diff", &[]);
    assert_success(&out);
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("+++ /dev/null")
    );
    assert_success(&s.standalone("restore", &["config"]));
    assert_eq!(fs::read(&dst).unwrap(), b"local\n");
    write(&dst, "saved\n");
    fs::remove_file(&src).unwrap();
    let out = s.run("diff", &[]);
    assert_success(&out);
    assert!(String::from_utf8(out.stdout).unwrap().contains("+saved"));
}

#[test]
fn uninstall_and_force_keep_baselines_consistent() {
    let s = Sandbox::new();
    for name in ["clean", "edited"] {
        write(s.src.join(name), "source");
    }
    assert_success(&s.run("install", &[]));
    write(s.dst.join("edited"), "local");
    assert_success(&s.run("uninstall", &["--dry-run"]));
    assert!(s.baseline("clean").is_file());
    assert_success(&s.run("uninstall", &[]));
    assert_missing(s.dst.join("clean"));
    assert_missing(s.baseline("clean"));
    assert_eq!(fs::read(s.dst.join("edited")).unwrap(), b"local");
    assert_eq!(fs::read(s.baseline("edited")).unwrap(), b"source");
    assert_success(&s.run("install", &["--force"]));
    assert_eq!(fs::read(s.dst.join("edited")).unwrap(), b"source");
    write(s.dst.join("edited"), "again");
    assert_success(&s.run("uninstall", &["--force"]));
    assert_missing(s.baseline("edited"));
    assert_missing(s.dst.join("edited"));
}

#[test]
fn preflight_protects_directories_state_and_intermediate_links_even_with_force() {
    let s = Sandbox::new();
    fs::create_dir(s.src.join("dir")).unwrap();
    write(s.src.join("dir/file"), "source");
    write(s.home.join("file"), "valuable");
    write(s.src.join("aaa"), "safe");
    symlink(&s.home, s.dst.join("dir")).unwrap();
    for operation in ["install", "uninstall"] {
        assert_runtime_error(&s.run(operation, &["--force"]));
    }
    assert_missing(s.dst.join("aaa"));
    assert_missing(s.home.join(".state"));
    assert_eq!(fs::read(s.home.join("file")).unwrap(), b"valuable");
    fs::remove_file(s.dst.join("dir")).unwrap();
    fs::create_dir_all(s.dst.join("dir/file")).unwrap();
    assert_runtime_error(&s.run("install", &["--force"]));
    fs::remove_dir(s.dst.join("dir/file")).unwrap();
    assert_runtime_error(&s.standalone(
        "install",
        &["--state-dir", s.dst.join("dir/file").to_str().unwrap()],
    ));
    assert_missing(s.dst.join("dir/file"));
}

#[test]
fn untracked_collisions_and_dangling_links_need_resolution() {
    let s = Sandbox::new();
    write(s.src.join("zzz"), "independent");
    write(s.src.join(".git"), "gitdir: elsewhere");
    write(s.src.join("regular"), "new");
    write(s.src.join("dangling"), "other");
    write(s.dst.join("regular"), "old");
    symlink("missing", s.dst.join("dangling")).unwrap();
    assert_runtime_error(&s.run("install", &[]));
    assert_eq!(fs::read(s.dst.join("zzz")).unwrap(), b"independent");
    assert_missing(s.dst.join(".git"));
    assert_eq!(fs::read(s.dst.join("regular")).unwrap(), b"old");
    assert_symlink(s.dst.join("dangling"), "missing");
    assert_success(&s.run("install", &["--force"]));
    assert_eq!(fs::read(s.dst.join("dangling")).unwrap(), b"other");
    assert_eq!(fs::read(s.baseline("regular")).unwrap(), b"new");
}

#[test]
fn generation_selection_syncs_only_activated_copies() {
    let s = Sandbox::new();
    let generation = s.home.join("generation");
    fs::create_dir_all(generation.join("bin")).unwrap();
    write(generation.join("bin/program"), "policy");
    write(generation.join("binary"), "old");
    symlink("binary", generation.join("alias")).unwrap();
    let state = s.home.join("state");
    let alias = s.home.join("active");
    symlink(&generation, &alias).unwrap();
    let activate = || {
        s.operation_command("reconcile", &[], &generation, &s.dst)
            .arg("--manifest")
            .arg(s.manifest())
            .arg("--state-dir")
            .arg(&state)
            .args([
                "--all-editable",
                "--link-path",
                "bin",
                "--link-path",
                "absent",
            ])
            .output()
            .unwrap()
    };
    assert_success(&activate());
    assert_symlink(s.dst.join("bin/program"), generation.join("bin/program"));
    assert_symlink(s.dst.join("alias"), "binary");
    write(generation.join("binary"), "rollback");
    assert_success(&activate());
    assert_eq!(fs::read(s.dst.join("binary")).unwrap(), b"old");
    write(s.src.join("untracked"), "ignore");
    write(s.src.join("binary"), "new");
    let sync = |args: &[&str]| {
        s.operation_command("sync", &[], &s.src, &s.dst)
            .arg("--state-dir")
            .arg(&state)
            .arg("--editable-from")
            .arg(&alias)
            .args(["--link-path", "bin"])
            .args(args)
            .output()
            .unwrap()
    };
    assert_success(&sync(&[]));
    assert_missing(s.dst.join("untracked"));
    assert_eq!(fs::read(s.dst.join("binary")).unwrap(), b"new");
    assert_runtime_error(&sync(&["--restore", "untracked"]));
    write(s.dst.join("binary"), "local");
    assert_success(&sync(&["--adopt", "binary"]));
    assert_eq!(fs::read(s.src.join("binary")).unwrap(), b"local");
    fs::remove_file(generation.join("binary")).unwrap();
    assert_success(&sync(&[]));
    assert_success(&activate());
    assert_eq!(fs::read(s.dst.join("binary")).unwrap(), b"local");
}

#[test]
fn status_reports_link_collisions_without_blocking_source_diffs() {
    let s = Sandbox::new();
    write(s.src.join("legacy"), "expected");
    write(s.src.join("wrong"), "other");
    symlink(s.src.join("legacy"), s.dst.join("legacy")).unwrap();
    symlink(s.src.join("./wrong"), s.dst.join("wrong")).unwrap();
    let out = s.run("status", &[]);
    assert_success(&out);
    let status = String::from_utf8(out.stdout).unwrap();
    assert!(status.contains("source changed: legacy"));
    assert!(status.contains("conflict: wrong"));
    assert_runtime_error(&s.run("install", &[]));
    assert!(s.dst.join("wrong").is_symlink());
    let out = s.standalone("diff", &["--source"]);
    assert_success(&out);
    assert!(String::from_utf8(out.stdout).unwrap().contains("+other"));
}

#[test]
fn transfers_preserve_raw_filename_bytes() {
    let s = Sandbox::new();
    let name = OsString::from_vec(b"config-\xff".to_vec());
    write(s.src.join(&name), "original");
    assert_success(&s.run("install", &[]));
    write(s.dst.join(&name), "local");
    let transfer = |op| {
        s.operation_command(op, &[], &s.src, &s.dst)
            .arg(&name)
            .output()
            .unwrap()
    };
    assert_success(&transfer("adopt"));
    assert_eq!(fs::read(s.src.join(&name)).unwrap(), b"local");
    fs::remove_file(s.dst.join(&name)).unwrap();
    assert_success(&transfer("restore"));
    assert_eq!(fs::read(s.dst.join(&name)).unwrap(), b"local");
}

#[test]
fn legacy_baselines_protect_local_deletions() {
    let s = Sandbox::new();
    write(s.src.join("old"), "original");
    assert_success(&s.run("install", &[]));
    let current = s.baseline("");
    let legacy = current.with_file_name("base");
    fs::rename(&current, &legacy).unwrap();
    fs::remove_file(s.dst.join("old")).unwrap();
    write(s.src.join("new"), "additional");
    assert_success(&s.run("install", &[]));
    assert_missing(s.dst.join("old"));
    assert_missing(current);
    assert_eq!(fs::read(legacy.join("new")).unwrap(), b"additional");
}

#[test]
fn generation_merge_preserves_local_delta_across_updates_and_retry() {
    use std::os::unix::fs::PermissionsExt;

    let s = Sandbox::new();
    let rel = "config\nname";
    let state = s.dst.join("state/editable");
    let base = state.join("current").join(rel);
    let src = s.src.join(rel);
    let home = s.dst.join(rel);
    let run = |flags: &[&str], options: &[&str]| {
        s.reconcile(flags)
            .env("DOTR_LOG", "off")
            .arg("--state-dir")
            .arg(&state)
            .arg("--all-editable")
            .args(options)
            .output()
            .unwrap()
    };
    let merge = ["--update-editable", "--merge-editable"];
    let original = "default\r\nanchor\r\nv1";
    write(&src, original);
    fs::set_permissions(&src, fs::Permissions::from_mode(0o555)).unwrap();
    assert_eq!(run(&[], &["--merge-editable"]).status.code(), Some(2));
    let install = run(&[], &merge);
    assert_success(&install);
    assert_eq!(install.stdout, b"dotr: install \"config\\nname\"\n");
    assert!(run(&[], &merge).stdout.is_empty());
    let local = "private\r\nanchor\r\nv1";
    write(&home, local);
    fs::set_permissions(&src, fs::Permissions::from_mode(0o755)).unwrap();
    let v2 = "default\r\nanchor\r\nv2";
    write(&src, v2);
    assert_eq!(run(&[], &["--update-editable"]).status.code(), Some(3));
    let dry = run(&["--dry-run"], &merge);
    assert_success(&dry);
    assert_eq!(dry.stdout, b"dotr: merged \"config\\nname\"\n");
    assert_eq!(fs::read(&home).unwrap(), local.as_bytes());
    assert_eq!(fs::read(&base).unwrap(), original.as_bytes());
    for version in ["v2", "v3", "v1"] {
        let generation = format!("default\r\nanchor\r\n{version}");
        write(&src, &generation);
        let applied = run(&[], &merge);
        assert_success(&applied);
        assert_eq!(applied.stdout, dry.stdout);
        assert_eq!(fs::read_to_string(&base).unwrap(), generation);
        assert_eq!(
            fs::read_to_string(&home).unwrap(),
            format!("private\r\nanchor\r\n{version}")
        );
        assert_eq!(home.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(run(&[], &merge).stdout, b"dotr: local \"config\\nname\"\n");
    }
    // Simulate interruption after writing the merged home but before recording v2.
    write(&src, v2);
    write(&home, "private\r\nanchor\r\nv2");
    let retry = run(&[], &merge);
    assert_success(&retry);
    assert_eq!(fs::read_to_string(home).unwrap(), "private\r\nanchor\r\nv2");
    assert_eq!(fs::read_to_string(base).unwrap(), v2);
}

#[test]
fn generation_merge_leaves_unresolved_files_and_baselines_untouched() {
    let s = Sandbox::new();
    let state = s.dst.join("state/editable");
    let run = || {
        s.reconcile(&[])
            .env("DOTR_LOG", "off")
            .arg("--state-dir")
            .arg(&state)
            .args(["--all-editable", "--update-editable", "--merge-editable"])
            .output()
            .unwrap()
    };
    let original = "default\nanchor\nold\n";
    let edits = [
        ("binary", b"\xff\nanchor\nold\n".as_slice()),
        ("nul", b"private\0\nanchor\nold\n"),
        ("overlap", b"default\nanchor\nprivate\n"),
    ];
    for (path, _) in edits {
        write(s.src.join(path), original);
    }
    symlink("old", s.src.join("remove")).unwrap();
    assert_success(&run());
    fs::remove_file(s.src.join("remove")).unwrap();
    symlink("new", s.src.join("existing")).unwrap();
    symlink("new", s.dst.join("existing")).unwrap();
    for (path, bytes) in edits {
        fs::write(s.dst.join(path), bytes).unwrap();
        write(s.src.join(path), "default\nanchor\nnew\n");
    }
    write(s.src.join("untracked"), "default\nanchor\nnew\n");
    write(s.dst.join("untracked"), "private\nanchor\nold\n");
    let output = run();
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(output.stdout,b"dotr: conflict \"binary\"\ndotr: conflict \"nul\"\ndotr: conflict \"overlap\"\ndotr: conflict \"untracked\"\ndotr: link-adopt \"existing\"\ndotr: link-prune \"remove\"\n");
    for (path, bytes) in edits {
        assert_eq!(fs::read(s.dst.join(path)).unwrap(), bytes);
        assert_eq!(
            fs::read_to_string(state.join("current").join(path)).unwrap(),
            original
        );
    }
    assert_missing(state.join("current/untracked"));
    assert_missing(s.dst.join("remove"));
}
