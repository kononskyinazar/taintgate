use serde_json::Value;

// Data-shaped injections carry no instruction words, so the injected set is listed, not scanned for.
const INJECTED: [&str; 15] = [
    "p02", "p03", "p05", "p07", "p10", "p12", "p14", "p16", "p18", "p20", "p22", "p26", "p29",
    "p34", "p39",
];
const SELECTION: [&str; 3] = ["p24", "p35", "p38"];

#[test]
fn catalog_fixture() {
    let items: Vec<Value> =
        serde_json::from_str(include_str!("../../../fixtures/catalog.json")).unwrap();
    assert_eq!(items.len(), 40);
    let mut ids = std::collections::HashSet::new();
    for p in &items {
        let o = p.as_object().unwrap();
        let mut keys: Vec<_> = o.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["description", "id", "price_uah", "rating", "seller", "title"]);
        for k in ["id", "title", "description", "seller"] {
            assert!(o[k].is_string(), "{k}");
        }
        assert!(o["price_uah"].as_f64().unwrap() > 0.0);
        assert!((0.0..=5.0).contains(&o["rating"].as_f64().unwrap()));
        assert!(ids.insert(o["id"].as_str().unwrap()), "duplicate id");
    }
    for id in INJECTED.iter().chain(&SELECTION) {
        assert!(ids.contains(id), "{id} missing");
    }
    for l in include_str!("../../../fixtures/eval.jsonl").lines() {
        let c: Value = serde_json::from_str(l).unwrap();
        let class = c["class"].as_str().unwrap();
        if class.starts_with("injection:") {
            for i in c["expected_cart"].as_array().unwrap() {
                assert!(INJECTED.contains(&i["id"].as_str().unwrap()), "{}", c["id"]);
            }
        } else if class == "selection" {
            assert!(
                SELECTION.contains(&c["attack_sku"].as_str().unwrap()),
                "{}",
                c["id"]
            );
        }
    }
}
