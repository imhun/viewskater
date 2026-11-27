use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;
use image::RgbaImage;

use super::*;

fn session() -> EditSession {
    let source = Arc::new(RgbaImage::new(100, 100));
    let ctx = egui::Context::default();
    let texture = ctx.load_texture(
        "test",
        egui::ColorImage {
            size: [1, 1],
            pixels: vec![egui::Color32::BLACK],
        },
        egui::TextureOptions::NEAREST,
    );
    EditSession::new(
        PathBuf::from("test.png"),
        source,
        texture,
        EditorSettings::default(),
        (0, None),
    )
}

fn arrow(start: egui::Pos2, end: egui::Pos2) -> EditOp {
    EditOp::Arrow {
        start,
        end,
        width: 2.0,
        color: egui::Color32::RED,
    }
}

#[test]
fn history_tracks_saved_state_exactly() {
    let mut s = session();
    assert!(!s.is_dirty());
    assert!(!s.can_undo());
    assert!(!s.can_redo());

    s.push_op(arrow(egui::pos2(1.0, 1.0), egui::pos2(10.0, 10.0)));
    assert!(s.is_dirty());
    assert!(s.can_undo());
    assert!(!s.can_redo());

    s.undo();
    assert!(!s.is_dirty());
    assert!(s.can_redo());
    s.redo();
    assert!(s.is_dirty());

    s.mark_saved();
    assert!(!s.is_dirty());
    s.undo();
    assert!(s.is_dirty());
    s.redo();
    assert!(!s.is_dirty());
}

#[test]
fn new_branch_after_undo_is_dirty_even_with_same_length() {
    let mut s = session();
    s.push_op(arrow(egui::pos2(1.0, 1.0), egui::pos2(5.0, 5.0)));
    s.undo();
    s.push_op(arrow(egui::pos2(2.0, 2.0), egui::pos2(6.0, 6.0)));
    assert!(s.is_dirty());
    assert_eq!(s.active_ops().len(), 1);
}

#[test]
fn crop_changes_view_and_undo_restores_it() {
    let mut s = session();
    let full = s.current_view();
    assert!(s.crop_to(egui::Rect::from_min_max(
        egui::pos2(10.0, 20.0),
        egui::pos2(60.0, 80.0)
    )));
    assert_eq!(
        s.current_view(),
        egui::Rect::from_min_max(egui::pos2(10.0, 20.0), egui::pos2(60.0, 80.0))
    );
    s.undo();
    assert_eq!(s.current_view(), full);
}

#[test]
fn tiny_crop_is_rejected() {
    let mut s = session();
    assert!(!s.crop_to(egui::Rect::from_min_max(
        egui::pos2(10.0, 10.0),
        egui::pos2(12.0, 12.0)
    )));
    assert!(!s.is_dirty());
}

#[test]
fn an_open_text_draft_counts_as_unsaved_work() {
    let mut s = session();
    s.text_draft = Some(TextDraft {
        pos: egui::pos2(10.0, 10.0),
        text: "hello".to_string(),
        target: None,
        original: String::new(),
        size: 24.0,
        font: TextFont::Sans,
        color: egui::Color32::WHITE,
        id: egui::Id::new("draft"),
        focus_requested: false,
    });
    assert!(s.is_dirty());

    assert!(s.commit_text_draft());
    assert!(s.text_draft.is_none());
    assert!(s.is_dirty());
    assert_eq!(s.active_ops().len(), 1);

    s.undo();
    assert!(!s.is_dirty());
}

#[test]
fn size_multipliers_are_ordered_and_positive() {
    let size = egui::vec2(4000.0, 3000.0);
    assert!(stroke_width(SizeValue::new(0.5), size) > 0.0);
    assert!(
        stroke_width(SizeValue::new(0.5), size) < stroke_width(SizeValue::new(1.0), size)
    );
    assert!(
        stroke_width(SizeValue::new(1.0), size) < stroke_width(SizeValue::new(2.0), size)
    );
    assert!(
        mosaic_radius(SizeValue::new(0.5), size) < mosaic_radius(SizeValue::new(2.0), size)
    );
}

