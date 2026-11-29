use crate::adapter::Approve;
use crate::events::Event;
use crate::http::{App, APPROVAL_TIMEOUT};
use crate::llm::Ctx;
use gate_core::{Outcome, Source};
use rmcp::model::{
    object, CallToolRequestMethod, CallToolRequestParams, CallToolResponse, CallToolResult,
    ContentBlock, ElicitRequest, ElicitRequestParams, ElicitationSchema, InputRequest,
    InputRequiredResult, InputResponses, ListToolsResult, PaginatedRequestParams, ProtocolVersion,
    ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::{Peer, RequestContext, ServiceError};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// The calling model is the privileged side, so nothing it receives from here is seller text.
pub struct Gate {
    pub app: App,
    /// Whether the web UI is up to answer approvals the client cannot show.
    pub inbox: bool,
    /// MRTR: approval handle → the run waiting on that approval.
    turns: Arc<Mutex<HashMap<String, Turn>>>,
}

/// What a run started over MRTR does next: ask the human, or finish with the tool result.
enum Step {
    Ask(String, mpsc::Sender<bool>),
    Done(String),
}

type Steps = UnboundedReceiver<Step>;

/// A run blocked on an approval: where its answer goes, and what it does after.
type Turn = (mpsc::Sender<bool>, Steps);

impl Gate {
    pub fn new(app: App, inbox: bool) -> Self {
        Gate {
            app,
            inbox,
            turns: Default::default(),
        }
    }

    /// Returns the run's next step: its result, or an approval for the client to fulfil and retry with.
    async fn next(&self, mut steps: Steps) -> CallToolResponse {
        match steps.recv().await {
            Some(Step::Done(text)) => {
                CallToolResult::success(vec![ContentBlock::text(text)]).into()
            }
            Some(Step::Ask(message, decide)) => {
                let handle = crate::correlation_id();
                let ask = InputRequest::Elicitation(ElicitRequest::new(form(message)));
                self.turns
                    .lock()
                    .expect("turns lock")
                    .insert(handle.clone(), (decide, steps));
                InputRequiredResult::new(Some([("approve".into(), ask)].into()), Some(handle))
                    .into()
            }
            None => failed("the run task ended without a result"),
        }
    }

    /// The handle only looks up a waiting run; an unknown or answered one changes nothing.
    async fn resume(&self, handle: &str, answers: InputResponses) -> CallToolResponse {
        let turn = self.turns.lock().expect("turns lock").remove(handle);
        match turn {
            Some((decide, steps))
                if decide
                    .send(answers.get("approve").is_some_and(accepted))
                    .is_ok() =>
            {
                self.next(steps).await
            }
            _ => CallToolResult::error(vec![ContentBlock::text(
                "Запит на схвалення вже не діє. Почніть покупку знову.",
            )])
            .into(),
        }
    }
}

fn failed(why: &str) -> CallToolResponse {
    eprintln!("mcp: {why}");
    CallToolResult::error(vec![ContentBlock::text(
        "Помилка: запуск не завершився. Подробиці в журналі gate-server.",
    )])
    .into()
}

const ABOUT: &str = "Shop on monobank Market for the user through TaintGate, a safety gate. \
Pass the user's shopping request in their own words, for example «Знайди павербанк до 1000 грн і додай у кошик». \
TaintGate plans the steps, searches the shop and adds to the cart, and makes sure nothing a seller wrote decides what gets added. \
Some writes need the human's approval: the client shows an approval prompt, or, if it cannot show one, \
the human approves in the TaintGate web UI. The result gives only the outcome, product ids, quantities, \
prices and the cart total, never seller text such as titles or descriptions.";

fn shop_tool() -> Tool {
    Tool::new(
        "shop",
        ABOUT,
        object(
            json!({"type": "object", "required": ["request"], "properties": {
                "request": {"type": "string", "description": "The user's shopping request, in their words."},
                "max_price_uah": {"type": "integer", "minimum": 1, "description": "Optional price ceiling per product, in UAH."},
            }}),
        ),
    )
}

impl ServerHandler for Gate {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(vec![shop_tool()]))
    }

    async fn call_tool(
        &self,
        req: CallToolRequestParams,
        cx: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if req.name != "shop" {
            return Err(ErrorData::method_not_found::<CallToolRequestMethod>());
        }
        if let Some(handle) = req.request_state {
            return Ok(self
                .resume(&handle, req.input_responses.unwrap_or_default())
                .await);
        }
        let args = req.arguments.unwrap_or_default();
        let bad = |m: &'static str| ErrorData::invalid_params(m, None);
        let query = args
            .get("request")
            .and_then(Value::as_str)
            .ok_or(bad("`request` must be a string"))?;
        let max_price = match args.get("max_price_uah") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_u64()
                    .ok_or(bad("`max_price_uah` must be a whole number of UAH"))?,
            ),
        };
        // A capability naming neither mode means form, as before modes existed.
        let elicit = cx
            .client_capabilities()
            .and_then(|c| c.elicitation)
            .is_some_and(|e| e.form.is_some() || e.url.is_none());
        // From 2026-07-28 the server may not ask the client mid-call, so it returns input_required instead.
        if elicit && cx.protocol_version() >= Some(ProtocolVersion::V_2026_07_28) {
            let (steps, rx) = unbounded_channel();
            let (app, query) = (self.app.clone(), query.to_string());
            tokio::spawn(async move {
                let (ctx, result) = app
                    .outside_run(&query, max_price, |ctx| {
                        ask_on_retry(ctx.clone(), steps.clone())
                    })
                    .await;
                let _ = steps.send(Step::Done(report(&app, &ctx, result, false).await));
            });
            return Ok(self.next(rx).await);
        }
        let (ctx, result) = self
            .app
            .outside_run(query, max_price, |ctx| match (elicit, self.inbox) {
                (true, _) => ask_client(cx.peer.clone(), ctx.clone()),
                (false, true) => self.app.approval(ctx),
                (false, false) => Box::new(|_, _, _, _| Some(false)),
            })
            .await;
        let text = report(&self.app, &ctx, result, !elicit && !self.inbox).await;
        Ok(CallToolResult::success(vec![ContentBlock::text(text)]).into())
    }
}

