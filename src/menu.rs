use eframe::egui;

use crate::app::DualPaneMode;
use crate::editor::{self, ShapeKind, SizeValue, TextFont, Tool};
use crate::pane::Pane;
use crate::settings::{AppSettings, ImageSortKey, ImageSortOrder, SortDirection};
use crate::theme::UiTheme;

/// Toggle switch widget (iOS/Steam style).
/// Returns true if the value changed.
pub(crate) fn toggle_switch(
    ui: &mut egui::Ui,
    on: &mut bool,
    label: &str,
    theme: &UiTheme,
) -> bool {
    let desired_size = egui::vec2(32.0, 16.0);
    let (rect, response) = ui.allocate_exact_size(desired_size, egui::Sense::click());
    if response.clicked() {
        *on = !*on;
    }

    let how_on = ui.ctx().animate_bool_with_time(response.id, *on, 0.15);
    let radius = rect.height() / 2.0;
    let bg = if *on { theme.accent } else { theme.toggle_off };
    let knob_color = theme.toggle_knob;

    ui.painter().rect_filled(rect, radius, bg);

    let knob_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
    let knob_center = egui::pos2(knob_x, rect.center().y);
    ui.painter()
        .circle_filled(knob_center, radius - 2.0, knob_color);

    ui.label(label);

    response.clicked()
}

/// Disable egui's built-in button hover/active/open backgrounds inside
/// a menu popup (so `hover_row` can draw its own full-width highlight),
/// and return the full popup rect coordinates including margins.
fn setup_menu_hover(ui: &mut egui::Ui) -> (f32, f32) {
    let style = ui.style_mut();
    style.visuals.widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
    style.visuals.widgets.hovered.weak_bg_fill = egui::Color32::TRANSPARENT;
    style.visuals.widgets.hovered.bg_stroke = egui::Stroke::NONE;
    style.visuals.widgets.active.weak_bg_fill = egui::Color32::TRANSPARENT;
    style.visuals.widgets.active.bg_stroke = egui::Stroke::NONE;
    style.visuals.widgets.open.weak_bg_fill = egui::Color32::TRANSPARENT;
    style.visuals.widgets.open.bg_stroke = egui::Stroke::NONE;
    let margin = style.spacing.menu_margin;
    let ml = margin.left as f32;
    let mr = margin.right as f32;
    (ui.cursor().min.x - ml, ui.available_width() + ml + mr)
}

/// Full-width menu row with hover background highlight.
///
/// Uses a Noop shape placeholder so the background is painted behind
/// content that's drawn afterwards. The highlight rect spans the full
/// popup width (including margins) so it reaches the popup border.
/// Hover is detected via raw pointer position to avoid stealing
/// interaction from child widgets (e.g. sub-menu buttons).
fn hover_row(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    menu_left: f32,
    menu_width: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let bg_idx = ui.painter().add(egui::Shape::Noop);
    let row = ui.scope(|ui| {
        add_contents(ui);
    });
    let highlight = egui::Rect::from_min_size(
        egui::pos2(menu_left, row.response.rect.min.y),
        egui::vec2(menu_width, row.response.rect.height()),
    );
    let hovered = ui
        .ctx()
        .input(|i| i.pointer.hover_pos().is_some_and(|p| highlight.contains(p)));
    if hovered {
        ui.painter().set(
            bg_idx,
            egui::Shape::rect_filled(highlight, 0.0, theme.menu_hover),
        );
    }
}

pub(crate) struct MenuBarState<'a> {
    pub settings: &'a mut AppSettings,
    pub current_sort: &'a mut ImageSortOrder,
    pub is_fullscreen: bool,
}

