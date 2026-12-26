use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{ChildStdout, Command},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Model {
    pub(crate) id: String,
    pub(crate) model: String,
    pub(crate) display_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    data: Vec<Model>,
    next_cursor: Option<String>,
}

async fn response(lines: &mut Lines<BufReader<ChildStdout>>, id: u64) -> Result<Value> {
    while let Some(line) = lines.next_line().await? {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if message["id"].as_u64() == Some(id) {
            return message
                .get("result")
                .cloned()
                .context("Codex model catalog request failed");
        }
    }
    anyhow::bail!("Codex app-server closed before returning the model catalog")
}

pub(crate) async fn discover(executable: &Path) -> Result<Vec<Model>> {
    tokio::time::timeout(Duration::from_secs(15), discover_inner(executable))
        .await
        .context("Codex model catalog request timed out")?
}

async fn discover_inner(executable: &Path) -> Result<Vec<Model>> {
    let mut command = Command::new(executable);
    command
        .args(["app-server", "--listen", "stdio://"])
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    let mut child = command
        .spawn()
        .context("Failed to launch Codex app-server")?;
    let mut input = child.stdin.take().context("Codex stdin unavailable")?;
    let output = child.stdout.take().context("Codex stdout unavailable")?;
    let mut lines = BufReader::new(output).lines();
    let initialize = json!({
        "id": 1, "method": "initialize",
        "params": {"clientInfo": {"name": "codex-proxy", "version": env!("CARGO_PKG_VERSION")}}
    });
    input
        .write_all(format!("{initialize}\n").as_bytes())
        .await?;
    response(&mut lines, 1).await?;
    input.write_all(b"{\"method\":\"initialized\"}\n").await?;

    let mut models = Vec::new();
    let mut cursors = std::collections::HashSet::new();
    let mut cursor = None;
    for id in 2..=101 {
        let mut params = json!({"limit": 100, "includeHidden": false});
        if let Some(cursor) = &cursor {
            params["cursor"] = json!(cursor);
        }
        let request = json!({"id": id, "method": "model/list", "params": params});
        input.write_all(format!("{request}\n").as_bytes()).await?;
        let page: Page = serde_json::from_value(response(&mut lines, id).await?)
            .context("Invalid Codex model catalog response")?;
        models.extend(page.data);
        let Some(next) = page.next_cursor else {
            return Ok(models);
        };
        ensure!(
            cursors.insert(next.clone()),
            "Codex model catalog repeated a cursor"
        );
        cursor = Some(next);
    }
    anyhow::bail!("Codex model catalog exceeded the page limit")
}
