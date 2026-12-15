//! The OCR back end for `quiet ocr`. A picture (or a PDF's first page) becomes
//! a list of normalized text boxes that `fdl_core::ocr` maps onto fields or
//! joins into plain text. On macOS the system Vision framework does the work
//! (accurate Chinese, no bundled model, no network); elsewhere an installed
//! `tesseract` with `chi_sim` is used. Both are reached from the CLI only — the
//! document engine stays free of platform APIs.
//!
//! Vision's bounding boxes use a bottom-left origin; we convert to top-left so
//! one coordinate convention feeds the core. No temp files: Vision reads the
//! image directly from a file URL.

use crate::fail::{R, fail};
use fdl_core::ocr::Box as TextBox;
use std::path::Path;
#[cfg(target_os = "windows")]
use std::path::PathBuf;

/// Which engine produced the boxes, for the command's JSON output.
pub fn backend_name() -> &'static str {
    if cfg!(target_os = "macos") { "vision" } else { "tesseract" }
}

/// Prefer helpers bundled beside the exe (Windows offline package), fall back
/// to PATH. See src/ocr_engine.rs in the app crate for the matching logic.
#[cfg(target_os = "windows")]
fn bundled_dir(name: &str) -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.join("tools").join(name);
    dir.is_dir().then_some(dir)
}

#[cfg(target_os = "windows")]
fn helper(bundle: &str, rel: &str) -> String {
    match bundled_dir(bundle).map(|d| d.join(rel)) {
        Some(p) if p.is_file() => p.to_string_lossy().into_owned(),
        _ => Path::new(rel).file_name().unwrap_or_default().to_string_lossy().trim_end_matches(".exe").to_string(),
    }
}

#[cfg(not(target_os = "windows"))]
#[allow(dead_code)]
fn helper(_bundle: &str, rel: &str) -> String {
    Path::new(rel).file_name().unwrap_or_default().to_string_lossy().trim_end_matches(".exe").to_string()
}

/// Turn `path` into an image Vision/Tesseract can read: images pass through, a
/// PDF's first page is rasterized to a temporary PNG. Returns (image, temp file
/// to delete afterwards).
pub fn as_image(path: &Path) -> R<(std::path::PathBuf, Option<std::path::PathBuf>)> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let is_pdf = ext == "pdf";
    let is_image = ["png", "jpg", "jpeg", "tiff", "tif", "webp", "bmp", "gif"].contains(&ext.as_str());
    if is_image { return Ok((path.to_path_buf(), None)); }
    if !is_pdf { return Err(fail("unsupported", format!("OCR supports images and PDF, not .{ext}"))); }

    let tmp = std::env::temp_dir().join(format!("quiet-ocr-{}-{}.png", std::process::id(), fdl_core::time::now_ms()));
    #[cfg(target_os = "macos")]
    let tool = ("sips".to_string(), vec!["-s", "format", "png", "-o", tmp.to_str().unwrap_or(""), path.to_str().unwrap_or("")]);
    #[cfg(not(target_os = "macos"))]
    let stem = tmp.with_extension("");
    #[cfg(not(target_os = "macos"))]
    let tool = (helper("poppler", "Library/bin/pdftoppm.exe"), vec!["-f", "1", "-l", "1", "-singlefile", "-png", "-r", "200", path.to_str().unwrap_or(""), stem.to_str().unwrap_or("")]);
    let out = std::process::Command::new(&tool.0).args(&tool.1).output()
        .map_err(|e| fail("ocr", format!("cannot rasterize PDF ({}) : {e}", tool.0)))?;
    if !out.status.success() || !tmp.exists() {
        return Err(fail("ocr", format!("could not read PDF first page: {}", String::from_utf8_lossy(&out.stderr).trim())));
    }
    Ok((tmp.clone(), Some(tmp)))
}

/// Recognize `path` into normalized (top-left origin, 0..1) text boxes.
pub fn recognize(path: &Path) -> R<Vec<TextBox>> {
    if !path.is_file() { return Err(fail("not_found", format!("no image {}", path.display()))); }
    #[cfg(target_os = "macos")]
    { vision(path) }
    #[cfg(not(target_os = "macos"))]
    { tesseract(path) }
}

