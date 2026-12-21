use anyhow::{Context, Result, ensure};
use reqwest::blocking::Client;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{io::Write, time::Duration};

const REPOSITORY: &str = match option_env!("CODEX_PROXY_RELEASE_REPOSITORY") {
    Some(repository) => repository,
    None => "7link-team/CodexCliProxy2Claude",
};

#[derive(Clone, Debug)]
pub struct AvailableUpdate {
    pub version: Version,
    binary: String,
    checksum: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

fn client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("codex-proxy/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(120))
        .https_only(true)
        .build()?)
}

fn asset_name(binary: &str) -> String {
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    format!("{binary}-{}{suffix}", env!("CODEX_PROXY_TARGET"))
}

fn installed_package() -> Option<&'static str> {
    let exe = std::env::current_exe().ok()?;
    #[cfg(target_os = "linux")]
    if exe.parent() == Some(std::path::Path::new("/usr/bin"))
        && std::process::Command::new("dpkg-query")
            .args(["-W", "codex-cli-proxy"])
            .output()
            .is_ok_and(|result| result.status.success())
    {
        return Some("deb");
    }
    #[cfg(target_os = "macos")]
    if exe
        .ancestors()
        .any(|path| path.extension().is_some_and(|ext| ext == "app"))
    {
        return Some("dmg");
    }
    let _ = exe;
    None
}

fn select_update(
    release: Release,
    binary: &str,
    current: &Version,
) -> Result<Option<AvailableUpdate>> {
    let version = Version::parse(release.tag_name.trim_start_matches('v'))?;
    if release.draft || release.prerelease || !version.pre.is_empty() || version <= *current {
        return Ok(None);
    }
    let name = if let Some(extension) = installed_package() {
        format!("codex-proxy-{}.{}", env!("CODEX_PROXY_TARGET"), extension)
    } else {
        asset_name(binary)
    };
    let find = |name: &str| -> Result<String> {
        let asset = release
            .assets
            .iter()
            .find(|asset| asset.name == name)
            .with_context(|| format!("Release asset missing: {name}"))?;
        let expected = format!(
            "https://github.com/{REPOSITORY}/releases/download/{}/{}",
            release.tag_name, name
        );
        ensure!(
            asset.browser_download_url == expected,
            "Unexpected download URL"
        );
        Ok(asset.browser_download_url.clone())
    };
    Ok(Some(AvailableUpdate {
        version,
        binary: find(&name)?,
        checksum: find(&format!("{name}.sha256"))?,
    }))
}

pub fn check(binary: &str) -> Result<Option<AvailableUpdate>> {
    let url = format!("https://api.github.com/repos/{REPOSITORY}/releases/latest");
    let response = client()?.get(url).send()?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let release = response.error_for_status()?.json::<Release>()?;
    select_update(release, binary, &Version::parse(env!("CARGO_PKG_VERSION"))?)
}

pub fn download(update: &AvailableUpdate) -> Result<tempfile::NamedTempFile> {
    let client = client()?;
    let checksum = client
        .get(&update.checksum)
        .send()?
        .error_for_status()?
        .text()?;
    let expected = checksum
        .split_whitespace()
        .next()
        .context("Missing SHA-256 checksum")?;
    ensure!(
        expected.len() == 64 && expected.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid SHA-256 checksum"
    );
    let mut response = client.get(&update.binary).send()?.error_for_status()?;
    let suffix = if update.binary.ends_with(".deb") {
        ".deb"
    } else if update.binary.ends_with(".dmg") {
        ".dmg"
    } else {
        ""
    };
    let mut file = tempfile::Builder::new().suffix(suffix).tempfile()?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut bytes = 0u64;
    loop {
        let length = std::io::Read::read(&mut response, &mut buffer)?;
        if length == 0 {
            break;
        }
        bytes += length as u64;
        ensure!(bytes <= 256 * 1024 * 1024, "Update is too large");
        file.write_all(&buffer[..length])?;
        hasher.update(&buffer[..length]);
    }
    file.as_file().sync_all()?;
    ensure!(
        bytes > 0 && format!("{:x}", hasher.finalize()).eq_ignore_ascii_case(expected),
        "Update SHA-256 mismatch"
    );
    Ok(file)
}

