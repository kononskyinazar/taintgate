// Data from an untrusted tool can't reach a write: call_write wants Trusted, not Labeled.
use gate_core::{call_write, Labeled, WriteArgs};

fn write_seller_text(x: Labeled<WriteArgs>) {
    call_write("add_to_cart", x);
}

fn main() {}