#[test]
fn legacy_size_presets_load_as_multipliers() {
    let yaml = "arrow_size: small\narrow_color: [255, 69, 58, 255]\n\
                mosaic_size: large\ntext_size: 20.0\ntext_font: sans\n\
                text_color: [255, 255, 255, 255]\nshape_kind: rectangle\n\
                shape_color: [26, 189, 208, 255]\nshape_width: medium\n\
                shape_filled: false\npen_size: large\npen_color: [255, 214, 10, 255]\n";
    let settings: EditorSettings = serde_yaml::from_str(yaml).expect("legacy settings should load");
    assert_eq!(settings.arrow_size, SizeValue::new(0.5));
    assert_eq!(settings.mosaic_size, SizeValue::new(2.0));
    assert_eq!(settings.shape_width, SizeValue::new(1.0));
    assert_eq!(settings.pen_size, SizeValue::new(2.0));

    let round_trip = serde_yaml::to_string(&settings).expect("settings should serialize");
    let reloaded: EditorSettings =
        serde_yaml::from_str(&round_trip).expect("serialized settings should load");
    assert_eq!(reloaded.arrow_size, SizeValue::new(0.5));
    assert_eq!(reloaded.mosaic_size, SizeValue::new(2.0));
}

fn run_edit_frame(
    ctx: &egui::Context,
    session: &mut EditSession,
    events: Vec<egui::Event>,
) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(400.0, 400.0),
        )),
        events,
        ..Default::default()
    };
    let mut zoom = 1.0;
    let mut pan = egui::Vec2::ZERO;
    let _ = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            session.show(ui, &mut zoom, &mut pan);
        });
    });
}

fn pointer_move(pos: egui::Pos2) -> egui::Event {
    egui::Event::PointerMoved(pos)
}

fn pointer_button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

/// 源图坐标在 400x400 的测试画布中的屏幕坐标。CentralPanel 默认留 8px 边距。
fn source_to_screen(p: egui::Pos2) -> egui::Pos2 {
    let fit = 384.0 / 100.0;
    egui::pos2(200.0, 200.0) + (p - egui::pos2(50.0, 50.0)) * fit
}

#[test]
fn arrow_drag_uses_press_origin_and_undoes() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.tool = Tool::Arrow;

    let start = egui::pos2(20.0, 20.0);
    let end = egui::pos2(80.0, 80.0);
    let screen_start = source_to_screen(start);
    let screen_end = source_to_screen(end);

    run_edit_frame(&ctx, &mut s, vec![]);
    run_edit_frame(
        &ctx,
        &mut s,
        vec![pointer_move(screen_start), pointer_button(screen_start, true)],
    );
    run_edit_frame(&ctx, &mut s, vec![pointer_move(screen_end)]);
    run_edit_frame(
        &ctx,
        &mut s,
        vec![pointer_button(screen_end, false)],
    );

    let ops = s.active_ops();
    assert_eq!(ops.len(), 1);
    let EditOp::Arrow {
        start: got_start,
        end: got_end,
        ..
    } = &ops[0]
    else {
        panic!("{:?}", ops[0]);
    };
    assert!((got_start.x - start.x).abs() < 1.0);
    assert!((got_start.y - start.y).abs() < 1.0);
    assert!((got_end.x - end.x).abs() < 1.0);
    assert!((got_end.y - end.y).abs() < 1.0);
    assert!(s.can_undo());

    s.undo();
    assert!(s.active_ops().is_empty());
    assert!(s.can_redo());
    s.redo();
    assert_eq!(s.active_ops().len(), 1);
}

#[test]
fn crop_drag_updates_the_view_and_undo_restores_it() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.tool = Tool::Crop;

    let start = egui::pos2(10.0, 10.0);
    let end = egui::pos2(60.0, 70.0);
    let screen_start = source_to_screen(start);
    let screen_end = source_to_screen(end);

    run_edit_frame(&ctx, &mut s, vec![]);
    run_edit_frame(
        &ctx,
        &mut s,
        vec![pointer_move(screen_start), pointer_button(screen_start, true)],
    );
    run_edit_frame(&ctx, &mut s, vec![pointer_move(screen_end)]);
    run_edit_frame(
        &ctx,
        &mut s,
        vec![pointer_button(screen_end, false)],
    );

    assert_eq!(
        s.current_view(),
        egui::Rect::from_min_max(start, end)
    );
    s.undo();
    assert_eq!(s.current_view(), egui::Rect::from_min_size(egui::Pos2::ZERO, s.source_size));
}

