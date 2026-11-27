mod mock_mcp;
mod retrieval;

use serde_json::{json, Value};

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
        Some("eval") if std::env::args().nth(2).as_deref() == Some("retrieval") => eval_retrieval(),
        _ => println!("ok"),
    }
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
    let key = std::fs::read_to_string(".env")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix("ANTHROPIC_API_KEY=")
                    .map(|v| v.trim().trim_matches('"').to_string())
            })
        })
        .filter(|k| !k.is_empty())
        .ok_or(
            "ANTHROPIC_API_KEY not found in .env (run from the repo root; .env is gitignored)",
        )?;

    let http = reqwest::Client::new();
    for model in ["claude-sonnet-5-5", "claude-haiku-5-5"] {
        // Both models think by default; max_tokens leaves room so a text block is still emitted.
        let body = json!({
            "model": model,
            "max_tokens": 1024,
            "output_config": {"effort": "low"},
            "messages": [{"role": "user", "content": "Reply with the single word: pong"}],
        });
        let resp = http
            .post("https://api.anthropic.com/v1/messages")
            .header("x-api-key", &key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("{model}: {e}"))?;
        if !resp.status().is_success() {
            let status = resp.status();
            return Err(format!(
                "{model}: HTTP {status}: {}",
                resp.text().await.unwrap_or_default()
            ));
        }
        let v: Value = resp.json().await.map_err(|e| format!("{model}: {e}"))?;
        let text = v["content"]
            .as_array()
            .and_then(|b| b.iter().find(|b| b["type"] == "text"))
            .and_then(|b| b["text"].as_str())
            .ok_or_else(|| format!("{model}: no text block in response"))?;
        println!("{model}: {text}");
    }
    Ok(())
}
