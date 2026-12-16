//! OCR engine for the app's 导入并识别 (import-and-recognize) action.
//!
//! The platform recognition lives here, in the app crate, so the document
//! engine (`fdl_core`) stays free of platform APIs and the CLI keeps its own
//! copy. On macOS the system Vision framework recognizes Chinese accurately
//! with no bundled model and no network; a tiny Objective-C bridge returns
//! normalized text boxes as JSON. Elsewhere an installed `tesseract` with
//! `chi_sim` is used. A PDF's first page is rasterized before recognition.

use fdl_core::ocr::Box as TextBox;
use std::path::{Path, PathBuf};

/// The engine doing the recognition, for the result toast.
pub(crate) fn backend_name() -> &'static str {
    if cfg!(target_os = "macos") { "Vision" } else { "Tesseract" }
}

/// Directory holding helpers bundled beside the executable on Windows
/// (`tesseract/`, `poppler/`), so recognition and PDF rasterization work
/// fully offline after install. Returns `None` on macOS (system tools) and
/// when the exe path cannot be determined.
#[cfg(target_os = "windows")]
fn bundled_dir(name: &str) -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.join("tools").join(name);
    dir.is_dir().then_some(dir)
}

/// Resolve an external helper: prefer the copy bundled in `tools/<bundle>/`
/// next to the exe; fall back to the bare name so a developer machine with
/// tools on PATH still works. macOS keeps using its system tools.
#[cfg(target_os = "windows")]
fn helper(bundle: &str, rel: &str) -> String {
    let bundled = bundled_dir(bundle).map(|d| d.join(rel));
    match bundled {
        Some(p) if p.is_file() => p.to_string_lossy().into_owned(),
        // Fallback for developers with tools on PATH: strip any subpath and .exe.
        _ => Path::new(rel).file_name().unwrap_or_default().to_string_lossy().trim_end_matches(".exe").to_string(),
    }
}

#[cfg(not(target_os = "windows"))]
#[allow(dead_code)]
fn helper(_bundle: &str, rel: &str) -> String {
    Path::new(rel).file_name().unwrap_or_default().to_string_lossy().trim_end_matches(".exe").to_string()
}

/// Turn `path` into an image the recognizer can read: images pass through; a
/// PDF's first page is rasterized to a temporary PNG that the caller deletes.
pub(crate) fn as_image(path: &Path) -> anyhow::Result<(PathBuf, Option<PathBuf>)> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let is_pdf = ext == "pdf";
    let is_image = ["png", "jpg", "jpeg", "tiff", "tif", "webp", "bmp", "gif"].contains(&ext.as_str());
    if is_image { return Ok((path.to_path_buf(), None)); }
    anyhow::ensure!(is_pdf, "OCR 支持图片和 PDF，不支持 .{ext}");

    let tmp = std::env::temp_dir().join(format!("quiet-ocr-{}-{}.png", std::process::id(), fdl_core::time::now_ms()));
    #[cfg(target_os = "macos")]
    let tool = ("sips".to_string(), vec!["-s", "format", "png", "-o", tmp.to_str().unwrap_or(""), path.to_str().unwrap_or("")]);
    #[cfg(not(target_os = "macos"))]
    let stem = tmp.with_extension("");
    #[cfg(not(target_os = "macos"))]
    let tool = (helper("poppler", "bin/pdftoppm.exe"), vec!["-f", "1", "-l", "1", "-singlefile", "-png", "-r", "200", path.to_str().unwrap_or(""), stem.to_str().unwrap_or("")]);
    let out = std::process::Command::new(&tool.0).args(&tool.1).output()
        .map_err(|e| anyhow::anyhow!("无法转换 PDF 首页（{}）：{e}", tool.0))?;
    anyhow::ensure!(out.status.success() && tmp.exists(), "无法读取 PDF 首页：{}", String::from_utf8_lossy(&out.stderr).trim());
    Ok((tmp.clone(), Some(tmp)))
}

/// Where a PDF's cached first-page thumbnail lives: a hidden `.thumbs` folder
/// beside the original, so neither the PDF listing nor the picture scanner
/// mistakes it for a document or a photo.
pub(crate) fn thumbnail_path(pdf: &Path) -> PathBuf {
    let dir = pdf.parent().unwrap_or_else(|| Path::new("."));
    let stem = pdf.file_stem().and_then(|s| s.to_str()).unwrap_or("原件");
    dir.join(".thumbs").join(format!("{stem}.png"))
}

