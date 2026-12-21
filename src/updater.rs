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

fn select_update(
    release: Release,
    binary: &str,
    current: &Version,
) -> Result<Option<AvailableUpdate>> {
    let version = Version::parse(release.tag_name.trim_start_matches('v'))?;
    if release.draft || release.prerelease || !version.pre.is_empty() || version <= *current {
        return Ok(None);
    }
    let name = asset_name(binary);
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
    let mut file = tempfile::NamedTempFile::new()?;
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
    self_replace::self_replace(file.path()).context("Replace current executable")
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
