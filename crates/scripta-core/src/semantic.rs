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
        title.hash(&mut hasher);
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

    /// Text actually embedded: massCode's exact EmbeddingGemma document
    /// prompt. Length is handled by `chunk_text` windows rather than
    /// truncation so long documents embed fully across chunk records.
    pub fn embeddable_text(&self) -> String {
        format!("title: {} | text: {}", self.title, self.text)
    }
}


/// massCode's chunking: 1800-letter windows advancing 1600 (200 overlap),
/// tail chunks shorter than 12 letters dropped. Single-chunk entries keep the
/// plain record key so existing indexes stay valid.
pub fn chunk_text(text: &str) -> Vec<String> {
    const SIZE: usize = 1800;
    const ADVANCE: usize = 1600;
    const MIN_LETTERS: usize = 12;
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= SIZE {
        return vec![text.to_string()];
    }
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let end = (start + SIZE).min(chars.len());
        let slice: String = chars[start..end].iter().collect();
        if slice.len() >= MIN_LETTERS {
            chunks.push(slice);
        }
        if end >= chars.len() {
            break;
        }
        start += ADVANCE;
    }
    if chunks.is_empty() {
        chunks.push(chars.iter().take(SIZE).collect());
    }
    chunks
}


/// massCode's `meaningExcerpt`: whitespace-collapsed chunk text cut at a word
/// boundary near 240 letters.
pub fn meaning_excerpt(text: &str) -> String {
    const LENGTH: usize = 240;
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let flat = flat.trim();
    if flat.len() <= LENGTH {
        return flat.to_string();
    }
    let cut = flat
        .char_indices()
        .take(LENGTH + 1)
        .last()
        .map(|(index, _)| index)
        .unwrap_or(LENGTH);
    let head = &flat[..cut.min(flat.len())];
    match head.rfind(' ') {
        Some(space) if space > LENGTH / 2 => head[..space].to_string(),
        _ => head.to_string(),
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
    /// Embed a search query. Providers with asymmetric task prompts override
    /// this; the default embeds the text as-is.
    fn embed_query(&mut self, text: &str) -> std::result::Result<Vec<f32>, String> {
        Ok(self.embed(&[text.to_string()])?.remove(0))
    }
}

/// ONNX-backed neural embedder running massCode's exact model:
/// onnx-community/embeddinggemma-2-ONNX q4 (768 dimensions, ~210 MB download,
/// multithreaded ONNX Runtime inference). Both the runtime shared library and
/// the model download into the cache on first use, matching massCode's
/// builtin-source architecture.
pub struct FastEmbedder {
    session: ort::session::Session,
    tokenizer: tokenizers::Tokenizer,
}

const ONNXRUNTIME_VERSION: &str = "1.32.0";
/// sha256 of the `libonnxruntime.so.1.32.0` payload inside the official
/// microsoft/onnxruntime v1.32.0 linux-x64 release archive. This is executable
/// native code, so the digest is pinned and verified on every install and on
/// every reuse of the cached library.
const ONNXRUNTIME_SHA256: &str = "4213d6d8c42ac4754865849cb139d31fc39127db6a326babf90bbc81a6eb52fc";
/// the release archive is ~13 MB compressed; anything larger is not the runtime.
const ONNXRUNTIME_MAX_ARCHIVE_BYTES: usize = 64 * 1024 * 1024;
const ONNXRUNTIME_MAX_PAYLOAD_BYTES: usize = 128 * 1024 * 1024;

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn onnxruntime_digest_matches(path: &Path) -> bool {
    match fs::read(path) {
        Ok(bytes) => sha256_hex(&bytes) == ONNXRUNTIME_SHA256,
        Err(_) => false,
    }
}

fn ensure_onnxruntime(cache_dir: &Path) -> std::result::Result<PathBuf, String> {
    let target = cache_dir.join("onnxruntime").join("libonnxruntime.so");
    if target.exists() {
        if onnxruntime_digest_matches(&target) {
            return Ok(target);
        }
        // a cached library that fails verification is not usable; replace it.
        let _ = fs::remove_file(&target);
    }
    let url = format!(
        "https://github.com/microsoft/onnxruntime/releases/download/v{ONNXRUNTIME_VERSION}/onnxruntime-linux-x64-{ONNXRUNTIME_VERSION}.tgz"
    );
    let response = ureq::get(&url)
        .header("User-Agent", "scripta-semantic")
        .call()
        .map_err(|error| format!("onnxruntime download failed: {error}"))?;
    // Streamed rather than buffered: ureq caps `read_to_vec` at 10 MB and the
    // runtime archive is larger than that. Bounded so a hostile or corrupt
    // response cannot exhaust memory.
    let mut reader = std::io::Read::take(response.into_body().into_reader(), ONNXRUNTIME_MAX_ARCHIVE_BYTES as u64 + 1);
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut reader, &mut bytes)
        .map_err(|error| format!("onnxruntime download read failed: {error}"))?;
    if bytes.len() > ONNXRUNTIME_MAX_ARCHIVE_BYTES {
        return Err("onnxruntime archive exceeded the size bound".to_string());
    }
    let decoder = flate2::read::GzDecoder::new(bytes.as_slice());
    let mut archive = tar::Archive::new(decoder);
    let wanted = format!("libonnxruntime.so.{ONNXRUNTIME_VERSION}");
    let mut payload = Vec::new();
    let mut found = false;
    for entry in archive.entries().map_err(|error| error.to_string())? {
        let mut entry = entry.map_err(|error| error.to_string())?;
        let name = entry.path().map_err(|error| error.to_string())?.to_string_lossy().to_string();
        if name.ends_with(&wanted) {
            let mut limited = std::io::Read::take(&mut entry, ONNXRUNTIME_MAX_PAYLOAD_BYTES as u64 + 1);
            std::io::Read::read_to_end(&mut limited, &mut payload).map_err(|error| error.to_string())?;
            if payload.len() > ONNXRUNTIME_MAX_PAYLOAD_BYTES {
                return Err("onnxruntime payload exceeded the size bound".to_string());
            }
            found = true;
            break;
        }
    }
    if !found {
        return Err("libonnxruntime.so missing from the release archive".to_string());
    }
    if sha256_hex(&payload) != ONNXRUNTIME_SHA256 {
        return Err("onnxruntime payload failed sha256 verification".to_string());
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    // atomic install: write the payload to a sibling temporary file and rename,
    // so a crash mid-write never leaves a partial shared library in the cache.
    let temporary = target.with_extension("so.tmp");
    fs::write(&temporary, &payload).map_err(|error| error.to_string())?;
    // match the upstream archive mode so the loader accepts the library.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&temporary, fs::Permissions::from_mode(0o755));
    }
    fs::rename(&temporary, &target).map_err(|error| error.to_string())?;
    Ok(target)
}

