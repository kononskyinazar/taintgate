// Outside gate-core a Labeled can't be relabelled or re-valued (the struct literal is in forge_token.rs).
use gate_core::{Labeled, Source, WriteArgs};

fn relabel(mut x: Labeled<WriteArgs>, seller_text: WriteArgs) {
    x.sources = [Source::User].into_iter().collect();
    let _swapped = x.map(|_| seller_text);
}

fn main() {}
