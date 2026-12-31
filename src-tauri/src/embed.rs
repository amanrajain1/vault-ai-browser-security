//! On-device text embeddings + semantic (vector) history search (brief §5.1 #4).
//!
//! Runs ENTIRELY on-device (privacy pitch) with ZERO external dependencies: a
//! hashed subword/word bag-of-features projected into a fixed-dimension unit
//! vector, ranked by cosine similarity. This gives relevance ranking and partial
//! (subword) matching — a real improvement over substring — while staying tiny,
//! offline, and dependency-light.
//!
//! UPGRADE SEAM to true transformer semantics (car↔automobile): replace `embed`
//! with a MiniLM-class embedder. The natural place is the frontend via
//! transformers.js (`@xenova/transformers`) with the ONNX model BUNDLED under
//! the app origin (`env.allowRemoteModels = false`) so the CSP stays closed and
//! nothing leaves the device; the frontend would then push vectors down via a
//! `set_history_embedding` command. Everything else here — the BLOB storage,
//! cosine KNN, and `search` — is embedder-agnostic and unchanged. For the
//! current history volume a brute-force KNN is ample; swap in HNSW only if the
//! log grows into the tens of thousands.

use rusqlite::Connection;
use serde::Serialize;

/// Embedding dimensionality. 256 is plenty for a hashed lexical space and keeps
/// each vector at 1 KB.
pub const DIM: usize = 256;

fn bucket(token: &str) -> usize {
    // FNV-1a → bucket. Deterministic, fast, no deps.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in token.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    (h % DIM as u64) as usize
}

/// Embed text into a unit-length feature vector. Features: whole words plus
/// their character trigrams (so "config" and "configuration" share mass).
pub fn embed(text: &str) -> Vec<f32> {
    let mut v = vec![0f32; DIM];
    let lower = text.to_lowercase();
    for word in lower.split(|c: char| !c.is_alphanumeric()) {
        if word.is_empty() {
            continue;
        }
        v[bucket(word)] += 1.0;
        let chars: Vec<char> = word.chars().collect();
        if chars.len() >= 3 {
            for w in chars.windows(3) {
                let tri: String = w.iter().collect();
                v[bucket(&tri)] += 0.5;
            }
        }
    }
    // L2-normalize so cosine == dot product and long pages don't dominate.
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in &mut v {
            *x /= norm;
        }
    }
    v
}

pub fn to_blob(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}

pub fn from_blob(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

/// Cosine similarity of two unit vectors (== dot product).
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[derive(Debug, Clone, Serialize)]
pub struct SemanticHit {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub visited_at: i64,
    pub score: f32,
}

/// Semantic KNN over the history embeddings. Brute-force cosine — fine for the
/// history volume; returns the top `limit` above a small relevance floor.
pub fn search(conn: &Connection, query: &str, limit: i64) -> Result<Vec<SemanticHit>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let qv = embed(q);
    let mut stmt = conn
        .prepare(
            "SELECT id, url, title, visited_at, embedding
             FROM history WHERE embedding IS NOT NULL",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            let blob: Vec<u8> = r.get(4)?;
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                blob,
            ))
        })
        .map_err(|e| e.to_string())?;

    let mut hits: Vec<SemanticHit> = Vec::new();
    for row in rows {
        let (id, url, title, visited_at, blob) = row.map_err(|e| e.to_string())?;
        let score = cosine(&qv, &from_blob(&blob));
        if score > 0.05 {
            hits.push(SemanticHit {
                id,
                url,
                title,
                visited_at,
                score,
            });
        }
    }
    hits.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    hits.truncate(limit.clamp(1, 100) as usize);
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedding_is_unit_length() {
        let v = embed("Rust async runtime tokio");
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-4, "not normalized: {norm}");
    }

    #[test]
    fn blob_roundtrips() {
        let v = embed("hello world");
        assert_eq!(from_blob(&to_blob(&v)), v);
    }

    #[test]
    fn related_text_scores_higher_than_unrelated() {
        let q = embed("kubernetes deployment config");
        let related = embed("How to configure a Kubernetes deployment");
        let unrelated = embed("banana bread recipe with walnuts");
        assert!(
            cosine(&q, &related) > cosine(&q, &unrelated),
            "related {} !> unrelated {}",
            cosine(&q, &related),
            cosine(&q, &unrelated)
        );
    }

    #[test]
    fn subword_partial_match() {
        // "config" should partially match "configuration" via shared trigrams.
        let a = embed("config");
        let b = embed("configuration");
        assert!(cosine(&a, &b) > 0.2, "subword overlap too low: {}", cosine(&a, &b));
    }
}
