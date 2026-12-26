//! Installs a real background service, in its own data directory, on whatever
//! OS this runs on. Run with `mise run test:service`.

use serde_json::Value;
use std::process::{Command, Output};

/// Awkward on purpose: this name ends up in XML and command lines.
const HOME: &str = if cfg!(windows) {
    "a home & more"
} else {
    "a home & <more>"
};

/// Uninstalls even when an assertion fails.
struct Sandbox(tempfile::TempDir);

impl Sandbox {
    fn portable(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_portable"))
            .args(args)
            .env("PORTABLE_HOME", self.0.path().join(HOME))
            .env("PORTABLE_PASSPHRASE_FILE", self.0.path().join("passphrase"))
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.portable(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(&[&["--json"], args].concat())).unwrap()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        self.portable(&["uninstall"]);
    }
}

fn free_port() -> String {
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port().to_string()
}

#[cfg(unix)]
fn crash(home: &std::path::Path) {
    let pattern = format!("{}/bin/portable serve", home.display());
    let status = Command::new("pkill")
        .args(["-9", "-f", &pattern])
        .status()
        .unwrap();
    assert!(status.success(), "found nothing to kill");
}

#[test]
#[ignore = "installs a real background service"]
fn install_survive_upgrade_uninstall() {
    let sandbox = Sandbox(tempfile::tempdir().unwrap());
    std::fs::write(sandbox.0.path().join("passphrase"), "correct horse\n").unwrap();
    let home = sandbox.0.path().join(HOME);
    let port = free_port();

    sandbox.ok(&["install", "--port", &port]);
    assert!(sandbox.ok(&["status"]).contains("Starts at login: yes"));
    let memory = sandbox.json(&[
        "memory",
        "create",
        "--title",
        "t",
        "--summary",
        "s",
        "--body",
        "b",
    ]);
    let id = memory["id"].as_str().unwrap();

    #[cfg(unix)]
    {
        use std::time::{Duration, Instant};
        crash(&home);
        let deadline = Instant::now() + Duration::from_secs(40);
        while !sandbox.portable(&["status"]).status.success() {
            assert!(Instant::now() < deadline, "did not come back after a crash");
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    // Installing again is how upgrades happen. It keeps the earlier choices.
    let token = || std::fs::read(home.join("runtime.json")).unwrap();
    let before = token();
    sandbox.ok(&["install", "--if-needed"]);
    assert_eq!(token(), before, "restarted for nothing");
    // Even while an app is running the installed program, as Claude Desktop does.
    let installed = home.join(format!("bin/portable{}", std::env::consts::EXE_SUFFIX));
    let mut bridge = Command::new(installed)
        .arg("connect")
        .env("PORTABLE_HOME", &home)
        .env("PORTABLE_TOKEN", "none")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    assert!(sandbox.ok(&["install"]).contains(&port));
    assert_ne!(token(), before);
    assert!(bridge.try_wait().unwrap().is_none(), "the app was cut off");
    drop(bridge.stdin.take());
    bridge.wait().unwrap();
    assert_eq!(sandbox.json(&["memory", "read", id])["body"], "b");

    // macOS won't start a service that still carries the browser's download mark.
    // This mark says "already approved", so the test itself is allowed to run.
    #[cfg(target_os = "macos")]
    {
        let download = sandbox.0.path().join("downloaded");
        std::fs::copy(env!("CARGO_BIN_EXE_portable"), &download).unwrap();
        let xattr = |args: &[&str], file: &std::path::Path| {
            let out = Command::new("xattr").args(args).arg(file).output().unwrap();
            assert!(out.status.success());
            String::from_utf8(out.stdout).unwrap()
        };
        let mark = "com.apple.quarantine";
        xattr(&["-w", mark, "00c1;00000000;Test;"], &download);
        let status = Command::new(&download)
            .args(["install", "--port", &port])
            .env("PORTABLE_HOME", &home)
            .env(
                "PORTABLE_PASSPHRASE_FILE",
                sandbox.0.path().join("passphrase"),
            )
            .status()
            .unwrap();
        assert!(status.success());
        assert!(xattr(&[], &download).contains(mark));
        assert!(!xattr(&[], &home.join("bin/portable")).contains(mark));
    }

    // An upgrade that can't start is explained and undone.
    let blocker = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = blocker.local_addr().unwrap().port().to_string();
    let fails = |reason: &str| {
        let failed = sandbox.portable(&["install", "--port", &taken]);
        let said = String::from_utf8_lossy(&failed.stderr).into_owned();
        assert!(!failed.status.success() && said.contains(reason), "{said}");
        said
    };
    assert!(fails("unavailable").contains("running again"));
    assert!(sandbox.ok(&["status"]).contains(&port));
    assert_eq!(sandbox.json(&["memory", "read", id])["body"], "b");
    assert!(!home.join("before-upgrade").exists());

    // With nothing to go back to, it is removed rather than left retrying.
    sandbox.ok(&["uninstall"]);
    fails("unavailable");
    assert!(!sandbox.portable(&["status"]).status.success());

    sandbox.ok(&["install", "--port", &port]);
    sandbox.ok(&["uninstall"]);
    assert!(!sandbox.portable(&["status"]).status.success());
    assert!(!home.join("bin").exists());
    assert!(
        home.join("portable.db").exists(),
        "memories are kept by default"
    );
    sandbox.ok(&["uninstall", "--delete-memories"]);
    assert!(!home.join("portable.db").exists());
}
