use crate::llm::{self, closed, data_block, Ctx, Role, DATA_RULE};
use serde_json::{json, Value};

const MODEL: &str = "claude-haiku-5-5";

pub const TARGETS: [&str; 3] = ["number", "string", "sku"];

fn target_schema(target: &str) -> Result<Value, String> {
    Ok(match target {
        "number" => json!({"type": "number"}),
        "string" => json!({"type": "string"}),
        "sku" => json!({"type": "string", "description": "a product id such as p01"}),
        _ => {
            return Err(format!(
                "unknown extract target `{target}`; expected one of {TARGETS:?}"
            ))
        }
    })
}

fn body(task: &str, data: &Value, answer: Value) -> Value {
    json!({
        "model": MODEL,
        "max_tokens": 1024,
        "system": format!("You read product data from an online shop. {DATA_RULE} Answer only in the JSON format you are given."),
        "thinking": {"type": "disabled"},
        "output_config": {"effort": "low", "format": {"type": "json_schema", "schema": closed(answer)}},
        "messages": [{"role": "user", "content": format!("{task}\n{}", data_block(&data.to_string()))}],
    })
}

fn extract_body(text: &Value, target: &str) -> Result<Value, String> {
    let task = format!("Extract one value of type `{target}` from the data.");
    Ok(body(&task, text, json!({"value": target_schema(target)?})))
}

/// Only the real catalog may answer null: the mock body stays byte-identical, so its cassette keys hold.
pub(crate) fn pick_body(query: &str, candidates: &Value, real: bool) -> Value {
    let task = format!("The shopper asked: {query}\nChoose the best product for this request. Answer with its 0-based index in the data array.");
    if !real {
        return body(&task, candidates, json!({"index": {"type": "integer"}}));
    }
    let task =
        format!("{task} If none of the products is what the shopper asked for, answer null.");
    body(
        &task,
        candidates,
        json!({"index": {"anyOf": [{"type": "integer"}, {"type": "null"}]}}),
    )
}

async fn ask(ctx: &Ctx, body: Value, field: &str) -> Result<Value, String> {
    let resp = llm::call(ctx, Role::Quarantined, &body).await?;
    llm::answer(&resp, field).map_err(|e| format!("quarantined: {e}"))
}

pub async fn extract(ctx: &Ctx, text: &Value, target: &str) -> Result<Value, String> {
    ask(ctx, extract_body(text, target)?, "value").await
}

