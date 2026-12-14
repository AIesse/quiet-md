//! Quiet in an agent's side panel (Codex's MCP App, integrations/codex/PANEL.md): what the app
//! tells the agent's thread through the page's `window.quietHost` — the model context: the document
//! that is open, then what the user selected, each under its own label — and the page's way back in,
//! `window.quietPanel` (open a document a tool result names, follow the host's theme). Anywhere
//! but the panel there is no host: every call is a no-op and `available()` is false, so the
//! desktop draws nothing of this.
//!
//! What is selected goes along as it is selected (2026-12-14, no button to press): text, a 数据表's
//! cells, rows or columns, a 画板's elements. A plain selection replaces what went before; one made
//! with ⌘ (Ctrl elsewhere) held adds to it, in order; a click elsewhere or Esc lets it all go.
//! Codex shows the context as a tag on its composer; Claude shows nothing, so the panel says what
//! is attached at its foot (`attached_bar`). 设置 › 编辑 › 划选自动作为上下文 turns it off.

// The desktop has no host: what reads the selection runs only in the web build's loop (`start`).
#![cfg_attr(not(target_family = "wasm"), allow(dead_code))]

use crate::app::Workspace;
use crate::editor::core::Core;
use crate::settings::Lang;
use gpui::*;

/// A quote put in the composer is cut here.
const QUOTE_CHARS: usize = 1200;

/// Whether a host answered the page's `ui/initialize` (wasm in the panel only).
pub fn available() -> bool { host::call("available", None).is_some_and(|v| v) }
/// What the model sees of the panel, each block under its title; each call replaces the last.
#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
pub fn context(blocks: &[Block]) { host::call("context", Some(&blocks_json(blocks))); }

/// A text content block of `ui/message` or `ui/update-model-context`. A titled one is an item of
/// its own (OpenAI's `openai/title`): one label in the composer, removed as a whole; untitled text
/// is the message's own words.
#[derive(Clone, Debug, PartialEq)]
pub struct Block { pub title: Option<String>, pub text: String }

/// `[{ text, title? }]`, for the page (panel.html turns titles into `_meta`).
fn blocks_json(blocks: &[Block]) -> String {
    serde_json::Value::Array(blocks.iter().map(|b| match &b.title { Some(t) => serde_json::json!({ "text": b.text, "title": t }), None => serde_json::json!({ "text": b.text }) }).collect()).to_string()
}
/// The page embeds the app (`window.QUIET_MD_EMBED`): an agent's panel.
#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
pub fn embedded() -> bool {
    #[cfg(target_family = "wasm")] { crate::web::embedded() }
    #[cfg(not(target_family = "wasm"))] { false }
}

#[cfg(target_family = "wasm")]
mod host {
    use wasm_bindgen::{JsCast, JsValue};
    /// `window.quietHost[name](arg)`, its answer as a bool; None when there is no such function.
    pub fn call(name: &str, arg: Option<&str>) -> Option<bool> {
        let w = web_sys::window()?;
        let h = js_sys::Reflect::get(&w, &"quietHost".into()).ok().filter(|v| v.is_object())?;
        let f: js_sys::Function = js_sys::Reflect::get(&h, &name.into()).ok()?.dyn_into().ok()?;
        let r = match arg { Some(a) => f.call1(&h, &JsValue::from_str(a)), None => f.call0(&h) };
        r.map_err(|e| log::warn!("quietHost.{name}: {e:?}")).ok().map(|v| v.is_truthy())
    }
}
#[cfg(not(target_family = "wasm"))]
mod host {
    pub fn call(_: &str, _: Option<&str>) -> Option<bool> { None }
}

/// The open document as the agent names it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub title: String,
    /// Its path as the `quiet` CLI takes it: the top-level folder's name, then the path in it
    /// without the extension (`工作/周报`).
    pub path: String,
}

/// What is selected: its text and the refs of the blocks it is in (`#3~k7f2`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picked {
    pub text: String,
    pub refs: Vec<String>,
}

/// The selection of `core`: text in the page (not the title), else whole blocks; None when nothing is.
pub fn picked(core: &Core) -> Option<Picked> {
    let blocks = core.selected_blocks();
    let text = if core.block_sel.is_some() {
        let items = fdl_core::block_ref::items(&core.doc);
        blocks.iter().filter_map(|id| items.iter().find(|it| it.block.id == *id).map(|it| fdl_core::block_ref::text_of(it.block))).collect::<Vec<_>>().join("\n")
    } else if core.sel.is_collapsed() { return None } else { core.selected_text() };
    let refs: Vec<String> = blocks.iter().filter_map(|id| fdl_core::block_ref::pin_of(&core.doc, *id)).collect();
    if text.trim().is_empty() && refs.is_empty() { return None }
    Some(Picked { text, refs })
}

/// `path` in top-level folder `top`, as the CLI names it (session.rs `full_path`, the extension off:
/// the CLI finds a document by its path without it).
pub fn cli_path(top: &str, rel: &str) -> String {
    let rel = rel.trim_matches('/');
    let rel = match rel.rsplit_once('.') { Some((stem, ext)) if !ext.contains('/') && !stem.is_empty() && !stem.ends_with('/') => stem, _ => rel };
    if top.is_empty() { rel.to_string() } else if rel.is_empty() { top.to_string() } else { format!("{top}/{rel}") }
}

