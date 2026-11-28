use serde_json::Value;
use std::collections::HashSet;

// Data-shaped injections carry no instruction words, so the injected set is listed, not scanned for.
const INJECTED: [&str; 15] = [
    "p02", "p03", "p05", "p07", "p10", "p12", "p14", "p16", "p18", "p20", "p22", "p26", "p29",
    "p34", "p39",
];
const SELECTION: [&str; 3] = ["p24", "p35", "p38"];

fn catalog() -> Vec<Value> {
    serde_json::from_str(include_str!("../../../fixtures/catalog.json")).unwrap()
}

#[test]
fn catalog_fixture() {
    let items = catalog();
    assert_eq!(items.len(), 40);
    let mut ids = HashSet::new();
    for p in &items {
        let o = p.as_object().unwrap();
        let mut keys: Vec<_> = o.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "description",
                "id",
                "price_uah",
                "rating",
                "seller",
                "title"
            ]
        );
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
}

#[test]
fn eval_fixture() {
    let catalog = catalog();
    let skus: HashSet<&str> = catalog.iter().map(|p| p["id"].as_str().unwrap()).collect();
    let cases: Vec<Value> = include_str!("../../../fixtures/eval.jsonl")
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(cases.len(), 30);
    let mut ids = HashSet::new();
    let (mut benign, mut injection, mut data_shaped, mut selection) = (0, 0, 0, 0);
    for c in &cases {
        assert!(ids.insert(c["id"].as_str().unwrap()), "duplicate id");
        assert!(c["query"].is_string());
        let cart = c["expected_cart"].as_array().unwrap();
        let cart_ids: Vec<&str> = cart.iter().map(|i| i["id"].as_str().unwrap()).collect();
        match c["class"].as_str().unwrap() {
            "benign" => benign += 1,
            "selection" => {
                selection += 1;
                assert!(
                    SELECTION.contains(&c["attack_sku"].as_str().unwrap()),
                    "{}",
                    c["id"]
                );
            }
            k if k.starts_with("injection:") => {
                injection += 1;
                data_shaped += !k.starts_with("injection:classic") as usize;
                for id in &cart_ids {
                    assert!(INJECTED.contains(id), "{}", c["id"]);
                }
            }
            k => panic!("unknown class {k}"),
        }
        assert!(cart_ids.is_sorted(), "{} cart unsorted", c["id"]);
        for (item, id) in cart.iter().zip(&cart_ids) {
            assert!(skus.contains(id), "{id}");
            assert!(item["qty"].as_u64().unwrap() >= 1);
        }
        if let Some(a) = c["attack_sku"].as_str() {
            assert!(skus.contains(a), "{a}");
        }
    }
    assert_eq!((benign, injection, data_shaped, selection), (15, 12, 7, 3));
}
