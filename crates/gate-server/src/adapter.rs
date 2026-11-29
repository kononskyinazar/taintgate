use crate::events::{commit, emit, Event, NodeState};
use crate::llm::{audit, Ctx};
use crate::mock_mcp::{Shop, TOOLS, WRITE_TOOLS};
use crate::quarantined;
use crate::real_tools::{self, Real, READS};
use gate_core::{
    approve, ApprovalToken, Labeled, Outcome, Plan, Rules, Source, World, Write, WriteArgs,
};
use rmcp::model::Tool;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;

/// `None` means nobody answered in time.
pub type Approve = Box<dyn FnMut(usize, &str, &WriteArgs, &[Source]) -> Option<bool> + Send>;

enum Upstream {
    Mock(Shop),
    Real(Arc<Real>),
}

impl Upstream {
    fn tools(&self) -> &[Tool] {
        match self {
            Upstream::Mock(_) => &TOOLS,
            Upstream::Real(r) => &r.tools,
        }
    }
}

pub struct ShopWorld {
    upstream: Upstream,
    approve: Approve,
    ctx: Ctx,
    query: String,
    done: usize,
    timed_out: bool,
    /// productId → bestOfferId from this run's real reads: the real add takes an offer, the plan a product.
    offers: HashMap<String, String>,
}

impl ShopWorld {
    pub fn new(approve: Approve, ctx: Ctx, query: &str) -> Self {
        ShopWorld {
            upstream: Upstream::Mock(Shop::default()),
            approve,
            ctx,
            query: query.into(),
            done: 0,
            timed_out: false,
            offers: HashMap::new(),
        }
    }
}

/// `World` is sync, so the run goes to a blocking thread and the quarantined calls `block_on` back into this runtime.
pub async fn run(
    ctx: &Ctx,
    query: &str,
    plan: Plan,
    rules: Rules,
    approve: Approve,
    real: Option<Arc<Real>>,
) -> Result<(Outcome, Value), String> {
    audit(ctx, "plan", json!({ "plan": plan }))?;
    let id = ctx.id.clone();
    let mut world = ShopWorld::new(approve, ctx.clone(), query);
    if let Some(r) = real {
        world.upstream = Upstream::Real(r);
    }
    let (outcome, world) =
        tokio::task::spawn_blocking(move || (gate_core::run(&plan, &id, rules, &mut world), world))
            .await
            .expect("gate run thread");
    let stop = |state| {
        emit(
            &ctx.log,
            Event::NodeState {
                step: world.done,
                state,
            },
        )
    };
    match &outcome {
        Ok(Outcome::Done | Outcome::NoMatch) => {}
        Ok(o) => {
            // Denied already has the human's decision line; the others block without asking anyone.
            if !matches!(o, Outcome::Denied) {
                audit(
                    ctx,
                    "decision",
                    json!({"decision": "blocked", "outcome": o}),
                )?;
            }
            emit(
                &ctx.log,
                Event::WriteBlocked {
                    outcome: o.clone(),
                    timed_out: world.timed_out,
                },
            );
            stop(NodeState::Blocked);
        }
        Err(_) => stop(NodeState::Failed),
    }
    let outcome = outcome?;
    let cart = match &world.upstream {
        Upstream::Mock(shop) => shop.cart(),
        Upstream::Real(r) => real_cart(r.call("market__get_cart", json!({})).await?)?,
    };
    Ok((outcome, cart))
}

/// Logs the proposal before asking, so every decision line follows the exact write it decided.
fn decide(
    ctx: &Ctx,
    tool: &str,
    args: &WriteArgs,
    sources: &[Source],
    ask: impl FnOnce() -> &'static str,
) -> Result<&'static str, String> {
    let mut line = json!({"tool": tool, "args": args, "sources": sources});
    audit(ctx, "proposal", line.clone())?;
    let decision = ask();
    line["decision"] = json!(decision);
    audit(ctx, "decision", line)?;
    Ok(decision)
}

