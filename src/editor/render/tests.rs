use eframe::egui;
use image::RgbaImage;

use super::*;
use crate::editor::{EditOp, ShapeKind, TextFont};

fn source(size: u32) -> RgbaImage {
    RgbaImage::from_pixel(size, size, image::Rgba([20, 40, 60, 255]))
}

#[test]
fn shape_rasterizes_exactly_at_center() {
    let src = source(40);
    let ops = vec![EditOp::Shape {
        kind: ShapeKind::Rectangle,
        rect: egui::Rect::from_min_max(egui::pos2(10.0, 10.0), egui::pos2(30.0, 30.0)),
        width: 2.0,
        color: egui::Color32::from_rgb(255, 0, 0),
        filled: true,
    }];
    let out = rasterize(
        &src,
        &ops,
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(40.0, 40.0)),
    )
    .unwrap();
    assert_eq!(out.get_pixel(20, 20).0, [255, 0, 0, 255]);
    assert_eq!(out.get_pixel(2, 2).0, [20, 40, 60, 255]);
}

#[test]
fn crop_returns_only_the_selected_area() {
    let src = source(20);
    let ops = vec![EditOp::Crop {
        view: egui::Rect::from_min_max(egui::pos2(5.0, 5.0), egui::pos2(15.0, 15.0)),
    }];
    let out = rasterize(
        &src,
        &ops,
        egui::Rect::from_min_max(egui::pos2(5.0, 5.0), egui::pos2(15.0, 15.0)),
    )
    .unwrap();
    assert_eq!(out.dimensions(), (10, 10));
    assert_eq!(out.get_pixel(0, 0).0, [20, 40, 60, 255]);
}

#[test]
fn arrow_paints_the_tip() {
    let src = RgbaImage::from_pixel(201, 21, image::Rgba([0, 0, 0, 255]));
    let ops = vec![EditOp::Arrow {
        start: egui::pos2(10.0, 10.0),
        end: egui::pos2(190.0, 10.0),
        width: 4.0,
        color: egui::Color32::from_rgb(0, 255, 0),
    }];
    let out = rasterize(
        &src,
        &ops,
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(201.0, 21.0)),
    )
    .unwrap();
    assert_eq!(out.get_pixel(100, 10).0, [0, 255, 0, 255]);
}

#[test]
fn mosaic_changes_pixels_inside_brush_only() {
    let mut src = RgbaImage::new(40, 20);
    for y in 0..20 {
        for x in 0..40 {
            src.put_pixel(x, y, image::Rgba([x as u8 * 5, y as u8 * 10, 0, 255]));
        }
    }
    let ops = vec![EditOp::Mosaic {
        dabs: vec![crate::editor::Dab {
            center: egui::pos2(10.0, 10.0),
            radius: 8.0,
        }],
        block: 4.0,
        blur: 0.0,
    }];
    let out = rasterize(
        &src,
        &ops,
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(40.0, 20.0)),
    )
    .unwrap();
    assert_ne!(out.get_pixel(10, 10).0, src.get_pixel(10, 10).0);
    assert_eq!(out.get_pixel(35, 10).0, src.get_pixel(35, 10).0);
}

#[test]
fn mosaic_blur_smooths_neighboring_blocks() {
    let mut src = RgbaImage::new(40, 20);
    for y in 0..20 {
        for x in 0..40 {
            src.put_pixel(x, y, image::Rgba([x as u8 * 5, y as u8 * 10, 0, 255]));
        }
    }
    let ops = |blur| {
        vec![EditOp::Mosaic {
            dabs: vec![crate::editor::Dab {
                center: egui::pos2(10.0, 10.0),
                radius: 8.0,
            }],
            block: 4.0,
            blur,
        }]
    };
    let view = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(40.0, 20.0));
    let sharp = rasterize(&src, &ops(0.0), view).unwrap();
    let blurred = rasterize(&src, &ops(1.0), view).unwrap();

    assert_ne!(sharp.get_pixel(10, 10).0, blurred.get_pixel(10, 10).0);
    assert_eq!(blurred.get_pixel(35, 10).0, src.get_pixel(35, 10).0);
}

#[test]
fn pen_paints_along_the_path() {
    let src = RgbaImage::from_pixel(60, 30, image::Rgba([0, 0, 0, 255]));
    let ops = vec![EditOp::Pen {
        points: vec![egui::pos2(10.0, 15.0), egui::pos2(50.0, 15.0)],
        width: 4.0,
        color: egui::Color32::from_rgb(0, 255, 0),
    }];
    let out = rasterize(
        &src,
        &ops,
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(60.0, 30.0)),
    )
    .unwrap();
    assert_eq!(out.get_pixel(30, 15).0, [0, 255, 0, 255]);
    assert_eq!(out.get_pixel(30, 28).0, [0, 0, 0, 255]);
}

#[test]
fn text_paints_the_glyph_color() {
    let src = source(160);
    let ops = vec![EditOp::Text {
        pos: egui::pos2(20.0, 40.0),
        text: "A".to_string(),
        size: 60.0,
        font: TextFont::Sans,
        color: egui::Color32::from_rgb(255, 255, 255),
    }];
    let out = rasterize(
        &src,
        &ops,
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(160.0, 160.0)),
    )
    .unwrap();
    let painted = out
        .pixels()
        .filter(|pixel| pixel.0 == [255, 255, 255, 255])
        .count();
    assert!(painted > 20, "只绘制了 {painted} 个纯白像素");
}

#[cfg(target_os = "macos")]
#[test]
fn cjk_text_paints_with_the_system_font() {
    assert!(
        crate::fonts::load_cjk_font_bytes().is_some(),
        "macOS 上应能读取系统中文字体"
    );
    let src = source(160);
    let ops = vec![EditOp::Text {
        pos: egui::pos2(20.0, 40.0),
        text: "中".to_string(),
        size: 60.0,
        font: TextFont::Sans,
        color: egui::Color32::from_rgb(255, 255, 255),
    }];
    let out = rasterize(
        &src,
        &ops,
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(160.0, 160.0)),
    )
    .unwrap();
    let painted = out
        .pixels()
        .filter(|pixel| pixel.0 == [255, 255, 255, 255])
        .count();
    assert!(painted > 20, "中文字形只绘制了 {painted} 个纯白像素");
}