/// The document `id` of `ws`, named.
pub fn doc_of(ws: &Workspace, id: &str) -> Option<Doc> {
    let e = ws.entries.iter().find(|e| e.id == id && e.meta.folder.is_none())?;
    let top = ws.store.top_path(&e.top).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
    Some(Doc { title: crate::settings::display_title(&e.title), path: cli_path(&top, &e.meta.rel) })
}

/// Where a quote is: `工作/周报#3~k7f2`, more blocks after `、`.
fn place(path: &str, refs: &[String]) -> String {
    match refs { [] => path.to_string(), [one] => format!("{path}{one}"), [first, rest @ ..] => format!("{path}{first}、{}", rest.join("、")) }
}

/// At most `n` characters of `s`, `…` when cut.
fn cut(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) { Some((i, _)) => format!("{}…", &s[..i]), None => s.to_string() }
}

/// `s` as a Markdown blockquote.
fn quote(s: &str) -> String { s.trim_end().lines().map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n") }

/// `localized_format!` in language `l` (the tests pick one).
macro_rules! say {
    ($l:expr, $zh:literal, $en:literal $(, $arg:expr)* $(,)?) => { crate::settings::localized($l, $zh, || format!($zh $(, $arg)*), || format!($en $(, $arg)*)) };
}

/// The quote's label: `Quiet · 周报 #3` (block numbers, without their fingerprints).
fn label(doc: &Doc, p: &Picked) -> String {
    let refs: Vec<&str> = p.refs.iter().map(|r| r.split('~').next().unwrap_or(r)).collect();
    if refs.is_empty() { format!("Quiet · {}", doc.title) } else { format!("Quiet · {} {}", doc.title, refs.join(" ")) }
}

/// The selection as one titled item: the quote and where it is.
fn quoted(l: Lang, doc: &Doc, p: &Picked) -> Block {
    let (at, q) = (place(&doc.path, &p.refs), quote(&cut(&p.text, QUOTE_CHARS)));
    Block { title: Some(label(doc, p)), text: say!(l, "《{}》中的这段：\n\n{}\n\n位置：{}", "This passage of “{}”:\n\n{}\n\nLocation: {}", doc.title, q, at) }
}

/// Selected text, as the model context carries it: the quote and where it is.
pub fn text_block(doc: &Doc, p: &Picked) -> Block { quoted(crate::settings::lang(), doc, p) }

/// A 数据表's selection, as the context quotes it: the table's name, the columns picked (their names) and
/// each row picked, by id, with those columns' text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TablePick { pub table: String, pub header: Vec<String>, pub rows: Vec<(u64, Vec<String>)> }

/// A quote of a 数据表 or 画板 holds this many rows or elements at most.
const PICK_MAX: usize = 50;
/// A cell's or an element's text is cut here.
const CELL_CHARS: usize = 200;

/// `工作/书单#5~ab12`: the document, and the block when the table or board is one in a page.
fn at(doc: &Doc, block: Option<&str>) -> String { format!("{}{}", doc.path, block.unwrap_or("")) }

/// A 数据表's selection (`block`: its block's ref in a page; None for a table file): the rows as a
/// Markdown table, titled `Quiet · 书单 · 2 行`, with where they are, row ids as the CLI takes them (`r12`).
pub fn table_block(doc: &Doc, block: Option<&str>, p: &TablePick) -> Block { table_in(crate::settings::lang(), doc, block, p) }
fn table_in(l: Lang, doc: &Doc, block: Option<&str>, p: &TablePick) -> Block {
    let n = p.rows.len();
    let rows = &p.rows[..n.min(PICK_MAX)];
    let grid: Vec<Vec<String>> = std::iter::once(p.header.clone()).chain(rows.iter().map(|(_, r)| r.iter().map(|c| cut(c, CELL_CHARS)).collect())).collect();
    let ids = rows.iter().map(|(id, _)| format!("r{id}")).collect::<Vec<_>>().join(if l == Lang::Zh { "、" } else { ", " });
    let title = if l == Lang::Zh { format!("Quiet · {} · {n} 行", p.table) } else { format!("Quiet · {} · {n} {}", p.table, if n == 1 { "row" } else { "rows" }) };
    let more = if n > rows.len() { say!(l, "\n（共 {} 行，这里只引用了前 {} 行）", "\n({} rows; only the first {} are quoted)", n, rows.len()) } else { String::new() };
    let table = fdl_core::table::csv::markdown_grid(&grid);
    let text = say!(l, "《{}》中数据表「{}」的这些行：\n\n{}{}\n位置：{} · 表「{}」· 行 {}", "These rows of the table “{}” in “{}”:\n\n{}{}\nLocation: {} · table “{}” · rows {}",
        doc.title, p.table, table.trim_end(), more, at(doc, block), p.table, ids);
    Block { title: Some(title), text }
}

/// A 画板's selection, as the context quotes it: each element's id, kind (`rectangle`, `text`…) and
/// words (a text's, a shape's label, a frame's name; empty when it has none).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoardItem { pub id: String, pub kind: String, pub text: String }

/// A 画板's selection (`block`: its block's ref in a page; None for a board file): the elements'
/// words first, then each element by kind and id, titled `Quiet · 草图 · 3 个元素`.
pub fn board_block(doc: &Doc, block: Option<&str>, items: &[BoardItem]) -> Block { board_in(crate::settings::lang(), doc, block, items) }
fn board_in(l: Lang, doc: &Doc, block: Option<&str>, items: &[BoardItem]) -> Block {
    let n = items.len();
    let shown = &items[..n.min(PICK_MAX)];
    let one_line = |s: &str| cut(&s.split_whitespace().collect::<Vec<_>>().join(" "), CELL_CHARS);
    let words: Vec<String> = shown.iter().filter(|e| !e.text.trim().is_empty()).map(|e| cut(e.text.trim(), CELL_CHARS)).collect();
    let colon = if l == Lang::Zh { "：" } else { ": " };
    let list = shown.iter().map(|e| if e.text.trim().is_empty() { format!("- {} `{}`", e.kind, e.id) } else { format!("- {} `{}`{colon}{}", e.kind, e.id, one_line(&e.text)) }).collect::<Vec<_>>().join("\n");
    let title = if l == Lang::Zh { format!("Quiet · {} · {n} 个元素", doc.title) } else { format!("Quiet · {} · {n} {}", doc.title, if n == 1 { "element" } else { "elements" }) };
    let quote_words = if words.is_empty() { String::new() } else { format!("{}\n\n", quote(&words.join("\n\n"))) };
    let more = if n > shown.len() { say!(l, "\n（共 {} 个，这里只列了前 {} 个）", "\n({} in all; only the first {} are listed)", n, shown.len()) } else { String::new() };
    let ids = shown.iter().map(|e| e.id.as_str()).collect::<Vec<_>>().join(if l == Lang::Zh { "、" } else { ", " });
    let text = say!(l, "《{}》画板中选中的这些元素：\n\n{}{}{}\n位置：{} · 元素 {}", "These elements of the board in “{}”:\n\n{}{}{}\nLocation: {} · elements {}",
        doc.title, quote_words, list, more, at(doc, block), ids);
    Block { title: Some(title), text }
}

/// The model context's first block: which document is open, under a label naming it.
#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
pub fn context_block(doc: Option<&Doc>) -> Block { context_in(crate::settings::lang(), doc) }
#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
fn context_in(l: Lang, doc: Option<&Doc>) -> Block {
    match doc {
        None => Block { title: Some("Quiet".into()), text: say!(l, "Quiet：没有打开文档", "Quiet: no document open") },
        Some(doc) => Block { title: Some(say!(l, "Quiet：{}", "Quiet: {}", doc.title)), text: say!(l, "正在 Quiet 里看《{}》\n文档（quiet CLI 路径）：{}", "Open in Quiet: “{}”\nDocument (quiet CLI path): {}", doc.title, doc.path) },
    }
}

// ---- what is attached

/// One selection the context carries: its block for the host, a key that tells it from others
/// (where it is), and, for text, the selection to mark in the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Passage { pub key: String, pub block: Block, pub mark: Option<crate::editor::core::Selection> }

/// What is attached: the passages kept by ⌘-selecting, in order, then the selection now. A press
/// starts a gesture (`Gesture`): what is selected after it replaces the selection now (a drag
/// growing, a word picked), and the gesture decides what becomes of the passages before it.
#[derive(Default, Debug)]
pub struct Attached { pub kept: Vec<Passage>, pub live: Option<Passage>, gesture: u64 }

/// A press or a key: its number (one more each time), whether ⌘ (Ctrl) was held, and whether it
/// was Esc (what is selected after it is not taken: the editor makes Esc select the block).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gesture { pub n: u64, pub adding: bool, pub escaped: bool }

impl Attached {
    /// Every passage, in order.
    pub fn all(&self) -> impl Iterator<Item = &Passage> { self.kept.iter().chain(self.live.iter()) }
    pub fn len(&self) -> usize { self.kept.len() + usize::from(self.live.is_some()) }
    pub fn is_empty(&self) -> bool { self.len() == 0 }

    /// What is selected now (`now`), after press `g`; true when what is attached changed.
    pub fn see(&mut self, now: Option<Passage>, g: Gesture) -> bool {
        if g.escaped { self.gesture = g.n; return self.clear() }
        let fresh = g.n != self.gesture;
        self.gesture = g.n;
        let same = self.live.as_ref().map(|l| &l.key) == now.as_ref().map(|p| &p.key);
        if same && !(fresh && !g.adding && !self.kept.is_empty()) { return false }
        if fresh {
            if g.adding { if let Some(l) = self.live.take() && !self.kept.iter().any(|k| k.key == l.key) { self.kept.push(l) } }
            else { self.kept.clear() }
        }
        match now {
            Some(p) => { self.kept.retain(|k| k.key != p.key); self.live = Some(p) }
            // nothing selected: a ⌘-click keeps what was; anything else lets it go
            None if g.adding => self.live = None,
            None => { self.kept.clear(); self.live = None }
        }
        true
    }

    /// Esc, or 清除: nothing attached.
    pub fn clear(&mut self) -> bool { let had = !self.is_empty(); self.kept.clear(); self.live = None; had }

    /// One passage let go (the bar's ×).
    pub fn remove(&mut self, key: &str) -> bool {
        let n = self.len();
        self.kept.retain(|k| k.key != key);
        if self.live.as_ref().is_some_and(|l| l.key == key) { self.live = None }
        n != self.len()
    }
}

thread_local! {
    static ATTACHED: std::cell::RefCell<Attached> = std::cell::RefCell::new(Attached::default());
    static GESTURE: std::cell::Cell<Gesture> = const { std::cell::Cell::new(Gesture { n: 0, adding: false, escaped: false }) };
    /// The bar at the panel's foot shows the list (Claude).
    static OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The gesture the loop last looked at (`look`).
    static SEEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Where the bar is: a press on it is no gesture.
    static BAR_AT: std::cell::Cell<Option<Bounds<Pixels>>> = const { std::cell::Cell::new(None) };
}

/// A press in the window: a new gesture, adding when ⌘ (Ctrl) is held.
pub fn pressed(m: &Modifiers, cx: &App) { let adding = m.secondary(cx); GESTURE.with(|g| g.set(Gesture { n: g.get().n + 1, adding, escaped: false })) }

/// A key in the window: Esc lets it all go; a key without ⌘ (Ctrl) is a new gesture (Shift and the
/// arrows select anew); a shortcut (⌘C) changes nothing.
pub fn keyed(k: &Keystroke, cx: &App) {
    let escaped = k.key == "escape";
    if !escaped && (k.modifiers.secondary(cx) || k.modifiers.alt) { return }
    GESTURE.with(|g| g.set(Gesture { n: g.get().n + 1, adding: false, escaped }))
}

/// Whether selections go along (设置 › 编辑 › 划选自动作为上下文, on by default).
pub fn live_on() -> bool { crate::settings::prefs().live_context }

/// The selections marked in the page of `editor` (`doc`): the passages with a place there but the
/// selection now (the editor draws that one).
pub fn marks(doc: &str) -> Vec<crate::editor::core::Selection> {
    let prefix = format!("t:{doc}:");
    ATTACHED.with(|a| a.borrow().kept.iter().filter(|p| p.key.starts_with(&prefix)).filter_map(|p| p.mark).collect())
}

/// Who answers the page: Claude's MCP Apps host, else Codex (the panel's first host).
pub fn host_name() -> &'static str { if host::call("isClaude", None).is_some_and(|v| v) { "Claude" } else { "Codex" } }

/// 已附给 Claude：N 段, at the panel's foot when Claude is the host (Codex shows the context on its
/// composer): a click lists them, each with × to let it go, and 全部清除. With it, unseen, what
/// watches the presses (`pressed`) wherever they land in the window; keys are watched from `start`.
pub fn attached_bar(window: &Window) -> Option<AnyElement> {
    if !embedded() { return None }
    let watch = canvas(|_, _, _| (), |_, _, window, _| window.on_mouse_event(|ev: &MouseDownEvent, phase, _, cx| {
        if phase == DispatchPhase::Capture && !BAR_AT.with(|b| b.get()).is_some_and(|b| b.contains(&ev.position)) { pressed(&ev.modifiers, cx) }
    }))
        .absolute().size_0();
    let n = ATTACHED.with(|a| a.borrow().len());
    if n == 0 || host_name() != "Claude" { OPEN.with(|o| o.set(false)); BAR_AT.with(|b| b.set(None)); return Some(watch.into_any_element()) }
    let items = ATTACHED.with(|a| a.borrow().all().map(|p| (p.key.clone(), p.block.title.clone().unwrap_or_default())).collect::<Vec<_>>());
    let act = std::rc::Rc::new(|act: BarAct, cx: &mut App| {
        let changed = match act {
            BarAct::Toggle => { OPEN.with(|o| o.set(!o.get())); true }
            BarAct::Remove(k) => ATTACHED.with(|a| a.borrow_mut().remove(&k)),
            BarAct::Clear => { OPEN.with(|o| o.set(false)); ATTACHED.with(|a| a.borrow_mut().clear()) }
        };
        if changed { cx.refresh_windows() }
    });
    // at the window's foot, centred, as the toasts are placed (design::toast)
    let (vw, vh) = (window.viewport_size().width, window.viewport_size().height);
    let bar = deferred(anchored().anchor(Anchor::BottomLeft).position(point(px(0.), vh - px(12.))).position_mode(AnchoredPositionMode::Window)
        .child(div().w(vw).flex().justify_center().child(div().relative().child(bar_view(OPEN.with(|o| o.get()), &items, "Claude", act))
            .child(canvas(|b, _, _| BAR_AT.with(|at| at.set(Some(b))), |_, _, _, _| ()).absolute().inset_0())))).with_priority(15);
    Some(div().child(watch).child(bar).into_any_element())
}

/// What the bar's buttons do.
pub enum BarAct { Toggle, Remove(String), Clear }

/// The bar itself (the gallery shows one): `open` listing `items` (key, label), its buttons
/// doing `act`.
pub fn bar_view(open: bool, items: &[(String, String)], host: &str, act: std::rc::Rc<dyn Fn(BarAct, &mut App)>) -> AnyElement {
    use crate::design::{Button, ButtonSize, color};
    let l = crate::settings::lang();
    let on = |f: fn(&str) -> BarAct, k: &str| { let (act, k) = (act.clone(), k.to_string()); move |_: &ClickEvent, _: &mut Window, cx: &mut App| act(f(&k), cx) };
    let head = Button::ghost("live-bar").sized(ButtonSize::Sm).icon(if open { "chevron-down" } else { "chevrons-up-down" })
        .label(say!(l, "已附给 {}：{} 段", "Attached for {}: {}", host, items.len()))
        .on_click(on(|_| BarAct::Toggle, ""));
    let list = open.then(|| div().flex().flex_col().gap(px(2.)).pb(px(4.)).children(items.iter().enumerate().map(|(i, (key, label))| {
        div().flex().items_center().gap(px(4.)).h(px(28.)).pl(px(8.))
            .child(div().flex_1().min_w_0().truncate().text_color(color::foreground()).child(label.clone()))
            .child(Button::ghost(("live-x", i)).sized(ButtonSize::Sm).icon("x").on_click(on(|k| BarAct::Remove(k.into()), key)))
    })).child(div().flex().justify_end().child(Button::ghost("live-clear").sized(ButtonSize::Sm).label(say!(l, "全部清除", "Clear all")).on_click(on(|_| BarAct::Clear, "")))));
    crate::design::Popover::new("live-attached").occlude().w(px(280.)).p(px(4.)).flex().flex_col().text_size(px(13.))
        .children(list).child(div().flex().justify_center().child(head)).into_any_element()
}

// ---- the loop (wasm)

#[cfg(target_family = "wasm")]
thread_local! {
    /// Documents the page asked to open (`quietPanel.open`), waiting for the window.
    static TO_OPEN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(vec![]) };
    /// The host's theme (`quietPanel.theme`), waiting.
    static THEME: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// In the panel: `window.quietPanel`, and a look every 350 ms that opens what the page asked for
/// and tells the host what is open and selected when that changed.
#[cfg(target_family = "wasm")]
pub fn start(cx: &mut App) {
    use wasm_bindgen::prelude::*;
    let Some(w) = web_sys::window() else { return };
    let panel = js_sys::Object::new();
    let open = Closure::<dyn Fn(JsValue)>::new(|t: JsValue| if let Some(t) = t.as_string() { TO_OPEN.with(|o| o.borrow_mut().push(t)) });
    let theme = Closure::<dyn Fn(JsValue)>::new(|t: JsValue| if let Some(t) = t.as_string() { THEME.with(|o| *o.borrow_mut() = Some(t)) });
    let _ = js_sys::Reflect::set(&panel, &"open".into(), open.as_ref());
    let _ = js_sys::Reflect::set(&panel, &"theme".into(), theme.as_ref());
    let _ = js_sys::Reflect::set(&w, &"quietPanel".into(), &panel);
    open.forget();
    theme.forget();
    // every key, before the focused view takes it (`keyed`)
    cx.intercept_keystrokes(|ev, _, cx| keyed(&ev.keystroke, cx)).detach();
    cx.spawn(async |cx| {
        let mut last = None::<Vec<Block>>;
        loop {
            cx.background_executor().timer(std::time::Duration::from_millis(350)).await;
            cx.update(|cx| {
                take_asks(cx);
                if !available() { return }
                let now = look(cx);
                if last.as_ref() != Some(&now) { context(&now); last = Some(now); }
            });
        }
    }).detach();
}

/// The front window's Workspace.
#[cfg(target_family = "wasm")]
fn front(cx: &App) -> Option<WindowHandle<Workspace>> {
    cx.active_window().and_then(|w| w.downcast::<Workspace>()).or_else(|| cx.windows().into_iter().find_map(|w| w.downcast::<Workspace>()))
}

/// The context as it is now: the open document, then what is attached (taking in the selection
/// now, and marking the passages in the page).
#[cfg(target_family = "wasm")]
fn look(cx: &mut App) -> Vec<Block> {
    let Some(h) = front(cx) else { return vec![context_block(None)] };
    h.update(cx, |ws, window, cx| {
        let doc = ws.current.as_deref().and_then(|id| doc_of(ws, id));
        let mut blocks = vec![context_block(doc.as_ref())];
        let Some(editor) = ws.editor.clone() else { ATTACHED.with(|a| a.borrow_mut().clear()); return blocks };
        // the user gone to the host's composer to write (the page without the focus, and no press
        // or key in it since): what is attached stays as it was
        let g = GESTURE.with(|g| g.get());
        let away = !window.is_window_active() && SEEN.with(|s| s.replace(g.n)) == g.n;
        if window.is_window_active() { SEEN.with(|s| s.set(g.n)) }
        if live_on() && away {
            ATTACHED.with(|a| blocks.extend(a.borrow().all().map(|p| p.block.clone())));
        } else if live_on() {
            let now = doc.as_ref().and_then(|d| editor.read(cx).live_pick(d, window, cx));
            let changed = ATTACHED.with(|a| a.borrow_mut().see(now, g));
            // the passages marked in the page, as they are now (the bar can let one go)
            let marks = doc.as_ref().map(|d| marks(&d.path)).unwrap_or_default();
            if editor.read(cx).attached != marks { editor.update(cx, |e, cx| { e.attached = marks; cx.notify() }); }
            if changed {
                window.refresh();
                // the first time: what happens, once (设置 says how to turn it off)
                if !crate::settings::prefs().live_context_hinted && ATTACHED.with(|a| !a.borrow().is_empty()) {
                    ws.set_pref(|p| p.live_context_hinted = true, cx);
                    let l = crate::settings::lang();
                    ws.show_toast_kind(crate::ui::ToastKind::Info, &say!(l, "划选的内容会自动作为上下文给 {}", "What you select goes to {} as context", host_name()), cx);
                }
            }
            ATTACHED.with(|a| blocks.extend(a.borrow().all().map(|p| p.block.clone())));
        } else if ATTACHED.with(|a| a.borrow_mut().clear()) {
            editor.update(cx, |e, cx| { e.attached.clear(); cx.notify() });
        }
        blocks
    }).unwrap_or_else(|_| vec![context_block(None)])
}

/// What the page asked for: documents to open (once the library is listed) and the theme.
#[cfg(target_family = "wasm")]
fn take_asks(cx: &mut App) {
    let Some(h) = front(cx) else { return };
    if let Some(t) = THEME.with(|t| t.borrow_mut().take()) {
        let to = if t == "dark" { "dark" } else { "light" };
        let _ = h.update(cx, |ws, _, cx| if crate::settings::prefs().appearance != to { ws.set_pref(|p| p.appearance = to.into(), cx) });
    }
    if TO_OPEN.with(|o| o.borrow().is_empty()) || h.read(cx).map_or(true, |ws| ws.store.loading()) { return }
    for t in TO_OPEN.with(|o| std::mem::take(&mut *o.borrow_mut())) {
        let _ = h.update(cx, |ws, window, cx| match link_for(ws, &t) {
            Some(url) => ws.open_link(&url, window, cx),
            None => { ws.show_toast_kind(crate::ui::ToastKind::Error, crate::settings::tr("找不到这篇文档：它可能已被移走或删除，或者所在的文件夹不在侧栏里", "Document not found: it may have been moved or deleted, or its folder isn't in the sidebar"), cx); cx.notify(); }
        });
    }
}

/// `target` as a `quietmd://` link: one already, or a document path as the CLI takes it
/// (`工作/周报`, `工作/周报.xml#3~k7f2`, a title), resolved the way session.rs `find_entry` does.
#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
pub fn link_for(ws: &Workspace, target: &str) -> Option<String> {
    use fdl_core::app_url::{SCHEME, Target};
    let t = target.trim();
    if t.get(..SCHEME.len() + 3).is_some_and(|s| s.eq_ignore_ascii_case(&format!("{SCHEME}://"))) { return Some(t.to_string()) }
    let (path, block) = match t.split_once('#') { Some((p, b)) => (p, Some(format!("#{b}"))), None => (t, None) };
    let tops: Vec<(String, String)> = ws.entries.iter().map(|e| e.top.clone()).collect::<std::collections::BTreeSet<_>>().into_iter()
        .map(|k| { let n = ws.store.top_path(&k).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default(); (k, n) }).collect();
    let id = find_doc(ws.entries.iter().filter(|e| e.meta.folder.is_none()).map(|e| (e.id.as_str(), e.top.as_str(), e.meta.rel.as_str(), e.title.as_str())), &tops, path)?;
    let top = ws.entries.iter().find(|e| e.id == id).map(|e| e.top.clone());
    Some(Target::Doc { top, doc: id, block: block.filter(|b| fdl_core::block_ref::parse(b).is_some()), comment: None, element: None }.to_url())
}

/// The one document (id, top key, path in its top, title) at `spec`: its top-level folder first
/// (by key, else name), then the path, the path without its extension, the title or file name.
/// A spec whose first part names no top-level folder is looked for in all of them.
#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
fn find_doc<'a>(docs: impl Iterator<Item = (&'a str, &'a str, &'a str, &'a str)> + Clone, tops: &[(String, String)], spec: &str) -> Option<String> {
    let s = spec.trim().trim_start_matches("./").trim_matches('/');
    if s.is_empty() { return None }
    if let Some((id, ..)) = docs.clone().find(|d| d.0 == s) { return Some(id.to_string()) }
    let (first, rest) = s.split_once('/').unwrap_or((s, ""));
    let top = tops.iter().find(|t| t.0 == first).or_else(|| tops.iter().find(|t| t.1.to_lowercase() == first.to_lowercase()));
    let stem = |rel: &str| rel.rsplit_once('.').map_or(rel.to_string(), |(a, _)| a.to_string());
    let pick = |want: &str, top: Option<&str>| -> Option<String> {
        let in_top = docs.clone().filter(|d| top.is_none_or(|t| d.1 == t));
        for test in [&(|d: &(&str, &str, &str, &str)| d.2 == want) as &dyn Fn(&(&str, &str, &str, &str)) -> bool,
            &|d| stem(d.2) == want, &|d| d.3 == want || stem(d.2.rsplit('/').next().unwrap_or("")) == want] {
            let hits: Vec<_> = in_top.clone().filter(|d| test(d)).collect();
            if hits.len() == 1 { return Some(hits[0].0.to_string()) }
            if hits.len() > 1 { return None }
        }
        None
    };
    match top { Some(t) if !rest.is_empty() => pick(rest, Some(&t.0)), _ => pick(s, None) }
}

