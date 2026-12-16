//! OCR for scanned forms and images: field definitions, fixed-region mapping and
//! value cleaning. Pure Rust, no platform API and no OCR engine: the CLI supplies
//! the recognized text boxes (Vision on macOS, Tesseract elsewhere), and this
//! module turns them into the 42 seal-registration fields or plain text. Kept in
//! `fdl_core` so it builds and tests without GPUI, like the rest of the engine.
//!
//! Coordinates are measured against a reference page of `REF_W x REF_H` and
//! normalized to 0..1 with a top-left origin (Vision's boxes are converted by
//! the caller). A box is assigned to the field whose region contains its centre,
//! provided most of the box overlaps the region vertically (the `>= 0.15`
//! floor keeps small numeric boxes: their height is about a third of a region).

use serde::Deserialize;
use std::collections::BTreeMap;

/// The reference page the seal form's regions were measured on.
pub const REF_W: f64 = 1598.0;
pub const REF_H: f64 = 2200.0;

/// One recognized text box, normalized to the page (top-left origin, 0..1).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Box {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub conf: f64,
}

/// A field of the 淄博 seal-registration form: name, display group and whether
/// it is required. The first 16 are the identity/备案 block, then six groups of
/// four seal fields (only the first three groups required), then confirmation.
pub struct FieldDef {
    pub name: String,
    pub group: &'static str,
    pub required: bool,
}

const BASE: &[(&str, &str)] = &[
    ("单位名称（中文）", "单位信息"),
    ("单位名称（外文）", "单位信息"),
    ("单位详细地址", "单位信息"),
    ("单位类型", "单位信息"),
    ("法定代表人", "法定代表人"),
    ("法定代表人身份证号", "法定代表人"),
    ("法定代表人联系电话", "法定代表人"),
    ("定制公章人", "定制公章人"),
    ("定制公章人身份证号", "定制公章人"),
    ("定制公章人联系电话", "定制公章人"),
    ("刻制公章企业", "备案信息"),
    ("证照号码/文件编号", "备案信息"),
    ("备案民警", "备案信息"),
    ("备案机关", "备案信息"),
    ("备案时间", "备案信息"),
    ("备注", "备案信息"),
];

/// All 42 fields in display order: 16 identity + 24 seal (6 x 4) + 2 confirmation.
pub fn all_fields() -> Vec<FieldDef> {
    let mut v = Vec::with_capacity(42);
    for (name, group) in BASE { v.push(FieldDef { name: name.to_string(), group, required: true }); }
    for i in 1..=6 {
        let group: &'static str = match i { 1 => "印章1", 2 => "印章2", 3 => "印章3", 4 => "印章4", 5 => "印章5", _ => "印章6" };
        for suffix in ["印章编号", "刻制类型", "印章材料", "印章规格"] {
            v.push(FieldDef { name: format!("{suffix}{i}"), group, required: i <= 3 });
        }
    }
    v.push(FieldDef { name: "定制公章确认签字".into(), group: "确认", required: true });
    v.push(FieldDef { name: "确认时间".into(), group: "确认", required: true });
    v
}

/// (field name, x1, y1, x2, y2) in reference coordinates. A field absent here
/// (e.g. 印章编号4-6) is left empty: "有则填、无则空".
pub const REGIONS: &[(&str, f64, f64, f64, f64)] = &[
    ("单位名称（中文）", 300., 165., 1500., 240.),
    ("单位名称（外文）", 340., 245., 1500., 330.),
    ("单位详细地址", 375., 340., 1040., 400.),
    ("单位类型", 1240., 330., 1500., 410.),
    ("法定代表人", 340., 410., 500., 490.),
    ("法定代表人身份证号", 700., 410., 1040., 490.),
    ("法定代表人联系电话", 1240., 410., 1500., 490.),
    ("定制公章人", 345., 490., 500., 570.),
    ("定制公章人身份证号", 700., 490., 1040., 570.),
    ("定制公章人联系电话", 1240., 490., 1500., 570.),
    ("刻制公章企业", 340., 570., 1040., 650.),
    ("证照号码/文件编号", 1240., 570., 1500., 650.),
    ("备案民警", 340., 650., 500., 730.),
    ("备案机关", 700., 650., 1040., 730.),
    ("备案时间", 1240., 650., 1500., 730.),
    ("备注", 340., 730., 1500., 810.),
    ("印章编号1", 100., 838., 300., 882.),
    ("刻制类型1", 80., 1280., 210., 1360.),
    ("印章材料1", 215., 1280., 430., 1360.),
    ("印章规格1", 435., 1280., 545., 1360.),
    ("印章编号2", 550., 838., 750., 882.),
    ("刻制类型2", 550., 1280., 685., 1360.),
    ("印章材料2", 690., 1280., 905., 1360.),
    ("印章规格2", 910., 1280., 1020., 1360.),
    ("印章编号3", 1035., 838., 1235., 882.),
    ("刻制类型3", 1030., 1280., 1160., 1360.),
    ("印章材料3", 1165., 1280., 1380., 1360.),
    ("印章规格3", 1385., 1280., 1495., 1360.),
    ("定制公章确认签字", 300., 1980., 900., 2100.),
    ("确认时间", 1150., 1980., 1500., 2100.),
];

