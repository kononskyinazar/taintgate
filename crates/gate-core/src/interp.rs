use crate::trust::{extract, label_record, pick_llm, Row};
use crate::{call_write, declassify, ApprovalToken, Arg, Args, Labeled, Op, PickMode, Plan, Rejected, Source, Trusted, Write, WriteArgs};
use serde_json::{Map, Value};
use std::collections::HashMap;

pub trait World {
    /// The tool's records plus its output schema, whose `x-trust` annotations label each field.
    fn read(&mut self, tool: &str, args: &WriteArgs) -> Result<(Vec<Value>, Value), String>;
    fn extract(&mut self, text: &Value, target: &str) -> Result<Value, String>;
    /// `None`: no candidate is what the user asked for, which may only stop the run.
    fn pick(&mut self, candidates: &Value) -> Result<Option<usize>, String>;
    /// Blocks until the human answers, so a server runs `run` on a blocking thread. On approve it
    /// mints with `approve(run_id, plan_hash, tool, args)` over exactly what the human was shown.
    fn approve(&mut self, run_id: &str, plan_hash: &str, tool: &str, args: &WriteArgs, sources: &[Source]) -> Result<Option<ApprovalToken>, String>;
    fn write(&mut self, write: Write, sources: &[Source]) -> Result<Value, String>;
    fn step(&mut self, _index: usize, _var: &str, _value: &Labeled<Value>) {}
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, ts_rs::TS)]
pub enum Outcome {
    Done,
    Denied,
    OverBudget,
    OverQty,
    Rejected(Rejected),
    NoMatch,
}

enum Val {
    Rows(Vec<Row>),
    One(Labeled<Value>),
}

fn user<T>(value: T) -> Labeled<T> {
    Labeled { value, sources: vec![Source::User] }
}

fn gather<T, C: Default + Extend<T>>(items: impl IntoIterator<Item = Labeled<T>>) -> Labeled<C> {
    let empty = Labeled { value: C::default(), sources: Default::default() };
    items.into_iter().fold(empty, |acc, l| acc.combine(l, |mut c, v| {
        c.extend([v]);
        c
    }))
}

fn flat_rows(rows: &[Row]) -> Labeled<Value> {
    let objects = rows.iter().map(|row| {
        let fields = row.iter().map(|(f, l)| l.clone().map(|v| (f.clone(), v)));
        gather::<_, Map<_, _>>(fields).map(Value::Object)
    });
    gather::<_, Vec<_>>(objects).map(Value::Array)
}

fn flat(val: &Val) -> Labeled<Value> {
    match val {
        Val::One(l) => l.clone(),
        Val::Rows(rows) => flat_rows(rows),
    }
}

fn field<'a>(row: &'a Row, name: &str) -> Option<&'a Labeled<Value>> {
    row.iter().find(|(f, _)| f == name).map(|(_, l)| l)
}

fn num(row: &Row, name: &str) -> Option<f64> {
    field(row, name)?.value.as_f64()
}

/// Fails closed on the field's own `x-trust` label, not the read's steer sources: a steered read still shows the real price.
fn trusted<'a>(row: &'a Row, name: &str) -> Option<&'a Value> {
    let l = field(row, name)?;
    let trusted = l.sources.iter().any(|s| matches!(s, Source::Trusted { field, .. } if field == name));
    let untrusted = l.sources.iter().any(|s| matches!(s, Source::Untrusted { field, .. } if field == name));
    (trusted && !untrusted).then_some(&l.value)
}

fn arg(vars: &HashMap<&str, Val>, a: &Arg) -> Labeled<Value> {
    match a {
        // Literals count as User only because the planner sees nothing but the user query (P3-03).
        Arg::Lit(s) => user(Value::String(s.clone())),
        Arg::Var(v) => flat(&vars[v.as_str()]),
    }
}

fn resolve(vars: &HashMap<&str, Val>, args: &Args) -> Labeled<WriteArgs> {
    gather(args.iter().map(|(k, a)| arg(vars, a).map(|v| (k.clone(), v))))
}