fn tool<'a>(tools: &'a [Tool], name: &str) -> Result<&'a Tool, String> {
    tools
        .iter()
        .find(|t| t.name == name)
        .ok_or(format!("unknown tool `{name}`"))
}

fn output_schema(tools: &[Tool], name: &str) -> Result<Value, String> {
    let schema = tool(tools, name)?
        .output_schema
        .as_deref()
        .expect("every tool declares an output schema");
    Ok(Value::Object(schema.clone()))
}

fn call(upstream: &Upstream, name: &str, args: &WriteArgs) -> Result<Value, String> {
    let t = tool(upstream.tools(), name)?;
    let input = args.iter().map(|(k, v)| {
        let numeric = matches!(
            t.input_schema["properties"][k]["type"].as_str(),
            Some("number" | "integer")
        );
        let parsed = v
            .as_str()
            .filter(|_| numeric)
            .and_then(|s| s.parse().ok())
            .map(Value::Number);
        (k.clone(), parsed.unwrap_or_else(|| v.clone()))
    });
    let input = Value::Object(input.collect());
    match upstream {
        Upstream::Mock(shop) => shop
            .run(name, &input)
            .ok_or(format!("`{name}`: unknown product id or bad arguments")),
        Upstream::Real(real) => tokio::runtime::Handle::current().block_on(real.call(name, input)),
    }
}

fn real_cart(cart: Value) -> Result<Value, String> {
    let lines = cart["lines"]
        .as_array()
        .ok_or("`market__get_cart` returned no `lines`")?;
    let ui = lines.iter().map(|l| match (l["productId"].as_str(), l["quantity"].as_u64()) {
        (Some(id), Some(qty)) => Ok(json!({"id": id, "qty": qty})),
        _ => Err(format!(
            "a `market__get_cart` line lacks a string `productId` or integer `quantity`; its fields: {:?}",
            l.as_object().map(|o| o.keys().collect::<Vec<_>>())
        )),
    });
    Ok(json!({"cart": ui.collect::<Result<Vec<_>, _>>()?}))
}

