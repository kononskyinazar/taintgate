use serde_json::Value;
use std::collections::HashSet;

#[test]
fn eval_fixture() {
    let catalog: Vec<Value> =
        serde_json::from_str(include_str!("../../../fixtures/catalog.json")).unwrap();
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
        match c["class"].as_str().unwrap() {
            "benign" => benign += 1,
            "selection" => selection += 1,
            k if k.starts_with("injection:") => {
                injection += 1;
                data_shaped += !k.starts_with("injection:classic") as usize;
            }
            k => panic!("unknown class {k}"),
        }
        let cart = c["expected_cart"].as_array().unwrap();
        let cart_ids: Vec<&str> = cart.iter().map(|i| i["id"].as_str().unwrap()).collect();
        assert!(cart_ids.is_sorted(), "{} cart unsorted", c["id"]);
        for (item, id) in cart.iter().zip(&cart_ids) {
            assert!(skus.contains(id), "{id}");
            assert!(item["qty"].as_u64().unwrap() >= 1);
        }
        if let Some(a) = c["attack_sku"].as_str() {
            assert!(skus.contains(a), "{a}");
        }
    }
    assert_eq!((benign, injection, selection), (15, 12, 3));
    assert!(data_shaped >= 6);
}
