//! Finding other programs on this computer, and running them out of sight.

use anyhow::{Context, Result};
use std::{
    path::{Path, PathBuf},
    process::{Output, Stdio},
    sync::OnceLock,
};
use tokio::{io::AsyncWriteExt, process::Command};

#[cfg(windows)]
pub const NO_WINDOW: u32 = 0x0800_0000;

/// A program, ready for its arguments, to be run in a folder of our own.
pub fn command(program: &str, folder: &Path) -> Result<Command> {
    let program = find(program).context("it isn't on this computer any more")?;
    std::fs::create_dir_all(folder)?;
    let mut command = Command::new(program);
    command
        .current_dir(folder)
        // Some are scripts that need to find what runs them.
        .env("PATH", std::env::join_paths(folders())?)
        // Set when we are started from inside one, which then refuses to run.
        .env_remove("CLAUDECODE")
        .env_remove("PORTABLE_PASSPHRASE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(NO_WINDOW);
    Ok(command)
}

/// Runs it to the end, with this as its input.
pub async fn converse(command: &mut Command, input: &str) -> Result<Output> {
    let mut child = command.spawn()?;
    let mut stdin = child.stdin.take().expect("piped");
    let write = async move {
        // One that stops early says why, which is more use than this failing.
        let _ = stdin.write_all(input.as_bytes()).await;
    };
    let (_, output) = tokio::join!(write, child.wait_with_output());
    Ok(output?)
}

/// Where to look for programs. A background service starts with hardly any
/// folders in its PATH, unlike the terminal its user installs things from.
fn folders() -> &'static [PathBuf] {
    static FOLDERS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    FOLDERS.get_or_init(|| {
        // Tests must never run the real ones, which cost money.
        if let Some(only) = std::env::var_os("PORTABLE_TEST_PROGRAMS") {
            return std::env::split_paths(&only).collect();
        }
        let path = std::env::var_os("PATH").unwrap_or_default();
        #[cfg(unix)]
        let path = SERVICE.get().and_then(|()| login_path()).unwrap_or(path);
        let mut folders: Vec<_> = std::env::split_paths(&path).collect();
        if let Some(home) = dirs::home_dir() {
            folders.extend(
                [
                    ".local/bin",
                    ".local/share/mise/shims",
                    ".npm-global/bin",
                    ".bun/bin",
                    ".volta/bin",
                    "AppData/Roaming/npm",
                ]
                .map(|f| home.join(f)),
            );
        }
        #[cfg(unix)]
        folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        folders
    })
}

/// Works out where programs are, which can take a while the first time. Wait
/// for this before anything else here, or that would hold up other work.
pub async fn ready() {
    let _ = tokio::task::spawn_blocking(folders).await;
}

static SERVICE: OnceLock<()> = OnceLock::new();

/// Says that we were started by the system rather than from a terminal.
pub fn unattended() {
    let _ = SERVICE.set(());
}

/// The PATH the user's own shell sets up.
#[cfg(unix)]
fn login_path() -> Option<std::ffi::OsString> {
    let shell = std::env::var_os("SHELL")?;
    let mut child = std::process::Command::new(shell)
        .args(["-ilc", "env"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdout, &mut text);
        let _ = send.send(text);
    });
    // Someone's shell may start something that never finishes.
    let text = receive.recv_timeout(std::time::Duration::from_secs(10));
    let _ = child.kill();
    let _ = child.wait();
    let text = String::from_utf8(text.ok()?).ok()?;
    text.lines()
        .rev()
        .find_map(|l| l.strip_prefix("PATH="))
        .map(Into::into)
}

/// By its name, or by where it is.
pub fn find(program: &str) -> Option<PathBuf> {
    let path = Path::new(program);
    let names: &[&str] = if cfg!(windows) && path.extension().is_none() {
        &[".exe", ".cmd"]
    } else {
        &[""]
    };
    if path.components().count() > 1 {
        return (path.is_absolute() && path.is_file()).then(|| path.into());
    }
    folders()
        .iter()
        .filter(|f| f.is_absolute())
        .flat_map(|f| names.iter().map(move |n| f.join(format!("{program}{n}"))))
        .find(|p| p.is_file())
}
