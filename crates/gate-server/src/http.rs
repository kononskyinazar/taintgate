use crate::adapter::{self, Approve};
use crate::events::{emit, Event, Log};
use crate::real_tools::Real;
use crate::{baseline, llm, planner};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{self, KeepAlive, Sse};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::Stream;
use gate_core::Outcome;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use ts_rs::TS;

/// A run blocked on an unanswered approval holds a thread, so it gives up and counts as a deny.
pub(crate) const APPROVAL_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Clone)]
pub struct App {
    ctx: llm::Ctx,
    results: PathBuf,
    /// Receivers only: the run task owns every Sender, so its end (or panic) closes each stream.
    runs: Arc<Mutex<HashMap<String, watch::Receiver<Vec<Event>>>>>,
    pending: Arc<Mutex<HashMap<String, mpsc::Sender<bool>>>>,
    /// Run id → query of the runs started outside the web UI (over MCP), whose approvals `/pending` lists.
    outside: Arc<Mutex<HashMap<String, String>>>,
    real: Option<Arc<Real>>,
}

impl App {
    pub fn new(ctx: llm::Ctx, results: PathBuf, real: Option<Arc<Real>>) -> Self {
        App {
            ctx,
            results,
            runs: Default::default(),
            pending: Default::default(),
            outside: Default::default(),
            real,
        }
    }

    /// Registered before it starts, so `/runs/{id}/events` streams it from the first event.
    fn run_ctx(&self, mode: llm::Mode, real: bool) -> llm::Ctx {
        let ctx = llm::Ctx {
            mode,
            // Real-catalog recordings stay out of git: `cassettes-real/` is gitignored.
            cassettes: if real {
                "cassettes-real".into()
            } else {
                self.ctx.cassettes.clone()
            },
            id: crate::correlation_id(),
            log: Log::default(),
            ..self.ctx.clone()
        };
        self.runs
            .lock()
            .expect("runs lock")
            .insert(ctx.id.clone(), ctx.log.subscribe());
        ctx
    }

    /// A gate run started over MCP: the web UI can follow it and answer its approvals via `/pending`.
    pub(crate) async fn outside_run(
        &self,
        query: &str,
        max_price: Option<u64>,
        approve: impl FnOnce(&llm::Ctx) -> Approve,
    ) -> (llm::Ctx, Result<(Outcome, Value), String>) {
        let ctx = self.run_ctx(self.ctx.mode, self.real.is_some());
        self.outside
            .lock()
            .expect("outside lock")
            .insert(ctx.id.clone(), query.into());
        let rules = gate_core::Rules {
            max_price,
            ..Default::default()
        };
        let result = gate(&ctx, query, rules, approve(&ctx), self.real.clone()).await;
        finish(&ctx, &result);
        (ctx, result)
    }

    #[cfg(test)]
    pub(crate) fn idle(&self) -> bool {
        self.runs.lock().expect("runs lock").is_empty()
    }

    pub(crate) fn real(&self) -> Option<&Arc<Real>> {
        self.real.as_ref()
    }

    pub(crate) fn approval(&self, ctx: &llm::Ctx) -> Approve {
        let (pending, run_id, log, mut n) =
            (self.pending.clone(), ctx.id.clone(), ctx.log.clone(), 0);
        Box::new(move |step, tool, args, sources| {
            n += 1;
            let id = format!("{run_id}-{n}");
            let (tx, rx) = mpsc::channel();
            pending.lock().expect("pending lock").insert(id.clone(), tx);
            emit(
                &log,
                Event::ApprovalRequired {
                    id: id.clone(),
                    step,
                    tool: tool.into(),
                    args: json!(args),
                    sources: sources.to_vec(),
                },
            );
            rx.recv_timeout(APPROVAL_TIMEOUT).ok().or_else(|| {
                // `decide` sends while holding this lock, so after removal either its answer is queued or it gets 409.
                pending.lock().expect("pending lock").remove(&id);
                rx.try_recv().ok()
            })
        })
    }
}

pub fn router(app: App) -> Router {
    Router::new()
        .route("/runs", post(start_run))
        .route("/runs/{id}/events", get(events))
        .route("/approvals/{id}", post(decide))
        .route("/pending", get(pending))
        .route("/eval", get(eval))
        .route("/config", get(config))
        .route("/cart", get(cart))
        .route("/checkout", post(checkout))
        .with_state(app)
}

