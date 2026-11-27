//! 系统 CJK 字体查找，供 UI 字体回退和编辑文本栅格化共用。

#[cfg(target_os = "windows")]
const CJK_PATHS: [&str; 2] = [
    "C:\\Windows\\Fonts\\msyh.ttc",
    "C:\\Windows\\Fonts\\simsun.ttc",
];

#[cfg(target_os = "linux")]
const CJK_PATHS: [&str; 3] = [
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
];

#[cfg(target_os = "macos")]
const CJK_PATHS: [&str; 3] = [
    "/System/Library/Fonts/PingFang.ttc",
    "/System/Library/Fonts/STHeiti Light.ttc",
    "/System/Library/Fonts/Hiragino Sans GB.ttc",
];

/// 按平台列出候选中文字体路径。
pub fn cjk_paths() -> &'static [&'static str] {
    &CJK_PATHS
}

/// 读取第一个可用的中文字体。
pub fn load_cjk_font_bytes() -> Option<Vec<u8>> {
    CJK_PATHS.iter().find_map(|path| std::fs::read(path).ok())
}