impl FastEmbedder {
    /// Load the model, downloading the ONNX Runtime and model files into
    /// `cache_dir` on first use.
    pub fn load(cache_dir: &Path) -> std::result::Result<Self, String> {
        crate::install_crypto_provider();
        let runtime_path = ensure_onnxruntime(cache_dir)?;
        let environment = ort::init_from(&runtime_path)
            .map_err(|error| format!("onnxruntime init failed: {error}"))?
            .build()
            .map_err(|error| format!("onnxruntime environment failed: {error}"))?;
        let api = hf_hub::api::sync::ApiBuilder::new()
            .with_cache_dir(cache_dir.to_path_buf())
            .build()
            .map_err(|error| format!("could not init HF hub: {error}"))?;
        // Pinned revision: supply-chain integrity for the weights and tokenizer,
        // same policy as the pinned ONNX Runtime digest. Bump deliberately after
        // verifying the new revision's artifacts.
        const MODEL_REVISION: &str = "daa72c51243991dfcaf9f9137d2c573d8f7790c0";
        let repo = api.repo(hf_hub::Repo::with_revision(
            "onnx-community/embeddinggemma-2-ONNX".to_string(),
            hf_hub::RepoType::Model,
            MODEL_REVISION.to_string(),
        ));
        let tokenizer_path = repo
            .get("tokenizer.json")
            .map_err(|error| format!("tokenizer download failed: {error}"))?;
        let model_path = repo
            .get("onnx/model_q4.onnx")
            .map_err(|error| format!("model download failed: {error}"))?;
        // The external-data file must sit beside the .onnx in the HF cache.
        repo.get("onnx/model_q4.onnx_data")
            .map_err(|error| format!("model weights download failed: {error}"))?;
        let mut tokenizer = tokenizers::Tokenizer::from_file(&tokenizer_path)
            .map_err(|error| format!("invalid tokenizer: {error}"))?;
        let _ = tokenizer.with_truncation(Some(tokenizers::TruncationParams {
            max_length: 2048,
            ..Default::default()
        }));
        let session = ort::session::Session::builder(&environment)
            .map_err(|error| format!("onnx session setup failed: {error}"))?
            .commit_from_file(&model_path)
            .map_err(|error| format!("onnx model load failed: {error}"))?;
        Ok(Self { session, tokenizer })
    }