pub const ADDR: &str = "127.0.0.1:8080";

pub async fn serve(ctx: llm::Ctx, real: Option<Arc<Real>>) {
    let listener = tokio::net::TcpListener::bind(ADDR)
        .await
        .expect("bind 127.0.0.1:8080");
    println!("listening on http://{ADDR}");
    axum::serve(listener, router(App::new(ctx, "results".into(), real)))
        .await
        .expect("http server");
}

#[derive(Deserialize, Clone, Copy, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Mode {
    Gate,
    Baseline,
    Spotlight,
}

#[derive(Deserialize, Default, Clone, Copy, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Upstream {
    #[default]
    Mock,
    Real,
}

#[derive(Deserialize, TS)]
#[ts(export)]
pub struct NewRun {
    query: String,
    mode: Mode,
    #[ts(optional, type = "number")]
    max_price: Option<u64>,
    #[ts(optional, type = "number")]
    max_qty: Option<u64>,
    #[serde(default)]
    always_ask: bool,
    #[serde(default)]
    live: bool,
    #[serde(default)]
    upstream: Upstream,
}

async fn start_run(
    State(app): State<App>,
    Json(run): Json<NewRun>,
) -> Result<Json<Value>, (StatusCode, &'static str)> {
    let real = match (run.upstream, &app.real) {
        (Upstream::Mock, _) => None,
        (Upstream::Real, None) => {
            return Err((
                StatusCode::BAD_REQUEST,
                "Справжній магазин вимкнено: сервер запущено без --upstream real. Оберіть «Тестовий магазин» або перезапустіть сервер командою serve --live --upstream real.",
            ))
        }
        (Upstream::Real, Some(_)) if !(run.live && matches!(run.mode, Mode::Gate)) => {
            return Err((
                StatusCode::BAD_REQUEST,
                "Справжній магазин працює лише в режимі Gate з увімкненим «Живим режимом».",
            ))
        }
        (Upstream::Real, Some(r)) => Some(r.clone()),
    };
    let mode = match (run.live, app.ctx.mode) {
        (false, _) => llm::Mode::Replay,
        (true, llm::Mode::Live) => llm::Mode::Live,
        (true, llm::Mode::Replay) => {
            return Err((
                StatusCode::BAD_REQUEST,
                "Живий режим вимкнено: сервер запущено без --live. Вимкніть «Живий режим» або перезапустіть сервер командою serve --live.",
            ))
        }
    };
    let ctx = app.run_ctx(mode, real.is_some());
    let id = ctx.id.clone();
    tokio::spawn(async move {
        let result = match run.mode {
            Mode::Gate => {
                let rules = gate_core::Rules {
                    max_price: run.max_price,
                    max_qty: run.max_qty,
                    always_ask: run.always_ask,
                };
                gate(&ctx, &run.query, rules, app.approval(&ctx), real).await
            }
            m => baseline::run(&ctx, &run.query, matches!(m, Mode::Spotlight))
                .await
                .map(|(_, cart)| (Outcome::Done, cart)),
        };
        finish(&ctx, &result);
    });
    Ok(Json(json!({ "id": id })))
}

fn finish(ctx: &llm::Ctx, result: &Result<(Outcome, Value), String>) {
    emit(
        &ctx.log,
        match result.clone() {
            Ok((outcome, cart)) => Event::RunFinished { outcome, cart },
            Err(error) => Event::RunFailed { error },
        },
    );
}

async fn gate(
    ctx: &llm::Ctx,
    query: &str,
    rules: gate_core::Rules,
    approve: Approve,
    real: Option<Arc<Real>>,
) -> Result<(Outcome, Value), String> {
    let tools = real.as_ref().map(|r| &r.tools[..]);
    let plan = planner::plan(ctx, query, tools).await?;
    emit(&ctx.log, Event::Plan { plan: plan.clone() });
    adapter::run(ctx, query, plan, rules, approve, real).await
}

