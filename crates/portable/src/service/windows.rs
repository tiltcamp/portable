//! Task Scheduler, on Windows.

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
    while home::lock(&service.home).is_err() {
        if Instant::now() > deadline {
            bail!("the running server did not stop");
        }
        let _ = run("schtasks", &["/End", "/TN", &service.label]);
        std::thread::sleep(Duration::from_millis(100));
    }
    run("schtasks", &["/Delete", "/F", "/TN", &service.label])?;
    Ok(())
}
