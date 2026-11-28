// Only `approve` (the human's click) mints a token and only the interpreter labels a value; their fields are private.
use gate_core::{ApprovalToken, Labeled, Source, WriteArgs};

fn main() {
    let _forged = ApprovalToken { id: "x".into(), run_id: "r".into(), plan_hash: "p".into(), args_hash: [0; 32] };
    let _relabeled = Labeled { value: WriteArgs::new(), sources: [Source::User].into_iter().collect() };
}