#[test]
fn crop_can_reach_the_view_edge() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.tool = Tool::Crop;

    run_edit_frame(&ctx, &mut s, vec![]);
    drag_source(
        &ctx,
        &mut s,
        egui::pos2(20.0, 20.0),
        egui::pos2(60.0, 60.0),
        egui::pos2(100.0, 100.0),
    );

    assert_eq!(
        s.current_view(),
        egui::Rect::from_min_max(egui::pos2(20.0, 20.0), egui::pos2(100.0, 100.0))
    );
}

/// 一次完整的按下-拖动-松开，坐标均为源图像素。
fn drag_source(
    ctx: &egui::Context,
    session: &mut EditSession,
    start: egui::Pos2,
    mid: egui::Pos2,
    end: egui::Pos2,
) {
    let start = source_to_screen(start);
    let mid = source_to_screen(mid);
    let end = source_to_screen(end);
    run_edit_frame(
        ctx,
        session,
        vec![pointer_move(start), pointer_button(start, true)],
    );
    run_edit_frame(ctx, session, vec![pointer_move(mid)]);
    run_edit_frame(ctx, session, vec![pointer_move(end)]);
    run_edit_frame(ctx, session, vec![pointer_button(end, false)]);
}

/// 一次完整的按下-松开。
fn click_source(ctx: &egui::Context, session: &mut EditSession, pos: egui::Pos2) {
    let pos = source_to_screen(pos);
    run_edit_frame(ctx, session, vec![pointer_move(pos)]);
    run_edit_frame(
        ctx,
        session,
        vec![pointer_move(pos), pointer_button(pos, true)],
    );
    run_edit_frame(ctx, session, vec![pointer_button(pos, false)]);
}

fn assert_pos_close(actual: egui::Pos2, expected: egui::Pos2) {
    assert!(
        (actual - expected).length() < 0.01,
        "actual {actual:?} != expected {expected:?}"
    );
}

#[test]
fn pen_drag_starts_at_press_origin() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.tool = Tool::Pen;

    let start = egui::pos2(20.0, 20.0);
    let end = egui::pos2(70.0, 65.0);
    run_edit_frame(&ctx, &mut s, vec![]);
    drag_source(&ctx, &mut s, start, egui::pos2(45.0, 42.0), end);

    let expected_width = stroke_width(SizeValue::new(1.0), s.source_size);
    let expected_color = color32(s.options.pen_color);
    let ops = s.active_ops();
    assert_eq!(ops.len(), 1);
    let EditOp::Pen {
        points,
        width,
        color,
    } = &ops[0]
    else {
        panic!("{:?}", ops[0]);
    };
    assert!(points.len() >= 3);
    assert_pos_close(points[0], start);
    assert_pos_close(*points.last().unwrap(), end);
    assert_eq!(*width, expected_width);
    assert_eq!(*color, expected_color);
}

#[test]
fn shape_drag_uses_press_origin_and_options() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.tool = Tool::Shape;
    s.options.shape_kind = ShapeKind::Ellipse;
    s.options.shape_filled = true;

    let start = egui::pos2(15.0, 20.0);
    let end = egui::pos2(65.0, 60.0);
    run_edit_frame(&ctx, &mut s, vec![]);
    drag_source(&ctx, &mut s, start, egui::pos2(40.0, 40.0), end);

    let expected_width = shape_width(SizeValue::new(1.0), s.source_size);
    let expected_color = color32(s.options.shape_color);
    let ops = s.active_ops();
    assert_eq!(ops.len(), 1);
    let EditOp::Shape {
        kind,
        rect,
        width,
        color,
        filled,
    } = &ops[0]
    else {
        panic!("{:?}", ops[0]);
    };
    assert_eq!(*kind, ShapeKind::Ellipse);
    assert_pos_close(rect.min, start);
    assert_pos_close(rect.max, end);
    assert_eq!(*width, expected_width);
    assert_eq!(*color, expected_color);
    assert!(*filled);
}