/// Returns (MenuAction, menu_is_open) so fullscreen mode can keep the bar visible
/// while the user interacts with a dropdown.
pub(crate) fn show_menu_bar(
    ctx: &egui::Context,
    panes: &[Pane],
    dual_pane_mode: DualPaneMode,
    state: &mut MenuBarState<'_>,
    theme: &UiTheme,
    fps_text: Option<&str>,
) -> (MenuAction, bool) {
    let settings = &mut *state.settings;
    let current_sort = &mut *state.current_sort;
    let is_fullscreen = state.is_fullscreen;
    let mut action = MenuAction::None;
    let mut menu_is_open = false;
    let is_dual = panes.len() >= 2;
    let has_images = panes.first().is_some_and(|p| !p.image_paths.is_empty());

    egui::TopBottomPanel::top("menu_bar").show(ctx, |ui| {
        let total_w = ui.available_width();
        // Ultra-narrow: hide everything
        if total_w < 25.0 {
            return;
        }
        let file_label = if total_w < 50.0 { "F" } else { "File" };
        let menu_unit = 50.0;
        let show_edit = total_w >= menu_unit * 2.0;
        let show_view = total_w >= menu_unit * 3.0;
        let show_help = total_w >= menu_unit * 4.0;

        let bar_id = egui::menu::bar(ui, |ui| {
            let bar_id = ui.id();
            ui.menu_button(file_label, |ui| {
                let (ml, mw) = setup_menu_hover(ui);
                hover_row(ui, theme, ml, mw, |ui| {
                    ui.menu_button("Open Folder  Ctrl+Shift+O", |ui| {
                        let (sl, sw) = setup_menu_hover(ui);
                        hover_row(ui, theme, sl, sw, |ui| {
                            if ui.button("Pane 1").clicked() {
                                action = MenuAction::OpenFolder(0);
                                ui.close_menu();
                            }
                        });
                        if is_dual {
                            hover_row(ui, theme, sl, sw, |ui| {
                                if ui.button("Pane 2").clicked() {
                                    action = MenuAction::OpenFolder(1);
                                    ui.close_menu();
                                }
                            });
                        }
                    });
                });
                hover_row(ui, theme, ml, mw, |ui| {
                    ui.menu_button("Open File  Ctrl+O", |ui| {
                        let (sl, sw) = setup_menu_hover(ui);
                        hover_row(ui, theme, sl, sw, |ui| {
                            if ui.button("Pane 1").clicked() {
                                action = MenuAction::OpenFile(0);
                                ui.close_menu();
                            }
                        });
                        if is_dual {
                            hover_row(ui, theme, sl, sw, |ui| {
                                if ui.button("Pane 2").clicked() {
                                    action = MenuAction::OpenFile(1);
                                    ui.close_menu();
                                }
                            });
                        }
                    });
                });
                ui.separator();
                hover_row(ui, theme, ml, mw, |ui| {
                    if ui
                        .add_enabled(has_images, egui::Button::new("Close  Ctrl+W"))
                        .clicked()
                    {
                        action = MenuAction::Close;
                        ui.close_menu();
                    }
                });
                hover_row(ui, theme, ml, mw, |ui| {
                    if ui.button("Quit  Ctrl+Q").clicked() {
                        action = MenuAction::Quit;
                        ui.close_menu();
                    }
                });
            });

            if show_edit {
                ui.menu_button("Edit", |ui| {
                    let (ml, mw) = setup_menu_hover(ui);
                    let trash_label = if cfg!(target_os = "macos") {
                        "Move to Trash  Del / Cmd+Backspace"
                    } else {
                        "Move to Trash  Del"
                    };
                    hover_row(ui, theme, ml, mw, |ui| {
                        if ui
                            .add_enabled(has_images, egui::Button::new(trash_label))
                            .clicked()
                        {
                            action = MenuAction::MoveToTrash;
                            ui.close_menu();
                        }
                    });
                    ui.separator();
                    hover_row(ui, theme, ml, mw, |ui| {
                        ui.menu_button("Copy", |ui| {
                            let (cl, cw) = setup_menu_hover(ui);
                            hover_row(ui, theme, cl, cw, |ui| {
                                if ui
                                    .add_enabled(
                                        has_images,
                                        egui::Button::new("Copy Image  Ctrl+C"),
                                    )
                                    .clicked()
                                {
                                    action = MenuAction::CopyImage;
                                    ui.close_menu();
                                }
                            });
                            hover_row(ui, theme, cl, cw, |ui| {
                                if ui
                                    .add_enabled(has_images, egui::Button::new("Copy File Path"))
                                    .clicked()
                                {
                                    action = MenuAction::CopyFilePath;
                                    ui.close_menu();
                                }
                            });
                            hover_row(ui, theme, cl, cw, |ui| {
                                if ui
                                    .add_enabled(has_images, egui::Button::new("Copy File Name"))
                                    .clicked()
                                {
                                    action = MenuAction::CopyFileName;
                                    ui.close_menu();
                                }
                            });
                        });
                    });
                    ui.separator();
                    hover_row(ui, theme, ml, mw, |ui| {
                        if ui.button("Preferences").clicked() {
                            action = MenuAction::ShowSettings;
                            ui.close_menu();
                        }
                    });
                });
            }

            if show_view {
                ui.menu_button("View", |ui| {
                    let (ml, mw) = setup_menu_hover(ui);
                    let pane_count = panes.len();
                    let is_single = pane_count == 1;
                    let is_synced = pane_count >= 2 && dual_pane_mode == DualPaneMode::Synced;
                    let is_independent =
                        pane_count >= 2 && dual_pane_mode == DualPaneMode::Independent;
                    hover_row(ui, theme, ml, mw, |ui| {
                        if ui.radio(is_single, "Single Pane  Ctrl+1").clicked() {
                            if !is_single {
                                action = MenuAction::SetSinglePane;
                            }
                            ui.close_menu();
                        }
                    });
                    hover_row(ui, theme, ml, mw, |ui| {
                        if ui.radio(is_synced, "Dual Pane (Synced)  Ctrl+2").clicked() {
                            if !is_synced {
                                action = MenuAction::SetDualPane;
                            }
                            ui.close_menu();
                        }
                    });
                    hover_row(ui, theme, ml, mw, |ui| {
                        if ui
                            .radio(is_independent, "Dual Pane (Independent)  Ctrl+3")
                            .clicked()
                        {
                            if !is_independent {
                                action = MenuAction::SetDualPaneIndependent;
                            }
                            ui.close_menu();
                        }
                    });
                    ui.separator();
                    hover_row(ui, theme, ml, mw, |ui| {
                        ui.menu_button("Sort By", |ui| {
                            let (sl, sw) = setup_menu_hover(ui);
                            ui.style_mut().visuals.widgets.active.bg_fill =
                                egui::Color32::TRANSPARENT;
                            for sort_key in ImageSortKey::ALL {
                                hover_row(ui, theme, sl, sw, |ui| {
                                    ui.radio_value(
                                        &mut current_sort.key,
                                        sort_key,
                                        sort_key.label(),
                                    );
                                });
                            }
                            ui.separator();
                            for direction in SortDirection::ALL {
                                hover_row(ui, theme, sl, sw, |ui| {
                                    ui.radio_value(
                                        &mut current_sort.direction,
                                        direction,
                                        direction.label(),
                                    );
                                });
                            }
                            if *current_sort != settings.image_discovery_options.sort_order {
                                ui.separator();
                                hover_row(ui, theme, sl, sw, |ui| {
                                    if ui.button("Reset to Default").clicked() {
                                        *current_sort = settings.image_discovery_options.sort_order;
                                    }
                                });
                            }
                        });
                    });
                    ui.separator();
                    hover_row(ui, theme, ml, mw, |ui| {
                        if ui.button("Rotate Left  Shift+R").clicked() {
                            action = MenuAction::RotateLeft;
                            ui.close_menu();
                        }
                    });
                    hover_row(ui, theme, ml, mw, |ui| {
                        if ui.button("Rotate Right  R").clicked() {
                            action = MenuAction::RotateRight;
                            ui.close_menu();
                        }
                    });
                    ui.separator();
                    hover_row(ui, theme, ml, mw, |ui| {
                        if ui.button("Reset Zoom/Pan").clicked() {
                            action = MenuAction::ResetZoom;
                            ui.close_menu();
                        }
                    });
                    hover_row(ui, theme, ml, mw, |ui| {
                        let label = if is_fullscreen {
                            "Exit Fullscreen  F11"
                        } else {
                            "Fullscreen  F11"
                        };
                        if ui.button(label).clicked() {
                            action = MenuAction::ToggleFullscreen;
                            ui.close_menu();
                        }
                    });
                    ui.separator();
                    hover_row(ui, theme, ml, mw, |ui| {
                        ui.horizontal(|ui| {
                            toggle_switch(ui, &mut settings.show_footer, "Footer  Tab", theme);
                        });
                    });
                    hover_row(ui, theme, ml, mw, |ui| {
                        ui.horizontal(|ui| {
                            toggle_switch(
                                ui,
                                &mut settings.show_metadata_panel,
                                "Metadata Panel  I",
                                theme,
                            );
                        });
                    });
                    hover_row(ui, theme, ml, mw, |ui| {
                        ui.horizontal(|ui| {
                            toggle_switch(ui, &mut settings.show_fps, "FPS Overlay", theme);
                        });
                    });
                    hover_row(ui, theme, ml, mw, |ui| {
                        ui.horizontal(|ui| {
                            toggle_switch(
                                ui,
                                &mut settings.show_cache_overlay,
                                "Cache Overlay",
                                theme,
                            );
                        });
                    });
                });
            }

            if show_help {
                ui.menu_button("Help", |ui| {
                    let (ml, mw) = setup_menu_hover(ui);
                    hover_row(ui, theme, ml, mw, |ui| {
                        if ui.button("Show Logs").clicked() {
                            action = MenuAction::ShowLogs;
                            ui.close_menu();
                        }
                    });
                    hover_row(ui, theme, ml, mw, |ui| {
                        if ui.button("Export debug logs").clicked() {
                            action = MenuAction::ExportDebugLogs;
                            ui.close_menu();
                        }
                    });
                    ui.separator();
                    hover_row(ui, theme, ml, mw, |ui| {
                        if ui.button("About").clicked() {
                            action = MenuAction::ShowAbout;
                            ui.close_menu();
                        }
                    });
                });
            }

            // FPS display (right-aligned, only if space remains after menus)
            if let Some(fps) = fps_text {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let remaining = ui.available_width();
                    let font = egui::FontId::monospace(12.0);
                    let fps_color = egui::Color32::from_gray(220);
                    let fps_w =
                        ui.fonts(|f| f.layout_no_wrap(fps.into(), font, fps_color).size().x);
                    if remaining >= fps_w + 8.0 {
                        ui.label(
                            egui::RichText::new(fps)
                                .monospace()
                                .color(fps_color)
                                .size(12.0),
                        );
                    }
                });
            }
            bar_id
        })
        .inner;
        menu_is_open = egui::menu::BarState::load(ctx, bar_id).is_some();
    });

    (action, menu_is_open)
}