// ---------------------------------------------------------------------------
// macOS: the system Vision framework through a small Objective-C bridge.
// The bridge returns normalized boxes as JSON; no model is bundled.
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::ffi::{CStr, CString};

    unsafe extern "C" {
        fn seal_vision_ocr(path: *const std::ffi::c_char, min_conf: f64) -> *mut std::ffi::c_char;
        fn seal_vision_free(ptr: *const std::ffi::c_char);
    }

    pub(super) fn recognize(path: &Path) -> R<Vec<TextBox>> {
        let cpath = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| fail("ocr", "path contains a NUL byte"))?;
        unsafe {
            let raw = seal_vision_ocr(cpath.as_ptr(), 0.30);
            if raw.is_null() { return Err(fail("ocr", "Vision returned no result")); }
            let json = CStr::from_ptr(raw).to_string_lossy().into_owned();
            seal_vision_free(raw);
            serde_json::from_str(&json).map_err(|e| fail("ocr", format!("bad Vision output: {e}")))
        }
    }
}

#[cfg(target_os = "macos")]
fn vision(path: &Path) -> R<Vec<TextBox>> { mac::recognize(path) }

// ---------------------------------------------------------------------------
// Other platforms: an installed Tesseract, with TSV so we keep coordinates.
// ---------------------------------------------------------------------------

#[cfg(not(target_os = "macos"))]
fn tesseract(path: &Path) -> R<Vec<TextBox>> {
    #[cfg(target_os = "windows")]
    let tessdata = bundled_dir("tesseract");
    #[cfg(not(target_os = "windows"))]
    let tessdata: Option<PathBuf> = None;
    let mut cmd = std::process::Command::new(helper("tesseract", "tesseract.exe"));
    if let Some(dir) = tessdata {
        cmd.env("TESSDATA_PREFIX", dir.join("tessdata"));
    }
    let out = cmd
        .arg(path).arg("stdout").arg("-l").arg("chi_sim+eng").arg("--psm").arg("11").arg("tsv")
        .output()
        .map_err(|e| fail("ocr", format!("cannot run OCR (tesseract): {e}")))?;
    if !out.status.success() {
        return Err(fail("ocr", String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().unwrap_or_default().split('\t').collect();
    let col = |name: &str| header.iter().position(|h| *h == name);
    let (ct, cc, cl, ctp, cw, ch, ciw, cih) = match (col("text"), col("conf"), col("left"), col("top"), col("width"), col("height"), col("image_width"), col("image_height")) {
        (Some(t), Some(c), Some(l), Some(tp), Some(w), Some(h), Some(iw), Some(ih)) => (t, c, l, tp, w, h, iw, ih),
        _ => return Err(fail("ocr", "unexpected tesseract TSV header")),
    };
    let mut boxes = Vec::new();
    for line in lines {
        let f: Vec<&str> = line.split('\t').collect();
        let max = ct.max(cc).max(cl).max(ctp).max(cw).max(ch).max(ciw).max(cih);
        if f.len() <= max { continue; }
        let word = f[ct].trim();
        if word.is_empty() || word == "-" { continue; }
        let conf: f64 = f[cc].parse().unwrap_or(0.0);
        if conf < 30.0 { continue; }
        let iw: f64 = f[ciw].parse().unwrap_or(1.0);
        let ih: f64 = f[cih].parse().unwrap_or(1.0);
        boxes.push(TextBox {
            text: word.to_string(),
            x: f[cl].parse::<f64>().unwrap_or(0.0) / iw,
            y: f[ctp].parse::<f64>().unwrap_or(0.0) / ih,
            w: f[cw].parse::<f64>().unwrap_or(0.0) / iw,
            h: f[ch].parse::<f64>().unwrap_or(0.0) / ih,
            conf: conf / 100.0,
        });
    }
    Ok(boxes)
}
