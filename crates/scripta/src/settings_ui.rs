//! Settings space UI: vault doctor panel, input/toggle rows, community themes browser, theme previews, settings menu, the settings space layout. Extracted from main.rs.

use std::sync::atomic::Ordering;

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::markdown_render::*;
use crate::sidebar::*;

fn vault_doctor_settings_panel(s: &State) -> El {
    let Some(report) = &s.vault_doctor_report else {
        return col().key("vault-doctor-report-empty").h(0.0).into();
    };

    let mut item_rows = col().key("vault-doctor-item-rows").w_full().gap(1.0);
    if report.items.is_empty() && report.warnings.is_empty() {
        item_rows = item_rows.child(
            row().key("vault-doctor-clean").h(34.0).center().child(
                text("No vault integrity issues found")
                    .font(type_::BODY)
                    .color(MC.success),
            ),
        );
    }
    for (group_index, group) in report
        .conflict_groups
        .iter()
        .filter(|group| group.reason == "duplicate-id")
        .take(3)
        .enumerate()
    {
        item_rows = item_rows.child(
            row()
                .key(format!("vault-doctor-duplicate-heading-{group_index}"))
                .w_full()
                .h(24.0)
                .center_y()
                .child(
                    text("Duplicate id: choose which file keeps it")
                        .font(type_::LABEL)
                        .color(rgb(224, 166, 70)),
                ),
        );
        for (item_index, item) in group.items.iter().take(4).enumerate() {
            let group_id = group.id.clone();
            let keep_path = item.path.clone();
            item_rows = item_rows.child(
                row()
                    .key(format!(
                        "vault-doctor-duplicate-choice-{group_index}-{item_index}"
                    ))
                    .w_full()
                    .h(29.0)
                    .px(7.0)
                    .center_y()
                    .gap(6.0)
                    .fill(MC.hover.alpha(0.28))
                    .child(
                        text(item.path.clone())
                            .font(type_::LABEL.mono())
                            .color(MC.text)
                            .grow(1.0)
                            .truncate(),
                    )
                    .child(
                        row()
                            .key(format!("vault-doctor-keep-{group_index}-{item_index}"))
                            .role("button")
                            .label(format!("Keep {}", item.path))
                            .focusable(true)
                            .h(23.0)
                            .px(8.0)
                            .center()
                            .radius(3.0)
                            .fill(MC.selected)
                            .hover(MC.accent.alpha(0.4))
                            .on_press(move |s: &mut State, _: &mut Tx| {
                                s.apply_vault_doctor_duplicate_decision(
                                    group_id.clone(),
                                    keep_path.clone(),
                                );
                            })
                            .child(text("Keep").font(type_::LABEL).color(MC.text)),
                    ),
            );
        }
    }
    for (index, item) in report.items.iter().take(12).enumerate() {
        item_rows = item_rows.child(
            row()
                .key(format!("vault-doctor-item-{index}"))
                .w_full()
                .h(28.0)
                .px(7.0)
                .center_y()
                .gap(6.0)
                .fill(if index % 2 == 0 {
                    Color::TRANSPARENT
                } else {
                    MC.hover.alpha(0.35)
                })
                .child(
                    text(match item.status.as_str() {
                        "blocked" => "blocked",
                        "needs-decision" => "decision",
                        "pending" => "pending",
                        "skipped" => "skipped",
                        _ => "item",
                    })
                    .font(type_::LABEL)
                    .color(match item.status.as_str() {
                        "blocked" => MC.danger,
                        "needs-decision" => rgb(224, 166, 70),
                        "pending" => MC.accent,
                        _ => MC.muted,
                    })
                    .w(62.0),
                )
                .child(
                    text(format!("{} · {}", item.space, item.action))
                        .font(type_::LABEL)
                        .color(MC.text)
                        .w(158.0)
                        .truncate(),
                )
                .child(
                    text(item.path.clone())
                        .font(type_::LABEL.mono())
                        .color(MC.muted)
                        .grow(1.0)
                        .truncate(),
                ),
        );
    }
    for (index, warning) in report.warnings.iter().take(4).enumerate() {
        // upstream preferences:storage.vaultDoctor.assetWarnings verbatim, with
        // {{assetName}} interpolation from the warning details
        let asset_name = warning
            .details
            .get("assetName")
            .cloned()
            .unwrap_or_default();
        let message = match warning.code.as_str() {
            "NOTES_LEGACY_ASSET" => format!(
                "{asset_name} is still stored in the legacy Notes assets folder."
            ),
            "NOTES_ASSET_MIGRATION_PENDING" => format!(
                "{asset_name} is not available locally for migration inspection."
            ),
            "NOTES_ASSET_DESTINATION_CONFLICT" => format!(
                "{asset_name} differs between the legacy and current Notes assets folders."
            ),
            "NOTES_ASSET_MISSING" => format!(
                "{asset_name} is missing from both Notes assets folders."
            ),
            _ => warning.code.clone(),
        };
        item_rows = item_rows.child(
            row()
                .key(format!("vault-doctor-warning-{index}"))
                .w_full()
                .h(25.0)
                .px(7.0)
                .center_y()
                .gap(6.0)
                .child(
                    text("warning")
                        .font(type_::LABEL)
                        .color(rgb(224, 166, 70))
                        .w(62.0),
                )
                .child(
                    text(message)
                        .font(type_::LABEL)
                        .color(MC.text)
                        .w(158.0)
                        .truncate(),
                )
                .child(
                    text(warning.path.clone())
                        .font(type_::LABEL.mono())
                        .color(MC.muted)
                        .grow(1.0)
                        .truncate(),
                ),
        );
    }

    col()
        .key("vault-doctor-report")
        .w_full()
        .gap(6.0)
        .px(9.0)
        .py(8.0)
        .radius(5.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .child(
            row()
                .key("vault-doctor-summary")
                .w_full()
                .center_y()
                .child(
                    text("Vault Doctor")
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(
                    text(format!(
                        "{} pending · {} blocked · {} conflicts · {} warnings",
                        report.summary.affected_files,
                        report.summary.blocked,
                        report.summary.conflicts,
                        report.summary.warnings
                    ))
                    .font(type_::LABEL)
                    .color(MC.muted),
                ),
        )
        .child(
            col()
                .key("vault-doctor-results-scroll")
                .w_full()
                .h(250.0)
                .scroll(ScrollSpec::default())
                .child(item_rows),
        )
        .child(
            text("Choose duplicate-id winners explicitly; merge-conflict ownership is never guessed.")
                .font(type_::LABEL)
                .color(MC.faint),
        )
        .into()
}

fn settings_input_row(
    key: &'static str,
    title: &'static str,
    description: &'static str,
    edit: &TextEdit,
    access: impl for<'a> Fn(&'a mut State) -> &'a mut TextEdit + Copy + 'static,
    on_change: impl Fn(&mut State) + Copy + 'static,
) -> El {
    col()
        .key(format!("{key}-row"))
        .w_full()
        .gap(4.0)
        .child(text(title).font(type_::LABEL).color(MC.text))
        .child(text(description).font(type_::LABEL).color(MC.faint))
        .child(
            text_input(edit, type_::BODY.mono())
                .key(key)
                .label(title)
                .single_line()
                .w(280.0)
                .h(30.0)
                .px(8.0)
                .fill(MC.editor)
                .border(1.0, MC.border)
                .radius(4.0)
                .color(MC.text)
                .on_edit(move |s: &mut State| access(s))
                .on_input_change(move |s: &mut State, _: &mut Tx| on_change(s)),
        )
}

fn settings_toggle_row(
    key: &'static str,
    title: &'static str,
    description: &'static str,
    value: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(format!("Toggle {title}"))
        .focusable(true)
        .min_h(42.0)
        .px(10.0)
        .center_y()
        .radius(5.0)
        .fill(MC.list)
        .hover(MC.hover)
        .on_press(move |s: &mut State, _: &mut Tx| on_press(s))
        .child(
            col()
                .grow(1.0)
                .child(text(title).font(type_::BODY).color(MC.text))
                .child(text(description).font(type_::LABEL).color(MC.faint)),
        )
        .child(
            text(if value { "On" } else { "Off" })
                .font(type_::LABEL)
                .color(if value { MC.success } else { MC.muted }),
        )
}

fn locale_display_name(value: &str) -> &'static str {
    scripta_core::locale_data::LOCALE_OPTIONS
        .iter()
        .find(|(id, _)| *id == value)
        .map_or("System", |(_, name)| *name)
}

