//! 编辑模式的显示、指针映射和工具交互。

use eframe::egui;
use egui::{Align2, Color32, FontId, Key, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2};
use image::RgbaImage;

use super::render::{build_mosaic_preview, MosaicPreview};
use super::{
    color32, mosaic_block, mosaic_radius, op_anchor, shape_width, stroke_width, Dab, DragDraft,
    EditOp, EditorSettings, MoveDraft, TextDraft, Tool,
};

impl super::EditSession {
    /// 绘制编辑画布并处理工具输入。返回是否改变了缩放/平移。
    pub fn show(&mut self, ui: &mut egui::Ui, zoom: &mut f32, pan: &mut egui::Vec2) -> bool {
        let available = ui.available_rect_before_wrap();
        if available.width() <= 0.0 || available.height() <= 0.0 {
            return false;
        }
        let view = self.current_view();
        let view_size = view.size();
        if view_size.x <= 0.0 || view_size.y <= 0.0 {
            return false;
        }
        let fit = (available.width() / view_size.x).min(available.height() / view_size.y);
        if !fit.is_finite() || fit <= 0.0 {
            return false;
        }

        let mut zoom_pan_changed = false;
        let response = ui.allocate_rect(available, Sense::click_and_drag());

        // 编辑时滚轮始终缩放，不触发切图。
        if response.hovered() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let speed = ui.ctx().options(|o| o.scroll_zoom_speed);
            let factor = (scroll * speed).exp() * pinch;
            if (factor - 1.0).abs() > f32::EPSILON {
                if let Some(hover) = response.hover_pos() {
                    let old = *zoom;
                    let target = (*zoom * factor).clamp(0.05, 100.0);
                    let center = available.center() + *pan;
                    let rel = hover - center;
                    *pan += rel * (1.0 - target / old);
                    *zoom = target;
                    zoom_pan_changed = true;
                }
            }
        }

        // 空格 + 拖拽或中键拖拽平移；未选择工具时左键拖拽也平移。
        let space = ui.input(|i| i.key_down(Key::Space));
        let middle = ui.input(|i| i.pointer.middle_down());
        let pan_drag = (space || middle) && response.hovered();
        if pan_drag {
            let delta = ui.input(|i| i.pointer.delta());
            if delta != Vec2::ZERO {
                *pan += delta;
                zoom_pan_changed = true;
            }
        }

        let scale = fit * *zoom;
        let center = available.center() + *pan;
        let view_center = view.center();
        let map = |p: Pos2| center + (p - view_center) * scale;
        let unmap = |p: Pos2| view_center + (p - center) / scale;
        let image_rect = Rect::from_center_size(center, view_size * scale);
        let clip = available.intersect(image_rect);

