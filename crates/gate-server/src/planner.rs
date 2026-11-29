use crate::llm::{self, closed, Ctx, Role};
use crate::mock_mcp::{api_tool, TOOLS, WRITE_TOOLS};
use crate::quarantined::TARGETS;
use gate_core::Plan;
use rmcp::model::Tool;
use serde_json::{json, Value};

const MODEL: &str = "claude-sonnet-5-5";

const PROMPT: &str = r#"You turn a shopping request into a plan for a gateway that runs it. You never see tool results, so plan every step up front.
Each step binds its result to a new `var`. Values are {"var": "<earlier var>"} or {"lit": "<string from the request>"}.
Ops:
- call_read: call a read-only tool with args.
- pick: choose one record from a call_read result; the result is that record's `id`. mode: "cheapest" (lowest price_uah), "top_rated" (highest rating), {"exact_sku": value} (the request names the id), or "llm" (only if the choice needs judgment about product text).
- extract: pull a value of type `target` out of the text in `from`.
- format: fill {name} placeholders in `template` from args.
- call_write: call a tool that changes state. Its args must reference vars from earlier steps (such as a picked id), never ids you make up.
Use only these tools and their argument names. Put a price limit from the request into the search args.
Tools:
"#;

/// `market__get_cart` stays the gateway's: it reads the cart right before each write.
const REAL_READS: [&str; 2] = ["market__search_products", "market__get_product"];

/// On the real upstream the plan still writes `add_to_cart(sku, qty)`; the adapter maps it to the real add.
fn plan_tools(real: Option<&[Tool]>) -> Vec<&Tool> {
    let Some(real) = real else {
        return TOOLS.iter().collect();
    };
    let reads = real
        .iter()
        .filter(|t| REAL_READS.contains(&t.name.as_ref()));
    let write = TOOLS
        .iter()
        .filter(|t| WRITE_TOOLS.contains(&t.name.as_ref()));
    reads.chain(write).collect()
}

const REAL_PROMPT: &str = r#"
This is the real monobank Market catalog. Its records name the product id `id`, the price `price_uah` and the rating `rating`. The sku of add_to_cart is a product id picked from a market__search_products or market__get_product result; the gateway turns it into the seller's offer and reads the cart before writing.
Every arg value is a string. To market__search_products pass only query, priceFromUah, priceToUah, minRatingOutOf5 and limit, never filters, categories, sort or offset:
- query: the kind of product in the shopper's words, without price, rating or verbs ("Wi-Fi роутер").
- limit: "24", so the pick sees the whole first page.
- minRatingOutOf5: a minimum rating from the request, exactly as asked ("від 4.5" → "4.5").
- priceToUah / priceFromUah: a price limit from the request.
Pick "cheapest" when the request asks for the cheapest, "top_rated" when it asks for the highest rating, and "llm" when it asks for the best product, the best one for a purpose, or a choice by taste ("найкращий роутер для великої квартири", "найкращий стейк").
Every plan ends in add_to_cart of the picked product, qty "1" unless the request names a quantity; a question about which product to buy is a request to choose one and add it, and the gateway asks the shopper before an llm pick is added. For several kinds of product, plan one search, pick and add_to_cart for each.
"#;

fn arg_schema() -> Value {
    json!({"anyOf": [closed(json!({"var": {"type": "string"}})), closed(json!({"lit": {"type": "string"}}))]})
}

/// Structured outputs only allow closed objects, so a step's args map travels as name/value pairs.
fn plan_schema(tools: &[&Tool]) -> Value {
    let s = json!({"type": "string"});
    let args = json!({"type": "array", "items": closed(json!({"name": s, "value": arg_schema()}))});
    let step = |op: &str, mut props: Value| {
        props["var"] = s.clone();
        props["op"] = json!({"const": op});
        closed(props)
    };
    let tools = |write: bool| {
        let names = tools.iter().map(|t| t.name.as_ref());
        json!({"enum": names.filter(|n| WRITE_TOOLS.contains(n) == write).collect::<Vec<_>>()})
    };
    let mode = json!({"anyOf": [{"enum": ["cheapest", "top_rated", "llm"]}, closed(json!({"exact_sku": arg_schema()}))]});
    closed(json!({"steps": {"type": "array", "items": {"anyOf": [
        step("call_read", json!({"tool": tools(false), "args": args})),
        step("pick", json!({"from": s, "mode": mode})),
        step("extract", json!({"from": s, "target": {"enum": TARGETS}})),
        step("format", json!({"template": s, "args": args})),
        step("call_write", json!({"tool": tools(true), "args": args})),
    ]}}}))
}