/// The footer action clicked this frame, for the pane at the given index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FooterAction {
    RotateLeft(usize),
    RotateRight(usize),
    CopyImage(usize),
    CopyFilePath(usize),
    CopyFileName(usize),
    Trash(usize),
    BeginEdit(usize),
    EndEdit(usize),
    SelectTool(usize, Tool),
    Undo(usize),
    Redo(usize),
    Save(usize),
}

/// Paint the footer. Returns the action clicked this frame, if any.
pub(crate) fn show_footer(
    ctx: &egui::Context,
    panes: &mut [Pane],
    divider_fraction: f32,
    show_buttons: bool,
    theme: &UiTheme,
) -> Option<FooterAction> {
    let mut action = None;
    egui::TopBottomPanel::bottom("footer").show(ctx, |ui| {
        if panes.len() >= 2 {
            let available = ui.available_rect_before_wrap();
            let divider_w = 4.0;
            let left_w = (available.width() - divider_w) * divider_fraction;
            let right_x = available.min.x + left_w + divider_w;
            let right_w = available.width() - left_w - divider_w;

            let pad = 4.0;
            let left_rect = egui::Rect::from_min_size(
                available.min,
                egui::vec2(left_w - pad, available.height()),
            );
            let right_rect = egui::Rect::from_min_size(
                egui::pos2(right_x + pad, available.min.y),
                egui::vec2(right_w - pad, available.height()),
            );

            let (left, right) = panes.split_at_mut(1);
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                action = paint_pane_footer(ui, &mut left[0], 0, show_buttons, theme);
            });
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                if let Some(clicked) = paint_pane_footer(ui, &mut right[0], 1, show_buttons, theme)
                {
                    action = Some(clicked);
                }
            });

            // Divider line matching the central panel
            let divider_center_x = available.min.x + left_w + divider_w / 2.0;
            ui.painter().vline(
                divider_center_x,
                available.y_range(),
                egui::Stroke::new(divider_w, egui::Color32::from_gray(60)),
            );
        } else {
            ui.horizontal(|ui| {
                if let Some(pane) = panes.first_mut() {
                    action = paint_pane_footer(ui, pane, 0, show_buttons, theme);
                }
            });
        }
    });
    action
}

