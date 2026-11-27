//! 编辑结果的编码与原子写入。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;

use eframe::egui;
use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, ImageFormat, RgbaImage};
use tempfile::NamedTempFile;

use super::{render, EditOp};

/// 另存为对话框支持的扩展名。
pub const SAVE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "qoi", "tga",
];

/// JPEG 是有损格式，编辑后必须重新编码。使用最高质量，避免整图被再次压缩得发软。
const JPEG_QUALITY: u8 = 100;

/// 一次保存的结果。
#[derive(Clone, Debug)]
pub struct SavedFile {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub file_size: u64,
}

/// 后台保存任务。
pub struct SaveJob {
    pub rx: Receiver<Result<SavedFile, String>>,
}

impl SaveJob {
    /// 非阻塞地取回后台结果。
    pub fn try_finish(&self) -> Option<Result<SavedFile, String>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("save worker stopped unexpectedly".to_string()))
            }
        }
    }
}

/// 启动后台保存。`view` 是最终裁剪后的画布。
pub fn spawn(
    source: Arc<RgbaImage>,
    ops: Vec<EditOp>,
    view: egui::Rect,
    path: PathBuf,
) -> Result<SaveJob, String> {
    if format_for(&path).is_none() {
        return Err(format!(
            "cannot save this file type: {}",
            path.extension()
                .and_then(|e| e.to_str())
                .unwrap_or("unknown")
        ));
    }
    let (tx, rx) = mpsc::channel();
    let worker_path = path.clone();
    thread::Builder::new()
        .name("viewskater-edit-save".to_string())
        .spawn(move || {
            let result = render::rasterize(&source, &ops, view)
                .and_then(|image| write_image(&image, &worker_path));
            let _ = tx.send(result);
        })
        .map_err(|e| format!("could not start save worker: {e}"))?;
    Ok(SaveJob { rx })
}

/// 该路径的扩展名是否能编码。
pub fn can_encode(path: &Path) -> bool {
    format_for(path).is_some()
}

/// 默认另存为文件名：`photo-edited.jpg`。
pub fn default_save_name(path: &Path) -> String {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("image");
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .filter(|ext| SAVE_EXTENSIONS.iter().any(|s| ext.eq_ignore_ascii_case(s)))
        .unwrap_or("png");
    format!("{stem}-edited.{ext}")
}

fn format_for(path: &Path) -> Option<ImageFormat> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "webp" => Some(ImageFormat::WebP),
        "bmp" => Some(ImageFormat::Bmp),
        "tif" | "tiff" => Some(ImageFormat::Tiff),
        "qoi" => Some(ImageFormat::Qoi),
        "tga" => Some(ImageFormat::Tga),
        _ => None,
    }
}

fn write_image(image: &RgbaImage, path: &Path) -> Result<SavedFile, String> {
    let format =
        format_for(path).ok_or_else(|| format!("unsupported output format: {}", path.display()))?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut tmp = NamedTempFile::new_in(dir)
        .map_err(|e| format!("could not create temporary file in {}: {e}", dir.display()))?;

    encode(image, format, tmp.as_file_mut())?;
    tmp.as_file_mut()
        .sync_all()
        .map_err(|e| format!("could not flush the temporary file: {e}"))?;

    if let Ok(meta) = fs::metadata(path) {
        let _ = tmp.as_file().set_permissions(meta.permissions());
    }

    tmp.persist(path)
        .map_err(|e| format!("could not replace {}: {}", path.display(), e.error))?;

    let file_size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let (width, height) = image.dimensions();
    Ok(SavedFile {
        path: path.to_path_buf(),
        width,
        height,
        file_size,
    })
}