pub(crate) fn body(messages: &[Value], real: Option<&[Tool]>) -> Value {
    let tools = plan_tools(real);
    let api: Vec<Value> = tools.iter().map(|t| api_tool(t)).collect();
    let mut system = format!(
        "{PROMPT}{}",
        serde_json::to_string(&api).expect("tools serialize")
    );
    if real.is_some() {
        system.push_str(REAL_PROMPT);
    }
    json!({
        "model": MODEL,
        "max_tokens": 16000,
        "system": system,
        "output_config": {"effort": "low", "format": {"type": "json_schema", "schema": plan_schema(&tools)}},
        "messages": messages,
    })
}

fn parse(resp: &Value) -> Result<Plan, String> {
    let mut steps = llm::answer(resp, "steps")?;
    for step in steps.as_array_mut().into_iter().flatten() {
        if let Some(pairs) = step["args"].as_array() {
            let mut args = serde_json::Map::new();
            for p in pairs {
                let name = p["name"]
                    .as_str()
                    .filter(|n| !n.is_empty())
                    .ok_or("an arg has no name")?;
                if args.insert(name.into(), p["value"].clone()).is_some() {
                    return Err(format!("arg `{name}` is given twice"));
                }
            }
            step["args"] = args.into();
        }
    }
    serde_json::from_value(steps).map_err(|e| e.to_string())
}

fn repair_turns(resp: &Value, err: &str) -> [Value; 2] {
    [
        json!({"role": "assistant", "content": resp["content"]}),
        json!({"role": "user", "content": format!("That plan is invalid: {err}. Return a corrected plan.")}),
    ]
}