/// The older 2012 淄博 form is a different layout: the identity block sits
/// higher, has no 外文 / 单位类型 cells, and uses 备案公安机关 / 工商执照号 /
/// 刻制时间 labels. Without a second region table its boxes land in the 2013
/// regions and the row fills with shifted garbage. Coordinates are measured on
/// the same REF_W x REF_H page.
pub const REGIONS_2012: &[(&str, f64, f64, f64, f64)] = &[
    ("单位名称（中文）", 384., 275., 991., 363.),
    ("法定代表人", 1246., 275., 1470., 352.),
    ("法定代表人联系电话", 1215., 352., 1486., 418.),
    ("单位详细地址", 320., 451., 959., 517.),
    ("证照号码/文件编号", 1215., 440., 1502., 517.),
    ("定制公章人", 336., 539., 511., 605.),
    ("定制公章人身份证号", 703., 539., 1087., 605.),
    ("定制公章人联系电话", 1215., 539., 1502., 605.),
    ("刻制公章企业", 336., 627., 719., 682.),
    ("刻制类型1", 959., 627., 1103., 682.),
    ("备案时间", 1215., 627., 1486., 682.),
    ("备案民警", 783., 704., 927., 759.),
    ("备案机关", 320., 704., 559., 770.),
    ("备注", 1199., 682., 1518., 748.),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Template {
    Seal2013,
    Seal2012,
}

/// Pick the region table from the form's own labels. Header OCR is enough most
/// of the time (2012 says 淄博公章…, 2013 says 淄博市公章…); the distinctive
/// 2012 field labels make it robust when the header is faint or misread.
fn detect_template(boxes: &[Box]) -> Template {
    let has = |needle: &str| boxes.iter().any(|b| b.text.contains(needle));
    let mut old = 0;
    let mut new = 0;
    if has("淄博公章治安管理信息") { old += 3; }
    if has("备案公安机关") { old += 2; }
    if has("工商执照") { old += 2; }
    if has("刻制时间") { old += 2; }
    if has("新刻或更换") { old += 1; }
    if has("淄博市公章治安管理信息") { new += 3; }
    if has("单位类型") { new += 2; }
    if has("民办非企业") { new += 1; }
    if has("证照号码") { new += 1; }
    if old > new { Template::Seal2012 } else { Template::Seal2013 }
}

fn first_capture(text: &str, pattern: &str) -> Option<String> {
    let re = regex::Regex::new(pattern).ok()?;
    re.captures(text)?.get(0).map(|m| m.as_str().to_string())
}

fn capture_groups(text: &str, pattern: &str) -> Vec<String> {
    let Ok(re) = regex::Regex::new(pattern) else { return vec![] };
    let Some(caps) = re.captures(text) else { return vec![] };
    caps.iter().map(|m| m.map_or_else(String::new, |m| m.as_str().to_string())).collect()
}

/// Clean one OCR box into a field value. Numeric/ID/date fields are restricted
/// to their expected shape; Chinese names require a CJK majority, so a stray
/// label or Latin artifact never becomes a value.
pub fn clean(name: &str, raw: &str) -> String {
    let mut value = raw.trim_matches(|c: char| matches!(c, ' ' | '.' | ',' | '|' | '｜' | '-' | '_' | '、')).to_string();
    if let Some(i) = value.rfind(['|', '｜']) { value = value[i + '|'.len_utf8()..].to_string(); }
    if name == "单位类型" {
        for opt in ["民办非企业", "社会团体", "事业单位", "国有企业", "个体工商户"] {
            if value.contains(opt) { return opt.to_string(); }
        }
        return value.chars().take(20).collect();
    }
    if name.contains("印章编号") { return first_capture(&value, r"\d{12,18}").unwrap_or_default(); }
    if name.contains("刻制类型") { return if value.contains('换') { "更换".into() } else { String::new() }; }
    if name.contains("印章材料") {
        return if value.contains("橡胶") || value.contains("激光") { "激光橡胶印".into() } else { String::new() };
    }
    if name.contains("印章规格") {
        let g = capture_groups(&value, r"(\d{1,3})\s*[*xX×#]\s*(\d{1,3})");
        return if g.len() >= 3 { format!("{}*{}", g[1], g[2]) } else { String::new() };
    }
    if name == "备案时间" || name == "确认时间" {
        let g = capture_groups(&value, r"(20\d{2})\s*[.\-/年]\s*(\d{1,2})\s*[.\-/月]\s*(\d{1,2})");
        if g.len() >= 4 {
            let mo: u32 = g[2].parse().unwrap_or(0);
            let d: u32 = g[3].parse().unwrap_or(0);
            return format!("{}-{:02}-{:02}", g[1], mo, d);
        }
        return String::new();
    }
    if name.contains("身份证号") { return first_capture(&value, r"\d{15,18}").unwrap_or_default(); }
    if name.contains("联系电话") { return first_capture(&value, r"\d{7,13}").unwrap_or_default(); }
    if name == "证照号码/文件编号" { return first_capture(&value, r"[A-Za-z0-9]{5,20}").unwrap_or_default(); }

    // Chinese names/addresses: drop a leading label, trailing "TT"/bars, then
    // require at least two CJK chars and a CJK majority.
    if let Some(m) = regex::Regex::new(r"^(中文|外文|.*?地址|.*?代表人|.*?公章人|.*?企业|.*?民警)").ok()
        .and_then(|re| re.find(&value))
        && m.start() == 0 {
        value = value[m.end()..].to_string();
    }
    while value.ends_with("TT") || value.ends_with('|') || value.ends_with('｜') {
        value = value[..value.len() - if value.ends_with("TT") { 2 } else { 1 }].to_string();
    }
    let value = value.trim_matches(|c: char| matches!(c, ' ' | '.' | ',' | '|' | '｜' | '-' | '_' | '、')).to_string();
    let chars: Vec<char> = value.chars().collect();
    let cjk = chars.iter().filter(|c| matches!(c, '\u{4e00}'..='\u{9fff}')).count();
    if cjk < 2 || chars.is_empty() || (cjk as f64 / chars.len() as f64) < 0.5 { return String::new(); }
    chars.into_iter().take(128).collect()
}

/// Map recognized boxes onto the form's fields. Only the best (most confident)
/// box per region is used; empty and rejected fields are simply absent, so an
/// import can leave them blank instead of filling a wrong value.
pub fn map_fields(boxes: &[Box]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let regions: &[(&str, f64, f64, f64, f64)] = match detect_template(boxes) {
        Template::Seal2012 => REGIONS_2012,
        Template::Seal2013 => REGIONS,
    };
    for (name, x1, y1, x2, y2) in regions {
        let (rx1, rx2, ry1, ry2) = (x1 / REF_W, x2 / REF_W, y1 / REF_H, y2 / REF_H);
        let region_h = ry2 - ry1;
        let mut best: Option<(f64, &Box)> = None;
        for b in boxes {
            let cx = b.x + b.w / 2.0;
            let cy = b.y + b.h / 2.0;
            if cx < rx1 || cx > rx2 || cy < ry1 || cy > ry2 { continue; }
            let overlap = (b.y + b.h).min(ry2) - b.y.max(ry1);
            if overlap <= 0.0 || b.h <= 0.0 || overlap / b.h < 0.55 || overlap / region_h < 0.15 { continue; }
            if best.is_none_or(|(c, _)| b.conf > c) { best = Some((b.conf, b)); }
        }
        let Some((conf, b)) = best else { continue };
        let raw: String = b.text.chars().filter(|c| *c != ' ' && *c != '\n' && *c != '\r').collect();
        if is_handwritten(name) && (conf < 0.60 || raw.contains('：') || raw.contains(':') || raw.chars().count() > 12) { continue; }
        let value = clean(name, &raw);
        if !value.is_empty() { out.insert((*name).to_string(), value); }
    }
    out
}

fn is_handwritten(name: &str) -> bool { name == "定制公章确认签字" || name == "确认时间" }

/// Order the recognized boxes into plain text, top-to-bottom then left-to-right,
/// for the general (non-template) OCR archive.
pub fn plain_text(boxes: &[Box]) -> String {
    let mut lines: Vec<(f64, f64, &str)> = boxes.iter().map(|b| (b.y, b.x, b.text.as_str())).collect();
    lines.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal)
        .then_with(|| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal)));
    lines.into_iter().map(|(_, _, t)| t.to_string()).collect::<Vec<_>>().join("\n")
}