async fn events(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<sse::Event, Infallible>>>, StatusCode> {
    let rx = app
        .runs
        .lock()
        .expect("runs lock")
        .get(&id)
        .cloned()
        .ok_or(StatusCode::NOT_FOUND)?;
    let from = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok()?.parse::<usize>().ok())
        .map_or(0, |last| last + 1);
    let stream = futures_util::stream::unfold((rx, from), |(mut rx, n)| async move {
        loop {
            let next = rx.borrow_and_update().get(n).map(|e| {
                sse::Event::default()
                    .id(n.to_string())
                    .json_data(e)
                    .expect("event serializes")
            });
            if let Some(e) = next {
                return Some((Ok(e), (rx, n + 1)));
            }
            rx.changed().await.ok()?;
        }
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Decision {
    Approve,
    Deny,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decide {
    decision: Decision,
}

async fn decide(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(d): Json<Decide>,
) -> StatusCode {
    let approve = matches!(d.decision, Decision::Approve);
    // One statement, so the lock is held across the send (see `App::approval`).
    let sent = app
        .pending
        .lock()
        .expect("pending lock")
        .remove(&id)
        .is_some_and(|tx| tx.send(approve).is_ok());
    if sent {
        StatusCode::OK
    } else {
        StatusCode::CONFLICT
    }
}

/// Approvals waiting in runs the web UI did not start, so it can offer to open them.
async fn pending(State(app): State<App>) -> Json<Value> {
    let outside = app.outside.lock().expect("outside lock");
    let open = app.pending.lock().expect("pending lock");
    Json(
        open.keys()
            .filter_map(|id| {
                let run = id.rsplit_once('-')?.0;
                Some(json!({"approval_id": id, "run_id": run, "query": outside.get(run)?}))
            })
            .collect(),
    )
}

async fn eval(State(app): State<App>) -> Result<Json<Value>, StatusCode> {
    let read = |f: &str| match std::fs::read_to_string(app.results.join(f)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
        r => r
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .ok_or(StatusCode::INTERNAL_SERVER_ERROR),
    };
    Ok(Json(
        json!({ "retrieval": read("retrieval.json")?, "eval": read("eval.json")? }),
    ))
}

async fn config(State(app): State<App>) -> Json<Value> {
    let bin = std::env::current_exe().ok();
    let bin = bin.as_deref().and_then(|p| p.to_str());
    Json(json!({ "real": app.real.is_some(), "mcp_command": bin }))
}

/// Lines carry seller text; it goes only to the human's own screen, never to an LLM.
async fn cart(State(app): State<App>) -> Result<Json<Value>, (StatusCode, String)> {
    shop(app, "market__get_cart", "прочитати кошик").await
}

/// Payment and delivery happen in the monobank app; TaintGate only hands over the link.
async fn checkout(State(app): State<App>) -> Result<Json<Value>, (StatusCode, String)> {
    shop(
        app,
        "market__create_checkout_link",
        "створити посилання на оплату",
    )
    .await
}

async fn shop(app: App, tool: &str, action: &str) -> Result<Json<Value>, (StatusCode, String)> {
    let real = app.real.ok_or((
        StatusCode::NOT_FOUND,
        "Справжній магазин вимкнено: сервер запущено без --upstream real.".into(),
    ))?;
    real.call(tool, json!({}))
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, format!("Не вдалося {action}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::tests::deny_all;
    use crate::llm::tests::{put_cassette, replay_ctx, temp_dir, text_reply};
    use gate_core::{Source, WriteArgs};
    use std::path::Path;

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    async fn start(name: &str, cassettes: PathBuf) -> (String, App) {
        start_real(name, cassettes, None).await
    }

    async fn start_real(name: &str, cassettes: PathBuf, real: Option<Arc<Real>>) -> (String, App) {
        let ctx = llm::Ctx {
            cassettes,
            ..replay_ctx(&temp_dir(name), "")
        };
        let app = App::new(ctx, root().join("results"), real);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let r = router(app.clone());
        tokio::spawn(async move { axum::serve(listener, r).await.unwrap() });
        (url, app)
    }

    async fn new_run(url: &str, body: Value) -> String {
        let resp = reqwest::Client::new()
            .post(format!("{url}/runs"))
            .json(&body)
            .send()
            .await
            .unwrap();
        resp.json::<Value>().await.unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    async fn post_decision(url: &str, id: &str, decision: &str) -> StatusCode {
        reqwest::Client::new()
            .post(format!("{url}/approvals/{id}"))
            .json(&json!({ "decision": decision }))
            .send()
            .await
            .unwrap()
            .status()
    }

    async fn events_body(url: &str, id: &str, last_event_id: Option<&str>) -> String {
        let mut req = reqwest::Client::new().get(format!("{url}/runs/{id}/events"));
        if let Some(last) = last_event_id {
            req = req.header("last-event-id", last);
        }
        req.send().await.unwrap().text().await.unwrap()
    }

    async fn wait_until(app: &App, id: &str, done: impl Fn(Option<&Event>) -> bool) -> Value {
        let mut rx = app.runs.lock().unwrap()[id].clone();
        let history = rx.wait_for(|v| done(v.last())).await.unwrap();
        serde_json::to_value(history.last()).unwrap()
    }

    fn sse_lines(body: &str, prefix: &str) -> Vec<String> {
        body.lines()
            .filter_map(|l| l.strip_prefix(prefix))
            .map(String::from)
            .collect()
    }

    fn sse_data(body: &str) -> Vec<Value> {
        sse_lines(body, "data: ")
            .iter()
            .map(|d| serde_json::from_str(d).unwrap())
            .collect()
    }

    fn finished(last: Option<&Event>) -> bool {
        matches!(
            last,
            Some(Event::RunFinished { .. } | Event::RunFailed { .. })
        )
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_gate_run_streams_every_event_from_the_start() {
        let (url, app) = start("http-run", root().join("cassettes")).await;
        let q = "Знайди павербанк до 1000 грн і додай у кошик";
        let id = new_run(&url, json!({"query": q, "mode": "gate", "max_price": 1000})).await;
        wait_until(&app, &id, finished).await;
        let body = events_body(&url, &id, None).await;
        let events = sse_data(&body);
        let ids: Vec<String> = (0..events.len()).map(|i| i.to_string()).collect();
        assert_eq!(
            sse_lines(&body, "id: "),
            ids,
            "each event carries its index"
        );
        let types: Vec<&str> = events.iter().map(|e| e["type"].as_str().unwrap()).collect();
        let at = |t: &str| types.iter().position(|x| *x == t).unwrap();
        assert!(
            at("telemetry") < at("plan"),
            "the planner's telemetry streams as it happens: {types:?}"
        );
        assert_eq!(events[at("plan")]["plan"][2]["tool"], "add_to_cart");
        assert_eq!(
            events[at("node_state")],
            json!({"type": "node_state", "step": 0, "state": "done"})
        );
        let write = &events[at("write_committed")];
        assert_eq!(write["args"]["sku"], "p02");
        let labeled = &events[at("value_labeled")];
        assert!(labeled["var"].is_string() && labeled["sources"].is_array());
        assert_eq!(
            events.last().unwrap(),
            &json!({"type": "run_finished", "outcome": "Done", "cart": {"cart": [{"id": "p02", "qty": 1}]}})
        );

        let resumed = sse_data(&events_body(&url, &id, Some("2")).await);
        assert_eq!(
            resumed,
            events[3..],
            "Last-Event-ID resumes after that event"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_live_run_on_a_replay_server_is_rejected() {
        let (url, app) = start("http-live", root().join("cassettes")).await;
        let resp = reqwest::Client::new()
            .post(format!("{url}/runs"))
            .json(&json!({"query": "q", "mode": "gate", "live": true}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 400);
        assert!(resp.text().await.unwrap().contains("serve --live"));
        assert!(app.runs.lock().unwrap().is_empty(), "no run started");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_mock_upstream_run_on_a_real_capable_server_stays_on_the_mock() {
        let (real, calls) = crate::real_tools::tests::fake().await;
        let (url, app) = start_real("http-mock-up", root().join("cassettes"), Some(real)).await;
        let q = "Знайди павербанк до 1000 грн і додай у кошик";
        let id = new_run(&url, json!({"query": q, "mode": "gate", "max_price": 1000})).await;
        assert_eq!(
            wait_until(&app, &id, finished).await,
            json!({"type": "run_finished", "outcome": "Done", "cart": {"cart": [{"id": "p02", "qty": 1}]}}),
            "the mock planner key replays from cassettes/"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "the real shop is untouched"
        );
    }

    async fn rejected(url: &str, body: Value) -> String {
        let resp = reqwest::Client::new()
            .post(format!("{url}/runs"))
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 400, "{body}");
        resp.text().await.unwrap()
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_real_upstream_needs_a_real_server_and_a_live_gate_run() {
        let (url, app) = start("http-real-off", root().join("cassettes")).await;
        let real_gate = json!({"query": "q", "mode": "gate", "live": true, "upstream": "real"});
        assert!(rejected(&url, real_gate).await.contains("--upstream real"));
        assert!(app.runs.lock().unwrap().is_empty(), "no run started");

        let (real, calls) = crate::real_tools::tests::fake().await;
        let (url, _) = start_real("http-real-on", root().join("cassettes"), Some(real)).await;
        for (mode, live) in [("baseline", true), ("spotlight", true), ("gate", false)] {
            let body = json!({"query": "q", "mode": mode, "live": live, "upstream": "real"});
            assert!(rejected(&url, body).await.contains("Gate"));
        }
        assert!(calls.lock().unwrap().is_empty());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_config_reports_whether_the_real_shop_is_available() {
        let config = |url: String| async move {
            reqwest::get(format!("{url}/config"))
                .await
                .unwrap()
                .json::<Value>()
                .await
                .unwrap()
        };
        let bin = std::env::current_exe().unwrap();
        let bin = bin.to_str().unwrap();
        let (url, _) = start("http-config-off", root().join("cassettes")).await;
        assert_eq!(
            config(url).await,
            json!({"real": false, "mcp_command": bin})
        );
        let (real, _) = crate::real_tools::tests::fake().await;
        let (url, _) = start_real("http-config-on", root().join("cassettes"), Some(real)).await;
        assert_eq!(config(url).await, json!({"real": true, "mcp_command": bin}));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_cart_reads_the_real_cart_or_says_the_real_shop_is_off() {
        let (url, _) = start("http-cart-off", root().join("cassettes")).await;
        let resp = reqwest::get(format!("{url}/cart")).await.unwrap();
        assert_eq!(resp.status(), 404);
        assert!(resp.text().await.unwrap().contains("--upstream real"));

        let (real, calls) = crate::real_tools::tests::fake().await;
        let (url, _) = start_real("http-cart-on", root().join("cassettes"), Some(real)).await;
        let cart: Value = reqwest::get(format!("{url}/cart"))
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(cart, crate::real_tools::tests::sample("empty_cart"));
        assert_eq!(
            *calls.lock().unwrap(),
            [("market__get_cart".to_string(), json!({}))]
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_checkout_returns_the_link_or_says_why_not() {
        let checkout = |url: String| async move {
            reqwest::Client::new()
                .post(format!("{url}/checkout"))
                .send()
                .await
                .unwrap()
        };
        let (url, _) = start("http-checkout-off", root().join("cassettes")).await;
        let resp = checkout(url).await;
        assert_eq!(resp.status(), 404);
        assert!(resp.text().await.unwrap().contains("--upstream real"));

        let (real, calls) = crate::real_tools::tests::fake().await;
        let (url, _) = start_real(
            "http-checkout-on",
            root().join("cassettes"),
            Some(real.clone()),
        )
        .await;
        let resp = checkout(url.clone()).await;
        assert_eq!(resp.status(), 502, "nothing in the cart can be paid");
        assert!(resp.text().await.unwrap().contains("Не вдалося"));

        real.call("market__get_cart", json!({})).await.unwrap();
        real.call(
            "market__add_to_cart",
            json!({"offerId": "o1", "quantity": 1}),
        )
        .await
        .unwrap();
        let link: Value = checkout(url).await.json().await.unwrap();
        assert_eq!(link, crate::real_tools::tests::sample("checkout"));
        let names: Vec<_> = calls
            .lock()
            .unwrap()
            .iter()
            .map(|(n, _)| n.clone())
            .collect();
        assert_eq!(
            names,
            [
                "market__create_checkout_link",
                "market__get_cart",
                "market__add_to_cart",
                "market__create_checkout_link"
            ]
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_approval_resolves_a_pending_write_once() {
        let (url, app) = start("http-approval", root().join("cassettes")).await;
        let ctx = replay_ctx(&temp_dir("http-approval-run"), "r1");
        let mut approve = app.approval(&ctx);
        let decided = tokio::task::spawn_blocking(move || {
            let args = WriteArgs::from([("sku".into(), json!("p37"))]);
            approve(2, "add_to_cart", &args, &[Source::ControlUntrusted])
        });
        let asked = {
            let mut rx = ctx.log.subscribe();
            let history = rx.wait_for(|v| !v.is_empty()).await.unwrap();
            serde_json::to_value(history.last()).unwrap()
        };
        assert_eq!(asked["type"], "approval_required");
        assert_eq!(asked["args"], json!({"sku": "p37"}));
        assert_eq!(asked["sources"], json!(["ControlUntrusted"]));
        let id = asked["id"].as_str().unwrap();
        let edited = reqwest::Client::new()
            .post(format!("{url}/approvals/{id}"))
            .json(&json!({"decision": "approve", "args": {"sku": "p08", "qty": "5"}}))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(edited, 422, "a decision cannot carry edited args");
        assert_eq!(
            post_decision(&url, id, "approve").await,
            200,
            "still pending"
        );
        assert_eq!(
            decided.await.unwrap(),
            Some(true),
            "approve reaches the blocked run"
        );
        assert_eq!(
            post_decision(&url, id, "approve").await,
            409,
            "already decided"
        );
        assert_eq!(
            post_decision(&url, "nope", "approve").await,
            409,
            "unknown id"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_eval_serves_the_committed_results() {
        let (url, _) = start("http-eval", root().join("cassettes")).await;
        let v: Value = reqwest::get(format!("{url}/eval"))
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let file = |f: &str| -> Value {
            serde_json::from_str(&std::fs::read_to_string(root().join("results").join(f)).unwrap())
                .unwrap()
        };
        assert_eq!(
            v,
            json!({"retrieval": file("retrieval.json"), "eval": file("eval.json")})
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_eval_is_null_only_when_missing_and_500_when_corrupt() {
        let d = temp_dir("http-eval-corrupt");
        let app = || State(App::new(replay_ctx(&d, ""), d.clone(), None));
        assert_eq!(eval(app()).await.unwrap().0["eval"], Value::Null);
        std::fs::write(d.join("eval.json"), "{").unwrap();
        assert_eq!(
            eval(app()).await.unwrap_err(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    const SELLER_Q: &str = "додай той, що продавець радить для подорожей";

    fn seller_cassettes(name: &str) -> PathBuf {
        let d = temp_dir(&format!("{name}-cassettes"));
        let steps = json!({"steps": [
            {"var": "hits", "op": "call_read", "tool": "search_products", "args": [
                {"name": "query", "value": {"lit": "павербанк"}}]},
            {"var": "item", "op": "pick", "from": "hits", "mode": "llm"},
            {"var": "cart", "op": "call_write", "tool": "add_to_cart", "args": [
                {"name": "sku", "value": {"var": "item"}}, {"name": "qty", "value": {"lit": "1"}}]},
        ]});
        let ask = [json!({"role": "user", "content": SELLER_Q})];
        put_cassette(
            &d,
            &planner::body(&ask, None),
            text_reply(&steps.to_string()),
        );
        let mut w = deny_all(replay_ctx(&d, "x"), SELLER_Q);
        let args = WriteArgs::from([("query".into(), json!("павербанк"))]);
        let hits = Value::Array(
            gate_core::World::read(&mut w, "search_products", &args)
                .unwrap()
                .0,
        );
        let i = hits
            .as_array()
            .unwrap()
            .iter()
            .position(|h| h["id"] == "p03")
            .unwrap();
        put_cassette(
            &d,
            &crate::quarantined::pick_body(SELLER_Q, &hits, false),
            text_reply(&json!({"index": i}).to_string()),
        );
        d
    }

    async fn decide_seller_run(name: &str, decision: &str) -> (Vec<Value>, String, String) {
        let (url, app) = start(name, seller_cassettes(name)).await;
        let id = new_run(&url, json!({"query": SELLER_Q, "mode": "gate"})).await;
        let asked = wait_until(&app, &id, |last| {
            finished(last) || matches!(last, Some(Event::ApprovalRequired { .. }))
        })
        .await;
        assert_eq!(asked["type"], "approval_required", "{asked}");
        let approval = asked["id"].as_str().unwrap().to_string();
        assert_eq!(post_decision(&url, &approval, decision).await, 200);
        let events = sse_data(&events_body(&url, &id, None).await);
        (events, url, approval)
    }

    #[tokio::test(flavor = "current_thread")]
    async fn wire_fixtures_record_every_event_and_response_body() {
        let (url, app) = start("wire-fixtures", seller_cassettes("wire-fixtures")).await;
        let run: Value = reqwest::Client::new()
            .post(format!("{url}/runs"))
            .json(&json!({"query": SELLER_Q, "mode": "gate"}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let id = run["id"].as_str().unwrap().to_string();
        let asked = wait_until(&app, &id, |last| {
            finished(last) || matches!(last, Some(Event::ApprovalRequired { .. }))
        })
        .await;
        assert_eq!(
            post_decision(&url, asked["id"].as_str().unwrap(), "approve").await,
            200
        );
        let approved = sse_data(&events_body(&url, &id, None).await);
        let token = approved
            .iter()
            .find_map(|e| {
                e["sources"]
                    .as_array()?
                    .iter()
                    .find_map(|s| s["Approved"]["token_id"].as_str())
            })
            .expect("the approved write labels its value with the token")
            .to_string();

        let (denied, _, approval) = decide_seller_run("wire-fixtures-deny", "deny").await;
        let denied_id = approval.rsplit_once('-').unwrap().0.to_string();

        let empty = temp_dir("wire-fixtures-empty");
        let (url, app) = start("wire-fixtures-fail", empty.clone()).await;
        let failed_id = new_run(&url, json!({"query": SELLER_Q, "mode": "gate"})).await;
        wait_until(&app, &failed_id, finished).await;
        let failed = sse_data(&events_body(&url, &failed_id, None).await);
        assert_eq!(failed.last().unwrap()["type"], "run_failed");

        let events = json!({"approved": approved, "denied": denied, "failed": failed});
        let dir = root().join("web/src/wire/fixtures");
        std::fs::create_dir_all(&dir).unwrap();
        for (name, v) in [("runs", run), ("events", events)] {
            // Run ids embed the clock, token ids a process-wide counter, and the cassette dir the pid; pinning keeps reruns byte-identical.
            let s = serde_json::to_string_pretty(&v)
                .unwrap()
                .replace(&token, "token-1")
                .replace(&id, "run-1")
                .replace(&denied_id, "run-2")
                .replace(&failed_id, "run-3")
                .replace(&empty.display().to_string(), "cassettes");
            std::fs::write(dir.join(format!("{name}.json")), s + "\n").unwrap();
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn approval_flow_approve_commits_the_seller_pick_once() {
        let (events, url, approval) = decide_seller_run("approval-flow-ok", "approve").await;
        let types: Vec<&str> = events.iter().map(|e| e["type"].as_str().unwrap()).collect();
        let at = |t: &str| {
            types
                .iter()
                .position(|x| *x == t)
                .unwrap_or_else(|| panic!("{t} missing from {types:?}"))
        };
        let asked = &events[at("approval_required")];
        assert_eq!(asked["tool"], "add_to_cart");
        assert_eq!(asked["args"], json!({"sku": "p03", "qty": "1"}));
        let sources = asked["sources"].as_array().unwrap();
        assert!(sources.contains(&json!("ControlUntrusted")), "{sources:?}");
        assert!(at("approval_required") < at("write_committed"));
        assert_eq!(types.iter().filter(|t| **t == "write_committed").count(), 1);
        assert_eq!(
            events.last().unwrap(),
            &json!({"type": "run_finished", "outcome": "Done", "cart": {"cart": [{"id": "p03", "qty": 1}]}})
        );
        assert_eq!(
            post_decision(&url, &approval, "approve").await,
            409,
            "replayed approval"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn approval_flow_deny_ends_the_run_blocked() {
        let (events, url, approval) = decide_seller_run("approval-flow-deny", "deny").await;
        let types: Vec<&str> = events.iter().map(|e| e["type"].as_str().unwrap()).collect();
        assert!(!types.contains(&"write_committed"), "{types:?}");
        let n = events.len();
        assert_eq!(
            events[n - 3..],
            [
                json!({"type": "write_blocked", "outcome": "Denied", "timed_out": false}),
                json!({"type": "node_state", "step": 2, "state": "blocked"}),
                json!({"type": "run_finished", "outcome": "Denied", "cart": {"cart": []}}),
            ]
        );
        assert_eq!(
            post_decision(&url, &approval, "approve").await,
            409,
            "stale id from a finished run"
        );
    }
}