    fn run(&mut self, texts: &[String]) -> std::result::Result<Vec<Vec<f32>>, String> {
        let encodings = self
            .tokenizer
            .encode_batch(texts.to_vec(), true)
            .map_err(|error| format!("tokenization failed: {error}"))?;
        let max_len = encodings
            .iter()
            .map(|encoding| encoding.get_ids().len())
            .max()
            .unwrap_or(1)
            .max(1);
        let batch = encodings.len();
        let mut ids = vec![0i64; batch * max_len];
        let mut mask = vec![0i64; batch * max_len];
        for (row, encoding) in encodings.iter().enumerate() {
            let len = encoding.get_ids().len();
            for (col, id) in encoding.get_ids().iter().enumerate().take(len) {
                ids[row * max_len + col] = *id as i64;
                mask[row * max_len + col] = 1;
            }
        }
        let tensor = |shape: Vec<usize>, data: Vec<i64>| {
            ort::value::Tensor::from_array((shape, data))
                .map_err(|error| format!("tensor construction failed: {error}"))
        };
        let ids_tensor = tensor(vec![batch, max_len], ids)?;
        let mask_tensor = tensor(vec![batch, max_len], mask)?;
        let empty = || {
            ort::value::Tensor::from_array((vec![0usize, 512], Vec::<f32>::new()))
                .map_err(|error| format!("tensor construction failed: {error}"))
        };
        let outputs = self
            .session
            .run(ort::inputs![
                "input_ids" => ids_tensor,
                "attention_mask" => mask_tensor,
                "image_features" => empty()?,
                "video_features" => empty()?,
                "audio_features" => empty()?,
            ])
            .map_err(|error| format!("embedding inference failed: {error}"))?;
        let (shape, data) = outputs["sentence_embedding"]
            .try_extract_tensor::<f32>()
            .map_err(|error| format!("embedding extraction failed: {error}"))?;
        let width = shape
            .iter()
            .nth(1)
            .map(|dim| *dim as usize)
            .ok_or_else(|| "unexpected embedding shape".to_string())?;
        Ok(data.chunks(width).map(|chunk| chunk.to_vec()).collect())
    }
}

