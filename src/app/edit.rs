//! App 层编辑编排：进入/退出编辑、保存提示、后台保存和导航守卫。

use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui;

use crate::editor::save::{self, SaveJob, SAVE_EXTENSIONS};
use crate::editor::Tool;

use super::{App, DualPaneMode};

/// 一次延迟执行的导航/打开/关闭动作。
#[derive(Clone, Debug)]
pub(crate) enum DeferredAction {
    Navigate(isize),
    Home,
    End,
    Jump { index: usize, pane: Option<usize> },
    OpenFile(usize),
    OpenFolder(usize),
    OpenPath { path: PathBuf, pane: usize },
    CloseImages,
    Quit,
    Trash { pane: Option<usize> },
    Layout(LayoutAction),
    BeginEdit(usize),
    ExitEdit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LayoutAction {
    Single,
    Synced,
    Independent,
}

/// 保存完成后做什么。
#[derive(Clone, Debug)]
pub(crate) enum SaveIntent {
    /// 显式点击保存：覆盖后继续编辑；另存为后打开新文件。
    KeepEditing,
    /// 退出编辑：覆盖后重新加载原图；另存为后打开新文件。
    ExitEdit,
    /// 未保存提示触发的保存：保存完成后继续原动作。
    Then(DeferredAction),
}

pub(crate) struct SavePrompt {
    pub title: String,
    pub pane_idx: usize,
    pub intent: SaveIntent,
    pub error: Option<String>,
}

pub(crate) struct ActiveSave {
    pub pane_idx: usize,
    pub save_as: bool,
    pub intent: SaveIntent,
    pub job: SaveJob,
}

#[derive(Default)]
pub(crate) struct EditState {
    pub prompt: Option<SavePrompt>,
    pub save_job: Option<ActiveSave>,
}

enum PromptChoice {
    Overwrite,
    SaveAs,
    Discard,
    Cancel,
}

impl App {
    pub(crate) fn active_edit_pane(&self) -> Option<usize> {
        self.panes.iter().position(|pane| pane.is_editing())
    }

    pub(crate) fn edit_text_active(&self) -> bool {
        self.panes.iter().any(|pane| pane.has_edit_text_input())
    }

    pub(crate) fn edit_busy(&self) -> bool {
        self.edit_state.prompt.is_some() || self.edit_state.save_job.is_some()
    }

    fn pane_file_name(&self, pane_idx: usize) -> String {
        self.panes
            .get(pane_idx)
            .and_then(|pane| pane.edit_session())
            .and_then(|session| session.path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "this image".to_string())
    }

    fn save_title(&self, pane_idx: usize, intent: &SaveIntent) -> String {
        let name = self.pane_file_name(pane_idx);
        match intent {
            SaveIntent::KeepEditing => format!("Save {name}"),
            _ => format!("Save changes to {name}?"),
        }
    }

    /// 所有会切换图片/关闭/重载列表的动作先走这里。
    pub(super) fn guard_edit(&mut self, action: DeferredAction, ctx: &egui::Context) -> bool {
        if let Some(pane_idx) = self.active_edit_pane() {
            if let Some(session) = self.panes[pane_idx].edit_session_mut() {
                session.commit_text_draft();
            }
            if self.panes[pane_idx].edit_is_dirty() {
                let title = self.save_title(pane_idx, &SaveIntent::Then(action.clone()));
                self.edit_state.prompt = Some(SavePrompt {
                    title,
                    pane_idx,
                    intent: SaveIntent::Then(action),
                    error: None,
                });
                ctx.request_repaint();
                return false;
            }
            self.panes[pane_idx].finish_edit(ctx, false);
        }
        self.execute_deferred(action, ctx);
        true
    }