/// Build the general archive note: the recognized text, top-to-bottom, under a
/// heading named after the source file (without extension).
pub fn general_markdown(stem: &str, text: &str) -> String {
    let mut md = format!("# {stem}\n\n");
    if text.trim().is_empty() {
        md.push_str("（OCR 未识别出文字）\n");
    } else {
        md.push_str(text.trim());
        md.push('\n');
    }
    md
}

/// Build the seal-registration note: the 42 fields grouped as in the form, in a
/// Markdown table (empty values stay empty), with the number of filled fields in
/// front matter for `quiet ls`/search. `image` is an optional markdown link to
/// the archived original.
pub fn seal_markdown(title: &str, values: &BTreeMap<String, String>, image: Option<&str>) -> String {
    let filled = values.values().filter(|v| !v.is_empty()).count();
    let mut md = format!("# {title}\n\n> OCR 自动识别 · {filled} / 42 字段；空缺字段请手工补填。\n\n");
    let fields = all_fields();
    let mut group: &str = "";
    for f in &fields {
        if f.group != group {
            group = f.group;
            md.push_str(&format!("\n## {group}\n\n| 字段 | 内容 |\n|---|---|\n"));
        }
        let v = values.get(&f.name).map(String::as_str).unwrap_or("");
        md.push_str(&format!("| {} | {} |\n", f.name, v.replace('|', "\\|")));
    }
    if let Some(img) = image { md.push_str(&format!("\n## 原件\n\n![]({img})\n")); }
    md
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(text: &str, x: f64, y: f64, w: f64, h: f64) -> Box {
        Box { text: text.into(), x, y, w, h, conf: 0.9 }
    }

    #[test]
    fn field_count_is_42() { assert_eq!(all_fields().len(), 42); }

    #[test]
    fn required_matches_groups() {
        let f = all_fields();
        assert!(f.iter().filter(|x| x.name.starts_with("印章编号") && x.required).count() == 3);
        assert!(f.iter().any(|x| x.name == "印章编号6" && !x.required));
    }

    #[test]
    fn cleans_numeric_fields() {
        assert_eq!(clean("印章编号1", "印章编号 3703003006490"), "3703003006490");
        assert_eq!(clean("印章规格1", "42*42"), "42*42");
        assert_eq!(clean("刻制类型1", "更换"), "更换");
        // Rejecting a wrong 材料 keeps the field empty rather than guessing.
        assert_eq!(clean("印章材料1", "不确定"), "");
    }

    #[test]
    fn maps_boxes_to_center_field() {
        // 单位名称（中文） region: x 300..1500, y 165..240 in REF_W/REF_H.
        let box_ = b("淄博商贸培训学校", 300. / REF_W, 170. / REF_H, 0.3, 20. / REF_H);
        let got = map_fields(&[box_]);
        assert_eq!(got.get("单位名称（中文）").map(String::as_str), Some("淄博商贸培训学校"));
    }

    #[test]
    fn rejects_handwriting_garbage() {
        let box_ = Box { text: "定州公蜜路认李之角品".into(), x: 300. / REF_W, y: 1985. / REF_H,
                         w: 0.3, h: 60. / REF_H, conf: 0.4 };
        assert!(!map_fields(&[box_]).contains_key("定制公章确认签字"));
    }

    #[test]
    fn maps_2012_form_with_own_regions() {
        let boxes = vec![
            b("淄博公章治安管理信息（印模）登记表", 0.20, 0.02, 0.50, 0.02),
            b("备案公安机关", 0.05, 0.32, 0.10, 0.01),
            b("山东铎丰电气设备有限公司", 0.26, 275. / REF_H, 0.30, 60. / REF_H),
        ];
        assert_eq!(detect_template(&boxes), Template::Seal2012);
        let got = map_fields(&boxes);
        assert_eq!(got.get("单位名称（中文）").map(String::as_str),
                   Some("山东铎丰电气设备有限公司"));
    }

    #[test]
    fn plain_text_sorts_by_position() {
        let boxes = [b("二", 0.5, 0.2, 0.1, 0.01), b("一", 0.1, 0.1, 0.1, 0.01)];
        assert_eq!(plain_text(&boxes), "一\n二");
    }
}