impl Embedder for FastEmbedder {
    fn embed(&mut self, texts: &[String]) -> std::result::Result<Vec<Vec<f32>>, String> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        self.run(texts)
    }

    fn dimensions(&self) -> usize {
        768
    }

    /// massCode's exact EmbeddingGemma query prompt.
    fn embed_query(&mut self, text: &str) -> std::result::Result<Vec<f32>, String> {
        let prompted = format!("task: search result | query: {text}");
        Ok(self.embed(&[prompted])?.remove(0))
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
        // Expand entries into massCode-style chunk jobs: one record per
        // 1800-letter window, `key#n` suffixes only when multi-chunk.
        struct ChunkJob<'a> {
            record_key: String,
            entry: &'a CorpusEntry,
            text: String,
        }
        let mut jobs: Vec<ChunkJob> = Vec::new();
        for entry in entries {
            // Chunks carry raw text (excerpts must read clean); upstream's
            // `title: … | text: …` document prompt is applied at embed time.
            let chunks = chunk_text(&entry.text);
            let multi = chunks.len() > 1;
            for (index, chunk) in chunks.into_iter().enumerate() {
                let record_key = if multi {
                    format!("{}#{index}", entry.key)
                } else {
                    entry.key.clone()
                };
                jobs.push(ChunkJob { record_key, entry, text: chunk });
            }
        }
        // borrow rather than drain: records are cloned into `reused` either way,
        // and keeping `self.records` intact means a mid-sync embedding failure
        // leaves the previous index usable instead of emptying it.
        let existing: HashMap<&str, &VectorRecord> =
            self.records.iter().map(|r| (r.key.as_str(), r)).collect();
        let mut reused: HashMap<String, VectorRecord> = HashMap::new();
        let mut fresh: Vec<&ChunkJob> = Vec::new();
        for job in &jobs {
            match existing.get(job.record_key.as_str()) {
                Some(record) if record.hash == job.entry.hash => {
                    reused.insert(job.record_key.clone(), (*record).clone());
                }
                _ => fresh.push(job),
            }
        }
        let total = fresh.len();
        const BATCH: usize = 16;
        for (batch_index, batch) in fresh.chunks(BATCH).enumerate() {
            let texts: Vec<String> = batch
                .iter()
                .map(|job| {
                    let title = if job.entry.title.trim().is_empty() { "none" } else { job.entry.title.trim() };
                    format!("title: {title} | text: {}", job.text)
                })
                .collect();
            let vectors = embedder.embed(&texts)?;
            for (job, vector) in batch.iter().zip(vectors) {
                reused.insert(
                    job.record_key.clone(),
                    VectorRecord {
                        key: job.record_key.clone(),
                        kind: job.entry.kind.to_string(),
                        id: job.entry.id,
                        title: job.entry.title.clone(),
                        text: job.text.clone(),
                        hash: job.entry.hash,
                        vector,
                    },
                );
            }
            progress(((batch_index + 1) * BATCH).min(total), total);
        }
        let mut final_records = Vec::with_capacity(jobs.len());
        for job in &jobs {
            if let Some(record) = reused.remove(&job.record_key) {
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
    pub fn rank(&self, query: &[f32], limit: usize) -> Vec<(String, String, u64, String, f32, String)> {
        self.rank_hybrid(query, "", limit)
    }

    /// massCode's z-score hybrid ranking: cosine similarities normalized
    /// against the index noise distribution, meaning gated at
    /// `sqrt(2 ln n) + margin`, keyword coverage through its power curve and
    /// pinned/weak tiering — replacing the earlier crude linear blend.
    pub fn rank_hybrid(
        &self,
        query: &[f32],
        query_text: &str,
        limit: usize,
    ) -> Vec<(String, String, u64, String, f32, String)> {
        // borrow, never clone: at 2000+ documents the owned-tuple preparation
        // copied every vector and body before scoring (measured in benchmarks)
        let records: Vec<_> = self
            .records
            .iter()
            .map(|record| {
                (
                    record.key.as_str(),
                    record.kind.as_str(),
                    record.id,
                    record.title.as_str(),
                    record.text.as_str(),
                    record.vector.as_slice(),
                )
            })
            .collect();
        let scored = rank_scored(&records, query, query_text, false, limit * 4 + 8, &ScoringOptions::default());
        let texts: HashMap<&str, &str> = records
            .iter()
            .map(|(key, _, _, _, text, _)| (*key, *text))
            .collect();
        // Collapse multi-chunk records: one hit per document, best chunk wins.
        let mut seen = std::collections::HashSet::new();
        scored
            .into_iter()
            .filter(|hit| seen.insert((hit.kind.clone(), hit.id)))
            .take(limit)
            .map(|hit| {
                let excerpt = meaning_excerpt(texts.get(hit.key.as_str()).copied().unwrap_or_default());
                (hit.key, hit.kind, hit.id, hit.title, hit.score, excerpt)
            })
            .collect()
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

/// massCode's semantic scoring options (`SCORING` in `score.ts`), eval-tuned
/// upstream against real vaults; the comments record what each knob means.
#[derive(Clone, Debug)]
pub struct ScoringOptions {
    pub meaning_weight: f32,
    pub word_weight: f32,
    pub name_weight: f32,
    pub power: f32,
    pub z_gate: f32,
    pub noise_margin: f32,
    pub strong_margin: f32,
    pub promote_margin: f32,
    pub coverage_gate: f32,
    pub lookup_meaning: f32,
    pub lookup_words: f32,
    pub small_index: usize,
    pub small_base: f32,
    pub small_scale: f32,
    pub small_margin: f32,
    pub min_sd: f32,
    pub pinned_name: f32,
    pub fold_ratio: f32,
}

impl Default for ScoringOptions {
    fn default() -> Self {
        Self {
            meaning_weight: 1.0,
            word_weight: 1.0,
            name_weight: 2.0,
            power: 1.5,
            z_gate: 2.0,
            noise_margin: 0.25,
            strong_margin: 2.0,
            promote_margin: 0.25,
            coverage_gate: 0.5,
            lookup_meaning: 0.5,
            lookup_words: 2.0,
            small_index: 30,
            small_base: 0.5,
            small_scale: 20.0,
            small_margin: 1.0,
            min_sd: 0.02,
            pinned_name: 0.6,
            fold_ratio: 0.5,
        }
    }
}

/// One scored record, mirroring upstream's `ScoredResult`: tier ordering
/// (pinned first, weak always collapsed last), then score.
#[derive(Clone, Debug)]
pub struct ScoredHit {
    pub key: String,
    pub kind: String,
    pub id: u64,
    pub title: String,
    pub score: f32,
    pub z: f32,
    pub coverage: f32,
    pub name_score: f32,
    pub pinned: bool,
    pub weak: bool,
}

fn terms_of(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .map(|term| term.to_lowercase())
        .filter(|term| !term.is_empty())
        .collect()
}

/// coverage: fraction of query terms present in title or text; text_coverage
/// is full only when every term appears in the text. name_score follows
/// massCode: 1.0 for a word-start match in the title, 0.4 for a substring
/// match, 0 otherwise (best across terms).
pub fn keyword_evidence(query: &str, title: &str, text: &str) -> (f32, f32, f32) {
    let terms = terms_of(query);
    if terms.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let title_lower = title.to_lowercase();
    let text_lower = text.to_lowercase();
    let mut found = 0usize;
    let mut text_found = 0usize;
    let mut name_score = 0.0f32;
    for term in &terms {
        let in_title = title_lower.contains(term.as_str());
        let in_text = text_lower.contains(term.as_str());
        if in_title || in_text {
            found += 1;
        }
        if in_text {
            text_found += 1;
        }
        if in_title {
            let word_start = title_lower
                .split(|ch: char| !ch.is_alphanumeric())
                .any(|word| word.starts_with(term.as_str()));
            name_score = name_score.max(if word_start { 1.0 } else { 0.4 });
        }
    }
    (
        found as f32 / terms.len() as f32,
        text_found as f32 / terms.len() as f32,
        name_score,
    )
}

/// massCode's noise gate: `max(zGate, sqrt(2 ln n) + noiseMargin)` on a full
/// index; below `smallIndex` records the z distribution is meaningless and the
/// stretched-cosine fallback applies instead.
pub fn meaning_gate(scale_size: usize, options: &ScoringOptions) -> f32 {
    if scale_size < options.small_index {
        return options.z_gate;
    }
    options
        .z_gate
        .max((2.0 * (scale_size as f32).ln()).sqrt() + options.noise_margin)
}

/// z-score hybrid ranking faithful to massCode's `combine`: cosine
/// similarities are normalized against the index's own noise distribution
/// (mean/sd with a min-sd floor), meaning only counts above the noise gate,
/// keyword coverage enters through its power curve, word-start name matches
/// pin records, and weak meaning-only hits collapse to the tail unless the
/// best one clearly separates from the runner-up.
pub fn rank_scored(
    records: &[(&str, &str, u64, &str, &str, &[f32])],
    query_vector: &[f32],
    query_text: &str,
    lookup: bool,
    limit: usize,
    options: &ScoringOptions,
) -> Vec<ScoredHit> {
    if records.is_empty() {
        return Vec::new();
    }
    let query = normalize_vec(query_vector);
    let similarities: Vec<f32> = records
        .iter()
        .map(|(_, _, _, _, _, vector)| cosine(&query, vector))
        .collect();
    let small = records.len() < options.small_index;
    let mean = similarities.iter().sum::<f32>() / similarities.len() as f32;
    let variance = similarities
        .iter()
        .map(|similarity| (similarity - mean).powi(2))
        .sum::<f32>()
        / similarities.len() as f32;
    let sd = variance.sqrt().max(options.min_sd);
    let z_of = |index: usize| -> f32 {
        if small {
            ((similarities[index] - options.small_base) * options.small_scale).max(0.0)
        } else {
            (similarities[index] - mean) / sd
        }
    };
    let zs: Vec<f32> = (0..records.len()).map(z_of).collect();
    let gate = if small {
        options
            .z_gate
            .max(zs.iter().cloned().fold(0.0f32, f32::max) - options.small_margin)
    } else {
        meaning_gate(records.len(), options)
    };
    let meaning_weight = options.meaning_weight * if lookup { options.lookup_meaning } else { 1.0 };
    let word_weight = options.word_weight * if lookup { options.lookup_words } else { 1.0 };
    let mut hits = Vec::new();
    for (index, (key, kind, id, title, text, _)) in records.iter().enumerate() {
        let z = zs[index];
        let (coverage, text_coverage, name_score) = keyword_evidence(query_text, title, text);
        let meaning_hit = z >= gate;
        let words_hit = coverage >= options.coverage_gate;
        if !meaning_hit && !words_hit && name_score <= 0.0 {
            if z >= options.z_gate {
                hits.push(ScoredHit {
                    key: (*key).to_string(),
                    kind: (*kind).to_string(),
                    id: *id,
                    title: (*title).to_string(),
                    score: meaning_weight * z,
                    z,
                    coverage,
                    name_score,
                    pinned: false,
                    weak: true,
                });
            }
            continue;
        }
        hits.push(ScoredHit {
            key: (*key).to_string(),
            kind: (*kind).to_string(),
            id: *id,
            title: (*title).to_string(),
            score: if meaning_hit { meaning_weight * z } else { 0.0 }
                + word_weight * coverage.powf(options.power)
                + options.name_weight * name_score,
            z,
            coverage,
            name_score,
            pinned: text_coverage >= 1.0
                || name_score >= options.pinned_name
                || z >= gate + options.strong_margin,
            weak: false,
        });
    }
    let tier = |hit: &ScoredHit| if hit.pinned { 2 } else if hit.weak { 0 } else { 1 };
    hits.sort_by(|a, b| {
        tier(b)
            .cmp(&tier(a))
            .then_with(|| b.score.total_cmp(&a.score))
            .then_with(|| a.key.cmp(&b.key))
    });
    hits.truncate(limit);
    // a weak winner that clearly separates from the runner-up is promoted
    if !small && hits.first().is_some_and(|hit| hit.weak) && hits.len() > 1 {
        let top_z = hits[0].z;
        let second = zs
            .iter()
            .cloned()
            .filter(|z| *z < top_z)
            .fold(f32::NEG_INFINITY, f32::max);
        if second.is_finite() && top_z + (top_z - second) >= gate + options.promote_margin {
            hits[0].weak = false;
        }
    }
    hits
}

fn normalize_vec(vector: &[f32]) -> Vec<f32> {
    let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm <= f32::EPSILON {
        return vector.to_vec();
    }
    vector.iter().map(|x| x / norm).collect()
}
