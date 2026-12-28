//! launchd, on macOS.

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
