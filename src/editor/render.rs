//! 编辑操作的全分辨率栅格化，以及编辑纹理转换。

use std::sync::OnceLock;

use ab_glyph::{point, Font, FontArc, PxScale, ScaleFont};
use eframe::egui;
use image::RgbaImage;
use tiny_skia::{
    FillRule, IntRect, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

use super::{Dab, EditOp, ShapeKind, TextFont};

/// 上传到 GPU 的最大纹理边长。
const MAX_TEXTURE_SIZE: u32 = 8192;

/// 栅格化使用的字体集合。
pub struct FontSet {
    sans: FontArc,
    mono: FontArc,
    cjk: Option<FontArc>,
}

static FONTS: OnceLock<Option<FontSet>> = OnceLock::new();

impl FontSet {
    fn load() -> Option<Self> {
        let defs = egui::FontDefinitions::default();
        let sans = defs
            .font_data
            .get("Ubuntu-Light")
            .or_else(|| defs.font_data.get("Hack"))
            .and_then(|d| FontArc::try_from_vec(d.font.to_vec()).ok())?;
        let mono = defs
            .font_data
            .get("Hack")
            .and_then(|d| FontArc::try_from_vec(d.font.to_vec()).ok())
            .unwrap_or_else(|| sans.clone());
        let cjk =
            crate::fonts::load_cjk_font_bytes().and_then(|bytes| FontArc::try_from_vec(bytes).ok());
        Some(Self { sans, mono, cjk })
    }

    fn pick(&self, font: TextFont) -> &FontArc {
        match font {
            TextFont::Sans => &self.sans,
            TextFont::Mono => &self.mono,
        }
    }
}

/// 全局字体集合，首次使用时加载。
pub fn fonts() -> Option<&'static FontSet> {
    FONTS.get_or_init(FontSet::load).as_ref()
}

/// RgbaImage 转 egui ColorImage，必要时缩小到 GPU 纹理上限。
pub fn rgba_to_color_image(source: &RgbaImage) -> egui::ColorImage {
    let (w, h) = source.dimensions();
    if w <= MAX_TEXTURE_SIZE && h <= MAX_TEXTURE_SIZE {
        let pixels = source
            .as_raw()
            .chunks_exact(4)
            .map(|c| egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]))
            .collect();
        return egui::ColorImage {
            size: [w as usize, h as usize],
            pixels,
        };
    }

    let scale = (MAX_TEXTURE_SIZE as f32 / w as f32).min(MAX_TEXTURE_SIZE as f32 / h as f32);
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    let small = image::imageops::resize(source, nw, nh, image::imageops::FilterType::Lanczos3);
    let pixels = small
        .as_raw()
        .chunks_exact(4)
        .map(|c| egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]))
        .collect();
    egui::ColorImage {
        size: [nw as usize, nh as usize],
        pixels,
    }
}

/// 把全部操作栅格化到源图分辨率，并按 `view` 裁剪。
pub fn rasterize(
    source: &RgbaImage,
    ops: &[EditOp],
    view: egui::Rect,
) -> Result<RgbaImage, String> {
    let (w, h) = source.dimensions();
    let mut pixmap = Pixmap::new(w, h).ok_or_else(|| "image is too large to render".to_string())?;
    copy_premultiplied(source, &mut pixmap);

    let fonts = fonts();
    for op in ops {
        match op {
            EditOp::Pen {
                points,
                width,
                color,
            } => {
                if points.len() >= 2 {
                    draw_pen(&mut pixmap, points, *width, *color);
                }
            }
            EditOp::Arrow {
                start,
                end,
                width,
                color,
            } => {
                draw_arrow(&mut pixmap, *start, *end, *width, *color);
            }
            EditOp::Shape {
                kind,
                rect,
                width,
                color,
                filled,
            } => draw_shape(&mut pixmap, *kind, *rect, *width, *color, *filled),
            EditOp::Mosaic { dabs, block, blur } => {
                apply_mosaic(&mut pixmap, dabs, *block, *blur)
            }
            EditOp::Text {
                pos,
                text,
                size,
                font,
                color,
            } => {
                if let Some(fonts) = fonts {
                    draw_text(&mut pixmap, fonts, *pos, text, *size, *font, *color);
                }
            }
            EditOp::Crop { .. } => {}
        }
    }

    let crop = view.intersect(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(w as f32, h as f32),
    ));
    let x0 = crop.min.x.floor().max(0.0) as i32;
    let y0 = crop.min.y.floor().max(0.0) as i32;
    let x1 = crop.max.x.ceil().min(w as f32) as i32;
    let y1 = crop.max.y.ceil().min(h as f32) as i32;
    if x1 <= x0 || y1 <= y0 {
        return Err("crop selection is empty".to_string());
    }
    let rect = IntRect::from_xywh(x0, y0, (x1 - x0) as u32, (y1 - y0) as u32)
        .ok_or_else(|| "invalid crop selection".to_string())?;
    let cropped = pixmap
        .clone_rect(rect)
        .ok_or_else(|| "could not crop the rendered image".to_string())?;
    Ok(premultiplied_to_rgba(&cropped))
}

