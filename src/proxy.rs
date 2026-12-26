use crate::{Config, metrics::MetricsSnapshot, model_catalog};
use anyhow::{Context, Result, bail};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode},
    response::{
        IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{
    convert::Infallible,
    sync::Arc,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::{
    io::AsyncWriteExt,
    process::Command,
    sync::{Mutex, Semaphore, watch},
};
use uuid::Uuid;

struct App {
    config: Config,
    slots: Semaphore,
    catalog: Mutex<Option<(Instant, Arc<[model_catalog::Model]>)>>,
    metrics: watch::Sender<MetricsSnapshot>,
    shutdown: watch::Sender<bool>,
    control_token: Option<String>,
}

pub async fn serve(config: Config, print_connection: bool) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(config.address()).await?;
    let mut config = config;
    config.port = listener.local_addr()?.port();
    if print_connection {
        println!("Listening: {}", listener.local_addr()?);
        println!("ANTHROPIC_BASE_URL={}", config.url());
        println!(
            "ANTHROPIC_AUTH_TOKEN={}",
            config.key.as_deref().unwrap_or_default()
        );
        println!("Codex CLI: {}", config.codex.display());
    }
    let control_token = if print_connection {
        None
    } else {
        let token = crate::random_key();
        let mut file = tempfile::NamedTempFile::new_in(crate::data_dir()?)?;
        std::io::Write::write_all(&mut file, token.as_bytes())?;
        file.persist(crate::data_dir()?.join("service-control-token"))?;
        Some(token)
    };
    let state = Arc::new(App {
        slots: Semaphore::new(config.concurrency),
        catalog: Mutex::new(None),
        config,
        metrics: watch::channel(MetricsSnapshot::default()).0,
        shutdown: watch::channel(false).0,
        control_token,
    });
    let mut shutdown = state.shutdown.subscribe();
    let shutdown_signal = state.shutdown.clone();
    let router = Router::new()
        .route(
            "/health",
            get(|| async { Json(json!({"status":"ok","service":"codex-cli-proxy","version":env!("CARGO_PKG_VERSION")})) }),
        )
        .route("/metrics", get(metrics))
        .route("/internal/shutdown", post(shutdown_service))
        .route("/metrics/stream", get(metrics_stream))
        .route("/v1/models", get(models))
        .route("/v1/models/{model_id}", get(get_model))
        .route("/v1/messages", post(messages))
        .route("/v1/messages/count_tokens", post(count_tokens))
        .layer(DefaultBodyLimit::max(32 * 1024 * 1024))
        .with_state(state);
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = shutdown.wait_for(|value| *value) => {},
            }
            shutdown_signal.send_replace(true);
        })
        .await?;
    Ok(())
}

fn error(status: StatusCode, kind: &str, message: impl ToString) -> Response {
    (
        status,
        Json(json!({"type":"error","error":{"type":kind,"message":message.to_string()}})),
    )
        .into_response()
}

fn authorized(state: &App, headers: &HeaderMap) -> bool {
    let key = state.config.key.as_deref().unwrap_or_default().as_bytes();
    let supplied = headers.get("x-api-key").map(|v| v.as_bytes()).or_else(|| {
        headers
            .get("authorization")
            .and_then(|v| v.as_bytes().strip_prefix(b"Bearer "))
    });
    supplied.is_some_and(|v| bool::from(v.ct_eq(key)))
}

fn auth_error() -> Response {
    error(
        StatusCode::UNAUTHORIZED,
        "authentication_error",
        "Invalid API key",
    )
}

async fn shutdown_service(State(state): State<Arc<App>>, headers: HeaderMap) -> Response {
    let Some(token) = state.control_token.as_ref() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let valid = headers
        .get("x-proxy-control-token")
        .is_some_and(|value| bool::from(value.as_bytes().ct_eq(token.as_bytes())));
    if !valid {
        return auth_error();
    }
    state.shutdown.send_replace(true);
    StatusCode::ACCEPTED.into_response()
}