    pub(super) fn execute_deferred(&mut self, action: DeferredAction, ctx: &egui::Context) {
        match action {
            DeferredAction::Navigate(dir) => {
                self.step_navigation(dir, ctx);
            }
            DeferredAction::Home => {
                let use_selection = self.is_independent();
                for pane in &mut self.panes {
                    if !use_selection || pane.selected {
                        pane.jump_to(0, ctx);
                    }
                }
                self.perf.record_image_load();
            }
            DeferredAction::End => {
                let use_selection = self.is_independent();
                for pane in &mut self.panes {
                    if !use_selection || pane.selected {
                        let last = pane.image_paths.len().saturating_sub(1);
                        pane.jump_to(last, ctx);
                    }
                }
                self.perf.record_image_load();
            }
            DeferredAction::Jump { index, pane } => match pane {
                Some(idx) => {
                    if let Some(pane) = self.panes.get_mut(idx) {
                        pane.jump_to(index, ctx);
                    }
                }
                None => {
                    for pane in &mut self.panes {
                        pane.jump_to(index, ctx);
                    }
                }
            },
            DeferredAction::OpenFile(idx) => self.open_file_dialog(idx, ctx),
            DeferredAction::OpenFolder(idx) => self.open_folder_dialog(idx, ctx),
            DeferredAction::OpenPath { path, pane } => {
                let options = self.current_discovery_options();
                if let Some(pane) = self.panes.get_mut(pane) {
                    pane.open_path(&path, ctx, options);
                    ctx.request_repaint();
                }
            }
            DeferredAction::CloseImages => self.close_images(),
            DeferredAction::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            DeferredAction::Trash { pane } => match pane {
                Some(idx) => self.trash_pane_image(idx, ctx),
                None => self.trash_current_images(ctx),
            },
            DeferredAction::Layout(layout) => match layout {
                LayoutAction::Single => self.set_single_pane(),
                LayoutAction::Synced => {
                    self.set_dual_pane(ctx);
                    self.dual_pane_mode = DualPaneMode::Synced;
                }
                LayoutAction::Independent => {
                    self.set_dual_pane(ctx);
                    self.dual_pane_mode = DualPaneMode::Independent;
                }
            },
            DeferredAction::BeginEdit(idx) => self.begin_edit_pane(idx, ctx),
            DeferredAction::ExitEdit => {
                if let Some(idx) = self.active_edit_pane() {
                    self.panes[idx].finish_edit(ctx, false);
                }
            }
        }
        ctx.request_repaint();
    }

    pub(super) fn begin_edit_pane(&mut self, pane_idx: usize, ctx: &egui::Context) {
        if pane_idx >= self.panes.len() || self.panes[pane_idx].is_editing() {
            return;
        }
        if let Some(other) = self.active_edit_pane() {
            if other != pane_idx {
                self.guard_edit(DeferredAction::BeginEdit(pane_idx), ctx);
                return;
            }
        }
        let options = self.settings.editor.clone();
        match self.panes[pane_idx].begin_edit(ctx, options) {
            Ok(()) => {
                if !self.settings.show_footer {
                    self.settings.show_footer = true;
                    self.settings.save();
                }
                ctx.request_repaint();
            }
            Err(error) => self.show_toast(error, true),
        }
    }

    pub(super) fn finish_edit_pane(&mut self, pane_idx: usize, ctx: &egui::Context) {
        if let Some(pane) = self.panes.get_mut(pane_idx) {
            pane.finish_edit(ctx, false);
        }
    }

    pub(super) fn edit_undo(&mut self, pane_idx: usize, ctx: &egui::Context) {
        let Some(pane) = self.panes.get_mut(pane_idx) else {
            return;
        };
        let change = pane.edit_session_mut().map(|session| session.undo());
        if let Some(change) = change {
            if change.view_changed {
                pane.zoom = 1.0;
                pane.pan = egui::Vec2::ZERO;
            }
            if change.changed {
                ctx.request_repaint();
            }
        }
    }

