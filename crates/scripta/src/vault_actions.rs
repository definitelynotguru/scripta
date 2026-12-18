//! Feature actions extracted from the monolithic impl State block in main.rs.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::markdown_render::*;
use crate::sidebar::*;
use crate::notes_ui::*;
use crate::note_links::*;
use crate::notes_detail_ui::*;
use crate::note_editor_ui::*;
use crate::http_ui::*;
use crate::drawings_ui::*;
use crate::settings_ui::*;
use crate::devtools_ui::*;
use crate::overlays_ui::*;
use crate::snippet_list_ui::*;
use crate::editor_render::*;
use crate::editor_chrome::*;
use crate::syntax_highlight::*;
use crate::menu_actions::*;
use crate::poll_loop::*;
use crate::tool_logic::*;
use crate::ai_panel_ui::*;

impl State {


    pub(crate) fn refresh_after_vault_mutation(&mut self) {
        self.refresh_snapshots();
        self.refresh_visible();
        self.semantic_reindex();
    }

    pub(crate) fn scan_vault_doctor(&mut self) {
        let report = scripta_core::scan_vault_doctor(&self.root);
        self.status = if report.items.is_empty() && report.warnings.is_empty() {
            "Vault Doctor found no issues".into()
        } else {
            format!(
                "Vault Doctor found {} items and {} warnings",
                report.items.len(),
                report.warnings.len()
            )
        };
        self.vault_doctor_report = Some(report);
    }

    pub(crate) fn apply_vault_doctor(&mut self) {
        let report = scripta_core::apply_vault_doctor(&self.root);
        let _ = self.svc_vault(|v| v.reload().map(|_| ()));
        let _ = self.svc_notes(|v| v.reload());
        let _ = self.svc_http(|v| v.reload());
        if let Ok(math) = scripta_core::MathNotebook::open(&self.root) {
            self.math = math;
            self.load_math_editor();
        }
        self.refresh_visible();
        self.refresh_note_visible();
        self.status = if report.items.is_empty() && report.warnings.is_empty() {
            "Vault Doctor repairs applied; vault is clean".into()
        } else {
            format!(
                "Vault Doctor applied safe repairs; {} items remain",
                report.items.len()
            )
        };
        self.vault_doctor_report = Some(report);
    }

    pub(crate) fn apply_vault_doctor_duplicate_decision(&mut self, group_id: String, keep_path: String) {
        let report =
            scripta_core::apply_vault_doctor_duplicate_decision(&self.root, &group_id, &keep_path);
        let _ = self.svc_vault(|v| v.reload().map(|_| ()));
        let _ = self.svc_notes(|v| v.reload());
        let _ = self.svc_http(|v| v.reload());
        self.refresh_visible();
        self.refresh_note_visible();
        self.status = format!("Kept {keep_path}; duplicate ids were reassigned");
        self.vault_doctor_report = Some(report);
    }

    /// Upstream moveVaultStorage: pick a target directory, confirm overwrite
    /// when it is not empty, then move the vault entry-wise and re-root every
    /// store. Upstream's confirmLeave/HTTP-run guard has no equivalent here —
    /// scripta's runner inputs are pre-cloned, so a move mid-run cannot corrupt
    /// in-flight executions.
    pub(crate) fn start_vault_move(&mut self, tx: &mut Tx) {
        tx.open_folder(
            FileDialogOptions {
                title: "Choose the new vault location".into(),
                ..FileDialogOptions::default()
            },
            move |s: &mut State, result, _: &mut Tx| {
                let target = match result {
                    Ok(Some(path)) => Some(path),
                    Ok(None) => None,
                    Err(error) => {
                        s.status = format!("Directory dialog failed: {error}");
                        return;
                    }
                };
                let Some(target) = target else {
                    return;
                };
                if !scripta_core::move_vault::directory_is_empty(&target) {
                    s.confirm_action = Some(ConfirmAction::MoveVault { target });
                } else {
                    s.perform_vault_move(target);
                }
            },
        );
    }

    pub(crate) fn perform_vault_move(&mut self, target: PathBuf) {
        // Exclusive relocation guard: every in-flight REST/MCP/service write
        // finishes before the first byte copies, and every new operation
        // waits until the consumer switch below completes — otherwise a
        // write landing in the source tree mid-move is silently deleted
        // with it, and one landing after removal resurrects the old root.
        let relocation = scripta_core::vault_service::begin_relocation();
        match scripta_core::move_vault::move_vault_contents(&self.root.clone(), &target) {
            Ok(()) => {
                // retire before evicting: consumers that captured the service
                // Arc before eviction still hold it, and must fail loudly
                // rather than write into the abandoned tree
                if let Ok(service) =
                    scripta_core::vault_service::shared_vault_service(&self.root.clone())
                {
                    service.retire();
                }
                // release the abandoned root's scanned vaults before the path
                // flips, so the registry neither pins their memory nor serves
                // data whose files were just moved away
                scripta_core::vault_service::evict_vault_service(&self.root.clone());
                self.root = target.clone();
                if let Ok(mut shared) = self.api_root.write() {
                    *shared = target.clone();
                }
                self.update_preferences(move |preferences| {
                    preferences.vault_path = target.display().to_string();
                });
                self.reopen_vault_stores();
                // upstream messages:success.vaultMoved verbatim
                self.status = "Vault successfully moved.".into();
                let message = self.status.clone();
                self.toast(ToastKind::Success, message);
            }
            Err(error) => {
                self.status = error.clone();
                self.toast(ToastKind::Error, error);
            }
        }
    }

    /// Reopen every vault-backed store after the root changed (vault move),
    /// mirroring upstream's resetAndReloadVaultData.
    pub(crate) fn reopen_vault_stores(&mut self) {
        let root = self.root.clone();
        // Snippet-space state is canonical in the shared vault service: drop
        // any cached instance for this root so the post-move scan is fresh,
        // then republish snapshots from the rebuilt service.
        scripta_core::vault_service::evict_vault_service(&root);
        self.refresh_snapshots();
        if let Ok(math) = scripta_core::MathNotebook::open(&root) {
            self.math = math;
        }
        if let Ok(drawings) = scripta_core::DrawingsVault::open(&root) {
            self.drawings = drawings;
        }
        self.watch_fingerprint = 0;
        self.vault_doctor_report = None;
        self.refresh_visible();
        self.refresh_note_visible();
    }

    pub(crate) fn open_vault_location(&mut self) {
        let result = if cfg!(target_os = "macos") {
            Command::new("open").arg(&self.root).status()
        } else if cfg!(target_os = "windows") {
            Command::new("explorer").arg(&self.root).status()
        } else {
            Command::new("xdg-open").arg(&self.root).status()
        };
        match result {
            Ok(status) if status.success() => self.status = "Vault location opened".into(),
            Ok(status) => self.status = format!("File manager exited with {status}"),
            Err(error) => self.status = format!("Open vault failed: {error}"),
        }
    }
}