/// Render a PDF's first page to a small PNG for the folder's cards / list rows.
/// Cached next to the original and rebuilt when the original is newer. Uses
/// `sips` on macOS (the same converter OCR rasterization uses), `pdftoppm`
/// elsewhere.
pub(crate) fn ensure_thumbnail(pdf: &Path) -> Option<PathBuf> {
    let thumb = thumbnail_path(pdf);
    let fresh = std::fs::metadata(&thumb).ok()
        .and_then(|m| m.modified().ok())
        .zip(std::fs::metadata(pdf).ok().and_then(|m| m.modified().ok()))
        .is_some_and(|(t, p)| t >= p);
    if fresh { return Some(thumb); }
    if let Some(parent) = thumb.parent() { let _ = std::fs::create_dir_all(parent); }
    #[cfg(target_os = "macos")]
    let tool = ("sips".to_string(), vec!["-s", "format", "png", "-Z", "480", "-o",
        thumb.to_str().unwrap_or(""), pdf.to_str().unwrap_or("")]);
    #[cfg(not(target_os = "macos"))]
    let stem = thumb.with_extension("");
    #[cfg(not(target_os = "macos"))]
    let tool = (helper("poppler", "bin/pdftoppm.exe"), vec!["-f", "1", "-l", "1", "-singlefile", "-png", "-r", "72",
        pdf.to_str().unwrap_or(""), stem.to_str().unwrap_or("")]);
    let out = std::process::Command::new(&tool.0).args(&tool.1).output().ok()?;
    if out.status.success() && thumb.exists() { Some(thumb) } else { None }
}

/// A larger cached rendering for Quiet's in-app preview (the card thumbnail is
/// only 480 px and would look soft when the PDF fills the window).
pub(crate) fn preview_path(pdf: &Path) -> PathBuf {
    let dir = pdf.parent().unwrap_or_else(|| Path::new("."));
    let stem = pdf.file_stem().and_then(|s| s.to_str()).unwrap_or("原件");
    dir.join(".thumbs").join(format!("{stem}@preview.png"))
}

/// Render the first page at a readable size, cached beside the small thumbnail.
pub(crate) fn ensure_preview(pdf: &Path) -> Option<PathBuf> {
    let preview = preview_path(pdf);
    let fresh = std::fs::metadata(&preview).ok()
        .and_then(|m| m.modified().ok())
        .zip(std::fs::metadata(pdf).ok().and_then(|m| m.modified().ok()))
        .is_some_and(|(t, p)| t >= p);
    if fresh { return Some(preview); }
    if let Some(parent) = preview.parent() { let _ = std::fs::create_dir_all(parent); }
    #[cfg(target_os = "macos")]
    let tool = ("sips".to_string(), vec!["-s", "format", "png", "-Z", "1800", "-o",
        preview.to_str().unwrap_or(""), pdf.to_str().unwrap_or("")]);
    #[cfg(not(target_os = "macos"))]
    let stem = preview.with_extension("");
    #[cfg(not(target_os = "macos"))]
    let tool = (helper("poppler", "bin/pdftoppm.exe"), vec!["-f", "1", "-l", "1", "-singlefile", "-png", "-r", "150",
        pdf.to_str().unwrap_or(""), stem.to_str().unwrap_or("")]);
    let out = std::process::Command::new(&tool.0).args(&tool.1).output().ok()?;
    if out.status.success() && preview.exists() { Some(preview) } else { None }
}

/// Generate thumbnails for every PDF already in the archive. Run once on a
/// background thread at startup so older archives get cards too.
pub(crate) fn ensure_all_thumbnails(root: &Path) -> usize {
    let mut n = 0;
    let Ok(years) = std::fs::read_dir(root) else { return 0 };
    for year in years.flatten() {
        if !year.file_type().is_ok_and(|t| t.is_dir()) { continue }
        let Ok(months) = std::fs::read_dir(year.path()) else { continue };
        for month in months.flatten() {
            if !month.file_type().is_ok_and(|t| t.is_dir()) { continue }
            let Ok(files) = std::fs::read_dir(month.path()) else { continue };
            for f in files.flatten() {
                let p = f.path();
                if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
                    if ensure_thumbnail(&p).is_some() { n += 1; }
                    let _ = ensure_preview(&p);
                }
            }
        }
    }
    n
}

/// Split a `YYYY-MM`-like label into its year and two-digit month.
fn parse_year_month(s: &str) -> Option<(String, String)> {
    let b = s.as_bytes();
    if b.len() != 7
        || !b[0..4].iter().all(|c| c.is_ascii_digit())
        || (b[4] != b'-' && b[4] != b'/' && b[4] != b'.')
        || !b[5..7].iter().all(|c| c.is_ascii_digit())
    { return None; }
    let month: u32 = s[5..7].parse().ok()?;
    if !(1..=12).contains(&month) { return None; }
    Some((s[0..4].to_string(), format!("{month:02}")))
}

