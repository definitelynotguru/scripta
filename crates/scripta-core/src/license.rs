//! massCode's supporter licensing: offline Ed25519-signed license keys
//! (`payloadBase64url.signatureBase64url`) verified against the maintainer's
//! public key, persisted app-side, with upstream's startup insurance that
//! resets manually-tampered stored keys. Uses the same public key as
//! massCode, so licenses issued for massCode validate identically.

use std::fs;
use std::path::PathBuf;

use base64::Engine;
use base64::engine::general_purpose::{URL_SAFE_NO_PAD, STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::error::CoreError;

/// massCode `src/main/license/index.ts` LICENSE_PUBLIC_KEY (SPKI DER, base64).
const LICENSE_PUBLIC_KEY_SPKI: &str = "MCowBQYDK2VwAyEA50TFZklSS8Q64UeasAngOrgKnQe2COfVkqiuS9YPIdo=";

fn verifying_key() -> Option<VerifyingKey> {
    let der = STANDARD.decode(LICENSE_PUBLIC_KEY_SPKI).ok()?;
    // Ed25519 SPKI DER is a fixed 12-byte prefix followed by the raw key.
    if der.len() != 44 {
        return None;
    }
    let raw: [u8; 32] = der[12..].try_into().ok()?;
    VerifyingKey::from_bytes(&raw).ok()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LicensePayload {
    pub email: String,
    pub name: Option<String>,
    pub issued_at: Option<String>,
}

/// Verify a license key exactly like massCode: the signature signs the
/// base64url payload string itself, not the decoded bytes.
pub fn verify_license_key(key: &str) -> Option<LicensePayload> {
    let trimmed = key.trim();
    let (payload_part, signature_part) = trimmed.split_once('.')?;
    if payload_part.is_empty() || signature_part.is_empty() {
        return None;
    }
    let verifying = verifying_key()?;
    let signature_bytes = URL_SAFE_NO_PAD.decode(signature_part).ok()?;
    let signature_array: [u8; 64] = signature_bytes.try_into().ok()?;
    let signature = Signature::from_bytes(&signature_array);
    use ed25519_dalek::Verifier;
    verifying
        .verify(payload_part.as_bytes(), &signature)
        .ok()?;
    let payload_json = URL_SAFE_NO_PAD.decode(payload_part).ok()?;
    let payload: serde_json::Value = serde_json::from_slice(&payload_json).ok()?;
    let email = payload.get("email").and_then(|v| v.as_str())?.to_string();
    let name = payload.get("name").and_then(|v| v.as_str()).map(str::to_string);
    let issued_at = payload.get("issuedAt").and_then(|v| v.as_str()).map(str::to_string);
    Some(LicensePayload { email, name, issued_at })
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredLicense {
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
}

pub struct LicenseStore {
    path: PathBuf,
    license: StoredLicense,
}

impl LicenseStore {
    /// Open the license store, applying massCode's insurance: a stored key
    /// that no longer verifies (manual file tampering) is reset.
    pub fn open_at(path: PathBuf) -> Result<Self, CoreError> {
        let mut license = match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => StoredLicense::default(),
            Err(error) => return Err(CoreError::io(&path, error)),
        };
        if let Some(key) = license.key.clone()
            && verify_license_key(&key).is_none()
        {
            license = StoredLicense::default();
        }
        Ok(Self { path, license })
    }

    pub fn open_default() -> Result<Self, CoreError> {
        let path = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/scripta/license.json");
        Self::open_at(path)
    }

    pub fn license(&self) -> &StoredLicense {
        &self.license
    }

    pub fn is_active(&self) -> bool {
        self.license.key.is_some()
    }

    fn save(&self) -> Result<(), CoreError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
        }
        let json = serde_json::to_string_pretty(&self.license)
            .map_err(|error| CoreError::Serialize(error.to_string()))?;
        let temporary = self.path.with_extension("json.tmp");
        fs::write(&temporary, json).map_err(|error| CoreError::io(&temporary, error))?;
        fs::rename(&temporary, &self.path).map_err(|error| CoreError::io(&self.path, error))?;
        Ok(())
    }

    /// massCode `activateLicense`: verify, then persist the key with its
    /// payload identity; invalid keys activate nothing.
    pub fn activate(&mut self, key: &str) -> bool {
        let Some(payload) = verify_license_key(key) else {
            return false;
        };
        self.license = StoredLicense {
            key: Some(key.trim().to_string()),
            name: payload.name,
            email: Some(payload.email),
        };
        let _ = self.save();
        true
    }

    pub fn deactivate(&mut self) {
        self.license = StoredLicense::default();
        let _ = self.save();
    }
}
