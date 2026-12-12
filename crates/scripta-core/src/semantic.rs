//! Semantic search: corpus extraction, embedding-backed vector index, and
//! hybrid keyword/meaning ranking, mirroring massCode's semantic subsystem.

use std::collections::HashMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

/// One embeddable corpus record extracted from the vault.
#[derive(Clone, Debug, PartialEq)]
pub struct CorpusEntry {
    /// Stable identity, e.g. `snippet:3` or `note:7`.
    pub key: String,
    pub kind: &'static str,
    pub id: u64,
    pub title: String,
    pub text: String,
    pub hash: u64,
}

impl CorpusEntry {
    pub fn new(kind: &'static str, id: u64, title: &str, text: &str) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut hasher);
        Self {
            key: format!("{kind}:{id}"),
            kind,
            id,
            title: title.to_string(),
            text: text.to_string(),
            hash: hasher.finish(),
        }
    }

    /// Text actually embedded: the title carries meaning twice like massCode's
    /// keyword documents weight names over content.
    pub fn embeddable_text(&self) -> String {
        let mut text = format!("{}\n{}", self.title, self.text);
        text.truncate(4096);
        text
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct VectorRecord {
    key: String,
    kind: String,
    id: u64,
    title: String,
    text: String,
    hash: u64,
    vector: Vec<f32>,
}

/// Embedding provider so tests can substitute a deterministic fake.
pub trait Embedder {
    fn embed(&mut self, texts: &[String]) -> std::result::Result<Vec<Vec<f32>>, String>;
    fn dimensions(&self) -> usize;
}

/// Candle-backed neural embedder: sentence-transformers/all-MiniLM-L6-v2
/// (384 dimensions, ~90 MB download, pure Rust inference so it runs on any
/// glibc — unlike the ONNX Runtime prebuilts massCode's embeddinggemma uses).
pub struct FastEmbedder {
    model: candle_transformers::models::bert::BertModel,
    tokenizer: tokenizers::Tokenizer,
    device: candle_core::Device,
}

impl FastEmbedder {
    /// Load the model, downloading it into `cache_dir` on first use.
    pub fn load(cache_dir: &Path) -> std::result::Result<Self, String> {
        crate::install_crypto_provider();
        use candle_transformers::models::bert::{BertModel, Config};
        let api = hf_hub::api::sync::ApiBuilder::new()
            .with_cache_dir(cache_dir.to_path_buf())
            .build()
            .map_err(|error| format!("could not init HF hub: {error}"))?;
        let repo = api.model("sentence-transformers/all-MiniLM-L6-v2".to_string());
        let config_path = repo
            .get("config.json")
            .map_err(|error| format!("model config download failed: {error}"))?;
        let tokenizer_path = repo
            .get("tokenizer.json")
            .map_err(|error| format!("tokenizer download failed: {error}"))?;
        let weights_path = repo
            .get("model.safetensors")
            .map_err(|error| format!("model weights download failed: {error}"))?;
        let config: Config = serde_json::from_slice(
            &std::fs::read(&config_path).map_err(|error| error.to_string())?,
        )
        .map_err(|error| format!("invalid model config: {error}"))?;
        let mut tokenizer = tokenizers::Tokenizer::from_file(&tokenizer_path)
            .map_err(|error| format!("invalid tokenizer: {error}"))?;
        let _ = tokenizer.with_truncation(None);
        let device = candle_core::Device::Cpu;
        // Loaded fully into memory rather than memory-mapped so the crate can
        // keep its `forbid(unsafe_code)` guarantee; the tensors become the
        // model either way, so peak usage is identical after startup.
        let tensors = candle_core::safetensors::load(&weights_path, &device)
            .map_err(|error| format!("could not read weights: {error}"))?;
        let vb = candle_nn::VarBuilder::from_tensors(tensors, candle_core::DType::F32, &device);
        let model = BertModel::load(vb, &config)
            .map_err(|error| format!("could not load bert model: {error}"))?;
        Ok(Self { model, tokenizer, device })
    }
}

impl Embedder for FastEmbedder {
    fn embed(&mut self, texts: &[String]) -> std::result::Result<Vec<Vec<f32>>, String> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let encodings = self
            .tokenizer
            .encode_batch(texts.to_vec(), true)
            .map_err(|error| format!("tokenization failed: {error}"))?;
        let max_len = encodings
            .iter()
            .map(|encoding| encoding.get_ids().len())
            .max()
            .unwrap_or(0)
            .min(512);
        let batch = encodings.len();
        let mut ids = vec![0u32; batch * max_len];
        let mut type_ids = vec![0u32; batch * max_len];
        let mut mask = vec![0u32; batch * max_len];
        for (row, encoding) in encodings.iter().enumerate() {
            let len = encoding.get_ids().len().min(max_len);
            ids[row * max_len..row * max_len + len].copy_from_slice(&encoding.get_ids()[..len]);
            type_ids[row * max_len..row * max_len + len]
                .copy_from_slice(&encoding.get_type_ids()[..len]);
            for (index, item) in mask[row * max_len..row * max_len + len].iter_mut().enumerate() {
                let _ = index;
                *item = 1;
            }
        }
        let run = || -> candle_core::Result<Vec<Vec<f32>>> {
            let input_ids = candle_core::Tensor::from_vec(ids, (batch, max_len), &self.device)?;
            let token_type_ids =
                candle_core::Tensor::from_vec(type_ids, (batch, max_len), &self.device)?;
            let attention_mask =
                candle_core::Tensor::from_vec(mask, (batch, max_len), &self.device)?;
            let hidden =
                self.model
                    .forward(&input_ids, &token_type_ids, Some(&attention_mask))?;
            // Mean pooling over non-padding tokens, then L2 normalize.
            let mask_f = attention_mask.to_dtype(hidden.dtype())?.unsqueeze(2)?;
            let masked = hidden.broadcast_mul(&mask_f)?;
            let summed = masked.sum(1)?;
            let counts = mask_f.sum(1)?.clamp(1e-9, f64::MAX)?;
            let pooled = summed.broadcast_div(&counts)?;
            let norm = pooled.sqr()?.sum_keepdim(1)?.sqrt()?;
            let normalized = pooled.broadcast_div(&norm.clamp(1e-9, f64::MAX)?)?;
            Ok(normalized.to_vec2::<f32>()?)
        };
        run().map_err(|error| format!("embedding inference failed: {error}"))
    }

    fn dimensions(&self) -> usize {
        384
    }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let mut dot = 0.0;
    let mut na = 0.0;
    let mut nb = 0.0;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

/// Persistent vector index over the vault corpus.
pub struct SemanticIndex {
    path: PathBuf,
    records: Vec<VectorRecord>,
}

impl SemanticIndex {
    /// Open (or create) the persisted index at `path`.
    ///
    /// # Errors
    /// Returns an error when an existing index file cannot be parsed.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let records = match fs::read_to_string(&path) {
            Ok(source) => serde_json::from_str(&source)
                .map_err(|error| CoreError::Parse(format!("invalid semantic index: {error}")))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(CoreError::io(&path, error)),
        };
        Ok(Self { path, records })
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Incrementally sync the index to `entries`: embed new/changed records,
    /// drop removed ones. Reports `(done, total)` through `progress`.
    pub fn sync(
        &mut self,
        entries: &[CorpusEntry],
        embedder: &mut dyn Embedder,
        mut progress: impl FnMut(usize, usize),
    ) -> std::result::Result<(), String> {
        let existing: HashMap<String, VectorRecord> =
            self.records.drain(..).map(|r| (r.key.clone(), r)).collect();
        let mut next: Vec<VectorRecord> = Vec::with_capacity(entries.len());
        let mut fresh: Vec<(usize, &CorpusEntry)> = Vec::new();
        for (position, entry) in entries.iter().enumerate() {
            match existing.get(&entry.key) {
                Some(record) if record.hash == entry.hash => {
                    next.push(record.clone());
                }
                _ => fresh.push((position, entry)),
            }
        }
        // Keep positional placeholders so ordering stays stable.
        let mut by_position: HashMap<usize, VectorRecord> = HashMap::new();
        let total = fresh.len();
        const BATCH: usize = 16;
        for (batch_index, chunk) in fresh.chunks(BATCH).enumerate() {
            let texts: Vec<String> = chunk.iter().map(|(_, e)| e.embeddable_text()).collect();
            let vectors = embedder.embed(&texts)?;
            for ((position, entry), vector) in chunk.iter().zip(vectors) {
                by_position.insert(
                    *position,
                    VectorRecord {
                        key: entry.key.clone(),
                        kind: entry.kind.to_string(),
                        id: entry.id,
                        title: entry.title.clone(),
                        text: entry.text.clone(),
                        hash: entry.hash,
                        vector,
                    },
                );
            }
            progress(((batch_index + 1) * BATCH).min(total), total);
        }
        let mut final_records = Vec::with_capacity(entries.len());
        let mut reused = next.into_iter().map(|r| (r.key.clone(), r)).collect::<HashMap<_, _>>();
        for (position, entry) in entries.iter().enumerate() {
            if let Some(record) = by_position.remove(&position) {
                final_records.push(record);
            } else if let Some(record) = reused.remove(&entry.key) {
                final_records.push(record);
            }
        }
        self.records = final_records;
        self.save().map_err(|error| error.to_string())
    }

    fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
        }
        let payload = serde_json::to_string(&self.records)
            .map_err(|error| CoreError::Parse(format!("could not encode semantic index: {error}")))?;
        let temporary = self.path.with_extension("tmp");
        fs::write(&temporary, payload).map_err(|error| CoreError::io(&temporary, error))?;
        fs::rename(&temporary, &self.path).map_err(|error| CoreError::io(&self.path, error))?;
        Ok(())
    }

    /// Rank records against an embedded query vector; returns `(key, kind, id,
    /// title, score)` pairs, best first.
    pub fn rank(&self, query: &[f32], limit: usize) -> Vec<(String, String, u64, String, f32)> {
        self.rank_hybrid(query, "", limit)
    }

    /// Cosine meaning blended with keyword evidence, massCode-style hybrid:
    /// `0.65 * meaning + 0.35 * keywords`.
    pub fn rank_hybrid(
        &self,
        query: &[f32],
        query_text: &str,
        limit: usize,
    ) -> Vec<(String, String, u64, String, f32)> {
        let mut scored: Vec<_> = self
            .records
            .iter()
            .map(|record| {
                let meaning = cosine(query, &record.vector);
                let keywords = keyword_score(query_text, &record.title, &record.text);
                (
                    record.key.clone(),
                    record.kind.clone(),
                    record.id,
                    record.title.clone(),
                    0.65 * meaning + 0.35 * keywords,
                )
            })
            .collect();
        scored.sort_by(|a, b| b.4.total_cmp(&a.4));
        scored.truncate(limit);
        scored
    }
}

/// Lightweight keyword score in 0..=1 for hybrid ranking.
pub fn keyword_score(query: &str, title: &str, text: &str) -> f32 {
    let query = query.to_lowercase();
    let terms: Vec<&str> = query.split_whitespace().collect();
    if terms.is_empty() {
        return 0.0;
    }
    let title = title.to_lowercase();
    let text = text.to_lowercase();
    let mut score = 0.0f32;
    for term in terms {
        if title.contains(term) {
            score += 0.6;
        } else if text.contains(term) {
            score += 0.3;
        }
    }
    score.min(1.0f32)
}