fn community_themes_section(s: &State) -> El {
    let status_text = if s.community.registry_status == "loading" {
        "Fetching registry…".to_string()
    } else if let Some(error) = s.community.registry_status.strip_prefix("error: ") {
        format!("Registry error: {error}")
    } else if !s.community.error.is_empty() {
        s.community.error.clone()
    } else {
        let active = s.preferences.preferences().community_theme.clone();
        if active.is_empty() {
            "Built-in palette active".to_string()
        } else {
            format!("Active: {active}")
        }
    };
    let active_theme = s.preferences.preferences().community_theme.clone();
    let community_query = s.community.search.text.trim().to_lowercase();
    let rows: Vec<El> = s
        .community.registry
        .iter()
        .filter(|entry| {
            let type_match = match s.community.filter {
                1 => entry.theme_type == "dark",
                2 => entry.theme_type == "light",
                3 => s
                    .community.installed
                    .iter()
                    .any(|(installed_id, _, _)| *installed_id == entry.id),
                _ => true,
            };
            type_match
                && (community_query.is_empty()
                    || entry.name.to_lowercase().contains(&community_query)
                    || entry.author.to_lowercase().contains(&community_query))
        })
        .take(30)
        .map(|entry| {
            let id = entry.id.clone();
            let installed = s
                .community.installed
                .iter()
                .any(|(installed_id, _, _)| *installed_id == id);
            let active = active_theme == id;
            let install_id = id.clone();
            let apply_id = id.clone();
            let remove_id = id.clone();
            let action: El = if !installed {
                row()
                    .key(format!("community-install-{install_id}"))
                    .role("button")
                    .label("Install this theme")
                    .focusable(true)
                    .h(24.0)
                    .px(8.0)
                    .center_y()
                    .radius(4.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(move |s: &mut State, _: &mut Tx| {
                        s.install_community_theme(&install_id, None)
                    })
                    .child(text("Install").font(type_::LABEL).color(MC.accent))
                    .into()
            } else if active {
                row()
                    .key(format!("community-active-{apply_id}"))
                    .h(24.0)
                    .px(8.0)
                    .center_y()
                    .child(text("Active").font(type_::LABEL).color(MC.success))
                    .into()
            } else {
                row()
                    .key(format!("community-actions-{apply_id}"))
                    .gap(6.0)
                    .center_y()
                    .child(
                        row()
                            .key(format!("community-apply-{apply_id}"))
                            .role("button")
                            .label("Apply this theme")
                            .focusable(true)
                            .h(24.0)
                            .px(8.0)
                            .center_y()
                            .radius(4.0)
                            .fill(MC.list)
                            .hover(MC.hover)
                            .on_press(move |s: &mut State, _: &mut Tx| {
                                s.set_community_theme(&apply_id)
                            })
                            .child(text("Apply").font(type_::LABEL).color(MC.accent)),
                    )
                    .child(
                        row()
                            .key(format!("community-remove-{remove_id}"))
                            .role("button")
                            .label("Uninstall this theme")
                            .focusable(true)
                            .h(24.0)
                            .px(8.0)
                            .center_y()
                            .radius(4.0)
                            .fill(MC.list)
                            .hover(MC.hover)
                            .on_press(move |s: &mut State, _: &mut Tx| {
                                s.uninstall_community_theme(&remove_id, None)
                            })
                            .child(text("Remove").font(type_::LABEL).color(MC.danger)),
                    )
                    .into()
            };
            // upstream's card form factor: preview header filling the card top,
            // details below, active ring, rounded border — two cards per row
            let (bg, card_c, fg, primary, accent_c, keyword, string, comment) =
                theme_preview_colors(entry);
            col()
                .key(format!("community-entry-{id}"))
                .w(272.0)
                .radius(8.0)
                .border(1.0, if active { MC.accent } else { MC.border })
                .child(
                    col()
                        .w_full()
                        .child(theme_preview_mock_sized(
                            270.0, 110.0, bg, card_c, fg, primary, accent_c, keyword, string,
                            comment,
                        )),
                )
                .child(
                    col()
                        .w_full()
                        .px(10.0)
                        .py(8.0)
                        .gap(3.0)
                        .child(
                            row()
                                .w_full()
                                .center_y()
                                .child(
                                    text(entry.name.clone())
                                        .font(type_::BODY)
                                        .color(MC.text_strong)
                                        .grow(1.0)
                                        .truncate(),
                                )
                                .child(
                                    text(entry.theme_type.clone())
                                        .font(type_::LABEL)
                                        .color(MC.faint),
                                ),
                        )
                        .child(
                            text(format!("by {}", entry.author))
                                .font(type_::LABEL)
                                .color(MC.faint),
                        )
                        .child(row().pt(4.0).child(action)),
                )
                .into()
        })
        .collect();
    let registry_list: El = if rows.is_empty() {
        col()
            .key("community-registry-empty")
            .w_full()
            .child(
                text(if s.community.registry_status == "ready" {
                    "Registry loaded but empty"
                } else {
                    "Browse the registry to list installable themes"
                })
                .font(type_::LABEL)
                .color(MC.faint),
            )
            .into()
    } else {
        // upstream's grid-cols auto-fill: two 272px cards per row at the
        // preferences pane's content width
        let mut grid_rows: Vec<El> = Vec::new();
        let mut chunk: Vec<El> = Vec::new();
        for card in rows {
            chunk.push(card);
            if chunk.len() == 2 {
                grid_rows.push(
                    row()
                        .w_full()
                        .gap(10.0)
                        .children(std::mem::take(&mut chunk))
                        .into(),
                );
            }
        }
        if !chunk.is_empty() {
            grid_rows.push(row().w_full().gap(10.0).children(chunk).into());
        }
        col()
            .key("community-registry-list")
            .w_full()
            .max_h(420.0)
            .scroll(ScrollSpec::default())
            .gap(10.0)
            .children(grid_rows)
            .into()
    };
    col()
        .key("community-themes")
        .w_full()
        .gap(6.0)
        .child(
            row()
                .key("community-browse-row")
                .gap(8.0)
                .center_y()
                .child(
                    row()
                        .key("community-browse")
                        .role("button")
                        .label("Browse the community theme registry")
                        .focusable(true)
                        .h(28.0)
                        .px(10.0)
                        .center_y()
                        .radius(5.0)
                        .fill(MC.list)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| s.browse_community_themes())
                        .child(text("Browse Registry").font(type_::LABEL).color(MC.text)),
                )
                .child(text(status_text).font(type_::LABEL).color(MC.faint)),
        )
        .child(
            row()
                .key("community-filter-row")
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text_input(&s.community.search, type_::BODY)
                        .key("community-search")
                        .label("Search community themes")
                        .placeholder("Search themes", MC.faint)
                        .color(MC.text_strong)
                        .single_line()
                        .h(26.0)
                        .w(150.0)
                        .px(6.0)
                        .fill(MC.editor)
                        .on_edit(|s: &mut State| &mut s.community.search),
                )
                .child({
                    let mut chips = row().gap(5.0).center_y();
                    for (index, label) in ["All", "Dark", "Light", "Installed"].iter().enumerate() {
                        let on = s.community.filter == index;
                        chips = chips.child(
                            row()
                                .key(format!("community-filter-{}", label.to_lowercase()))
                                .role("button")
                                .label(format!("Filter {label} themes"))
                                .focusable(true)
                                .h(22.0)
                                .px(7.0)
                                .center()
                                .radius(11.0)
                                .fill(if on { MC.accent.alpha(0.25) } else { MC.hover })
                                .hover(MC.selected)
                                .on_press(move |s: &mut State, _: &mut Tx| {
                                    s.community.filter = index;
                                })
                                .child(text(*label).font(type_::LABEL).color(if on {
                                    MC.accent
                                } else {
                                    MC.faint
                                })),
                        );
                    }
                    chips
                }),
        )
        .child(registry_list)
        .child(
            row()
                .key("community-reset")
                .role("button")
                .label("Reset to the built-in palette")
                .focusable(true)
                .h(26.0)
                .px(10.0)
                .center_y()
                .radius(5.0)
                .fill(MC.list)
                .hover(MC.hover)
                .on_press(|s: &mut State, _: &mut Tx| s.set_community_theme(""))
                .child(
                    text("Reset to Built-in Palette")
                        .font(type_::LABEL)
                        .color(MC.text),
                ),
        )
        .into()
}

fn theme_mock_pill(width: f32, height: f32, color: Color, opacity: f32) -> El {
    row()
        .w(width)
        .h(height)
        .radius(height / 2.0)
        .fill(if opacity < 1.0 {
            color.alpha(opacity)
        } else {
            color
        })
        .into()
}
fn theme_preview_mock(entry: &scripta_core::community_themes::CommunityThemeEntry) -> El {
    let light = entry.theme_type == "light";
    let fallback = |key: &str| -> &'static str {
        match (light, key) {
            (true, "background") => "#ffffff",
            (true, "card") => "#f5f5f5",
            (true, "foreground") => "#1f2328",
            (true, "primary") => "#2563eb",
            (true, "accent") => "#e5e7eb",
            (true, "border") => "#d4d4d8",
            (true, "keyword") => "#7c3aed",
            (true, "string") => "#16a34a",
            (true, "comment") => "#9ca3af",
            (false, "background") => "#18181b",
            (false, "card") => "#1f1f23",
            (false, "foreground") => "#e4e4e7",
            (false, "primary") => "#60a5fa",
            (false, "accent") => "#27272a",
            (false, "border") => "#3f3f46",
            (false, "keyword") => "#c084fc",
            (false, "string") => "#4ade80",
            (false, "comment") => "#71717a",
            _ => "#000000",
        }
    };
    let color_of = |key: &str| -> Color {
        let value = entry
            .preview
            .get(key)
            .map(String::as_str)
            .unwrap_or_else(|| fallback(key));
        parse_hex_rgb(value).unwrap_or_else(|| rgb(0, 0, 0))
    };
    let background = color_of("background");
    let card = color_of("card");
    let foreground = color_of("foreground");
    let primary = color_of("primary");
    let accent = entry
        .preview
        .get("accent")
        .or_else(|| entry.preview.get("card"))
        .and_then(|value| parse_hex_rgb(value))
        .unwrap_or_else(|| parse_hex_rgb(fallback("accent")).unwrap_or_else(|| rgb(0, 0, 0)));
    let keyword = entry
        .preview
        .get("keyword")
        .or_else(|| entry.preview.get("primary"))
        .and_then(|value| parse_hex_rgb(value))
        .unwrap_or_else(|| parse_hex_rgb(fallback("keyword")).unwrap_or_else(|| rgb(0, 0, 0)));
    let string = entry
        .preview
        .get("string")
        .or_else(|| entry.preview.get("foreground"))
        .and_then(|value| parse_hex_rgb(value))
        .unwrap_or_else(|| parse_hex_rgb(fallback("string")).unwrap_or_else(|| rgb(0, 0, 0)));
    let comment = entry
        .preview
        .get("comment")
        .or_else(|| entry.preview.get("border"))
        .and_then(|value| parse_hex_rgb(value))
        .unwrap_or_else(|| parse_hex_rgb(fallback("comment")).unwrap_or_else(|| rgb(0, 0, 0)));
    theme_preview_mock_sized(
        128.0,
        56.0,
        background,
        card,
        foreground,
        primary,
        accent,
        keyword,
        string,
        comment,
    )
}

