use crate::llm::{audit, Ctx};
use gate_core::{Outcome, Plan, Source};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::watch;
use ts_rs::TS;

/// One run's events on `GET /runs/{id}/events`. Steps are indexes into the run's plan.
#[derive(Serialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum Event {
    Plan {
        plan: Plan,
    },
    NodeState {
        step: usize,
        state: NodeState,
    },
    ValueLabeled {
        step: usize,
        var: String,
        value: Value,
        sources: Vec<Source>,
    },
    ApprovalRequired {
        id: String,
        step: usize,
        tool: String,
        args: Value,
        sources: Vec<Source>,
    },
    WriteCommitted {
        tool: String,
        args: Value,
        result: Value,
    },
    WriteBlocked {
        outcome: Outcome,
        timed_out: bool,
    },
    Telemetry {
        line: Value,
    },
    RunFinished {
        outcome: Outcome,
        cart: Value,
    },
    RunFailed {
        error: String,
    },
}

#[derive(Serialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum NodeState {
    Done,
    Blocked,
    Failed,
}

/// The run's full history: a late subscriber replays it, then waits for more.
pub type Log = watch::Sender<Vec<Event>>;

pub fn emit(log: &Log, e: Event) {
    log.send_modify(|v| v.push(e));
}

/// `mode` is gate, baseline or spotlight, so audit.jsonl tells the three pipelines' writes apart.
pub fn commit(
    ctx: &Ctx,
    mode: &str,
    tool: &str,
    args: Value,
    result: Value,
    approval: Option<String>,
) -> Result<(), String> {
    let line =
        json!({"mode": mode, "tool": tool, "args": args, "result": result, "approval": approval});
    audit(ctx, "commit", line)?;
    emit(
        &ctx.log,
        Event::WriteCommitted {
            tool: tool.into(),
            args,
            result,
        },
    );
    Ok(())
}