    pub(super) fn edit_redo(&mut self, pane_idx: usize, ctx: &egui::Context) {
        let Some(pane) = self.panes.get_mut(pane_idx) else {
            return;
        };
        let change = pane.edit_session_mut().map(|session| session.redo());
        if let Some(change) = change {
            if change.view_changed {
                pane.zoom = 1.0;
                pane.pan = egui::Vec2::ZERO;
            }
            if change.changed {
                ctx.request_repaint();
            }
        }
    }

    /// 删除编辑会话里选中的标记。返回是否真的删除了。
    pub(super) fn edit_delete_selected(&mut self, pane_idx: usize, ctx: &egui::Context) -> bool {
        let Some(pane) = self.panes.get_mut(pane_idx) else {
            return false;
        };
        let deleted = pane
            .edit_session_mut()
            .is_some_and(|session| session.delete_selected());
        if deleted {
            ctx.request_repaint();
        }
        deleted
    }

    pub(super) fn select_edit_tool(&mut self, pane_idx: usize, tool: Tool, ctx: &egui::Context) {
        if let Some(session) = self
            .panes
            .get_mut(pane_idx)
            .and_then(|pane| pane.edit_session_mut())
        {
            session.commit_text_draft();
            session.activate_tool(tool);
            ctx.request_repaint();
        }
    }

    pub(super) fn sync_editor_settings(&mut self) {
        let options = self
            .panes
            .iter()
            .find_map(|pane| pane.edit_session().map(|session| session.options.clone()));
        if let Some(options) = options {
            if options != self.settings.editor {
                self.settings.editor = options;
                self.settings.save();
            }
        }
    }

    pub(super) fn request_save_prompt(
        &mut self,
        pane_idx: usize,
        intent: SaveIntent,
        ctx: &egui::Context,
    ) {
        if self.edit_state.save_job.is_some() {
            self.show_toast("Saving, please wait".to_string(), false);
            return;
        }
        if let Some(session) = self
            .panes
            .get_mut(pane_idx)
            .and_then(|pane| pane.edit_session_mut())
        {
            session.commit_text_draft();
        }
        let Some(pane) = self.panes.get(pane_idx) else {
            return;
        };
        let Some(session) = pane.edit_session() else {
            return;
        };
        let dirty = session.is_dirty();
        if !dirty {
            match intent {
                SaveIntent::KeepEditing => {
                    self.show_toast("No changes to save".to_string(), false);
                }
                SaveIntent::ExitEdit => {
                    self.panes[pane_idx].finish_edit(ctx, false);
                }
                SaveIntent::Then(action) => {
                    self.panes[pane_idx].finish_edit(ctx, false);
                    self.execute_deferred(action, ctx);
                }
            }
            return;
        }
        let title = self.save_title(pane_idx, &intent);
        self.edit_state.prompt = Some(SavePrompt {
            title,
            pane_idx,
            intent,
            error: None,
        });
        ctx.request_repaint();
    }

    fn start_save(
        &mut self,
        pane_idx: usize,
        mut path: PathBuf,
        intent: SaveIntent,
        ctx: &egui::Context,
    ) {
        let Some(pane) = self.panes.get(pane_idx) else {
            return;
        };
        let Some(session) = pane.edit_session() else {
            return;
        };

        if path.extension().is_none() {
            let ext = session
                .path
                .extension()
                .and_then(|ext| ext.to_str())
                .filter(|ext| {
                    SAVE_EXTENSIONS
                        .iter()
                        .any(|supported| ext.eq_ignore_ascii_case(supported))
                })
                .unwrap_or("png")
                .to_string();
            path.set_extension(ext);
        }

        let overwrite = path == session.path;
        let save_as = !overwrite;

        if !save::can_encode(&path) {
            self.set_save_error(
                pane_idx,
                intent,
                format!(
                    "Cannot save as .{}",
                    path.extension()
                        .and_then(|ext| ext.to_str())
                        .unwrap_or("unknown")
                ),
            );
            return;
        }

        if overwrite {
            let current = std::fs::metadata(&session.path)
                .map(|m| (m.len(), m.modified().ok()))
                .ok();
            if current != Some(session.opened_stamp) {
                self.set_save_error(
                    pane_idx,
                    intent,
                    "The file changed on disk. Use Save As to keep the external version."
                        .to_string(),
                );
                return;
            }
        }

        let source = session.source.clone();
        let ops = session.active_ops_owned();
        let view = session.current_view();

        match save::spawn(source, ops, view, path.clone()) {
            Ok(job) => {
                self.edit_state.prompt = None;
                self.edit_state.save_job = Some(ActiveSave {
                    pane_idx,
                    save_as,
                    intent,
                    job,
                });
                ctx.request_repaint();
            }
            Err(error) => self.set_save_error(pane_idx, intent, error),
        }
    }

