//! 图片编辑：非破坏式操作列表、历史与设置。

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use eframe::egui;
use image::RgbaImage;
use serde::de::{self, Visitor};
use serde::{Deserialize, Serialize};

pub mod input;
pub mod render;
pub mod save;

/// 工具大小相对图像最短边的倍率。`1.0` 是各工具的基础大小。
///
/// 反序列化兼容旧版设置里的 `small`/`medium`/`large`，分别映射到
/// 0.5/1.0/2.0，正好等于旧的三档预设。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SizeValue(pub f32);

impl SizeValue {
    pub const fn new(value: f32) -> Self {
        Self(value)
    }
}

impl Default for SizeValue {
    fn default() -> Self {
        Self(1.0)
    }
}

impl Serialize for SizeValue {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_f32(self.0)
    }
}

impl<'de> Deserialize<'de> for SizeValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct SizeVisitor;

        impl<'de> Visitor<'de> for SizeVisitor {
            type Value = SizeValue;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a size multiplier or one of small/medium/large")
            }

            fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(SizeValue(value as f32))
            }

            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(SizeValue(value as f32))
            }

            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(SizeValue(value as f32))
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                match value {
                    "small" => Ok(SizeValue(0.5)),
                    "medium" => Ok(SizeValue(1.0)),
                    "large" => Ok(SizeValue(2.0)),
                    _ => Err(de::Error::invalid_value(
                        de::Unexpected::Str(value),
                        &self,
                    )),
                }
            }
        }

        deserializer.deserialize_any(SizeVisitor)
    }
}

/// 形状类型。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    #[default]
    Rectangle,
    Ellipse,
}

impl ShapeKind {
    pub const ALL: [Self; 2] = [Self::Rectangle, Self::Ellipse];

    pub fn label(self) -> &'static str {
        match self {
            Self::Rectangle => "Rectangle",
            Self::Ellipse => "Ellipse",
        }
    }
}

/// 文本字体族。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextFont {
    #[default]
    Sans,
    Mono,
}

impl TextFont {
    pub const ALL: [Self; 2] = [Self::Sans, Self::Mono];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sans => "Sans",
            Self::Mono => "Mono",
        }
    }

    pub fn family(self) -> egui::FontFamily {
        match self {
            Self::Sans => egui::FontFamily::Proportional,
            Self::Mono => egui::FontFamily::Monospace,
        }
    }
}

/// 编辑工具及其默认样式，持久化到设置文件。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    pub arrow_size: SizeValue,
    pub arrow_color: [u8; 4],
    pub mosaic_size: SizeValue,
    /// 马赛克模糊程度，0 = 纯块状，1 = 最平滑。
    pub mosaic_blur: f32,
    pub text_size: f32,
    pub text_font: TextFont,
    pub text_color: [u8; 4],
    pub shape_kind: ShapeKind,
    pub shape_color: [u8; 4],
    pub shape_width: SizeValue,
    pub shape_filled: bool,
    pub pen_size: SizeValue,
    pub pen_color: [u8; 4],
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            arrow_size: SizeValue::new(1.0),
            arrow_color: [255, 69, 58, 255],
            mosaic_size: SizeValue::new(1.0),
            mosaic_blur: 0.5,
            text_size: 48.0,
            text_font: TextFont::Sans,
            text_color: [255, 255, 255, 255],
            shape_kind: ShapeKind::Rectangle,
            shape_color: [26, 189, 208, 255],
            shape_width: SizeValue::new(1.0),
            shape_filled: false,
            pen_size: SizeValue::new(1.0),
            pen_color: [255, 214, 10, 255],
        }
    }
}

/// 颜色数组转 egui 颜色。
pub fn color32(c: [u8; 4]) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

/// 当前选中的工具。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    None,
    Arrow,
    Mosaic,
    Text,
    Crop,
    Shape,
    Pen,
}