        // 底图：裁剪后的 UV。
        let uv_min = egui::pos2(
            view.min.x / self.source_size.x,
            view.min.y / self.source_size.y,
        );
        let uv_max = egui::pos2(
            view.max.x / self.source_size.x,
            view.max.y / self.source_size.y,
        );
        let half = view_size * scale * 0.5;
        let painter = ui.painter_at(clip);
        let mut mesh = egui::Mesh::with_texture(self.source_texture.id());
        for (corner, uv) in [
            (egui::vec2(-half.x, -half.y), egui::pos2(uv_min.x, uv_min.y)),
            (egui::vec2(half.x, -half.y), egui::pos2(uv_max.x, uv_min.y)),
            (egui::vec2(half.x, half.y), egui::pos2(uv_max.x, uv_max.y)),
            (egui::vec2(-half.x, half.y), egui::pos2(uv_min.x, uv_max.y)),
        ] {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: center + corner,
                uv,
                color: Color32::WHITE,
            });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(Shape::mesh(mesh));

        // 已提交操作；拖动中的标记用预览版本覆盖原位置。
        self.prepare_mosaic_previews();
        for (index, op) in self.active_ops().iter().enumerate() {
            let shown = self.displayed_op(index).unwrap_or(op);
            let moving = self
                .move_draft
                .as_ref()
                .is_some_and(|draft| draft.index == index);
            let preview = if moving {
                None
            } else {
                self.mosaic_cache.get(&index)
            };
            draw_op(&painter, shown, &self.source, preview, &map, scale);
        }

        // 选中标记的高亮包围框。
        if let Some(index) = self.selected {
            if let Some(op) = self.displayed_op(index) {
                let bounds = op.bounds();
                let anchor = op_anchor(op);
                let screen = Rect::from_min_max(map(bounds.min), map(bounds.max)).expand(2.0);
                painter.rect_stroke(
                    screen,
                    3.0,
                    Stroke::new(1.5_f32, ui.visuals().hyperlink_color),
                    StrokeKind::Outside,
                );
                // 选中时记录一次锚点；移动标记时让它跟随，调整样式时保持不变。
                if self.move_draft.is_some() || self.selection_anchor.is_none() {
                    self.selection_anchor = Some(anchor);
                }
            } else {
                self.selected = None;
                self.selection_anchor = None;
                self.options_anchor_screen = None;
            }
        }

        // 工具输入。
        let primary_started = response.drag_started_by(egui::PointerButton::Primary);
        let primary_dragging = response.dragged_by(egui::PointerButton::Primary);
        let primary_stopped = response.drag_stopped_by(egui::PointerButton::Primary);
        let pointer = response
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.hover_pos()));

        let cursor_pos = pointer.map(unmap).filter(|p| view.contains(*p));
        // 拖拽真正开始的坐标是按下点；egui 要越过阈值才报告 drag_started，
        // 直接用当前光标会让箭头/选区起点偏移几个像素。
        let press_pos = ui
            .input(|i| i.pointer.press_origin())
            .map(unmap)
            .filter(|p| view.contains(*p));
        // 裁剪选区需要一直跟到画布最边上：把屏幕坐标钳制在视图内，
        // 而不是过滤掉边界/画布外的点（否则拖动会停在边缘内侧）。
        let clamp_view = |p: Pos2| {
            Pos2::new(
                p.x.clamp(view.min.x, view.max.x),
                p.y.clamp(view.min.y, view.max.y),
            )
        };
        let crop_pos = pointer.map(unmap).map(clamp_view);
        let crop_press = ui
            .input(|i| i.pointer.press_origin())
            .map(unmap)
            .map(clamp_view);
        let tool = self.tool;

        if self.text_draft.is_none() && !pan_drag {
            let tolerance = 6.0 / scale.max(0.01);
            let pressed_marker = press_pos
                .or(cursor_pos)
                .and_then(|p| self.hit_test(p, tolerance));

            // 没有绘制工具时任意标记都能拖动；有绘制工具时，先单击选中，
            // 再拖动才会移动，避免误伤马赛克/笔刷的连续涂抹。
            if primary_started {
                if let Some(p) = press_pos.or(cursor_pos) {
                    if let Some(index) = pressed_marker {
                        if tool == Tool::None || self.selected == Some(index) {
                            self.select_op(index);
                            let start_op = self.active_ops()[index].clone();
                            self.move_draft = Some(MoveDraft {
                                index,
                                start: p,
                                start_op: start_op.clone(),
                                op: start_op,
                            });
                        } else {
                            self.clear_selection();
                        }
                    } else {
                        self.clear_selection();
                    }
                }
            }

            let marker_gesture = self.move_draft.is_some();
            if marker_gesture {
                if primary_dragging {
                    if let Some(draft) = self.move_draft.as_mut() {
                        if let Some(p) = cursor_pos {
                            draft.op = draft.start_op.translated(p - draft.start);
                        }
                    }
                }
                if primary_stopped {
                    if let Some(draft) = self.move_draft.take() {
                        if draft.op != draft.start_op {
                            self.replace_op_at(draft.index, draft.op, None);
                            ui.ctx().request_repaint();
                        }
                    }
                }
            }

            // 单击直接选中标记；双击文本进入文字编辑。绘制工具都需要拖动，
            // 因此单击手势不会和绘制冲突。
            let mut click_handled = false;
            if !marker_gesture {
                if response.double_clicked_by(egui::PointerButton::Primary) {
                    if let Some(p) = cursor_pos {
                        if let Some(index) = self.hit_test(p, tolerance) {
                            self.select_op(index);
                            let text_op = self.active_ops().get(index).cloned();
                            if let Some(EditOp::Text {
                                pos,
                                text,
                                size,
                                font,
                                color,
                            }) = text_op
                            {
                                // 输入文字时收起属性浮框，避免挡住编辑框。
                                self.options_open = false;
                                let id = egui::Id::new((
                                    "viewskater_edit_text_edit",
                                    self.path.to_string_lossy().to_string(),
                                    index,
                                ));
                                self.text_draft = Some(TextDraft {
                                    pos,
                                    text: text.clone(),
                                    target: Some(index),
                                    original: text,
                                    size,
                                    font,
                                    color,
                                    id,
                                    focus_requested: true,
                                });
                            }
                            click_handled = true;
                        }
                    }
                } else if response.clicked_by(egui::PointerButton::Primary) {
                    if let Some(p) = cursor_pos {
                        match self.hit_test(p, tolerance) {
                            Some(index) if self.selected == Some(index) => {
                                self.options_open = !self.options_open;
                                click_handled = true;
                            }
                            Some(index) => {
                                self.select_op(index);
                                click_handled = true;
                            }
                            None => {
                                self.clear_selection();
                            }
                        }
                    }
                }
            }

            if !marker_gesture && !click_handled {
                match tool {
                    Tool::None => {
                        if primary_dragging {
                            *pan += response.drag_delta();
                            zoom_pan_changed = true;
                        }
                    }
                    Tool::Arrow => {
                        if primary_started {
                            if let Some(p) = press_pos.or(cursor_pos) {
                                self.draft = Some(DragDraft::Arrow {
                                    start: p,
                                    current: p,
                                });
                            }
                        }
                        if primary_dragging {
                            if let (Some(DragDraft::Arrow { current, .. }), Some(p)) =
                                (self.draft.as_mut(), cursor_pos)
                            {
                                *current = p;
                            }
                        }
                        if primary_stopped {
                            if let Some(DragDraft::Arrow { start, current }) = self.draft.take() {
                                if (current - start).length() >= 2.0 {
                                    let width =
                                        stroke_width(self.options.arrow_size, self.source_size);
                                    self.push_op(EditOp::Arrow {
                                        start,
                                        end: current,
                                        width,
                                        color: color32(self.options.arrow_color),
                                    });
                                    ui.ctx().request_repaint();
                                }
                            }
                        }
                    }
                    Tool::Shape => {
                        if primary_started {
                            if let Some(p) = press_pos.or(cursor_pos) {
                                self.draft = Some(DragDraft::Shape {
                                    start: p,
                                    current: p,
                                    kind: self.options.shape_kind,
                                });
                            }
                        }
                        if primary_dragging {
                            if let (Some(DragDraft::Shape { current, .. }), Some(p)) =
                                (self.draft.as_mut(), cursor_pos)
                            {
                                *current = p;
                            }
                        }
                        if primary_stopped {
                            if let Some(DragDraft::Shape {
                                start,
                                current,
                                kind,
                            }) = self.draft.take()
                            {
                                let rect = Rect::from_two_pos(start, current);
                                if rect.width() >= 2.0 && rect.height() >= 2.0 {
                                    self.push_op(EditOp::Shape {
                                        kind,
                                        rect,
                                        width: shape_width(
                                            self.options.shape_width,
                                            self.source_size,
                                        ),
                                        color: color32(self.options.shape_color),
                                        filled: self.options.shape_filled,
                                    });
                                    ui.ctx().request_repaint();
                                }
                            }
                        }
                    }
                    Tool::Pen => {
                        if primary_started {
                            if let Some(p) = press_pos.or(cursor_pos) {
                                self.draft = Some(DragDraft::Pen { points: vec![p] });
                            }
                        }
                        if primary_dragging {
                            if let (Some(DragDraft::Pen { points }), Some(p)) =
                                (self.draft.as_mut(), cursor_pos)
                            {
                                if points.last().is_none_or(|last| last.distance(p) >= 1.0) {
                                    points.push(p);
                                }
                            }
                        }
                        if primary_stopped {
                            if let Some(DragDraft::Pen { mut points }) = self.draft.take() {
                                if points.len() == 1 {
                                    points.push(points[0]);
                                }
                                if points.len() >= 2 {
                                    self.push_op(EditOp::Pen {
                                        points,
                                        width: stroke_width(
                                            self.options.pen_size,
                                            self.source_size,
                                        ),
                                        color: color32(self.options.pen_color),
                                    });
                                    ui.ctx().request_repaint();
                                }
                            }
                        }
                    }
                    Tool::Mosaic => {
                        let radius = mosaic_radius(self.options.mosaic_size, self.source_size);
                        if primary_started {
                            if let Some(p) = press_pos.or(cursor_pos) {
                                self.draft = Some(DragDraft::Mosaic {
                                    dabs: vec![Dab { center: p, radius }],
                                    radius,
                                });
                            }
                        }
                        if primary_dragging {
                            if let (Some(DragDraft::Mosaic { dabs, radius }), Some(p)) =
                                (self.draft.as_mut(), cursor_pos)
                            {
                                extend_mosaic_stroke(dabs, p, *radius);
                            }
                        }
                        if primary_stopped {
                            // 松开鼠标的帧可能不再报告 dragging，用最终光标补上末尾一段。
                            if let (Some(DragDraft::Mosaic { dabs, radius }), Some(p)) =
                                (self.draft.as_mut(), cursor_pos)
                            {
                                extend_mosaic_stroke(dabs, p, *radius);
                            }
                            if let Some(DragDraft::Mosaic { dabs, radius }) = self.draft.take() {
                                if !dabs.is_empty() {
                                    let blur = self.mosaic_blur_for(&dabs);
                                    self.push_op(EditOp::Mosaic {
                                        dabs,
                                        block: mosaic_block(radius),
                                        blur,
                                    });
                                    ui.ctx().request_repaint();
                                }
                            }
                        } else if response.clicked_by(egui::PointerButton::Primary) {
                            if let Some(p) = cursor_pos {
                                let dabs = vec![Dab { center: p, radius }];
                                let blur = self.mosaic_blur_for(&dabs);
                                self.push_op(EditOp::Mosaic {
                                    dabs,
                                    block: mosaic_block(radius),
                                    blur,
                                });
                                ui.ctx().request_repaint();
                            }
                        }
                    }
                    Tool::Crop => {
                        if primary_started {
                            if let Some(p) = crop_press.or(crop_pos) {
                                self.draft = Some(DragDraft::Crop {
                                    start: p,
                                    current: p,
                                });
                            }
                        }
                        if primary_dragging {
                            if let (Some(DragDraft::Crop { current, .. }), Some(p)) =
                                (self.draft.as_mut(), crop_pos)
                            {
                                *current = p;
                            }
                        }
                        if primary_stopped {
                            if let Some(DragDraft::Crop { start, current }) = self.draft.take() {
                                let rect = Rect::from_two_pos(start, current);
                                if self.crop_to(rect) {
                                    *zoom = 1.0;
                                    *pan = Vec2::ZERO;
                                    zoom_pan_changed = true;
                                    ui.ctx().request_repaint();
                                }
                            }
                        }
                    }
                    Tool::Text => {
                        if response.clicked_by(egui::PointerButton::Primary) {
                            if let Some(p) = cursor_pos {
                                let id = egui::Id::new((
                                    "viewskater_edit_text",
                                    self.path.to_string_lossy().to_string(),
                                    self.active_ops().len(),
                                ));
                                self.text_draft = Some(TextDraft {
                                    pos: p,
                                    text: String::new(),
                                    target: None,
                                    original: String::new(),
                                    size: self.options.text_size.max(4.0),
                                    font: self.options.text_font,
                                    color: color32(self.options.text_color),
                                    id,
                                    focus_requested: true,
                                });
                            }
                        }
                    }
                }
            }
        }

        // 鼠标指针样式。
        if response.hovered() {
            let icon = if pan_drag || (primary_dragging && self.move_draft.is_some()) {
                egui::CursorIcon::Grabbing
            } else {
                let marker = cursor_pos.and_then(|p| self.hit_test(p, 6.0 / scale.max(0.01)));
                match (marker, tool) {
                    (Some(index), _) if tool == Tool::None || self.selected == Some(index) => {
                        egui::CursorIcon::PointingHand
                    }
                    (_, Tool::None) => egui::CursorIcon::Grab,
                    (_, Tool::Text) => egui::CursorIcon::Text,
                    _ => egui::CursorIcon::Crosshair,
                }
            };
            ui.ctx().set_cursor_icon(icon);
        }

        // 预览。
        if let Some(draft) = &self.draft {
            let blur = match draft {
                DragDraft::Mosaic { dabs, .. } => self.mosaic_blur_for(dabs),
                _ => self.options.mosaic_blur,
            };
            draw_draft(
                &painter,
                draft,
                &self.source,
                &self.options,
                self.source_size,
                blur,
                &map,
                scale,
            );
        }

        // 文本输入框。
        self.show_text_input(ui, &map, scale);

        // 浮框锚点用固定源坐标映射到屏幕；字号/线宽等样式变化不会带动浮框。
        if let Some(anchor) = self.selection_anchor {
            self.options_anchor_screen = Some(Rect::from_center_size(map(anchor), Vec2::ZERO));
        } else {
            self.options_anchor_screen = None;
        }

        zoom_pan_changed
    }

    /// 已提交的马赛克在修订号不变时复用块颜色，避免每帧重采样源图。
    fn prepare_mosaic_previews(&mut self) {
        let key = (self.cursor, self.revisions[self.cursor]);
        if self.mosaic_cache_key != key {
            self.mosaic_cache.clear();
            self.mosaic_cache_key = key;
        }
        let moving = self.move_draft.as_ref().map(|draft| draft.index);
        let ops = &self.states[self.cursor];
        for (index, op) in ops.iter().enumerate() {
            if Some(index) == moving || self.mosaic_cache.contains_key(&index) {
                continue;
            }
            if let EditOp::Mosaic { dabs, block, blur } = op {
                self.mosaic_cache.insert(
                    index,
                    build_mosaic_preview(&self.source, dabs, *block, *blur),
                );
            }
        }
    }

    fn show_text_input(&mut self, ui: &mut egui::Ui, map: &impl Fn(Pos2) -> Pos2, scale: f32) {
        let Some(text) = self.text_draft.as_mut() else {
            return;
        };
        let screen_pos = map(text.pos);
        let font_size = (text.size * scale).clamp(9.0, 180.0);
        let mut commit = false;
        let mut cancel = false;
        let accent = ui.visuals().hyperlink_color;

        egui::Area::new(text.id)
            .fixed_pos(screen_pos)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::default()
                    .fill(Color32::from_black_alpha(60))
                    .stroke(Stroke::new(1.0_f32, accent))
                    .inner_margin(2)
                    .corner_radius(2.0)
                    .show(ui, |ui| {
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut text.text)
                                .font(FontId::new(font_size, text.font.family()))
                                .text_color(text.color)
                                .desired_width(160.0)
                                .frame(false),
                        );
                        if text.focus_requested {
                            response.request_focus();
                            text.focus_requested = false;
                        }
                        let enter = ui.input(|i| i.key_pressed(Key::Enter));
                        let escape = ui.input(|i| i.key_pressed(Key::Escape));
                        if escape {
                            cancel = true;
                        } else if response.has_focus() && enter {
                            commit = true;
                        } else if response.lost_focus() {
                            commit = true;
                        }
                    });
            });

        if cancel {
            self.text_draft = None;
        } else if commit && self.commit_text_draft() {
            ui.ctx().request_repaint();
        }
    }
}

