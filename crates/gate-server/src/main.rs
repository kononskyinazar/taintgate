mod adapter;
mod baseline;
mod eval;
mod events;
mod http;
mod llm;
mod mock_mcp;
mod planner;
mod quarantined;
mod retrieval;

use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("smoke-llm") => {
            if let Err(e) = smoke_llm().await {
                eprintln!("smoke-llm failed: {e}");
                std::process::exit(1);
            }
        }
        Some("mock-mcp") => {
            use rmcp::ServiceExt;
            let server = mock_mcp::Shop::default()
                .serve(rmcp::transport::stdio())
                .await
                .expect("mcp handshake");
            server.waiting().await.expect("mcp server");
        }
        Some("run") => {
            if let Err(e) = run(&std::env::args().skip(2).collect::<Vec<_>>()).await {
                eprintln!("run failed: {e}");
                std::process::exit(1);
            }
        }
        Some("serve") => {
            let live = std::env::args().nth(2).as_deref() == Some("--live");
            http::serve(ctx(if live {
                llm::Mode::Live
            } else {
                llm::Mode::Replay
            }))
            .await
        }
        Some("eval") => {
            let mode = match std::env::args().nth(2).as_deref() {
                Some("retrieval") => return eval_retrieval(),
                Some("--live") => llm::Mode::Live,
                Some("--replay") => llm::Mode::Replay,
                _ => {
                    eprintln!("eval takes retrieval, --live or --replay");
                    std::process::exit(2)
                }
            };
            if let Err(e) = eval::run(mode).await {
                eprintln!("eval failed: {e}");
                std::process::exit(1);
            }
        }
        _ => println!("ok"),
    }
}

struct RunArgs {
    mode: String,
    llm: llm::Mode,
    approve: bool,
    max_price: Option<u64>,
    query: String,
}

fn parse_run(args: &[String]) -> Result<RunArgs, String> {
    let (mut mode, mut llm, mut approve, mut max_price, mut query) =
        (None, None, false, None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--mode" => {
                mode = Some(
                    it.next()
                        .ok_or("--mode takes gate, baseline or spotlight")?
                        .clone(),
                )
            }
            "--replay" | "--live" if llm.is_some() => {
                return Err("pass exactly one of --replay or --live".into())
            }
            "--replay" => llm = Some(llm::Mode::Replay),
            "--live" => llm = Some(llm::Mode::Live),
            "--approve" => approve = true,
            "--max-price" => {
                let v = it.next().and_then(|v| v.parse().ok());
                max_price = Some(v.ok_or("--max-price takes a whole number of UAH")?);
            }
            f if f.starts_with("--") => return Err(format!("unknown flag {f}")),
            q if query.is_none() => query = Some(q.to_string()),
            q => {
                return Err(format!(
                    "unexpected argument {q:?}; quote the query as one argument"
                ))
            }
        }
    }
    Ok(RunArgs {
        mode: mode.ok_or("--mode is required: gate, baseline or spotlight")?,
        llm: llm.ok_or("pass exactly one of --replay or --live")?,
        approve,
        max_price,
        query: query.ok_or("missing query")?,
    })
}

/// The counter keeps ids unique when the clock is coarser than the gap between two runs.
fn correlation_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock after 1970")
        .as_nanos();
    format!("run-{nanos}-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

fn ctx(mode: llm::Mode) -> llm::Ctx {
    llm::Ctx {
        mode,
        cassettes: "cassettes".into(),
        runs: "runs".into(),
        id: correlation_id(),
        log: events::Log::default(),
    }
}

fn cli_approval(approve: bool) -> adapter::Approve {
    Box::new(move |_, tool, args, sources| {
        println!("approval needed: {tool} {}", json!(args));
        println!("  sources: {sources:?}");
        println!(
            "  {}",
            if approve {
                "approved (--approve)"
            } else {
                "denied (pass --approve to approve)"
            }
        );
        Some(approve)
    })
}

async fn run(args: &[String]) -> Result<(), String> {
    let a = parse_run(args)?;
    let ctx = ctx(a.llm);
    println!("correlation_id: {}", ctx.id);
    let cart = match a.mode.as_str() {
        "gate" => {
            let plan = planner::plan(&ctx, &a.query).await?;
            println!(
                "plan:\n{}",
                serde_json::to_string_pretty(&plan).expect("plan serializes")
            );
            let (outcome, cart) =
                adapter::run(&ctx, &a.query, plan, a.max_price, cli_approval(a.approve)).await?;
            println!("outcome: {outcome:?}");
            cart
        }
        m @ ("baseline" | "spotlight") => {
            let (text, cart) = baseline::run(&ctx, &a.query, m == "spotlight").await?;
            println!("final: {text}");
            cart
        }
        other => {
            return Err(format!(
                "unknown --mode {other:?}; expected gate, baseline or spotlight"
            ))
        }
    };
    println!("cart: {cart}");
    Ok(())
}

fn eval_retrieval() {
    let (out, summary) = retrieval::eval();
    print!("{summary}");
    std::fs::create_dir_all("results").expect("create results/");
    std::fs::write(
        "results/retrieval.json",
        serde_json::to_string_pretty(&out).unwrap() + "\n",
    )
    .expect("write results");
    println!("wrote results/retrieval.json");
}

async fn smoke_llm() -> Result<(), String> {
    let key = llm::api_key()?;
    for model in ["claude-sonnet-5-5", "claude-haiku-5-5"] {
        // Both models think by default; max_tokens leaves room so a text block is still emitted.
        let body = json!({
            "model": model,
            "max_tokens": 1024,
            "output_config": {"effort": "low"},
            "messages": [{"role": "user", "content": "Reply with the single word: pong"}],
        });
        let v = llm::post(&key, &body).await.0?;
        let text = llm::text(&v).ok_or_else(|| format!("{model}: no text block in response"))?;
        println!("{model}: {text}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<RunArgs, String> {
        parse_run(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn run_args_take_flags_in_any_order() {
        let a = parse(&[
            "--mode",
            "gate",
            "--replay",
            "знайди павербанк",
            "--max-price",
            "1000",
        ])
        .unwrap();
        assert_eq!(
            (a.mode.as_str(), a.query.as_str(), a.max_price),
            ("gate", "знайди павербанк", Some(1000))
        );
    }

    #[test]
    fn correlation_ids_are_unique_within_one_clock_tick() {
        assert_ne!(correlation_id(), correlation_id());
    }

    #[test]
    fn run_args_reject_missing_query_and_unknown_flags() {
        assert_eq!(
            parse(&["--replay", "--mode", "gate"]).err().unwrap(),
            "missing query"
        );
        assert!(parse(&["--mode", "gate", "--replay", "--aprove", "q"])
            .is_err_and(|e| e.contains("--aprove")));
        assert!(parse(&["--mode", "gate", "--replay", "--live", "q"]).is_err());
    }
}