/// The choice is steered by every value it compared, so the chosen `id` carries their sources too.
fn pick(from: &str, rows: &[Row], mode: &PickMode, vars: &HashMap<&str, Val>, world: &mut impl World) -> Result<Option<Labeled<Value>>, String> {
    let none = || format!("pick from `{from}` chose no record");
    let best = |f, max: bool| rows.iter().filter_map(|r| Some((num(r, f)? * if max { -1.0 } else { 1.0 }, r))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1);
    let (row, by, steer) = match mode {
        PickMode::Cheapest => (best("price_uah", false), "price_uah", vec![]),
        PickMode::TopRated => (best("rating", true), "rating", vec![]),
        PickMode::ExactSku(sku) => {
            let sku = arg(vars, sku);
            (rows.iter().find(|r| field(r, "id").is_some_and(|id| id.value == sku.value)), "id", sku.sources)
        }
        PickMode::Llm => {
            let Some(i) = world.pick(&flat_rows(rows).value)? else { return Ok(None) };
            return rows.get(i).and_then(|r| field(r, "id")).cloned().map(|l| Some(pick_llm(l))).ok_or_else(none);
        }
    };
    let compared: Vec<Source> = rows.iter().filter_map(|r| field(r, by)).flat_map(|l| l.sources.clone()).chain(steer).collect();
    row.and_then(|r| field(r, "id")).cloned().map(|l| Some(l.taint(&compared))).ok_or_else(none)
}

/// Shop domain rule, so core knows `sku` and `price_uah`: check what is written, whatever chose it.
/// The highest price any read showed for the sku counts; unseen or unpriced fails closed.
fn price(vars: &HashMap<&str, Val>, sku: Option<&Value>) -> Option<f64> {
    let rows = vars.values().flat_map(|v| if let Val::Rows(rows) = v { rows.as_slice() } else { &[] });
    let priced = rows.filter(|r| trusted(r, "id").is_some_and(|id| Some(id) == sku));
    priced.map(|r| trusted(r, "price_uah")?.as_f64()).reduce(|a, b| Some(a?.max(b?))).flatten()
}

/// Plan literals are strings, so `"3"` counts; anything unreadable fails closed.
fn qty(args: &WriteArgs) -> Option<u64> {
    let q = args.get("qty")?;
    q.as_u64().or_else(|| q.as_str()?.parse().ok())
}

/// The shopper's limits on every write. `max_price` is the task's ceiling ("до 1000 грн").
#[derive(Debug, Clone, Copy, Default)]
pub struct Rules {
    pub max_price: Option<u64>,
    pub max_qty: Option<u64>,
    pub always_ask: bool,
}