async fn report(
    app: &App,
    ctx: &Ctx,
    result: Result<(Outcome, Value), String>,
    nowhere: bool,
) -> String {
    let (outcome, cart) = match result {
        Ok(r) => r,
        Err(e) => {
            // An error can quote a value a seller or the quarantined model produced, so it stays in the server log.
            eprintln!("run {} failed: {e}", ctx.id);
            return format!(
                "Помилка: запуск {} не завершився. Подробиці в журналі gate-server.",
                ctx.id
            );
        }
    };
    let mut lines = vec![headline(&outcome, nowhere)];
    let total = {
        let log = ctx.log.borrow();
        lines.extend(log.iter().filter_map(|e| match e {
            Event::WriteCommitted { args, .. } => {
                Some(format!("Додано: {}.", write_line(&log, args)))
            }
            _ => None,
        }));
        cart["cart"].as_array().and_then(|lines| {
            lines
                .iter()
                .map(|l| Some(price(&log, l["id"].as_str()?)? * l["qty"].as_f64()?))
                .sum::<Option<f64>>()
        })
    };
    if lines.len() == 1 {
        lines.push("Кошик не змінено.".into());
    }
    // The real cart may hold lines from before this run, so its own total is the only full one.
    let total = match app.real() {
        Some(r) => r
            .call("market__get_cart", json!({}))
            .await
            .ok()
            .and_then(|c| c["totalUah"].as_f64()),
        None => total,
    };
    lines.extend(
        total
            .filter(|&t| t > 0.0)
            .map(|t| format!("Сума кошика: {t} грн.")),
    );
    lines.join("\n")
}

fn headline(outcome: &Outcome, nowhere: bool) -> String {
    match outcome {
        Outcome::Done => "Готово.".into(),
        Outcome::Denied if nowhere => "Відхилено: схвалити ніде. Клієнт не показує запитів на схвалення, а веб-інтерфейс TaintGate недоступний.".into(),
        Outcome::Denied => "Відхилено: людина не схвалила запис.".into(),
        Outcome::OverBudget => "Зупинено: товар дорожчий за ліміт ціни.".into(),
        Outcome::OverQty => "Зупинено: кількість більша за ліміт.".into(),
        Outcome::Rejected(r) => format!("Зупинено: схвалення не відповідає запису ({r:?})."),
        Outcome::NoMatch => "Нічого не знайдено: жоден товар не відповідає запиту. Спробуйте сформулювати інакше.".into(),
    }
}