    fn set_save_error(&mut self, pane_idx: usize, intent: SaveIntent, error: String) {
        if matches!(intent, SaveIntent::KeepEditing) {
            self.show_toast(format!("Save failed: {error}"), true);
            return;
        }
        let title = self.save_title(pane_idx, &intent);
        self.edit_state.prompt = Some(SavePrompt {
            title,
            pane_idx,
            intent,
            error: Some(error),
        });
    }

    pub(super) fn poll_edit_jobs(&mut self, ctx: &egui::Context) {
        let Some(active) = &self.edit_state.save_job else {
            return;
        };
        let Some(result) = active.job.try_finish() else {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        };
        let active = self
            .edit_state
            .save_job
            .take()
            .expect("checked save job above");
        let pane_idx = active.pane_idx;
        let save_as = active.save_as;
        let intent = active.intent;

        match result {
            Ok(saved) => {
                let name = saved
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| saved.path.display().to_string());
                if !save_as {
                    if let Some(session) = self
                        .panes
                        .get_mut(pane_idx)
                        .and_then(|pane| pane.edit_session_mut())
                    {
                        session.mark_saved();
                        session.saved_overwrite = true;
                        session.opened_stamp = std::fs::metadata(&saved.path)
                            .map(|m| (m.len(), m.modified().ok()))
                            .unwrap_or((saved.file_size, None));
                    }
                }

                let detail = if saved.file_size >= 1024 * 1024 {
                    format!("{:.1} MB", saved.file_size as f64 / (1024.0 * 1024.0))
                } else {
                    format!("{:.1} KB", saved.file_size as f64 / 1024.0)
                };
                let toast = format!("Saved {name} ({}x{}, {detail})", saved.width, saved.height);

                match intent {
                    SaveIntent::KeepEditing => {
                        if save_as {
                            self.finish_edit_pane(pane_idx, ctx);
                            self.open_saved_path(&saved.path, pane_idx, ctx);
                        }
                        self.show_toast(toast, false);
                    }
                    SaveIntent::ExitEdit => {
                        if let Some(pane) = self.panes.get_mut(pane_idx) {
                            pane.finish_edit(ctx, !save_as);
                        }
                        if save_as {
                            self.open_saved_path(&saved.path, pane_idx, ctx);
                        }
                        self.show_toast(toast, false);
                    }
                    SaveIntent::Then(action) => {
                        if let Some(pane) = self.panes.get_mut(pane_idx) {
                            pane.finish_edit(ctx, !save_as);
                        }
                        self.execute_deferred(action, ctx);
                        self.show_toast(toast, false);
                    }
                }
            }
            Err(error) => {
                if matches!(intent, SaveIntent::KeepEditing) {
                    self.show_toast(format!("Save failed: {error}"), true);
                } else {
                    let title = self.save_title(pane_idx, &intent);
                    self.edit_state.prompt = Some(SavePrompt {
                        title,
                        pane_idx,
                        intent,
                        error: Some(error),
                    });
                }
            }
        }
        ctx.request_repaint();
    }

    fn open_saved_path(&mut self, path: &Path, pane_idx: usize, ctx: &egui::Context) {
        let options = self.current_discovery_options();
        if let Some(pane) = self.panes.get_mut(pane_idx) {
            pane.open_path(path, ctx, options);
        }
        ctx.request_repaint();
    }

