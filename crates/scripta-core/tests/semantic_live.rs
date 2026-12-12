//! Live neural-embedding verification against the real all-MiniLM-L6-v2
//! model. Ignored by default because it downloads ~90 MB of weights; run with
//! `cargo test -p scripta-core --test semantic_live -- --ignored`.

use scripta_core::{CorpusEntry, Embedder, FastEmbedder, SemanticIndex};

#[test]
#[ignore = "downloads the real embedding model"]
fn neural_embeddings_rank_meaning_not_keywords() {
    let cache = std::env::var("SCRIPTA_SEMANTIC_CACHE")
        .map(Into::into)
        .unwrap_or_else(|_| std::env::temp_dir().join("scripta-semantic-test-cache"));
    let mut embedder = FastEmbedder::load(&cache).expect("model loads");

    // Meaning closeness must dominate keyword absence: a query about retrying
    // flaky network calls should rank a backoff-retry snippet above an
    // unrelated snippet sharing none of the words.
    let entries = vec![
        CorpusEntry::new("snippet", 1, "Retry with Exponential Backoff", "fetch wrapper that retries failed http requests with jittered exponential backoff and timeout"),
        CorpusEntry::new("snippet", 2, "Debounce Search Input", "delays keystroke handling in a text field until typing pauses"),
        CorpusEntry::new("note", 3, "Grocery List", "milk eggs bread coffee beans"),
    ];
    let texts: Vec<String> = entries.iter().map(|e| e.embeddable_text()).collect();
    let vectors = embedder.embed(&texts).expect("embed corpus");

    let directory = tempfile::tempdir().unwrap();
    let mut index = SemanticIndex::open(directory.path().join("index.json")).unwrap();
    let mut embedding_calls = 0;
    index
        .sync(&entries, &mut embedder, |_, _| {
            embedding_calls += 1;
        })
        .expect("sync");
    assert!(embedding_calls > 0);

    let query = embedder
        .embed(&["retry logic for flaky network calls".to_string()])
        .expect("embed query")
        .remove(0);
    let hits = index.rank_hybrid(&query, "retry logic for flaky network calls", 3);
    assert_eq!(hits[0].0, "snippet:1", "retry snippet must win on meaning: {hits:?}");
    // Both unrelated entries must score meaningfully below the match, and the
    // margin must come from meaning rather than keyword overlap (the query
    // shares no words with the retry snippet body beyond "retry"/"retries").
    assert!(hits[0].4 - hits[1].4 > 0.1, "meaning gap too small: {hits:?}");
    assert!(hits[0].4 - hits[2].4 > 0.1, "meaning gap too small: {hits:?}");
    drop(vectors);
}