impl Tool {
    /// 底栏从左到右展示的绘制工具。选中是通用手势，不单独占一个工具按钮。
    pub const ALL: [Self; 6] = [
        Self::Arrow,
        Self::Mosaic,
        Self::Text,
        Self::Crop,
        Self::Shape,
        Self::Pen,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Select",
            Self::Arrow => "Arrow",
            Self::Mosaic => "Mosaic",
            Self::Text => "Text",
            Self::Crop => "Crop",
            Self::Shape => "Shape",
            Self::Pen => "Pen",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Self::None => "▪",
            Self::Arrow => "↗",
            Self::Mosaic => "⊞",
            Self::Text => "T",
            Self::Crop => "⛶",
            Self::Shape => "○",
            Self::Pen => "✏",
        }
    }

    /// 该工具是否有可配置项。裁剪没有。
    pub fn has_options(self) -> bool {
        !matches!(self, Self::None | Self::Crop)
    }
}

/// 马赛克圆形笔刷的一个落点。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dab {
    pub center: egui::Pos2,
    pub radius: f32,
}

/// 已提交的编辑操作，坐标统一为源图像素坐标。
#[derive(Clone, Debug, PartialEq)]
pub enum EditOp {
    Pen {
        points: Vec<egui::Pos2>,
        width: f32,
        color: egui::Color32,
    },
    Arrow {
        start: egui::Pos2,
        end: egui::Pos2,
        width: f32,
        color: egui::Color32,
    },
    Shape {
        kind: ShapeKind,
        rect: egui::Rect,
        width: f32,
        color: egui::Color32,
        filled: bool,
    },
    Mosaic {
        dabs: Vec<Dab>,
        block: f32,
        blur: f32,
    },
    Text {
        pos: egui::Pos2,
        text: String,
        size: f32,
        font: TextFont,
        color: egui::Color32,
    },
    Crop {
        view: egui::Rect,
    },
}

impl EditOp {
    /// 该操作对应的工具；裁剪不参与选中和样式修改。
    pub fn tool(&self) -> Option<Tool> {
        match self {
            Self::Pen { .. } => Some(Tool::Pen),
            Self::Arrow { .. } => Some(Tool::Arrow),
            Self::Shape { .. } => Some(Tool::Shape),
            Self::Mosaic { .. } => Some(Tool::Mosaic),
            Self::Text { .. } => Some(Tool::Text),
            Self::Crop { .. } => None,
        }
    }

    /// 源图像素坐标下的包围框，供选中高亮和点击命中使用。
    pub fn bounds(&self) -> egui::Rect {
        match self {
            Self::Pen { points, width, .. } => {
                points_bounds(points).expand(*width * 0.5 + 2.0)
            }
            Self::Arrow {
                start,
                end,
                width,
                ..
            } => egui::Rect::from_two_pos(*start, *end).expand(*width * 2.0),
            Self::Shape { rect, width, .. } => rect.expand(*width * 0.5),
            Self::Mosaic { dabs, .. } => dabs_rect(dabs),
            Self::Text {
                pos,
                text,
                size,
                ..
            } => egui::Rect::from_min_size(*pos, text_extent(text, *size)),
            Self::Crop { view } => *view,
        }
    }

    /// 点击是否命中该标记。`tolerance` 为源图像素。
    pub fn hit_test(&self, pos: egui::Pos2, tolerance: f32) -> bool {
        match self {
            Self::Pen { points, width, .. } => {
                let half = width * 0.5 + tolerance;
                match points.as_slice() {
                    [] => false,
                    [only] => only.distance(pos) <= half,
                    _ => points
                        .windows(2)
                        .any(|pair| distance_to_segment(pos, pair[0], pair[1]) <= half),
                }
            }
            Self::Arrow {
                start,
                end,
                width,
                ..
            } => distance_to_segment(pos, *start, *end) <= width * 2.0 + tolerance,
            Self::Shape { rect, .. } => rect.expand(tolerance).contains(pos),
            Self::Mosaic { dabs, .. } => dabs
                .iter()
                .any(|dab| pos.distance(dab.center) <= dab.radius + tolerance),
            Self::Text {
                pos: origin,
                text,
                size,
                ..
            } => egui::Rect::from_min_size(*origin, text_extent(text, *size))
                .expand(tolerance)
                .contains(pos),
            Self::Crop { .. } => false,
        }
    }