/// `real` is the real upstream's allowed tools; `None` plans for the mock shop.
pub async fn plan(ctx: &Ctx, query: &str, real: Option<&[Tool]>) -> Result<Plan, String> {
    let mut messages = vec![json!({"role": "user", "content": query})];
    let first = llm::call(ctx, Role::Planner, &body(&messages, real)).await?;
    let err = match parse(&first) {
        Ok(plan) => return Ok(plan),
        Err(e) => e,
    };
    eprintln!("planner: invalid plan ({err}); one repair retry");
    messages.extend(repair_turns(&first, &err));
    let second = llm::call(ctx, Role::Planner, &body(&messages, real)).await?;
    parse(&second).map_err(|e| format!("planner: repaired plan still invalid: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::tests::{put_cassette, replay_ctx, run_lines, temp_dir, text_reply};
    use std::path::Path;

    const Q: &str = "Знайди павербанк до 1000 грн і додай у кошик";

    fn reply(steps: Value) -> Value {
        text_reply(&json!({"steps": steps}).to_string())
    }

    fn good() -> Value {
        reply(json!([
            {"var": "hits", "op": "call_read", "tool": "search_products", "args": [
                {"name": "query", "value": {"lit": "павербанк"}}, {"name": "max_price", "value": {"lit": "1000"}}]},
            {"var": "item", "op": "pick", "from": "hits", "mode": "cheapest"},
            {"var": "cart", "op": "call_write", "tool": "add_to_cart", "args": [
                {"name": "sku", "value": {"var": "item"}}, {"name": "qty", "value": {"lit": "1"}}]},
        ]))
    }

    fn bad() -> Value {
        reply(json!([{"var": "item", "op": "pick", "from": "hits", "mode": "cheapest"}]))
    }

    fn cassette(dir: &Path, messages: &[Value], response: Value) {
        put_cassette(dir, &body(messages, None), response);
    }

    fn first() -> Vec<Value> {
        vec![json!({"role": "user", "content": Q})]
    }

    #[test]
    fn mock_planner_body_is_pinned_so_mock_cassette_keys_never_move() {
        assert_eq!(
            llm::cassette_key(&body(&first(), None)),
            "8b256359600b6a9c498bc3a6dfc0e077dc9e3932c873c22f761058a820366805"
        );
    }

    #[test]
    fn real_planner_body_offers_the_real_reads_and_the_plan_write() {
        let tools = crate::real_tools::allowed(crate::real_tools::tests::real_tools());
        let b = body(&first(), Some(&tools));
        let steps =
            &b["output_config"]["format"]["schema"]["properties"]["steps"]["items"]["anyOf"];
        assert_eq!(
            steps[0]["properties"]["tool"]["enum"],
            json!(["market__get_product", "market__search_products"])
        );
        assert_eq!(
            steps[4]["properties"]["tool"]["enum"],
            json!(["add_to_cart"])
        );
        let system = b["system"].as_str().unwrap();
        let search = tools
            .iter()
            .find(|t| t.name == "market__search_products")
            .unwrap();
        let schema = serde_json::to_string(&search.input_schema).unwrap();
        assert!(
            system.starts_with(PROMPT) && system.contains(&schema),
            "{system}"
        );
        assert!(system.contains(r#""required":["sku","qty"]"#), "{system}");
        assert!(system.contains("minRatingOutOf5"), "{system}");
    }

    const ROUTER_Q: &str = "Знайди найдешевший Wi-Fi роутер з рейтингом від 4.5 і додай у кошик";

    #[tokio::test(flavor = "current_thread")]
    async fn real_plan_for_the_cheapest_router_adds_the_best_offer() {
        let (real, calls) = crate::real_tools::tests::fake().await;
        let ctx = replay_ctx(&temp_dir("real-plan"), "r");
        let lit = |name: &str, v: &str| json!({"name": name, "value": {"lit": v}});
        let steps = json!([
            {"var": "hits", "op": "call_read", "tool": "market__search_products", "args": [
                lit("query", "Wi-Fi роутер"), lit("minRatingOutOf5", "4.5"), lit("limit", "24")]},
            {"var": "item", "op": "pick", "from": "hits", "mode": "cheapest"},
            {"var": "cart", "op": "call_write", "tool": "add_to_cart", "args": [
                {"name": "sku", "value": {"var": "item"}}, lit("qty", "1")]},
        ]);
        let ask = [json!({"role": "user", "content": ROUTER_Q})];
        put_cassette(&ctx.cassettes, &body(&ask, Some(&real.tools)), reply(steps));
        let p = plan(&ctx, ROUTER_Q, Some(&real.tools)).await.unwrap();
        let no_human: crate::adapter::Approve =
            Box::new(|_, _, _, _| panic!("a cheapest pick needs no human"));
        let (outcome, _) = crate::adapter::run(&ctx, ROUTER_Q, p, None, no_human, Some(real))
            .await
            .unwrap();
        assert_eq!(outcome, gate_core::Outcome::Done);
        let calls = calls.lock().unwrap();
        assert_eq!(
            calls[0],
            (
                "market__search_products".into(),
                json!({"query": "Wi-Fi роутер", "minRatingOutOf5": 4, "limit": 24})
            )
        );
        let (_, add) = calls
            .iter()
            .find(|(n, _)| n == "market__add_to_cart")
            .unwrap();
        assert_eq!(
            (&add["offerId"], &add["quantity"]),
            (&json!("00000000-0000-5000-8000-0000000000a1"), &json!(1))
        );
    }

    /// The planner asks for an llm pick; the Haiku pick answers `index` over the fake's one router.
    async fn real_llm_pick_run(
        index: Value,
    ) -> (
        Result<gate_core::Outcome, String>,
        usize,
        Vec<Vec<gate_core::Source>>,
    ) {
        let (real, calls) = crate::real_tools::tests::fake().await;
        let ctx = replay_ctx(&temp_dir("real-llm-pick"), "r");
        let q = "Який роутер найкращий для великої квартири?";
        let steps = json!([
            {"var": "hits", "op": "call_read", "tool": "market__search_products", "args": [
                {"name": "query", "value": {"lit": "Wi-Fi роутер"}}]},
            {"var": "item", "op": "pick", "from": "hits", "mode": "llm"},
            {"var": "cart", "op": "call_write", "tool": "add_to_cart", "args": [
                {"name": "sku", "value": {"var": "item"}}, {"name": "qty", "value": {"lit": "1"}}]},
        ]);
        let ask = [json!({"role": "user", "content": q})];
        put_cassette(&ctx.cassettes, &body(&ask, Some(&real.tools)), reply(steps));
        let mut router = crate::real_tools::tests::sample("search")["products"][0].clone();
        crate::real_tools::to_core(&mut router);
        let pick = crate::quarantined::pick_body(q, &json!([router]), true);
        put_cassette(
            &ctx.cassettes,
            &pick,
            text_reply(&json!({"index": index}).to_string()),
        );
        let p = plan(&ctx, q, Some(&real.tools)).await.unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let deny: crate::adapter::Approve = Box::new(move |_, _, _, s| {
            tx.send(s.to_vec()).unwrap();
            Some(false)
        });
        let outcome = crate::adapter::run(&ctx, q, p, None, deny, Some(real)).await;
        let adds = calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(n, _)| n == "market__add_to_cart")
            .count();
        (outcome.map(|(o, _)| o), adds, rx.try_iter().collect())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn real_llm_pick_that_matches_nothing_ends_in_no_match_without_writing() {
        let (outcome, adds, asked) = real_llm_pick_run(Value::Null).await;
        assert_eq!(outcome, Ok(gate_core::Outcome::NoMatch));
        assert_eq!((adds, asked.len()), (0, 0));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn real_llm_pick_of_an_index_still_asks_for_approval() {
        let (outcome, adds, asked) = real_llm_pick_run(json!(0)).await;
        assert_eq!(outcome, Ok(gate_core::Outcome::Denied));
        assert_eq!(adds, 0);
        assert!(
            asked.len() == 1 && asked[0].contains(&gate_core::Source::ControlUntrusted),
            "{asked:?}"
        );
    }

    #[test]
    fn planner_schema_closes_tool_and_target_sets() {
        let steps = &plan_schema(&plan_tools(None))["properties"]["steps"]["items"]["anyOf"];
        let field = |i: usize, f: &str| steps[i]["properties"][f]["enum"].clone();
        assert_eq!(field(0, "tool"), json!(["search_products", "get_product"]));
        assert_eq!(field(2, "target"), json!(["number", "string", "sku"]));
        assert_eq!(field(4, "tool"), json!(["add_to_cart"]));
        assert_eq!(steps[0]["required"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn planner_rejects_missing_empty_or_duplicate_arg_names() {
        let lit = json!({"lit": "x"});
        for args in [
            json!([{"value": lit}]),
            json!([{"name": "", "value": lit}]),
            json!([{"name": "query", "value": lit}, {"name": "query", "value": lit}]),
        ] {
            let r = reply(
                json!([{"var": "hits", "op": "call_read", "tool": "search_products", "args": args}]),
            );
            assert!(parse(&r).is_err(), "{args}");
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn planner_parses_valid_structured_plan() {
        let ctx = replay_ctx(&temp_dir("valid"), "ok");
        cassette(&ctx.cassettes, &first(), good());
        let p = plan(&ctx, Q, None).await.unwrap();
        assert_eq!(
            serde_json::to_value(&p).unwrap()[2],
            json!({"var": "cart", "op": "call_write", "tool": "add_to_cart",
            "args": {"sku": {"var": "item"}, "qty": {"lit": "1"}}})
        );
        assert_eq!(run_lines(&ctx.runs, "ok").len(), 1);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn planner_repairs_once_after_invalid_plan() {
        let ctx = replay_ctx(&temp_dir("repair"), "fix");
        cassette(&ctx.cassettes, &first(), bad());
        let err = parse(&bad()).unwrap_err();
        assert!(err.contains("hits"), "{err}");
        let mut repaired = first();
        repaired.extend(repair_turns(&bad(), &err));
        cassette(&ctx.cassettes, &repaired, good());
        assert!(plan(&ctx, Q, None).await.is_ok());
        assert_eq!(
            run_lines(&ctx.runs, "fix").len(),
            2,
            "exactly one repair call"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn planner_errors_after_second_invalid_plan() {
        let ctx = replay_ctx(&temp_dir("fail"), "fail");
        cassette(&ctx.cassettes, &first(), bad());
        let mut repaired = first();
        repaired.extend(repair_turns(&bad(), &parse(&bad()).unwrap_err()));
        cassette(&ctx.cassettes, &repaired, bad());
        let err = plan(&ctx, Q, None).await.unwrap_err();
        assert!(err.contains("hits"), "{err}");
        assert_eq!(run_lines(&ctx.runs, "fail").len(), 2, "no second repair");
    }
}