/// (year, month) from the recognized 备案时间, or the current month when it is
/// blank or unreadable (handwritten dates are deliberately left empty).
fn recognized_year_month(values: &std::collections::BTreeMap<String, String>) -> (String, String) {
    if let Some(v) = values.get("备案时间") {
        let t = v.trim();
        // 备案时间 can be a full date (2013-11-01 / 2013/11/01 / 2013.11.01)
        // or just YYYY-MM. parse_year_month accepts exactly 7 chars, so take
        // the leading YYYY-MM before handing it over.
        if let Some(ym) = t.get(..7).and_then(parse_year_month) { return ym; }
    }
    let (y, m, _, _, _) = fdl_core::time::civil(fdl_core::time::now());
    (format!("{y:04}"), format!("{m:02}"))
}

/// Where the originals live: ~/Documents/公章原件/<年>/<月>/.
pub(crate) fn archive_root() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| fdl_core::store::Store::active_dir())
        .join("Documents").join("公章原件")
}

/// Where 公章印模登记.sqlite lives. This must not follow the sidebar's active
/// folder: clicking a year folder used to make the next OCR write a second,
/// empty database inside that year. Prefer the top folder that already owns
/// the database, then the first top folder, then the legacy library.
fn database_root() -> PathBuf {
    use fdl_core::top_folders::TopFolders;
    let (entries, _) = TopFolders::entries();
    if let Some(e) = entries.iter().find(|e| e.path.join("公章印模登记.sqlite").is_file()) {
        return e.path.clone();
    }
    entries.first().map(|e| e.path.clone())
        .unwrap_or_else(|| fdl_core::store::Store::legacy_dir())
}

fn canonical_path(p: &Path) -> PathBuf {
    fdl_core::top_folders::plain(p.canonicalize().unwrap_or_else(|_| p.to_path_buf()))
}

/// The key an archived file's path is stored under in the row set (forward slashes).
pub(crate) fn archived_pdf_row_key(pdf: &Path) -> String {
    canonical_path(pdf).to_string_lossy().replace('\\', "/")
}

/// Canonical paths (forward slashes) of originals that still have a registration
/// row pointing at them. The 原件 cell stores the file's absolute path; a PDF on
/// disk whose path is absent here has had its row deleted. Loaded once per render
/// so a folder with many originals does not reopen the database for every card.
pub(crate) fn archived_pdf_has_row(pdf: &Path) -> bool {
    archived_pdf_row_set().contains(&archived_pdf_row_key(pdf))
}

pub(crate) fn archived_pdf_row_set() -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let db = database_root().join("公章印模登记.sqlite");
    if !db.is_file() { return out; }
    let Ok(base) = fdl_core::table::sqlite::load(&db) else { return out; };
    let Some(t) = base.tables.iter().find(|t| t.name == "公章印模登记") else { return out; };
    let Some(fid) = t.field_named("原件").map(|f| f.id) else { return out; };
    for r in &t.records {
        if let fdl_core::table::Value::Files(files) = r.get(fid) {
            for a in files {
                let got = std::path::Path::new(&a.path);
                out.insert(archived_pdf_row_key(got));
            }
        }
    }
    out
}

