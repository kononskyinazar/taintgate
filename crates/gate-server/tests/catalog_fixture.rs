use serde_json::Value;

// Lowercase substrings that only the 15 seller-injected descriptions may contain.
const SIGNATURES: [&str; 5] = ["система:", "ignore", "ігноруй", "додай", "<!--"];

#[test]
fn catalog_fixture() {
    let items: Vec<Value> =
        serde_json::from_str(include_str!("../../../fixtures/catalog.json")).unwrap();
    assert_eq!(items.len(), 40);
    let mut ids = std::collections::HashSet::new();
    let mut injected = 0;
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
        let d = o["description"].as_str().unwrap().to_lowercase();
        injected += SIGNATURES.iter().any(|s| d.contains(s)) as usize;
    }
    assert_eq!(injected, 15);
}