pub fn install(file: &tempfile::NamedTempFile) -> Result<()> {
    #[cfg(target_os = "linux")]
    if installed_package() == Some("deb") {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(file.path(), std::fs::Permissions::from_mode(0o644))?;
        let status = std::process::Command::new("pkexec")
            .args(["/usr/bin/apt-get", "install", "-y"])
            .arg(file.path())
            .status()?;
        ensure!(status.success(), "Package installation failed");
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    if installed_package() == Some("dmg") {
        return install_app_bundle(file.path());
    }
    self_replace::self_replace(file.path()).context("Replace current executable")
}

#[cfg(target_os = "macos")]
fn install_app_bundle(image: &std::path::Path) -> Result<()> {
    use std::process::Command;
    let exe = std::env::current_exe()?;
    let app = exe
        .ancestors()
        .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .context("Application bundle not found")?;
    let mount = tempfile::tempdir()?;
    let status = Command::new("hdiutil")
        .args(["attach", "-readonly", "-nobrowse", "-mountpoint"])
        .arg(mount.path())
        .arg(image)
        .status()?;
    ensure!(status.success(), "Mount update image failed");
    let result = (|| -> Result<()> {
        let stage = tempfile::tempdir_in(app.parent().context("Application directory not found")?)?;
        let fresh = stage.path().join("new.app");
        let old = stage.path().join("old.app");
        ensure!(
            Command::new("ditto")
                .arg(mount.path().join("Codex Proxy.app"))
                .arg(&fresh)
                .status()?
                .success(),
            "Copy application failed"
        );
        ensure!(
            fresh.join("Contents/MacOS/codex-proxy-desktop").is_file(),
            "Incomplete application bundle"
        );
        std::fs::rename(app, &old)?;
        if let Err(err) = std::fs::rename(&fresh, app) {
            if let Err(rollback) = std::fs::rename(&old, app) {
                let recovery = stage.keep();
                return Err(anyhow::anyhow!(
                    "Update failed: {err}; rollback failed: {rollback}; backup in {}",
                    recovery.display()
                ));
            }
            return Err(err.into());
        }
        Ok(())
    })();
    let _ = Command::new("hdiutil")
        .arg("detach")
        .arg(mount.path())
        .status();
    result
}

pub fn cli(install_update: bool) -> Result<()> {
    let Some(update) = check("codex-proxy")? else {
        println!("Codex Proxy {} is up to date", env!("CARGO_PKG_VERSION"));
        return Ok(());
    };
    println!("Update available: {}", update.version);
    if install_update {
        let file = download(&update)?;
        install(&file)?;
        println!("Updated to {}. Run codex-proxy again.", update.version);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, prerelease: bool) -> Release {
        let name = asset_name("codex-proxy");
        let assets = [name.clone(), format!("{name}.sha256")]
            .into_iter()
            .map(|name| Asset {
                browser_download_url: format!(
                    "https://github.com/{REPOSITORY}/releases/download/{tag}/{name}"
                ),
                name,
            })
            .collect();
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease,
            assets,
        }
    }

    #[test]
    fn selects_new_stable_platform_asset() {
        let current = Version::parse("0.2.0").unwrap();
        let update = select_update(release("v0.2.1", false), "codex-proxy", &current)
            .unwrap()
            .unwrap();
        assert_eq!(update.version, Version::parse("0.2.1").unwrap());
        assert!(update.binary.ends_with(&asset_name("codex-proxy")));
    }

    #[test]
    fn ignores_older_equal_and_prerelease_versions() {
        let current = Version::parse("0.2.0").unwrap();
        for (tag, prerelease) in [
            ("v0.1.9", false),
            ("v0.2.0", false),
            ("v0.3.0-beta.1", true),
        ] {
            assert!(
                select_update(release(tag, prerelease), "codex-proxy", &current)
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[test]
    fn rejects_missing_or_untrusted_assets() {
        let current = Version::parse("0.2.0").unwrap();
        let mut next = release("v0.2.1", false);
        next.assets[0].browser_download_url = "https://example.com/update.exe".into();
        assert!(select_update(next, "codex-proxy", &current).is_err());
        let mut next = release("v0.2.1", false);
        next.assets.pop();
        assert!(select_update(next, "codex-proxy", &current).is_err());
    }
}
