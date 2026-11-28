use crate::events::{commit, emit, Event, NodeState};
use crate::llm::{audit, Ctx};
use crate::mock_mcp::{Shop, TOOLS, WRITE_TOOLS};
use crate::quarantined;
use gate_core::{approve, ApprovalToken, Labeled, Outcome, Plan, Source, World, Write, WriteArgs};
use rmcp::model::Tool;
use serde_json::{json, Value};

/// The human's decision on a write that touched untrusted data: plan step, tool, exact args, provenance.
/// `None` means nobody answered in time.
pub type Approve = Box<dyn FnMut(usize, &str, &WriteArgs, &[Source]) -> Option<bool> + Send>;

pub struct ShopWorld {
    pub shop: Shop,
    approve: Approve,
    ctx: Ctx,
    query: String,
    done: usize,
    timed_out: bool,
}

impl ShopWorld {
    pub fn new(approve: Approve, ctx: Ctx, query: &str) -> Self {
        ShopWorld {
            shop: Shop::default(),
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
) -> Result<(Outcome, Value), String> {
    audit(ctx, "plan", json!({ "plan": plan }))?;
    let id = ctx.id.clone();
    let mut world = ShopWorld::new(approve, ctx.clone(), query);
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
    Ok((outcome?, world.shop.cart()))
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

fn tool(name: &str) -> Result<&'static Tool, String> {
    TOOLS
        .iter()
        .find(|t| t.name == name)
        .ok_or(format!("unknown tool `{name}`"))
}

fn output_schema(name: &str) -> Result<Value, String> {
    let schema = tool(name)?
        .output_schema
        .as_deref()
        .expect("every tool declares an output schema");
    Ok(Value::Object(schema.clone()))
}

fn call(shop: &Shop, name: &str, args: &WriteArgs) -> Result<Value, String> {
    let t = tool(name)?;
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
    shop.run(name, &Value::Object(input.collect()))
        .ok_or(format!("`{name}`: unknown product id or bad arguments"))
}

fn unwrap_envelope(mut out: Value, schema: &Value) -> (Vec<Value>, Value) {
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
        if WRITE_TOOLS.contains(&tool) {
            return Err(format!("`{tool}` is a write tool; use call_write"));
        }
        let out = call(&self.shop, tool, args)?;
        Ok(unwrap_envelope(out, &output_schema(tool)?))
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
        if !WRITE_TOOLS.contains(&write.tool.as_str()) {
            return Err(format!("`{}` is not a write tool", write.tool));
        }
        // An approved write already logged its proposal and decision in `approve`.
        if write.approval.is_none() {
            decide(&self.ctx, &write.tool, &write.args, sources, || "auto")?;
        }
        let result = call(&self.shop, &write.tool, &write.args)?;
        let args = json!(write.args);
        commit(
            &self.ctx,
            "gate",
            &write.tool,
            args,
            result.clone(),
            write.approval,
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
    use gate_core::{call_write, declassify};
    use serde_json::json;
    use std::path::Path;

    pub(crate) fn deny_all(ctx: Ctx, query: &str) -> ShopWorld {
        ShopWorld::new(Box::new(|_, _, _, _| Some(false)), ctx, query)
    }

    fn sources(schema: &Value, tool: &str, record: &Value) -> Vec<(String, Vec<Source>)> {
        let id = record["id"].as_str().unwrap();
        let fields = record.as_object().unwrap().keys();
        fields
            .map(|f| match schema["properties"][f]["x-trust"].as_str() {
                Some("trusted") => (f.clone(), trusted(tool, f)),
                _ => (
                    f.clone(),
                    vec![Source::Untrusted {
                        tool: tool.into(),
                        field: f.clone(),
                        record_id: id.into(),
                    }],
                ),
            })
            .collect()
    }

    fn trusted(tool: &str, field: &str) -> Vec<Source> {
        vec![Source::Trusted {
            tool: tool.into(),
            field: field.into(),
        }]
    }

    #[test]
    fn adapter_unwraps_search_envelope_into_labeled_products() {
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
        for r in &records {
            let id = r["id"].as_str().unwrap();
            for (field, got) in sources(&schema, "search_products", r) {
                let want = match field.as_str() {
                    "id" | "price_uah" | "rating" => trusted("search_products", &field),
                    "title" | "description" | "seller" => {
                        vec![Source::Untrusted {
                            tool: "search_products".into(),
                            field: field.clone(),
                            record_id: id.into(),
                        }]
                    }
                    other => panic!("unexpected field {other}"),
                };
                assert_eq!(got, want, "{id}.{field}");
            }
        }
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
        let labeled = sources(&schema, "get_product", &records[0]);
        assert!(labeled.contains(&("id".into(), trusted("get_product", "id"))));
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
        let out = w.write(call_write("add_to_cart", approved), &[]).unwrap();
        assert_eq!(
            out,
            json!({"cart": [{"id": "p01", "qty": 2}]}),
            "string qty is coerced"
        );
        let (records, item) = unwrap_envelope(out, &output_schema("add_to_cart").unwrap());
        assert_eq!(
            sources(&item, "add_to_cart", &records[0]),
            [
                ("id".to_string(), trusted("add_to_cart", "id")),
                ("qty".to_string(), trusted("add_to_cart", "qty")),
            ]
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
        run(&ctx, q, plan, Some(1000), ask).await.unwrap().0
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