/// The mini-window theme preview, sized parametrically: the sidebar strip and
/// editor lines scale proportionally from the 128x56 baseline so registry
/// cards can render upstream's larger h-24 preview header.
#[allow(clippy::too_many_arguments)]
fn theme_preview_mock_sized(
    width: f32,
    height: f32,
    background: Color,
    card: Color,
    foreground: Color,
    primary: Color,
    accent: Color,
    keyword: Color,
    string: Color,
    comment: Color,
) -> El {
    let scale = width / 128.0;
    let scaled = |value: f32| value * scale;
    row()
        .w(width)
        .h(height)
        .radius(scaled(4.0))
        .fill(background)
        .child(
            col()
                .w(scaled(42.0))
                .h_full()
                .fill(card)
                .px(scaled(4.0))
                .py(scaled(4.0))
                .gap(scaled(3.0))
                .child(theme_mock_pill(scaled(20.0), scaled(4.0), primary, 0.9))
                .child(
                    row()
                        .w_full()
                        .h(scaled(5.0))
                        .radius(scaled(2.0))
                        .fill(accent)
                        .px(scaled(3.0))
                        .center_y()
                        .child(theme_mock_pill(scaled(22.0), scaled(2.5), foreground, 1.0)),
                )
                .child(theme_mock_pill(scaled(30.0), scaled(2.5), foreground, 0.55))
                .child(theme_mock_pill(scaled(24.0), scaled(2.5), foreground, 0.4)),
        )
        .child(
            col()
                .grow(1.0)
                .h_full()
                .px(scaled(5.0))
                .py(scaled(6.0))
                .gap(scaled(3.5))
                .child(
                    row()
                        .gap(scaled(3.0))
                        .center_y()
                        .child(theme_mock_pill(scaled(12.0), scaled(2.5), keyword, 1.0))
                        .child(theme_mock_pill(scaled(20.0), scaled(2.5), foreground, 1.0))
                        .child(theme_mock_pill(scaled(16.0), scaled(2.5), string, 1.0)),
                )
                .child(
                    row()
                        .gap(scaled(3.0))
                        .center_y()
                        .px(scaled(5.0))
                        .child(theme_mock_pill(scaled(14.0), scaled(2.5), primary, 1.0))
                        .child(theme_mock_pill(scaled(24.0), scaled(2.5), string, 1.0)),
                )
                .child(
                    row()
                        .gap(scaled(3.0))
                        .center_y()
                        .px(scaled(5.0))
                        .child(theme_mock_pill(scaled(12.0), scaled(2.5), comment, 1.0))
                        .child(theme_mock_pill(scaled(18.0), scaled(2.5), foreground, 0.7)),
                ),
        )
        .into()
}

/// Same preview color resolution as `theme_preview_mock`, exposed for the
/// card layout so the large header mock can be sized independently.
fn theme_preview_colors(
    entry: &scripta_core::community_themes::CommunityThemeEntry,
) -> (Color, Color, Color, Color, Color, Color, Color, Color) {
    let light = entry.theme_type == "light";
    let fallback = |key: &str| -> &'static str {
        match (light, key) {
            (true, "background") => "#ffffff",
            (true, "card") => "#f5f5f5",
            (true, "foreground") => "#1f2328",
            (true, "primary") => "#2563eb",
            (true, "accent") => "#e5e7eb",
            (true, "border") => "#d4d4d8",
            (true, "keyword") => "#7c3aed",
            (true, "string") => "#16a34a",
            (true, "comment") => "#9ca3af",
            (false, "background") => "#18181b",
            (false, "card") => "#1f1f23",
            (false, "foreground") => "#e4e4e7",
            (false, "primary") => "#60a5fa",
            (false, "accent") => "#27272a",
            (false, "border") => "#3f3f46",
            (false, "keyword") => "#c084fc",
            (false, "string") => "#4ade80",
            (false, "comment") => "#71717a",
            _ => "#000000",
        }
    };
    let color_of = |key: &str| -> Color {
        let value = entry
            .preview
            .get(key)
            .map(String::as_str)
            .unwrap_or_else(|| fallback(key));
        parse_hex_rgb(value).unwrap_or_else(|| rgb(0, 0, 0))
    };
    let background = color_of("background");
    let card = color_of("card");
    let foreground = color_of("foreground");
    let primary = color_of("primary");
    let accent = entry
        .preview
        .get("accent")
        .or_else(|| entry.preview.get("card"))
        .and_then(|value| parse_hex_rgb(value))
        .unwrap_or_else(|| parse_hex_rgb(fallback("accent")).unwrap_or_else(|| rgb(0, 0, 0)));
    let keyword = entry
        .preview
        .get("keyword")
        .or_else(|| entry.preview.get("primary"))
        .and_then(|value| parse_hex_rgb(value))
        .unwrap_or_else(|| parse_hex_rgb(fallback("keyword")).unwrap_or_else(|| rgb(0, 0, 0)));
    let string = entry
        .preview
        .get("string")
        .or_else(|| entry.preview.get("foreground"))
        .and_then(|value| parse_hex_rgb(value))
        .unwrap_or_else(|| parse_hex_rgb(fallback("string")).unwrap_or_else(|| rgb(0, 0, 0)));
    let comment = entry
        .preview
        .get("comment")
        .or_else(|| entry.preview.get("border"))
        .and_then(|value| parse_hex_rgb(value))
        .unwrap_or_else(|| parse_hex_rgb(fallback("comment")).unwrap_or_else(|| rgb(0, 0, 0)));
    (background, card, foreground, primary, accent, keyword, string, comment)
}

fn theme_slot_row(s: &State, light: bool) -> El {
    let (slot_key, title, wanted_type) = if light {
        ("settings-light-slot", "Light theme", "light")
    } else {
        ("settings-dark-slot", "Dark theme", "dark")
    };
    let current = if light {
        s.preferences.preferences().light_theme.clone()
    } else {
        s.preferences.preferences().dark_theme.clone()
    };
    let current_label = if current.is_empty() {
        "Built-in".to_string()
    } else {
        s.community.installed
            .iter()
            .find(|(id, _, _)| *id == current)
            .map(|(_, name, _)| name.clone())
            .unwrap_or_else(|| "Built-in".to_string())
    };
    let options: Vec<(String, String)> = std::iter::once(("".to_string(), "Built-in".to_string()))
        .chain(
            s.community.installed
                .iter()
                .filter(|(_, _, theme_type)| theme_type == wanted_type)
                .map(|(id, name, _)| (id.clone(), name.clone())),
        )
        .collect();
    row()
        .key(slot_key)
        .role("button")
        .label(format!("Choose {title}"))
        .focusable(true)
        .min_h(42.0)
        .px(10.0)
        .center_y()
        .radius(5.0)
        .fill(MC.list)
        .hover(MC.hover)
        .on_press(move |_: &mut State, tx: &mut Tx| {
            let mut menu = PopupMenu::new();
            for (value, label) in &options {
                let id = if value.is_empty() {
                    "\u{1}empty"
                } else {
                    value.as_str()
                };
                menu = menu.item(PopupItem::new(id, label.clone()).checked(*value == current));
            }
            tx.popup_menu(
                menu,
                rune::PointerPress { x: 720.0, y: 300.0 },
                move |s: &mut State, picked, _: &mut Tx| {
                    if let Some(value) = picked.as_deref() {
                        let value = if value == "\u{1}empty" { "" } else { value };
                        let owned = value.to_string();
                        s.update_preferences(move |preferences| {
                            if light {
                                preferences.light_theme = owned;
                            } else {
                                preferences.dark_theme = owned;
                            }
                        });
                    }
                },
            );
        })
        .child(
            col()
                .grow(1.0)
                .child(text(title).font(type_::BODY).color(MC.text))
                .child(
                    text(if light {
                        "Theme used while the system is light"
                    } else {
                        "Theme used while the system is dark"
                    })
                    .font(type_::LABEL)
                    .color(MC.faint),
                ),
        )
        .child(text(current_label).font(type_::BODY).color(MC.accent))
        .into()
}

