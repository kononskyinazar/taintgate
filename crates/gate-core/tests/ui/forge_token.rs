// Only `approve` (the human's click) mints a token, only the interpreter labels a value, and only
// `call_write`/`declassify` build a `Write`; their fields are private.
use gate_core::{ApprovalToken, Labeled, Source, Write, WriteArgs};

fn main() {
    let _forged = ApprovalToken { id: "x".into(), run_id: "r".into(), plan_hash: "p".into(), args_hash: [0; 32] };
    let _relabeled = Labeled { value: WriteArgs::new(), sources: [Source::User].into_iter().collect() };
    let _write = Write { tool: "add_to_cart".into(), args: WriteArgs::new(), approval: None };
}