async fn metrics(State(state): State<Arc<App>>, headers: HeaderMap) -> Response {
    if !authorized(&state, &headers) {
        return auth_error();
    }
    Json(state.metrics.borrow().clone()).into_response()
}

async fn metrics_stream(State(state): State<Arc<App>>, headers: HeaderMap) -> Response {
    if !authorized(&state, &headers) {
        return auth_error();
    }
    let mut metrics = state.metrics.subscribe();
    let mut shutdown = state.shutdown.subscribe();
    let stream = async_stream::stream! {
        if *shutdown.borrow() { return; }
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let initial = metrics.borrow_and_update().clone();
        yield Ok::<_, Infallible>(Event::default().json_data(initial).unwrap());
        loop {
            tokio::select! {
                _ = shutdown.changed() => break,
                result = metrics.changed() => {
                    if result.is_err() { break; }
                    let snapshot = metrics.borrow_and_update().clone();
                    yield Ok(Event::default().json_data(snapshot).unwrap());
                }
                _ = interval.tick() => {
                    let snapshot = metrics.borrow_and_update().clone();
                    yield Ok(Event::default().json_data(snapshot).unwrap());
                }
            }
        }
    };
    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(2)))
        .into_response()
}

struct ActiveRequest<'a> {
    metrics: &'a watch::Sender<MetricsSnapshot>,
    started: Instant,
    finished: bool,
}

impl<'a> ActiveRequest<'a> {
    fn new(metrics: &'a watch::Sender<MetricsSnapshot>, request: &Value) -> Self {
        let bytes = request.to_string().len() as u64;
        metrics.send_modify(|snapshot| {
            snapshot.total += 1;
            snapshot.active += 1;
            snapshot.input_bytes += bytes;
        });
        Self {
            metrics,
            started: Instant::now(),
            finished: false,
        }
    }

    fn complete(&mut self, response: &Value) {
        let bytes = response.to_string().len() as u64;
        let latency = self.started.elapsed().as_millis() as u64;
        self.metrics.send_modify(|snapshot| {
            snapshot.active -= 1;
            snapshot.completed += 1;
            snapshot.input_tokens += response["usage"]["input_tokens"].as_u64().unwrap_or(0);
            let output_tokens = response["usage"]["output_tokens"].as_u64().unwrap_or(0);
            snapshot.output_tokens += output_tokens;
            snapshot.output_bytes += bytes;
            snapshot.last_latency_ms = latency;
            snapshot.last_output_tokens = output_tokens;
            snapshot.total_latency_ms += latency;
            snapshot.average_latency_ms = snapshot.total_latency_ms / snapshot.completed;
        });
        self.finished = true;
    }
}

impl Drop for ActiveRequest<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.metrics.send_modify(|snapshot| {
                snapshot.active -= 1;
                snapshot.failed += 1;
            });
        }
    }
}

const CLAUDE_ALIASES: &[&str] = &[
    "claude-sonnet-4-6",
    "claude-opus-4-6",
    "claude-haiku-4-5-20251001",
];

async fn catalog(state: &App) -> Result<Arc<[model_catalog::Model]>> {
    let mut cached = state.catalog.lock().await;
    if let Some((fetched_at, models)) = cached.as_ref() {
        if fetched_at.elapsed() < Duration::from_secs(60) {
            return Ok(models.clone());
        }
    }
    let models: Arc<[_]> = model_catalog::discover(&state.config.codex).await?.into();
    *cached = Some((Instant::now(), models.clone()));
    Ok(models)
}

fn catalog_error() -> Response {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "api_error",
        "Codex model catalog is unavailable",
    )
}

fn model_not_found() -> Response {
    error(StatusCode::NOT_FOUND, "not_found_error", "Model not found")
}

fn model_id(id: &str) -> &str {
    id.strip_suffix("[1m]").unwrap_or(id)
}

fn model_metadata(id: &str, display_name: &str) -> Value {
    json!({"type": "model", "id": id, "display_name": display_name,
        "created_at": "2025-01-01T00:00:00Z"})
}

