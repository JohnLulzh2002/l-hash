use serde_json::{Map, Value, json};

use crate::i18n::{Key, Lang, t};
use crate::util;

pub struct ExportEntry<'a> {
    pub name: &'a str,
    pub path: String,
    pub status: &'static str,
    pub error: Option<&'a str>,
    pub size: Option<u64>,
    pub version: Option<&'a str>,
    pub modified: Option<String>,
    pub elapsed_ms: Option<u64>,
    pub hashes: Vec<(&'static str, String)>,
}

pub fn make_txt(entries: &[ExportEntry], lang: Lang) -> String {
    let mut out = String::new();
    for e in entries {
        out.push_str(&format!("==== {} ====\n", e.name));
        out.push_str(&format!("{}: {}\n", t(lang, Key::LabelPath), e.path));
        if let Some(size) = e.size {
            out.push_str(&format!(
                "{}: {} ({} {})\n",
                t(lang, Key::LabelSize),
                util::fmt_size(size),
                size,
                t(lang, Key::UnitBytes)
            ));
        }
        if let Some(version) = e.version {
            out.push_str(&format!("{}: {version}\n", t(lang, Key::LabelVersion)));
        }
        if let Some(modified) = &e.modified {
            out.push_str(&format!("{}: {modified}\n", t(lang, Key::LabelModified)));
        }
        if let Some(ms) = e.elapsed_ms {
            out.push_str(&format!(
                "{}: {}\n",
                t(lang, Key::LabelElapsed),
                util::fmt_elapsed_ms(ms as f64)
            ));
        }
        if let Some(err) = e.error {
            out.push_str(&format!("{}: {err}\n", t(lang, Key::StatusFailed)));
        }
        for (label, hash) in &e.hashes {
            out.push_str(&format!("{label}: {hash}\n"));
        }
        out.push('\n');
    }
    out
}

pub fn make_json(entries: &[ExportEntry]) -> String {
    let list: Vec<Value> = entries
        .iter()
        .map(|e| {
            let mut obj = Map::new();
            obj.insert("name".into(), json!(e.name));
            obj.insert("path".into(), json!(e.path));
            obj.insert("status".into(), json!(e.status));
            if let Some(err) = e.error {
                obj.insert("error".into(), json!(err));
            }
            obj.insert("size".into(), json!(e.size));
            obj.insert("version".into(), json!(e.version));
            obj.insert("modified".into(), json!(e.modified));
            obj.insert("elapsed_ms".into(), json!(e.elapsed_ms));
            let mut hashes = Map::new();
            for (label, hash) in &e.hashes {
                hashes.insert((*label).to_owned(), json!(hash));
            }
            obj.insert("hashes".into(), Value::Object(hashes));
            Value::Object(obj)
        })
        .collect();
    let doc = json!({
        "generated_at": util::now_rfc3339(),
        "entries": list,
    });
    let mut text = serde_json::to_string_pretty(&doc).unwrap_or_default();
    text.push('\n');
    text
}
