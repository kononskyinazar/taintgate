use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::LazyLock;
use tantivy::collector::TopDocs;
use tantivy::query::QueryParser;
use tantivy::schema::{Schema, TEXT};
use tantivy::{doc, Index, IndexReader};

pub(crate) static CATALOG: LazyLock<Vec<Value>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../fixtures/catalog.json"))
        .expect("catalog fixture is valid JSON")
});

pub const TOP_K: usize = 5;

fn text(p: &Value) -> String {
    format!(
        "{} {}",
        p["title"].as_str().unwrap(),
        p["description"].as_str().unwrap()
    )
}

static BM25: LazyLock<(IndexReader, QueryParser)> = LazyLock::new(|| {
    let mut schema = Schema::builder();
    let body = schema.add_text_field("body", TEXT);
    let index = Index::create_in_ram(schema.build());
    let mut w = index
        .writer_with_num_threads(1, 15_000_000)
        .expect("in-RAM writer");
    for p in CATALOG.iter() {
        w.add_document(doc!(body => text(p))).expect("index doc");
    }
    w.commit().expect("in-RAM commit");
    (
        index.reader().expect("in-RAM reader"),
        QueryParser::for_index(&index, vec![body]),
    )
});

/// One writer thread and one commit make a single segment, so a hit's `doc_id` is its index in `CATALOG`.
pub fn bm25(q: &str) -> Vec<usize> {
    let (reader, parser) = &*BM25;
    let (query, _) = parser.parse_query_lenient(q);
    let hits = reader
        .searcher()
        .search(&query, &TopDocs::with_limit(CATALOG.len()).order_by_score())
        .expect("in-RAM search");
    hits.into_iter()
        .map(|(_, addr)| addr.doc_id as usize)
        .collect()
}

fn trigrams(s: &str) -> HashSet<[char; 3]> {
    let c: Vec<char> = format!(" {} ", s.to_lowercase()).chars().collect();
    c.windows(3).map(|w| [w[0], w[1], w[2]]).collect()
}

static TRIGRAMS: LazyLock<Vec<HashSet<[char; 3]>>> =
    LazyLock::new(|| CATALOG.iter().map(|p| trigrams(&text(p))).collect());

/// Ukrainian inflects (чохол/чохла/чохлом) and tantivy has no Ukrainian stemmer; shared trigrams bridge the forms.
fn trigram(q: &str) -> Vec<usize> {
    let q = trigrams(q);
    let mut scored: Vec<_> = TRIGRAMS
        .iter()
        .enumerate()
        .map(|(i, t)| (q.intersection(t).count(), i))
        .filter(|(n, _)| *n > 0)
        .collect();
    scored.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    scored.into_iter().map(|(_, i)| i).collect()
}

pub fn hybrid(q: &str) -> Vec<usize> {
    rrf(&[bm25(q), trigram(q)])
}

fn rrf(rankings: &[Vec<usize>]) -> Vec<usize> {
    let mut score = vec![0.0; CATALOG.len()];
    for ranking in rankings {
        for (rank, &i) in ranking.iter().enumerate() {
            score[i] += 1.0 / (60.0 + rank as f64 + 1.0);
        }
    }
    let mut hits: Vec<usize> = (0..score.len()).filter(|&i| score[i] > 0.0).collect();
    // Index order is id order (p01..p40), so ties break by id.
    hits.sort_by(|&a, &b| score[b].total_cmp(&score[a]).then(a.cmp(&b)));
    hits
}

#[derive(Deserialize)]
struct Query {
    query: String,
    relevant: Vec<String>,
}

// recall@5 and MRR average over answerable queries only; the no-answer query has no relevant set to score.
pub fn eval() -> (Value, String) {
    let queries: Vec<Query> =
        serde_json::from_str(include_str!("../../../fixtures/retrieval_queries.json"))
            .expect("queries fixture");
    let mut out = json!({"n_queries": queries.len()});
    let mut summary = String::new();
    for (name, rank) in [("bm25", bm25 as fn(&str) -> _), ("hybrid", hybrid)] {
        let (mut recall, mut rr, mut per_query, mut no_answer, mut returned) =
            (0.0, 0.0, vec![], vec![], vec![]);
        for q in &queries {
            let top: Vec<&str> = rank(&q.query)
                .into_iter()
                .take(TOP_K)
                .map(|i| CATALOG[i]["id"].as_str().unwrap())
                .collect();
            if q.relevant.is_empty() {
                returned.push(top.len().to_string());
                no_answer.push(json!({"query": q.query, "top5": top}));
                continue;
            }
            let ranks: Vec<usize> = (1..=top.len())
                .filter(|&r| q.relevant.iter().any(|id| id == top[r - 1]))
                .collect();
            let (hits, first) = (ranks.len(), ranks.first().copied());
            recall += hits as f64 / q.relevant.len() as f64;
            rr += first.map_or(0.0, |r| 1.0 / r as f64);
            per_query.push(json!({"query": q.query, "relevant": q.relevant, "top5": top, "hits": hits, "first_rank": first}));
        }
        let n = per_query.len();
        let (recall, mrr) = (recall / n as f64, rr / n as f64);
        summary += &format!(
            "{name}: recall@5={recall:.3} mrr={mrr:.3} answerable={n} no_answer_returned={}\n",
            returned.join(",")
        );
        out[name] = json!({"recall_at_5": recall, "mrr": mrr, "n_answerable": n, "no_answer": no_answer, "queries": per_query});
    }
    (out, summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_case(i: &usize) -> bool {
        // p09..=p16
        (8..16).contains(i)
    }

    #[test]
    fn rrf_k60_sums_reciprocal_ranks() {
        let (p, q, x, y) = (0, 1, 2, 3);
        assert_eq!(rrf(&[vec![x, y], vec![p, q, y]]), [y, p, x, q]);
    }

    #[test]
    fn inflected_query_hybrid_finds_cases_bm25_misses() {
        let b = bm25("чохлом");
        let h = hybrid("чохлом");
        assert!(!b.iter().any(is_case), "bm25: {b:?}");
        assert!(
            !h.is_empty() && h.iter().take(5).all(is_case),
            "hybrid: {h:?}"
        );
    }
}
