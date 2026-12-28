//! systemd, on Linux.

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
