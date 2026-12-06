//! Local semantic search: chunking, embeddings and ranked retrieval.
//!
//! Boundary: this crate owns indexing and querying only. It must not depend on
//! `eframe`/`egui`; the search bar hands it a [`SearchRequest`] and renders the
//! returned hits. SurrealDB (`kv-surrealkv`), the Ollama client and the
//! document extractors arrive in Этап 6, behind the types fixed here.

use serde::{Deserialize, Serialize};

/// Embedding width fixed by the SurrealQL schema (`HNSW DIMENSION 768`).
pub const EMBEDDING_DIMENSION: usize = 768;

/// Target chunk size and overlap from `ARCHITECTURE.md`.
pub const CHUNK_TOKENS: usize = 512;
pub const CHUNK_OVERLAP_TOKENS: usize = 64;

/// The four modes offered by the search bar switcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchMode {
    /// Instant filename lookup through the NTFS MFT.
    MftName,
    /// Cosine similarity over `HNSW` vectors.
    AiVector,
    /// BM25 exact-term search.
    AiFullText,
    /// `HNSW` + `BM25` fused with Reciprocal Rank Fusion.
    AiHybrid,
}

impl SearchMode {
    /// Order used by the UI toggle, matching the labels in `ARCHITECTURE.md`.
    pub const ALL: [Self; 4] = [
        Self::MftName,
        Self::AiVector,
        Self::AiFullText,
        Self::AiHybrid,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::MftName => "[MFT Name]",
            Self::AiVector => "[AI Vector]",
            Self::AiFullText => "[AI Full-Text]",
            Self::AiHybrid => "[AI Hybrid]",
        }
    }

    /// Modes that need the embedding model to be reachable.
    pub fn needs_embeddings(self) -> bool {
        !matches!(self, Self::MftName)
    }
}

/// Splits a document into overlapping token windows.
///
/// A pure function so it can be unit-tested and so the async wrapper below has
/// nothing but CPU work to move off the runtime threads.
pub fn chunk_tokens(text: &str) -> Vec<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let step = CHUNK_TOKENS.saturating_sub(CHUNK_OVERLAP_TOKENS).max(1);
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < words.len() {
        let end = (start + CHUNK_TOKENS).min(words.len());
        chunks.push(words[start..end].join(" "));
        if end == words.len() {
            break;
        }
        start += step;
    }
    chunks
}

/// Chunks a document on the blocking pool.
///
/// Extraction and chunking are CPU-bound; running them on a runtime thread
/// would stall the UI-facing search requests that share this runtime.
pub async fn chunk_document(text: String) -> Result<Vec<String>, SearchError> {
    tokio::task::spawn_blocking(move || chunk_tokens(&text))
        .await
        .map_err(|error| SearchError::Extract {
            path: "<in-memory>".to_string(),
            reason: error.to_string(),
        })
}

/// Reciprocal Rank Fusion constant; the value used by the reference RRF paper.
pub const RRF_K: f32 = 60.0;

/// A single retrieval request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchRequest {
    pub query: String,
    pub mode: SearchMode,
    pub limit: usize,
}

impl SearchRequest {
    pub fn new(query: impl Into<String>, mode: SearchMode, limit: usize) -> Self {
        Self {
            query: query.into(),
            mode,
            limit,
        }
    }
}

/// One ranked hit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub path: String,
    pub score: f32,
    /// Short excerpt around the match, when the backend can produce one.
    pub snippet: Option<String>,
}

/// Fuses two ranked lists with Reciprocal Rank Fusion.
///
/// Ranks are 1-based; a document missing from one list still contributes the
/// other list's term, which is what makes hybrid search degrade gracefully when
/// only one index has a candidate.
pub fn reciprocal_rank_fusion(vector: &[String], full_text: &[String]) -> Vec<(String, f32)> {
    let mut scores: Vec<(String, f32)> = Vec::new();
    let mut accumulate = |list: &[String]| {
        for (index, path) in list.iter().enumerate() {
            let contribution = 1.0 / (RRF_K + (index as f32 + 1.0));
            match scores.iter_mut().find(|(existing, _)| existing == path) {
                Some((_, score)) => *score += contribution,
                None => scores.push((path.clone(), contribution)),
            }
        }
    };
    accumulate(vector);
    accumulate(full_text);
    scores.sort_by(|left, right| {
        right
            .1
            .partial_cmp(&left.1)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    scores
}

#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    #[error("semantic database failed: {0}")]
    Database(String),
    #[error("embedding service at {endpoint} is unavailable: {reason}")]
    EmbeddingsUnavailable { endpoint: String, reason: String },
    #[error("document '{path}' could not be read: {reason}")]
    Extract { path: String, reason: String },
    #[error("chunk vector has {actual} dimensions, expected {expected}")]
    DimensionMismatch { actual: usize, expected: usize },
    #[error("search I/O failed for {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rrf_prefers_documents_found_by_both_indexes() {
        let vector = vec!["a.md".to_string(), "b.md".to_string()];
        let full_text = vec!["b.md".to_string(), "c.md".to_string()];
        let fused = reciprocal_rank_fusion(&vector, &full_text);
        assert_eq!(fused[0].0, "b.md");
        assert!(fused[0].1 > fused[1].1);
    }

    #[test]
    fn rrf_handles_an_empty_list() {
        let fused = reciprocal_rank_fusion(&[], &["only.md".to_string()]);
        assert_eq!(fused.len(), 1);
        assert_eq!(fused[0].0, "only.md");
    }

    #[test]
    fn only_mft_mode_skips_embeddings() {
        assert!(!SearchMode::MftName.needs_embeddings());
        assert!(SearchMode::AiHybrid.needs_embeddings());
        assert_eq!(SearchMode::ALL.len(), 4);
    }

    #[test]
    fn short_documents_produce_a_single_chunk() {
        let chunks = chunk_tokens("alpha beta gamma");
        assert_eq!(chunks, vec!["alpha beta gamma".to_string()]);
    }

    #[test]
    fn long_documents_overlap_by_the_declared_window() {
        let text = (0..CHUNK_TOKENS + 10)
            .map(|index| format!("w{index}"))
            .collect::<Vec<_>>()
            .join(" ");
        let chunks = chunk_tokens(&text);
        assert_eq!(chunks.len(), 2);
        let first: Vec<&str> = chunks[0].split_whitespace().collect();
        let second: Vec<&str> = chunks[1].split_whitespace().collect();
        assert_eq!(first.len(), CHUNK_TOKENS);
        // Начало второго чанка совпадает с последними CHUNK_OVERLAP_TOKENS словами первого.
        let tail = &first[CHUNK_TOKENS - CHUNK_OVERLAP_TOKENS..];
        assert_eq!(tail, &second[..CHUNK_OVERLAP_TOKENS]);
    }

    #[test]
    fn empty_documents_produce_no_chunks() {
        assert!(chunk_tokens("   \n\t ").is_empty());
    }
}
