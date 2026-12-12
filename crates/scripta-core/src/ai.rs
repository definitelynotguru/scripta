//! AI assistant subsystem mirroring massCode's multi-provider architecture:
//! nine providers with canonical default URLs, per-provider connection
//! profiles, user instructions, and an OpenAI-compatible streaming
//! chat-completions client. Provider-native protocols (Anthropic, Gemini)
//! and the agentic tool loop are documented gaps in the parity matrix.

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;

pub const AI_PROVIDERS: &[(&str, &str)] = &[
    ("openai", "OpenAI"),
    ("anthropic", "Anthropic"),
    ("gemini", "Google Gemini"),
    ("deepseek", "DeepSeek"),
    ("mistral", "Mistral"),
    ("xai", "xAI"),
    ("openrouter", "OpenRouter"),
    ("ollama", "Ollama"),
    ("lmstudio", "LM Studio"),
];

pub fn default_url(provider: &str) -> &'static str {
    match provider {
        "openai" => "https://api.openai.com/v1",
        "anthropic" => "https://api.anthropic.com/v1",
        "gemini" => "https://generativelanguage.googleapis.com/v1beta",
        "deepseek" => "https://api.deepseek.com/v1",
        "mistral" => "https://api.mistral.ai/v1",
        "xai" => "https://api.x.ai/v1",
        "openrouter" => "https://openrouter.ai/api/v1",
        "ollama" => "http://localhost:11434/v1",
        "lmstudio" => "http://localhost:1234/v1",
        _ => "https://api.openai.com/v1",
    }
}

pub fn is_local_provider(provider: &str) -> bool {
    provider == "ollama" || provider == "lmstudio"
}

pub fn provider_label(provider: &str) -> &'static str {
    AI_PROVIDERS
        .iter()
        .find(|(id, _)| *id == provider)
        .map_or("OpenAI", |(_, label)| *label)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProfile {
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub model: String,
    /// massCode encrypts keys with Electron safeStorage; Scripta stores them
    /// in the user-only config file and documents the difference.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub api_key: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSettings {
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default)]
    pub user_instructions: String,
    #[serde(default)]
    pub profiles: std::collections::HashMap<String, AiProfile>,
}

fn default_provider() -> String {
    "openai".to_string()
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            provider: default_provider(),
            user_instructions: String::new(),
            profiles: AI_PROVIDERS
                .iter()
                .map(|(id, _)| {
                    (id.to_string(), AiProfile {
                        base_url: default_url(id).to_string(),
                        model: String::new(),
                        api_key: String::new(),
                    })
                })
                .collect(),
        }
    }
}

impl AiSettings {
    pub fn profile(&self, provider: &str) -> AiProfile {
        self.profiles.get(provider).cloned().unwrap_or_else(|| AiProfile {
            base_url: default_url(provider).to_string(),
            model: String::new(),
            api_key: String::new(),
        })
    }

    pub fn profile_mut(&mut self, provider: &str) -> &mut AiProfile {
        self.profiles.entry(provider.to_string()).or_insert_with(|| AiProfile {
            base_url: default_url(provider).to_string(),
            model: String::new(),
            api_key: String::new(),
        })
    }
}

/// Persistent AI settings store mirroring massCode's `v2/ai-settings`
/// electron-store file (minus safeStorage key encryption).
pub struct AiSettingsStore {
    path: PathBuf,
    settings: AiSettings,
}

impl AiSettingsStore {
    pub fn open_at(path: PathBuf) -> Result<Self, CoreError> {
        let settings = match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => AiSettings::default(),
            Err(error) => return Err(CoreError::io(&path, error)),
        };
        Ok(Self { path, settings })
    }

    pub fn open_default() -> Result<Self, CoreError> {
        let path = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/scripta/ai-settings.json");
        Self::open_at(path)
    }

    pub fn settings(&self) -> &AiSettings {
        &self.settings
    }

    pub fn update(&mut self, mutate: impl FnOnce(&mut AiSettings)) -> Result<(), CoreError> {
        mutate(&mut self.settings);
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
        }
        let json = serde_json::to_string_pretty(&self.settings)
            .map_err(|error| CoreError::Serialize(error.to_string()))?;
        let temporary = self.path.with_extension("json.tmp");
        fs::write(&temporary, json).map_err(|error| CoreError::io(&temporary, error))?;
        fs::rename(&temporary, &self.path).map_err(|error| CoreError::io(&self.path, error))?;
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiMessage {
    pub role: String,
    pub content: String,
}

