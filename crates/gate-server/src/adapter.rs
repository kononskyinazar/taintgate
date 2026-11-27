use crate::llm::Ctx;
use crate::mock_mcp::{Shop, TOOLS, WRITE_TOOLS};
use crate::quarantined;
use gate_core::{approve, ApprovalToken, Outcome, Plan, Source, World, Write, WriteArgs};
use rmcp::model::Tool;
use serde_json::Value;

/// The human's decision on a write that touched untrusted data: tool, exact args, provenance.
pub type Approve = Box<dyn FnMut(&str, &WriteArgs, &[Source]) -> bool + Send>;

pub struct ShopWorld {
    pub shop: Shop,
    approve: Approve,
    ctx: Ctx,
    query: String,
}

impl ShopWorld {
    pub fn new(approve: Approve, ctx: Ctx, query: &str) -> Self {
        ShopWorld {
            shop: Shop::default(),
            approve,
            ctx,
            query: query.into(),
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
    let id = ctx.id.clone();
    let mut world = ShopWorld::new(approve, ctx.clone(), query);
    let (outcome, world) = tokio::task::spawn_blocking(move || {
        (gate_core::run(&plan, &id, max_price, &mut world), world)
    })
    .await
    .expect("gate run thread");
    Ok((outcome?, world.shop.cart()))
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
    ) -> Option<ApprovalToken> {
        (self.approve)(tool, args, sources).then(|| approve(run_id, plan_hash, tool, args))
    }

    fn write(&mut self, write: Write, _sources: &[Source]) -> Result<Value, String> {
        if !WRITE_TOOLS.contains(&write.tool.as_str()) {
            return Err(format!("`{}` is not a write tool", write.tool));
        }
        call(&self.shop, &write.tool, &write.args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::tests::replay_ctx;
    use gate_core::{call_write, label_record, Labeled, Trusted};
    use serde_json::json;
    use std::path::Path;

    fn world() -> ShopWorld {
        ShopWorld::new(
            Box::new(|_, _, _| false),
            replay_ctx(Path::new("no-llm"), "t"),
            "",
        )
    }

    fn sources(schema: &Value, tool: &str, record: &Value) -> Vec<(String, Vec<Source>)> {
        let id = record["id"].as_str().unwrap();
        label_record(schema, tool, record, id, &[])
            .into_iter()
            .map(|(f, l)| (f, l.sources.to_vec()))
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
        let mut w = world();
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
        let (records, schema) = world()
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
        let mut w = world();
        let args = WriteArgs::from([("sku".into(), json!("p01")), ("qty".into(), json!("2"))]);
        assert!(
            w.read("add_to_cart", &args).is_err(),
            "a write tool must not run through call_read"
        );
        let user = Labeled {
            value: args,
            sources: [Source::User].into_iter().collect(),
        };
        let out = w
            .write(
                call_write("add_to_cart", Trusted::try_from(user).unwrap()),
                &[],
            )
            .unwrap();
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
}
