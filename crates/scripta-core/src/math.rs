//! massCode-compatible math notebook persistence and a lightweight expression evaluator.
//!
//! Sheets live in `math/.state.yaml`. The evaluator intentionally lives in core so UI rendering
//! is only layout of already-computed line results.

use std::fs;
use std::path::PathBuf;

use evalexpr::{
    Context, ContextWithMutableVariables, HashMapContext, Value, eval_with_context_mut,
};
use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MathSheet {
    pub id: String,
    pub name: String,
    pub content: String,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MathNotebookState {
    pub sheets: Vec<MathSheet>,
    pub active_sheet_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MathNotebook {
    root: PathBuf,
    state: MathNotebookState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MathLineResult {
    pub line: usize,
    pub output: String,
    pub error: bool,
}

impl MathNotebook {
    /// Open or create `math/.state.yaml` inside a Markdown Vault.
    ///
    /// # Errors
    /// Returns filesystem or YAML errors.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into().join("math");
        fs::create_dir_all(&root).map_err(|error| CoreError::io(&root, error))?;
        let state_file = root.join(".state.yaml");
        let state = if state_file.exists() {
            let source = fs::read_to_string(&state_file)
                .map_err(|error| CoreError::io(&state_file, error))?;
            serde_yaml::from_str(&source).map_err(|error| {
                CoreError::Serialize(format!("{}: {error}", state_file.display()))
            })?
        } else {
            MathNotebookState::default()
        };
        let notebook = Self { root, state };
        notebook.persist()?;
        Ok(notebook)
    }

    #[must_use]
    pub fn sheets(&self) -> &[MathSheet] {
        &self.state.sheets
    }

    #[must_use]
    pub fn active_sheet_id(&self) -> Option<&str> {
        self.state.active_sheet_id.as_deref()
    }

    #[must_use]
    pub fn sheet(&self, id: &str) -> Option<&MathSheet> {
        self.state.sheets.iter().find(|sheet| sheet.id == id)
    }

    /// Create a uniquely numbered sheet and select it.
    ///
    /// # Errors
    /// Returns persistence errors.
    pub fn create_sheet(&mut self) -> Result<String> {
        let mut max = 0_u32;
        for sheet in &self.state.sheets {
            if let Some(number) = sheet
                .name
                .strip_prefix("Untitled")
                .and_then(|suffix| suffix.trim().parse::<u32>().ok())
            {
                max = max.max(number);
            }
        }
        let now = now_ms();
        let id = uuid::Uuid::new_v4().to_string();
        self.state.sheets.push(MathSheet {
            id: id.clone(),
            name: format!("Untitled {}", max + 1),
            content: String::new(),
            created_at: now,
            updated_at: now,
        });
        self.state.active_sheet_id = Some(id.clone());
        self.persist()?;
        Ok(id)
    }

    /// Select an existing sheet.
    ///
    /// # Errors
    /// Returns `sheet not found` or persistence errors.
    pub fn select_sheet(&mut self, id: Option<String>) -> Result<()> {
        if let Some(id) = &id
            && self.sheet(id).is_none()
        {
            return Err(CoreError::InvalidInput("math sheet not found"));
        }
        self.state.active_sheet_id = id;
        self.persist()
    }

    /// Replace sheet content.
    ///
    /// # Errors
    /// Returns `sheet not found` or persistence errors.
    pub fn update_sheet(&mut self, id: &str, content: String) -> Result<()> {
        let index = self
            .state
            .sheets
            .iter()
            .position(|sheet| sheet.id == id)
            .ok_or(CoreError::InvalidInput("math sheet not found"))?;
        self.state.sheets[index].content = content;
        self.state.sheets[index].updated_at = now_ms();
        self.persist()
    }

    /// Rename a sheet.
    ///
    /// # Errors
    /// Returns `sheet not found`, an invalid empty name, or persistence errors.
    pub fn rename_sheet(&mut self, id: &str, name: String) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CoreError::InvalidInput("math sheet name is empty"));
        }
        let index = self
            .state
            .sheets
            .iter()
            .position(|sheet| sheet.id == id)
            .ok_or(CoreError::InvalidInput("math sheet not found"))?;
        self.state.sheets[index].name = name.into();
        self.state.sheets[index].updated_at = now_ms();
        self.persist()
    }

    /// Delete a sheet and select the nearest remaining sheet.
    ///
    /// # Errors
    /// Returns persistence errors.
    pub fn delete_sheet(&mut self, id: &str) -> Result<()> {
        let index = self
            .state
            .sheets
            .iter()
            .position(|sheet| sheet.id == id)
            .ok_or(CoreError::InvalidInput("math sheet not found"))?;
        self.state.sheets.remove(index);
        if self.state.active_sheet_id.as_deref() == Some(id) {
            self.state.active_sheet_id = self
                .state
                .sheets
                .get(index.min(self.state.sheets.len().saturating_sub(1)))
                .map(|sheet| sheet.id.clone());
        }
        self.persist()
    }

    fn persist(&self) -> Result<()> {
        let path = self.root.join(".state.yaml");
        let text = serde_yaml::to_string(&self.state)
            .map_err(|error| CoreError::Serialize(format!("math state: {error}")))?;
        let temporary = self.root.join(".state.tmp");
        fs::write(&temporary, text).map_err(|error| CoreError::io(&temporary, error))?;
        fs::rename(&temporary, &path).map_err(|error| CoreError::io(&path, error))
    }
}