    pub(super) fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if self.edit_state.save_job.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.show_toast("Saving, please wait".to_string(), false);
            return;
        }
        if let Some(pane_idx) = self.active_edit_pane() {
            if self.panes[pane_idx].edit_is_dirty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                if self.edit_state.prompt.is_none() {
                    self.request_save_prompt(pane_idx, SaveIntent::Then(DeferredAction::Quit), ctx);
                }
            }
        }
    }

    pub(super) fn show_save_prompt(&mut self, ctx: &egui::Context) {
        let Some(prompt) = self.edit_state.prompt.as_ref() else {
            return;
        };
        let pane_idx = prompt.pane_idx;
        let intent = prompt.intent.clone();
        let title = prompt.title.clone();
        let error = prompt.error.clone();
        let Some(session) = self
            .panes
            .get(pane_idx)
            .and_then(|pane| pane.edit_session())
        else {
            self.edit_state.prompt = None;
            return;
        };
        let path = session.path.clone();
        let can_overwrite = save::can_encode(&path);
        let keep_editing = matches!(intent, SaveIntent::KeepEditing);

        let mut choice = ctx
            .input(|i| i.key_pressed(egui::Key::Escape))
            .then_some(PromptChoice::Cancel);
        let screen = ctx.screen_rect();

        egui::Area::new(egui::Id::new("edit_save_backdrop"))
            .fixed_pos(screen.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let response = ui.allocate_response(screen.size(), egui::Sense::click());
                ui.painter()
                    .rect_filled(screen, 0.0, egui::Color32::from_black_alpha(150));
                if response.clicked() {
                    choice = Some(PromptChoice::Cancel);
                }
            });

        egui::Area::new(egui::Id::new("edit_save_modal"))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::default()
                    .fill(self.theme.card_bg)
                    .stroke(egui::Stroke::new(1.0_f32, self.theme.card_stroke))
                    .corner_radius(8.0)
                    .inner_margin(20.0)
                    .show(ui, |ui| {
                        ui.set_width(400.0);
                        ui.label(
                            egui::RichText::new(&title)
                                .size(16.0)
                                .color(self.theme.heading),
                        );
                        if let Some(error) = &error {
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(error)
                                    .color(egui::Color32::from_rgb(230, 120, 120)),
                            );
                        }
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new("Metadata (EXIF/ICC) will not be preserved.")
                                .small()
                                .color(self.theme.muted),
                        );
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(can_overwrite, egui::Button::new("Overwrite original"))
                                .clicked()
                            {
                                choice = Some(PromptChoice::Overwrite);
                            }
                            if ui.button("Save as...").clicked() {
                                choice = Some(PromptChoice::SaveAs);
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if !keep_editing && ui.button("Don't save").clicked() {
                                choice = Some(PromptChoice::Discard);
                            }
                            if ui.button("Cancel").clicked() {
                                choice = Some(PromptChoice::Cancel);
                            }
                        });
                    });
            });

        match choice {
            Some(PromptChoice::Overwrite) => {
                self.start_save(pane_idx, path, intent, ctx);
            }
            Some(PromptChoice::SaveAs) => {
                let default_name = save::default_save_name(&path);
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name(default_name)
                    .add_filter("Images", SAVE_EXTENSIONS)
                    .save_file()
                {
                    self.start_save(pane_idx, path, intent, ctx);
                }
            }
            Some(PromptChoice::Discard) => {
                self.edit_state.prompt = None;
                if let Some(pane) = self.panes.get_mut(pane_idx) {
                    pane.finish_edit(ctx, false);
                }
                if let SaveIntent::Then(action) = intent {
                    self.execute_deferred(action, ctx);
                }
            }
            Some(PromptChoice::Cancel) => {
                self.edit_state.prompt = None;
                ctx.request_repaint();
            }
            None => {}
        }
    }
}
