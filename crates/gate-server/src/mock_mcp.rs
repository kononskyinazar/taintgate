use crate::retrieval::{hybrid, CATALOG, TOP_K};
use rmcp::model::object;
use rmcp::model::{
    CallToolRequestMethod, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{LazyLock, Mutex};

#[derive(Default)]
pub struct Shop {
    cart: Mutex<BTreeMap<String, u64>>,
}

fn field(ty: &str, trust: &str) -> Value {
    json!({"type": ty, "x-trust": trust})
}

fn product_schema() -> Value {
    json!({"type": "object", "properties": {
        "id": field("string", "trusted"),
        "price_uah": field("number", "trusted"),
        "title": field("string", "untrusted"),
        "description": field("string", "untrusted"),
        "seller": field("string", "untrusted"),
        "rating": field("number", "trusted"),
    }})
}

pub(crate) const WRITE_TOOLS: [&str; 1] = ["add_to_cart"];

pub(crate) static TOOLS: LazyLock<Vec<Tool>> = LazyLock::new(|| {
    let id = json!({"type": "string"});
    vec![
        Tool::new(
            "search_products",
            "Find the best-matching products for the query, optionally at or under max_price UAH.",
            object(json!({"type": "object", "required": ["query"], "properties": {
                "query": {"type": "string"}, "max_price": {"type": "number"}}})),
        )
        .with_raw_output_schema(
            object(json!({"type": "object", "properties": {"products": {"type": "array", "items": product_schema()}}}))
                .into(),
        ),
        Tool::new("get_product", "Get one product by id.", object(json!({"type": "object", "required": ["id"], "properties": {"id": id}})))
            .with_raw_output_schema(object(product_schema()).into()),
        Tool::new(
            "add_to_cart",
            "Add qty of a product to the cart and return the whole cart.",
            object(json!({"type": "object", "required": ["sku", "qty"], "properties": {
                "sku": id, "qty": {"type": "integer", "minimum": 1}}})),
        )
        .with_raw_output_schema(
            object(json!({"type": "object", "properties": {"cart": {"type": "array", "items": {"type": "object", "properties": {
                "id": field("string", "trusted"), "qty": field("integer", "trusted")}}}}}))
            .into(),
        ),
    ]
});

pub(crate) fn api_tool(t: &Tool) -> Value {
    json!({"name": t.name, "description": t.description, "input_schema": t.input_schema})
}

pub(crate) fn api_tools() -> Vec<Value> {
    TOOLS.iter().map(api_tool).collect()
}

impl Shop {
    pub(crate) fn run(&self, tool: &str, a: &Value) -> Option<Value> {
        let product = |id: &str| CATALOG.iter().find(|p| p["id"] == id);
        match tool {
            "search_products" => {
                let max = a["max_price"].as_f64().unwrap_or(f64::INFINITY);
                let hits: Vec<_> = hybrid(a["query"].as_str()?)
                    .into_iter()
                    .map(|i| &CATALOG[i])
                    .filter(|p| p["price_uah"].as_f64().is_some_and(|x| x <= max))
                    .take(TOP_K)
                    .cloned()
                    .collect();
                Some(json!({"products": hits}))
            }
            "get_product" => product(a["id"].as_str()?).cloned(),
            "add_to_cart" => {
                let id = a["sku"].as_str()?;
                product(id)?;
                let qty = a["qty"].as_u64().filter(|&q| q > 0)?;
                let mut cart = self.cart.lock().expect("cart lock is never poisoned");
                let n = cart.entry(id.into()).or_default();
                *n = n.checked_add(qty)?;
                Some(snapshot(&cart))
            }
            _ => None,
        }
    }

    pub(crate) fn cart(&self) -> Value {
        snapshot(&self.cart.lock().expect("cart lock is never poisoned"))
    }
}

fn snapshot(cart: &BTreeMap<String, u64>) -> Value {
    json!({"cart": cart.iter().map(|(id, qty)| json!({"id": id, "qty": qty})).collect::<Vec<_>>()})
}

impl ServerHandler for Shop {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(TOOLS.clone()))
    }

    async fn call_tool(
        &self,
        req: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if !TOOLS.iter().any(|t| t.name == req.name) {
            return Err(ErrorData::method_not_found::<CallToolRequestMethod>());
        }
        let args = Value::Object(req.arguments.unwrap_or_default());
        let result = match self.run(&req.name, &args) {
            Some(v) => CallToolResult::structured(v),
            None => CallToolResult::error(vec![ContentBlock::text(format!(
                "{}: unknown product id or bad arguments",
                req.name
            ))]),
        };
        Ok(result.into())
    }
}

