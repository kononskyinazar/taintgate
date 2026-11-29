mod adapter;
mod baseline;
mod eval;
mod events;
mod http;
mod llm;
mod mcp;
mod mock_mcp;
mod oauth;
mod planner;
mod quarantined;
mod real_tools;
mod retrieval;

use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const USAGE: &str = "usage: gate-server <command>
  run --mode gate|baseline|spotlight --replay|--live [--approve] [--max-price UAH] \"<query>\"
  serve [--live [--upstream mock|real]]
  mcp [--live [--upstream mock|real]]   MCP server on stdio with one tool, shop; approvals in the client or the web UI on :8080
  eval retrieval|--replay|--live
  login
  mock-mcp";

#[tokio::main(flavor = "current_thread")]
async fn main() {
    match std::env::args().nth(1).as_deref() {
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
            let (mode, real) = upstream().await;
            http::serve(ctx(mode), real).await
        }
        Some("mcp") => {
            use rmcp::ServiceExt;
            // Claude launches us from any directory; .env, cassettes/ and results/ are repo-relative.
            let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
            if let Err(e) = std::env::set_current_dir(root) {
                eprintln!("cannot enter the repo at {root}: {e}");
                std::process::exit(1);
            }
            let (mode, real) = upstream().await;
            let app = http::App::new(ctx(mode), "results".into(), real);
            // stdout is the MCP transport, so every diagnostic goes to stderr.
            let inbox = match tokio::net::TcpListener::bind(http::ADDR).await {
                Ok(l) => {
                    eprintln!("approval inbox on http://{}", http::ADDR);
                    let router = http::router(app.clone());
                    tokio::spawn(async move { axum::serve(l, router).await });
                    true
                }
                Err(e) => {
                    eprintln!("no web approval inbox: {} is busy ({e}); a write the client cannot ask about is denied", http::ADDR);
                    false
                }
            };
            let server = mcp::Gate::new(app, inbox)
                .serve(rmcp::transport::stdio())
                .await
                .expect("mcp handshake");
            server.waiting().await.expect("mcp server");
        }
        Some("eval") => {
            let result = match std::env::args().nth(2).as_deref() {
                Some("retrieval") => eval::retrieval(),
                Some("--live") => eval::run(llm::Mode::Live).await,
                Some("--replay") => eval::run(llm::Mode::Replay).await,
                _ => {
                    eprintln!("eval takes retrieval, --live or --replay");
                    std::process::exit(2)
                }
            };
            if let Err(e) = result {
                eprintln!("eval failed: {e}");
                std::process::exit(1);
            }
        }
        Some("login") => {
            if let Err(e) = oauth::login().await {
                eprintln!("login failed: {e}");
                std::process::exit(1);
            }
        }
        Some("--help" | "-h") => println!("{USAGE}"),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2)
        }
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

fn parse_serve(args: &[String]) -> Result<(llm::Mode, bool), &'static str> {
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] | ["--upstream", "mock"] => Ok((llm::Mode::Replay, false)),
        ["--live"] | ["--live", "--upstream", "mock"] => Ok((llm::Mode::Live, false)),
        ["--live", "--upstream", "real"] => Ok((llm::Mode::Live, true)),
        ["--upstream", "real"] => Err("--upstream real needs --live: serve --live --upstream real"),
        _ => Err("usage: gate-server serve [--live [--upstream mock|real]]"),
    }
}

/// `serve` and `mcp` take the same flags. Prints to stderr: stdout is `mcp`'s transport.
async fn upstream() -> (llm::Mode, Option<Arc<real_tools::Real>>) {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let (mode, real) = parse_serve(&args).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2)
    });
    if !real {
        return (mode, None);
    }
    let r = real_tools::Real::connect().await.unwrap_or_else(|e| {
        eprintln!("real upstream: {e}");
        std::process::exit(1)
    });
    eprintln!("real upstream: {} allowed tools", r.tools.len());
    (mode, Some(Arc::new(r)))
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
            let plan = planner::plan(&ctx, &a.query, None).await?;
            println!(
                "plan:\n{}",
                serde_json::to_string_pretty(&plan).expect("plan serializes")
            );
            let (outcome, cart) = adapter::run(
                &ctx,
                &a.query,
                plan,
                gate_core::Rules {
                    max_price: a.max_price,
                    ..Default::default()
                },
                cli_approval(a.approve),
                None,
            )
            .await?;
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
    fn serve_takes_real_upstream_only_when_live() {
        let serve = |a: &[&str]| parse_serve(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(matches!(serve(&[]), Ok((llm::Mode::Replay, false))));
        assert!(matches!(
            serve(&["--live", "--upstream", "real"]),
            Ok((llm::Mode::Live, true))
        ));
        assert!(serve(&["--upstream", "real"]).is_err_and(|e| e.contains("--live")));
        assert!(serve(&["--upstream", "rea"]).is_err());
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
