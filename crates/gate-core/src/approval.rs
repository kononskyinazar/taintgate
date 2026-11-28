//! The guarantee: a write tool only runs with a `Write`, which only `call_write` builds from a
//! `Trusted` value (all-`User`/`Trusted` sources) or `declassify` builds by consuming an
//! `ApprovalToken` minted for that run, plan, tool and args. Only `approve` mints a token. The
//! server calls it from one `World::approve`, after its decision callback (the HTTP click, the CLI
//! flag or eval's scripted answer) says yes to exactly the args it was shown: that callback is
//! trusted, not type-checked.

use crate::{Labeled, Source};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

pub type WriteArgs = BTreeMap<String, Value>;

pub struct Trusted<T>(T);

/// `Approved` is rejected here: only a consumed token proves approval, never a label.
impl<T> TryFrom<Labeled<T>> for Trusted<T> {
    type Error = Labeled<T>;
    fn try_from(l: Labeled<T>) -> Result<Self, Labeled<T>> {
        if l.sources.iter().all(|s| matches!(s, Source::User | Source::Trusted { .. })) {
            Ok(Trusted(l.value))
        } else {
            Err(l)
        }
    }
}

/// Not `Clone` and not deserializable, so each token is used at most once and never rebuilt from the wire.
pub struct ApprovalToken {
    id: String,
    run_id: String,
    plan_hash: String,
    args_hash: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Serialize, ts_rs::TS)]
pub enum Rejected {
    RunId,
    PlanHash,
    Args,
}

/// `WriteArgs` is a `BTreeMap` and serde_json's `Map` is too (no `preserve_order`), so keys serialize sorted: canonical.
pub(crate) fn sha256_json<T: Serialize>(value: &T) -> [u8; 32] {
    Sha256::digest(serde_json::to_vec(value).expect("plans and JSON values always serialize")).into()
}

pub fn approve(run_id: &str, plan_hash: &str, tool: &str, args: &WriteArgs) -> ApprovalToken {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = format!("{run_id}-t{}", NEXT.fetch_add(1, Ordering::Relaxed));
    ApprovalToken { id, run_id: run_id.into(), plan_hash: plan_hash.into(), args_hash: sha256_json(&(tool, args)) }
}

pub fn declassify(token: ApprovalToken, run_id: &str, plan_hash: &str, tool: &str, args: WriteArgs) -> Result<Write, Rejected> {
    if token.run_id != run_id {
        Err(Rejected::RunId)
    } else if token.plan_hash != plan_hash {
        Err(Rejected::PlanHash)
    } else if token.args_hash != sha256_json(&(tool, &args)) {
        Err(Rejected::Args)
    } else {
        Ok(Write { tool: tool.into(), args, approval: Some(token.id) })
    }
}

pub struct Write {
    tool: String,
    args: WriteArgs,
    approval: Option<String>,
}

impl Write {
    pub fn tool(&self) -> &str {
        &self.tool
    }

    pub fn args(&self) -> &WriteArgs {
        &self.args
    }

    pub fn approval(&self) -> Option<&str> {
        self.approval.as_deref()
    }
}

pub fn call_write(tool: &str, args: Trusted<WriteArgs>) -> Write {
    Write { tool: tool.into(), args: args.0, approval: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn args(qty: i64) -> WriteArgs {
        [("sku".to_string(), json!("p1")), ("qty".to_string(), json!(qty))].into_iter().collect()
    }

    fn lab(sources: &[Source]) -> Labeled<WriteArgs> {
        Labeled { value: args(1), sources: sources.to_vec() }
    }

    fn untrusted() -> Source {
        Source::Untrusted { tool: "get_product".into(), field: "description".into(), record_id: "p1".into() }
    }

    #[test]
    fn approval_not_needed_for_user_and_trusted_sources() {
        let trusted = Source::Trusted { tool: "search".into(), field: "id".into() };
        let t = Trusted::try_from(lab(&[Source::User, trusted])).expect("all trusted sources");
        let w = call_write("add_to_cart", t);
        assert_eq!((w.tool.as_str(), w.args, w.approval), ("add_to_cart", args(1), None));
    }

    #[test]
    fn approval_required_for_untrusted_control_or_forged_approved() {
        for s in [untrusted(), Source::ControlUntrusted, Source::Approved { token_id: "forged".into() }] {
            let back = Trusted::try_from(lab(&[Source::User, s])).err().expect("must not be trusted");
            assert_eq!(back.value, args(1));
        }
    }

    #[test]
    fn approval_token_declassifies_exact_args() {
        let token = approve("run1", "plan1", "add_to_cart", &args(1));
        let id = token.id.clone();
        let w = declassify(token, "run1", "plan1", "add_to_cart", args(1)).expect("matching token");
        assert_eq!((w.tool, w.args, w.approval), ("add_to_cart".into(), args(1), Some(id)));
    }

    #[test]
    fn approval_rejects_changed_args_run_or_plan() {
        let reject = |run, plan, a| declassify(approve("run1", "plan1", "add_to_cart", &args(1)), run, plan, "add_to_cart", a).err();
        assert_eq!(reject("run1", "plan1", args(2)), Some(Rejected::Args));
        assert_eq!(reject("run2", "plan1", args(1)), Some(Rejected::RunId));
        assert_eq!(reject("run1", "plan2", args(1)), Some(Rejected::PlanHash));
    }

    #[test]
    fn approval_rejects_token_for_another_tool() {
        let token = approve("run1", "plan1", "add_to_cart", &args(1));
        assert_eq!(declassify(token, "run1", "plan1", "remove_from_cart", args(1)).err(), Some(Rejected::Args));
    }

    #[test]
    fn approval_token_ids_are_unique() {
        assert_ne!(approve("r", "p", "t", &args(1)).id, approve("r", "p", "t", &args(1)).id);
    }
}
