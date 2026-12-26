//! Installs Portable as a background service that starts when you log in.
//!
//! It runs as the user, never system-wide: the database key is in the user's
//! keychain, and nothing here needs admin rights. The binary is copied to a
//! fixed place so the original can move, and so updates have one file to swap.
//! Installing over an existing service upgrades it.

use crate::{runtime, runtime::Runtime, vault};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const NAME: &str = "com.github.tiltcamp.portable";
const LAST_ERROR: &str = "last-error.txt";
const CHOICES: &str = "service.json";
/// During an upgrade, everything needed to undo it. It never outlives a
/// successful one, or erased memories would live on in it.
const SAVED: &str = "before-upgrade";

/// How it was installed, so that upgrading keeps it that way.
#[derive(Default, Serialize, Deserialize)]
struct Choices {
    port: Option<u16>,
    passphrase_file: Option<PathBuf>,
}

pub struct Service {
    /// What the operating system knows the service as.
    label: String,
    home: PathBuf,
    binary: PathBuf,
}

impl Service {
    pub fn new(home: &Path) -> Result<Self> {
        let binary = home
            .join("bin")
            .join(format!("portable{}", std::env::consts::EXE_SUFFIX));
        let mut label = NAME.to_string();
        if vault::default_home()? != home {
            // A separate data directory is a separate service. FNV-1a, because
            // the name must come out the same in every future version.
            let hash = home
                .to_string_lossy()
                .bytes()
                .fold(0xcbf29ce484222325u64, |h, b| {
                    (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
                });
            label += &format!(".{hash:016x}");
        }
        Ok(Self {
            label,
            home: home.into(),
            binary,
        })
    }

    pub fn installed(&self) -> bool {
        platform::registered(self)
    }

    /// Returns the port it runs on.
    pub fn install(&self, port: Option<u16>, passphrase_file: Option<PathBuf>) -> Result<u16> {
        let choices = self.home.join(CHOICES);
        let last: Choices = std::fs::read(&choices)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        let port = port.or(last.port).unwrap_or(crate::cli::DEFAULT_PORT);
        let passphrase_file = passphrase_file.or(last.passphrase_file.clone());
        if passphrase_file.is_none() && std::env::var_os("PORTABLE_PASSPHRASE").is_some() {
            bail!(
                "a background service can't see PORTABLE_PASSPHRASE; put the passphrase in a \
                 file only you can read and pass --passphrase-file"
            );
        }
        let chosen = Choices {
            port: Some(port),
            passphrase_file: passphrase_file.map(std::path::absolute).transpose()?,
        };
        let installed = self.installed();
        if installed {
            platform::stop(self)?;
        }
        if let Err(problem) = self.replace(&chosen, installed) {
            // Don't leave something broken retrying forever.
            if !installed {
                let _ = platform::unregister(self);
                return Err(problem);
            }
            if let Err(e) = self.go_back(&last) {
                let _ = platform::unregister(self);
                bail!("{problem:#}\nGoing back to the version you had failed too: {e:#}");
            }
            bail!("{problem:#}\nNothing was changed: the version you had is running again.");
        }
        self.forget_saved();
        std::fs::write(&choices, serde_json::to_vec(&chosen)?)?;
        Ok(port)
    }

    /// Puts this version in place and starts it. The service must be stopped.
    fn replace(&self, choices: &Choices, save: bool) -> Result<()> {
        {
            let _lock = runtime::lock(&self.home)
                .context("stop the Portable server running in another window first")?;
            // Left by an upgrade that was cut short, and about an older state.
            self.forget_saved();
            if save {
                self.save().context("saving a copy to go back to")?;
            }
            // Surfaces key problems here, where someone is around to read them.
            vault::open_store(&self.home, choices.passphrase_file.as_deref())?;
            let current = std::env::current_exe()?.canonicalize()?;
            if !self.binary.canonicalize().is_ok_and(|b| b == current) {
                self.swap_in(&current)?;
            }
        }
        self.start(choices)
    }

    fn start(&self, choices: &Choices) -> Result<()> {
        Runtime::remove(&self.home);
        let _ = std::fs::remove_file(self.home.join(LAST_ERROR));
        let port = choices.port.unwrap_or(crate::cli::DEFAULT_PORT);
        let mut arguments = vec![
            "serve".into(),
            "--service".into(),
            "--port".into(),
            port.to_string(),
        ];
        arguments.extend(["--home".into(), utf8(&self.home)?.into()]);
        if let Some(file) = &choices.passphrase_file {
            arguments.extend(["--passphrase-file".into(), utf8(file)?.into()]);
        }
        platform::register(self, &arguments)?;
        self.wait_until_ready()
    }

    /// Copies the program and the database, which stays encrypted. Nothing may
    /// be using them.
    fn save(&self) -> Result<()> {
        let staged = self.home.join(SAVED).with_added_extension("new");
        let _ = std::fs::remove_dir_all(&staged);
        std::fs::create_dir(&staged)?;
        for file in vault::DATABASE {
            copy_if_present(&self.home.join(file), &staged.join(file))?;
        }
        copy_if_present(&self.binary, &staged.join("program"))?;
        // Under its real name, it is known to be complete.
        Ok(std::fs::rename(staged, self.home.join(SAVED))?)
    }

    /// Undoes `replace`, however far it got.
    fn go_back(&self, choices: &Choices) -> Result<()> {
        // It may have failed before there was anything to stop.
        let _ = platform::stop(self);
        {
            let deadline = Instant::now() + Duration::from_secs(5);
            let _lock = loop {
                match runtime::lock(&self.home) {
                    Err(_) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    lock => break lock?,
                }
            };
            self.restore()?;
        }
        self.start(choices)?;
        self.forget_saved();
        Ok(())
    }

    fn restore(&self) -> Result<()> {
        let saved = self.home.join(SAVED);
        if !saved.exists() {
            return Ok(());
        }
        // All of them, as a leftover log would be replayed into the old file.
        for file in vault::DATABASE {
            match std::fs::remove_file(self.home.join(file)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        for file in vault::DATABASE {
            copy_if_present(&saved.join(file), &self.home.join(file))?;
        }
        let program = saved.join("program");
        if program.exists() {
            self.swap_in(&program)?;
        }
        Ok(())
    }

    pub fn forget_saved(&self) {
        let _ = std::fs::remove_dir_all(self.home.join(SAVED));
    }

    fn wait_until_ready(&self) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Ok(runtime) = Runtime::load(&self.home)
                && crate::cli::Api::connect(runtime).status().is_ok()
            {
                return Ok(());
            }
            if let Ok(error) = std::fs::read_to_string(self.home.join(LAST_ERROR)) {
                bail!("the service could not start: {}", error.trim());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        bail!("the service was registered but did not respond within 20 seconds")
    }

    /// Stops and unregisters the service. The data stays.
    pub fn uninstall(&self) -> Result<()> {
        if self.installed() {
            platform::unregister(self)?;
        }
        let _ = std::fs::remove_file(self.home.join(LAST_ERROR));
        let _ = std::fs::remove_file(self.home.join(CHOICES));
        if self.binary.exists() && std::fs::remove_file(&self.binary).is_err() {
            // Windows won't delete a program while it is running, as when the
            // installed copy is the one uninstalling itself.
            eprintln!("note: delete {} to finish", self.binary.display());
        }
        self.clear_replaced();
        let _ = std::fs::remove_dir(self.home.join("bin"));
        Ok(())
    }

    fn swap_in(&self, program: &Path) -> Result<()> {
        std::fs::create_dir_all(self.home.join("bin"))?;
        // Swap by renaming, so there is never a half-written program in place.
        let staged = self.binary.with_added_extension("new");
        let copying = || format!("copying Portable to {}", self.binary.display());
        std::fs::copy(program, &staged).with_context(copying)?;
        // A browser marks what it downloads, and the copy inherits that. macOS
        // then holds the service until someone answers a dialog, by when this
        // command has given up. Whoever ran it has already chosen to trust it.
        #[cfg(target_os = "macos")]
        let _ = Command::new("/usr/bin/xattr")
            .args(["-d", "com.apple.quarantine"])
            .arg(&staged)
            .output();
        // Windows won't overwrite a program that is running, as when an app has
        // launched `portable connect`. It will let us move that aside, though.
        #[cfg(windows)]
        if self.binary.exists() {
            self.clear_replaced();
            let aside = (0..)
                .map(|n| self.binary.with_extension(format!("{n}.old")))
                .find(|p| !p.exists())
                .unwrap();
            std::fs::rename(&self.binary, aside).with_context(copying)?;
        }
        std::fs::rename(&staged, &self.binary).with_context(copying)
    }

    /// Deletes earlier versions that are no longer running.
    fn clear_replaced(&self) {
        let folder = std::fs::read_dir(self.home.join("bin"));
        for file in folder.into_iter().flatten().flatten() {
            if file.path().extension().is_some_and(|e| e == "old") {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }

    pub fn binary(&self) -> &Path {
        &self.binary
    }
}

fn copy_if_present(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::copy(from, to) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Called when the server runs as a service, where nobody sees its output.
pub fn report(home: &Path, result: &Result<()>) {
    if let Err(e) = result {
        let _ = std::fs::write(home.join(LAST_ERROR), format!("{e:#}\n"));
    }
}

/// Task Scheduler gives console programs a window. Let go of it. Call this
/// before opening any files or starting threads.
///
/// Letting go closes the console's handles, and Windows soon reuses their
/// numbers for other files. Rust and C both remember the old numbers for
/// output, so a later message would be written into whatever file got one:
/// this once damaged the database. So fill those numbers with the null device
/// before anything else can take them.
pub fn detach_console() -> Result<()> {
    #[cfg(windows)]
    {
        use std::{ffi::c_void, os::windows::io::IntoRawHandle};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn FreeConsole() -> i32;
            fn GetStdHandle(which: u32) -> *mut c_void;
            fn GetHandleInformation(handle: *mut c_void, flags: *mut u32) -> i32;
        }
        // SAFETY: these take plain values, and accept handles that are closed.
        let standard = [-10i32, -11, -12].map(|n| unsafe { GetStdHandle(n as u32) });
        let in_use = |handle: *mut c_void| {
            let mut flags = 0;
            handle.is_null()
                || handle as isize == -1
                || unsafe { GetHandleInformation(handle, &mut flags) } != 0
        };
        unsafe { FreeConsole() };
        for _ in 0..4096 {
            if standard.into_iter().all(in_use) {
                return Ok(());
            }
            let null = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open("NUL")?;
            // Deliberately never closed.
            let _ = null.into_raw_handle();
        }
        bail!("could not safely detach from the console");
    }
    #[cfg(not(windows))]
    Ok(())
}

fn utf8(path: &Path) -> Result<&str> {
    path.to_str()
        .with_context(|| format!("{} is not valid Unicode", path.display()))
}

fn run(program: &str, arguments: &[&str]) -> Result<()> {
    let output = Command::new(program)
        .args(arguments)
        .output()
        .with_context(|| format!("running {program}"))?;
    if !output.status.success() {
        let said = [output.stderr, output.stdout].concat();
        bail!(
            "{program} {} failed: {}",
            arguments[0],
            String::from_utf8_lossy(&said).trim()
        );
    }
    Ok(())
}

#[cfg(any(target_os = "macos", windows))]
fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    fn plist(service: &Service) -> Result<PathBuf> {
        let user = dirs::home_dir().context("no home directory")?;
        Ok(user
            .join("Library/LaunchAgents")
            .join(format!("{}.plist", service.label)))
    }

    /// The login session of whoever owns the data directory, which is us.
    fn domain(service: &Service) -> Result<String> {
        Ok(format!("gui/{}", service.home.metadata()?.uid()))
    }

    fn loaded(target: &str) -> bool {
        run("launchctl", &["print", target]).is_ok()
    }

    pub fn registered(service: &Service) -> bool {
        plist(service).is_ok_and(|p| p.exists())
    }

    pub fn register(service: &Service, arguments: &[String]) -> Result<()> {
        let command: String = std::iter::once(utf8(&service.binary)?)
            .chain(arguments.iter().map(String::as_str))
            .map(|a| format!("    <string>{}</string>\n", xml(a)))
            .collect();
        let path = plist(service)?;
        std::fs::create_dir_all(path.parent().unwrap())?;
        let contents = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{}</string>
  <key>AssociatedBundleIdentifiers</key>
  <string>com.github.tiltcamp.portable.desktop</string>
  <key>ProgramArguments</key>
  <array>
{command}  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key>
    <false/>
  </dict>
</dict>
</plist>
"#,
            xml(&service.label)
        );
        // macOS notifies the user of each new file here, so an upgrade keeps it.
        if std::fs::read_to_string(&path).ok().as_ref() != Some(&contents) {
            std::fs::write(&path, contents)?;
        }
        run("launchctl", &["bootstrap", &domain(service)?, utf8(&path)?])
    }

    pub fn stop(service: &Service) -> Result<()> {
        let target = format!("{}/{}", domain(service)?, service.label);
        if loaded(&target) {
            run("launchctl", &["bootout", &target])?;
            // Registering again fails until the old one is fully gone.
            let deadline = Instant::now() + Duration::from_secs(10);
            while loaded(&target) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        Ok(())
    }

    pub fn unregister(service: &Service) -> Result<()> {
        stop(service)?;
        Ok(std::fs::remove_file(plist(service)?)?)
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;

    fn unit(service: &Service) -> Result<PathBuf> {
        let config = dirs::config_dir().context("no user configuration directory")?;
        Ok(config
            .join("systemd/user")
            .join(format!("{}.service", service.label)))
    }

    pub fn registered(service: &Service) -> bool {
        unit(service).is_ok_and(|p| p.exists())
    }

    /// systemd expands `%` and `$`, and unquotes like a shell.
    fn quote(argument: &str) -> String {
        let escaped = argument
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('%', "%%")
            .replace('$', "$$");
        format!("\"{escaped}\"")
    }

    pub fn register(service: &Service, arguments: &[String]) -> Result<()> {
        let command: Vec<_> = std::iter::once(utf8(&service.binary)?)
            .chain(arguments.iter().map(String::as_str))
            .map(quote)
            .collect();
        let path = unit(service)?;
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(
            &path,
            format!(
                "[Unit]\nDescription=Portable, memory shared by your AI apps\n\n\
                 [Service]\nExecStart={}\nRestart=on-failure\nRestartSec=5\n\
                 NoNewPrivileges=true\n\n[Install]\nWantedBy=default.target\n",
                command.join(" ")
            ),
        )?;
        run("systemctl", &["--user", "daemon-reload"])
            .context("this needs systemd; without it, start `portable serve` your own way")?;
        run("systemctl", &["--user", "enable", "--now", &service.label])
    }

    pub use self::unregister as stop;

    pub fn unregister(service: &Service) -> Result<()> {
        run("systemctl", &["--user", "disable", "--now", &service.label])?;
        std::fs::remove_file(unit(service)?)?;
        run("systemctl", &["--user", "daemon-reload"])
    }
}

#[cfg(windows)]
mod platform {
    use super::*;

    pub fn registered(service: &Service) -> bool {
        run("schtasks", &["/Query", "/TN", &service.label]).is_ok()
    }

    pub fn register(service: &Service, arguments: &[String]) -> Result<()> {
        let whoami = Command::new("whoami")
            .output()
            .context("finding the current user")?;
        let user = xml(String::from_utf8(whoami.stdout)?.trim());
        let arguments: Vec<_> = arguments.iter().map(|a| format!("\"{a}\"")).collect();
        // Limits and power rules are off by default for a server that must stay up.
        let task = format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Portable, memory shared by your AI apps</Description></RegistrationInfo>
  <Triggers><LogonTrigger><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author">
    <UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel>
  </Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <RestartOnFailure><Interval>PT1M</Interval><Count>255</Count></RestartOnFailure>
  </Settings>
  <Actions Context="Author"><Exec>
    <Command>{}</Command><Arguments>{}</Arguments>
  </Exec></Actions>
</Task>
"#,
            xml(utf8(&service.binary)?),
            xml(&arguments.join(" ")),
        );
        let file = service.home.join("task.xml");
        let utf16: Vec<u8> = std::iter::once(0xfeff)
            .chain(task.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        std::fs::write(&file, utf16)?;
        let created = run(
            "schtasks",
            &["/Create", "/F", "/TN", &service.label, "/XML", utf8(&file)?],
        );
        let _ = std::fs::remove_file(&file);
        created?;
        run("schtasks", &["/Run", "/TN", &service.label])
    }

    pub use self::unregister as stop;

    pub fn unregister(service: &Service) -> Result<()> {
        // Windows can ignore a request to stop a task that has only just
        // started, and the process outlives the request by a moment. Its lock
        // on the data directory is what says it is really gone.
        let deadline = Instant::now() + Duration::from_secs(15);
        while runtime::lock(&service.home).is_err() {
            if Instant::now() > deadline {
                bail!("the running server did not stop");
            }
            let _ = run("schtasks", &["/End", "/TN", &service.label]);
            std::thread::sleep(Duration::from_millis(100));
        }
        run("schtasks", &["/Delete", "/F", "/TN", &service.label])?;
        Ok(())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod platform {
    use super::*;

    pub fn registered(_: &Service) -> bool {
        false
    }
    pub fn register(_: &Service, _: &[String]) -> Result<()> {
        bail!("background services aren't supported on this system; use `portable serve`")
    }
    pub use self::unregister as stop;

    pub fn unregister(_: &Service) -> Result<()> {
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::{io::Write, os::windows::process::CommandExt, path::Path, process::Command};

    const RESULT: &str = "PORTABLE_TEST_DETACH_RESULT";

    /// Runs itself again in a real console window, as Task Scheduler would.
    #[test]
    fn output_after_detaching_never_lands_in_a_file() {
        let Some(result) = std::env::var_os(RESULT) else {
            let dir = tempfile::tempdir().unwrap();
            let result = dir.path().join("result");
            let name = "service::tests::output_after_detaching_never_lands_in_a_file";
            let exe = std::env::current_exe().unwrap();
            // `start` needs its window title quoted, which `args` wouldn't do.
            Command::new("cmd")
                .raw_arg(format!(
                    "/C start \"test\" /WAIT \"{}\" --exact {name} --nocapture",
                    exe.display()
                ))
                .env(RESULT, &result)
                .status()
                .unwrap();
            assert_eq!(std::fs::read_to_string(&result).unwrap(), "clean");
            return;
        };
        super::detach_console().unwrap();
        // Enough files to pick up any handle number that was just freed.
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<_> = (0..64).map(|n| dir.path().join(n.to_string())).collect();
        let files: Vec<_> = paths
            .iter()
            .map(|p| std::fs::File::create(p).unwrap())
            .collect();
        let _ = std::io::stdout().write_all(b"rust stdout\n");
        let _ = std::io::stderr().write_all(b"rust stderr\n");
        for fd in [1, 2] {
            // SAFETY: writes four bytes from a static string.
            unsafe { libc::write(fd, c"C io".as_ptr().cast(), 4) };
        }
        drop(files);
        let dirty: Vec<_> = paths
            .iter()
            .filter_map(|p| std::fs::read_to_string(p).ok())
            .filter(|t| !t.is_empty())
            .collect();
        let verdict = if dirty.is_empty() {
            "clean".into()
        } else {
            format!("{dirty:?}")
        };
        std::fs::write(Path::new(&result), verdict).unwrap();
    }
}

#[cfg(test)]
mod upgrade_tests {
    use super::*;

    #[test]
    fn going_back_restores_the_program_and_the_whole_database() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let service = Service::new(home).unwrap();
        let write = |file: &str, text: &str| std::fs::write(home.join(file), text).unwrap();
        let read = |file: &str| std::fs::read_to_string(home.join(file)).ok();
        let program = format!("bin/portable{}", std::env::consts::EXE_SUFFIX);
        std::fs::create_dir(home.join("bin")).unwrap();
        write(&program, "old program");
        write("portable.db", "old data");
        write("portable.db-wal", "old log");
        service.save().unwrap();

        write(&program, "new program");
        write("portable.db", "new data");
        std::fs::remove_file(home.join("portable.db-wal")).unwrap();
        write("portable.db-shm", "new index");
        service.restore().unwrap();
        assert_eq!(read(&program).as_deref(), Some("old program"));
        assert_eq!(read("portable.db").as_deref(), Some("old data"));
        assert_eq!(read("portable.db-wal").as_deref(), Some("old log"));
        assert_eq!(read("portable.db-shm"), None);

        // Without a complete copy, what is there now is left alone.
        service.forget_saved();
        write("portable.db", "current");
        service.restore().unwrap();
        assert_eq!(read("portable.db").as_deref(), Some("current"));
    }
}
