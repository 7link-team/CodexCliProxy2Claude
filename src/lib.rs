use anyhow::{Context, Result, bail};
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::{
    net::{IpAddr, SocketAddr},
    path::PathBuf,
};
use uuid::Uuid;

pub mod metrics;
mod model_catalog;
mod proxy;
#[cfg(feature = "desktop")]
pub mod service;
pub mod updater;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Parser)]
#[command(version, about = "Expose local Codex CLI as an Anthropic Messages API")]
pub struct Config {
    #[arg(long, default_value = "127.0.0.1")]
    pub host: IpAddr,
    #[arg(long, default_value_t = 8787)]
    pub port: u16,
    #[arg(long, env = "CODEX_PROXY_KEY")]
    pub key: Option<String>,
    #[arg(long, default_value = "codex")]
    pub codex: PathBuf,
    #[arg(long)]
    pub model: Option<String>,
    #[arg(long, default_value_t = 4)]
    pub concurrency: usize,
    #[arg(long, default_value_t = 600)]
    pub timeout: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".parse().unwrap(),
            port: 8787,
            key: Some(random_key()),
            codex: "codex".into(),
            model: None,
            concurrency: 4,
            timeout: 600,
        }
    }
}

pub fn random_key() -> String {
    format!("cp-{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

pub fn data_dir() -> Result<PathBuf> {
    let path = dirs::data_local_dir()
        .context("Cannot find user data directory")?
        .join("CodexCliProxy2Claude");
    std::fs::create_dir_all(&path)?;
    Ok(path)
}

pub fn config_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("config.json"))
}

pub fn load_config() -> Result<Config> {
    let path = config_path()?;
    if path.exists() {
        Ok(serde_json::from_slice(&std::fs::read(path)?)?)
    } else {
        Ok(Config::default())
    }
}

pub fn save_config(config: &Config) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(data_dir()?)?;
    serde_json::to_writer_pretty(&mut file, config)?;
    file.persist(config_path()?)?;
    Ok(())
}

impl Config {
    pub fn validate(&mut self) -> Result<()> {
        if self.concurrency == 0 || self.timeout == 0 {
            bail!("concurrency and timeout must be positive");
        }
        let key = self.key.get_or_insert_with(random_key);
        if key.trim().is_empty() || key.bytes().any(|b| !(33..=126).contains(&b)) {
            bail!("API key must contain visible ASCII characters");
        }
        self.codex = which::which(&self.codex).context("Could not locate Codex CLI")?;
        Ok(())
    }

    pub fn address(&self) -> SocketAddr {
        SocketAddr::new(self.host, self.port)
    }

    pub fn url(&self) -> String {
        let host = if self.host.is_unspecified() {
            "127.0.0.1".parse().unwrap()
        } else {
            self.host
        };
        format!("http://{}", SocketAddr::new(host, self.port))
    }
}

pub fn run(config: Config) -> Result<()> {
    run_with_output(config, true)
}
pub fn run_service(config: Config) -> Result<()> {
    run_with_output(config, false)
}
fn run_with_output(mut config: Config, print_connection: bool) -> Result<()> {
    config.validate()?;
    tokio::runtime::Runtime::new()?.block_on(proxy::serve(config, print_connection))
}