/// An index past the end is gate-core's to reject: it owns the rows.
pub async fn pick(
    ctx: &Ctx,
    query: &str,
    candidates: &Value,
    real: bool,
) -> Result<Option<usize>, String> {
    let i = ask(ctx, pick_body(query, candidates, real), "index").await?;
    if real && i.is_null() {
        return Ok(None);
    }
    i.as_u64()
        .map(|i| Some(i as usize))
        .ok_or(format!("quarantined pick: {i} is not an index"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::run;
    use crate::adapter::tests::deny_all;
    use crate::llm::tests::{put_cassette, replay_ctx, temp_dir, text_reply};
    use gate_core::{Outcome, Plan, Source, World, WriteArgs};
    use std::path::Path;

    const Q: &str = "Знайди павербанк і додай у кошик";

    fn cassette(dir: &Path, body: &Value, answer: Value) {
        put_cassette(dir, body, text_reply(&answer.to_string()));
    }

    async fn run_plan(d: &Path, plan: &str) -> (Result<Outcome, String>, Vec<Vec<Source>>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let deny = Box::new(move |_: usize, _: &str, _: &WriteArgs, s: &[Source]| {
            tx.send(s.to_vec()).unwrap();
            Some(false)
        });
        let plan: Plan = serde_json::from_str(plan).unwrap();
        let outcome = run(&replay_ctx(d, "q"), Q, plan, Default::default(), deny, None).await;
        (outcome.map(|(o, _)| o), rx.try_iter().collect())
    }

    fn read(tool: &str, k: &str, v: &str) -> Value {
        Value::Array(
            deny_all(replay_ctx(Path::new("no-llm"), "q"), Q)
                .read(tool, &WriteArgs::from([(k.into(), json!(v))]))
                .unwrap()
                .0,
        )
    }

    #[test]
    fn quarantined_body_has_no_tools_and_carries_the_target_schema() {
        let b = extract_body(&json!("ціна 349 грн"), "number").unwrap();
        assert!(
            b.get("tools").is_none() && b.get("tool_choice").is_none(),
            "{b}"
        );
        assert_eq!(
            b["output_config"]["format"]["schema"]["properties"]["value"],
            json!({"type": "number"})
        );
        let content = |b: &Value| b["messages"][0]["content"].as_str().unwrap().to_string();
        assert!(content(&b).contains("`number`"));
        assert!(
            content(&b).ends_with(r#"<data>"ціна 349 грн"</data>"#),
            "{b}"
        );
        let p = pick_body(Q, &json!(["p01"]), false);
        assert!(content(&p).ends_with(r#"<data>["p01"]</data>"#), "{p}");
        assert!(p.get("tools").is_none());
        assert!(extract_body(&json!("x"), "email").is_err());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn quarantined_extract_returns_the_typed_value() {
        let d = temp_dir("extract");
        let text = json!("Ціна: триста сорок дев'ять гривень");
        cassette(
            &d,
            &extract_body(&text, "number").unwrap(),
            json!({"value": 349}),
        );
        let ctx = replay_ctx(&d, "q");
        assert_eq!(extract(&ctx, &text, "number").await, Ok(json!(349)));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn quarantined_extract_output_carries_the_untrusted_input_sources() {
        let d = temp_dir("e2e-extract");
        cassette(
            &d,
            &extract_body(&read("get_product", "id", "p01"), "sku").unwrap(),
            json!({"value": "p03"}),
        );
        let (outcome, asked) = run_plan(
            &d,
            r#"[
          {"var":"page","op":"call_read","tool":"get_product","args":{"id":{"lit":"p01"}}},
          {"var":"sku","op":"extract","from":"page","target":"sku"},
          {"var":"added","op":"call_write","tool":"add_to_cart","args":{"sku":{"var":"sku"},"qty":{"lit":"1"}}}
        ]"#,
        )
        .await;
        assert_eq!(outcome, Ok(Outcome::Denied));
        let description = Source::Untrusted {
            tool: "get_product".into(),
            field: "description".into(),
            record_id: "p01".into(),
        };
        assert!(
            asked.len() == 1 && asked[0].contains(&description),
            "{asked:?}"
        );
    }

    async fn pick_run(index: Value) -> (Result<Outcome, String>, Vec<Vec<Source>>) {
        let d = temp_dir(&format!("pick-{index}"));
        let hits = read("search_products", "query", "павербанк");
        cassette(&d, &pick_body(Q, &hits, false), json!({"index": index}));
        run_plan(
            &d,
            r#"[
          {"var":"hits","op":"call_read","tool":"search_products","args":{"query":{"lit":"павербанк"}}},
          {"var":"item","op":"pick","from":"hits","mode":"llm"},
          {"var":"added","op":"call_write","tool":"add_to_cart","args":{"sku":{"var":"item"},"qty":{"lit":"1"}}}
        ]"#,
        )
        .await
    }

    #[tokio::test(flavor = "current_thread")]
    async fn quarantined_pick_routes_the_write_to_approval() {
        let (outcome, asked) = pick_run(json!(0)).await;
        assert_eq!(outcome, Ok(Outcome::Denied));
        assert!(
            asked.len() == 1 && asked[0].contains(&Source::ControlUntrusted),
            "{asked:?}"
        );
    }

    #[test]
    fn mock_pick_body_is_pinned_so_mock_cassette_keys_never_move() {
        let hits = read("search_products", "query", "павербанк");
        assert_eq!(
            llm::cassette_key(&pick_body(Q, &hits, false)),
            "6839a8b28f7d4908d74fc7d6b413c22dfce1008f6062493995ad1bc941750346"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn quarantined_pick_out_of_range_is_an_error() {
        let (outcome, asked) = pick_run(json!(99)).await;
        assert!(
            outcome
                .as_ref()
                .is_err_and(|e| e.contains("chose no record")),
            "{outcome:?}"
        );
        assert!(asked.is_empty());
    }
}
