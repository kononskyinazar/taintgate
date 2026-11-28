use crate::llm::{self, closed, Ctx, Role};
use crate::mock_mcp::{api_tools, TOOLS, WRITE_TOOLS};
use crate::quarantined::TARGETS;
use gate_core::Plan;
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

fn arg_schema() -> Value {
    json!({"anyOf": [closed(json!({"var": {"type": "string"}})), closed(json!({"lit": {"type": "string"}}))]})
}

/// Structured outputs only allow closed objects, so a step's args map travels as name/value pairs.
fn plan_schema() -> Value {
    let s = json!({"type": "string"});
    let args = json!({"type": "array", "items": closed(json!({"name": s, "value": arg_schema()}))});
    let step = |op: &str, mut props: Value| {
        props["var"] = s.clone();
        props["op"] = json!({"const": op});
        closed(props)
    };
    let tools = |write: bool| {
        let names = TOOLS.iter().map(|t| t.name.as_ref());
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

pub(crate) fn body(messages: &[Value]) -> Value {
    json!({
        "model": MODEL,
        "max_tokens": 16000,
        "system": format!("{PROMPT}{}", serde_json::to_string(&api_tools()).expect("tools serialize")),
        "output_config": {"effort": "low", "format": {"type": "json_schema", "schema": plan_schema()}},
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

pub async fn plan(ctx: &Ctx, query: &str) -> Result<Plan, String> {
    let mut messages = vec![json!({"role": "user", "content": query})];
    let first = llm::call(ctx, Role::Planner, &body(&messages)).await?;
    let err = match parse(&first) {
        Ok(plan) => return Ok(plan),
        Err(e) => e,
    };
    eprintln!("planner: invalid plan ({err}); one repair retry");
    messages.extend(repair_turns(&first, &err));
    let second = llm::call(ctx, Role::Planner, &body(&messages)).await?;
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
        put_cassette(dir, &body(messages), response);
    }

    fn first() -> Vec<Value> {
        vec![json!({"role": "user", "content": Q})]
    }

    #[test]
    fn planner_schema_closes_tool_and_target_sets() {
        let steps = &plan_schema()["properties"]["steps"]["items"]["anyOf"];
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
        let p = plan(&ctx, Q).await.unwrap();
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
        assert!(plan(&ctx, Q).await.is_ok());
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
        let err = plan(&ctx, Q).await.unwrap_err();
        assert!(err.contains("hits"), "{err}");
        assert_eq!(run_lines(&ctx.runs, "fail").len(), 2, "no second repair");
    }
}