fn encode(image: &RgbaImage, format: ImageFormat, writer: &mut fs::File) -> Result<(), String> {
    match format {
        ImageFormat::Jpeg => {
            let (width, height) = image.dimensions();
            let rgb = flatten_on_white(image);
            let mut encoder = JpegEncoder::new_with_quality(writer, JPEG_QUALITY);
            encoder
                .encode(&rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(|e| format!("JPEG encode failed: {e}"))
        }
        _ => {
            let dynamic = image::DynamicImage::ImageRgba8(image.clone());
            dynamic
                .write_to(writer, format)
                .map_err(|e| format!("{format:?} encode failed: {e}"))
        }
    }
}

fn flatten_on_white(image: &RgbaImage) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(image.width() as usize * image.height() as usize * 3);
    for px in image.pixels() {
        let a = px[3] as f32 / 255.0;
        for c in 0..3 {
            rgb.push(
                (px[c] as f32 * a + 255.0 * (1.0 - a))
                    .round()
                    .clamp(0.0, 255.0) as u8,
            );
        }
    }
    rgb
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn temp_dir() -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tmp/editor-tests");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn png_roundtrip_is_exact() {
        let dir = temp_dir();
        let path = dir.join("roundtrip.png");
        let mut image = RgbaImage::new(3, 2);
        image.put_pixel(1, 1, Rgba([10, 20, 30, 255]));
        write_image(&image, &path).unwrap();
        let loaded = image::open(&path).unwrap().to_rgba8();
        assert_eq!(loaded.dimensions(), (3, 2));
        assert_eq!(loaded.get_pixel(1, 1).0, [10, 20, 30, 255]);
    }

    #[test]
    fn default_name_keeps_supported_extension() {
        assert_eq!(
            default_save_name(Path::new("/a/photo.jpeg")),
            "photo-edited.jpeg"
        );
        assert_eq!(
            default_save_name(Path::new("/a/photo.jxl")),
            "photo-edited.png"
        );
    }

    #[test]
    fn jxl_cannot_be_overwritten() {
        assert!(!can_encode(Path::new("a.jxl")));
        assert!(can_encode(Path::new("a.PNG")));
    }

    #[test]
    fn saving_a_crop_writes_only_the_selected_area() {
        let dir = temp_dir();
        let path = dir.join("crop-save.png");
        let source = Arc::new(RgbaImage::from_pixel(40, 30, Rgba([1, 2, 3, 255])));
        let view = egui::Rect::from_min_max(egui::pos2(10.0, 5.0), egui::pos2(30.0, 25.0));
        let ops = vec![EditOp::Crop { view }];
        let job = spawn(source, ops, view, path.clone()).unwrap();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let saved = loop {
            if let Some(result) = job.try_finish() {
                break result.expect("保存失败");
            }
            assert!(
                std::time::Instant::now() < deadline,
                "保存任务 10 秒内未完成"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        };

        assert_eq!((saved.width, saved.height), (20, 20));
        let loaded = image::open(&path).unwrap().to_rgba8();
        assert_eq!(loaded.dimensions(), (20, 20));
        assert_eq!(loaded.get_pixel(0, 0).0, [1, 2, 3, 255]);
        assert_eq!(loaded.get_pixel(19, 19).0, [1, 2, 3, 255]);
    }

    fn jpeg_error(image: &RgbaImage, quality: u8) -> f64 {
        let (width, height) = image.dimensions();
        let rgb = flatten_on_white(image);
        let mut encoded = Vec::new();
        JpegEncoder::new_with_quality(&mut encoded, quality)
            .encode(&rgb, width, height, ExtendedColorType::Rgb8)
            .unwrap();
        let decoded = image::load_from_memory_with_format(&encoded, ImageFormat::Jpeg)
            .unwrap()
            .to_rgba8();
        let total: u64 = image
            .pixels()
            .zip(decoded.pixels())
            .map(|(a, b)| {
                (0..3)
                    .map(|c| u64::from(a[c].abs_diff(b[c])))
                    .sum::<u64>()
            })
            .sum();
        total as f64 / (width as f64 * height as f64 * 3.0)
    }

    #[test]
    fn jpeg_save_quality_preserves_fine_detail() {
        let mut image = RgbaImage::new(64, 64);
        for y in 0..64 {
            for x in 0..64 {
                let value = if (x + y) % 2 == 0 { 0 } else { 255 };
                image.put_pixel(x, y, Rgba([value, value, value, 255]));
            }
        }
        assert!(jpeg_error(&image, JPEG_QUALITY) < jpeg_error(&image, 92));
    }

    #[test]
    fn png_save_through_rasterize_is_pixel_exact() {
        let dir = temp_dir();
        let path = dir.join("exact-source.png");
        let mut source = RgbaImage::new(32, 32);
        for y in 0..32 {
            for x in 0..32 {
                source.put_pixel(
                    x,
                    y,
                    Rgba([
                        (x * 7 % 256) as u8,
                        (y * 11 % 256) as u8,
                        ((x + y) * 13 % 256) as u8,
                        255,
                    ]),
                );
            }
        }
        let view = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(source.width() as f32, source.height() as f32),
        );
        let job = spawn(Arc::new(source.clone()), Vec::new(), view, path.clone()).unwrap();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let saved = loop {
            if let Some(result) = job.try_finish() {
                break result.expect("保存失败");
            }
            assert!(
                std::time::Instant::now() < deadline,
                "保存任务 10 秒内未完成"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        };

        assert_eq!((saved.width, saved.height), (32, 32));
        let loaded = image::open(&path).unwrap().to_rgba8();
        assert_eq!(loaded.dimensions(), (32, 32));
        for (a, b) in source.pixels().zip(loaded.pixels()) {
            assert_eq!(a, b);
        }
    }
}