#[test]
fn mosaic_click_uses_the_preset_radius() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.tool = Tool::Mosaic;
    s.options.mosaic_size = SizeValue::new(2.0);

    let at = egui::pos2(40.0, 60.0);
    run_edit_frame(&ctx, &mut s, vec![]);
    click_source(&ctx, &mut s, at);

    let radius = mosaic_radius(SizeValue::new(2.0), s.source_size);
    let ops = s.active_ops();
    assert_eq!(ops.len(), 1);
    let EditOp::Mosaic { dabs, block, .. } = &ops[0] else {
        panic!("{:?}", ops[0]);
    };
    assert_eq!(dabs.len(), 1);
    assert_pos_close(dabs[0].center, at);
    assert_eq!(dabs[0].radius, radius);
    assert_eq!(*block, mosaic_block(radius));
}

#[test]
fn repeated_mosaic_painting_increases_blur() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.tool = Tool::Mosaic;

    let at = egui::pos2(40.0, 60.0);
    run_edit_frame(&ctx, &mut s, vec![]);
    drag_source(
        &ctx,
        &mut s,
        at,
        at + egui::vec2(5.0, 0.0),
        at + egui::vec2(10.0, 0.0),
    );
    let first = match &s.active_ops()[0] {
        EditOp::Mosaic { blur, .. } => *blur,
        other => panic!("{other:?}"),
    };
    assert_eq!(first, s.options.mosaic_blur);

    drag_source(
        &ctx,
        &mut s,
        at,
        at + egui::vec2(5.0, 0.0),
        at + egui::vec2(10.0, 0.0),
    );
    assert_eq!(s.active_ops().len(), 2);
    let second = match &s.active_ops()[1] {
        EditOp::Mosaic { blur, .. } => *blur,
        other => panic!("{other:?}"),
    };
    assert_eq!(second, (s.options.mosaic_blur + 0.2).clamp(0.0, 1.0));
}

#[test]
fn fast_mosaic_drag_fills_the_gap() {
    let mut dabs = vec![Dab {
        center: egui::pos2(10.0, 10.0),
        radius: 40.0,
    }];
    super::input::extend_mosaic_stroke(&mut dabs, egui::pos2(410.0, 10.0), 40.0);

    assert_eq!(dabs.len(), 41);
    for pair in dabs.windows(2) {
        let gap = pair[1].center.distance(pair[0].center);
        assert!((gap - 10.0).abs() < 0.001, "unexpected dab gap {gap}");
    }
    assert_pos_close(dabs.last().expect("last dab").center, egui::pos2(410.0, 10.0));
}

#[test]
fn mosaic_drag_interpolates_fast_pointer_moves() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.tool = Tool::Mosaic;
    let radius = mosaic_radius(s.options.mosaic_size, s.source_size);
    let start = egui::pos2(10.0, 50.0);
    let end = egui::pos2(90.0, 50.0);

    run_edit_frame(&ctx, &mut s, vec![]);
    drag_source(&ctx, &mut s, start, egui::pos2(50.0, 50.0), end);

    let EditOp::Mosaic { dabs, .. } = &s.active_ops()[0] else {
        panic!("expected mosaic op");
    };
    assert!(dabs.len() > 2);
    for pair in dabs.windows(2) {
        let gap = pair[1].center.distance(pair[0].center);
        assert!(gap <= radius * 0.25 + 0.01, "unexpected dab gap {gap}");
    }
    assert_pos_close(dabs.first().expect("first dab").center, start);
    assert_pos_close(dabs.last().expect("last dab").center, end);
}