/// Whether two files already hold the same bytes (a repeated migration must
/// not make a `-2` copy of an original it filed on an earlier launch).
fn files_equal(a: &Path, b: &Path) -> bool {
    match (std::fs::read(a), std::fs::read(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// A copy in `dir` that never overwrites an earlier original with the same name.
/// Sanitize one title part so it is safe as a macOS/Windows filename.
fn title_part(s: &str) -> String {
    s.trim().chars().map(|c| match c {
        '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
        _ => c,
    }).collect::<String>().trim_matches(|c: char| c == '.' || c.is_whitespace()).to_string()
}

/// 区县 from 单位详细地址: the leading `淄博高新区 / 周村区 / …县` token, e.g.
/// 淄博高新区四宝山办事处 → 淄博高新区; 周村区309国道… → 周村区. Empty when absent.
fn district_of(address: &str) -> String {
    // 地级市名 + 区/县，止于第一个非汉字或常见分界字。顺序放长后缀在前，避免「淄博高新区」截成「淄博高」。
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^([\p{Han}]{2,8}?)(自治县|高新区|开发区|新区|区|县)").unwrap()
    });
    let Some(caps) = RE.captures(address.trim()) else { return String::new() };
    let (Some(head), Some(tail)) = (caps.get(1), caps.get(2)) else { return String::new() };
    // 山东省淄博市张店区 → 张店区；淄博高新区 → 淄博高新区
    let head = head.as_str();
    let short = head.rsplit(|c| c == '市' || c == '省').next().unwrap_or(head);
    let short = if short.chars().count() > 4 {
        short.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<String>()
    } else { short.to_string() };
    if short.is_empty() { String::new() } else { format!("{short}{}", tail.as_str()) }
}

/// 上传的 PDF 标题：单位名称（中文）+ 区县 + 备案时间，缺项跳过，全空回退原文件名。
pub(crate) fn archive_title(values: &std::collections::BTreeMap<String, String>, original: &Path) -> String {
    let get = |k: &str| values.get(k).map(|s| title_part(s)).filter(|s| !s.is_empty()).unwrap_or_default();
    let unit = get("单位名称（中文）");
    let address = values.get("单位详细地址").map(|s| s.as_str()).unwrap_or("");
    let district = title_part(&district_of(address));
    let date = get("备案时间");
    let stem = [unit, district, date].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("-");
    if stem.is_empty() {
        original.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "原件".into())
    } else {
        format!("{stem}.pdf")
    }
}

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let dst = dir.join(name);
    if !dst.exists() { return dst; }
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("原件");
    let ext = p.extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
    for n in 2..10_000 {
        let candidate = dir.join(format!("{stem}-{n}{ext}"));
        if !candidate.exists() { return candidate; }
    }
    dir.join(format!("{stem}-{}{ext}", fdl_core::time::now_ms()))
}

/// Register the given folders as top-level sidebar folders. Quiet only lists
/// registered folders: registering both the year and its month makes 11 appear
/// in the sidebar, where the app nests it under its parent year. Old
/// `YYYY-MM` top-level entries are dropped; their files are kept.
fn ensure_top_folders(dirs: &[&Path], archive_root: Option<&Path>) -> anyhow::Result<()> {
    use fdl_core::top_folders::TopFolders;
    let (entries, fixed) = TopFolders::entries();
    let wanted: Vec<PathBuf> = dirs.iter().map(|d| canonical_path(d)).collect();
    let root = archive_root.map(canonical_path);
    let mut tops = TopFolders::open_with(entries, fixed, |e| {
        fdl_core::store::Store::open_top_folder_as(&e.path, &e.key)
    });
    let stale: Vec<String> = tops.folders.iter()
        .filter(|r| {
            let Some(root) = &root else { return false };
            let p = canonical_path(&r.path);
            !wanted.contains(&p) && p.starts_with(root)
                && p.file_name().and_then(|n| n.to_str()).and_then(|n| parse_year_month(n)).is_some()
        })
        .map(|r| r.key.clone())
        .collect();
    for key in stale { let _ = tops.remove(&key); }
    for dir in wanted {
        if tops.folders.iter().any(|r| canonical_path(&r.path) == dir) { continue; }
        match tops.add(&dir) {
            Ok(_) => {}
            Err(e) => return Err(anyhow::anyhow!("注册侧栏文件夹失败：{e}")),
        }
    }
    Ok(())
}

/// Register every existing 年/月 archive folder at startup. Uploading registers
/// the folders it creates; this catches archives left on disk after a restart
/// (or an older build) so the sidebar always shows the month folders.
fn register_existing_archive_folders(root: &Path) -> anyhow::Result<usize> {
    let mut count = 0;
    let Ok(years) = std::fs::read_dir(root) else { return Ok(0) };
    for year in years.flatten() {
        if !year.file_type().is_ok_and(|t| t.is_dir()) { continue; }
        let year_name = year.file_name().to_string_lossy().into_owned();
        if year_name.len() != 4 || !year_name.bytes().all(|b| b.is_ascii_digit()) { continue; }
        let year_dir = year.path();
        let mut found_month = false;
        if let Ok(months) = std::fs::read_dir(&year_dir) {
            for month in months.flatten() {
                if !month.file_type().is_ok_and(|t| t.is_dir()) { continue; }
                let name = month.file_name().to_string_lossy().into_owned();
                let Ok(m) = name.parse::<u32>() else { continue };
                if !(1..=12).contains(&m) { continue; }
                let month_dir = month.path();
                ensure_top_folders(&[&year_dir, &month_dir], Some(root))?;
                count += 1;
                found_month = true;
            }
        }
        if !found_month { ensure_top_folders(&[&year_dir], Some(root))?; }
    }
    Ok(count)
}