    /// 整体平移，保持类型和其余属性不变。
    pub fn translated(&self, delta: egui::Vec2) -> Self {
        match self {
            Self::Pen {
                points,
                width,
                color,
            } => Self::Pen {
                points: points.iter().map(|p| *p + delta).collect(),
                width: *width,
                color: *color,
            },
            Self::Arrow {
                start,
                end,
                width,
                color,
            } => Self::Arrow {
                start: *start + delta,
                end: *end + delta,
                width: *width,
                color: *color,
            },
            Self::Shape {
                kind,
                rect,
                width,
                color,
                filled,
            } => Self::Shape {
                kind: *kind,
                rect: rect.translate(delta),
                width: *width,
                color: *color,
                filled: *filled,
            },
            Self::Mosaic { dabs, block, blur } => Self::Mosaic {
                dabs: dabs
                    .iter()
                    .map(|dab| Dab {
                        center: dab.center + delta,
                        radius: dab.radius,
                    })
                    .collect(),
                block: *block,
                blur: *blur,
            },
            Self::Text {
                pos,
                text,
                size,
                font,
                color,
            } => Self::Text {
                pos: *pos + delta,
                text: text.clone(),
                size: *size,
                font: *font,
                color: *color,
            },
            Self::Crop { view } => Self::Crop { view: *view },
        }
    }
}

/// 配置浮框的锚点：包围框顶边中点。只在选中/移动时取值，样式调整不改变它。
fn op_anchor(op: &EditOp) -> egui::Pos2 {
    let bounds = op.bounds();
    egui::pos2(bounds.center().x, bounds.min.y)
}

fn points_bounds(points: &[egui::Pos2]) -> egui::Rect {
    let Some(first) = points.first() else {
        return egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::ZERO);
    };
    let mut min = *first;
    let mut max = *first;
    for p in points {
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
    }
    egui::Rect::from_min_max(min, max)
}

fn dabs_rect(dabs: &[Dab]) -> egui::Rect {
    let mut rect = egui::Rect::NOTHING;
    for dab in dabs {
        rect = rect.union(egui::Rect::from_center_size(
            dab.center,
            egui::Vec2::splat(dab.radius * 2.0),
        ));
    }
    rect
}