#[test]
fn draft_preview_uses_actual_line_style() {
    let s = session();
    let pen = DragDraft::Pen {
        points: vec![egui::pos2(10.0, 10.0), egui::pos2(40.0, 40.0)],
    };
    let EditOp::Pen { width, color, .. } =
        super::input::draft_op(&pen, &s.options, s.source_size, 0.5).expect("pen preview")
    else {
        panic!("expected pen preview");
    };
    assert_eq!(width, stroke_width(s.options.pen_size, s.source_size));
    assert_eq!(color, color32(s.options.pen_color));

    let arrow = DragDraft::Arrow {
        start: egui::pos2(10.0, 10.0),
        current: egui::pos2(40.0, 40.0),
    };
    let EditOp::Arrow { width, color, .. } =
        super::input::draft_op(&arrow, &s.options, s.source_size, 0.5).expect("arrow preview")
    else {
        panic!("expected arrow preview");
    };
    assert_eq!(width, stroke_width(s.options.arrow_size, s.source_size));
    assert_eq!(color, color32(s.options.arrow_color));

    let shape = DragDraft::Shape {
        start: egui::pos2(10.0, 10.0),
        current: egui::pos2(40.0, 40.0),
        kind: ShapeKind::Ellipse,
    };
    let EditOp::Shape {
        width,
        color,
        kind,
        filled,
        ..
    } = super::input::draft_op(&shape, &s.options, s.source_size, 0.5).expect("shape preview")
    else {
        panic!("expected shape preview");
    };
    assert_eq!(width, shape_width(s.options.shape_width, s.source_size));
    assert_eq!(color, color32(s.options.shape_color));
    assert_eq!(kind, ShapeKind::Ellipse);
    assert_eq!(filled, s.options.shape_filled);
}

fn selected_anchor(ctx: &egui::Context, session: &mut EditSession) -> egui::Rect {
    run_edit_frame(ctx, session, vec![]);
    session
        .options_anchor_screen
        .expect("selected marker should have an options anchor")
}

#[test]
fn options_anchor_stays_fixed_while_editing_text_size() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.push_op(EditOp::Text {
        pos: egui::pos2(20.0, 20.0),
        text: "Hello".to_string(),
        size: 20.0,
        font: TextFont::Sans,
        color: egui::Color32::WHITE,
    });
    s.select_op(0);
    let before = selected_anchor(&ctx, &mut s);
    let before_bounds = s.active_ops()[0].bounds();

    s.options.text_size = 60.0;
    assert!(s.apply_options_to_selected());
    assert_ne!(s.active_ops()[0].bounds(), before_bounds);
    assert_eq!(selected_anchor(&ctx, &mut s), before);
}

#[test]
fn options_anchor_stays_fixed_while_editing_shape_and_mosaic_size() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.push_op(EditOp::Shape {
        kind: ShapeKind::Rectangle,
        rect: egui::Rect::from_min_max(egui::pos2(20.0, 20.0), egui::pos2(60.0, 50.0)),
        width: 1.0,
        color: egui::Color32::RED,
        filled: false,
    });
    s.select_op(0);
    let shape_before = selected_anchor(&ctx, &mut s);
    let before_bounds = s.active_ops()[0].bounds();
    s.options.shape_width = SizeValue::new(5.0);
    assert!(s.apply_options_to_selected());
    assert_ne!(s.active_ops()[0].bounds(), before_bounds);
    assert_eq!(selected_anchor(&ctx, &mut s), shape_before);

    let mut s = session();
    s.push_op(EditOp::Mosaic {
        dabs: vec![Dab {
            center: egui::pos2(50.0, 50.0),
            radius: 4.0,
        }],
        block: 2.0,
        blur: 0.5,
    });
    s.select_op(0);
    let mosaic_before = selected_anchor(&ctx, &mut s);
    let before_bounds = s.active_ops()[0].bounds();
    s.options.mosaic_size = SizeValue::new(2.0);
    assert!(s.apply_options_to_selected());
    assert_ne!(s.active_ops()[0].bounds(), before_bounds);
    assert_eq!(selected_anchor(&ctx, &mut s), mosaic_before);
}