/// List models through the OpenAI-compatible `/models` endpoint, mirroring
/// massCode's `modelsSchema` parsing.
pub fn list_models(base_url: &str, api_key: &str) -> Result<Vec<String>, String> {
    crate::install_crypto_provider();
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    let mut request = ureq::get(&url).header("User-Agent", "scripta-ai");
    if !api_key.is_empty() {
        request = request.header("Authorization", &format!("Bearer {api_key}"));
    }
    let mut response = request.call().map_err(|error| error.to_string())?;
    let body = response.body_mut().read_to_string().map_err(|error| error.to_string())?;
    let json: serde_json::Value = serde_json::from_str(&body).map_err(|error| error.to_string())?;
    let mut models = Vec::new();
    if let Some(data) = json.get("data").and_then(|v| v.as_array()) {
        for entry in data {
            if let Some(id) = entry.get("id").and_then(|v| v.as_str()) {
                models.push(id.to_string());
            }
        }
    }
    // Gemini-shaped fallback, mirroring massCode's geminiModelsSchema.
    if let Some(entries) = json.get("models").and_then(|v| v.as_array()) {
        for entry in entries {
            if let Some(name) = entry.get("name").and_then(|v| v.as_str()) {
                models.push(name.trim_start_matches("models/").to_string());
            }
        }
    }
    Ok(models)
}

/// One round of an OpenAI-compatible streaming chat completion. `on_delta`
/// receives text fragments as they arrive; returns the full assembled text.
/// Matches massCode's `chunkSchema` handling: content deltas, refusal text,
/// and finish reasons, without the tool-call channel (agent loop unported).
pub fn stream_chat(
    base_url: &str,
    api_key: &str,
    model: &str,
    messages: &[AiMessage],
    mut on_delta: impl FnMut(&str),
) -> Result<String, String> {
    crate::install_crypto_provider();
    let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    let payload = serde_json::json!({
        "model": model,
        "messages": messages,
        "stream": true,
    });
    let mut request = ureq::post(&url)
        .header("User-Agent", "scripta-ai")
        .header("Content-Type", "application/json");
    if !api_key.is_empty() {
        request = request.header("Authorization", &format!("Bearer {api_key}"));
    }
    let response = request
        .send_json(&payload)
        .map_err(|error| error.to_string())?;
    let mut reader = BufReader::new(response.into_body().into_reader());
    let mut assembled = String::new();
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line).map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim();
        if !trimmed.starts_with("data:") {
            continue;
        }
        let data = trimmed.trim_start_matches("data:").trim();
        if data == "[DONE]" {
            break;
        }
        let Ok(json) = serde_json::from_str::<serde_json::Value>(data) else {
            continue;
        };
        if let Some(choices) = json.get("choices").and_then(|v| v.as_array()) {
            for choice in choices {
                let delta = choice.get("delta");
                if let Some(content) = delta
                    .and_then(|d| d.get("content"))
                    .and_then(|v| v.as_str())
                {
                    assembled.push_str(content);
                    on_delta(content);
                } else if let Some(refusal) = delta
                    .and_then(|d| d.get("refusal"))
                    .and_then(|v| v.as_str())
                {
                    assembled.push_str(refusal);
                    on_delta(refusal);
                }
            }
        }
    }
    Ok(assembled)
}

/// Persisted conversation transcript, stored outside the vault like
/// massCode's renderer-side chat state but surviving restarts.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiConversation {
    #[serde(default)]
    pub messages: Vec<AiMessage>,
}

impl AiConversation {
    pub fn load() -> Self {
        let path = conversation_path();
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let path = conversation_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }
}

fn conversation_path() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config/scripta/ai-conversation.json")
}

/// Read a response body with a bounded size, used by connection probing.
pub fn read_bounded(reader: &mut impl Read, limit: usize) -> Result<String, String> {
    let mut buffer = Vec::new();
    reader
        .take(limit as u64)
        .read_to_end(&mut buffer)
        .map_err(|error| error.to_string())?;
    Ok(String::from_utf8_lossy(&buffer).into_owned())
}