async fn models(State(state): State<Arc<App>>, headers: HeaderMap) -> Response {
    if !authorized(&state, &headers) {
        return auth_error();
    }
    let Ok(models) = catalog(&state).await else {
        return catalog_error();
    };
    let data: Vec<_> = models
        .iter()
        .map(|model| model_metadata(&model.id, &model.display_name))
        .chain(
            CLAUDE_ALIASES
                .iter()
                .filter(|id| !models.iter().any(|model| model.id == **id))
                .map(|id| model_metadata(id, id)),
        )
        .collect();
    Json(json!({"data": data, "has_more": false,
        "first_id": data.first().map(|item| &item["id"]),
        "last_id": data.last().map(|item| &item["id"])}))
    .into_response()
}

async fn get_model(
    State(state): State<Arc<App>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &headers) {
        return auth_error();
    }
    let id = model_id(&id);
    if CLAUDE_ALIASES.contains(&id) {
        return Json(model_metadata(id, id)).into_response();
    }
    let Ok(models) = catalog(&state).await else {
        return catalog_error();
    };
    match models.iter().find(|model| model.id == id) {
        Some(model) => Json(model_metadata(&model.id, &model.display_name)).into_response(),
        None => model_not_found(),
    }
}

fn estimate(value: &Value) -> u64 {
    (value.to_string().chars().count() as u64)
        .div_ceil(3)
        .max(1)
}

async fn count_tokens(
    State(state): State<Arc<App>>,
    headers: HeaderMap,
    Json(request): Json<Value>,
) -> Response {
    if !authorized(&state, &headers) {
        return auth_error();
    }
    Json(json!({"input_tokens":estimate(&request)})).into_response()
}

async fn messages(
    State(state): State<Arc<App>>,
    headers: HeaderMap,
    Json(request): Json<Value>,
) -> Response {
    if !authorized(&state, &headers) {
        return auth_error();
    }
    if !request["messages"].is_array()
        || !request["model"].is_string()
        || request["max_tokens"].as_u64().unwrap_or(0) == 0
    {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "model, messages and positive max_tokens are required",
        );
    }
    let prompt = format!(
        "You are the model backend of an Anthropic Messages API adapter. Respond to the conversation in the JSON request below. Follow the supplied system and conversation messages. The supplied tools are client-side tools: never execute them or use your own shell, filesystem or MCP tools. To call a supplied tool, return a block with type tool_use, its exact name and input_json containing a JSON object encoded as a string. For normal text return a text block. Unused fields must be empty strings. Preserve tool results and previous assistant turns, obey tool_choice and answer in the requested language. End the turn when a client tool is needed. Respect the requested max_tokens as a response budget.\n\n{}",
        request
    );
    const CODEX_MAX_INPUT_CHARS: usize = 1_048_576;
    if prompt.chars().take(CODEX_MAX_INPUT_CHARS + 1).count() > CODEX_MAX_INPUT_CHARS {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "prompt is too long for Codex (maximum 1048576 characters). Use /compact or start a new conversation.",
        );
    }
    let requested_id = model_id(request["model"].as_str().unwrap());
    let selected_model = if CLAUDE_ALIASES.contains(&requested_id) {
        state.config.model.clone()
    } else {
        let Ok(models) = catalog(&state).await else {
            return catalog_error();
        };
        let Some(model) = models.iter().find(|model| model.id == requested_id) else {
            return model_not_found();
        };
        Some(
            state
                .config
                .model
                .clone()
                .unwrap_or_else(|| model.model.clone()),
        )
    };
    if request["stream"] == true {
        let stream = async_stream::stream! {
            match generate(&state, &request, selected_model.as_deref(), &prompt).await {
                Ok(mut message) => {
                    let blocks = message["content"].as_array().cloned().unwrap_or_default();
                    let reason = message["stop_reason"].take();
                    let usage = message["usage"].clone();
                    message["content"] = json!([]);
                    message["stop_sequence"] = Value::Null;
                    message["usage"]["output_tokens"] = json!(0);
                    yield Ok::<_, Infallible>(event("message_start", json!({"message":message})));
                    for (index, block) in blocks.into_iter().enumerate() {
                        let (start, delta) = if block["type"] == "tool_use" {
                            (json!({"type":"tool_use","id":block["id"],"name":block["name"],"input":{}}),
                             json!({"type":"input_json_delta","partial_json":block["input"].to_string()}))
                        } else {
                            (json!({"type":"text","text":""}), json!({"type":"text_delta","text":block["text"]}))
                        };
                        yield Ok(event("content_block_start", json!({"index":index,"content_block":start})));
                        yield Ok(event("content_block_delta", json!({"index":index,"delta":delta})));
                        yield Ok(event("content_block_stop", json!({"index":index})));
                    }
                    yield Ok(event("message_delta", json!({"delta":{"stop_reason":reason,"stop_sequence":null},"usage":{"output_tokens":usage["output_tokens"]}})));
                    yield Ok(event("message_stop", json!({})));
                }
                Err(err) => yield Ok(event("error", json!({"error":{"type":"api_error","message":err.to_string()}}))),
            }
        };
        return Sse::new(stream)
            .keep_alive(
                KeepAlive::new()
                    .interval(Duration::from_secs(5))
                    .text("ping"),
            )
            .into_response();
    }
    match generate(&state, &request, selected_model.as_deref(), &prompt).await {
        Ok(message) => Json(message).into_response(),
        Err(err) => error(StatusCode::BAD_GATEWAY, "api_error", err),
    }
}