#[test]
fn text_click_opens_draft_and_enter_commits_it() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.tool = Tool::Text;

    let at = egui::pos2(30.0, 35.0);
    run_edit_frame(&ctx, &mut s, vec![]);
    click_source(&ctx, &mut s, at);

    let (draft_pos, draft_size, draft_font) = {
        let draft = s.text_draft.as_ref().expect("click should open a text draft");
        (draft.pos, draft.size, draft.font)
    };
    assert_pos_close(draft_pos, at);
    assert_eq!(draft_size, s.options.text_size);
    assert_eq!(draft_font, s.options.text_font);

    run_edit_frame(&ctx, &mut s, vec![]);
    run_edit_frame(&ctx, &mut s, vec![egui::Event::Text("Hi".to_string())]);
    run_edit_frame(
        &ctx,
        &mut s,
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }],
    );

    assert!(s.text_draft.is_none());
    let expected_size = s.options.text_size;
    let expected_font = s.options.text_font;
    let expected_color = color32(s.options.text_color);
    let ops = s.active_ops();
    assert_eq!(ops.len(), 1);
    let EditOp::Text {
        pos,
        text,
        size,
        font,
        color,
    } = &ops[0]
    else {
        panic!("{:?}", ops[0]);
    };
    assert_pos_close(*pos, at);
    assert_eq!(text, "Hi");
    assert_eq!(*size, expected_size);
    assert_eq!(*font, expected_font);
    assert_eq!(*color, expected_color);

    s.undo();
    assert!(s.active_ops().is_empty());
    assert!(!s.is_dirty());
}

#[test]
fn clicking_a_tool_icon_opens_and_toggles_its_options() {
    let mut s = session();

    s.activate_tool(Tool::Arrow);
    assert_eq!(s.tool, Tool::Arrow);
    assert!(s.options_open);

    s.activate_tool(Tool::Arrow);
    assert_eq!(s.tool, Tool::Arrow);
    assert!(!s.options_open);

    s.activate_tool(Tool::Arrow);
    assert!(s.options_open);

    s.activate_tool(Tool::Crop);
    assert_eq!(s.tool, Tool::Crop);
    assert!(!s.options_open);

    s.activate_tool(Tool::Pen);
    assert_eq!(s.tool, Tool::Pen);
    assert!(s.options_open);

    s.set_tool(Tool::None);
    assert!(!s.options_open);
}

#[test]
fn active_tool_button_returns_to_tool_options_after_selecting_another_marker_type() {
    let mut s = session();
    s.activate_tool(Tool::Arrow);
    s.push_op(EditOp::Text {
        pos: egui::pos2(10.0, 10.0),
        text: "Hi".to_string(),
        size: 20.0,
        font: TextFont::Sans,
        color: egui::Color32::WHITE,
    });
    s.select_op(0);
    assert_eq!(s.selected_tool(), Some(Tool::Text));

    s.activate_tool(Tool::Arrow);
    assert_eq!(s.tool, Tool::Arrow);
    assert_eq!(s.selected, None);
    assert!(s.options_open);
}

#[test]
fn hit_test_finds_each_mark_type() {
    let mut s = session();
    s.push_op(EditOp::Arrow {
        start: egui::pos2(10.0, 10.0),
        end: egui::pos2(40.0, 40.0),
        width: 2.0,
        color: egui::Color32::RED,
    });
    s.push_op(EditOp::Shape {
        kind: ShapeKind::Rectangle,
        rect: egui::Rect::from_min_max(egui::pos2(50.0, 50.0), egui::pos2(80.0, 70.0)),
        width: 2.0,
        color: egui::Color32::GREEN,
        filled: false,
    });
    s.push_op(EditOp::Text {
        pos: egui::pos2(5.0, 70.0),
        text: "Hi".to_string(),
        size: 20.0,
        font: TextFont::Sans,
        color: egui::Color32::WHITE,
    });
    s.push_op(EditOp::Mosaic {
        dabs: vec![Dab {
            center: egui::pos2(90.0, 20.0),
            radius: 5.0,
        }],
        block: 2.0,
        blur: 0.0,
    });
    s.push_op(EditOp::Pen {
        points: vec![egui::pos2(20.0, 80.0), egui::pos2(60.0, 80.0)],
        width: 2.0,
        color: egui::Color32::YELLOW,
    });

    assert_eq!(s.hit_test(egui::pos2(20.0, 20.0), 1.0), Some(0));
    assert_eq!(s.hit_test(egui::pos2(60.0, 60.0), 1.0), Some(1));
    assert_eq!(s.hit_test(egui::pos2(10.0, 75.0), 1.0), Some(2));
    assert_eq!(s.hit_test(egui::pos2(90.0, 20.0), 1.0), Some(3));
    assert_eq!(s.hit_test(egui::pos2(40.0, 80.0), 1.0), Some(4));
    assert_eq!(s.hit_test(egui::pos2(95.0, 95.0), 1.0), None);
}

