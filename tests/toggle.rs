//! Tests for `bin/sticky-pad-toggle`.
//!
//! Each test runs the real script with a private `PATH`. Stubs stand in for
//! `hyprctl`, `sticky-pad`, and `uwsm-app`, and write what they were asked to
//! do into a state directory.

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const WINDOW: &str = r#"[{"class":"sticky-pad","address":"0xabc","workspace":{"name":"special:sticky-pad"},"pinned":false}]"#;

struct Fixture {
    root: PathBuf,
    bin: PathBuf,
    state: PathBuf,
}

fn bash() -> PathBuf {
    ["/usr/bin/bash", "/bin/bash"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
        .expect("bash is installed")
}

fn which(tool: &str) -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join(tool))
        .find(|p| p.exists())
        .unwrap_or_else(|| panic!("{tool} is installed"))
}

fn stub(dir: &Path, name: &str, body: &str) {
    let path = dir.join(name);
    fs::write(&path, format!("#!{}\n{body}", bash().display())).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

impl Fixture {
    /// A fixture with `jq` and `uwsm-app` when asked, and no pad window yet.
    fn new(name: &str, jq: bool, uwsm: bool) -> Self {
        let root =
            std::env::temp_dir().join(format!("sticky-pad-toggle-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let bin = root.join("bin");
        let state = root.join("state");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(&state).unwrap();

        let mut tools = vec!["cat", "seq", "sleep", "setsid"];
        if jq {
            tools.push("jq");
        }
        for tool in tools {
            symlink(which(tool), bin.join(tool)).unwrap();
        }
        stub(
            &bin,
            "hyprctl",
            r#"case "$1" in
  clients) cat "$STATE/clients.json" 2>/dev/null || echo '[]' ;;
  activewindow) cat "$STATE/active.json" 2>/dev/null || echo '{}' ;;
  activeworkspace) cat "$STATE/ws.json" 2>/dev/null || echo '{"id":1,"name":"1"}' ;;
  dispatch) printf '%s\n' "$2" >>"$STATE/dispatch.log" ;;
esac
"#,
        );
        stub(
            &bin,
            "sticky-pad",
            &format!(
                "printf 'pad\\n' >>\"$STATE/launch.log\"\nprintf '%s' '{WINDOW}' >\"$STATE/clients.json\"\n"
            ),
        );
        if uwsm {
            stub(
                &bin,
                "uwsm-app",
                "printf 'uwsm\\n' >>\"$STATE/launch.log\"\nshift\nexec \"$@\"\n",
            );
        }
        Self { root, bin, state }
    }

    fn with_window(self) -> Self {
        fs::write(self.state.join("clients.json"), WINDOW).unwrap();
        self
    }

    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("bin/sticky-pad-toggle");
        let mut cmd = Command::new(bash());
        cmd.arg(script)
            .args(args)
            .env_clear()
            .env("PATH", &self.bin)
            .env("STATE", &self.state)
            .env("XDG_RUNTIME_DIR", &self.state);
        for (key, value) in env {
            cmd.env(key, value);
        }
        cmd.output().unwrap()
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.state.join(name)).unwrap_or_default()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn hide_with_no_pad_starts_nothing() {
    let fx = Fixture::new("hide", true, true);
    let out = fx.run(&["hide"], &[]);
    assert!(out.status.success());
    assert_eq!(fx.read("launch.log"), "");
}

#[test]
fn an_unknown_command_starts_nothing() {
    let fx = Fixture::new("unknown", true, true);
    let out = fx.run(&["--help"], &[]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(fx.read("launch.log"), "");
}

#[test]
fn a_request_from_the_pad_never_starts_another_pad() {
    let fx = Fixture::new("no-launch", true, true);
    let out = fx.run(&["show"], &[("STICKY_PAD_NO_LAUNCH", "1")]);
    assert!(out.status.success());
    assert_eq!(fx.read("launch.log"), "");
}

#[test]
fn a_cold_start_uses_uwsm_app_when_present() {
    let fx = Fixture::new("uwsm", true, true);
    let out = fx.run(&[], &[]);
    assert!(out.status.success());
    assert_eq!(fx.read("launch.log"), "uwsm\npad\n");
    assert!(fx.read("dispatch.log").contains("hl.dsp.focus"));
}

#[test]
fn a_cold_start_works_without_uwsm_app() {
    let fx = Fixture::new("no-uwsm", true, false);
    let out = fx.run(&[], &[]);
    assert!(out.status.success());
    assert_eq!(fx.read("launch.log"), "pad\n");
    assert!(fx.read("dispatch.log").contains("hl.dsp.focus"));
}

#[test]
fn show_on_a_named_workspace_moves_the_pad_by_name() {
    let fx = Fixture::new("named", true, true).with_window();
    fs::write(fx.state.join("ws.json"), r#"{"id":-1337,"name":"notes"}"#).unwrap();
    let out = fx.run(&["show"], &[]);
    assert!(out.status.success());
    let log = fx.read("dispatch.log");
    assert!(log.contains(r#"workspace = "name:notes""#), "{log}");
    assert!(!log.contains("-1337"), "{log}");
}

#[test]
fn show_on_a_numbered_workspace_moves_the_pad_by_id() {
    let fx = Fixture::new("numbered", true, true).with_window();
    fs::write(fx.state.join("ws.json"), r#"{"id":3,"name":"3"}"#).unwrap();
    let out = fx.run(&["show"], &[]);
    assert!(out.status.success());
    assert!(fx.read("dispatch.log").contains(r#"workspace = "3""#));
}

#[test]
fn a_missing_jq_is_an_error() {
    let fx = Fixture::new("no-jq", false, true);
    let out = fx.run(&[], &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("jq"));
    assert_eq!(fx.read("launch.log"), "");
}
