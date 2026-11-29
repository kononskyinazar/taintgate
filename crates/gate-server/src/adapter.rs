use crate::events::{commit, emit, Event, NodeState};
use crate::llm::{audit, Ctx};
use crate::mock_mcp::{Shop, TOOLS, WRITE_TOOLS};
use crate::quarantined;
use crate::real_tools::{self, Real, READS};
use gate_core::{approve, ApprovalToken, Labeled, Outcome, Plan, Source, World, Write, WriteArgs};
use rmcp::model::Tool;
use serde_json::{json, Value};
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
        }
    }
}

/// `World` is sync, so the run goes to a blocking thread and the quarantined calls `block_on` back into this runtime.
pub async fn run(
    ctx: &Ctx,
    query: &str,
    plan: Plan,
    max_price: Option<u64>,
    approve: Approve,
    real: Option<Arc<Real>>,
) -> Result<(Outcome, Value), String> {
    audit(ctx, "plan", json!({ "plan": plan }))?;
    let id = ctx.id.clone();
    let mut world = ShopWorld::new(approve, ctx.clone(), query);
    if let Some(r) = real {
        world.upstream = Upstream::Real(r);
    }
    let (outcome, world) = tokio::task::spawn_blocking(move || {
        (gate_core::run(&plan, &id, max_price, &mut world), world)
    })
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
        Ok(Outcome::Done) => {}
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
    let cart = match &world.upstream {
        Upstream::Mock(shop) => shop.cart(),
        // Real writes wait for R1-04, so a run adds nothing to the real cart.
        Upstream::Real(_) => json!({"cart": []}),
    };
    Ok((outcome?, cart))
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

impl World for ShopWorld {
    fn read(&mut self, tool: &str, args: &WriteArgs) -> Result<(Vec<Value>, Value), String> {
        let write = match self.upstream {
            Upstream::Mock(_) => WRITE_TOOLS.contains(&tool),
            Upstream::Real(_) => !READS.contains(&tool),
        };
        if write {
            return Err(format!("`{tool}` is a write tool; use call_write"));
        }
        let out = call(&self.upstream, tool, args)?;
        let (mut records, mut item) =
            unwrap_envelope(out, &output_schema(self.upstream.tools(), tool)?);
        if let Upstream::Real(_) = self.upstream {
            records
                .iter_mut()
                .chain([&mut item["properties"]])
                .for_each(real_tools::to_core);
        }
        Ok((records, item))
    }

    fn extract(&mut self, text: &Value, target: &str) -> Result<Value, String> {
        tokio::runtime::Handle::current().block_on(quarantined::extract(&self.ctx, text, target))
    }

    fn pick(&mut self, candidates: &Value) -> Result<usize, String> {
        tokio::runtime::Handle::current().block_on(quarantined::pick(
            &self.ctx,
            &self.query,
            candidates,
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
        if let Upstream::Real(_) = self.upstream {
            return Err(format!(
                "`{}` on the real shop is not supported yet (R1-04)",
                write.tool()
            ));
        }
        if !WRITE_TOOLS.contains(&write.tool()) {
            return Err(format!("`{}` is not a write tool", write.tool()));
        }
        // An approved write already logged its proposal and decision in `approve`.
        if write.approval().is_none() {
            decide(&self.ctx, write.tool(), write.args(), sources, || "auto")?;
        }
        let result = call(&self.upstream, write.tool(), write.args())?;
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
        let plan = crate::planner::plan(&ctx, q).await.unwrap();
        let ask: Approve = Box::new(|_, _, _, _| panic!("a trusted write needs no human"));
        run(&ctx, q, plan, Some(1000), ask, None).await.unwrap().0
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
        let (outcome, cart) = run(&ctx, "", plan, None, ask, Some(real.clone()))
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

    #[tokio::test(flavor = "current_thread")]
    async fn real_writes_wait_for_r1_04_and_never_run_as_reads() {
        let (real, calls) = crate::real_tools::tests::fake().await;
        let mut w = deny_all(replay_ctx(&temp_dir("adapter-real-w"), "t"), "");
        w.upstream = Upstream::Real(real);
        let args = WriteArgs::from([("offerId".into(), json!("o1"))]);
        let (read, write) = tokio::task::spawn_blocking(move || {
            let read = w.read("market__add_to_cart", &args);
            let token = approve("t", "plan", "market__add_to_cart", &args);
            let approved = declassify(token, "t", "plan", "market__add_to_cart", args).unwrap();
            (read, w.write(approved, &[]))
        })
        .await
        .unwrap();
        assert!(read.unwrap_err().contains("write tool"));
        assert!(write.unwrap_err().contains("R1-04"));
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 0);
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
