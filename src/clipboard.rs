//! 复制当前图片到系统剪贴板。
//!
//! 解码、旋转和编辑结果栅格化都放到工作线程，避免大图阻塞 UI；剪贴板
//! 写入完成后通过通道把尺寸或错误送回主线程显示提示。

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;

use eframe::egui;
use image::RgbaImage;

use crate::editor::{self, EditOp};
use crate::file_io;

/// 待复制图片的来源快照。
pub(crate) enum ImageSource {
    /// 普通查看模式：从磁盘重新解码，保留原始分辨率。
    File { path: PathBuf, quarter_turns: u8 },
    /// 编辑模式：直接使用编辑会话里的源图、操作和当前裁剪。
    Edited {
        source: Arc<RgbaImage>,
        ops: Vec<EditOp>,
        view: egui::Rect,
    },
}

/// 一次复制任务的结果。
pub(crate) struct CopiedImage {
    pub width: u32,
    pub height: u32,
}

/// 后台复制任务，主线程每帧轮询一次。
pub(crate) struct CopyJob {
    rx: Receiver<Result<CopiedImage, String>>,
}

impl CopyJob {
    pub fn try_finish(&self) -> Option<Result<CopiedImage, String>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err("clipboard worker stopped unexpectedly".to_string()))
            }
        }
    }
}

/// 启动后台复制。`source` 中的编辑操作是启动时的快照，之后继续编辑不会
/// 改变这一次复制的内容。
pub(crate) fn spawn(source: ImageSource) -> Result<CopyJob, String> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("viewskater-copy-image".to_string())
        .spawn(move || {
            let result = render(source).and_then(write_to_clipboard);
            let _ = tx.send(result);
        })
        .map_err(|e| format!("could not start copy worker: {e}"))?;
    Ok(CopyJob { rx })
}

/// 把快照渲染成最终要复制的 RGBA 图。
pub(crate) fn render(source: ImageSource) -> Result<RgbaImage, String> {
    match source {
        ImageSource::File {
            path,
            quarter_turns,
        } => {
            let loaded = file_io::load_image(&path);
            let mut image = loaded
                .image
                .map_err(|e| format!("could not decode {}: {e}", path.display()))?;
            image.apply_orientation(loaded.orientation);
            let rgba = image.into_rgba8();
            Ok(rotate(rgba, quarter_turns))
        }
        ImageSource::Edited { source, ops, view } => editor::render::rasterize(&source, &ops, view),
    }
}

fn rotate(image: RgbaImage, quarter_turns: u8) -> RgbaImage {
    match quarter_turns % 4 {
        1 => image::imageops::rotate90(&image),
        2 => image::imageops::rotate180(&image),
        3 => image::imageops::rotate270(&image),
        _ => image,
    }
}

fn write_to_clipboard(image: RgbaImage) -> Result<CopiedImage, String> {
    let (width, height) = image.dimensions();
    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| format!("clipboard unavailable: {e}"))?;
    clipboard
        .set_image(arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: Cow::Borrowed(image.as_raw()),
        })
        .map_err(|e| format!("could not write image to clipboard: {e}"))?;
    Ok(CopiedImage { width, height })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn temp_dir() -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tmp/clipboard-tests");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn file_source_applies_display_rotation_at_full_resolution() {
        let path = temp_dir().join("rotate.png");
        let mut image = RgbaImage::new(2, 1);
        image.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        image.put_pixel(1, 0, Rgba([0, 255, 0, 255]));
        image.save(&path).unwrap();

        let copied = render(ImageSource::File {
            path,
            quarter_turns: 1,
        })
        .unwrap();

        assert_eq!(copied.dimensions(), (1, 2));
        assert_eq!(copied.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(copied.get_pixel(0, 1).0, [0, 255, 0, 255]);
    }
}