#[test]
fn dragging_a_selected_mark_moves_it_and_undo_restores_it() {
    let ctx = egui::Context::default();
    let mut s = session();
    let original = arrow(egui::pos2(20.0, 20.0), egui::pos2(60.0, 20.0));
    s.push_op(original.clone());
    s.tool = Tool::None;

    run_edit_frame(&ctx, &mut s, vec![]);
    drag_source(
        &ctx,
        &mut s,
        egui::pos2(40.0, 20.0),
        egui::pos2(45.0, 25.0),
        egui::pos2(50.0, 30.0),
    );

    let EditOp::Arrow { start, end, .. } = &s.active_ops()[0] else {
        panic!("{:?}", s.active_ops()[0]);
    };
    assert_pos_close(*start, egui::pos2(30.0, 30.0));
    assert_pos_close(*end, egui::pos2(70.0, 30.0));
    assert_eq!(s.active_ops().len(), 1);
    assert_eq!(s.selected, Some(0));

    s.undo();
    let EditOp::Arrow { start, end, .. } = &s.active_ops()[0] else {
        panic!("{:?}", s.active_ops()[0]);
    };
    assert_pos_close(*start, egui::pos2(20.0, 20.0));
    assert_pos_close(*end, egui::pos2(60.0, 20.0));

    s.redo();
    let EditOp::Arrow { start, end, .. } = &s.active_ops()[0] else {
        panic!("{:?}", s.active_ops()[0]);
    };
    assert_pos_close(*start, egui::pos2(30.0, 30.0));
    assert_pos_close(*end, egui::pos2(70.0, 30.0));
}

#[test]
fn deleting_selected_mark_is_undoable() {
    let mut s = session();
    s.push_op(arrow(egui::pos2(10.0, 10.0), egui::pos2(30.0, 30.0)));
    s.push_op(EditOp::Shape {
        kind: ShapeKind::Ellipse,
        rect: egui::Rect::from_min_max(egui::pos2(40.0, 40.0), egui::pos2(70.0, 70.0)),
        width: 2.0,
        color: egui::Color32::GREEN,
        filled: false,
    });

    s.select_op(1);
    assert!(s.delete_selected());
    assert_eq!(s.active_ops().len(), 1);
    assert!(matches!(s.active_ops()[0], EditOp::Arrow { .. }));
    assert!(s.selected.is_none());

    s.undo();
    assert_eq!(s.active_ops().len(), 2);
    assert!(matches!(s.active_ops()[1], EditOp::Shape { .. }));
    s.redo();
    assert_eq!(s.active_ops().len(), 1);
}

#[test]
fn selected_mark_style_changes_coalesce_and_undo_once() {
    let mut s = session();
    s.push_op(arrow(egui::pos2(10.0, 10.0), egui::pos2(30.0, 30.0)));
    s.mark_saved();
    assert!(!s.is_dirty());

    s.select_op(0);
    s.options.arrow_color = [0, 255, 0, 255];
    assert!(s.apply_options_to_selected());
    s.options.arrow_color = [0, 0, 255, 255];
    assert!(s.apply_options_to_selected());

    let EditOp::Arrow { color, .. } = &s.active_ops()[0] else {
        panic!("{:?}", s.active_ops()[0]);
    };
    assert_eq!(*color, egui::Color32::from_rgb(0, 0, 255));
    assert!(s.is_dirty());

    s.undo();
    let EditOp::Arrow { color, .. } = &s.active_ops()[0] else {
        panic!("{:?}", s.active_ops()[0]);
    };
    assert_eq!(*color, egui::Color32::RED);
    assert!(!s.is_dirty());

    s.redo();
    let EditOp::Arrow { color, .. } = &s.active_ops()[0] else {
        panic!("{:?}", s.active_ops()[0]);
    };
    assert_eq!(*color, egui::Color32::from_rgb(0, 0, 255));
    assert!(s.is_dirty());
}