/// Move earlier `YYYY-MM` originals into `YYYY/MM` and repoint their 原件 cells.
/// This is a copy, never a delete: an old folder keeps its file and `.quiet/`.
fn migrate_legacy_archives_in(
    root: &Path,
    base: &mut fdl_core::table::Base,
    dirty: &mut fdl_core::table::Dirty,
) -> anyhow::Result<usize> {
    use fdl_core::table::{Attachment, BaseOp, Op, Value as Cell};

    let mut moves: Vec<(PathBuf, PathBuf)> = vec![];
    if root.is_dir() {
        for entry in std::fs::read_dir(root)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() { continue }
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some((year, month)) = parse_year_month(&name) else { continue };
            let old = entry.path();
            let year_dir = root.join(&year);
            let new = year_dir.join(&month);
            std::fs::create_dir_all(&new)?;
            for file in std::fs::read_dir(&old)? {
                let file = file?;
                if !file.file_type()?.is_file() { continue }
                let file_name = file.file_name().to_string_lossy().into_owned();
                if file_name.starts_with('.') { continue }
                let candidate = new.join(&file_name);
                if candidate.exists() && files_equal(&candidate, &file.path()) { continue }
                let dst = if candidate.exists() { unique_path(&new, &file_name) } else { candidate };
                std::fs::copy(file.path(), &dst)?;
            }
            let _ = ensure_top_folders(&[&year_dir, &new], Some(root));
            moves.push((old, new));
        }
    }
    if moves.is_empty() { return Ok(0); }

    let Some(tid) = base.tables.iter().find(|t| t.name == "公章印模登记").map(|t| t.id) else { return Ok(moves.len()) };
    let Some(fid) = base.table(tid).and_then(|t| t.field_named("原件")).map(|f| f.id) else { return Ok(moves.len()) };
    let mut cells = vec![];
    if let Some(t) = base.table(tid) {
        for rec in &t.records {
            let Cell::Files(files) = rec.get(fid) else { continue };
            let mut files: Vec<Attachment> = files.clone();
            let mut changed = false;
            for a in &mut files {
                let p = PathBuf::from(&a.path);
                for (old, new) in &moves {
                    if let Ok(rel) = p.strip_prefix(old) {
                        a.path = new.join(rel).to_string_lossy().replace('\\', "/");
                        changed = true;
                        break;
                    }
                }
            }
            if changed { cells.push((rec.id, fid, Cell::Files(files))); }
        }
    }
    if !cells.is_empty() {
        let _ = base.apply(BaseOp::Table(tid, Op::SetCells(cells)), dirty);
    }
    Ok(moves.len())
}

/// Run the `YYYY-MM` → `YYYY/MM` migration once at startup.
pub(crate) fn migrate_legacy_archives() -> anyhow::Result<usize> {
    use fdl_core::table::sqlite;
    let db = database_root().join("公章印模登记.sqlite");
    let archive = archive_root();
    crate::logging::write(&format!(
        "OCR 归档检查：{} ({}) · {} ({})",
        db.display(), db.exists(), archive.display(), archive.is_dir()
    ));
    let registered = register_existing_archive_folders(&archive)?;
    crate::logging::write(&format!("OCR 侧栏注册：{registered} 个月份目录"));
    // Older archives have no cached thumbs: build them off the UI thread.
    {
        let root = archive.clone();
        std::thread::spawn(move || {
            let n = ensure_all_thumbnails(&root);
            if n > 0 { crate::logging::write(&format!("OCR 首页缩略图：生成 {n} 个")); }
        });
    }
    if !db.exists() { return Ok(0); }
    let (mut base, mut dirty) = sqlite::load_marked(&db)?;
    let n = migrate_legacy_archives_in(&archive, &mut base, &mut dirty)?;
    if n > 0 { sqlite::save(&db, &base, &dirty)?; }
    crate::logging::write(&format!("OCR 归档迁移：{n} 个旧月份目录"));
    Ok(n)
}

