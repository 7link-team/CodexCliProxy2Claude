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

/// Drain accepted HTTP requests and wait for the user service to release its executable.
pub fn stop_for_update() -> Result<bool> {
    if status()? != Status::Running {
        return Ok(true);
    }
    let config = crate::load_config()?;
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(3))
        .build()?;
    let key = config.key.as_deref().context("Missing API key")?;
    let metrics = client
        .get(format!("{}/metrics", config.url()))
        .header("x-api-key", key)
        .send()?
        .error_for_status()?
        .json::<crate::metrics::MetricsSnapshot>()?;
    if metrics.active > 0 {
        return Ok(false);
    }
    let token = std::fs::read_to_string(crate::data_dir()?.join("service-control-token")).ok();
    if let Some(token) = token {
        let response = client
            .post(format!("{}/internal/shutdown", config.url()))
            .header("x-proxy-control-token", token)
            .send()?;
        if response.status() != reqwest::StatusCode::NOT_FOUND {
            response.error_for_status()?;
            let deadline = std::time::Instant::now()
                + std::time::Duration::from_secs(config.timeout.saturating_add(30));
            while status()? == Status::Running {
                if std::time::Instant::now() >= deadline {
                    bail!("Timed out waiting for active requests to drain");
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            return Ok(true);
        }
    }
    // Compatibility with releases predating graceful shutdown.
    stop()?;
    Ok(true)
}

/// Task Scheduler can report Ready before the old listener has fully released its port.
pub fn start_after_update() -> Result<()> {
    let config = crate::load_config()?;
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(1))
        .build()?;
    let url = format!("{}/health", config.url());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        if status()? != Status::Running {
            start()?;
        }
        for _ in 0..10 {
            if client
                .get(&url)
                .send()
                .is_ok_and(|response| response.status().is_success())
            {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        if std::time::Instant::now() >= deadline {
            bail!("Updated service did not become healthy");
        }
    }
}

/// Register the desktop UI for the current user's login.
#[cfg(windows)]
pub fn set_desktop_autostart(enabled: bool) -> Result<()> {
    let exe = std::env::current_exe()?
        .display()
        .to_string()
        .replace("'", "''");
    let script = if enabled {
        format!(
            r#"$ErrorActionPreference='Stop'; New-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'CodexProxyDesktop' -Value ('"'+ '{exe}' + '"') -PropertyType String -Force | Out-Null"#
        )
    } else {
        r#"Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'CodexProxyDesktop' -ErrorAction SilentlyContinue"#.to_string()
    };
    powershell(&script)?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn set_desktop_autostart(enabled: bool) -> Result<()> {
    let path = dirs::config_dir()
        .context("No configuration directory")?
        .join("autostart/codex-proxy.desktop");
    if enabled {
        std::fs::create_dir_all(path.parent().unwrap())?;
        let exe = std::env::current_exe()?
            .display()
            .to_string()
            .replace(char::from(92), &char::from(92).to_string().repeat(2))
            .replace(
                char::from(34),
                &format!("{}{}", char::from(92), char::from(34)),
            )
            .replace('%', "%%");
        std::fs::write(
            &path,
            format!(
                "[Desktop Entry]\nType=Application\nName=Codex Proxy\nExec=\"{exe}\"\nTerminal=false\n"
            ),
        )?;
    } else if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn set_desktop_autostart(enabled: bool) -> Result<()> {
    let path = dirs::home_dir()
        .context("No home directory")?
        .join("Library/LaunchAgents/com.codexcliproxy.desktop.plist");
    if enabled {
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
<plist version="1.0"><dict><key>Label</key><string>com.codexcliproxy.desktop</string><key>ProgramArguments</key><array><string>{exe}</string></array><key>RunAtLoad</key><true/></dict></plist>"#
            ),
        )?;
    } else if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

/// Save new proxy settings. An unchanged configuration never interrupts the listener.
pub fn apply_config(config: &crate::Config) -> Result<()> {
    let previous = crate::load_config()?;
    if &previous == config {
        return Ok(());
    }
    if status()? != Status::Running {
        return crate::save_config(config);
    }
    while !stop_for_update()? {
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let result = crate::save_config(config).and_then(|_| start_after_update());
    if let Err(err) = result {
        #[cfg(target_os = "linux")]
        stop()?;
        #[cfg(not(target_os = "linux"))]
        if status()? == Status::Running {
            stop()?;
        }
        crate::save_config(&previous)?;
        // Clear systemd's failed state and restart rate limit before recovery.
        #[cfg(target_os = "linux")]
        command("systemctl", &["--user", "reset-failed", "codex-cli-proxy.service"])?;
        start_after_update().context("Restore previous service configuration")?;
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod regression_tests {
    use super::*;

    #[test]
    #[ignore = "Requires a registered, running service on a disposable CI runner"]
    fn configuration_lifecycle() -> Result<()> {
        ensure_ci()?;
        anyhow::ensure!(status()? == Status::Running, "Service must be running");
        let original = crate::load_config()?;
        let token_path = crate::data_dir()?.join("service-control-token");
        let initial_token = std::fs::read_to_string(&token_path)?;

        apply_config(&original)?;
        assert_eq!(std::fs::read_to_string(&token_path)?, initial_token);
        assert!(crate::load_config()? == original);
        assert!(status()? == Status::Running);

        let mut changed = original.clone();
        changed.concurrency += 1;
        apply_config(&changed)?;
        let changed_token = std::fs::read_to_string(&token_path)?;
        assert_ne!(changed_token, initial_token);
        assert!(crate::load_config()? == changed);
        assert!(status()? == Status::Running);

        let mut invalid = changed.clone();
        invalid.codex = tempfile::tempdir()?.path().join("missing-codex");
        assert!(apply_config(&invalid).is_err());
        assert!(crate::load_config()? == changed);
        assert!(status()? == Status::Running);
        assert_ne!(std::fs::read_to_string(&token_path)?, changed_token);

        apply_config(&original)?;
        assert!(crate::load_config()? == original);
        Ok(())
    }

    fn ensure_ci() -> Result<()> {
        anyhow::ensure!(
            std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true"),
            "This test requires a disposable GitHub Actions runner"
        );
        Ok(())
    }
}
