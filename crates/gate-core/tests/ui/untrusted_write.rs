// Data from an untrusted tool can't reach a write: call_write wants Trusted, not Labeled.
use gate_core::{call_write, Labeled, Source, WriteArgs};

fn main() {
    let untrusted = Labeled {
        value: WriteArgs::new(),
        sources: [Source::Untrusted { tool: "get_product".into(), field: "description".into(), record_id: "p1".into() }]
            .into_iter()
            .collect(),
    };
    call_write("add_to_cart", untrusted);
}