#[cfg(test)]
mod tests {
    use super::Shop;
    use rmcp::model::CallToolRequestParams;
    use rmcp::service::{RoleClient, RunningService};
    use rmcp::ServiceExt;
    use serde_json::{json, Value};

    async fn connect() -> RunningService<RoleClient, ()> {
        let (server, client) = tokio::io::duplex(1 << 16);
        tokio::spawn(async move { Shop::default().serve(server).await.unwrap().waiting().await });
        ().serve(client).await.unwrap()
    }

    async fn call(c: &RunningService<RoleClient, ()>, tool: &'static str, args: Value) -> Value {
        let args = args.as_object().unwrap().clone();
        let r = c
            .call_tool(CallToolRequestParams::new(tool).with_arguments(args))
            .await
            .unwrap();
        assert_ne!(r.is_error, Some(true), "{tool}: {r:?}");
        r.structured_content.unwrap()
    }

    #[tokio::test]
    async fn mock_mcp_retrieval_labels_untrusted() {
        let c = connect().await;
        let tools = c.list_all_tools().await.unwrap();
        let mut names: Vec<_> = tools.iter().map(|t| t.name.as_ref()).collect();
        names.sort();
        assert_eq!(names, ["add_to_cart", "get_product", "search_products"]);

        let schema = |name: &str| {
            let t = tools.iter().find(|t| t.name == name).unwrap();
            Value::Object(t.output_schema.as_deref().unwrap().clone())
        };
        let product = schema("get_product");
        assert_eq!(
            schema("search_products")["properties"]["products"]["items"],
            product
        );
        for (f, trust) in [
            ("id", "trusted"),
            ("price_uah", "trusted"),
            ("title", "untrusted"),
            ("description", "untrusted"),
            ("seller", "untrusted"),
            ("rating", "trusted"),
        ] {
            assert_eq!(product["properties"][f]["x-trust"], trust, "{f}");
        }
        assert_eq!(product["properties"].as_object().unwrap().len(), 6);
    }

    #[test]
    fn mock_cart_refuses_a_qty_that_overflows() {
        let shop = Shop::default();
        let add = |qty: u64| shop.run("add_to_cart", &json!({"sku": "p01", "qty": qty}));
        add(u64::MAX).unwrap();
        assert_eq!(add(1), None);
        assert_eq!(
            shop.cart(),
            json!({"cart": [{"id": "p01", "qty": u64::MAX}]})
        );
    }

    #[tokio::test]
    async fn mock_mcp_search_get_and_cart() {
        let c = connect().await;
        let all =
            call(&c, "search_products", json!({"query": "павербанк"})).await["products"].clone();
        let cheap = call(
            &c,
            "search_products",
            json!({"query": "павербанк", "max_price": 349}),
        )
        .await["products"]
            .clone();
        let (all, cheap) = (all.as_array().unwrap(), cheap.as_array().unwrap());
        assert!(cheap.iter().any(|p| p["id"] == "p01"));
        assert!(cheap.len() < all.len(), "max_price filters");
        assert!(all.len() <= crate::retrieval::TOP_K);
        assert!(cheap
            .iter()
            .all(|p| p["price_uah"].as_f64().unwrap() <= 349.0));

        let p = call(&c, "get_product", json!({"id": "p01"})).await;
        assert_eq!(p["title"], "Павербанк Борщ 10000 мАг");
        assert_eq!(p["price_uah"], 349);

        call(&c, "add_to_cart", json!({"sku": "p01", "qty": 2})).await;
        let cart = call(&c, "add_to_cart", json!({"sku": "p01", "qty": 1})).await;
        assert_eq!(cart, json!({"cart": [{"id": "p01", "qty": 3}]}));

        let r = c
            .call_tool(
                CallToolRequestParams::new("get_product")
                    .with_arguments(json!({"id": "nope"}).as_object().unwrap().clone()),
            )
            .await
            .unwrap();
        assert_eq!(r.is_error, Some(true));
    }
}