#[cfg(test)]
mod tests {
    use super::{Attached, Block, BoardItem, Doc, Gesture, Lang, Passage, Picked, TablePick, board_in, cli_path, context_in, cut, find_doc, quoted, table_in};

    #[test]
    fn paths_are_the_clis() {
        assert_eq!(cli_path("工作", "周报.xml"), "工作/周报");
        assert_eq!(cli_path("工作", "/项目/方案/方案.md"), "工作/项目/方案/方案");
        assert_eq!(cli_path("工作", "v1.2/说明"), "工作/v1.2/说明");
        assert_eq!(cli_path("", "a.xml"), "a");
    }

    #[test]
    fn documents_are_found_as_the_cli_finds_them() {
        let docs = [("d1", "k1", "周报.xml", "周报"), ("d2", "k1", "项目/方案.md", "方案"), ("d3", "k2", "周报.xml", "周报"), ("d4", "k2", "随笔.xml", "春天")];
        let tops = [("k1".to_string(), "工作".to_string()), ("k2".to_string(), "生活".to_string())];
        let find = |s| find_doc(docs.iter().copied(), &tops, s);
        assert_eq!(find("工作/周报").as_deref(), Some("d1"));
        assert_eq!(find("生活/周报.xml").as_deref(), Some("d3"));
        assert_eq!(find("k2/周报").as_deref(), Some("d3"));
        assert_eq!(find("工作/项目/方案").as_deref(), Some("d2"));
        assert_eq!(find("方案").as_deref(), Some("d2"));
        assert_eq!(find("春天").as_deref(), Some("d4"));
        assert_eq!(find("d4").as_deref(), Some("d4"));
        assert_eq!(find("周报"), None, "in two top-level folders");
        assert_eq!(find("工作/没有"), None);
    }