fn settings_menu_row(
    key: &'static str,
    title: &'static str,
    description: &'static str,
    current: &str,
    items: &'static [(&'static str, &'static str)],
    on_pick: impl Fn(&mut State, &'static str, &mut Tx) + Copy + 'static,
) -> El {
    let current_value = current.to_string();
    let display_value = current.to_string();
    row()
        .key(key)
        .role("button")
        .label(format!("Choose {title}"))
        .focusable(true)
        .min_h(42.0)
        .px(10.0)
        .center_y()
        .radius(5.0)
        .fill(MC.list)
        .hover(MC.hover)
        .on_press(move |_: &mut State, tx: &mut Tx| {
            // rune rejects popup menus whose items carry an empty id, but upstream
            // locale data uses "" for the system default; map it through a sentinel.
            const EMPTY_ID: &str = "\u{1}empty";
            let mut menu = PopupMenu::new();
            for (value, label) in items {
                let id = if value.is_empty() { EMPTY_ID } else { value };
                menu = menu.item(PopupItem::new(id, *label).checked(*value == current_value));
            }
            tx.popup_menu(
                menu,
                rune::PointerPress { x: 720.0, y: 260.0 },
                move |s: &mut State, picked, tx: &mut Tx| {
                    if let Some(value) = picked.as_deref() {
                        let value = if value == EMPTY_ID { "" } else { value };
                        if let Some((value, _)) =
                            items.iter().find(|(candidate, _)| *candidate == value)
                        {
                            on_pick(s, value, tx);
                        }
                    }
                },
            );
        })
        .child(
            col()
                .grow(1.0)
                .child(text(title).font(type_::BODY).color(MC.text))
                .child(text(description).font(type_::LABEL).color(MC.faint)),
        )
        .child(text(display_value).font(type_::LABEL).color(MC.success))
}

pub(crate) fn settings_space(s: &State) -> El {
    const SECTIONS: &[&str] = &[
        "General",
        "HTTP",
        "Storage",
        "About",
        "Notes",
        "Math",
        "Editor",
        "API",
        "Appearance",
        "Search",
        "AI",
        "Supporter",
        "Picker",
    ];
    let mut section_rows = col().key("settings-sections").w_full().gap(1.0);
    for (index, name) in SECTIONS.iter().enumerate() {
        let active = s.settings.section == index;
        section_rows = section_rows.child(
            row()
                .key(format!("settings-section-{index}"))
                .role("button")
                .label(format!("Open settings section {name}"))
                .focusable(true)
                .w_full()
                .h(30.0)
                .px(9.0)
                .center_y()
                .radius(4.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| s.settings.section = index)
                .child(text(*name).font(type_::BODY).color(MC.text)),
        );
    }
    let preferences = s.preferences.preferences();
    let content: El = match s.settings.section {
        0 => col()
            .key("settings-general")
            .w_full()
            .gap(10.0)
            .child(text("General").font(type_::TITLE).color(MC.text_strong))
            .child(
                row()
                    .key("setting-show-descriptions")
                    .role("button")
                    .label("Toggle snippet descriptions")
                    .focusable(true)
                    .w_full()
                    .h(42.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.toggle_preferred_descriptions())
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Show snippet descriptions").font(type_::BODY).color(MC.text))
                            .child(text("Used by the Code workspace list").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(if preferences.show_snippet_descriptions { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.show_snippet_descriptions { MC.success } else { MC.muted }),
                    ),
            )
            .child(
                row()
                    .key("setting-compact-list")
                    .role("button")
                    .label("Toggle compact list mode")
                    .focusable(true)
                    .w_full()
                    .h(42.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.toggle_compact_list_mode())
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Compact List").font(type_::BODY).color(MC.text))
                            .child(text("Show snippet and note rows in a single line").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(if preferences.compact_list_mode { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.compact_list_mode { MC.success } else { MC.muted }),
                    ),
            )
            .child(
                row()
                    .key("setting-updates-auto-check")
                    .role("button")
                    .label("Toggle automatic update checks")
                    .focusable(true)
                    .w_full()
                    .h(42.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| {
                        s.update_preferences(|preferences| {
                            preferences.updates_auto_check = !preferences.updates_auto_check;
                        });
                    })
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Automatically check for updates").font(type_::BODY).color(MC.text))
                            .child(text("Check GitHub releases in the background every 3 hours").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(if preferences.updates_auto_check { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.updates_auto_check { MC.success } else { MC.muted }),
                    ),
            )
            .child(settings_menu_row(
                "settings-language",
                "Language",
                "Interface language; System follows the OS locale",
                locale_display_name(&preferences.localization_locale),
                scripta_core::locale_data::LOCALE_OPTIONS,
                |s: &mut State, value, _: &mut Tx| {
                    let value = value.to_string();
                    s.update_preferences(|preferences| {
                        preferences.localization_locale = value;
                    });
                },
            ))
            .child(settings_menu_row(
                "settings-date-format",
                "Date format",
                "List and history dates; Locale follows the interface language",
                match preferences.date_format.as_str() {
                    "" | "locale" => "Locale",
                    other => other,
                },
                &[
                    ("locale", "Locale"),
                    ("dd.MM.yyyy", "dd.MM.yyyy"),
                    ("MM/dd/yyyy", "MM/dd/yyyy"),
                    ("dd/MM/yyyy", "dd/MM/yyyy"),
                    ("yyyy-MM-dd", "yyyy-MM-dd"),
                ],
                |s: &mut State, value, _: &mut Tx| {
                    let value = value.to_string();
                    s.update_preferences(|preferences| {
                        preferences.date_format = value;
                    });
                },
            ))
            .child(text("Menus and massCode-cataloged strings translate live in 18 languages; workspace-specific labels are still being localized.").font(type_::LABEL).color(MC.faint))
            .into(),
        1 => col()
            .key("settings-http")
            .w_full()
            .gap(10.0)
            .child(text("HTTP").font(type_::TITLE).color(MC.text_strong))
            .child(text("Defaults apply only when a request or collection does not override transport settings.").font(type_::LABEL).color(MC.faint))
            .child(
                col()
                    .key("setting-http-timeout-row")
                    .w_full()
                    .gap(4.0)
                    .child(text("Request timeout (ms)").font(type_::LABEL).color(MC.text))
                    .child(
                        text_input(&s.settings.http_timeout_edit, type_::BODY.mono())
                            .key("settings-http-timeout")
                            .label("HTTP default timeout milliseconds")
                            .single_line()
                            .w(180.0)
                            .h(30.0)
                            .px(8.0)
                            .fill(MC.editor)
                            .border(1.0, MC.border)
                            .radius(4.0)
                            .color(MC.text)
                            .on_edit(|s: &mut State| &mut s.settings.http_timeout_edit)
                            .on_input_change(|s: &mut State, _: &mut Tx| s.save_settings_numbers()),
                    ),
            )
            .child(
                col()
                    .key("setting-http-redirects-row")
                    .w_full()
                    .gap(4.0)
                    .child(text("Maximum redirects").font(type_::LABEL).color(MC.text))
                    .child(
                        text_input(&s.settings.http_redirects_edit, type_::BODY.mono())
                            .key("settings-http-redirects")
                            .label("HTTP default maximum redirects")
                            .single_line()
                            .w(180.0)
                            .h(30.0)
                            .px(8.0)
                            .fill(MC.editor)
                            .border(1.0, MC.border)
                            .radius(4.0)
                            .color(MC.text)
                            .on_edit(|s: &mut State| &mut s.settings.http_redirects_edit)
                            .on_input_change(|s: &mut State, _: &mut Tx| s.save_settings_numbers()),
                    ),
            )
            .child(
                row()
                    .key("setting-http-follow-redirects")
                    .role("button")
                    .label("Toggle follow redirects")
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.toggle_preferred_follow_redirects())
                    .child(text("Follow redirects").font(type_::BODY).color(MC.text).grow(1.0))
                    .child(
                        text(if preferences.http_follow_redirects { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.http_follow_redirects { MC.success } else { MC.muted }),
                    ),
            )
            .child(
                row()
                    .key("setting-http-skip-certificate")
                    .role("button")
                    .label("Toggle certificate verification")
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| {
                        s.toggle_preferred_skip_certificate_verification()
                    })
                    .child(text("Skip certificate verification").font(type_::BODY).color(MC.text).grow(1.0))
                    .child(
                        text(if preferences.http_skip_certificate_verification { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.http_skip_certificate_verification { MC.danger } else { MC.muted }),
                    ),
            )
            .child(
                row()
                    .key("setting-http-encode-url")
                    .role("button")
                    .label("Toggle URL encoding")
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.toggle_preferred_encode_url())
                    .child(text("Encode URL").font(type_::BODY).color(MC.text).grow(1.0))
                    .child(
                        text(if preferences.http_encode_url { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.http_encode_url { MC.success } else { MC.muted }),
                    ),
            )
            .child(
                row()
                    .key("setting-http-wrap-lines")
                    .role("button")
                    .label("Toggle HTTP line wrapping")
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.toggle_preferred_http_wrap_lines())
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Wrap lines").font(type_::BODY).color(MC.text))
                            .child(text("Wrap long lines in HTTP editors and viewers").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(if preferences.http_wrap_lines { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.http_wrap_lines { MC.success } else { MC.muted }),
                    ),
            )
            .child(
                row()
                    .key("setting-http-auto-response")
                    .role("button")
                    .label("Toggle automatic response focus")
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.toggle_preferred_http_auto_switch())
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Auto-switch to response").font(type_::BODY).color(MC.text))
                            .child(text("Focus the response when a request starts or finishes").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(if preferences.http_auto_switch_to_response { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.http_auto_switch_to_response { MC.success } else { MC.muted }),
                    ),
            )
            .child(
                row()
                    .key("setting-http-preview-format")
                    .role("button")
                    .label("Cycle default preview format")
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.cycle_preferred_preview_format())
                    .child(text("Default request preview").font(type_::BODY).color(MC.text).grow(1.0))
                    .child(
                        text(preferences.http_preview_format.clone())
                            .font(type_::LABEL)
                            .color(MC.success),
                    ),
            )
            .child(
                row()
                    .key("setting-http-history-limit")
                    .role("button")
                    .label("Choose HTTP history limit")
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        let current = s.preferences.preferences().http_history_limit;
                        let item = |value: u32, label: &'static str| {
                            PopupItem::new(format!("history-{value}"), label).checked(current == value)
                        };
                        let menu = PopupMenu::new()
                            .item(item(0, "Off"))
                            .item(item(10, "10"))
                            .item(item(20, "20"))
                            .item(item(50, "50"))
                            .item(item(100, "100"));
                        tx.popup_menu(
                            menu,
                            rune::PointerPress { x: 720.0, y: 420.0 },
                            |s: &mut State, picked, _: &mut Tx| {
                                let value = picked
                                    .as_deref()
                                    .and_then(|picked| picked.strip_prefix("history-"))
                                    .and_then(|value| value.parse::<u32>().ok());
                                if let Some(value) = value {
                                    s.update_preferences(move |preferences| {
                                        preferences.http_history_limit = value;
                                    });
                                }
                            },
                        );
                    })
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("History").font(type_::BODY).color(MC.text))
                            .child(text("Responses kept per request").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(if preferences.http_history_limit == 0 {
                            "Off".into()
                        } else {
                            preferences.http_history_limit.to_string()
                        })
                            .font(type_::LABEL)
                            .color(MC.success),
                    ),
            )
            .into(),
        2 => col()
            .key("settings-storage")
            .w_full()
            .gap(10.0)
            .child(text("Storage").font(type_::TITLE).color(MC.text_strong))
            .child(text("Markdown Vault location").font(type_::LABEL).color(MC.faint))
            .child(text(s.root.display().to_string()).font(type_::BODY.mono()).color(MC.text))
            .child(
                row()
                    .key("settings-vault-location-actions")
                    .gap(8.0)
                    .child(
                        row()
                            .key("settings-open-vault")
                            .role("button")
                            .label("Open vault location")
                            .focusable(true)
                            .h(30.0)
                            .px(10.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(|s: &mut State, _: &mut Tx| s.open_vault_location())
                            .child(text("Open location").font(type_::LABEL).color(MC.text)),
                    )
                    .child(
                        row()
                            .key("settings-move-vault")
                            .role("button")
                            .label("Move the vault to a different directory")
                            .focusable(true)
                            .h(30.0)
                            .px(10.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(|s: &mut State, tx: &mut Tx| s.start_vault_move(tx))
                            .child(text("Move vault").font(type_::LABEL).color(MC.text)),
                    ),
            )
            .child(
                row()
                    .key("settings-vault-doctor-scan")
                    .role("button")
                    .label("Scan vault integrity")
                    .focusable(true)
                    .h(30.0)
                    .px(10.0)
                    .center()
                    .radius(4.0)
                    .fill(MC.hover)
                    .hover(MC.selected)
                    .on_press(|s: &mut State, _: &mut Tx| s.scan_vault_doctor())
                    .child(text("Scan with Vault Doctor").font(type_::LABEL).color(MC.text)),
            )
            .child(
                row()
                    .key("settings-vault-doctor-apply")
                    .role("button")
                    .label("Apply safe Vault Doctor repairs")
                    .focusable(true)
                    .h(30.0)
                    .px(10.0)
                    .center()
                    .radius(4.0)
                    .fill(MC.hover)
                    .hover(MC.selected)
                    .on_press(|s: &mut State, _: &mut Tx| s.apply_vault_doctor())
                    .child(text("Apply safe repairs").font(type_::LABEL).color(MC.text)),
            )
            .child(vault_doctor_settings_panel(s))
            .into(),
        4 => col()
            .key("settings-notes")
            .w_full()
            .gap(10.0)
            .child(text("Notes").font(type_::TITLE).color(MC.text_strong))
            .child(text("Notes editor").font(type_::SECTION).color(MC.faint))
            .child(settings_input_row(
                "settings-notes-font-size",
                "Font size",
                "Editor text size in points",
                &s.settings.notes_font_size_edit,
                |s: &mut State| &mut s.settings.notes_font_size_edit,
                |s: &mut State| s.save_notes_editor_settings(),
            ))
            .child(settings_input_row(
                "settings-notes-font-family",
                "Font family",
                "CSS-style family list for note text",
                &s.settings.notes_font_family_edit,
                |s: &mut State| &mut s.settings.notes_font_family_edit,
                |s: &mut State| s.save_notes_editor_settings(),
            ))
            .child(settings_input_row(
                "settings-notes-code-font-family",
                "Code font family",
                "CSS-style family list for code blocks",
                &s.settings.notes_code_font_family_edit,
                |s: &mut State| &mut s.settings.notes_code_font_family_edit,
                |s: &mut State| s.save_notes_editor_settings(),
            ))
            .child(
                row()
                    .key("settings-notes-line-height-menu")
                    .role("button")
                    .label("Choose notes editor line height")
                    .focusable(true)
                    .min_h(42.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        let current = s.preferences.preferences().notes_editor_line_height;
                        let menu = PopupMenu::new()
                            .item(PopupItem::new("lh-compact", "Compact (1.4)").checked((current - 1.4).abs() < 0.01))
                            .item(PopupItem::new("lh-default", "Default (1.54)").checked((current - 1.54).abs() < 0.01))
                            .item(PopupItem::new("lh-relaxed", "Relaxed (1.7)").checked((current - 1.7).abs() < 0.01));
                        tx.popup_menu(
                            menu,
                            rune::PointerPress { x: 720.0, y: 300.0 },
                            |s: &mut State, picked, _: &mut Tx| {
                                let value = match picked.as_deref() {
                                    Some("lh-compact") => Some(1.4),
                                    Some("lh-default") => Some(1.54),
                                    Some("lh-relaxed") => Some(1.7),
                                    _ => None,
                                };
                                if let Some(value) = value {
                                    s.set_notes_editor_line_height(value);
                                }
                            },
                        );
                    })
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Line height").font(type_::BODY).color(MC.text))
                            .child(text("Spacing between lines").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(format!("{:.2}", preferences.notes_editor_line_height))
                            .font(type_::LABEL)
                            .color(MC.success),
                    ),
            )
            .child(settings_input_row(
                "settings-notes-indent-size",
                "Indent size",
                "Spaces per indentation level",
                &s.settings.notes_indent_size_edit,
                |s: &mut State| &mut s.settings.notes_indent_size_edit,
                |s: &mut State| s.save_notes_editor_settings(),
            ))
            .child(settings_toggle_row(
                "settings-notes-limit-width",
                "Limit editor width",
                "Center long-form text in a readable column",
                preferences.notes_editor_limit_width,
                |s: &mut State| s.toggle_notes_editor_limit_width(),
            ))
            .child(settings_toggle_row(
                "settings-notes-wrap-tables",
                "Wrap tables",
                "Wrap wide table content in the editor",
                preferences.notes_editor_wrap_tables,
                |s: &mut State| s.toggle_notes_editor_wrap_tables(),
            ))
            .child(settings_toggle_row(
                "settings-notes-line-numbers",
                "Line numbers",
                "Show line numbers in the editor",
                preferences.notes_editor_line_numbers,
                |s: &mut State| s.toggle_notes_editor_line_numbers(),
            ))
            .child(text("Tasks").font(type_::SECTION).color(MC.faint))
            .child(
                row()
                    .key("settings-task-auto-cleanup-menu")
                    .role("button")
                    .label("Choose automatic completed-task cleanup interval")
                    .focusable(true)
                    .h(42.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        let current = s.preferences.preferences().tasks_auto_cleanup_completed.clone();
                        let menu = PopupMenu::new()
                            .item(PopupItem::new("auto-never", "Never").checked(current == "never"))
                            .item(PopupItem::new("auto-1d", "Every day").checked(current == "1d"))
                            .item(PopupItem::new("auto-7d", "Every 7 days").checked(current == "7d"))
                            .item(PopupItem::new("auto-30d", "Every 30 days").checked(current == "30d"));
                        tx.popup_menu(
                            menu,
                            rune::PointerPress { x: 720.0, y: 130.0 },
                            |s: &mut State, picked, _: &mut Tx| {
                                let value = match picked.as_deref() {
                                    Some("auto-never") => Some("never"),
                                    Some("auto-1d") => Some("1d"),
                                    Some("auto-7d") => Some("7d"),
                                    Some("auto-30d") => Some("30d"),
                                    _ => None,
                                };
                                if let Some(value) = value {
                                    s.update_preferences(|preferences| {
                                        preferences.tasks_auto_cleanup_completed = value.into();
                                    });
                                }
                            },
                        );
                    })
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Auto-clean completed").font(type_::BODY).color(MC.text))
                            .child(text("Move completed tasks to trash on a schedule. They stay in trash until you empty it.").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(match preferences.tasks_auto_cleanup_completed.as_str() {
                            "1d" => "Every day",
                            "7d" => "Every 7 days",
                            "30d" => "Every 30 days",
                            _ => "Never",
                        })
                        .font(type_::LABEL)
                        .color(MC.success),
                    ),
            )
            .child(
                row()
                    .key("settings-task-cleanup-now")
                    .role("button")
                    .label("Move completed tasks to trash now")
                    .focusable(true)
                    .h(42.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| {
                        s.confirm_action = Some(ConfirmAction::CleanupCompletedTasks);
                    })
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Clean up now").font(type_::BODY).color(MC.text))
                            .child(text("Move all completed tasks to trash right now.").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(text("Move completed to trash").font(type_::LABEL).color(MC.danger)),
            )
            .into(),
        5 => {
            const MATH_LOCALES: &[(&str, &str)] = &[
                ("en-US", "English (US)"),
                ("en-GB", "English (UK)"),
                ("de-DE", "Deutsch"),
                ("fr-FR", "Français"),
                ("ru-RU", "Русский"),
                ("es-ES", "Español"),
                ("pt-BR", "Português (BR)"),
                ("ja-JP", "日本語"),
                ("zh-CN", "中文（简体）"),
                ("ko-KR", "한국어"),
                ("it-IT", "Italiano"),
                ("pl-PL", "Polski"),
                ("uk-UA", "Українська"),
                ("tr-TR", "Türkçe"),
                ("nl-NL", "Nederlands"),
            ];
            const MATH_DECIMALS: &[(&str, &str)] = &[
                ("0", "0"),
                ("1", "1"),
                ("2", "2"),
                ("3", "3"),
                ("4", "4"),
                ("5", "5"),
                ("6", "6"),
                ("7", "7"),
                ("8", "8"),
                ("9", "9"),
                ("10", "10"),
                ("11", "11"),
                ("12", "12"),
                ("13", "13"),
                ("14", "14"),
            ];
            const MATH_DATE_FORMATS: &[(&str, &str)] = &[
                ("numeric", "Numeric"),
                ("short", "Short"),
                ("long", "Long"),
            ];
            let settings = MathFormatSettings {
                locale: preferences.math_locale.clone(),
                decimal_places: preferences.math_decimal_places as usize,
                date_format: preferences.math_date_format.clone(),
            };
            let locale_label = MATH_LOCALES
                .iter()
                .find(|(value, _)| *value == preferences.math_locale)
                .map_or(preferences.math_locale.as_str(), |(_, label)| *label);
            let date_label = MATH_DATE_FORMATS
                .iter()
                .find(|(value, _)| *value == preferences.math_date_format)
                .map_or(preferences.math_date_format.as_str(), |(_, label)| *label);
            let preview_number = format_math_output("1234.5678", &settings);
            let preview_date = format_math_output("2026-03-01", &settings);
            col()
                .key("settings-math")
                .w_full()
                .gap(10.0)
                .child(text("Math").font(type_::TITLE).color(MC.text_strong))
                .child(settings_menu_row(
                    "settings-math-locale",
                    "Locale",
                    "Number and date formatting locale",
                    locale_label,
                    MATH_LOCALES,
                    |s: &mut State, value, _: &mut Tx| {
                        s.update_preferences(move |preferences| {
                            preferences.math_locale = value.into();
                        });
                    },
                ))
                .child(
                    text(format!("Preview: {preview_number} · {preview_date}"))
                        .font(type_::LABEL)
                        .color(MC.faint),
                )
                .child(settings_menu_row(
                    "settings-math-decimals",
                    "Decimal places",
                    "Maximum fraction digits in math results",
                    &preferences.math_decimal_places.to_string(),
                    MATH_DECIMALS,
                    |s: &mut State, value, _: &mut Tx| {
                        s.update_preferences(move |preferences| {
                            preferences.math_decimal_places = value.parse().unwrap_or(6);
                        });
                    },
                ))
                .child(
                    text(format!("1/3 = {}", format_math_output("0.3333333333", &settings)))
                        .font(type_::LABEL)
                        .color(MC.faint),
                )
                .child(settings_menu_row(
                    "settings-math-date-format",
                    "Date format",
                    "Formatting style for date results",
                    date_label,
                    MATH_DATE_FORMATS,
                    |s: &mut State, value, _: &mut Tx| {
                        s.update_preferences(move |preferences| {
                            preferences.math_date_format = value.into();
                        });
                    },
                ))
                .child(
                    text(format!("Date preview: {preview_date}"))
                        .font(type_::LABEL)
                        .color(MC.faint),
                )
                .child({
                    let count = scripta_core::currency::active_currency_count();
                    let status = if count > 0 {
                        format!("{count} rates active; conversions evaluate live")
                    } else {
                        "Rates not loaded yet; conversions need the network once".to_string()
                    };
                    text(status).font(type_::LABEL).color(MC.faint)
                })
                .child(
                    row()
                        .key("settings-math-rates-refresh")
                        .role("button")
                        .label("Refresh currency rates")
                        .focusable(true)
                        .h(30.0)
                        .px(10.0)
                        .center_y()
                        .radius(5.0)
                        .fill(MC.list)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| s.refresh_currency_rates(false))
                        .child(text("Refresh Fiat Rates").font(type_::LABEL).color(MC.text)),
                )
                .child(
                    row()
                        .key("settings-math-crypto-refresh")
                        .role("button")
                        .label("Refresh cryptocurrency rates")
                        .focusable(true)
                        .h(30.0)
                        .px(10.0)
                        .center_y()
                        .radius(5.0)
                        .fill(MC.list)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| s.refresh_currency_rates(true))
                        .child(text("Refresh Crypto Rates").font(type_::LABEL).color(MC.text)),
                )
                .into()
        }
        6 => col()
            .key("settings-editor")
            .w_full()
            .gap(10.0)
            .child(text("Editor").font(type_::TITLE).color(MC.text_strong))
            .child(settings_input_row(
                "settings-editor-font-size",
                "Font size",
                "Code editor font size in points",
                &s.settings.editor_font_size_edit,
                |s: &mut State| &mut s.settings.editor_font_size_edit,
                |s: &mut State| s.save_editor_settings(),
            ))
            .child(settings_input_row(
                "settings-editor-font-family",
                "Font family",
                "Comma-separated font family stack for code editing",
                &s.settings.editor_font_family_edit,
                |s: &mut State| &mut s.settings.editor_font_family_edit,
                |s: &mut State| s.save_editor_settings(),
            ))
            .child(settings_input_row(
                "settings-editor-tab-size",
                "Tab size",
                "Columns used to render tab characters",
                &s.settings.editor_tab_size_edit,
                |s: &mut State| &mut s.settings.editor_tab_size_edit,
                |s: &mut State| s.save_editor_settings(),
            ))
            .child(settings_toggle_row(
                "settings-editor-wrap",
                "Word wrap",
                "Wrap long code lines instead of horizontal overflow",
                preferences.editor_wrap,
                |s: &mut State| s.toggle_editor_wrap(),
            ))
            .child(settings_toggle_row(
                "settings-editor-match-brackets",
                "Match brackets",
                "Highlight the matching bracket pair at the caret",
                preferences.editor_match_brackets,
                |s: &mut State| s.toggle_editor_match_brackets(),
            ))
            .child(settings_toggle_row(
                "settings-editor-highlight-line",
                "Highlight active line",
                "Shade the line containing the caret",
                preferences.editor_highlight_line,
                |s: &mut State| s.toggle_editor_highlight_line(),
            ))

            .into(),
        7 => {
            let token_display = if s.generated_api_token.is_empty() {
                preferences
                    .api_integrations_token_preview
                    .clone()
                    .unwrap_or_else(|| "No token generated".into())
            } else {
                s.generated_api_token.clone()
            };
            col()
                .key("settings-api")
                .w_full()
                .gap(10.0)
                .child(text("API").font(type_::TITLE).color(MC.text_strong))
                .child(text(format!(
                    "Loopback server: {} · port changes require restart",
                    s.api_bound_port.map_or_else(
                        || s.api_error.clone().unwrap_or_else(|| "not running".into()),
                        |port| format!("http://127.0.0.1:{port}")
                    )
                )).font(type_::LABEL).color(MC.faint))
                .child(settings_input_row(
                    "settings-api-port",
                    "Port",
                    "Loopback API port (1024–65535)",
                    &s.settings.api_port_edit,
                    |s: &mut State| &mut s.settings.api_port_edit,
                    |s: &mut State| s.save_api_settings(),
                ))
                .child(settings_toggle_row(
                    "settings-api-integrations-enabled",
                    "Enable API integrations",
                    "Allow external local clients to use protected integration endpoints",
                    preferences.api_integrations_enabled,
                    |s: &mut State| s.toggle_api_integrations(),
                ))
                .child(settings_toggle_row(
                    "settings-api-mcp-enabled",
                    "Enable MCP server",
                    "Expose massCode-compatible MCP tools at /mcp for local AI clients",
                    preferences.api_mcp_enabled,
                    |s: &mut State| s.toggle_api_mcp(),
                ))
                .child(settings_toggle_row(
                    "settings-api-mcp-edits",
                    "Allow MCP to modify existing items",
                    "Permit MCP update, trash, move and organize tools to change vault content",
                    preferences.api_mcp_allow_edits,
                    |s: &mut State| s.toggle_api_mcp_edits(),
                ))
                .child(
                    row()
                        .key("settings-api-token-row")
                        .min_h(42.0)
                        .px(10.0)
                        .center_y()
                        .radius(5.0)
                        .fill(MC.list)
                        .child(
                            col()
                                .grow(1.0)
                                .child(text("Integration token").font(type_::BODY).color(MC.text))
                                .child(text(token_display).font(type_::LABEL.mono()).color(MC.faint).truncate()),
                        )
                        .child(
                            row()
                                .key("settings-api-token-generate")
                                .role("button")
                                .label("Generate API integration token")
                                .focusable(true)
                                .h(26.0)
                                .px(9.0)
                                .center()
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.selected)
                                .on_press(|s: &mut State, _: &mut Tx| s.generate_api_token())
                                .child(text("Generate").font(type_::LABEL).color(MC.text)),
                        ),
                )
                .child(if s.generated_api_token.is_empty() {
                    col().key("settings-api-token-copy-empty").h(0.0).into()
                } else {
                    row()
                        .key("settings-api-token-copy")
                        .role("button")
                        .label("Copy generated API integration token")
                        .focusable(true)
                        .h(30.0)
                        .px(10.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            s.toast(ToastKind::Success, "Copied to clipboard");
                            tx.copy(s.generated_api_token.clone());
                            s.status = "API integration token copied".into();
                        })
                        .child(text("Copy generated token").font(type_::LABEL).color(MC.text))
                        .into()
                })
                .child(if preferences.api_integrations_token_hash.is_some() {
                    row()
                        .key("settings-api-token-revoke")
                        .role("button")
                        .label("Revoke API integration token")
                        .focusable(true)
                        .h(30.0)
                        .px(10.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, _: &mut Tx| s.revoke_api_token())
                        .child(text("Revoke token").font(type_::LABEL).color(MC.danger))
                        .into()
                } else {
                    col().key("settings-api-token-revoke-empty").h(0.0).into()
                })
                .child(text("Implemented endpoints: snippets, folders, tags, notes plus dashboard/graph, note folders/tags/tasks, internal links, HTTP requests/folders/environments/history, HTTP/snippet/note imports, system vault-path/cache-reset/vault-doctor, and captures.").font(type_::LABEL).color(MC.faint))
                .child(text("MCP serves 24 massCode-compatible tools at /mcp. Semantic search and strict upstream validation/error taxonomy are not ported yet. Swagger serves a shallow OpenAPI document.").font(type_::LABEL).color(MC.faint))
                .into()
        }
        8 => {
            const THEME_OPTIONS: &[(&str, &str)] = &[
                ("auto", "System"),
                ("light", "Light"),
                ("dark", "Dark"),
            ];
            let theme_label = THEME_OPTIONS
                .iter()
                .find(|(value, _)| *value == preferences.theme)
                .map_or("System", |(_, label)| *label);
            col()
                .key("settings-appearance")
                .w_full()
                .gap(10.0)
                .child(text("Appearance").font(type_::TITLE).color(MC.text_strong))
                .child(settings_menu_row(
                    "settings-theme",
                    "Theme",
                    "Light, dark, or system-following appearance",
                    theme_label,
                    THEME_OPTIONS,
                    |s: &mut State, value, tx: &mut Tx| s.set_theme(value, tx),
                ))
                .child(if s.preferences.preferences().theme == "auto" {
                    col()
                        .key("system-theme-slots")
                        .w_full()
                        .gap(6.0)
                        .child(theme_slot_row(s, true))
                        .child(theme_slot_row(s, false))
                        .into()
                } else {
                    col().key("system-theme-slots-empty").into()
                })
                .child(text("Community Themes").font(type_::SECTION).color(MC.text_strong))
                .child(community_themes_section(s))
                .child(text("Dock badge sources are not ported yet.").font(type_::LABEL).color(MC.faint))
                .into()
        }
        9 => {
            let status_text = if s.semantic.status.starts_with("error") {
                s.semantic.status.clone()
            } else {
                match s.semantic.status.as_str() {
                    "off" => "Disabled".to_string(),
                    "loading" => "Downloading or loading the embedding model…".to_string(),
                    "indexing" => format!("Indexing vault… {}/{}", s.semantic.progress_done, s.semantic.progress_total.max(1)),
                    "ready" => format!("Ready — {} entries indexed", s.semantic.indexed),
                    other => other.to_string(),
                }
            };
            col()
            .key("settings-search")
            .w_full()
            .gap(10.0)
            .child(text("Semantic Search").font(type_::TITLE).color(MC.text_strong))
            .child(text("Neural meaning search across snippets, notes, and HTTP requests, blended into the command palette. Uses a local all-MiniLM-L6-v2 embedding model downloaded on first enable; everything runs offline after that.").font(type_::LABEL).color(MC.faint))
            .child(
                row()
                    .key("setting-semantic-enabled")
                    .role("button")
                    .label("Toggle semantic search")
                    .focusable(true)
                    .w_full()
                    .h(42.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.toggle_semantic_search())
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Enable semantic search").font(type_::BODY).color(MC.text))
                            .child(text("Index the vault and blend meaning matches into the command palette").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(if preferences.semantic_search_enabled { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.semantic_search_enabled { MC.success } else { MC.muted }),
                    ),
            )
            .child(
                row()
                    .key("settings-semantic-status")
                    .w_full()
                    .h(34.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Index status").font(type_::BODY).color(MC.text))
                            .child(text(status_text).font(type_::LABEL).color(MC.faint)),
                    ),
            )
            .child(
                row()
                    .key("settings-semantic-reindex")
                    .role("button")
                    .label("Reindex the vault now")
                    .focusable(true)
                    .h(30.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.semantic_reindex())
                    .child(text("Reindex Now").font(type_::LABEL).color(MC.text)),
            )
            .into()
        }
        10 => {
            let provider_label = scripta_core::ai_provider_label(&s.ai.provider_edit);
            let provider_items: &[(&str, &str)] = scripta_core::AI_PROVIDERS;
            col()
                .key("settings-ai")
                .w_full()
                .gap(10.0)
                .child(text("AI Assistant").font(type_::TITLE).color(MC.text_strong))
                .child(text("Multi-provider chat mirroring massCode's AI settings. Keys are stored in the user-only config file; massCode encrypts them with OS safeStorage, which is documented as a gap. OpenAI-compatible streaming plus Anthropic and Gemini native protocols are implemented; the agentic tool loop with workspace writes, undo and cancellation is ported.").font(type_::LABEL).color(MC.faint))
                .child(settings_menu_row(
                    "settings-ai-provider",
                    "Provider",
                    "Which AI service the assistant talks to",
                    provider_label,
                    provider_items,
                    |s: &mut State, value, _: &mut Tx| s.ai_set_provider(value),
                ))
                .child(
                    col()
                        .key("settings-ai-url-row")
                        .w_full()
                        .gap(4.0)
                        .child(text("Base URL").font(type_::LABEL).color(MC.text))
                        .child(
                            text_input(&s.ai.base_url_edit, type_::BODY.mono())
                                .key("settings-ai-url")
                                .label("AI provider base URL")
                                .single_line()
                                .w_full()
                                .h(30.0)
                                .px(8.0)
                                .fill(MC.editor)
                                .border(1.0, MC.border)
                                .radius(4.0)
                                .color(MC.text)
                                .on_edit(|s: &mut State| {
                                    s.ai_persist_edits();
                                    &mut s.ai.base_url_edit
                                }),
                        ),
                )
                .child(
                    col()
                        .key("settings-ai-model-row")
                        .w_full()
                        .gap(4.0)
                        .child(text("Model").font(type_::LABEL).color(MC.text))
                        .child(
                            row()
                                .w_full()
                                .gap(6.0)
                                .child(
                                    text_input(&s.ai.model_edit, type_::BODY.mono())
                                        .key("settings-ai-model")
                                        .label("AI model name")
                                        .single_line()
                                        .grow(1.0)
                                        .h(30.0)
                                        .px(8.0)
                                        .fill(MC.editor)
                                        .border(1.0, MC.border)
                                        .radius(4.0)
                                        .color(MC.text)
                                        .on_edit(|s: &mut State| {
                                            s.ai_persist_edits();
                                            &mut s.ai.model_edit
                                        }),
                                )
                                .child(
                                    row()
                                        .key("settings-ai-fetch-models")
                                        .role("button")
                                        .label("Fetch available models")
                                        .focusable(true)
                                        .h(30.0)
                                        .px(10.0)
                                        .center()
                                        .radius(4.0)
                                        .fill(MC.hover)
                                        .hover(MC.selected)
                                        .on_press(|s: &mut State, _: &mut Tx| s.ai_fetch_models())
                                        .child(text("Fetch models").font(type_::LABEL).color(MC.text)),
                                ),
                        ),
                )
                .child(
                    col()
                        .key("settings-ai-models-list")
                        .w_full()
                        .gap(2.0)
                        .children(s.ai.models.iter().take(12).map(|model| {
                            let model = model.clone();
                            let model_label = model.clone();
                            row()
                                .key(format!("settings-ai-model-pick-{model}"))
                                .role("button")
                                .label(format!("Use model {model}"))
                                .focusable(true)
                                .w_full()
                                .h(24.0)
                                .px(8.0)
                                .center_y()
                                .radius(3.0)
                                .hover(MC.hover)
                                .on_press(move |s: &mut State, _: &mut Tx| {
                                    s.ai.model_edit = TextEdit::new(&model);
                                    s.ai_persist_edits();
                                })
                                .child(text(model_label).font(type_::LABEL.mono()).color(MC.text))
                                .into()
                        }).collect::<Vec<_>>()),
                )
                .child(
                    col()
                        .key("settings-ai-key-row")
                        .w_full()
                        .gap(4.0)
                        .child(text("API key (empty for local providers)").font(type_::LABEL).color(MC.text))
                        .child(
                            secret_input(&s.ai.api_key_edit, type_::BODY.mono())
                                .key("settings-ai-key")
                                .label("AI provider API key")
                                .placeholder("stored key", MC.faint)
                                .w_full()
                                .h(30.0)
                                .px(8.0)
                                .fill(MC.editor)
                                .border(1.0, MC.border)
                                .radius(4.0)
                                .color(MC.text)
                                .on_secret_edit(|s: &mut State| {
                                    s.ai_persist_edits();
                                    &mut s.ai.api_key_edit
                                }),
                        ),
                )
                .child(
                    col()
                        .key("settings-ai-instructions-row")
                        .w_full()
                        .gap(4.0)
                        .child(text("User instructions").font(type_::LABEL).color(MC.text))
                        .child(
                            text_input(&s.ai.instructions_edit, type_::BODY)
                                .key("settings-ai-instructions")
                                .label("AI user instructions")
                                .w_full()
                                .min_h(60.0)
                                .px(8.0)
                                .py(6.0)
                                .fill(MC.editor)
                                .border(1.0, MC.border)
                                .radius(4.0)
                                .color(MC.text)
                                .on_edit(|s: &mut State| {
                                    s.ai_persist_edits();
                                    &mut s.ai.instructions_edit
                                }),
                        ),
                )
                .child(
                    text(if s.ai.status.is_empty() { " " } else { s.ai.status.as_str() })
                        .font(type_::LABEL)
                        .color(MC.faint),
                )
                .into()
        }
        11 => {
            let active = s.license_active();
            let license = s.license.store.as_ref().map(|store| store.license().clone());
            let mut pane = col()
                .key("settings-supporter")
                .w_full()
                .gap(10.0)
                .child(text("Supporter").font(type_::TITLE).color(MC.text_strong));
            if active {
                let label = match &license {
                    Some(license) => match (license.name.clone(), license.email.clone()) {
                        (Some(name), Some(email)) => format!("Active for {name} ({email})"),
                        (Some(name), None) => format!("Active for {name}"),
                        (None, Some(email)) => format!("Active for {email}"),
                        (None, None) => "License active".to_string(),
                    },
                    None => "License active".to_string(),
                };
                pane = pane
                    .child(text(label).font(type_::BODY).color(MC.success))
                    .child(text("Thank you for supporting the project. Your license was verified offline with the maintainer's public key, exactly like massCode.").font(type_::LABEL).color(MC.faint));
            } else {
                pane = pane
                    .child(text("License key").font(type_::LABEL).color(MC.text))
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .child(
                                text_input(&s.license.input, type_::BODY.mono())
                                    .key("settings-license-key")
                                    .label("Supporter license key")
                                    .single_line()
                                    .w(420.0)
                                    .px(8.0)
                                    .py(6.0)
                                    .fill(MC.editor)
                                    .border(1.0, MC.border)
                                    .radius(4.0)
                                    .color(MC.text)
                                    .on_edit(|s: &mut State| &mut s.license.input),
                            )
                            .child(
                                row()
                                    .key("settings-license-activate")
                                    .role("button")
                                    .label("Activate license")
                                    .focusable(true)
                                    .h(30.0)
                                    .px(10.0)
                                    .center_y()
                                    .radius(5.0)
                                    .fill(MC.accent)
                                    .hover(MC.hover)
                                    .on_press(|s: &mut State, _: &mut Tx| s.license_activate())
                                    .child(text("Activate").font(type_::LABEL).color(Color::WHITE)),
                            ),
                    )
                    .child(text("Enter the license key you received after donating. Keys are Ed25519-signed and verified fully offline, identical to massCode.").font(type_::LABEL).color(MC.faint))
                    .child(
                        row()
                            .key("settings-license-request")
                            .role("button")
                            .label("Request license key by email")
                            .focusable(true)
                            .h(30.0)
                            .px(10.0)
                            .center_y()
                            .radius(5.0)
                            .fill(MC.list)
                            .hover(MC.hover)
                            .on_press(|_s: &mut State, _: &mut Tx| {
                                open_external("mailto:reshetov.art@gmail.com?subject=massCode%20supporter%20key%20request")
                            })
                            .child(text("Request key by email").font(type_::LABEL).color(MC.text)),
                    )
                    .child(text("After donating, email the maintainer to receive your key.").font(type_::LABEL).color(MC.faint));
                if let Some(feedback) = &s.license.feedback {
                    pane = pane.child(text(feedback.clone()).font(type_::LABEL).color(MC.danger));
                }
            }
            pane.into()
        }
        12 => {
            let xdotool = picker::xdotool_available();
            col()
                .key("settings-picker")
                .w_full()
                .gap(10.0)
                .child(text("Global Picker").font(type_::TITLE).color(MC.text_strong))
                .child(text("massCode's system-wide snippet picker (#1026). Changing these settings takes effect after restart.").font(type_::LABEL).color(MC.faint))
                .child(settings_toggle_row(
                    "setting-picker-enabled",
                    "Enable global picker",
                    "Register the shortcut system-wide and show the snippet panel",
                    preferences.global_picker_enabled,
                    |s: &mut State| {
                        let enabled = !s.preferences.preferences().global_picker_enabled;
                        s.update_preferences(move |preferences| {
                            preferences.global_picker_enabled = enabled;
                        });
                    },
                ))
                .child(
                    col()
                        .key("setting-picker-shortcut-row")
                        .w_full()
                        .gap(4.0)
                        .child(text("Shortcut").font(type_::LABEL).color(MC.text))
                        .child(text("Click the button and press the key combination; Escape cancels. Takes effect after restart.").font(type_::LABEL).color(MC.faint))
                        .child(
                            row()
                                .key("setting-picker-shortcut-buttons")
                                .gap(8.0)
                                .center_y()
                                .child(
                                    row()
                                        .key("setting-picker-shortcut-record")
                                        .role("button")
                                        .label("Record picker shortcut")
                                        .focusable(true)
                                        .min_w(176.0)
                                        .h(30.0)
                                        .px(10.0)
                                        .center_y()
                                        .radius(4.0)
                                        .fill(MC.editor)
                                        .border(1.0, if s.picker.shortcut_recording { MC.accent } else { MC.border })
                                        .hover(MC.hover)
                                        .on_press(|s: &mut State, _: &mut Tx| {
                                            s.picker.shortcut_recording = !s.picker.shortcut_recording;
                                            s.picker.shortcut_invalid = false;
                                        })
                                        .child(
                                            text(if s.picker.shortcut_recording {
                                                "Type shortcut…".to_string()
                                            } else {
                                                s.preferences.preferences().global_picker_shortcut.clone()
                                            })
                                                .font(type_::BODY.mono())
                                                .color(if s.picker.shortcut_recording { MC.accent } else { MC.text }),
                                        ),
                                )
                                .child(
                                    row()
                                        .key("setting-picker-shortcut-reset")
                                        .role("button")
                                        .label("Reset picker shortcut to default")
                                        .focusable(true)
                                        .h(30.0)
                                        .px(10.0)
                                        .center_y()
                                        .radius(4.0)
                                        .hover(MC.hover)
                                        .on_press(|s: &mut State, _: &mut Tx| {
                                            s.picker.shortcut_recording = false;
                                            s.picker.shortcut_invalid = false;
                                            s.update_preferences(|preferences| {
                                                preferences.global_picker_shortcut = scripta_core::DEFAULT_GLOBAL_PICKER_SHORTCUT.to_string();
                                            });
                                        })
                                        .child(text("Reset").font(type_::LABEL).color(MC.faint)),
                                ),
                        )
                        .child(if s.picker.shortcut_invalid {
                            text("Invalid shortcut: use a modifier plus a key").font(type_::LABEL).color(MC.danger)
                        } else {
                            text("").font(type_::LABEL)
                        }),
                )
                .child(settings_menu_row(
                    "setting-picker-action-mode",
                    "Action mode",
                    "copy places the fragment on the clipboard; paste also types it into the previous window where supported",
                    if preferences.global_picker_action_mode == "paste" { "paste" } else { "copy" },
                    &[("copy", "copy"), ("paste", "paste")],
                    |s: &mut State, picked, _| {
                        s.update_preferences(move |preferences| {
                            preferences.global_picker_action_mode = picked.to_string();
                        });
                    },
                ))
                .child(settings_toggle_row(
                    "setting-picker-restore-clipboard",
                    "Restore clipboard after paste",
                    "Paste mode only: put the previous clipboard contents back after typing",
                    preferences.global_picker_restore_clipboard,
                    |s: &mut State| {
                        let restore = !s.preferences.preferences().global_picker_restore_clipboard;
                        s.update_preferences(move |preferences| {
                            preferences.global_picker_restore_clipboard = restore;
                        });
                    },
                ))
                .child(
                    row()
                        .key("setting-picker-xdotool")
                        .w_full()
                        .min_h(42.0)
                        .px(10.0)
                        .center_y()
                        .radius(5.0)
                        .fill(MC.list)
                        .child(
                            col()
                                .grow(1.0)
                                .child(text("Paste support (X11)").font(type_::BODY).color(MC.text))
                                .child(text("Paste mode types through xdotool on X11 sessions").font(type_::LABEL).color(MC.faint)),
                        )
                        .child(
                            text(if xdotool { "xdotool found" } else { "xdotool missing" })
                                .font(type_::LABEL)
                                .color(if xdotool { MC.success } else { MC.danger }),
                        ),
                )
                .into()
        }
        _ => col()
            .key("settings-about")
            .w_full()
            .gap(8.0)
            .child(text("Scripta").font(type_::TITLE).color(MC.text_strong))
            .child(text("A native Rust + Rune rewrite of massCode.").font(type_::BODY).color(MC.text))
            .child(text(format!("Version {}", env!("CARGO_PKG_VERSION"))).font(type_::LABEL).color(MC.faint))
            .child(text("Vault format: massCode Markdown Vault").font(type_::LABEL).color(MC.faint))
            .child(match &s.updates.result {
                Some(UpdateCheckResult::Available { version, .. }) => {
                    text(format!("Update available: v{version}")).font(type_::LABEL).color(MC.success)
                }
                Some(UpdateCheckResult::UpToDate) => {
                    text("You're up to date").font(type_::LABEL).color(MC.faint)
                }
                Some(UpdateCheckResult::Failed) => {
                    text("Update check failed").font(type_::LABEL).color(MC.danger)
                }
                None => text("Updates unchecked").font(type_::LABEL).color(MC.faint),
            })
            .child(
                row()
                    .key("settings-about-check-updates")
                    .role("button")
                    .label("Check for updates")
                    .focusable(true)
                    .h(30.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| start_update_check(s, true))
                    .child(text(if s.updates.receiver.is_some() { "Checking…" } else { "Check for Updates" }).font(type_::LABEL).color(MC.text)),
            )
            .child(text("Links").font(type_::SECTION).color(MC.faint))
            .child({
                let mut links = col().key("settings-about-links").w_full().gap(1.0);
                for (index, (label, url)) in [
                    ("Website", "https://masscode.io"),
                    ("Source Code", "https://github.com/definitelynotguru/scripta"),
                    ("Report an Issue", "https://github.com/definitelynotguru/scripta/issues/new"),
                    ("License", "https://github.com/definitelynotguru/scripta/blob/HEAD/LICENSE"),
                    ("Support massCode", "https://masscode.io/donate"),
                ].iter().enumerate()
                {
                    let url = url.to_string();
                    links = links.child(
                        row()
                            .key(format!("settings-about-link-{index}"))
                            .role("link")
                            .label(format!("Open {label}"))
                            .focusable(true)
                            .h(30.0)
                            .px(10.0)
                            .center_y()
                            .radius(5.0)
                            .hover(MC.hover)
                            .on_press(move |_: &mut State, tx: &mut Tx| {
                                let _ = tx.open_url(&url);
                            })
                            .child(text(*label).font(type_::BODY).color(MC.text).grow(1.0))
                            .child(text("↗").font(type_::BODY).color(MC.faint)),
                    );
                }
                links
            })
            .child(
                row()
                    .key("settings-about-copy-version")
                    .role("button")
                    .label("Copy version")
                    .focusable(true)
                    .h(26.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        tx.copy(format!("massCode v{}", env!("CARGO_PKG_VERSION")));
                        s.toast(ToastKind::Success, "Copied to clipboard");
                    })
                    .child(text(format!("v{} — click to copy", env!("CARGO_PKG_VERSION"))).font(type_::LABEL).color(MC.faint)),
            )
            .child(
                row()
                    .key("settings-about-credits")
                    .h(24.0)
                    .center_y()
                    .child(text("©2019–2026 ").font(type_::LABEL).color(MC.faint))
                    .child(
                        row()
                            .key("settings-about-author-link")
                            .role("link")
                            .label("Anton Reshetov")
                            .focusable(true)
                            .px(2.0)
                            .center_y()
                            .radius(3.0)
                            .hover(MC.hover)
                            .on_press(|_: &mut State, tx: &mut Tx| {
                                let _ = tx.open_url("https://antonreshetov.com/?ref=masscode-app");
                            })
                            .child(text("Anton Reshetov").font(type_::LABEL).color(MC.muted)),
                    ),
            )
            .child(
                row()
                    .key("settings-about-email-link")
                    .role("link")
                    .label("reshetov.art@gmail.com")
                    .focusable(true)
                    .h(24.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .hover(MC.hover)
                    .on_press(|_: &mut State, tx: &mut Tx| {
                        let _ = tx.open_url("mailto:reshetov.art@gmail.com");
                    })
                    .child(text("reshetov.art@gmail.com").font(type_::LABEL).color(MC.muted)),
            )
            .child(
                row()
                    .key("settings-about-view-release")
                    .role("button")
                    .label("View latest release")
                    .focusable(true)
                    .h(30.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| {
                        if let Some(UpdateCheckResult::Available { url, .. }) = &s.updates.result {
                            open_external(url);
                        } else {
                            open_external("https://github.com/definitelynotguru/scripta/releases");
                        }
                    })
                    .child(text("View Releases").font(type_::LABEL).color(MC.text)),
            )
            .child({
                let downloadable = matches!(&s.updates.result, Some(UpdateCheckResult::Available { download_url: Some(_), .. }));
                let status = s.updates.download_status.clone();
                row()
                    .key("settings-about-update-download")
                    .role("button")
                    .label("Download the update")
                    .focusable(true)
                    .h(30.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(if downloadable { MC.list } else { MC.editor })
                    .hover(if downloadable { MC.hover } else { MC.editor })
                    .on_press(|s: &mut State, _: &mut Tx| {
                        let url = match &s.updates.result {
                            Some(UpdateCheckResult::Available { download_url: Some(url), .. }) => Some(url.clone()),
                            _ => None,
                        };
                        if let Some(url) = url {
                            start_update_download(s, &url);
                        }
                    })
                    .child(
                        text(if status.is_empty() {
                            "Download Update".to_string()
                        } else {
                            format!("Download Update — {status}")
                        })
                        .font(type_::LABEL)
                        .color(if downloadable { MC.accent } else { MC.faint }),
                    )
            })
            .child(
                row()
                    .key("settings-about-donate")
                    .role("button")
                    .label("Donate to massCode")
                    .focusable(true)
                    .h(30.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|_s: &mut State, _: &mut Tx| open_external(SPONSOR_URL))
                    .child(text("♥ Support massCode").font(type_::LABEL).color(MC.danger)),
            )
            .child(
                text(SPONSOR_PROMPTS[s.sponsor_index.min(SPONSOR_PROMPTS.len() - 1)])
                    .font(type_::LABEL)
                    .color(MC.faint),
            )
            .into(),
    };
    row()
        .key("settings-space")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            col()
                .key("settings-sidebar")
                .w(if s.sidebar_hidden {
                    0.0
                } else {
                    s.sidebar_width
                })
                .h_full()
                .fill(MC.sidebar)
                .px(6.0)
                .py(8.0)
                .gap(5.0)
                .child(
                    row()
                        .h(32.0)
                        .px(8.0)
                        .center_y()
                        .gap(4.0)
                        .child(
                            text("Preferences")
                                .font(type_::BODY)
                                .color(MC.text_strong)
                                .grow(1.0),
                        )
                        .child(
                            // upstream: a back arrow at the header's right returns
                            // to the space the preferences were opened from
                            row()
                                .key("preferences-back")
                                .role("button")
                                .label("Back")
                                .focusable(true)
                                .w(22.0)
                                .h(22.0)
                                .center()
                                .radius(4.0)
                                .hover(MC.hover)
                                .on_press(|s: &mut State, tx: &mut Tx| {
                                    let target = s.settings.return_space;
                                    s.select_space(target);
                                    let _ = tx;
                                })
                                .child(icon(&icons::ARROW_LEFT, 13.0).color(MC.muted)),
                        ),
                )
                .child(section_rows),
        )
        .child(resize_handle("sidebar-resize", true))
        .child(
            col()
                .key("settings-content")
                .w(0.0)
                .grow(1.0)
                .h_full()
                .fill(MC.editor)
                .px(24.0)
                .py(20.0)
                .child(content),
        )
}
