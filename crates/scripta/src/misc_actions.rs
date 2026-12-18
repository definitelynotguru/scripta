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


    /// massCode's sonner surface: success toasts live 3s, errors 8s, the rest
    /// 5s; duplicates replace themselves and at most three are visible.
    pub(crate) fn toast(&mut self, kind: ToastKind, message: impl Into<String>) {
        let message = message.into();
        if kind == ToastKind::Success && message == "Copied to clipboard" {
            let space = self.donation_space_key().to_string();
            if let Some(trigger) = self.donations.increment_copy(&space) {
                self.donations.save();
                // upstream counts first, toasts second: the copy toast itself
                // still fires, then the donation toast joins it.
                let trigger = trigger.clone();
                self.push_copy_toast(kind, message);
                self.donation_trigger_fired(trigger);
                return;
            }
            self.donations.save();
        }
        self.push_copy_toast(kind, message);
    }

    pub(crate) fn push_copy_toast(&mut self, kind: ToastKind, message: String) {
        let duration = match kind {
            ToastKind::Success => 3000,
            ToastKind::Error => 8000,
            _ => 5000,
        };
        self.toasts.retain(|toast| toast.message != message);
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(Toast {
            id,
            kind,
            message,
            expires_at_ms: app_now_ms() + duration,
            body: None,
            action_label: None,
            action_url: None,
        });
        while self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }
    /// upstream's donation triggers: milestone toasts are sticky, carry the
    /// full greeting once per day (short otherwise), and are suppressed while
    /// another donation toast is visible.
    pub(crate) fn donation_trigger_fired(&mut self, trigger: scripta_core::donations::DonationTrigger) {
        use scripta_core::donations::{DONATE_BODY_FULL, DONATE_BODY_SHORT, trigger_title};
        if self.toasts.iter().any(|toast| toast.action_url.is_some()) {
            self.donations.save();
            return;
        }
        let variant = self.donations.greeting_variant();
        let title = trigger_title(&trigger);
        let body = if variant == "full" {
            DONATE_BODY_FULL
        } else {
            DONATE_BODY_SHORT
        };
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(Toast {
            id,
            kind: ToastKind::Info,
            message: title,
            expires_at_ms: u64::MAX,
            body: Some(body.into()),
            action_label: Some("Support".into()),
            action_url: Some("https://masscode.io/donate".into()),
        });
        self.donations.save();
    }

    pub(crate) fn donation_space_key(&self) -> &'static str {
        match self.active_space {
            Space::Code => "code",
            Space::Notes => "notes",
            Space::Http => "http",
            Space::Math => "math",
            Space::Drawings => "drawings",
            _ => "tools",
        }
    }

    pub(crate) fn donation_created(&mut self, space: &str) {
        if let Some(trigger) = self.donations.increment_created(space) {
            self.donation_trigger_fired(trigger);
        } else {
            self.donations.save();
        }
    }

    pub(crate) fn donation_sent(&mut self) {
        if let Some(trigger) = self.donations.increment_sent() {
            self.donation_trigger_fired(trigger);
        } else {
            self.donations.save();
        }
    }
}