fn event(kind: &str, mut value: Value) -> Event {
    value["type"] = json!(kind);
    Event::default().event(kind).data(value.to_string())
}

async fn generate(
    state: &App,
    request: &Value,
    model: Option<&str>,
    prompt: &str,
) -> Result<Value> {
    let mut activity = ActiveRequest::new(&state.metrics, request);
    let result = tokio::time::timeout(Duration::from_secs(state.config.timeout), async {
        let _slot = state.slots.acquire().await?;
        invoke(&state.config, request, model, prompt).await
    })
    .await
    .context("Codex request timed out")?;
    if let Ok(response) = &result {
        activity.complete(response);
    }
    result
}

async fn invoke(
    config: &Config,
    request: &Value,
    model: Option<&str>,
    prompt: &str,
) -> Result<Value> {
    let dir = tempfile::tempdir()?;
    let schema = dir.path().join("response.schema.json");
    let last = dir.path().join("response.json");
    let output_schema = json!({
        "type":"object","additionalProperties":false,"required":["blocks"],
        "properties":{"blocks":{"type":"array","items":{
            "type":"object","additionalProperties":false,
            "required":["type","text","name","input_json"],
            "properties":{"type":{"type":"string","enum":["text","tool_use"]},
                "text":{"type":"string"},"name":{"type":"string"},"input_json":{"type":"string"}}
        }}}
    });
    tokio::fs::write(&schema, output_schema.to_string()).await?;
    let mut command = Command::new(&config.codex);
    command
        .args([
            "--ask-for-approval",
            "never",
            "exec",
            "--json",
            "--ephemeral",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--color",
            "never",
        ])
        .args(["--output-schema"])
        .arg(&schema)
        .args(["--output-last-message"])
        .arg(&last)
        .current_dir(dir.path())
        .kill_on_drop(true)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    if let Some(model) = model {
        command.args(["--model", model]);
    }
    command.arg("-");
    let mut child = command.spawn().context("Failed to launch Codex CLI")?;
    let mut stdin = child.stdin.take().context("Codex stdin unavailable")?;
    stdin.write_all(prompt.as_bytes()).await?;
    drop(stdin);
    let output = child.wait_with_output().await?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail: String = stderr
            .chars()
            .rev()
            .take(1500)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        bail!("Codex exited with {}: {}", output.status, detail.trim());
    }
    let result: Value = serde_json::from_slice(
        &tokio::fs::read(&last)
            .await
            .context("Codex returned no response")?,
    )?;
    let mut blocks = Vec::new();
    let mut tool_use = false;
    for block in result["blocks"]
        .as_array()
        .context("Invalid Codex response")?
    {
        match block["type"].as_str() {
            Some("text") => {
                if let Some(text) = block["text"].as_str().filter(|s| !s.is_empty()) {
                    blocks.push(json!({"type":"text","text":text}));
                }
            }
            Some("tool_use") => {
                let name = block["name"].as_str().context("Missing tool name")?;
                let valid = request["tools"]
                    .as_array()
                    .is_some_and(|tools| tools.iter().any(|t| t["name"] == name));
                if !valid {
                    bail!("Codex returned unknown tool {name}");
                }
                let input: Value =
                    serde_json::from_str(block["input_json"].as_str().unwrap_or_default())
                        .context("Invalid tool input")?;
                if !input.is_object() {
                    bail!("Tool input must be an object");
                }
                tool_use = true;
                blocks.push(json!({"type":"tool_use","id":format!("toolu_{}",Uuid::new_v4().simple()),"name":name,"input":input}));
            }
            _ => bail!("Invalid response block"),
        }
    }
    if blocks.is_empty() {
        blocks.push(json!({"type":"text","text":""}));
    }
    let usage = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|v| v["type"] == "turn.completed")
        .map(|v| v["usage"].clone())
        .unwrap_or_default();
    Ok(json!({
        "id":format!("msg_{}",Uuid::new_v4().simple()),"type":"message","role":"assistant",
        "model":request["model"],"content":blocks,
        "stop_reason":if tool_use {"tool_use"} else {"end_turn"},"stop_sequence":null,
        "usage":{"input_tokens":usage["input_tokens"].as_u64().unwrap_or_else(||estimate(request)),
            "output_tokens":usage["output_tokens"].as_u64().unwrap_or_else(||estimate(&json!(blocks)))}
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State<Arc<App>> {
        let models = vec![model_catalog::Model {
            id: "test-model".into(),
            model: "backend-model".into(),
            display_name: "Test model".into(),
        }];
        State(Arc::new(App {
            config: Config {
                key: Some("test-key".into()),
                ..Config::default()
            },
            slots: Semaphore::new(1),
            catalog: Mutex::new(Some((Instant::now(), models.into()))),
            metrics: watch::channel(MetricsSnapshot::default()).0,
            shutdown: watch::channel(false).0,
            control_token: None,
        }))
    }

    #[tokio::test]
    async fn model_discovery_accepts_both_auth_headers_and_normalizes_suffix() {
        let state = state();
        assert_eq!(
            models(state.clone(), HeaderMap::new()).await.status(),
            StatusCode::UNAUTHORIZED
        );
        for (name, value) in [
            ("x-api-key", "test-key"),
            ("authorization", "Bearer test-key"),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(name, value.parse().unwrap());
            let list = models(state.clone(), headers.clone()).await;
            assert_eq!(list.status(), StatusCode::OK);
            let body = axum::body::to_bytes(list.into_body(), 4096).await.unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["first_id"], "test-model");
            assert_eq!(
                get_model(
                    state.clone(),
                    Path("test-model[1m]".into()),
                    headers.clone()
                )
                .await
                .status(),
                StatusCode::OK
            );
            assert_eq!(
                get_model(state.clone(), Path("unknown".into()), headers)
                    .await
                    .status(),
                StatusCode::NOT_FOUND
            );
        }
    }

    #[tokio::test]
    async fn oversized_prompts_fail_before_streaming_or_starting_codex() {
        let state = state();
        let mut headers = HeaderMap::new();
        headers.insert("x-api-key", "test-key".parse().unwrap());
        for stream in [false, true] {
            let request = json!({
                "model": "test-model",
                "max_tokens": 16,
                "messages": [{"role": "user", "content": "x".repeat(1_048_576)}],
                "stream": stream
            });
            let response = messages(state.clone(), headers.clone(), Json(request)).await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            let body = axum::body::to_bytes(response.into_body(), 4096)
                .await
                .unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["error"]["type"], "invalid_request_error");
            assert!(
                body["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("/compact")
            );
        }
        assert_eq!(state.0.metrics.borrow().total, 0);
    }
}