/// Width reserved for the rotate-left, rotate-right and trash buttons,
/// including the gaps before the counter and between buttons.
const FOOTER_BUTTONS_W: f32 = 88.0;

/// Width of the Edit button added to the normal footer.
const EDIT_BUTTON_W: f32 = 24.0;

/// Width of the Copy button added to the normal footer.
const COPY_BUTTON_W: f32 = 24.0;

/// Width reserved for the editing toolbar (six tools, undo/redo, save, done).
const EDIT_CLUSTER_W: f32 = 268.0;

/// Paint one pane's footer. Returns the action clicked in this pane, if any.
fn paint_pane_footer(
    ui: &mut egui::Ui,
    pane: &mut Pane,
    pane_idx: usize,
    show_buttons: bool,
    theme: &UiTheme,
) -> Option<FooterAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        let Some(path) = pane.image_paths.get(pane.current_index) else {
            return;
        };

        let font = egui::FontId::monospace(13.0);
        let bright = egui::Color32::from_gray(200);
        let dim = egui::Color32::from_gray(160);
        let sep_w = 20.0;

        let index_text = format!("{} / {}", pane.current_index + 1, pane.image_paths.len());
        let filename = path.as_os_str().to_string_lossy();
        let filename = match &pane.dir_path {
            Some(dirpath) => match dirpath.to_str() {
                Some(dirpath) => filename
                    .strip_prefix(dirpath)
                    .unwrap_or(&filename)
                    .trim_start_matches('/')
                    .to_string(),
                None => filename.to_string(),
            },
            None => filename.to_string(),
        };
        let editing = pane.is_editing();
        let resolution = if let Some(session) = pane.edit_session() {
            let size = session.current_view().size();
            Some(format!(
                "{}x{}",
                size.x.round() as u32,
                size.y.round() as u32
            ))
        } else {
            pane.current_texture
                .as_ref()
                .map(|tex| format!("{}x{}", tex.size()[0], tex.size()[1]))
        };
        let file_size = pane
            .current_record
            .as_ref()
            .and_then(|record| record.file_size)
            .map(format_file_size);

        let total = ui.available_width();
        let margin = 16.0;
        let measure = |ui: &egui::Ui, text: &str| -> f32 {
            ui.fonts(|f| f.layout_no_wrap(text.into(), font.clone(), bright).size().x)
        };

        let index_w = measure(ui, &index_text);
        let short_index = format!("{}", pane.current_index + 1);
        let short_index_w = measure(ui, &short_index);
        let filename_w = measure(ui, &filename);
        let res_w = resolution.as_ref().map_or(0.0, |r| measure(ui, r) + sep_w);
        let size_w = file_size.as_ref().map_or(0.0, |s| measure(ui, s) + sep_w);
        let nav_buttons_w = if show_buttons { FOOTER_BUTTONS_W } else { 0.0 };
        let button_w = if editing {
            EDIT_CLUSTER_W
        } else {
            nav_buttons_w + EDIT_BUTTON_W + COPY_BUTTON_W
        };

        let remaining = total - index_w - button_w - margin;
        let show_filename = remaining >= filename_w;
        let show_res = show_filename && remaining >= filename_w + res_w;
        let show_size = show_res && remaining >= filename_w + res_w + size_w;

        if show_filename {
            ui.label(
                egui::RichText::new(&filename)
                    .monospace()
                    .color(bright)
                    .size(13.0),
            );
        }
        if show_res {
            ui.separator();
            ui.label(
                egui::RichText::new(resolution.as_deref().unwrap_or(""))
                    .monospace()
                    .color(dim)
                    .size(13.0),
            );
        }
        if show_size {
            ui.separator();
            ui.label(
                egui::RichText::new(file_size.as_deref().unwrap_or(""))
                    .monospace()
                    .color(dim)
                    .size(13.0),
            );
        }

        if !pane.image_paths.is_empty() {
            let used = ui.min_rect().width();
            let space = total - used - margin;

            if editing {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if space >= short_index_w + button_w {
                        ui.label(
                            egui::RichText::new(&short_index)
                                .monospace()
                                .color(bright)
                                .size(13.0),
                        );
                        ui.add_space(4.0);
                    }
                    if let Some(clicked) = paint_edit_toolbar(ui, pane, pane_idx, theme) {
                        action = Some(clicked);
                    }
                });
            } else {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let counter_w = if space >= index_w + button_w {
                        ui.label(
                            egui::RichText::new(&index_text)
                                .monospace()
                                .color(bright)
                                .size(13.0),
                        );
                        index_w
                    } else if space >= short_index_w + button_w {
                        ui.label(
                            egui::RichText::new(&short_index)
                                .monospace()
                                .color(bright)
                                .size(13.0),
                        );
                        short_index_w
                    } else if space >= index_w {
                        ui.label(
                            egui::RichText::new(&index_text)
                                .monospace()
                                .color(bright)
                                .size(13.0),
                        );
                        return;
                    } else if space >= short_index_w {
                        ui.label(
                            egui::RichText::new(&short_index)
                                .monospace()
                                .color(bright)
                                .size(13.0),
                        );
                        return;
                    } else {
                        return;
                    };
                    if button_w > 0.0 && space - counter_w >= button_w {
                        ui.add_space(4.0);
                        if show_buttons {
                            if trash_button(ui, theme).clicked() {
                                action = Some(FooterAction::Trash(pane_idx));
                            }
                            if rotate_button(ui, theme, true).clicked() {
                                action = Some(FooterAction::RotateRight(pane_idx));
                            }
                            if rotate_button(ui, theme, false).clicked() {
                                action = Some(FooterAction::RotateLeft(pane_idx));
                            }
                        }
                        if edit_button(ui, theme).clicked() {
                            action = Some(FooterAction::BeginEdit(pane_idx));
                        }
                        if let Some(clicked) = copy_button(ui, pane_idx, theme) {
                            action = Some(clicked);
                        }
                    }
                });
            }
        }
    });
    action
}