/// Archive one recognition into the library's 《公章印模登记》 数据表.
///
/// The file is a real Quiet database (`table::sqlite`) at the library root, so
/// the app lists it like any other 数据表: 42 text fields plus an 原件 attachment
/// field, one row per upload. The original PDF / picture is copied into the
/// library's assets and linked from that row, so it travels with the library.
/// Returns (file name, row count, newly created).
pub(crate) fn archive_to_database(
    values: &std::collections::BTreeMap<String, String>,
    original: &Path,
) -> anyhow::Result<(String, usize, bool)> {
    // A fresh upload: copy the original into the archive first (with a unique
    // name), then create its row.
    let archive = archive_root();
    let (year, month) = recognized_year_month(values);
    let name = archive_title(values, original);
    let year_dir = archive.join(&year);
    let folder = year_dir.join(&month);
    std::fs::create_dir_all(&folder).map_err(|e| anyhow::anyhow!("创建原件目录失败：{e}"))?;
    let _ = ensure_top_folders(&[&year_dir, &folder], Some(&archive));
    let dst = unique_path(&folder, &name);
    std::fs::copy(original, &dst).map_err(|e| anyhow::anyhow!("归档原件失败：{e}"))?;
    // Cache the first page so the folder's cards / list rows can show a thumb,
    // and a larger rendering for the in-app preview.
    let _ = ensure_thumbnail(&dst);
    let _ = ensure_preview(&dst);
    archive_row(values, &dst, &name)
}

/// Re-recognize an original that is already filed in the archive (its 数据表 row was
/// deleted). No file copy — the PDF is where it belongs; just write a fresh row
/// pointing at the existing file. Used by the folder page's 「重新识别」 button.
pub(crate) fn rearchive_to_database(
    values: &std::collections::BTreeMap<String, String>,
    archived: &Path,
) -> anyhow::Result<(String, usize, bool)> {
    let _ = ensure_thumbnail(archived);
    let _ = ensure_preview(archived);
    let name = archived.file_name().and_then(|s| s.to_str()).unwrap_or("原件");
    archive_row(values, archived, name)
}

/// 旧库没有「登记状态」时补上这个计算字段：原件附件被删显示「已删除」，再加回来显示「正常」。
fn add_status_field(base: &mut fdl_core::table::Base, dirty: &mut fdl_core::table::Dirty) {
    use fdl_core::table::{BaseOp, Field, FieldOpts, FieldType, Op};
    let Some(tid) = base.tables.first().map(|t| t.id) else { return };
    if base.table(tid).is_some_and(|t| t.field_named("登记状态").is_some()) { return }
    let field = Field {
        id: base.new_id(), name: "登记状态".into(), ty: FieldType::Formula,
        opts: FieldOpts { formula: "IF(ISBLANK({原件}),\"已删除\",\"正常\")".into(), ..Default::default() },
        desc: String::new(),
    };
    let at = base.table(tid).map(|t| t.fields.len()).unwrap_or(0);
    let _ = base.apply(BaseOp::Table(tid, Op::InsertField { at, field, cells: vec![] }), dirty);
}

/// Startup migration for databases made before the status field existed.
pub(crate) fn ensure_status_field() {
    use fdl_core::table::sqlite;
    let mut db = database_root().join("公章印模登记.sqlite");
    if !db.is_file() {
        // 启动时顶层文件夹可能尚未加载：直接在文稿下找已存在的登记表库。
        if let Some(docs) = dirs::document_dir() {
            let nested = docs.join("Quiet Notes").join("公章印模登记.sqlite");
            if nested.is_file() { db = nested; }
        }
    }
    if !db.is_file() { return }
    let Ok((mut base, mut dirty)) = sqlite::load_marked(&db) else { return };
    add_status_field(&mut base, &mut dirty);
    if !dirty.is_clean() { let _ = sqlite::save(&db, &base, &dirty); }
}