/// Evaluate each non-empty, non-comment line with assignments preserved downward.
///
/// This is a compact Rust evaluator for parity bootstrapping, not yet massCode's full math.js
/// unit/date/currency pipeline.
#[must_use]
pub fn evaluate_math_lines(source: &str) -> Vec<MathLineResult> {
    let mut context = HashMapContext::new();
    let _ = context.set_value("pi".into(), std::f64::consts::PI.into());
    let _ = context.set_value("e".into(), std::f64::consts::E.into());
    let mut results = Vec::new();
    for (index, line) in source.lines().enumerate() {
        let expression = line.trim();
        if expression.is_empty() || expression.starts_with('#') || expression.starts_with("//") {
            continue;
        }
        let mut normalized = expression.replace('^', "**");
        for function in [
            "ln", "log", "log2", "log10", "exp", "exp2", "pow", "cos", "acos", "cosh", "acosh",
            "sin", "asin", "sinh", "asinh", "tan", "atan", "atan2", "tanh", "atanh", "sqrt",
            "cbrt", "hypot", "abs",
        ] {
            if !normalized.contains(&format!("math::{function}")) {
                normalized =
                    normalized.replace(&format!("{function}("), &format!("math::{function}("));
            }
        }
        match eval_with_context_mut(&normalized, &mut context) {
            Ok(value) => {
                let assigned = if value == Value::Empty {
                    normalized.split_once('=').and_then(|(target, _)| {
                        let target = target.trim();
                        (!target.is_empty()
                            && target
                                .chars()
                                .all(|ch| ch == '_' || ch.is_ascii_alphanumeric()))
                        .then(|| context.get_value(target).cloned())
                        .flatten()
                    })
                } else {
                    None
                };
                let value = assigned.as_ref().unwrap_or(&value);
                let output = format_math_value(value);
                if output != "()" {
                    results.push(MathLineResult {
                        line: index + 1,
                        output,
                        error: false,
                    });
                }
            }
            Err(error) => results.push(MathLineResult {
                line: index + 1,
                output: error.to_string(),
                error: true,
            }),
        }
    }
    results
}

fn format_math_value(value: &Value) -> String {
    match value {
        Value::Float(value) => {
            if value.fract() == 0.0 && value.abs() < 1e15 {
                format!("{value:.0}")
            } else {
                let text = format!("{value:.10}");
                text.trim_end_matches('0').trim_end_matches('.').to_string()
            }
        }
        Value::Int(value) => value.to_string(),
        Value::Boolean(value) => value.to_string(),
        Value::String(value) => value.clone(),
        Value::Tuple(values) => format!(
            "({})",
            values
                .iter()
                .map(format_math_value)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Empty => "()".into(),
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