fn copy_premultiplied(source: &RgbaImage, pixmap: &mut Pixmap) {
    let data = pixmap.data_mut();
    for (dst, src) in data
        .chunks_exact_mut(4)
        .zip(source.as_raw().chunks_exact(4))
    {
        let a = src[3] as u32;
        dst[0] = ((src[0] as u32 * a) / 255) as u8;
        dst[1] = ((src[1] as u32 * a) / 255) as u8;
        dst[2] = ((src[2] as u32 * a) / 255) as u8;
        dst[3] = src[3];
    }
}

fn premultiplied_to_rgba(pixmap: &Pixmap) -> RgbaImage {
    let (w, h) = (pixmap.width(), pixmap.height());
    let mut out = Vec::with_capacity(pixmap.data().len());
    for px in pixmap.data().chunks_exact(4) {
        let a = px[3] as u32;
        if a == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            out.push(((px[0] as u32 * 255 + a / 2) / a).min(255) as u8);
            out.push(((px[1] as u32 * 255 + a / 2) / a).min(255) as u8);
            out.push(((px[2] as u32 * 255 + a / 2) / a).min(255) as u8);
            out.push(px[3]);
        }
    }
    RgbaImage::from_raw(w, h, out).expect("pixmap buffer size matches image size")
}

fn paint_for(color: egui::Color32) -> Paint<'static> {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, a);
    paint.anti_alias = true;
    paint
}

fn stroke_style(width: f32) -> Stroke {
    Stroke {
        width: width.max(1.0),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }
}

fn draw_pen(pixmap: &mut Pixmap, points: &[egui::Pos2], width: f32, color: egui::Color32) {
    let mut pb = PathBuilder::new();
    pb.move_to(points[0].x, points[0].y);
    for p in &points[1..] {
        pb.line_to(p.x, p.y);
    }
    let Some(path) = pb.finish() else {
        return;
    };
    pixmap.as_mut().stroke_path(
        &path,
        &paint_for(color),
        &stroke_style(width),
        Transform::identity(),
        None,
    );
}

