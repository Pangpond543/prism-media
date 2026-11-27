//! Language layer — same rule as every Prism app: Thai is the source text, English lives in
//! `lang_en.rs` keyed by the Thai string (interpolations become `{}`). Proper names stay English.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static EN_ON: AtomicBool = AtomicBool::new(false);
static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();

fn map() -> &'static HashMap<&'static str, &'static str> {
    MAP.get_or_init(|| {
        let mut m = HashMap::new();
        for (th, en) in crate::lang_en::SHELL.iter().chain(crate::lang_en::extra().iter()) {
            m.insert(*th, *en);
        }
        m
    })
}

pub fn set_lang(en: bool) {
    EN_ON.store(en, Ordering::Relaxed);
}
pub fn is_en() -> bool {
    EN_ON.load(Ordering::Relaxed)
}
pub fn code() -> &'static str {
    if is_en() { "en" } else { "th" }
}

/// Translate a finished Thai string.
pub fn tr(s: &'static str) -> &'static str {
    if is_en() {
        if let Some(e) = map().get(s) {
            return e;
        }
    }
    s
}

/// "คลิป" after a count: English needs "1 clip" / "2 clips" (Thai has no plural).
pub fn clips(n: usize) -> &'static str {
    if n == 1 && is_en() { "clip" } else { tr("คลิป") }
}

/// Translate a template with `{}` holes, then fill them in order.
pub fn trf(tpl: &'static str, vals: &[&dyn std::fmt::Display]) -> String {
    let t = tr(tpl);
    let mut out = String::with_capacity(t.len() + 16);
    let mut it = vals.iter();
    let mut rest = t;
    while let Some(i) = rest.find("{}") {
        out.push_str(&rest[..i]);
        if let Some(v) = it.next() {
            out.push_str(&v.to_string());
        }
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}

/// `t!("…")` → `tr`, `t!("… {} …", a, b)` → `trf`.
#[macro_export]
macro_rules! t {
    ($s:literal) => { $crate::i18n::tr($s) };
    ($s:literal, $($v:expr),+ $(,)?) => { $crate::i18n::trf($s, &[$(&$v),+]) };
}
