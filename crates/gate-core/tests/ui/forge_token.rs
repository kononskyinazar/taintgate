// Only `approve` (the human's click) mints a token; its fields are private.
use gate_core::ApprovalToken;

fn main() {
    let _forged = ApprovalToken { id: "x".into(), run_id: "r".into(), plan_hash: "p".into(), args_hash: [0; 32] };
}