fn draw_arrow(
    pixmap: &mut Pixmap,
    start: egui::Pos2,
    end: egui::Pos2,
    width: f32,
    color: egui::Color32,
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

    let mut pb = PathBuilder::new();
    pb.move_to(start.x, start.y);
    pb.line_to(base.x, base.y);
    if let Some(path) = pb.finish() {
        pixmap.as_mut().stroke_path(
            &path,
            &paint_for(color),
            &stroke_style(width),
            Transform::identity(),
            None,
        );
    }

    let left = base + perp * (head_w * 0.5);
    let right = base - perp * (head_w * 0.5);
    let mut head = PathBuilder::new();
    head.move_to(end.x, end.y);
    head.line_to(left.x, left.y);
    head.line_to(right.x, right.y);
    head.close();
    if let Some(path) = head.finish() {
        pixmap.as_mut().fill_path(
            &path,
            &paint_for(color),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn draw_shape(
    pixmap: &mut Pixmap,
    kind: ShapeKind,
    rect: egui::Rect,
    width: f32,
    color: egui::Color32,
    filled: bool,
) {
    if rect.width() < 1.0 || rect.height() < 1.0 {
        return;
    }
    let sk_rect = tiny_skia::Rect::from_xywh(rect.min.x, rect.min.y, rect.width(), rect.height());
    let Some(sk_rect) = sk_rect else {
        return;
    };
    let path = match kind {
        ShapeKind::Rectangle => PathBuilder::from_rect(sk_rect),
        ShapeKind::Ellipse => {
            let mut pb = PathBuilder::new();
            pb.push_oval(sk_rect);
            let Some(path) = pb.finish() else {
                return;
            };
            path
        }
    };
    let paint = paint_for(color);
    if filled {
        pixmap.as_mut().fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if width >= 0.5 {
        pixmap.as_mut().stroke_path(
            &path,
            &paint,
            &stroke_style(width),
            Transform::identity(),
            None,
        );
    }
}

fn apply_mosaic(pixmap: &mut Pixmap, dabs: &[Dab], block: f32, blur: f32) {
    if block < 1.0 {
        return;
    }
    let w = pixmap.width() as i32;
    let h = pixmap.height() as i32;
    let block = block.round().max(1.0) as i32;
    let Some((min_x, min_y, max_x, max_y)) = dabs_bounds(dabs, w, h) else {
        return;
    };

    // 块网格向外多留一圈，模糊时可以使用相邻块的颜色。
    let bx0 = (min_x.div_euclid(block) - 1) * block;
    let by0 = (min_y.div_euclid(block) - 1) * block;
    let bx1 = (max_x.div_euclid(block) + 2) * block;
    let by1 = (max_y.div_euclid(block) + 2) * block;
    let cols = ((bx1 - bx0) / block).max(1) as usize;
    let rows = ((by1 - by0) / block).max(1) as usize;

    let mut grid = vec![None; cols * rows];
    {
        let data = pixmap.data();
        for row in 0..rows {
            for col in 0..cols {
                let bx = bx0 + col as i32 * block;
                let by = by0 + row as i32 * block;
                grid[row * cols + col] = pixmap_block_average(data, w, h, bx, by, block);
            }
        }
    }
    let smoothed = smooth_block_grid(&grid, cols, rows, blur);

    let data = pixmap.data_mut();
    for dab in dabs {
        let min_x = ((dab.center.x - dab.radius).floor() as i32).clamp(0, w - 1);
        let min_y = ((dab.center.y - dab.radius).floor() as i32).clamp(0, h - 1);
        let max_x = ((dab.center.x + dab.radius).ceil() as i32).clamp(1, w);
        let max_y = ((dab.center.y + dab.radius).ceil() as i32).clamp(1, h);
        if max_x <= min_x || max_y <= min_y {
            continue;
        }
        for y in min_y..max_y {
            let row = ((y - by0) / block) as usize;
            for x in min_x..max_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let dist = (egui::pos2(px, py) - dab.center).length();
                let coverage = (dab.radius + 0.5 - dist).clamp(0.0, 1.0);
                if coverage <= 0.0 {
                    continue;
                }
                let col = ((x - bx0) / block) as usize;
                let Some(avg) = smoothed.get(row * cols + col).and_then(|value| *value) else {
                    continue;
                };
                let i = ((y * w + x) * 4) as usize;
                for c in 0..4 {
                    data[i + c] = (avg[c] + (data[i + c] as f32 - avg[c]) * (1.0 - coverage))
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

/// 所有圆刷落点的像素包围框，已钳制到图片内。
pub(super) fn dabs_bounds(dabs: &[Dab], w: i32, h: i32) -> Option<(i32, i32, i32, i32)> {
    let mut bounds: Option<(i32, i32, i32, i32)> = None;
    for dab in dabs {
        let min_x = (dab.center.x - dab.radius).floor() as i32;
        let min_y = (dab.center.y - dab.radius).floor() as i32;
        let max_x = (dab.center.x + dab.radius).ceil() as i32;
        let max_y = (dab.center.y + dab.radius).ceil() as i32;
        bounds = Some(match bounds {
            None => (min_x, min_y, max_x, max_y),
            Some((x0, y0, x1, y1)) => {
                (x0.min(min_x), y0.min(min_y), x1.max(max_x), y1.max(max_y))
            }
        });
    }
    let (min_x, min_y, max_x, max_y) = bounds?;
    let min_x = min_x.clamp(0, w - 1);
    let min_y = min_y.clamp(0, h - 1);
    let max_x = max_x.clamp(1, w);
    let max_y = max_y.clamp(1, h);
    (max_x > min_x && max_y > min_y).then_some((min_x, min_y, max_x, max_y))
}

/// 对块颜色做 3x3 加权平滑。`blur` 越大，相邻块的影响越强。
pub(super) fn smooth_block_grid(
    grid: &[Option<[f32; 4]>],
    cols: usize,
    rows: usize,
    blur: f32,
) -> Vec<Option<[f32; 4]>> {
    let weight = blur.clamp(0.0, 1.0) * 0.2;
    if weight <= f32::EPSILON {
        return grid.to_vec();
    }
    const NEIGHBORS: [(isize, isize); 8] = [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ];
    let mut out = vec![None; grid.len()];
    for row in 0..rows {
        for col in 0..cols {
            let Some(center) = grid[row * cols + col] else {
                continue;
            };
            let mut sum = center;
            let mut total = 1.0;
            for (dx, dy) in NEIGHBORS {
                let nx = col as isize + dx;
                let ny = row as isize + dy;
                if nx < 0 || ny < 0 || nx >= cols as isize || ny >= rows as isize {
                    continue;
                }
                if let Some(neighbor) = grid[ny as usize * cols + nx as usize] {
                    for c in 0..4 {
                        sum[c] += neighbor[c] * weight;
                    }
                    total += weight;
                }
            }
            for value in &mut sum {
                *value /= total;
            }
            out[row * cols + col] = Some(sum);
        }
    }
    out
}

pub(super) fn image_block_average(
    source: &RgbaImage,
    bx: i32,
    by: i32,
    block: i32,
) -> Option<[f32; 4]> {
    let w = source.width() as i32;
    let h = source.height() as i32;
    let x0 = bx.max(0);
    let y0 = by.max(0);
    let x1 = (bx + block).min(w);
    let y1 = (by + block).min(h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut sum = [0f32; 4];
    let mut count = 0f32;
    for y in y0..y1 {
        for x in x0..x1 {
            let pixel = source.get_pixel(x as u32, y as u32).0;
            for c in 0..4 {
                sum[c] += pixel[c] as f32;
            }
            count += 1.0;
        }
    }
    for value in &mut sum {
        *value /= count;
    }
    Some(sum)
}

/// 马赛克预览的块列表，坐标为源图像素坐标。
///
/// 预览计算需要按块采样整张源图，开销随覆盖面积增长。已提交的操作缓存
/// 这份结果，裁剪等只改变选区的交互就不会每帧重新采样。
pub(super) struct MosaicPreview {
    pub blocks: Vec<(egui::Rect, egui::Color32)>,
}

pub(super) fn build_mosaic_preview(
    source: &RgbaImage,
    dabs: &[Dab],
    block: f32,
    blur: f32,
) -> MosaicPreview {
    let (w, h) = (source.width() as i32, source.height() as i32);
    let block = block.round().max(1.0) as i32;
    let Some((min_x, min_y, max_x, max_y)) = dabs_bounds(dabs, w, h) else {
        return MosaicPreview { blocks: Vec::new() };
    };
    let bx0 = (min_x.div_euclid(block) - 1) * block;
    let by0 = (min_y.div_euclid(block) - 1) * block;
    let bx1 = (max_x.div_euclid(block) + 2) * block;
    let by1 = (max_y.div_euclid(block) + 2) * block;
    let cols = ((bx1 - bx0) / block).max(1) as usize;
    let rows = ((by1 - by0) / block).max(1) as usize;

    // 按每个笔刷的覆盖范围标记块，避免“块数 × 笔刷数”的逐块扫描。
    // 插值后的长轨迹可能有上千个笔刷，逐块遍历会明显拖慢拖拽预览。
    let col_centers: Vec<f32> = (0..cols)
        .map(|col| {
            let bx = bx0 + col as i32 * block;
            (bx.max(0) + (bx + block).min(w)) as f32 * 0.5
        })
        .collect();
    let row_centers: Vec<f32> = (0..rows)
        .map(|row| {
            let by = by0 + row as i32 * block;
            (by.max(0) + (by + block).min(h)) as f32 * 0.5
        })
        .collect();
    let mut masked = vec![false; cols * rows];
    for dab in dabs {
        let min_col = (((dab.center.x - dab.radius) - bx0 as f32) / block as f32).floor() as i32;
        let max_col = (((dab.center.x + dab.radius) - bx0 as f32) / block as f32).ceil() as i32;
        let min_row = (((dab.center.y - dab.radius) - by0 as f32) / block as f32).floor() as i32;
        let max_row = (((dab.center.y + dab.radius) - by0 as f32) / block as f32).ceil() as i32;
        let min_col = min_col.max(0);
        let max_col = max_col.min(cols as i32 - 1);
        let min_row = min_row.max(0);
        let max_row = max_row.min(rows as i32 - 1);
        for row in min_row..=max_row {
            for col in min_col..=max_col {
                let dx = col_centers[col as usize] - dab.center.x;
                let dy = row_centers[row as usize] - dab.center.y;
                if dx * dx + dy * dy <= dab.radius * dab.radius {
                    masked[row as usize * cols + col as usize] = true;
                }
            }
        }
    }

    let mut grid = vec![None; cols * rows];
    for row in 0..rows {
        for col in 0..cols {
            let bx = bx0 + col as i32 * block;
            let by = by0 + row as i32 * block;
            grid[row * cols + col] = image_block_average(source, bx, by, block);
        }
    }
    let smoothed = smooth_block_grid(&grid, cols, rows, blur);

    let mut blocks = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            let bx = bx0 + col as i32 * block;
            let by = by0 + row as i32 * block;
            let x0 = bx.max(0);
            let y0 = by.max(0);
            let x1 = (bx + block).min(w);
            let y1 = (by + block).min(h);
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            if !masked[row * cols + col] {
                continue;
            }
            let Some(avg) = smoothed.get(row * cols + col).and_then(|value| *value) else {
                continue;
            };
            let channel = |value: f32| value.round().clamp(0.0, 255.0) as u8;
            blocks.push((
                egui::Rect::from_min_max(
                    egui::pos2(x0 as f32, y0 as f32),
                    egui::pos2(x1 as f32, y1 as f32),
                ),
                egui::Color32::from_rgba_unmultiplied(
                    channel(avg[0]),
                    channel(avg[1]),
                    channel(avg[2]),
                    channel(avg[3]),
                ),
            ));
        }
    }
    MosaicPreview { blocks }
}

fn pixmap_block_average(
    data: &[u8],
    w: i32,
    h: i32,
    bx: i32,
    by: i32,
    block: i32,
) -> Option<[f32; 4]> {
    let x0 = bx.max(0);
    let y0 = by.max(0);
    let x1 = (bx + block).min(w);
    let y1 = (by + block).min(h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut sum = [0f32; 4];
    let mut count = 0f32;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * w + x) * 4) as usize;
            for c in 0..4 {
                sum[c] += data[i + c] as f32;
            }
            count += 1.0;
        }
    }
    for value in &mut sum {
        *value /= count;
    }
    Some(sum)
}

fn draw_text(
    pixmap: &mut Pixmap,
    fonts: &FontSet,
    pos: egui::Pos2,
    text: &str,
    size: f32,
    font: TextFont,
    color: egui::Color32,
) {
    if text.is_empty() || size < 1.0 {
        return;
    }
    let primary = fonts.pick(font);
    let scale = PxScale::from(size);
    let primary_scaled = primary.as_scaled(scale);
    let ascent = primary_scaled.ascent();
    let line_height = primary_scaled.height().max(size * 1.1);
    let color = color.to_srgba_unmultiplied();

    for (line_idx, line) in text.split('\n').enumerate() {
        let baseline = pos.y + ascent + line_idx as f32 * line_height;
        let mut caret = pos.x;
        for ch in line.chars() {
            let primary_id = primary.glyph_id(ch);
            let (selected, gid) = if primary_id.0 == 0 {
                if let Some(cjk) = &fonts.cjk {
                    let id = cjk.glyph_id(ch);
                    if id.0 != 0 {
                        (cjk, id)
                    } else {
                        (primary, primary_id)
                    }
                } else {
                    (primary, primary_id)
                }
            } else {
                (primary, primary_id)
            };
            let scaled = selected.as_scaled(scale);
            let glyph = gid.with_scale_and_position(scale, point(caret, baseline));
            if let Some(outlined) = scaled.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|x, y, coverage| {
                    let px = bounds.min.x as i32 + x as i32;
                    let py = bounds.min.y as i32 + y as i32;
                    blend_pixel(pixmap, px, py, color, coverage);
                });
            }
            caret += scaled.h_advance(gid);
        }
    }
}

fn blend_pixel(pixmap: &mut Pixmap, x: i32, y: i32, color: [u8; 4], coverage: f32) {
    let w = pixmap.width() as i32;
    let h = pixmap.height() as i32;
    if x < 0 || y < 0 || x >= w || y >= h {
        return;
    }
    let alpha = (color[3] as f32 / 255.0) * coverage.clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return;
    }
    let src = [
        color[0] as f32 * alpha,
        color[1] as f32 * alpha,
        color[2] as f32 * alpha,
        255.0 * alpha,
    ];
    let i = ((y * w + x) * 4) as usize;
    let data = pixmap.data_mut();
    for c in 0..4 {
        data[i + c] = (src[c] + data[i + c] as f32 * (1.0 - alpha))
            .round()
            .clamp(0.0, 255.0) as u8;
    }
}

#[cfg(test)]
mod tests;