fn paint_edit_toolbar(
    ui: &mut egui::Ui,
    pane: &mut Pane,
    pane_idx: usize,
    theme: &UiTheme,
) -> Option<FooterAction> {
    let mut action = None;
    let (can_undo, can_redo, dirty, options_open, selection_anchor) = {
        let Some(session) = pane.edit_session() else {
            return None;
        };
        (
            session.can_undo(),
            session.can_redo(),
            session.is_dirty(),
            session.options_open,
            session.options_anchor_screen,
        )
    };

    ui.spacing_mut().item_spacing.x = 2.0;

    if footer_icon_button_ex(
        ui,
        theme,
        "✔",
        egui::FontId::proportional(15.0),
        egui::vec2(20.0, 18.0),
        0.0,
        "Finish editing",
        false,
        true,
    )
    .clicked()
    {
        action = Some(FooterAction::EndEdit(pane_idx));
    }
    if footer_icon_button_ex(
        ui,
        theme,
        "💾",
        egui::FontId::proportional(14.0),
        egui::vec2(20.0, 18.0),
        0.0,
        if dirty {
            "Save (Ctrl/Cmd+S) — unsaved changes"
        } else {
            "Save (Ctrl/Cmd+S)"
        },
        dirty,
        true,
    )
    .clicked()
    {
        action = Some(FooterAction::Save(pane_idx));
    }
    if footer_icon_button_ex(
        ui,
        theme,
        "⟳",
        egui::FontId::proportional(15.0),
        egui::vec2(20.0, 18.0),
        0.0,
        "Redo (Ctrl/Cmd+Shift+Z)",
        false,
        can_redo,
    )
    .clicked()
        && can_redo
    {
        action = Some(FooterAction::Redo(pane_idx));
    }
    if footer_icon_button_ex(
        ui,
        theme,
        "⟲",
        egui::FontId::proportional(15.0),
        egui::vec2(20.0, 18.0),
        0.0,
        "Undo (Ctrl/Cmd+Z)",
        false,
        can_undo,
    )
    .clicked()
        && can_undo
    {
        action = Some(FooterAction::Undo(pane_idx));
    }
    let mut tool_anchor = None;
    for tool in Tool::ALL.iter().rev() {
        let selected = {
            pane.edit_session()
                .is_some_and(|session| session.tool == *tool)
        };
        let tooltip = match (tool.has_options(), selected && options_open) {
            (false, _) => tool.label().to_string(),
            (true, true) => format!("{} (click again to hide options)", tool.label()),
            (true, false) => format!("{} (click to configure)", tool.label()),
        };
        let response = if *tool == Tool::Mosaic {
            // 马赛克用灰白棋盘格表达“像素块”，比单色字符更直观。
            let response = footer_icon_button_ex(
                ui,
                theme,
                "",
                egui::FontId::proportional(15.0),
                egui::vec2(20.0, 18.0),
                0.0,
                &tooltip,
                selected,
                true,
            );
            paint_mosaic_icon(ui, response.rect, response.hovered() || selected);
            response
        } else {
            footer_icon_button_ex(
                ui,
                theme,
                tool.glyph(),
                egui::FontId::proportional(15.0),
                egui::vec2(20.0, 18.0),
                0.0,
                &tooltip,
                selected,
                true,
            )
        };
        if selected {
            tool_anchor = Some(response.rect);
        }
        if response.clicked() {
            action = Some(FooterAction::SelectTool(pane_idx, *tool));
        }
    }

    if options_open {
        // 选中已有标记时，配置浮框锚定在标记上方；否则锚定在工具按钮上方。
        let anchor = selection_anchor.or(tool_anchor);
        if let (Some(session), Some(anchor)) = (pane.edit_session_mut(), anchor) {
            draw_edit_options(ui.ctx(), pane_idx, session, theme, anchor);
        }
    }

    action
}