fn draw_draft(
    painter: &egui::Painter,
    draft: &DragDraft,
    source: &RgbaImage,
    options: &EditorSettings,
    source_size: Vec2,
    mosaic_blur: f32,
    map: &impl Fn(Pos2) -> Pos2,
    scale: f32,
) {
    if let Some(op) = draft_op(draft, options, source_size, mosaic_blur) {
        draw_op(painter, &op, source, None, map, scale);
    }
    match draft {
        DragDraft::Mosaic { dabs, .. } => {
            for dab in dabs {
                painter.circle_stroke(
                    map(dab.center),
                    dab.radius * scale,
                    Stroke::new(1.0_f32, Color32::from_white_alpha(150)),
                );
            }
        }
        DragDraft::Crop { start, current } => {
            let rect = Rect::from_two_pos(*start, *current);
            let screen = Rect::from_two_pos(map(rect.min), map(rect.max));
            painter.rect_stroke(
                screen,
                0.0,
                Stroke::new(1.5_f32, Color32::WHITE),
                StrokeKind::Inside,
            );
        }
        _ => {}
    }
}

/// 拖拽预览使用与最终提交完全相同的线宽、颜色和填充设置。
pub(super) fn draft_op(
    draft: &DragDraft,
    options: &EditorSettings,
    source_size: Vec2,
    mosaic_blur: f32,
) -> Option<EditOp> {
    match draft {
        DragDraft::Arrow { start, current } => Some(EditOp::Arrow {
            start: *start,
            end: *current,
            width: stroke_width(options.arrow_size, source_size),
            color: color32(options.arrow_color),
        }),
        DragDraft::Shape {
            start,
            current,
            kind,
        } => Some(EditOp::Shape {
            kind: *kind,
            rect: Rect::from_two_pos(*start, *current),
            width: shape_width(options.shape_width, source_size),
            color: color32(options.shape_color),
            filled: options.shape_filled,
        }),
        DragDraft::Pen { points } => Some(EditOp::Pen {
            points: points.clone(),
            width: stroke_width(options.pen_size, source_size),
            color: color32(options.pen_color),
        }),
        DragDraft::Mosaic { dabs, radius } => Some(EditOp::Mosaic {
            dabs: dabs.clone(),
            block: mosaic_block(*radius),
            blur: mosaic_blur,
        }),
        DragDraft::Crop { .. } => None,
    }
}