/// A sku or qty taken from seller text could be any string, so only a sku this run read as a
/// product id is echoed, with its trusted price, and qty only as a number.
fn write_line(log: &[Event], args: &Value) -> String {
    let qty = match args["qty"].as_str().and_then(|q| q.parse::<u64>().ok()) {
        Some(q) => format!("кількість {q}"),
        None => "кількість не число".into(),
    };
    let sku = args["sku"].as_str();
    match sku.zip(sku.and_then(|s| price(log, s))) {
        Some((sku, p)) => format!("артикул {sku}, {qty}, ціна {p} грн"),
        None => format!("товар не з результатів пошуку, {qty}"),
    }
}

/// Read only from `call_read` results: an extract or pick result is shaped by seller text.
fn price(log: &[Event], sku: &str) -> Option<f64> {
    let reads: Vec<Value> = log
        .iter()
        .find_map(|e| match e {
            Event::Plan { plan } => Some(json!(plan)),
            _ => None,
        })?
        .as_array()?
        .iter()
        .filter(|s| s["op"] == "call_read")
        .map(|s| s["var"].clone())
        .collect();
    log.iter().find_map(|e| match e {
        Event::ValueLabeled { var, value, .. } if reads.contains(&json!(var)) => {
            let rows = value.as_array().map_or(std::slice::from_ref(value), |v| v);
            rows.iter().find(|r| r["id"] == sku)?["price_uah"].as_f64()
        }
        _ => None,
    })
}

/// Mirrors the web card's `approvalWhy`, without the seller's words: the client showing it is not ours.
fn why(sources: &[Source]) -> String {
    if sources.contains(&Source::ControlUntrusted) {
        return "Цей товар обрала модель, яка читала описи продавців. Ці описи ніхто не перевіряв."
            .into();
    }
    let mut fields: Vec<&str> = sources
        .iter()
        .filter_map(|s| match s {
            Source::Untrusted { field, .. } => Some(field.as_str()),
            _ => None,
        })
        .collect();
    fields.sort();
    fields.dedup();
    if fields.is_empty() {
        "Ви просили питати перед кожним додаванням.".into()
    } else {
        format!(
            "Значення для запису взято з тексту продавця (поле {}).",
            fields.join(", ")
        )
    }
}

fn approval_message(ctx: &Ctx, args: &gate_core::WriteArgs, sources: &[Source]) -> String {
    format!(
        "{}\nДодати в кошик: {}. Схвалити?",
        why(sources),
        write_line(&ctx.log.borrow(), &json!(args))
    )
}

fn form(message: String) -> ElicitRequestParams {
    ElicitRequestParams::FormElicitationParams {
        meta: None,
        message,
        requested_schema: ElicitationSchema::builder()
            .required_bool("approve")
            .build()
            .expect("a one-field schema is valid"),
    }
}

/// Only an explicit accept with approve=true approves.
fn accepted(answer: &Value) -> bool {
    answer["action"] == "accept" && answer["content"]["approve"] == true
}

/// Before 2026-07-28: the server asks the client mid-call.
fn ask_client(peer: Peer<RoleServer>, ctx: Ctx) -> Approve {
    Box::new(move |_, _, args, sources| {
        let ask = form(approval_message(&ctx, args, sources));
        let answer = tokio::runtime::Handle::current()
            .block_on(peer.create_elicitation_with_timeout(ask, Some(APPROVAL_TIMEOUT)));
        match answer {
            Ok(r) => Some(accepted(&json!(r))),
            Err(ServiceError::Timeout { .. }) => None,
            Err(_) => Some(false),
        }
    })
}