fn draw_edit_options(
    ctx: &egui::Context,
    pane_idx: usize,
    session: &mut editor::EditSession,
    theme: &UiTheme,
    anchor: egui::Rect,
) {
    let before = session.options.clone();
    let selected = session.selected_tool();
    let tool = selected.unwrap_or(session.tool);
    let source_size = session.source_size;
    if tool == Tool::None || tool == Tool::Crop {
        return;
    }

    egui::Area::new(egui::Id::new(("edit_options", pane_idx)))
        .fixed_pos(egui::pos2(anchor.center().x, anchor.top() - 6.0))
        .pivot(egui::Align2::CENTER_BOTTOM)
        .constrain(true)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::default()
                .fill(theme.card_bg)
                .stroke(egui::Stroke::new(1.0_f32, theme.card_stroke))
                .corner_radius(8.0)
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.set_width(230.0);
                    ui.horizontal(|ui| {
                        ui.strong(tool.label());
                        if selected.is_some() {
                            ui.weak("· selected");
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("✖").clicked() {
                                session.options_open = false;
                            }
                        });
                    });
                    ui.separator();
                    match tool {
                        Tool::Arrow => {
                            size_row(
                                ui,
                                "Size",
                                &mut session.options.arrow_size,
                                editor::STROKE_SCALE_RANGE,
                                editor::STROKE_BASE,
                                source_size,
                            );
                            color_row(ui, "Color", &mut session.options.arrow_color);
                        }
                        Tool::Mosaic => {
                            size_row(
                                ui,
                                "Size",
                                &mut session.options.mosaic_size,
                                editor::MOSAIC_SCALE_RANGE,
                                editor::MOSAIC_BASE,
                                source_size,
                            );
                            blur_row(ui, &mut session.options.mosaic_blur);
                        }
                        Tool::Text => {
                            text_size_row(ui, &mut session.options.text_size, source_size);
                            font_row(ui, &mut session.options.text_font, theme);
                            color_row(ui, "Color", &mut session.options.text_color);
                        }
                        Tool::Shape => {
                            ui.horizontal(|ui| {
                                ui.label("Shape");
                                for kind in ShapeKind::ALL {
                                    if ui
                                        .selectable_label(
                                            session.options.shape_kind == kind,
                                            kind.label(),
                                        )
                                        .clicked()
                                    {
                                        session.options.shape_kind = kind;
                                    }
                                }
                            });
                            size_row(
                                ui,
                                "Width",
                                &mut session.options.shape_width,
                                editor::SHAPE_SCALE_RANGE,
                                editor::SHAPE_BASE,
                                source_size,
                            );
                            ui.checkbox(&mut session.options.shape_filled, "Filled");
                            color_row(ui, "Color", &mut session.options.shape_color);
                        }
                        Tool::Pen => {
                            size_row(
                                ui,
                                "Size",
                                &mut session.options.pen_size,
                                editor::STROKE_SCALE_RANGE,
                                editor::STROKE_BASE,
                                source_size,
                            );
                            color_row(ui, "Color", &mut session.options.pen_color);
                        }
                        Tool::None | Tool::Crop => {}
                    }
                });
        });

    if session.options != before {
        session.apply_options_to_selected();
    }
    // 松开鼠标即结束一次连续修改，下一次调整会生成新的撤销记录。
    if ctx.input(|i| i.pointer.any_released()) {
        session.end_coalesce();
    }
}

fn size_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut SizeValue,
    range: (f32, f32),
    base: f32,
    source_size: egui::Vec2,
) {
    let mut multiplier = value.0.clamp(range.0, range.1);
    let changed = ui
        .horizontal(|ui| {
            ui.label(label);
            let response = ui.add(
                egui::Slider::new(&mut multiplier, range.0..=range.1)
                    .show_value(false)
                    .trailing_fill(true),
            );
            let px = (source_size.x.min(source_size.y).max(1.0) * base * multiplier)
                .round()
                .max(1.0);
            ui.monospace(format!("{px} px"));
            response.changed()
        })
        .inner;
    if changed && *value != SizeValue::new(multiplier) {
        *value = SizeValue::new(multiplier);
    }
}

fn text_size_row(ui: &mut egui::Ui, value: &mut f32, source_size: egui::Vec2) {
    let min = 8.0_f32;
    let max = (source_size.x.min(source_size.y) * 0.5)
        .clamp(48.0, 600.0)
        .max(*value);
    let mut size = (*value).clamp(min, max);
    let changed = ui
        .horizontal(|ui| {
            ui.label("Size");
            ui.add(
                egui::Slider::new(&mut size, min..=max)
                    .suffix(" px")
                    .trailing_fill(true),
            )
            .changed()
        })
        .inner;
    if changed {
        *value = size;
    }
}

fn blur_row(ui: &mut egui::Ui, value: &mut f32) {
    let mut blur = value.clamp(0.0, 1.0);
    let changed = ui
        .horizontal(|ui| {
            ui.label("Blur");
            let response = ui.add(
                egui::Slider::new(&mut blur, 0.0..=1.0)
                    .show_value(false)
                    .trailing_fill(true),
            );
            ui.monospace(format!("{}%", (blur * 100.0).round() as i32));
            response.changed()
        })
        .inner;
    if changed {
        *value = blur;
    }
}

fn font_row(ui: &mut egui::Ui, value: &mut TextFont, theme: &UiTheme) {
    ui.horizontal(|ui| {
        ui.label("Font");
        for font in TextFont::ALL {
            let selected = *value == font;
            let response = ui.selectable_label(selected, font.label());
            if response.clicked() {
                *value = font;
            }
            if selected {
                ui.painter().rect_stroke(
                    response.rect,
                    4.0,
                    egui::Stroke::new(1.0_f32, theme.accent),
                    egui::StrokeKind::Inside,
                );
            }
        }
    });
}

