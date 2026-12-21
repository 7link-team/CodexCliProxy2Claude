use anyhow::{Context, Result, bail};
#[cfg(not(windows))]
use std::path::PathBuf;
use std::process::Command;

#[cfg(windows)]
const NAME: &str = "CodexCliProxy2Claude";

fn command(program: &str, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let output = cmd.output().with_context(|| format!("Launch {program}"))?;
    if !output.status.success() {
        bail!(
            "{}: {}",
            program,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Missing,
    Stopped,
    Running,
}

#[cfg(windows)]
fn powershell(script: &str) -> Result<String> {
    command(
        "powershell.exe",
        &["-NoProfile", "-NonInteractive", "-Command", script],
    )
}

#[cfg(windows)]
pub fn install() -> Result<()> {
    let exe = std::env::current_exe()?
        .display()
        .to_string()
        .replace("'", "''");
    powershell(&format!(
        "$ErrorActionPreference='Stop'; $a=New-ScheduledTaskAction -Execute '{exe}' -Argument '--serve'; $t=New-ScheduledTaskTrigger -AtLogOn -User ([System.Security.Principal.WindowsIdentity]::GetCurrent().Name); $s=New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries; Register-ScheduledTask -TaskName '{NAME}' -Action $a -Trigger $t -Settings $s -Force | Out-Null"
    ))?;
    Ok(())
}

#[cfg(windows)]
pub fn status() -> Result<Status> {
    let value = powershell(&format!(
        "$t=Get-ScheduledTask -TaskName '{NAME}' -ErrorAction SilentlyContinue; if ($t) {{ $t.State.ToString() }} else {{ 'Missing' }}"
    ))?;
    Ok(match value.as_str() {
        "Missing" => Status::Missing,
        "Running" => Status::Running,
        _ => Status::Stopped,
    })
}

#[cfg(windows)]
pub fn start() -> Result<()> {
    powershell(&format!(
        "$ErrorActionPreference='Stop'; Start-ScheduledTask -TaskName '{NAME}'"
    ))?;
    Ok(())
}

#[cfg(windows)]
pub fn stop() -> Result<()> {
    powershell(&format!(
        "$ErrorActionPreference='Stop'; Stop-ScheduledTask -TaskName '{NAME}'"
    ))?;
    Ok(())
}

#[cfg(windows)]
pub fn uninstall() -> Result<()> {
    if status()? == Status::Running {
        stop()?;
    }
    powershell(&format!(
        "$ErrorActionPreference='Stop'; Unregister-ScheduledTask -TaskName '{NAME}' -Confirm:$false"
    ))?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn unit() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .context("No configuration directory")?
        .join("systemd/user/codex-cli-proxy.service"))
}

#[cfg(target_os = "linux")]
pub fn install() -> Result<()> {
    let file = unit()?;
    std::fs::create_dir_all(file.parent().unwrap())?;
    let exe = std::env::current_exe()?
        .display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
        .replace('$', "$$");
    std::fs::write(
        file,
        format!(
            "[Unit]\nDescription=Codex CLI Proxy\n[Service]\nExecStart=\"{exe}\" --serve\nRestart=on-failure\n[Install]\nWantedBy=default.target\n"
        ),
    )?;
    command("systemctl", &["--user", "daemon-reload"])?;
    command(
        "systemctl",
        &["--user", "enable", "codex-cli-proxy.service"],
    )?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn status() -> Result<Status> {
    if !unit()?.exists() {
        return Ok(Status::Missing);
    }
    Ok(
        if command(
            "systemctl",
            &["--user", "is-active", "codex-cli-proxy.service"],
        )
        .is_ok()
        {
            Status::Running
        } else {
            Status::Stopped
        },
    )
}

#[cfg(target_os = "linux")]
pub fn start() -> Result<()> {
    command("systemctl", &["--user", "start", "codex-cli-proxy.service"])?;
    Ok(())
}
#[cfg(target_os = "linux")]
pub fn stop() -> Result<()> {
    command("systemctl", &["--user", "stop", "codex-cli-proxy.service"])?;
    Ok(())
}
#[cfg(target_os = "linux")]
pub fn uninstall() -> Result<()> {
    command(
        "systemctl",
        &["--user", "disable", "--now", "codex-cli-proxy.service"],
    )?;
    std::fs::remove_file(unit()?)?;
    command("systemctl", &["--user", "daemon-reload"])?;
    Ok(())
}

#[cfg(target_os = "macos")]
const LABEL: &str = "com.codexcliproxy.claude";
#[cfg(target_os = "macos")]
fn plist() -> Result<PathBuf> {
    Ok(dirs::home_dir()
        .context("No home directory")?
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist")))
}
#[cfg(target_os = "macos")]
fn domain() -> Result<String> {
    Ok(format!("gui/{}", command("id", &["-u"])?))
}
#[cfg(target_os = "macos")]
fn target() -> Result<String> {
    Ok(format!("{}/{LABEL}", domain()?))
}
#[cfg(target_os = "macos")]
pub fn install() -> Result<()> {
    let path = plist()?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    let exe = std::env::current_exe()?
        .display()
        .to_string()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    std::fs::write(
        &path,
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>Label</key><string>{LABEL}</string><key>ProgramArguments</key><array><string>{exe}</string><string>--serve</string></array><key>RunAtLoad</key><true/></dict></plist>"#
        ),
    )?;
    command(
        "launchctl",
        &[
            "bootstrap",
            &domain()?,
            path.to_str().context("Invalid plist path")?,
        ],
    )?;
    Ok(())
}
#[cfg(target_os = "macos")]
pub fn status() -> Result<Status> {
    if !plist()?.exists() {
        return Ok(Status::Missing);
    }
    Ok(
        if command("launchctl", &["print", &target()?]).is_ok_and(|s| s.contains("state = running"))
        {
            Status::Running
        } else {
            Status::Stopped
        },
    )
}
#[cfg(target_os = "macos")]
pub fn start() -> Result<()> {
    if command("launchctl", &["print", &target()?]).is_err() {
        command(
            "launchctl",
            &[
                "bootstrap",
                &domain()?,
                plist()?.to_str().context("Invalid plist path")?,
            ],
        )?;
    }
    command("launchctl", &["kickstart", &target()?])?;
    Ok(())
}
#[cfg(target_os = "macos")]
pub fn stop() -> Result<()> {
    command("launchctl", &["bootout", &target()?])?;
    Ok(())
}
#[cfg(target_os = "macos")]
pub fn uninstall() -> Result<()> {
    if command("launchctl", &["print", &target()?]).is_ok() {
        stop()?;
    }
    std::fs::remove_file(plist()?)?;
    Ok(())
}
