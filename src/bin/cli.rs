use clap::Parser;
use codex_cli_proxy::{Config, updater};

#[derive(Parser)]
#[command(version, about = "Expose local Codex CLI as an Anthropic Messages API")]
struct Cli {
    #[command(flatten)]
    config: Config,
    #[arg(long, conflicts_with = "check_update")]
    update: bool,
    #[arg(long)]
    check_update: bool,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    if cli.update || cli.check_update {
        return updater::cli(cli.update);
    }
    codex_cli_proxy::run(cli.config)
}