fn distance_to_segment(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq <= f32::EPSILON {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn dabs_overlap(a: &[Dab], b: &[Dab]) -> bool {
    a.iter().any(|first| {
        b.iter()
            .any(|second| first.center.distance(second.center) <= first.radius + second.radius)
    })
}

/// 文本包围框估算。显示和栅格化使用真实字体，命中/高亮只需足够接近。
fn text_extent(text: &str, size: f32) -> egui::Vec2 {
    let size = size.max(1.0);
    let mut width = 0.0_f32;
    let mut lines = 0_usize;
    for line in text.split('\n') {
        lines += 1;
        let line_width: f32 = line
            .chars()
            .map(|ch| {
                if ch == ' ' {
                    size * 0.32
                } else if ch.is_ascii() {
                    size * 0.55
                } else {
                    size
                }
            })
            .sum();
        width = width.max(line_width);
    }
    egui::vec2(width.max(size * 0.5), size * 1.2 * lines.max(1) as f32)
}

/// 正在拖拽、尚未提交的预览。
#[derive(Clone, Debug)]
pub enum DragDraft {
    Arrow {
        start: egui::Pos2,
        current: egui::Pos2,
    },
    Shape {
        start: egui::Pos2,
        current: egui::Pos2,
        kind: ShapeKind,
    },
    Pen {
        points: Vec<egui::Pos2>,
    },
    Mosaic {
        dabs: Vec<Dab>,
        radius: f32,
    },
    Crop {
        start: egui::Pos2,
        current: egui::Pos2,
    },
}

/// 文本输入草稿。
#[derive(Clone, Debug)]
pub struct TextDraft {
    pub pos: egui::Pos2,
    pub text: String,
    /// 双击已有文本时指向要替换的操作；新建文本为 None。
    pub target: Option<usize>,
    /// 打开输入框时的原文，用来判断是否真的有改动。
    pub original: String,
    pub size: f32,
    pub font: TextFont,
    pub color: egui::Color32,
    pub id: egui::Id,
    pub focus_requested: bool,
}

/// 拖动已有标记时的临时预览。整次拖动只提交一条历史。
#[derive(Clone, Debug)]
pub struct MoveDraft {
    pub index: usize,
    pub start: egui::Pos2,
    pub start_op: EditOp,
    pub op: EditOp,
}

/// 一次历史变更的结果。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditChange {
    pub changed: bool,
    pub view_changed: bool,
}

/// 一个图片的编辑会话。
pub struct EditSession {
    pub path: PathBuf,
    /// 已应用 EXIF 方向和进入编辑时旋转的全分辨率像素。
    pub source: Arc<RgbaImage>,
    /// 用于显示的纹理；超过 GPU 纹理上限时缩小。
    pub source_texture: egui::TextureHandle,
    pub source_size: egui::Vec2,
    /// 每个历史位置对应的完整操作快照。快照让“移动/修改/删除已提交标记”
    /// 也能像新增一样，一次撤销回到操作前，而不需要引入命令重放。
    states: Vec<Vec<EditOp>>,
    /// 与 `states` 对齐的版本号。原地合并修改时只更新当前状态，
    /// 撤销回保存点后仍能准确恢复为“未修改”。
    revisions: Vec<u64>,
    cursor: usize,
    branch: u64,
    /// 版本号分发器。
    epoch: u64,
    saved_marker: Option<(u64, usize, u64)>,
    /// 连续修改同一个属性（例如拖动颜色选择器）合并为一条历史。
    coalesce: Option<u64>,
    /// 当前选中的已提交标记，下标指向 `active_ops()`。
    selected: Option<usize>,
    pub move_draft: Option<MoveDraft>,
    /// 配置浮框在屏幕上的锚点，供底栏把浮框锚定到标记上方。
    pub options_anchor_screen: Option<egui::Rect>,
    /// 锚点在源图坐标中的位置。选中或移动标记时更新，调整样式时不变化，
    /// 避免字号/线宽/半径变化让浮框跟着包围框抖动。
    selection_anchor: Option<egui::Pos2>,
    pub tool: Tool,
    pub options: EditorSettings,
    pub options_open: bool,
    pub draft: Option<DragDraft>,
    pub text_draft: Option<TextDraft>,
    /// 已提交马赛克的预览块缓存，按操作下标存放。
    mosaic_cache: std::collections::HashMap<usize, render::MosaicPreview>,
    /// 缓存对应的修订位置；撤销/重做或新增操作后整体失效。
    mosaic_cache_key: (usize, u64),
    pub opened_stamp: (u64, Option<SystemTime>),
    /// 覆盖保存后，退出编辑时需要重新从磁盘加载。
    pub saved_overwrite: bool,
}

impl EditSession {
    pub fn new(
        path: PathBuf,
        source: Arc<RgbaImage>,
        source_texture: egui::TextureHandle,
        options: EditorSettings,
        opened_stamp: (u64, Option<SystemTime>),
    ) -> Self {
        let size = source.dimensions();
        Self {
            path,
            source,
            source_texture,
            source_size: egui::vec2(size.0 as f32, size.1 as f32),
            states: vec![Vec::new()],
            revisions: vec![0],
            cursor: 0,
            branch: 0,
            epoch: 0,
            saved_marker: Some((0, 0, 0)),
            coalesce: None,
            selected: None,
            move_draft: None,
            options_anchor_screen: None,
            selection_anchor: None,
            tool: Tool::None,
            options,
            options_open: false,
            draft: None,
            text_draft: None,
            mosaic_cache: std::collections::HashMap::new(),
            mosaic_cache_key: (usize::MAX, 0),
            opened_stamp,
            saved_overwrite: false,
        }
    }

    /// 当前生效的操作。
    pub fn active_ops(&self) -> &[EditOp] {
        &self.states[self.cursor]
    }

    pub fn active_ops_owned(&self) -> Vec<EditOp> {
        self.states[self.cursor].clone()
    }

    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_redo(&self) -> bool {
        self.cursor + 1 < self.states.len()
    }

    pub fn is_dirty(&self) -> bool {
        self.text_draft
            .as_ref()
            .is_some_and(|draft| draft.text != draft.original)
            || self
                .move_draft
                .as_ref()
                .is_some_and(|draft| draft.op != draft.start_op)
            || self.saved_marker
                != Some((self.branch, self.cursor, self.revisions[self.cursor]))
    }

    pub fn mark_saved(&mut self) {
        self.saved_marker = Some((self.branch, self.cursor, self.revisions[self.cursor]));
    }

    pub fn push_op(&mut self, op: EditOp) {
        let mut next = self.begin_new_state();
        next.push(op);
        self.commit_state(next);
    }

    pub fn undo(&mut self) -> EditChange {
        self.coalesce = None;
        self.move_draft = None;
        if self.cursor == 0 {
            return EditChange::default();
        }
        let before = self.current_view();
        self.cursor -= 1;
        self.clamp_selection();
        self.sync_options_from_selected();
        EditChange {
            changed: true,
            view_changed: before != self.current_view(),
        }
    }

    pub fn redo(&mut self) -> EditChange {
        self.coalesce = None;
        self.move_draft = None;
        if self.cursor + 1 >= self.states.len() {
            return EditChange::default();
        }
        let before = self.current_view();
        self.cursor += 1;
        self.clamp_selection();
        self.sync_options_from_selected();
        EditChange {
            changed: true,
            view_changed: before != self.current_view(),
        }
    }

    /// 当前画布在源图中的位置。没有裁剪时是整个源图。
    pub fn current_view(&self) -> egui::Rect {
        self.active_ops()
            .iter()
            .rev()
            .find_map(|op| match op {
                EditOp::Crop { view } => Some(*view),
                _ => None,
            })
            .unwrap_or_else(|| egui::Rect::from_min_size(egui::Pos2::ZERO, self.source_size))
    }

    /// 提交裁剪；返回是否真的改变了视图。
    pub fn crop_to(&mut self, rect: egui::Rect) -> bool {
        let current = self.current_view();
        // 对齐到整像素，保证预览尺寸与保存结果一致。
        let rect = egui::Rect::from_min_max(
            egui::pos2(rect.min.x.floor(), rect.min.y.floor()),
            egui::pos2(rect.max.x.ceil(), rect.max.y.ceil()),
        )
        .intersect(current);
        if rect.width() < 4.0 || rect.height() < 4.0 {
            return false;
        }
        if (rect.min - current.min).length() < 0.5 && (rect.size() - current.size()).length() < 0.5
        {
            return false;
        }
        self.push_op(EditOp::Crop { view: rect });
        true
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
        self.draft = None;
        self.move_draft = None;
        self.coalesce = None;
        // 绘制工具不使用选中态；选择工具保留当前选中标记。
        if tool != Tool::None {
            self.selected = None;
            self.options_anchor_screen = None;
            self.selection_anchor = None;
        }
        self.options_open = tool.has_options();
    }

    /// 点击工具图标：切换工具并展开它的配置；再次点击同一工具则收起配置。
    pub fn activate_tool(&mut self, tool: Tool) {
        if self.tool == tool {
            // 直接选中标记后，当前工具可能仍高亮但浮框显示的是标记属性。
            // 再点当前工具按钮时先回到工具自己的配置，避免配置入口被选中态挡住。
            if self.selected.is_some() && self.selected_tool() != Some(tool) {
                self.clear_selection();
                self.options_open = tool.has_options();
            } else {
                let has_options =
                    tool.has_options() || (tool == Tool::None && self.selected.is_some());
                self.options_open = !self.options_open && has_options;
            }
        } else {
            self.set_tool(tool);
        }
    }

    /// 命中已提交标记（最上层优先）。裁剪不参与选中。
    pub fn hit_test(&self, pos: egui::Pos2, tolerance: f32) -> Option<usize> {
        self.active_ops()
            .iter()
            .enumerate()
            .rev()
            .find(|(_, op)| op.hit_test(pos, tolerance))
            .map(|(index, _)| index)
    }

    pub fn selected_op(&self) -> Option<&EditOp> {
        self.selected.and_then(|index| self.active_ops().get(index))
    }

    pub fn selected_tool(&self) -> Option<Tool> {
        self.selected_op().and_then(EditOp::tool)
    }

    /// 选中标记，并把它的实际样式同步到配置浮框。
    pub fn select_op(&mut self, index: usize) {
        if index >= self.active_ops().len() {
            return;
        }
        self.selected = Some(index);
        self.options_open = true;
        self.sync_options_from_selected();
        self.refresh_selection_anchor();
    }

    /// 取消选中；返回之前是否有选中项。
    pub fn clear_selection(&mut self) -> bool {
        let had = self.selected.take().is_some();
        self.move_draft = None;
        self.options_anchor_screen = None;
        self.selection_anchor = None;
        if had {
            self.options_open = self.tool.has_options();
        }
        had
    }

    /// 拖动预览用的操作：优先返回正在移动的版本。
    pub fn displayed_op(&self, index: usize) -> Option<&EditOp> {
        if let Some(draft) = &self.move_draft {
            if draft.index == index {
                return Some(&draft.op);
            }
        }
        self.active_ops().get(index)
    }

    /// 删除选中的标记，作为一条可撤销历史。
    pub fn delete_selected(&mut self) -> bool {
        let Some(index) = self.selected else {
            return false;
        };
        if index >= self.active_ops().len() {
            self.selected = None;
            return false;
        }
        self.delete_op_at(index);
        self.selected = None;
        self.move_draft = None;
        self.options_anchor_screen = None;
        self.selection_anchor = None;
        self.options_open = self.tool.has_options();
        true
    }

    /// 新马赛克笔画的模糊程度。与已有马赛克重叠时叠加，反复涂抹会越来越平滑。
    pub fn mosaic_blur_for(&self, dabs: &[Dab]) -> f32 {
        let region = dabs_rect(dabs);
        let passes = self
            .active_ops()
            .iter()
            .filter(|op| match op {
                EditOp::Mosaic { dabs: prior, .. } => {
                    region.intersects(dabs_rect(prior)) && dabs_overlap(dabs, prior)
                }
                _ => false,
            })
            .count();
        (self.options.mosaic_blur + 0.2 * passes as f32).clamp(0.0, 1.0)
    }

    /// 结束连续属性修改的合并窗口。鼠标松开、切换工具或选中项时调用。
    pub fn end_coalesce(&mut self) {
        self.coalesce = None;
    }

    /// 把配置浮框里的当前值写回选中的标记。连续修改合并为一条历史。
    pub fn apply_options_to_selected(&mut self) -> bool {
        let Some(index) = self.selected else {
            return false;
        };
        let Some(old) = self.active_ops().get(index).cloned() else {
            self.selected = None;
            return false;
        };
        let new = match &old {
            EditOp::Arrow { start, end, .. } => EditOp::Arrow {
                start: *start,
                end: *end,
                width: stroke_width(self.options.arrow_size, self.source_size),
                color: color32(self.options.arrow_color),
            },
            EditOp::Mosaic { dabs, .. } => {
                let radius = mosaic_radius(self.options.mosaic_size, self.source_size);
                EditOp::Mosaic {
                    dabs: dabs
                        .iter()
                        .map(|dab| Dab {
                            center: dab.center,
                            radius,
                        })
                        .collect(),
                    block: mosaic_block(radius),
                    blur: self.options.mosaic_blur.clamp(0.0, 1.0),
                }
            }
            EditOp::Text { pos, text, .. } => EditOp::Text {
                pos: *pos,
                text: text.clone(),
                size: self.options.text_size.max(4.0),
                font: self.options.text_font,
                color: color32(self.options.text_color),
            },
            EditOp::Shape { rect, .. } => EditOp::Shape {
                kind: self.options.shape_kind,
                rect: *rect,
                width: shape_width(self.options.shape_width, self.source_size),
                color: color32(self.options.shape_color),
                filled: self.options.shape_filled,
            },
            EditOp::Pen { points, .. } => EditOp::Pen {
                points: points.clone(),
                width: stroke_width(self.options.pen_size, self.source_size),
                color: color32(self.options.pen_color),
            },
            EditOp::Crop { .. } => return false,
        };
        if new == old {
            return false;
        }
        self.replace_op_at(index, new, Some(0x5E1EC7_u64.wrapping_add(index as u64)))
    }

    pub fn cancel_draft(&mut self) -> bool {
        if self.text_draft.take().is_some() || self.draft.take().is_some() {
            return true;
        }
        false
    }

    pub fn has_text_input(&self) -> bool {
        self.text_draft.is_some()
    }

    /// 把当前文本输入框的内容提交为一条历史操作。
    pub fn commit_text_draft(&mut self) -> bool {
        let Some(draft) = self.text_draft.take() else {
            return false;
        };
        if draft.text.trim().is_empty() {
            return false;
        }
        let op = EditOp::Text {
            pos: draft.pos,
            text: draft.text,
            size: draft.size,
            font: draft.font,
            color: draft.color,
        };
        if let Some(index) = draft.target {
            if index >= self.active_ops().len() {
                return false;
            }
            // 原文和样式都未改动时不产生多余历史。
            if self.active_ops()[index] == op {
                self.selected = Some(index);
                self.options_open = true;
                return false;
            }
            self.replace_op_at(index, op, None);
            self.selected = Some(index);
            self.options_open = true;
            self.sync_options_from_selected();
            self.refresh_selection_anchor();
            return true;
        }
        self.push_op(op);
        true
    }

    fn begin_new_state(&mut self) -> Vec<EditOp> {
        if self.cursor + 1 < self.states.len() {
            self.states.truncate(self.cursor + 1);
            self.revisions.truncate(self.cursor + 1);
            self.branch = self.branch.wrapping_add(1);
        }
        self.coalesce = None;
        self.move_draft = None;
        self.states[self.cursor].clone()
    }

    fn commit_state(&mut self, state: Vec<EditOp>) {
        self.states.push(state);
        self.epoch = self.epoch.wrapping_add(1);
        self.revisions.push(self.epoch);
        self.cursor += 1;
    }

    fn clamp_selection(&mut self) {
        if self
            .selected
            .is_some_and(|index| index >= self.active_ops().len())
        {
            self.selected = None;
            self.options_anchor_screen = None;
            self.selection_anchor = None;
            self.options_open = self.tool.has_options();
        } else {
            self.refresh_selection_anchor();
        }
    }

    /// 记录选中标记当前的位置作为浮框锚点。样式改变不刷新，避免浮框抖动。
    fn refresh_selection_anchor(&mut self) {
        self.selection_anchor = self
            .selected
            .and_then(|index| self.active_ops().get(index))
            .map(op_anchor);
    }

    /// 替换一条已提交操作。`key` 相同且是最后一次历史变更时原地更新，
    /// 让连续拖动颜色/字号只占一条撤销记录。
    fn replace_op_at(&mut self, index: usize, op: EditOp, key: Option<u64>) -> bool {
        if index >= self.active_ops().len() {
            return false;
        }
        if key.is_some() && self.coalesce == key && self.cursor + 1 == self.states.len() {
            self.states[self.cursor][index] = op;
            self.epoch = self.epoch.wrapping_add(1);
            self.revisions[self.cursor] = self.epoch;
            return true;
        }
        let mut next = self.begin_new_state();
        next[index] = op;
        self.commit_state(next);
        self.coalesce = key;
        true
    }

    fn delete_op_at(&mut self, index: usize) {
        let mut next = self.begin_new_state();
        if index < next.len() {
            next.remove(index);
        }
        self.commit_state(next);
    }

    /// 把选中标记的实际样式回填到配置浮框。
    fn sync_options_from_selected(&mut self) {
        let Some(op) = self.selected_op().cloned() else {
            return;
        };
        let size = self.source_size;
        match op {
            EditOp::Arrow { width, color, .. } => {
                self.options.arrow_size = SizeValue::new(size_multiplier(
                    width,
                    size,
                    STROKE_BASE,
                    STROKE_SCALE_RANGE,
                ));
                self.options.arrow_color = color.to_array();
            }
            EditOp::Mosaic { dabs, blur, .. } => {
                if let Some(dab) = dabs.first() {
                    self.options.mosaic_size = SizeValue::new(size_multiplier(
                        dab.radius,
                        size,
                        MOSAIC_BASE,
                        MOSAIC_SCALE_RANGE,
                    ));
                }
                self.options.mosaic_blur = blur.clamp(0.0, 1.0);
            }
            EditOp::Text {
                size,
                font,
                color,
                ..
            } => {
                self.options.text_size = size;
                self.options.text_font = font;
                self.options.text_color = color.to_array();
            }
            EditOp::Shape {
                kind,
                width,
                color,
                filled,
                ..
            } => {
                self.options.shape_kind = kind;
                self.options.shape_width = SizeValue::new(size_multiplier(
                    width,
                    size,
                    SHAPE_BASE,
                    SHAPE_SCALE_RANGE,
                ));
                self.options.shape_color = color.to_array();
                self.options.shape_filled = filled;
            }
            EditOp::Pen { width, color, .. } => {
                self.options.pen_size = SizeValue::new(size_multiplier(
                    width,
                    size,
                    STROKE_BASE,
                    STROKE_SCALE_RANGE,
                ));
                self.options.pen_color = color.to_array();
            }
            EditOp::Crop { .. } => {}
        }
    }
}

fn size_multiplier(px: f32, source_size: egui::Vec2, base: f32, range: (f32, f32)) -> f32 {
    let min = source_size.x.min(source_size.y).max(1.0);
    (px / (min * base)).clamp(range.0, range.1)
}

/// 箭头/笔画的基础线宽（相对最短边），实际值乘以 `SizeValue`。
pub const STROKE_BASE: f32 = 0.005;
/// 形状描边基础宽度。
pub const SHAPE_BASE: f32 = 0.004;
/// 马赛克圆形笔刷基础半径。
pub const MOSAIC_BASE: f32 = 0.04;

/// 箭头/笔画的滑条倍率范围：约 0.1%–3% 最短边。
pub const STROKE_SCALE_RANGE: (f32, f32) = (0.2, 6.0);
/// 形状描边的滑条倍率范围：约 0.08%–2% 最短边。
pub const SHAPE_SCALE_RANGE: (f32, f32) = (0.2, 5.0);
/// 马赛克半径的滑条倍率范围：约 1%–10% 最短边。
pub const MOSAIC_SCALE_RANGE: (f32, f32) = (0.25, 2.5);

fn relative_width(scale: SizeValue, source_size: egui::Vec2, base: f32) -> f32 {
    let min = source_size.x.min(source_size.y).max(1.0);
    (min * base * scale.0.max(0.01)).round().max(1.0)
}

/// 按图像最短边计算笔画/箭头线宽。
pub fn stroke_width(scale: SizeValue, source_size: egui::Vec2) -> f32 {
    relative_width(scale, source_size, STROKE_BASE)
}

/// 形状描边宽度。
pub fn shape_width(scale: SizeValue, source_size: egui::Vec2) -> f32 {
    relative_width(scale, source_size, SHAPE_BASE)
}

/// 马赛克圆形笔刷半径。
pub fn mosaic_radius(scale: SizeValue, source_size: egui::Vec2) -> f32 {
    let min = source_size.x.min(source_size.y).max(1.0);
    (min * MOSAIC_BASE * scale.0.max(0.01))
        .round()
        .max(2.0)
}

/// 马赛克块大小。块越大越粗糙。
pub fn mosaic_block(radius: f32) -> f32 {
    (radius * 0.35).round().max(2.0)
}

#[cfg(test)]
mod tests;