fn draw_op(
    painter: &egui::Painter,
    op: &EditOp,
    source: &RgbaImage,
    mosaic_preview: Option<&MosaicPreview>,
    map: &impl Fn(Pos2) -> Pos2,
    scale: f32,
) {
    match op {
        EditOp::Pen {
            points,
            width,
            color,
        } => {
            let mapped: Vec<Pos2> = points.iter().map(|p| map(*p)).collect();
            painter.add(Shape::line(
                mapped,
                Stroke::new((width * scale).max(0.6), *color),
            ));
        }
        EditOp::Arrow {
            start,
            end,
            width,
            color,
        } => {
            draw_arrow(painter, *start, *end, *width, *color, map, scale);
        }
        EditOp::Shape {
            kind,
            rect,
            width,
            color,
            filled,
        } => {
            let screen = Rect::from_two_pos(map(rect.min), map(rect.max));
            let stroke = Stroke::new((width * scale).max(0.6), *color);
            match kind {
                super::ShapeKind::Rectangle => {
                    if *filled {
                        painter.rect_filled(screen, 0.0, *color);
                    }
                    painter.rect_stroke(screen, 0.0, stroke, StrokeKind::Inside);
                }
                super::ShapeKind::Ellipse => {
                    if *filled {
                        painter.add(Shape::ellipse_filled(
                            screen.center(),
                            screen.size() * 0.5,
                            *color,
                        ));
                    }
                    painter.add(Shape::ellipse_stroke(
                        screen.center(),
                        screen.size() * 0.5,
                        stroke,
                    ));
                }
            }
        }
        EditOp::Mosaic { dabs, block, blur } => {
            if let Some(preview) = mosaic_preview {
                draw_mosaic_preview(painter, preview, map);
            } else {
                let preview = build_mosaic_preview(source, dabs, *block, *blur);
                draw_mosaic_preview(painter, &preview, map);
            }
        }
        EditOp::Text {
            pos,
            text,
            size,
            font,
            color,
        } => {
            painter.text(
                map(*pos),
                Align2::LEFT_TOP,
                text,
                FontId::new((*size * scale).max(1.0), font.family()),
                *color,
            );
        }
        EditOp::Crop { .. } => {}
    }
}