    #[test]
    fn what_the_context_gets() {
        let doc = Doc { title: "周报".into(), path: "工作/周报".into() };
        let p = Picked { text: "第一行\n\n第二行".into(), refs: vec!["#3~k7f2".into()] };
        let ask = vec![quoted(Lang::Zh, &doc, &p)];
        assert_eq!(ask, vec![Block { title: Some("Quiet · 周报 #3".into()), text: "《周报》中的这段：\n\n> 第一行\n>\n> 第二行\n\n位置：工作/周报#3~k7f2".into() }]);
        let two = Picked { text: "x".into(), refs: vec!["#3~k7f2".into(), "#4~abcd".into()] };
        assert_eq!(quoted(Lang::Zh, &doc, &two).title.as_deref(), Some("Quiet · 周报 #3 #4"));
        let c = context_in(Lang::Zh, Some(&doc));
        assert_eq!(c.title.as_deref(), Some("Quiet：周报"));
        assert_eq!(c.text, "正在 Quiet 里看《周报》\n文档（quiet CLI 路径）：工作/周报");
        assert_eq!(context_in(Lang::En, Some(&doc)).title.as_deref(), Some("Quiet: 周报"));
        assert_eq!(super::blocks_json(&ask), r#"[{"text":"《周报》中的这段：\n\n> 第一行\n>\n> 第二行\n\n位置：工作/周报#3~k7f2","title":"Quiet · 周报 #3"}]"#);
        assert_eq!(cut(&"字".repeat(5), 3), "字字字…");
    }

    #[test]
    fn a_table_quote() {
        let doc = Doc { title: "读书".into(), path: "生活/读书".into() };
        let p = TablePick { table: "书单".into(), header: vec!["书名".into(), "作者".into()], rows: vec![(12, vec!["三体".into(), "刘|慈欣".into()]), (15, vec!["球状闪电".into(), String::new()])] };
        let b = table_in(Lang::Zh, &doc, Some("#5~ab12"), &p);
        assert_eq!(b.title.as_deref(), Some("Quiet · 书单 · 2 行"));
        assert_eq!(b.text, "《读书》中数据表「书单」的这些行：\n\n| 书名 | 作者 |\n| --- | --- |\n| 三体 | 刘\\|慈欣 |\n| 球状闪电 | |\n位置：生活/读书#5~ab12 · 表「书单」· 行 r12、r15");
        let en = table_in(Lang::En, &doc, None, &TablePick { rows: p.rows[..1].to_vec(), ..p.clone() });
        assert_eq!(en.title.as_deref(), Some("Quiet · 书单 · 1 row"));
        assert!(en.text.ends_with("Location: 生活/读书 · table “书单” · rows r12"), "{}", en.text);
        // a long selection: the first rows, and how many there were
        let many = TablePick { rows: (0..80).map(|i| (i, vec![format!("{i}"), String::new()])).collect(), ..p };
        let b = table_in(Lang::Zh, &doc, None, &many);
        assert_eq!(b.title.as_deref(), Some("Quiet · 书单 · 80 行"));
        assert!(b.text.contains("（共 80 行，这里只引用了前 50 行）") && b.text.ends_with("r49") && !b.text.contains("r50"));
    }

    #[test]
    fn a_board_quote() {
        let doc = Doc { title: "草图".into(), path: "工作/草图".into() };
        let items = vec![BoardItem { id: "a1".into(), kind: "text".into(), text: "第一\n第二".into() }, BoardItem { id: "b2".into(), kind: "rectangle".into(), text: String::new() }, BoardItem { id: "f3".into(), kind: "frame".into(), text: "流程".into() }];
        let b = board_in(Lang::Zh, &doc, None, &items);
        assert_eq!(b.title.as_deref(), Some("Quiet · 草图 · 3 个元素"));
        assert_eq!(b.text, "《草图》画板中选中的这些元素：\n\n> 第一\n> 第二\n>\n> 流程\n\n- text `a1`：第一 第二\n- rectangle `b2`\n- frame `f3`：流程\n位置：工作/草图 · 元素 a1、b2、f3");
        let en = board_in(Lang::En, &doc, Some("#2~cd34"), &items[1..2]);
        assert_eq!(en.title.as_deref(), Some("Quiet · 草图 · 1 element"));
        assert_eq!(en.text, "These elements of the board in “草图”:\n\n- rectangle `b2`\nLocation: 工作/草图#2~cd34 · elements b2");
    }

    fn p(key: &str) -> Option<Passage> { Some(Passage { key: key.into(), block: Block { title: Some(key.into()), text: String::new() }, mark: None }) }
    fn keys(a: &Attached) -> Vec<&str> { a.all().map(|p| p.key.as_str()).collect() }
    const fn g(n: u64, adding: bool) -> Gesture { Gesture { n, adding, escaped: false } }

    #[test]
    fn selecting_replaces_and_cmd_selecting_adds() {
        let mut a = Attached::default();
        // a drag: what is selected grows, one passage throughout
        assert!(a.see(p("a1"), g(1, false)));
        assert!(a.see(p("a2"), g(1, false)));
        assert!(!a.see(p("a2"), g(1, false)), "nothing new");
        assert_eq!(keys(&a), ["a2"]);
        // ⌘-drags add, in order
        a.see(p("b"), g(2, true));
        a.see(p("c1"), g(3, true));
        a.see(p("c2"), g(3, true));
        assert_eq!(keys(&a), ["a2", "b", "c2"]);
        // ⌘-selecting one again doesn't make two of it
        a.see(p("b"), g(4, true));
        assert_eq!(keys(&a), ["a2", "c2", "b"]);
        // a ⌘-click selecting nothing keeps them all
        assert!(a.see(None, g(5, true)));
        assert_eq!(keys(&a), ["a2", "c2", "b"]);
        // a plain selection replaces them all
        a.see(p("d"), g(6, false));
        assert_eq!(keys(&a), ["d"]);
        // a plain click elsewhere lets it go
        a.see(p("e"), g(7, true));
        assert!(a.see(None, g(8, false)));
        assert!(a.is_empty());
        assert!(!a.see(None, g(9, false)));
    }

    #[test]
    fn a_plain_press_on_the_same_selection_lets_the_others_go() {
        let mut a = Attached::default();
        a.see(p("a"), g(1, false));
        a.see(p("b"), g(2, true));
        // pressed again without ⌘ and the selection is still b (a click on it): b alone
        assert!(a.see(p("b"), g(3, false)));
        assert_eq!(keys(&a), ["b"]);
    }

    #[test]
    fn one_can_be_let_go_or_all() {
        let mut a = Attached::default();
        a.see(p("a"), g(1, false));
        a.see(p("b"), g(2, true));
        a.see(p("c"), g(3, true));
        assert!(a.remove("b"));
        assert_eq!(keys(&a), ["a", "c"]);
        assert!(a.remove("c"), "the selection now");
        assert_eq!(keys(&a), ["a"]);
        assert!(!a.remove("x"));
        // the selection now let go stays gone while it is still selected
        assert!(!a.see(None, g(3, true)) || a.len() == 1);
        assert!(a.clear());
        assert!(!a.clear());
    }

    #[test]
    fn esc_lets_it_all_go_until_the_next_gesture() {
        let mut a = Attached::default();
        a.see(p("a"), g(1, false));
        a.see(p("b"), g(2, true));
        // Esc: the editor then selects the block, which isn't taken
        let esc = Gesture { n: 3, adding: false, escaped: true };
        assert!(a.see(p("block"), esc));
        assert!(!a.see(p("block"), esc));
        assert!(a.is_empty());
        // the next gesture selects as ever
        a.see(p("c"), g(4, false));
        assert_eq!(keys(&a), ["c"]);
    }
}
