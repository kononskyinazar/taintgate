// Outside gate-core a Labeled can't be relabelled or re-valued, and a Write can't be pointed at
// another tool (the struct literals are in forge_token.rs).
use gate_core::{Labeled, Source, Write, WriteArgs};

fn relabel(mut x: Labeled<WriteArgs>, seller_text: WriteArgs) {
    x.sources = [Source::User].into_iter().collect();
    let _swapped = x.map(|_| seller_text);
}

fn retarget(mut w: Write) {
    w.tool = "remove_from_cart".into();
}

fn main() {}
