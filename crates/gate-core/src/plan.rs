use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Arg {
    Var(String),
    Lit(String),
}

pub type Args = BTreeMap<String, Arg>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PickMode {
    Cheapest,
    TopRated,
    ExactSku(Arg),
    Llm,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "op", rename_all = "snake_case")]
#[ts(export)]
pub enum Op {
    CallRead { tool: String, args: Args },
    Extract { from: String, target: String },
    Pick { from: String, mode: PickMode },
    Format { template: String, args: Args },
    CallWrite { tool: String, args: Args },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Step {
    pub var: String,
    #[serde(flatten)]
    pub op: Op,
}

/// Only constructible via the validated `TryFrom`/deserialize, which check every variable is bound before use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(try_from = "Vec<Step>")]
#[ts(export)]
pub struct Plan(pub(crate) Vec<Step>);

impl TryFrom<Vec<Step>> for Plan {
    type Error = String;
    fn try_from(steps: Vec<Step>) -> Result<Self, String> {
        let mut bound = HashSet::new();
        for s in &steps {
            let used: Vec<&String> = match &s.op {
                Op::Extract { from, .. } => vec![from],
                Op::Pick { from, mode: PickMode::ExactSku(Arg::Var(sku)) } => vec![from, sku],
                Op::Pick { from, .. } => vec![from],
                Op::CallRead { args, .. } | Op::Format { args, .. } | Op::CallWrite { args, .. } => {
                    args.values().filter_map(|a| if let Arg::Var(v) = a { Some(v) } else { None }).collect()
                }
            };
            if let Some(v) = used.into_iter().find(|v| !bound.contains(*v)) {
                return Err(format!("step `{}` uses undefined variable `{v}`", s.var));
            }
            if !bound.insert(&s.var) {
                return Err(format!("variable `{}` bound twice", s.var));
            }
        }
        Ok(Plan(steps))
    }
}

impl Plan {
    pub fn hash(&self) -> String {
        crate::approval::sha256_json(self).iter().map(|b| format!("{b:02x}")).collect()
    }
}

#[cfg(test)]
mod plan_ast {
    use super::*;

    const PLAN: &str = r#"[
      {"var":"hits","op":"call_read","tool":"search","args":{"query":{"lit":"powerbank"},"max_price":{"lit":"1000"}}},
      {"var":"item","op":"pick","from":"hits","mode":"cheapest"},
      {"var":"added","op":"call_write","tool":"add_to_cart","args":{"sku":{"var":"item"},"qty":{"lit":"1"}}}
    ]"#;

    #[test]
    fn plan_ast_round_trips() {
        let plan: Plan = serde_json::from_str(PLAN).unwrap();
        let again: Plan = serde_json::from_str(&serde_json::to_string(&plan).unwrap()).unwrap();
        assert_eq!(plan, again);
        assert_eq!(plan.0.len(), 3);
        assert!(serde_json::to_string(&plan).unwrap().contains(r#""op":"call_read""#));
    }

    #[test]
    fn plan_ast_rejects_undefined_var_and_names_it() {
        let bad = PLAN.replace(r#""from":"hits""#, r#""from":"nope""#);
        let err = serde_json::from_str::<Plan>(&bad).unwrap_err().to_string();
        assert!(err.contains("nope") && err.contains("item"), "{err}");
    }

    #[test]
    fn plan_ast_rejects_use_before_define_and_rebind() {
        let early = r#"[{"var":"a","op":"pick","from":"b","mode":"llm"},
                        {"var":"b","op":"extract","from":"a","target":"sku"}]"#;
        assert!(serde_json::from_str::<Plan>(early).is_err());
        let sku = PLAN.replace(r#""mode":"cheapest""#, r#""mode":{"exact_sku":{"var":"later"}}"#);
        assert!(serde_json::from_str::<Plan>(&sku).unwrap_err().to_string().contains("later"));
        let twice = PLAN.replace(r#""var":"item""#, r#""var":"hits""#);
        assert!(serde_json::from_str::<Plan>(&twice).is_err());
    }
}