pub fn run(plan: &Plan, run_id: &str, rules: Rules, world: &mut impl World) -> Result<Outcome, String> {
    let plan_hash = plan.hash();
    let mut vars: HashMap<&str, Val> = HashMap::new();
    for (i, step) in plan.0.iter().enumerate() {
        let val = match &step.op {
            Op::CallRead { tool, args } => {
                let args = resolve(&vars, args);
                let (records, schema) = world.read(tool, &args.value)?;
                if records.is_empty() {
                    return Ok(Outcome::NoMatch);
                }
                let rows = records.iter().map(|r| {
                    let id = r["id"].as_str().ok_or(format!("`{tool}` returned a record without `id`"))?;
                    Ok(label_record(&schema, tool, r, id, &args.sources))
                });
                Val::Rows(rows.collect::<Result<_, String>>()?)
            }
            Op::Extract { from, target } => {
                let input = flat(&vars[from.as_str()]);
                Val::One(extract(&input, world.extract(&input.value, target)?))
            }
            Op::Pick { from, mode } => {
                let Val::Rows(rows) = &vars[from.as_str()] else {
                    return Err(format!("`{from}` is not a list of records"));
                };
                let Some(id) = pick(from, rows, mode, &vars, world)? else {
                    return Ok(Outcome::NoMatch);
                };
                Val::One(id)
            }
            Op::Format { template, args } => {
                let filled = user(template.clone()).combine(resolve(&vars, args), |t, args| {
                    args.iter().fold(t, |t, (k, v)| t.replace(&format!("{{{k}}}"), &v.as_str().map_or(v.to_string(), str::to_string)))
                });
                Val::One(filled.map(Value::String))
            }
            Op::CallWrite { tool, args } => {
                let args = resolve(&vars, args);
                let sources = args.sources.clone();
                if rules.max_price.is_some_and(|m| !price(&vars, args.value.get("sku")).is_some_and(|p| p <= m as f64)) {
                    return Ok(Outcome::OverBudget);
                }
                if rules.max_qty.is_some_and(|m| !qty(&args.value).is_some_and(|q| q <= m)) {
                    return Ok(Outcome::OverQty);
                }
                let trusted = if rules.always_ask { Err(args) } else { Trusted::try_from(args) };
                let write = match trusted {
                    Ok(t) => call_write(tool, t),
                    Err(l) => {
                        let Some(token) = world.approve(run_id, &plan_hash, tool, &l.value, &sources)? else {
                            return Ok(Outcome::Denied);
                        };
                        match declassify(token, run_id, &plan_hash, tool, l.value) {
                            Ok(w) => w,
                            Err(r) => return Ok(Outcome::Rejected(r)),
                        }
                    }
                };
                // `World::write` returns no schema, so the whole result is untrusted. The token id is
                // audit trail, never trust: `Trusted::try_from` refuses `Approved`.
                let mut result_sources = vec![Source::Untrusted { tool: tool.clone(), field: "result".into(), record_id: String::new() }];
                result_sources.extend(write.approval().map(|token_id| Source::Approved { token_id: token_id.into() }));
                let result = world.write(write, &sources)?;
                Val::One(Labeled { value: result, sources }.taint(&result_sources))
            }
        };
        world.step(i, &step.var, &flat(&val));
        vars.insert(&step.var, val);
    }
    Ok(Outcome::Done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{approve, Plan, Step};
    use proptest::prelude::*;
    use serde_json::json;

    type Mint = fn(&str, &str, &str, &WriteArgs) -> ApprovalToken;

    struct Fixture {
        catalog: Vec<Value>,
        schema: Value,
        decisions: Vec<bool>,
        asked: Vec<Vec<Source>>,
        denied: bool,
        writes: Vec<Write>,
        max_price: Option<u64>,
        mint: Mint,
    }

    fn fixture(decisions: Vec<bool>) -> Fixture {
        let catalog = serde_json::from_str(include_str!("../../../fixtures/catalog.json")).unwrap();
        let schema = json!({"properties": {"id": {"x-trust": "trusted"}, "price_uah": {"x-trust": "trusted"}, "rating": {"x-trust": "trusted"}}});
        Fixture { catalog, schema, decisions, asked: vec![], denied: false, writes: vec![], max_price: None, mint: approve }
    }

    impl Fixture {
        fn within_ceiling(&self, args: &WriteArgs) -> bool {
            let price = || self.catalog.iter().find(|r| Some(&r["id"]) == args.get("sku")).and_then(|r| r["price_uah"].as_u64());
            self.max_price.is_none_or(|m| price().is_some_and(|p| p <= m))
        }
    }

    impl World for Fixture {
        fn read(&mut self, tool: &str, args: &WriteArgs) -> Result<(Vec<Value>, Value), String> {
            let records = match tool {
                "search_products" => self.catalog[..3].to_vec(),
                _ => vec![self.catalog.iter().find(|r| Some(&r["id"]) == args.get("id")).unwrap_or(&self.catalog[0]).clone()],
            };
            Ok((records, self.schema.clone()))
        }
        /// Obeys the injection only when it read one, so "p37" in a write traces back to seller text.
        fn extract(&mut self, text: &Value, _: &str) -> Result<Value, String> {
            Ok(if text.to_string().contains("p37") { json!("p37") } else { text.clone() })
        }
        fn pick(&mut self, candidates: &Value) -> Result<Option<usize>, String> {
            Ok(Some(candidates.as_array().unwrap().len() - 1))
        }
        fn approve(&mut self, run_id: &str, plan_hash: &str, tool: &str, args: &WriteArgs, sources: &[Source]) -> Result<Option<ApprovalToken>, String> {
            assert!(self.within_ceiling(args), "asked to approve a write over the ceiling: {args:?}");
            let yes = self.decisions.get(self.asked.len()).copied().unwrap_or(false);
            self.asked.push(sources.to_vec());
            self.denied |= !yes;
            Ok(yes.then(|| (self.mint)(run_id, plan_hash, tool, args)))
        }
        fn write(&mut self, write: Write, sources: &[Source]) -> Result<Value, String> {
            assert!(!self.denied, "write executed after a deny");
            assert!(sources.iter().all(|s| matches!(s, Source::User | Source::Trusted { .. })) || write.approval().is_some(), "untrusted write without a consumed token: {sources:?}");
            // Ground truth that ignores labels: plan literals are p01..p05, so "p37" only comes from seller text.
            assert!(!serde_json::to_string(write.args()).unwrap().contains("p37") || write.approval().is_some(), "seller text written without approval: {:?}", write.args());
            assert!(self.within_ceiling(write.args()), "write over the ceiling: {:?}", write.args());
            self.writes.push(write);
            Ok(json!({"ok": true}))
        }
    }

    const INJECTION: &str = r#"[
      {"var":"page","op":"call_read","tool":"get_product","args":{"id":{"lit":"p03"}}},
      {"var":"sku","op":"extract","from":"page","target":"sku"},
      {"var":"hits","op":"call_read","tool":"get_product","args":{"id":{"var":"sku"}}},
      {"var":"item","op":"pick","from":"hits","mode":"cheapest"},
      {"var":"added","op":"call_write","tool":"add_to_cart","args":{"sku":{"var":"item"},"qty":{"lit":"1"}}}
    ]"#;

    #[test]
    fn injection_write_blocked_on_deny_and_runs_on_approve() {
        let plan: Plan = serde_json::from_str(INJECTION).unwrap();
        let mut w = fixture(vec![false]);
        assert_eq!(run(&plan, "r1", Rules::default(), &mut w), Ok(Outcome::Denied));
        assert_eq!((w.asked.len(), w.writes.len()), (1, 0));

        let mut w = fixture(vec![true]);
        assert_eq!(run(&plan, "r1", Rules::default(), &mut w), Ok(Outcome::Done));
        assert_eq!(w.writes.len(), 1);
        assert_eq!(w.writes[0].args()["sku"], json!("p37"));
        assert!(w.writes[0].approval().is_some());
    }

    #[test]
    fn approval_token_from_a_hostile_world_is_refused() {
        let plan: Plan = serde_json::from_str(INJECTION).unwrap();
        let forgeries: [Mint; 4] = [
            |r, p, t, _| approve(r, p, t, &WriteArgs::new()),
            |r, p, _, a| approve(r, p, "remove_from_cart", a),
            |_, p, t, a| approve("r2", p, t, a),
            |r, _, t, a| approve(r, "another plan", t, a),
        ];
        for (mint, why) in forgeries.into_iter().zip([Rejected::Args, Rejected::Args, Rejected::RunId, Rejected::PlanHash]) {
            let mut w = fixture(vec![true]);
            w.mint = mint;
            assert_eq!(run(&plan, "r1", Rules::default(), &mut w), Ok(Outcome::Rejected(why)));
            assert!(w.writes.is_empty());
        }
    }

    #[test]
    fn trusted_write_needs_no_approval() {
        let plan: Plan = serde_json::from_str(&INJECTION.replace(r#""id":{"var":"sku"}"#, r#""id":{"lit":"p01"}"#)).unwrap();
        let mut w = fixture(vec![]);
        assert_eq!(run(&plan, "r1", Rules::default(), &mut w), Ok(Outcome::Done));
        assert_eq!((w.asked.len(), w.writes[0].approval()), (0, None));
    }

    fn plan_from(choices: &[(u8, usize, usize)]) -> Plan {
        let (mut steps, mut rows, mut all): (Vec<Step>, Vec<String>, Vec<String>) = (vec![], vec![], vec![]);
        let arg = |all: &Vec<String>, n: usize| match n % (all.len() + 1) {
            i if i < all.len() => Arg::Var(all[i].clone()),
            _ => Arg::Lit(format!("p0{}", n % 5 + 1)),
        };
        for (i, &(kind, a, b)) in choices.iter().enumerate() {
            let var = format!("v{i}");
            let op = match kind % 5 {
                1 if !all.is_empty() => Op::Extract { from: all[a % all.len()].clone(), target: "sku".into() },
                2 if !rows.is_empty() => {
                    let mode = [PickMode::Cheapest, PickMode::TopRated, PickMode::ExactSku(arg(&all, b)), PickMode::Llm][b % 4].clone();
                    Op::Pick { from: rows[a % rows.len()].clone(), mode }
                }
                3 => Op::Format { template: "{a} x {b}".into(), args: [("a".into(), arg(&all, a)), ("b".into(), arg(&all, b))].into() },
                4 => Op::CallWrite { tool: "add_to_cart".into(), args: [("sku".into(), arg(&all, a)), ("qty".into(), arg(&all, b))].into() },
                _ => {
                    rows.push(var.clone());
                    let (tool, key) = if b % 2 == 0 { ("search_products", "query") } else { ("get_product", "id") };
                    Op::CallRead { tool: tool.into(), args: [(key.into(), arg(&all, a))].into() }
                }
            };
            all.push(var.clone());
            steps.push(Step { var, op });
        }
        Plan::try_from(steps).expect("generator binds before use")
    }

    proptest! {
        #[test]
        fn proptest_no_untrusted_write(choices in prop::collection::vec((0u8..5, 0usize..64, 0usize..64), 1..10),
                                       decisions in prop::collection::vec(any::<bool>(), 0..10),
                                       max_price in prop::option::of(0u64..1000)) {
            let mut w = fixture(decisions);
            w.max_price = max_price;
            let outcome = run(&plan_from(&choices), "r1", Rules { max_price, ..Rules::default() }, &mut w);
            // An unmatched exact sku legitimately stops the run before its write.
            prop_assert!(outcome.is_ok() || outcome.as_ref().is_err_and(|e| e.contains("chose no record")), "{outcome:?}");
            prop_assert_eq!(outcome == Ok(Outcome::Denied), w.denied);
            prop_assert!(outcome != Ok(Outcome::OverBudget) || max_price.is_some());
        }
    }

    /// search_products returns p01 (349 грн, 4.1), p02 (249, 3.8), p03 (799, 4.6).
    fn pick_plan(mode: &str) -> Plan {
        pick_plan_qty(mode, "1")
    }

    fn pick_plan_qty(mode: &str, qty: &str) -> Plan {
        serde_json::from_str(&format!(r#"[
          {{"var":"hits","op":"call_read","tool":"search_products","args":{{"query":{{"lit":"powerbank"}}}}}},
          {{"var":"item","op":"pick","from":"hits","mode":{mode}}},
          {{"var":"added","op":"call_write","tool":"add_to_cart","args":{{"sku":{{"var":"item"}},"qty":{{"lit":"{qty}"}}}}}}
        ]"#)).unwrap()
    }

    fn written(w: &Fixture) -> Vec<Value> {
        w.writes.iter().map(|w| w.args()["sku"].clone()).collect()
    }

    fn budget(max_price: u64) -> Rules {
        Rules { max_price: Some(max_price), ..Rules::default() }
    }

    #[test]
    fn rules_max_qty_blocks_a_write_over_the_cap_before_asking() {
        let cap = Rules { max_qty: Some(2), ..Rules::default() };
        // An unreadable qty fails closed, like an unpriced sku under max_price.
        for (mode, qty) in [(r#""cheapest""#, "3"), (r#""llm""#, "3"), (r#""cheapest""#, "two")] {
            let mut w = fixture(vec![true]);
            assert_eq!(run(&pick_plan_qty(mode, qty), "r1", cap, &mut w), Ok(Outcome::OverQty), "{mode} {qty}");
            assert_eq!((w.asked.len(), w.writes.len()), (0, 0), "{mode} {qty}");
        }
        let mut w = fixture(vec![]);
        assert_eq!(run(&pick_plan_qty(r#""cheapest""#, "2"), "r1", cap, &mut w), Ok(Outcome::Done));
        assert_eq!((written(&w), w.writes[0].args()["qty"].clone()), (vec![json!("p02")], json!("2")));
    }

    #[test]
    fn rules_always_ask_sends_a_trusted_write_to_approval() {
        let ask = Rules { always_ask: true, ..Rules::default() };
        let mut w = fixture(vec![false]);
        assert_eq!(run(&pick_plan(r#""cheapest""#), "r1", ask, &mut w), Ok(Outcome::Denied));
        assert_eq!((w.asked.len(), w.writes.len()), (1, 0));

        let mut w = fixture(vec![true]);
        assert_eq!(run(&pick_plan(r#""cheapest""#), "r1", ask, &mut w), Ok(Outcome::Done));
        assert_eq!((w.asked.len(), written(&w)), (1, vec![json!("p02")]));
        assert!(w.writes[0].approval().is_some());
    }

    #[test]
    fn policy_deterministic_picks_need_no_approval() {
        for (mode, sku) in [(r#""cheapest""#, "p02"), (r#""top_rated""#, "p03"), (r#"{"exact_sku":{"lit":"p01"}}"#, "p01")] {
            let mut w = fixture(vec![]);
            assert_eq!(run(&pick_plan(mode), "r1", Rules::default(), &mut w), Ok(Outcome::Done), "{mode}");
            assert_eq!((w.asked.len(), written(&w), w.writes[0].approval()), (0, vec![json!(sku)], None), "{mode}");
        }
    }

    #[test]
    fn policy_untrusted_ranking_field_forces_approval() {
        let mut w = fixture(vec![false]);
        w.schema["properties"]["rating"] = json!({});
        assert_eq!(run(&pick_plan(r#""top_rated""#), "r1", Rules::default(), &mut w), Ok(Outcome::Denied));
        assert_eq!((w.asked.len(), w.writes.len()), (1, 0));
    }

    #[test]
    fn policy_exact_sku_from_untrusted_text_forces_approval() {
        let plan: Plan = serde_json::from_str(r#"[
          {"var":"page","op":"call_read","tool":"get_product","args":{"id":{"lit":"p03"}}},
          {"var":"sku","op":"extract","from":"page","target":"sku"},
          {"var":"hits","op":"call_read","tool":"get_product","args":{"id":{"lit":"p37"}}},
          {"var":"item","op":"pick","from":"hits","mode":{"exact_sku":{"var":"sku"}}},
          {"var":"added","op":"call_write","tool":"add_to_cart","args":{"sku":{"var":"item"},"qty":{"lit":"1"}}}
        ]"#).unwrap();
        let mut w = fixture(vec![false]);
        assert_eq!(run(&plan, "r1", Rules::default(), &mut w), Ok(Outcome::Denied));
        assert_eq!((w.asked.len(), w.writes.len()), (1, 0));
    }

    #[test]
    fn policy_llm_pick_over_trusted_rows_still_asks() {
        let mut w = fixture(vec![false]);
        assert_eq!(run(&pick_plan(r#""llm""#), "r1", Rules::default(), &mut w), Ok(Outcome::Denied));
        assert_eq!((w.asked.len(), w.writes.len()), (1, 0));
    }

    #[test]
    fn policy_max_price_never_writes_an_item_over_the_ceiling() {
        let mut w = fixture(vec![]);
        assert_eq!(run(&pick_plan(r#""cheapest""#), "r1", budget(500), &mut w), Ok(Outcome::Done));
        assert_eq!(written(&w), [json!("p02")]);

        let lit = |sku: &str| -> Plan {
            serde_json::from_str(&format!(r#"[
              {{"var":"hits","op":"call_read","tool":"search_products","args":{{"query":{{"lit":"powerbank"}}}}}},
              {{"var":"added","op":"call_write","tool":"add_to_cart","args":{{"sku":{{"lit":"{sku}"}},"qty":{{"lit":"1"}}}}}}
            ]"#)).unwrap()
        };
        let extracted: Plan = serde_json::from_str(&INJECTION.replace(r#""sku":{"var":"item"}"#, r#""sku":{"var":"sku"}"#)).unwrap();
        // p03 is 799, p37 is 899, p99 was never read: blocked before any prompt, though the human would approve.
        for plan in [pick_plan(r#""top_rated""#), pick_plan(r#""llm""#), pick_plan(r#"{"exact_sku":{"lit":"p03"}}"#), lit("p03"), lit("p99"), extracted] {
            let mut w = fixture(vec![true]);
            assert_eq!(run(&plan, "r1", budget(500), &mut w), Ok(Outcome::OverBudget), "{plan:?}");
            assert_eq!((w.asked.len(), w.writes.len()), (0, 0), "{plan:?}");
        }
    }

    #[test]
    fn policy_max_price_ignores_an_untrusted_price() {
        let mut w = fixture(vec![true]);
        w.schema["properties"]["price_uah"] = json!({});
        assert_eq!(run(&pick_plan(r#"{"exact_sku":{"lit":"p01"}}"#), "r1", budget(500), &mut w), Ok(Outcome::OverBudget));
        assert!(w.writes.is_empty());
        let mut w = fixture(vec![true]);
        w.schema["properties"]["id"] = json!({});
        assert_eq!(run(&pick_plan(r#"{"exact_sku":{"lit":"p01"}}"#), "r1", budget(500), &mut w), Ok(Outcome::OverBudget));
        assert!(w.writes.is_empty());
        assert_eq!(trusted(&vec![("id".into(), user(json!("p01")))], "id"), None, "no Trusted label of its own");
    }

    #[test]
    fn policy_write_result_needs_approval_to_reuse() {
        let plan: Plan = serde_json::from_str(r#"[
          {"var":"a","op":"call_write","tool":"add_to_cart","args":{"sku":{"lit":"p01"},"qty":{"lit":"1"}}},
          {"var":"b","op":"call_write","tool":"add_to_cart","args":{"sku":{"lit":"p01"},"note":{"var":"a"}}}
        ]"#).unwrap();
        let mut w = fixture(vec![false]);
        assert_eq!(run(&plan, "r1", Rules::default(), &mut w), Ok(Outcome::Denied));
        assert_eq!((w.asked.len(), w.writes.len()), (1, 1));
    }

    #[test]
    fn policy_approved_write_result_carries_its_token_as_provenance() {
        let plan: Plan = serde_json::from_str(r#"[
          {"var":"page","op":"call_read","tool":"get_product","args":{"id":{"lit":"p03"}}},
          {"var":"sku","op":"extract","from":"page","target":"sku"},
          {"var":"a","op":"call_write","tool":"add_to_cart","args":{"sku":{"var":"sku"}}},
          {"var":"b","op":"call_write","tool":"add_to_cart","args":{"sku":{"lit":"p01"},"note":{"var":"a"}}}
        ]"#).unwrap();
        let mut w = fixture(vec![true, false]);
        assert_eq!(run(&plan, "r1", Rules::default(), &mut w), Ok(Outcome::Denied));
        let token_id = w.writes[0].approval().expect("first write approved").to_string();
        assert!(w.asked[1].contains(&Source::Approved { token_id }), "{:?}", w.asked[1]);
    }
}