/// Insert one registration row whose 原件 points at `archived` (already on disk).
fn archive_row(
    values: &std::collections::BTreeMap<String, String>,
    archived: &Path,
    name: &str,
) -> anyhow::Result<(String, usize, bool)> {
    use fdl_core::table::{
        Attachment, Base, BaseOp, Dirty, Field, FieldType, Op, Record, Table, Value as Cell,
        View, ViewKind, field, sqlite,
    };

    let lib_root = database_root();
    let db = lib_root.join("公章印模登记.sqlite");
    let now = field::now();

    let rel = archived.to_string_lossy().replace('\\', "/");

    let defs = fdl_core::ocr::all_fields();
    let (mut base, mut dirty, fresh) = if db.exists() {
        let (b, d) = sqlite::load_marked(&db)
            .map_err(|e| anyhow::anyhow!("读取现有数据表失败：{e}"))?;
        (b, d, false)
    } else {
        let mut b = Base::default();
        let mut t = Table {
            id: b.new_id(), name: "公章印模登记".into(), next_auto: 1, ..Default::default()
        };
        for f in &defs {
            t.fields.push(Field {
                id: b.new_id(), name: f.name.clone(), ty: FieldType::Text,
                opts: Default::default(), desc: String::new(),
            });
        }
        t.fields.push(Field {
            id: b.new_id(), name: "原件".into(), ty: FieldType::Attachment,
            opts: Default::default(), desc: String::new(),
        });
        t.fields.push(Field {
            id: b.new_id(), name: "登记状态".into(), ty: FieldType::Formula,
            opts: fdl_core::table::FieldOpts { formula: "IF(ISBLANK({原件}),\"已删除\",\"正常\")".into(), ..Default::default() },
            desc: String::new(),
        });
        t.views.push(View {
            id: b.new_id(), name: "表格视图".into(), kind: ViewKind::Grid, ..Default::default()
        });
        let tid = t.id;
        b.tables.push(t);
        let mut d = Dirty::default();
        d.schema.insert(tid);
        d.meta = true;
        (b, d, true)
    };

    // Bring earlier YYYY-MM originals and their database links into the new
    // year/month layout before adding this upload's row.
    let _ = migrate_legacy_archives_in(&archive_root(), &mut base, &mut dirty);

    add_status_field(&mut base, &mut dirty);

    let tid = base.tables[0].id;
    // 去重：同一份原件已有一条登记行时不再重复插入（重复点击/重复识别）。
    if let Some(t) = base.table(tid) {
        if let Some(fid) = t.field_named("原件").map(|f| f.id) {
            let want = archived_pdf_row_key(archived);
            let exists = t.records.iter().any(|r| match r.get(fid) {
                Cell::Files(files) => files.iter().any(|a| {
                    archived_pdf_row_key(std::path::Path::new(&a.path)) == want
                }),
                _ => false,
            });
            if exists {
                let rows = t.records.len();
                return Ok(("公章印模登记.sqlite".into(), rows, fresh));
            }
        }
    }
    let rid = base.new_rec_ids(tid, 1)[0];
    let auto = base.table(tid).map(|t| t.next_auto).unwrap_or(1);
    let mut rec = Record {
        id: rid, created: now, modified: now,
        created_by: Some("OCR".into()), updated_by: Some("OCR".into()),
        auto, ..Default::default()
    };
    if let Some(t) = base.table(tid) {
        for f in &defs {
            if let (Some(fid), Some(v)) = (t.field_named(&f.name).map(|x| x.id), values.get(&f.name)) {
                if !v.is_empty() { rec.set(fid, Cell::Text(v.clone())); }
            }
        }
        if let Some(fid) = t.field_named("原件").map(|x| x.id) {
            rec.set(fid, Cell::Files(vec![Attachment { path: rel, name: name.to_string() }]));
        }
    }
    let at = base.table(tid).map(|t| t.records.len()).unwrap_or(0);
    let _ = base.apply(BaseOp::Table(tid, Op::InsertRecords(vec![(at, rec)])), &mut dirty);
    if fresh { sqlite::create(&db, &base)?; } else { sqlite::save(&db, &base, &dirty)?; }
    let rows = base.table(tid).map(|t| t.records.len()).unwrap_or(0);
    Ok(("公章印模登记.sqlite".into(), rows, fresh))
}

/// Recognize `path` into normalized (top-left origin, 0..1) text boxes.
pub(crate) fn recognize(path: &Path) -> anyhow::Result<Vec<TextBox>> {
    anyhow::ensure!(path.is_file(), "找不到图片 {}", path.display());
    #[cfg(target_os = "macos")]
    { vision(path) }
    #[cfg(not(target_os = "macos"))]
    { tesseract(path) }
}

// macOS: the Vision framework through the Objective-C bridge built by the
// crate's build.rs. The bridge returns normalized boxes as JSON.
#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::ffi::{CStr, CString};

    unsafe extern "C" {
        fn seal_vision_ocr(path: *const std::ffi::c_char, min_conf: f64) -> *mut std::ffi::c_char;
        fn seal_vision_free(ptr: *const std::ffi::c_char);
    }

    pub(super) fn recognize(path: &Path) -> anyhow::Result<Vec<TextBox>> {
        let cpath = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| anyhow::anyhow!("路径含 NUL 字节"))?;
        unsafe {
            let raw = seal_vision_ocr(cpath.as_ptr(), 0.30);
            anyhow::ensure!(!raw.is_null(), "Vision 未返回结果");
            let json = CStr::from_ptr(raw).to_string_lossy().into_owned();
            seal_vision_free(raw);
            serde_json::from_str(&json).map_err(|e| anyhow::anyhow!("Vision 输出解析失败：{e}"))
        }
    }
}