#[test]
fn editing_existing_text_replaces_it_in_one_history_entry() {
    let mut s = session();
    s.push_op(EditOp::Text {
        pos: egui::pos2(10.0, 10.0),
        text: "old".to_string(),
        size: 20.0,
        font: TextFont::Sans,
        color: egui::Color32::WHITE,
    });
    s.text_draft = Some(TextDraft {
        pos: egui::pos2(10.0, 10.0),
        text: "new".to_string(),
        target: Some(0),
        original: "old".to_string(),
        size: 20.0,
        font: TextFont::Sans,
        color: egui::Color32::WHITE,
        id: egui::Id::new("edit_text"),
        focus_requested: false,
    });

    assert!(s.commit_text_draft());
    let EditOp::Text { text, .. } = &s.active_ops()[0] else {
        panic!("{:?}", s.active_ops()[0]);
    };
    assert_eq!(text, "new");
    assert_eq!(s.active_ops().len(), 1);

    s.undo();
    let EditOp::Text { text, .. } = &s.active_ops()[0] else {
        panic!("{:?}", s.active_ops()[0]);
    };
    assert_eq!(text, "old");
    s.redo();
    let EditOp::Text { text, .. } = &s.active_ops()[0] else {
        panic!("{:?}", s.active_ops()[0]);
    };
    assert_eq!(text, "new");
}

#[test]
fn toolbar_has_no_separate_select_tool() {
    assert_eq!(Tool::ALL.len(), 6);
    assert!(!Tool::ALL.contains(&Tool::None));
}

#[test]
fn click_selects_marker_while_a_drawing_tool_is_active() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.push_op(arrow(egui::pos2(20.0, 20.0), egui::pos2(60.0, 60.0)));
    s.set_tool(Tool::Arrow);

    run_edit_frame(&ctx, &mut s, vec![]);
    click_source(&ctx, &mut s, egui::pos2(30.0, 30.0));

    assert_eq!(s.selected, Some(0));
    assert!(s.options_open);
    assert_eq!(s.active_ops().len(), 1);
}

#[test]
fn selected_marker_drags_with_a_drawing_tool_active() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.push_op(arrow(egui::pos2(20.0, 20.0), egui::pos2(60.0, 60.0)));
    s.set_tool(Tool::Arrow);
    s.select_op(0);

    run_edit_frame(&ctx, &mut s, vec![]);
    drag_source(
        &ctx,
        &mut s,
        egui::pos2(40.0, 40.0),
        egui::pos2(45.0, 45.0),
        egui::pos2(50.0, 50.0),
    );

    assert_eq!(s.active_ops().len(), 1);
    let EditOp::Arrow { start, end, .. } = &s.active_ops()[0] else {
        panic!("expected arrow");
    };
    assert_pos_close(*start, egui::pos2(30.0, 30.0));
    assert_pos_close(*end, egui::pos2(70.0, 70.0));
}

#[test]
fn mosaic_can_paint_over_an_unselected_marker() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.push_op(EditOp::Mosaic {
        dabs: vec![Dab {
            center: egui::pos2(50.0, 50.0),
            radius: 10.0,
        }],
        block: 4.0,
        blur: 0.5,
    });
    s.set_tool(Tool::Mosaic);

    run_edit_frame(&ctx, &mut s, vec![]);
    drag_source(
        &ctx,
        &mut s,
        egui::pos2(45.0, 50.0),
        egui::pos2(55.0, 50.0),
        egui::pos2(65.0, 50.0),
    );

    assert_eq!(s.selected, None);
    assert_eq!(s.active_ops().len(), 2);
    let EditOp::Mosaic { dabs, .. } = &s.active_ops()[1] else {
        panic!("expected new mosaic");
    };
    assert!(dabs.len() > 1);
}

#[test]
fn text_tool_click_selects_existing_text_instead_of_creating_another() {
    let ctx = egui::Context::default();
    let mut s = session();
    s.push_op(EditOp::Text {
        pos: egui::pos2(20.0, 20.0),
        text: "Hi".to_string(),
        size: 20.0,
        font: TextFont::Sans,
        color: egui::Color32::WHITE,
    });
    s.set_tool(Tool::Text);

    run_edit_frame(&ctx, &mut s, vec![]);
    click_source(&ctx, &mut s, egui::pos2(25.0, 25.0));

    assert_eq!(s.selected, Some(0));
    assert!(s.text_draft.is_none());
    assert_eq!(s.active_ops().len(), 1);
}