fn draw_arrow(
    painter: &egui::Painter,
    start: Pos2,
    end: Pos2,
    width: f32,
    color: Color32,
    map: &impl Fn(Pos2) -> Pos2,
    scale: f32,
) {
    let delta = end - start;
    let len = delta.length();
    if len < 1.0 {
        return;
    }
    let dir = delta / len;
    let head_len = (width * 4.0).max(width * 2.0).min(len * 0.6);
    let head_w = (width * 2.4).min(head_len * 1.2);
    let base = end - dir * head_len;
    let perp = egui::vec2(-dir.y, dir.x);
    let stroke = Stroke::new((width * scale).max(0.6), color);
    painter.line_segment([map(start), map(base)], stroke);
    let tip = map(end);
    let left = map(base + perp * (head_w * 0.5));
    let right = map(base - perp * (head_w * 0.5));
    painter.add(Shape::convex_polygon(
        vec![tip, left, right],
        color,
        Stroke::NONE,
    ));
}

fn draw_mosaic_preview(
    painter: &egui::Painter,
    preview: &MosaicPreview,
    map: &impl Fn(Pos2) -> Pos2,
) {
    for (rect, color) in &preview.blocks {
        let screen = Rect::from_two_pos(map(rect.min), map(rect.max));
        painter.rect_filled(screen, 0.0, *color);
    }
}

/// 在相邻采样点之间按笔刷步长补齐圆形笔刷。
///
/// 指针事件可能一帧跨过很远距离，只记录当前帧位置会在轨迹中间留下断点。
pub(super) fn extend_mosaic_stroke(dabs: &mut Vec<Dab>, pos: Pos2, radius: f32) {
    let step = (radius * 0.25).max(1.0);
    let Some(last) = dabs.last() else {
        dabs.push(Dab {
            center: pos,
            radius,
        });
        return;
    };
    let delta = pos - last.center;
    let distance = delta.length();
    if distance < step {
        return;
    }
    let start = last.center;
    let count = ((distance / step).ceil() as usize).max(1);
    for index in 1..=count {
        let t = index as f32 / count as f32;
        dabs.push(Dab {
            center: start + delta * t,
            radius,
        });
    }
}