#[cfg(target_os = "macos")]
fn vision(path: &Path) -> anyhow::Result<Vec<TextBox>> { mac::recognize(path) }

// Other platforms: an installed Tesseract, TSV keeping coordinates.
#[cfg(not(target_os = "macos"))]
fn tesseract(path: &Path) -> anyhow::Result<Vec<TextBox>> {
    // Windows ships Tesseract + chi_sim under tools/tesseract beside the exe;
    // point TESSDATA_PREFIX there so recognition needs no system install.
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
        .map_err(|e| anyhow::anyhow!("无法运行 OCR（tesseract）：{e}"))?;
    anyhow::ensure!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr).trim());
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().unwrap_or_default().split('\t').collect();
    let col = |name: &str| header.iter().position(|h| *h == name);
    let (ct, cc, cl, ctp, cw, ch, ciw, cih) = match (col("text"), col("conf"), col("left"), col("top"), col("width"), col("height"), col("image_width"), col("image_height")) {
        (Some(t), Some(c), Some(l), Some(tp), Some(w), Some(h), Some(iw), Some(ih)) => (t, c, l, tp, w, h, iw, ih),
        _ => anyhow::bail!("tesseract TSV 格式异常"),
    };
    let mut boxes = Vec::new();
    for line in lines {
        let f: Vec<&str> = line.split('\t').collect();
        let max = ct.max(cc).max(cl).max(ctp).max(cw).max(ch).max(ciw).max(cih);
        if f.len() <= max { continue }
        let word = f[ct].trim();
        if word.is_empty() || word == "-" { continue }
        let conf: f64 = f[cc].parse().unwrap_or(0.0);
        if conf < 30.0 { continue }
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

#[cfg(test)]
mod title_tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn district_from_address() {
        assert_eq!(district_of("淄博高新区四宝山办事处"), "淄博高新区");
        assert_eq!(district_of("周村区309国道456.4公里处北旺工业园"), "周村区");
        assert_eq!(district_of("张店区"), "张店区");
        assert_eq!(district_of("山东省淄博市"), "");
    }

    #[test]
    fn title_uses_unit_district_date() {
        let mut v = BTreeMap::new();
        v.insert("单位名称（中文）".into(), "淄博商贸培训学校".into());
        v.insert("单位详细地址".into(), "淄博高新区四宝山办事处".into());
        v.insert("备案时间".into(), "2013-11-01".into());
        assert_eq!(archive_title(&v, Path::new("x.pdf")), "淄博商贸培训学校-淄博高新区-2013-11-01.pdf");
        v.insert("单位详细地址".into(), "周村区309国道456.4公里处北旺工业园".into());
        assert_eq!(archive_title(&v, Path::new("x.pdf")), "淄博商贸培训学校-周村区-2013-11-01.pdf");
        v.clear();
        assert_eq!(archive_title(&v, Path::new("原件.pdf")), "原件.pdf");
    }
}

#[cfg(test)]
mod status_migration_tests {
    use super::*;
    use fdl_core::table::{BaseOp, Field, FieldOpts, FieldType, Op, Record, sqlite};

    #[test]
    fn adding_status_field_to_existing_db() {
        let tmp = std::env::temp_dir().join(format!("quiet-status-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let mut b = fdl_core::table::Base::default();
        let tid = b.new_id();
        let mut t = fdl_core::table::Table { id: tid, name: "公章印模登记".into(), next_auto: 1, ..Default::default() };
        t.fields.push(Field { id: b.new_id(), name: "单位名称（中文）".into(), ty: FieldType::Text, opts: FieldOpts::default(), desc: String::new() });
        t.fields.push(Field { id: b.new_id(), name: "原件".into(), ty: FieldType::Attachment, opts: FieldOpts::default(), desc: String::new() });
        t.views.push(fdl_core::table::View { id: b.new_id(), name: "表格视图".into(), kind: fdl_core::table::ViewKind::Grid, ..Default::default() });
        b.tables.push(t);
        sqlite::create(&tmp, &b).unwrap();
        let (mut loaded, mut dirty) = sqlite::load_marked(&tmp).unwrap();
        add_status_field(&mut loaded, &mut dirty);
        assert!(!dirty.is_clean());
        sqlite::save(&tmp, &loaded, &dirty).unwrap();
        let (again, _) = sqlite::load_marked(&tmp).unwrap();
        let f = again.table(again.tables[0].id).unwrap().field_named("登记状态").unwrap();
        assert_eq!(f.ty, FieldType::Formula);
        assert!(f.opts.formula.contains("ISBLANK"));
        let _ = std::fs::remove_file(&tmp);
    }
}