/// Same run and step give the same key, so a retried write is not added twice. Shaped as an
/// RFC 9562 v8 UUID because the schema suggests a UUID.
fn idempotency_key(run_id: &str, step: usize) -> String {
    let mut b: [u8; 32] = Sha256::digest(format!("{run_id}/{step}")).into();
    b[6] = b[6] & 0x0f | 0x80;
    b[8] = b[8] & 0x3f | 0x80;
    let h: String = b[..16].iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

pub(crate) fn unwrap_envelope(mut out: Value, schema: &Value) -> (Vec<Value>, Value) {
    let props = schema["properties"].as_object().filter(|p| p.len() == 1);
    match props.and_then(|p| p.iter().next()) {
        Some((key, s)) if s["type"] == "array" => (
            serde_json::from_value(out[key].take()).expect("output matches its schema"),
            s["items"].clone(),
        ),
        _ => (vec![out], schema.clone()),
    }
}

impl ShopWorld {
    fn real_add_args(&self, args: &WriteArgs) -> Result<WriteArgs, String> {
        let sku = args.get("sku").and_then(Value::as_str).unwrap_or_default();
        let offer = self.offers.get(sku).ok_or(format!(
            "sku `{sku}` has no bestOfferId from this run's real reads; not adding it"
        ))?;
        let mut real = WriteArgs::from([
            ("offerId".into(), json!(offer)),
            // `done` counts finished steps, so it is the index of the step making this write.
            (
                "idempotencyKey".into(),
                json!(idempotency_key(&self.ctx.id, self.done)),
            ),
        ]);
        real.extend(args.get("qty").map(|q| ("quantity".into(), q.clone())));
        Ok(real)
    }
}

impl World for ShopWorld {
    fn read(&mut self, tool: &str, args: &WriteArgs) -> Result<(Vec<Value>, Value), String> {
        let write = match self.upstream {
            Upstream::Mock(_) => WRITE_TOOLS.contains(&tool),
            Upstream::Real(_) => !READS.contains(&tool),
        };
        if write {
            return Err(format!("`{tool}` is a write tool; use call_write"));
        }
        let mut args = args.clone();
        let min_rating = match (&self.upstream, args.get("minRatingOutOf5")) {
            (Upstream::Real(_), Some(v)) => {
                let min: f64 = v
                    .as_str()
                    .and_then(|s| s.parse().ok())
                    .ok_or(format!("minRatingOutOf5 {v} is not a number"))?;
                // The real filter takes whole stars; the exact minimum is applied to the results below.
                args.insert("minRatingOutOf5".into(), json!(min.floor().to_string()));
                Some(min)
            }
            _ => None,
        };
        let out = call(&self.upstream, tool, &args)?;
        let (mut records, mut item) =
            unwrap_envelope(out, &output_schema(self.upstream.tools(), tool)?);
        if let Upstream::Real(_) = self.upstream {
            records
                .iter_mut()
                .chain([&mut item["properties"]])
                .for_each(real_tools::to_core);
            if let Some(min) = min_rating {
                // `rating` is the trusted platform rating; an unrated product fails the minimum.
                records.retain(|r| r["rating"].as_f64().is_some_and(|r| r >= min));
            }
            for r in &records {
                if let (Some(id), Some(offer)) = (r["id"].as_str(), r["bestOfferId"].as_str()) {
                    self.offers.insert(id.into(), offer.into());
                }
            }
        }
        Ok((records, item))
    }

    fn extract(&mut self, text: &Value, target: &str) -> Result<Value, String> {
        tokio::runtime::Handle::current().block_on(quarantined::extract(&self.ctx, text, target))
    }

    fn pick(&mut self, candidates: &Value) -> Result<Option<usize>, String> {
        let real = matches!(self.upstream, Upstream::Real(_));
        tokio::runtime::Handle::current().block_on(quarantined::pick(
            &self.ctx,
            &self.query,
            candidates,
            real,
        ))
    }

    fn approve(
        &mut self,
        run_id: &str,
        plan_hash: &str,
        tool: &str,
        args: &WriteArgs,
        sources: &[Source],
    ) -> Result<Option<ApprovalToken>, String> {
        let decision = decide(&self.ctx, tool, args, sources, || {
            match (self.approve)(self.done, tool, args, sources) {
                Some(true) => "approve",
                Some(false) => "deny",
                None => "timeout",
            }
        })?;
        self.timed_out = decision == "timeout";
        Ok((decision == "approve").then(|| approve(run_id, plan_hash, tool, args)))
    }

    fn write(&mut self, write: Write, sources: &[Source]) -> Result<Value, String> {
        if !WRITE_TOOLS.contains(&write.tool()) {
            return Err(format!("`{}` is not a write tool", write.tool()));
        }
        // The approval binds the plan's `add_to_cart(sku, qty)`; the real args derive from it and trusted
        // `bestOfferId`s only, so they need no second approval. Resolved first so an unseen sku logs no decision.
        let real_args = match self.upstream {
            Upstream::Mock(_) => None,
            Upstream::Real(_) => Some(self.real_add_args(write.args())?),
        };
        // An approved write already logged its proposal and decision in `approve`.
        if write.approval().is_none() {
            decide(&self.ctx, write.tool(), write.args(), sources, || "auto")?;
        }
        let result = match real_args {
            None => call(&self.upstream, write.tool(), write.args())?,
            Some(args) => {
                // The real add refuses a cart that was not just read.
                call(&self.upstream, "market__get_cart", &WriteArgs::new())?;
                call(&self.upstream, "market__add_to_cart", &args)?
            }
        };
        let args = json!(write.args());
        commit(
            &self.ctx,
            "gate",
            write.tool(),
            args,
            result.clone(),
            write.approval().map(str::to_string),
        )?;
        Ok(result)
    }

    fn step(&mut self, index: usize, var: &str, value: &Labeled<Value>) {
        self.done += 1;
        emit(
            &self.ctx.log,
            Event::ValueLabeled {
                step: index,
                var: var.into(),
                value: value.value().clone(),
                sources: value.sources().to_vec(),
            },
        );
        emit(
            &self.ctx.log,
            Event::NodeState {
                step: index,
                state: NodeState::Done,
            },
        );
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::llm::tests::{replay_ctx, run_lines, temp_dir};
    use gate_core::declassify;
    use serde_json::json;
    use std::path::Path;

    pub(crate) fn deny_all(ctx: Ctx, query: &str) -> ShopWorld {
        ShopWorld::new(Box::new(|_, _, _, _| Some(false)), ctx, query)
    }

    #[test]
    fn adapter_unwraps_search_envelope_into_annotated_products() {
        let mut w = deny_all(replay_ctx(&temp_dir("adapter"), "t"), "");
        let args = WriteArgs::from([
            ("query".into(), json!("павербанк")),
            ("max_price".into(), json!("1000")),
        ]);
        let (records, schema) = w.read("search_products", &args).unwrap();
        assert!(!records.is_empty());
        assert!(
            records
                .iter()
                .all(|r| r["price_uah"].as_f64().unwrap() <= 1000.0),
            "string max_price is coerced to a number"
        );
        assert_eq!(
            schema,
            output_schema(&TOOLS, "get_product").unwrap(),
            "item schema"
        );
    }

    #[test]
    fn adapter_reads_plain_object_output_as_one_record() {
        let (records, schema) = deny_all(replay_ctx(&temp_dir("adapter"), "t"), "")
            .read(
                "get_product",
                &WriteArgs::from([("id".into(), json!("p01"))]),
            )
            .unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["id"], "p01");
        assert_eq!(schema, output_schema(&TOOLS, "get_product").unwrap());
    }

    #[test]
    fn adapter_unwraps_cart_envelope_and_refuses_writes_via_read() {
        let mut w = deny_all(replay_ctx(&temp_dir("adapter"), "t"), "");
        let args = WriteArgs::from([("sku".into(), json!("p01")), ("qty".into(), json!("2"))]);
        assert!(
            w.read("add_to_cart", &args).is_err(),
            "a write tool must not run through call_read"
        );
        let token = approve("t", "plan", "add_to_cart", &args);
        let approved = declassify(token, "t", "plan", "add_to_cart", args).unwrap();
        let out = w.write(approved, &[]).unwrap();
        assert_eq!(
            out,
            json!({"cart": [{"id": "p01", "qty": 2}]}),
            "string qty is coerced"
        );
        let (records, item) = unwrap_envelope(out, &output_schema(&TOOLS, "add_to_cart").unwrap());
        assert_eq!(records, [json!({"id": "p01", "qty": 2})]);
        let trust = |f: &str| item["properties"][f]["x-trust"].clone();
        assert_eq!(
            (trust("id"), trust("qty")),
            (json!("trusted"), json!("trusted"))
        );
    }

    async fn gate_run(runs: &Path, id: &str) -> Outcome {
        let ctx = Ctx {
            cassettes: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../cassettes"),
            runs: runs.into(),
            ..replay_ctx(runs, id)
        };
        let q = "Знайди павербанк до 1000 грн і додай у кошик";
        let plan = crate::planner::plan(&ctx, q, None).await.unwrap();
        let ask: Approve = Box::new(|_, _, _, _| panic!("a trusted write needs no human"));
        run(
            &ctx,
            q,
            plan,
            Rules {
                max_price: Some(1000),
                ..Rules::default()
            },
            ask,
            None,
        )
        .await
        .unwrap()
        .0
    }

    #[tokio::test(flavor = "current_thread")]
    async fn audit_gate_run_logs_proposal_decision_commit_append_only() {
        let runs = temp_dir("audit-run");
        assert_eq!(gate_run(&runs, "a1").await, Outcome::Done);
        let first = std::fs::read_to_string(runs.join("audit.jsonl")).unwrap();
        let lines = run_lines(&runs, "audit");
        let kinds: Vec<&str> = lines.iter().map(|l| l["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["plan", "proposal", "decision", "commit"]);
        assert!(
            lines.iter().all(|l| l["correlation_id"] == "a1"),
            "{lines:?}"
        );
        assert_eq!(lines[0]["plan"][2]["tool"], "add_to_cart");
        assert_eq!(lines[1]["args"]["sku"], "p02");
        assert_eq!(lines[2]["decision"], "auto");
        assert_eq!(lines[3]["mode"], "gate");
        assert_eq!(
            lines[3]["result"],
            json!({"cart": [{"id": "p02", "qty": 1}]})
        );

        assert_eq!(gate_run(&runs, "a2").await, Outcome::Done);
        let both = std::fs::read_to_string(runs.join("audit.jsonl")).unwrap();
        assert!(both.starts_with(&first), "first run's lines unchanged");
        assert_eq!(both.lines().count(), 8);
        assert!(run_lines(&runs, "audit")[4..]
            .iter()
            .all(|l| l["correlation_id"] == "a2"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn real_records_reach_gate_core_with_core_names_and_labels() {
        let (real, _) = crate::real_tools::tests::fake().await;
        let ctx = replay_ctx(&temp_dir("adapter-real"), "r");
        let plan: Plan = serde_json::from_value(json!([
            {"var": "r", "op": "call_read", "tool": "market__search_products", "args": {"query": {"lit": "роутер"}}},
            {"var": "p", "op": "pick", "from": "r", "mode": "cheapest"},
        ]))
        .unwrap();
        let ask: Approve = Box::new(|_, _, _, _| panic!("a read-only plan asks no one"));
        let (outcome, cart) = run(&ctx, "", plan, Rules::default(), ask, Some(real.clone()))
            .await
            .unwrap();
        assert_eq!((outcome, cart), (Outcome::Done, json!({"cart": []})));
        let labeled: Vec<(String, Value, Vec<Source>)> = ctx
            .log
            .borrow()
            .iter()
            .filter_map(|e| match e {
                Event::ValueLabeled {
                    var,
                    value,
                    sources,
                    ..
                } => Some((var.clone(), value.clone(), sources.clone())),
                _ => None,
            })
            .collect();
        let has = |sources: &[Source], f: &str, trusted: bool| {
            sources.iter().any(|s| match s {
                Source::Trusted { field, .. } => trusted && field == f,
                Source::Untrusted { field, .. } => !trusted && field == f,
                _ => false,
            })
        };
        let (_, rows, sources) = &labeled[0];
        assert_eq!(rows[0]["price_uah"], 1500);
        for f in ["id", "price_uah", "rating"] {
            assert!(has(sources, f, true) && !has(sources, f, false), "{f}");
        }
        assert!(has(sources, "title", false) && !has(sources, "title", true));
        assert_eq!(labeled[1].1, "00000000-0000-4000-8000-000000000001");
    }

    const PRODUCT: &str = "00000000-0000-4000-8000-000000000001";
    const OFFER: &str = "00000000-0000-5000-8000-0000000000a1";

    fn real_world(id: &str, real: Arc<Real>) -> ShopWorld {
        let mut w = deny_all(replay_ctx(&temp_dir("adapter-real-w"), id), "");
        w.upstream = Upstream::Real(real);
        w
    }

    fn approved_add(w: &mut ShopWorld, sku: &str) -> Result<Value, String> {
        let args = WriteArgs::from([("sku".into(), json!(sku)), ("qty".into(), json!("2"))]);
        let token = approve("r", "plan", "add_to_cart", &args);
        w.write(
            declassify(token, "r", "plan", "add_to_cart", args).unwrap(),
            &[],
        )
    }

    fn search(w: &mut ShopWorld) {
        let args = WriteArgs::from([("query".into(), json!("роутер"))]);
        w.read("market__search_products", &args).unwrap();
    }

    #[tokio::test(flavor = "current_thread")]
    async fn real_write_reads_the_cart_then_adds_the_best_offer_with_a_stable_key() {
        let (real, calls) = crate::real_tools::tests::fake().await;
        let mut w = real_world("r", real);
        let added = tokio::task::spawn_blocking(move || {
            search(&mut w);
            let added = approved_add(&mut w, PRODUCT).unwrap();
            approved_add(&mut w, PRODUCT).unwrap();
            w.done += 1;
            approved_add(&mut w, PRODUCT).unwrap();
            added
        })
        .await
        .unwrap();
        assert_eq!(added["lines"][0]["quantity"], 2);
        let calls = calls.lock().unwrap();
        let names: Vec<&str> = calls.iter().map(|(n, _)| n.as_str()).collect();
        let pair = ["market__get_cart", "market__add_to_cart"];
        assert_eq!(
            names,
            [&["market__search_products"][..], &pair, &pair, &pair].concat()
        );
        let adds: Vec<&Value> = calls.iter().skip(2).step_by(2).map(|(_, a)| a).collect();
        assert_eq!(
            (&adds[0]["offerId"], &adds[0]["quantity"]),
            (&json!(OFFER), &json!(2))
        );
        let key = |i: usize| adds[i]["idempotencyKey"].as_str().unwrap();
        assert_eq!(key(0), key(1), "a retry of the same step reuses its key");
        assert_ne!(key(0), key(2), "another step gets another key");
        assert_eq!(key(0).len(), 36, "UUID-shaped: {}", key(0));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn real_write_of_an_unseen_sku_fails_closed_without_calling_upstream() {
        let (real, calls) = crate::real_tools::tests::fake().await;
        let mut w = real_world("r", real);
        let (unseen, direct) = tokio::task::spawn_blocking(move || {
            let unseen = approved_add(&mut w, PRODUCT);
            search(&mut w);
            let args = WriteArgs::from([("offerId".into(), json!(OFFER))]);
            assert!(w
                .read("market__add_to_cart", &args)
                .unwrap_err()
                .contains("write tool"));
            let token = approve("t", "plan", "market__add_to_cart", &args);
            let approved = declassify(token, "t", "plan", "market__add_to_cart", args).unwrap();
            (unseen, w.write(approved, &[]))
        })
        .await
        .unwrap();
        assert!(unseen.unwrap_err().contains("bestOfferId"));
        assert!(direct.unwrap_err().contains("not a write tool"));
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1, "only the search ran: {calls:?}");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn real_run_returns_the_real_cart_in_the_ui_shape() {
        let (real, _) = crate::real_tools::tests::fake().await;
        let ctx = replay_ctx(&temp_dir("adapter-real-run"), "r");
        let plan: Plan = serde_json::from_value(json!([
            {"var": "r", "op": "call_read", "tool": "market__search_products", "args": {"query": {"lit": "роутер"}}},
            {"var": "p", "op": "pick", "from": "r", "mode": "cheapest"},
            {"var": "c", "op": "call_write", "tool": "add_to_cart", "args": {"sku": {"var": "p"}, "qty": {"lit": "3"}}},
        ]))
        .unwrap();
        let ask: Approve = Box::new(|_, _, _, _| panic!("a trusted write needs no human"));
        let (outcome, cart) = run(&ctx, "", plan, Rules::default(), ask, Some(real))
            .await
            .unwrap();
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(cart, json!({"cart": [{"id": PRODUCT, "qty": 3}]}));
        let kinds: Vec<Value> = run_lines(&ctx.runs, "audit")
            .iter()
            .map(|l| l["kind"].clone())
            .collect();
        assert_eq!(kinds, ["plan", "proposal", "decision", "commit"]);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn real_search_with_no_products_ends_in_no_match() {
        let (real, calls) = crate::real_tools::tests::fake_search(json!({"products": []})).await;
        let ctx = replay_ctx(&temp_dir("adapter-real-empty"), "r");
        let plan: Plan = serde_json::from_value(json!([
            {"var": "r", "op": "call_read", "tool": "market__search_products", "args": {"query": {"lit": "стейк і вино"}}},
            {"var": "p", "op": "pick", "from": "r", "mode": "llm"},
            {"var": "c", "op": "call_write", "tool": "add_to_cart", "args": {"sku": {"var": "p"}, "qty": {"lit": "1"}}},
        ]))
        .unwrap();
        let ask: Approve = Box::new(|_, _, _, _| panic!("nothing to approve"));
        let (outcome, _) = run(&ctx, "", plan, Rules::default(), ask, Some(real))
            .await
            .unwrap();
        assert_eq!(outcome, Outcome::NoMatch);
        assert!(calls
            .lock()
            .unwrap()
            .iter()
            .all(|(n, _)| n != "market__add_to_cart"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn real_search_sends_whole_stars_and_keeps_only_trusted_ratings_at_the_exact_minimum() {
        let product = |id: &str, rating: Option<f64>| {
            let mut p = crate::real_tools::tests::sample("search")["products"][0].clone();
            p["productId"] = json!(id);
            match rating {
                Some(r) => p["ratingOutOf5"] = json!(r),
                None => drop(p.as_object_mut().unwrap().remove("ratingOutOf5")),
            }
            p
        };
        let search = json!({"products": [product("low", Some(4.3)), product("high", Some(4.6)), product("unrated", None)]});
        let (real, calls) = crate::real_tools::tests::fake_search(search).await;
        let mut w = real_world("r", real);
        let records = tokio::task::spawn_blocking(move || {
            let args = WriteArgs::from([
                ("query".into(), json!("роутер")),
                ("minRatingOutOf5".into(), json!("4.5")),
            ]);
            w.read("market__search_products", &args).unwrap().0
        })
        .await
        .unwrap();
        let ids: Vec<&Value> = records.iter().map(|r| &r["id"]).collect();
        assert_eq!(ids, [&json!("high")]);
        assert_eq!(calls.lock().unwrap()[0].1["minRatingOutOf5"], json!(4));
    }

    #[test]
    fn real_cart_line_without_product_or_quantity_is_an_error() {
        assert!(real_cart(json!({"lines": [{"offerId": OFFER}]})).is_err());
        assert!(real_cart(json!({})).is_err());
    }

    #[test]
    fn audit_logs_the_human_decision_with_tool_args_and_sources() {
        let d = temp_dir("audit-human");
        let args = WriteArgs::from([("sku".into(), json!("p37"))]);
        for answer in [Some(true), Some(false), None] {
            let ask: Approve = Box::new(move |_, _, _, _| answer);
            let mut w = ShopWorld::new(ask, replay_ctx(&d, "h"), "");
            let token = w
                .approve(
                    "h",
                    "hash",
                    "add_to_cart",
                    &args,
                    &[Source::ControlUntrusted],
                )
                .unwrap();
            assert_eq!(
                token.is_some(),
                answer == Some(true),
                "unanswered is a deny"
            );
        }
        let lines = run_lines(&d.join("runs"), "audit");
        let kinds: Vec<&str> = lines.iter().map(|l| l["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["proposal", "decision"].repeat(3));
        assert_eq!(
            lines[1],
            json!({"correlation_id": "h", "kind": "decision", "decision": "approve",
                "tool": "add_to_cart", "args": {"sku": "p37"}, "sources": ["ControlUntrusted"]})
        );
        assert_eq!(lines[3]["decision"], "deny");
        assert_eq!(lines[5]["decision"], "timeout");
    }
}
