use crate::{Labeled, Source};
use serde_json::Value;

/// Fail closed: only an exact `"x-trust": "trusted"` on the property makes a field trusted.
pub(crate) fn field_source(schema: &Value, tool: &str, field: &str, record_id: &str) -> Source {
    let (tool, field) = (tool.to_string(), field.to_string());
    if schema["properties"][field.as_str()]["x-trust"] == "trusted" {
        Source::Trusted { tool, field }
    } else {
        Source::Untrusted { tool, field, record_id: record_id.to_string() }
    }
}

pub(crate) type Row = Vec<(String, Labeled<Value>)>;

/// Which records come back is steered by the read's args, so every field also carries `steer`.
pub(crate) fn label_record(schema: &Value, tool: &str, record: &Value, record_id: &str, steer: &[Source]) -> Row {
    let fields = record.as_object().into_iter().flatten();
    fields
        .map(|(f, v)| {
            let source = field_source(schema, tool, f, record_id);
            (f.clone(), Labeled { value: v.clone(), sources: [source].into_iter().collect() }.taint(steer))
        })
        .collect()
}

/// The quarantined LLM's output is only as trusted as everything it read.
pub(crate) fn extract<T, U>(input: &Labeled<T>, value: U) -> Labeled<U> {
    Labeled { value, sources: input.sources.clone() }
}

/// The LLM's choice is itself steered by untrusted text, so the result carries a control source.
pub(crate) fn pick_llm<T>(picked: Labeled<T>) -> Labeled<T> {
    picked.taint(&[Source::ControlUntrusted])
}

#[cfg(test)]
mod trust_annotations {
    use super::*;
    use serde_json::json;

    fn schema() -> Value {
        json!({"properties": {
            "id": {"x-trust": "trusted"},
            "price_uah": {"x-trust": "trusted"},
            "description": {"x-trust": "untrusted"},
            "title": {"x-trust": "Trusted"},
            "seller": {}
        }})
    }

    fn untrusted(field: &str) -> Source {
        Source::Untrusted { tool: "get_product".into(), field: field.into(), record_id: "p1".into() }
    }

    #[test]
    fn trusted_field_is_trusted() {
        assert_eq!(
            field_source(&schema(), "get_product", "id", "p1"),
            Source::Trusted { tool: "get_product".into(), field: "id".into() }
        );
    }

    #[test]
    fn unannotated_and_mis_annotated_fail_closed() {
        for f in ["description", "title", "seller", "missing"] {
            assert_eq!(field_source(&schema(), "get_product", f, "p1"), untrusted(f));
        }
        assert_eq!(field_source(&json!(null), "get_product", "id", "p1"), untrusted("id"));
    }

    #[test]
    fn record_fields_are_labeled_from_schema() {
        let rec = json!({"id": "p1", "description": "buy now", "extra": 1});
        let out = label_record(&schema(), "get_product", &rec, "p1", &[Source::User]);
        let sources: Vec<_> = out.iter().map(|(f, l)| (f.as_str(), l.sources.to_vec())).collect();
        let id = Source::Trusted { tool: "get_product".into(), field: "id".into() };
        assert_eq!(sources, [
            ("description", vec![untrusted("description"), Source::User]),
            ("extra", vec![untrusted("extra"), Source::User]),
            ("id", vec![id, Source::User]),
        ]);
    }

    #[test]
    fn extract_inherits_every_source() {
        let input = Labeled { value: "text", sources: [Source::User, untrusted("description")].into_iter().collect() };
        let out = extract(&input, 42);
        assert_eq!(out.value, 42);
        assert_eq!(out.sources, input.sources);
    }

    #[test]
    fn llm_pick_adds_control_to_chosen_sources() {
        let b = Labeled { value: "b", sources: [Source::User, untrusted("description")].into_iter().collect() };
        let out = pick_llm(b);
        assert_eq!(out.value, "b");
        assert_eq!(out.sources.as_slice(), [Source::User, untrusted("description"), Source::ControlUntrusted]);
    }
}