fn color_row(ui: &mut egui::Ui, label: &str, color: &mut [u8; 4]) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.color_edit_button_srgba_unmultiplied(color);
    });
}

/// The footer's Move to Trash button: a wastebasket glyph from egui's
/// bundled emoji font, dim at rest and accent on hover like every other
/// control.
pub(crate) fn trash_button(ui: &mut egui::Ui, theme: &UiTheme) -> egui::Response {
    let shortcut = if cfg!(target_os = "macos") {
        "Del / Cmd+Backspace"
    } else {
        "Del"
    };
    footer_icon_button(
        ui,
        theme,
        "🗑",
        egui::FontId::proportional(15.0),
        egui::vec2(20.0, 18.0),
        0.0,
        format!("Move to Trash ({shortcut})"),
    )
}

/// A rotate button; `clockwise` picks the glyph and its shortcut hint.
fn rotate_button(ui: &mut egui::Ui, theme: &UiTheme, clockwise: bool) -> egui::Response {
    // The open-circle arrows open at the top. Rotating them 180 degrees puts
    // the opening at the bottom without changing their direction.
    let (glyph, shortcut) = if clockwise {
        ("↻", "R")
    } else {
        ("↺", "Shift+R")
    };
    footer_icon_button(
        ui,
        theme,
        glyph,
        egui::FontId::proportional(15.0),
        egui::vec2(20.0, 18.0),
        std::f32::consts::PI,
        format!(
            "Rotate {} ({shortcut})",
            if clockwise { "right" } else { "left" }
        ),
    )
}

fn edit_button(ui: &mut egui::Ui, theme: &UiTheme) -> egui::Response {
    footer_icon_button_ex(
        ui,
        theme,
        "✏",
        egui::FontId::proportional(15.0),
        egui::vec2(20.0, 18.0),
        0.0,
        "Edit image",
        false,
        true,
    )
}

/// 复制图片按钮：左键直接复制图片，右键在按钮上方展开复制菜单。
fn copy_button(ui: &mut egui::Ui, pane_idx: usize, theme: &UiTheme) -> Option<FooterAction> {
    let popup_id = egui::Id::new(("copy_menu", pane_idx));
    let response = footer_icon_button_ex(
        ui,
        theme,
        "📋",
        egui::FontId::proportional(14.0),
        egui::vec2(20.0, 18.0),
        0.0,
        "Copy image (Ctrl/Cmd+C) · right-click for more",
        false,
        true,
    );

    if response.clicked() {
        ui.memory_mut(|memory| memory.close_popup());
        return Some(FooterAction::CopyImage(pane_idx));
    }
    if response.secondary_clicked() {
        ui.memory_mut(|memory| memory.toggle_popup(popup_id));
    }

    egui::popup::popup_above_or_below_widget(
        ui,
        popup_id,
        &response,
        egui::AboveOrBelow::Above,
        egui::popup::PopupCloseBehavior::CloseOnClick,
        |ui| {
            ui.set_min_width(150.0);
            let (ml, mw) = setup_menu_hover(ui);
            let mut action = None;
            hover_row(ui, theme, ml, mw, |ui| {
                if ui.button("Copy Image  Ctrl+C").clicked() {
                    action = Some(FooterAction::CopyImage(pane_idx));
                }
            });
            hover_row(ui, theme, ml, mw, |ui| {
                if ui.button("Copy File Path").clicked() {
                    action = Some(FooterAction::CopyFilePath(pane_idx));
                }
            });
            hover_row(ui, theme, ml, mw, |ui| {
                if ui.button("Copy File Name").clicked() {
                    action = Some(FooterAction::CopyFileName(pane_idx));
                }
            });
            if action.is_some() {
                ui.memory_mut(|memory| memory.close_popup());
            }
            action
        },
    )
    .flatten()
}

/// 在工具按钮中央绘制 4×4 灰白棋盘格。
fn paint_mosaic_icon(ui: &egui::Ui, rect: egui::Rect, highlighted: bool) {
    const TILES: i32 = 4;
    const TILE: f32 = 3.0;
    let side = TILES as f32 * TILE;
    let min = rect.center() - egui::vec2(side * 0.5, side * 0.5);
    let light = if highlighted {
        egui::Color32::from_gray(255)
    } else {
        egui::Color32::from_gray(225)
    };
    let dark = if highlighted {
        egui::Color32::from_gray(165)
    } else {
        egui::Color32::from_gray(105)
    };
    for y in 0..TILES {
        for x in 0..TILES {
            let color = if (x + y) % 2 == 0 { light } else { dark };
            let tile = egui::Rect::from_min_size(
                min + egui::vec2(x as f32 * TILE, y as f32 * TILE),
                egui::vec2(TILE, TILE),
            );
            ui.painter().rect_filled(tile, 0.0, color);
        }
    }
}

fn footer_icon_button(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    glyph: &str,
    font: egui::FontId,
    size: egui::Vec2,
    angle: f32,
    tooltip: String,
) -> egui::Response {
    footer_icon_button_ex(ui, theme, glyph, font, size, angle, &tooltip, false, true)
}

