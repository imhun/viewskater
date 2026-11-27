//! 复制命令的 App 层编排：选择当前栏、启动后台任务、显示结果。

use std::time::Duration;

use eframe::egui;

use crate::clipboard;

use super::App;

#[derive(Default)]
pub(crate) struct CopyState {
    job: Option<clipboard::CopyJob>,
}

impl App {
    /// 菜单和快捷键没有指定栏：优先编辑中的栏，其次独立双栏里选中的栏。
    fn copy_pane_index(&self) -> Option<usize> {
        if let Some(pane_idx) = self.active_edit_pane() {
            return Some(pane_idx);
        }
        if self.is_independent() {
            if let Some(pane_idx) = self
                .panes
                .iter()
                .position(|pane| pane.selected && !pane.image_paths.is_empty())
            {
                return Some(pane_idx);
            }
        }
        self.panes
            .iter()
            .position(|pane| !pane.image_paths.is_empty())
    }

    pub(super) fn copy_active_image(&mut self, ctx: &egui::Context) {
        match self.copy_pane_index() {
            Some(pane_idx) => self.copy_image_pane(pane_idx, ctx),
            None => self.show_toast("No image to copy".to_string(), true),
        }
    }

    pub(super) fn copy_active_file_path(&mut self, ctx: &egui::Context) {
        match self.copy_pane_index() {
            Some(pane_idx) => self.copy_file_path_pane(pane_idx, ctx),
            None => self.show_toast("No image to copy".to_string(), true),
        }
    }

    pub(super) fn copy_active_file_name(&mut self, ctx: &egui::Context) {
        match self.copy_pane_index() {
            Some(pane_idx) => self.copy_file_name_pane(pane_idx, ctx),
            None => self.show_toast("No image to copy".to_string(), true),
        }
    }

    /// 复制指定栏当前显示的图片。编辑中会带上未保存的编辑结果。
    pub(super) fn copy_image_pane(&mut self, pane_idx: usize, ctx: &egui::Context) {
        if self.copy_state.job.is_some() {
            self.show_toast("Copying, please wait".to_string(), false);
            return;
        }
        let Some(snapshot) = self
            .panes
            .get(pane_idx)
            .and_then(|pane| pane.copy_snapshot())
        else {
            self.show_toast("No image to copy".to_string(), true);
            return;
        };
        match clipboard::spawn(snapshot) {
            Ok(job) => {
                self.copy_state.job = Some(job);
                self.show_toast("Copying image...".to_string(), false);
                ctx.request_repaint();
            }
            Err(error) => self.show_toast(format!("Copy failed: {error}"), true),
        }
    }

    pub(super) fn copy_file_path_pane(&mut self, pane_idx: usize, ctx: &egui::Context) {
        let Some(path) = self.pane_path(pane_idx) else {
            self.show_toast("No image to copy".to_string(), true);
            return;
        };
        ctx.copy_text(path.to_string_lossy().into_owned());
        self.show_toast("Copied file path".to_string(), false);
    }

    pub(super) fn copy_file_name_pane(&mut self, pane_idx: usize, ctx: &egui::Context) {
        let Some(path) = self.pane_path(pane_idx) else {
            self.show_toast("No image to copy".to_string(), true);
            return;
        };
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        ctx.copy_text(name);
        self.show_toast("Copied file name".to_string(), false);
    }

    fn pane_path(&self, pane_idx: usize) -> Option<std::path::PathBuf> {
        let pane = self.panes.get(pane_idx)?;
        pane.image_paths.get(pane.current_index).cloned()
    }

    pub(super) fn poll_copy_job(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.copy_state.job else {
            return;
        };
        let Some(result) = job.try_finish() else {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        };
        self.copy_state.job = None;
        match result {
            Ok(copied) => self.show_toast(
                format!("Copied image ({}x{})", copied.width, copied.height),
                false,
            ),
            Err(error) => self.show_toast(format!("Copy failed: {error}"), true),
        }
        ctx.request_repaint();
    }
}