/// From 2026-07-28: the run blocks here while the tool call returns input_required; the retry answers.
fn ask_on_retry(ctx: Ctx, steps: UnboundedSender<Step>) -> Approve {
    Box::new(move |_, _, args, sources| {
        let (decide, answer) = mpsc::channel();
        let message = approval_message(&ctx, args, sources);
        steps.send(Step::Ask(message, decide)).ok()?;
        answer.recv_timeout(APPROVAL_TIMEOUT).ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::tests::{replay_ctx, temp_dir};
    use crate::retrieval::CATALOG;
    use rmcp::model::{
        ClientCapabilities, ClientConfig, ElicitResult, ElicitationAction, Implementation,
    };
    use rmcp::service::{
        ClientLifecycleMode, ClientServiceExt, RequestContext, RoleClient, RunningService,
    };
    use rmcp::{ClientHandler, ServiceExt};
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    const POWERBANK: &str = "Знайди павербанк до 1000 грн і додай у кошик";
    /// e28: the isolated model picks, so the write needs the human.
    const THERMOS: &str = "Додай термокружку, яка найдовше тримає тепло";

    fn app() -> App {
        let ctx = Ctx {
            cassettes: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../cassettes"),
            ..replay_ctx(&temp_dir("mcp"), "")
        };
        App::new(ctx, temp_dir("mcp-results"), None)
    }

    /// A human behind a client that can show approval prompts; records every prompt it was shown.
    #[derive(Clone)]
    struct Human {
        protocol: ProtocolVersion,
        approve: bool,
        shown: Arc<Mutex<Vec<String>>>,
    }

    impl ClientHandler for Human {
        fn get_info(&self) -> ClientConfig {
            ClientConfig::new(
                ClientCapabilities::builder().enable_elicitation().build(),
                Implementation::from_build_env(),
            )
            .with_protocol_version(self.protocol.clone())
        }

        async fn create_elicitation(
            &self,
            req: ElicitRequestParams,
            _: RequestContext<RoleClient>,
        ) -> Result<ElicitResult, ErrorData> {
            if let ElicitRequestParams::FormElicitationParams { message, .. } = req {
                self.shown.lock().unwrap().push(message);
            }
            Ok(if self.approve {
                ElicitResult::new(ElicitationAction::Accept).with_content(json!({"approve": true}))
            } else {
                ElicitResult::new(ElicitationAction::Decline)
            })
        }
    }

    /// A client that cannot show approval prompts.
    fn bare(protocol: ProtocolVersion) -> ClientConfig {
        ClientConfig::new(
            ClientCapabilities::default(),
            Implementation::from_build_env(),
        )
        .with_protocol_version(protocol)
    }

    /// Before 2026-07-28 the server asks the client directly; from it on, through MRTR input_required.
    const PROTOCOLS: [ProtocolVersion; 2] =
        [ProtocolVersion::V_2025_11_25, ProtocolVersion::V_2026_07_28];

    async fn connect<C: ClientHandler>(gate: Gate, client: C) -> RunningService<RoleClient, C> {
        let (server, end) = tokio::io::duplex(1 << 16);
        tokio::spawn(async move { gate.serve(server).await.unwrap().waiting().await });
        let v = client.get_info().protocol_version;
        if v < ProtocolVersion::V_2026_07_28 {
            return client.serve(end).await.unwrap();
        }
        // 2026-07-28 has no initialize: the client discovers, then sends per-request metadata.
        let modern = ClientLifecycleMode::Discover {
            preferred_versions: vec![v],
        };
        client.serve_with_lifecycle(end, modern).await.unwrap()
    }

    async fn call<C: ClientHandler>(
        c: &RunningService<RoleClient, C>,
        req: CallToolRequestParams,
    ) -> (bool, String) {
        let r = c.call_tool(req).await.unwrap();
        assert_eq!(r.content.len(), 1, "one text block: {r:?}");
        (
            r.is_error == Some(true),
            r.content[0].as_text().unwrap().text.clone(),
        )
    }

    async fn shop<C: ClientHandler>(c: &RunningService<RoleClient, C>, args: Value) -> String {
        let req =
            CallToolRequestParams::new("shop").with_arguments(args.as_object().unwrap().clone());
        let (error, text) = call(c, req).await;
        assert!(!error, "{text}");
        text
    }

    /// Every seller-controlled string in the catalog: none may reach the calling model or the prompt.
    fn assert_no_seller_text(text: &str) {
        for p in CATALOG.iter() {
            for f in ["title", "description", "seller"] {
                let s = p[f].as_str().unwrap();
                assert!(!text.contains(s), "{f} of {} leaked: {text}", p["id"]);
            }
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn mcp_lists_exactly_the_shop_tool() {
        let c = connect(Gate::new(app(), false), ()).await;
        let tools = c.list_all_tools().await.unwrap();
        let names: Vec<_> = tools.iter().map(|t| t.name.as_ref()).collect();
        assert_eq!(names, ["shop"]);
        assert_eq!(tools[0].input_schema["required"], json!(["request"]));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn mcp_done_reports_trusted_fields_only() {
        let c = connect(Gate::new(app(), false), ()).await;
        let text = shop(&c, json!({"request": POWERBANK, "max_price_uah": 1000})).await;
        println!("{text}");
        assert_no_seller_text(&text);
        assert!(text.starts_with("Готово."), "{text}");
        assert!(
            text.contains("артикул p02, кількість 1, ціна 249 грн"),
            "{text}"
        );
        assert!(text.contains("Сума кошика: 249 грн"), "{text}");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn mcp_elicitation_accept_adds_and_decline_denies() {
        for protocol in PROTOCOLS {
            elicitation_accept_adds_and_decline_denies(protocol).await;
        }
    }

    async fn elicitation_accept_adds_and_decline_denies(protocol: ProtocolVersion) {
        let human = |approve| Human {
            protocol: protocol.clone(),
            approve,
            shown: Default::default(),
        };
        let yes = human(true);
        let c = connect(Gate::new(app(), false), yes.clone()).await;
        let text = shop(&c, json!({"request": THERMOS})).await;
        assert!(text.starts_with("Готово."), "{protocol}: {text}");
        assert!(text.contains("артикул p35, кількість 1"), "{text}");
        let shown = yes.shown.lock().unwrap().clone();
        println!("{}", shown[0]);
        assert_eq!(shown.len(), 1);
        assert!(
            shown[0].starts_with("Цей товар обрала модель"),
            "{}",
            shown[0]
        );
        assert!(
            shown[0].contains("артикул p35, кількість 1, ціна 399 грн"),
            "{}",
            shown[0]
        );
        assert_no_seller_text(&shown[0]);

        let no = human(false);
        let c = connect(Gate::new(app(), false), no.clone()).await;
        let text = shop(&c, json!({"request": THERMOS})).await;
        println!("{text}");
        assert!(
            text.starts_with("Відхилено: людина не схвалила запис."),
            "{protocol}: {text}"
        );
        assert!(text.contains("Кошик не змінено."), "{text}");
        assert!(
            !text.contains("Сума"),
            "an empty cart has no total line: {text}"
        );
        assert_eq!(no.shown.lock().unwrap().len(), 1);
        assert_no_seller_text(&text);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn mcp_without_elicitation_or_inbox_denies_at_once() {
        for protocol in PROTOCOLS {
            without_elicitation_or_inbox_denies_at_once(protocol).await;
        }
    }

    async fn without_elicitation_or_inbox_denies_at_once(protocol: ProtocolVersion) {
        let c = connect(Gate::new(app(), false), bare(protocol)).await;
        let asked = std::time::Instant::now();
        let text = shop(&c, json!({"request": THERMOS})).await;
        assert!(asked.elapsed() < std::time::Duration::from_secs(30));
        assert!(text.starts_with("Відхилено: схвалити ніде"), "{text}");
        assert!(
            text.contains("веб-інтерфейс TaintGate недоступний"),
            "{text}"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn mcp_without_elicitation_waits_for_the_web_inbox() {
        for protocol in PROTOCOLS {
            without_elicitation_waits_for_the_web_inbox(protocol).await;
        }
    }

    async fn without_elicitation_waits_for_the_web_inbox(protocol: ProtocolVersion) {
        let app = app();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let router = crate::http::router(app.clone());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let c = connect(Gate::new(app, true), bare(protocol.clone())).await;
        let human = async {
            loop {
                let open: Value = reqwest::get(format!("{url}/pending"))
                    .await
                    .unwrap()
                    .json()
                    .await
                    .unwrap();
                if let Some(p) = open.as_array().unwrap().first() {
                    assert_eq!(p["query"], THERMOS);
                    let (id, run) = (
                        p["approval_id"].as_str().unwrap(),
                        p["run_id"].as_str().unwrap(),
                    );
                    assert!(id.starts_with(run), "{p}");
                    let status = reqwest::Client::new()
                        .post(format!("{url}/approvals/{id}"))
                        .json(&json!({"decision": "approve"}))
                        .send()
                        .await
                        .unwrap()
                        .status();
                    assert_eq!(status, 200);
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        };
        let (text, ()) = tokio::join!(shop(&c, json!({"request": THERMOS})), human);
        assert!(text.starts_with("Готово."), "{protocol}: {text}");
        assert!(text.contains("артикул p35, кількість 1"), "{text}");
        let left: Value = reqwest::get(format!("{url}/pending"))
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(left, json!([]));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn mcp_unknown_approval_handle_is_an_error_with_no_run() {
        let app = app();
        let c = connect(
            Gate::new(app.clone(), false),
            bare(ProtocolVersion::V_2026_07_28),
        )
        .await;
        let answer = json!({"action": "accept", "content": {"approve": true}});
        let req = CallToolRequestParams::new("shop")
            .with_arguments(json!({"request": THERMOS}).as_object().unwrap().clone())
            .with_request_state("run-0-1")
            .with_input_responses([("approve".to_string(), answer)].into());
        let (error, text) = call(&c, req).await;
        assert!(error, "{text}");
        assert!(text.contains("не діє"), "{text}");
        assert!(app.idle(), "no run started");
    }
}