#[allow(clippy::too_many_arguments)]
fn footer_icon_button_ex(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    glyph: &str,
    font: egui::FontId,
    size: egui::Vec2,
    angle: f32,
    tooltip: &str,
    active: bool,
    enabled: bool,
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    if active {
        ui.painter()
            .rect_filled(rect, 4.0, theme.accent.gamma_multiply(0.22));
    }
    let color = if !enabled {
        egui::Color32::from_gray(90)
    } else if response.hovered() || active {
        theme.accent
    } else {
        egui::Color32::from_gray(160)
    };
    if angle == 0.0 {
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            glyph,
            font,
            color,
        );
    } else {
        let galley = ui.fonts(|f| f.layout_no_wrap(glyph.to_owned(), font, color));
        let pivot = rect.center() + galley.size() * 0.5;
        ui.painter().add(egui::Shape::Text(egui::epaint::TextShape {
            pos: pivot,
            galley,
            underline: egui::Stroke::NONE,
            fallback_color: color,
            override_text_color: Some(color),
            opacity_factor: 1.0,
            angle,
        }));
    }
    response.on_hover_text(tooltip)
}

pub(crate) fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[derive(PartialEq)]
pub(crate) enum MenuAction {
    None,
    OpenFolder(usize),
    OpenFile(usize),
    Close,
    Quit,
    SetSinglePane,
    SetDualPane,
    SetDualPaneIndependent,
    RotateLeft,
    RotateRight,
    ResetZoom,
    ToggleFullscreen,
    ShowAbout,
    ShowSettings,
    ShowLogs,
    ExportDebugLogs,
    MoveToTrash,
    CopyImage,
    CopyFilePath,
    CopyFileName,
}

#[cfg(test)]
mod tests {
    use eframe::egui;

    /// 工具栏和底栏上出现的每个字形都必须在内置字体里有覆盖，
    /// 否则用户会看到方框。
    #[test]
    fn footer_and_tool_glyphs_are_available() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let font = egui::FontId::proportional(15.0);
        let mut glyphs: Vec<&str> = crate::editor::Tool::ALL
            .iter()
            .map(|tool| tool.glyph())
            .collect();
        glyphs.extend([
            crate::editor::Tool::None.glyph(),
            "✔",
            "💾",
            "⟲",
            "⟳",
            "✖",
            "🗑",
            "↻",
            "↺",
            "✏",
            "📋",
            "⚠",
            "…",
        ]);
        ctx.fonts(|fonts| {
            for glyph in glyphs {
                assert!(
                    fonts.has_glyphs(&font, glyph),
                    "内置字体缺少字形 {glyph}，会显示成方框"
                );
            }
        });
    }

    #[test]
    fn tool_options_popup_sits_above_the_tool_button() {
        use std::path::PathBuf;
        use std::sync::Arc;

        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "test",
            egui::ColorImage {
                size: [1, 1],
                pixels: vec![egui::Color32::BLACK],
            },
            egui::TextureOptions::NEAREST,
        );
        let mut session = crate::editor::EditSession::new(
            PathBuf::from("test.png"),
            Arc::new(image::RgbaImage::new(100, 100)),
            texture,
            crate::editor::EditorSettings::default(),
            (0, None),
        );
        session.tool = crate::editor::Tool::Arrow;
        let theme = crate::theme::UiTheme::teal_dark();
        let anchor =
            egui::Rect::from_min_size(egui::pos2(900.0, 700.0), egui::vec2(20.0, 18.0));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 760.0),
            )),
            ..Default::default()
        };
        // 第一帧只做尺寸测量，第二帧才是稳定位置。
        for _ in 0..2 {
            let _ = ctx.run(input.clone(), |ctx| {
                super::draw_edit_options(ctx, 0, &mut session, &theme, anchor);
            });
        }

        let rect = ctx
            .memory(|memory| memory.area_rect(egui::Id::new(("edit_options", 0))))
            .expect("工具配置浮框应已布局");
        assert!(
            (rect.center().x - anchor.center().x).abs() < 0.5,
            "浮框未水平居中对齐按钮: {rect:?} vs {anchor:?}"
        );
        assert!(
            rect.bottom() <= anchor.top(),
            "浮框应完全位于按钮上方: {rect:?} vs {anchor:?}"
        );
        assert!(
            (anchor.top() - rect.bottom() - 6.0).abs() < 0.5,
            "浮框与按钮间距应为 6px: {rect:?} vs {anchor:?}"
        );
        assert!(rect.top() >= 0.0, "浮框超出屏幕顶部: {rect:?}");
    }

    #[test]
    fn copy_menu_sits_above_the_copy_button() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let theme = crate::theme::UiTheme::teal_dark();
        let popup_id = egui::Id::new(("copy_menu", 0));
        ctx.memory_mut(|memory| memory.open_popup(popup_id));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 760.0),
            )),
            ..Default::default()
        };
        for _ in 0..2 {
            let _ = ctx.run(input.clone(), |ctx| {
                egui::Area::new(egui::Id::new("copy_anchor"))
                    .fixed_pos(egui::pos2(900.0, 700.0))
                    .show(ctx, |ui| {
                        let _ = super::copy_button(ui, 0, &theme);
                    });
            });
        }

        let rect = ctx
            .memory(|memory| memory.area_rect(popup_id))
            .expect("复制菜单应已布局");
        assert!(rect.bottom() <= 700.5, "复制菜单应位于按钮上方: {rect:?}");
        assert!(rect.top() >= 0.0, "复制菜单超出屏幕顶部: {rect:?}");
        assert!(
            rect.left() >= 0.0 && rect.right() <= 1200.0,
            "复制菜单超出屏幕: {rect:?}"
        );
    }
}
