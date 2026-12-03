//! `toa-virtuoso check`: the drafts and objects of a library against TOA 0.2, for what sealing
//! checks (7.1 step 3): the object tree (3.1), the manifest (3.2, 3.3), the type file (3.5), and
//! the type checks of the types this tool writes (`ifc`, `ckt`, `tbn`, `tpl`, `lib`; chapters 12
//! to 15 and 19), with the files each may hold (3.5).
//!
//! A pre-seal self-check before `toa seal`. It computes the hash of objects (2.2), not of drafts,
//! and does not replace `toa seal` or the library check (6.4). What sealing reports as an error and
//! lets `-f` force (files a type does not hold, 3.5) is an error here too.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value as J;
use toa_core::manifest::{self, Node, Value};

use crate::convert::is_primitive;
use crate::library::{self, Entry};
use crate::names;
use crate::rnl;
use crate::spectre;
use crate::tbn::ANALYSES;

/// Severity of a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
    Note,
}

/// One finding.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub error: bool,
    pub level: Level,
    /// The object directory, relative to the library.
    pub object: String,
    pub message: String,
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let tag = match self.level {
            Level::Error => "error",
            Level::Warning => "warning",
            Level::Note => "note",
        };
        write!(f, "{tag}: {}: {}", self.object, self.message)
    }
}

/// The ten fields of a manifest (3.2.1).
const FIELDS: [&str; 10] =
    ["toa", "type", "title", "description", "tags", "author", "license", "base", "dependencies", "references"];

struct Ctx<'a> {
    by_name: BTreeMap<&'a str, Vec<&'a Entry>>,
    out: Vec<Finding>,
}

impl<'a> Ctx<'a> {
    fn err(&mut self, e: &Entry, m: impl Into<String>) {
        self.out.push(Finding { error: true, level: Level::Error, object: e.rel.clone(), message: m.into() });
    }
    fn warn(&mut self, e: &Entry, m: impl Into<String>) {
        self.out.push(Finding { error: false, level: Level::Warning, object: e.rel.clone(), message: m.into() });
    }
    fn note(&mut self, e: &Entry, m: impl Into<String>) {
        self.out.push(Finding { error: false, level: Level::Note, object: e.rel.clone(), message: m.into() });
    }
    /// The entry of that name in the same directory as `from`, else anywhere in the library.
    fn find(&self, from: &Entry, name: &str) -> Option<&'a Entry> {
        let v = self.by_name.get(name)?;
        v.iter().find(|x| x.dir.parent() == from.dir.parent()).or(v.first()).copied()
    }
}

fn s<'n>(m: &'n Node, k: &str) -> Option<&'n str> {
    m.get(k).and_then(Node::as_str)
}

/// The files of a directory: path relative to it, with `/`, and bytes; and its directories.
fn files_of(
    dir: &Path,
    base: &Path,
    files: &mut Vec<(String, Vec<u8>)>,
    dirs: &mut Vec<String>,
    problems: &mut Vec<String>,
) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut items: Vec<_> = rd.flatten().collect();
    items.sort_by_key(|e| e.file_name());
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    if items.is_empty() && dir != base {
        problems.push(format!("{}: an empty directory (3.1)", rel(dir, base)));
    }
    for e in items {
        let p = e.path();
        let n = e.file_name().to_string_lossy().to_string();
        let r = rel(&p, base);
        if let Some(why) = toa_core::tree::component_problem(&n, false) {
            problems.push(format!("{r}: {why} (3.1)"));
        }
        if let Some(other) = seen.insert(n.to_ascii_lowercase(), n.clone()) {
            problems.push(format!("{r}: differs from {other} only in case (3.1)"));
        }
        if names::is_named(&n) {
            problems.push(format!("{r}: an object or draft name inside an object (3.1)"));
        }
        let Ok(t) = e.file_type() else { continue };
        if t.is_symlink() {
            problems.push(format!("{r}: a symbolic link (3.1)"));
        } else if t.is_dir() {
            dirs.push(r);
            files_of(&p, base, files, dirs, problems);
        } else if t.is_file() {
            files.push((r, std::fs::read(&p).unwrap_or_default()));
        } else {
            problems.push(format!("{r}: not a regular file (3.1)"));
        }
    }
}

fn rel(p: &Path, base: &Path) -> String {
    p.strip_prefix(base).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

/// Check every draft and object of a library.
pub fn library(root: &Path) -> Result<Vec<Finding>, String> {
    if !root.is_dir() {
        return Err(format!("{}: not a directory", root.display()));
    }
    let entries = library::scan(root);
    let mut cx = Ctx { by_name: BTreeMap::new(), out: Vec::new() };
    for e in &entries {
        cx.by_name.entry(e.name.as_str()).or_default().push(e);
    }
    for e in &entries {
        one(&mut cx, e);
    }
    Ok(cx.out)
}

/// The JSON of a node.
fn json(n: &Node) -> J {
    manifest::to_json(n)
}

/// Every string value of a node that is a draft name, with its path.
fn draft_values(n: &Node, path: &str, out: &mut Vec<(String, String)>) {
    match &n.value {
        Value::Str(v) if names::is_draft(v) => out.push((path.to_string(), v.clone())),
        Value::Seq(items) => {
            for (i, x) in items.iter().enumerate() {
                draft_values(x, &format!("{path}[{i}]"), out);
            }
        }
        Value::Map(m) => {
            for (k, v) in m {
                if names::is_draft(&k.text) {
                    out.push((format!("{path}.<key>"), k.text.clone()));
                }
                draft_values(v, &format!("{path}.{}", k.text), out);
            }
        }
        _ => {}
    }
}

fn one(cx: &mut Ctx, e: &Entry) {
    // 3.1: the tree.
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    let mut problems = Vec::new();
    files_of(&e.dir, &e.dir, &mut files, &mut dirs, &mut problems);
    for p in problems {
        cx.err(e, p);
    }
    let paths: BTreeSet<String> = files.iter().map(|(p, _)| p.clone()).collect();
    if names::is_object(&e.name) {
        let fs: Vec<(&str, &[u8])> = files.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
        match toa_core::hash::hash_files(toa_core::hash::Algorithm::Sha1, &fs) {
            Ok(h) if e.name.ends_with(&h) => {}
            Ok(h) => cx.err(e, format!("the files hash to {h}, not to the hash in the name (7.4)")),
            Err(err) => cx.err(e, format!("no hash: {err}")),
        }
    }
    // 3.2: the manifest.
    let m = match &e.manifest {
        Ok(m) => m.clone(),
        Err(err) => {
            cx.err(e, format!("toa.yaml: {err}"));
            return;
        }
    };
    common(cx, e, &m);
    // 3.5: the type file.
    let tf = match &e.type_file {
        Some(Ok(t)) => Some(t.clone()),
        Some(Err(err)) => {
            cx.err(e, format!("{}.yaml: {err}", e.prefix));
            return;
        }
        None => None,
    };
    let deps: BTreeSet<String> = library::column(Some(&m), "dependencies", "toa").into_iter().collect();
    let file_deps: BTreeSet<String> = library::column(Some(&m), "dependencies", "file").into_iter().collect();
    // Draft names only where objects are named (2.4).
    let named = named_positions(&e.prefix);
    if let Some(t) = &tf {
        let mut found = Vec::new();
        draft_values(t, "", &mut found);
        for (path, v) in found {
            if !named(&path) {
                cx.err(e, format!("{}.yaml{path}: a draft name where no object is named (2.4)", e.prefix));
            } else if !deps.contains(&v) {
                cx.err(e, format!("{}.yaml{path}: {v} is not in dependencies.toa (3.5)", e.prefix));
            }
        }
    }
    let allowed: Box<dyn Fn(&str) -> bool> = match e.prefix.as_str() {
        "ifc" => ifc(cx, e, tf.as_ref(), &deps),
        "ckt" => ckt(cx, e, tf.as_ref(), &deps, &file_deps, &paths),
        "tbn" => tbn(cx, e, tf.as_ref(), &deps, &paths),
        "tpl" => tpl(cx, e, tf.as_ref(), &deps, &file_deps),
        "lib" => lib(cx, e, tf.as_ref(), &deps),
        _ => {
            cx.warn(e, format!("the type {} is not checked by this tool", e.prefix));
            return;
        }
    };
    for (p, _) in &files {
        let common = p == "toa.yaml"
            || p == "history.json"
            || p == "README.md"
            || (!p.contains('/') && p.starts_with("LICENSE"));
        let typed = *p == format!("{}.yaml", e.prefix);
        if p.ends_with(".v") || p.ends_with(".sv") {
            cx.err(e, format!("{p}: Verilog is not supported in 0.2 (D.1)"));
        } else if !(common || typed || allowed(p)) {
            cx.err(e, format!("{p}: not a file a {} holds (3.5; seal it with -f to keep it)", e.prefix));
        }
    }
}

/// Where a type file names objects (2.4, 3.5), as paths of [`draft_values`].
fn named_positions(prefix: &str) -> Box<dyn Fn(&str) -> bool> {
    match prefix {
        "ckt" => Box::new(|p: &str| p == ".ifc" || (p.starts_with(".uses.") && !p.ends_with(".<key>"))),
        "tbn" => Box::new(|p: &str| p == ".ifc"),
        "tpl" => Box::new(|p: &str| {
            p.starts_with(".configs.")
                && (p.ends_with(".tbn") || p.ends_with(".dut") || p.ends_with(".adp"))
                && p.matches('.').count() == 3
        }),
        "lib" => Box::new(|p: &str| p.starts_with(".members.") && p.ends_with(".<key>") && p.matches('.').count() == 2),
        "adp" => Box::new(|p: &str| p.starts_with(".ifc[")),
        "evd" => Box::new(|_: &str| false),
        _ => Box::new(|_: &str| false),
    }
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// 3.2 and 3.3: the fields of a manifest and the two relation fields.
fn common(cx: &mut Ctx, e: &Entry, m: &Node) {
    let Some(map) = m.as_map() else {
        cx.err(e, "toa.yaml: not a mapping");
        return;
    };
    for (k, _) in map {
        if !FIELDS.contains(&k.text.as_str()) {
            cx.err(e, format!("toa.yaml: the field {} is none of the ten (3.2.1)", k.text));
        }
    }
    if !matches!(m.get("toa").map(|v| &v.value), Some(Value::Int(1))) {
        cx.err(e, "toa.yaml: toa must be 1 (3.2.4)");
    } else if map.first().map(|(k, _)| k.text.as_str()) != Some("toa") {
        cx.warn(e, "toa.yaml: toa should be the first field (3.2.1)");
    }
    if s(m, "type") != Some(e.prefix.as_str()) {
        cx.err(e, format!("toa.yaml: type must be {} (2.1)", e.prefix));
    }
    match s(m, "title") {
        Some(t) if !t.trim().is_empty() => {
            if t.contains('\n') {
                cx.warn(e, "toa.yaml: the title should be one short line");
            }
        }
        _ => cx.err(e, "toa.yaml: title must be a string"),
    }
    for k in ["description", "author"] {
        if m.get(k).is_some() && s(m, k).is_none() {
            cx.err(e, format!("toa.yaml: {k} must be a string"));
        }
    }
    if let Some(t) = m.get("tags") {
        if !t.as_seq().is_some_and(|l| l.iter().all(|x| x.as_str().is_some())) {
            cx.err(e, "toa.yaml: tags must be a list of strings");
        }
    }
    if let Some(l) = m.get("license") {
        match l.as_str() {
            Some(l) => {
                if let Err(err) = toa_core::spdx::parse(l) {
                    cx.err(e, format!("toa.yaml: license: {err} (3.2.2)"));
                }
            }
            None => cx.err(e, "toa.yaml: license must be a string"),
        }
    }
    if let Some(b) = m.get("base") {
        match b.as_str() {
            Some(b) if names::is_named(b) => {
                if names::prefix_of(b) != e.prefix {
                    cx.warn(e, format!("toa.yaml: base {b} has another prefix (3.4)"));
                }
                if names::is_draft(b) && cx.find(e, b).is_none() {
                    cx.err(e, format!("toa.yaml: base {b} is not in this directory (7.1)"));
                }
            }
            _ => cx.err(e, "toa.yaml: base must be one object name (3.4)"),
        }
    }
    for field in ["dependencies", "references"] {
        let Some(d) = m.get(field) else { continue };
        let Some(cols) = d.as_map() else {
            cx.err(e, format!("toa.yaml: {field} must be a mapping of columns (3.3.1)"));
            continue;
        };
        for (col, items) in cols {
            match col.text.as_str() {
                "toa" | "file" => {}
                other => {
                    cx.err(
                        e,
                        format!("toa.yaml: {field}.{other}: a column this tool does not know; sealing stops (3.3.1)"),
                    );
                    continue;
                }
            }
            let Some(list) = items.as_seq() else {
                cx.err(e, format!("toa.yaml: {field}.{} must be a list", col.text));
                continue;
            };
            let mut seen = BTreeSet::new();
            for (i, it) in list.iter().enumerate() {
                let at = format!("toa.yaml: {field}.{}[{i}]", col.text);
                let key = if col.text == "toa" { "object" } else { "file" };
                let v = match (&it.value, it.get(key).and_then(Node::as_str)) {
                    (Value::Str(v), _) => v.clone(),
                    (Value::Map(_), Some(v)) => v.to_string(),
                    _ => {
                        cx.err(e, format!("{at}: a string, or a mapping with {key} (3.3.1)"));
                        continue;
                    }
                };
                if !seen.insert(v.clone()) {
                    cx.err(e, format!("{at}: {v} twice (3.3.1)"));
                }
                if let Some(n) = it.get("note") {
                    if n.as_str().is_none() {
                        cx.err(e, format!("{at}: note must be a string"));
                    }
                }
                if col.text == "toa" {
                    if !names::is_named(&v) {
                        cx.err(e, format!("{at}: {v} is not an object name (3.3.1)"));
                    } else if field == "dependencies" && cx.find(e, &v).is_none() {
                        if names::is_draft(&v) {
                            cx.err(e, format!("{at}: the draft {v} is not in this directory (7.1)"));
                        } else {
                            cx.warn(e, format!("{at}: {v} is not in this library (3.3.2)"));
                        }
                    }
                } else {
                    if v.contains('/') || v.contains('\\') || v.is_empty() {
                        cx.err(e, format!("{at}: a file name without / or \\ (3.3.1)"));
                    }
                    let mut pinned = false;
                    if let Some(mt) = it.get("match") {
                        pinned = true;
                        if !mt.as_seq().is_some_and(|l| {
                            !l.is_empty() && l.iter().all(|x| x.as_str().is_some_and(|s| !s.is_empty()))
                        }) {
                            cx.err(e, format!("{at}: match must be a list of one or more non-empty strings"));
                        }
                    }
                    if let Some(h) = it.get("sha256") {
                        pinned = true;
                        if !h.as_str().is_some_and(is_sha256) {
                            cx.err(e, format!("{at}: sha256 must be 64 lower-case hex digits"));
                        }
                    }
                    if field == "dependencies" && !pinned {
                        cx.warn(
                            e,
                            format!("{at}: {v} has neither match nor sha256; it can only be matched by name (3.3.1)"),
                        );
                    }
                }
            }
        }
    }
}

/// Fields of a mapping in a type file that this tool does not know.
fn unknown_keys(cx: &mut Ctx, e: &Entry, n: &Node, known: &[&str], at: &str) {
    for (k, _) in n.as_map().unwrap_or(&[]) {
        if !known.contains(&k.text.as_str()) {
            cx.err(e, format!("{at}: the field {} is not in the type specification (3.5)", k.text));
        }
    }
}

/// The pins of an interface: name and width.
fn pins(t: &Node) -> Vec<(String, usize)> {
    let width = |p: &Node| match p.get("width").map(|w| &w.value) {
        Some(Value::Int(w)) if *w >= 1 => *w as usize,
        _ => 1,
    };
    t.get("pins")
        .and_then(Node::as_seq)
        .unwrap_or(&[])
        .iter()
        .filter_map(|p| s(p, "name").map(|n| (n.to_string(), width(p))))
        .collect()
}

/// The pins of the interface an entry names, when it can be read.
fn ifc_pins(cx: &Ctx, from: &Entry, name: &str) -> Option<(String, Vec<(String, usize)>)> {
    let i = cx.find(from, name)?;
    let t = i.type_file.as_ref()?.as_ref().ok()?;
    Some((s(t, "module").unwrap_or_default().to_string(), pins(t)))
}

/// The terminals of the `@PIN`s of a symbol package that are names (not numbers): `terminal="A"`
/// and each name of `terminal=["A_1", "A_0"]`.
fn symbol_terminal_names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("@PIN(") {
        rest = &rest[i + 5..];
        let Some(j) = rest.find("terminal") else { break };
        let args = rest[j + 8..].trim_start();
        let Some(v) = args.strip_prefix('=') else { continue };
        let v = v.trim_start();
        let (inside, quoted) = if let Some(a) = v.strip_prefix('[') {
            (a.split(']').next().unwrap_or(""), true)
        } else {
            (v.split([',', ')']).next().unwrap_or(""), v.starts_with('"'))
        };
        if quoted {
            for part in inside.split(',') {
                let t = part.trim();
                if let Some(n) = t.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
                    out.push(n.to_string());
                }
            }
        }
    }
    out
}

/// Whether pins fit the ports of a subcircuit by position: a pin of width 1 is the next port, of
/// the same name; a pin of width N the next N ports.
fn fits(pins: &[(String, usize)], ports: &[String]) -> bool {
    let mut i = 0;
    for (name, w) in pins {
        if *w == 1 && ports.get(i) != Some(name) {
            return false;
        }
        i += w;
    }
    i == ports.len()
}

fn ifc(cx: &mut Ctx, e: &Entry, t: Option<&Node>, _deps: &BTreeSet<String>) -> Box<dyn Fn(&str) -> bool> {
    let Some(t) = t else {
        cx.err(e, "no ifc.yaml (12.3)");
        return Box::new(|p: &str| p == "symbol.rnl");
    };
    unknown_keys(cx, e, t, &["module", "pins"], "ifc.yaml");
    let module = s(t, "module").unwrap_or("");
    if !names::is_module(module) {
        cx.err(e, format!("ifc.yaml: module '{module}' is not of the form [a-z][a-z0-9]*(-[a-z0-9]+)* (12.2)"));
    }
    match t.get("pins").and_then(Node::as_seq) {
        Some(list) if !list.is_empty() => {
            let mut seen = BTreeSet::new();
            for (i, p) in list.iter().enumerate() {
                unknown_keys(
                    cx,
                    e,
                    p,
                    &["name", "kind", "direction", "width", "description"],
                    &format!("ifc.yaml: pins[{i}]"),
                );
                let pn = s(p, "name").unwrap_or("");
                if !names::is_pin_name(pn) {
                    cx.err(e, format!("ifc.yaml: pins[{i}].name '{pn}' is not of the form [a-zA-Z][a-zA-Z0-9_]*"));
                }
                if !seen.insert(pn.to_ascii_lowercase()) {
                    cx.err(e, format!("ifc.yaml: the pin '{pn}' twice, without regard to case (12.4)"));
                }
                if let Some(k) = s(p, "kind").or(p.get("kind").map(|_| "?")) {
                    if !["analog", "digital", "supply", "ground"].contains(&k) {
                        cx.err(e, format!("ifc.yaml: pins[{i}].kind '{k}'"));
                    }
                }
                if let Some(d) = s(p, "direction").or(p.get("direction").map(|_| "?")) {
                    if !["in", "out", "inout"].contains(&d) {
                        cx.err(e, format!("ifc.yaml: pins[{i}].direction '{d}'"));
                    }
                }
                if let Some(w) = p.get("width") {
                    if !matches!(w.value, Value::Int(x) if x >= 1) {
                        cx.err(e, format!("ifc.yaml: pins[{i}].width must be an integer from 1"));
                    }
                }
            }
        }
        _ => cx.err(e, "ifc.yaml: pins: one or more pins (12.2)"),
    }
    match std::fs::read_to_string(e.dir.join("symbol.rnl")) {
        Err(_) => cx.warn(e, "no symbol.rnl (it should have one, 12.3)"),
        Ok(text) => {
            let want = format!("@PACKAGE(name={}", names::rnl_quote(&names::package_name(module)));
            if !text.contains(&want) || !text.contains("@VERSION(\"0.4\")") {
                cx.err(
                    e,
                    format!("symbol.rnl must be an RNL 0.4 package named {} (12.3)", names::package_name(module)),
                );
            }
            let pins = pins(t);
            let plain = text.find("@SET-SYMBOL(terminals=[").map(|k| &text[k + 23..]).filter(|r| !r.starts_with('['));
            if let Some(rest) = plain {
                let list = &rest[..rest.find(']').unwrap_or(0)];
                let terms: Vec<String> = list
                    .split(',')
                    .map(|t| t.trim().trim_matches('"').replace("\"\"", "\""))
                    .filter(|t| !t.is_empty())
                    .collect();
                if !fits(&pins, &terms) {
                    cx.err(e, "symbol.rnl: the terminals of its rule do not fit the pins in order (12.4)");
                }
                for t in rnl::pin_terminals(&text) {
                    if !terms.contains(&t) {
                        cx.err(e, format!("symbol.rnl: the pin for '{t}' binds no terminal of its rule"));
                    }
                }
            }
        }
    }
    Box::new(|p: &str| p == "symbol.rnl")
}

/// The relative path `rel` from the directory of `from` inside an object: `None` when it leaves the
/// object or is absolute.
fn resolve(from: &str, rel: &str) -> Option<String> {
    if rel.starts_with('/') || rel.contains('\\') || rel.contains('$') || rel.contains(':') {
        return None;
    }
    let mut parts: Vec<&str> = from.rsplit_once('/').map(|(d, _)| d.split('/').collect()).unwrap_or_default();
    for s in rel.split('/') {
        match s {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

/// The files a netlist brings in: includes and Verilog-A, and the RNL packages its header names,
/// as paths inside the object; and what is wrong with them (13.4 item 3).
fn netlist_files(e: &Entry, file: &str, text: &str, problems: &mut Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    let lines: Vec<&str> = text.split('\n').collect();
    for st in spectre::statements(&lines) {
        let w: Vec<&str> = st.text.split_whitespace().collect();
        let Some(first) = w.first() else { continue };
        let k = first.to_ascii_lowercase();
        if ["include", "ahdl_include", ".include", ".inc", "hdl_include"].contains(&k.as_str()) {
            let p = w.get(1).map(|p| p.trim_matches('"')).unwrap_or("");
            match resolve(file, p) {
                Some(r) if e.dir.join(&r).is_file() => out.push(r),
                Some(r) => problems.push(format!("{file}:{}: {r} is not in the object (13.4)", st.start + 1)),
                None => problems.push(format!("{file}:{}: '{p}' leaves the object (13.4)", st.start + 1)),
            }
        }
    }
    if let Ok(recs) = rnl::records(&lines.iter().map(|l| l.to_string()).collect::<Vec<_>>()) {
        if let Some(h) = recs.first().filter(|r| r.is_header()) {
            for p in rnl::header_paths(&lines.iter().map(|l| l.to_string()).collect::<Vec<_>>(), h) {
                match resolve(file, &p) {
                    Some(r) if e.dir.join(&r).is_file() => out.push(r),
                    _ => problems.push(format!("{file}: the RNL package {p} is not in the object")),
                }
            }
        }
    }
    out
}

/// The netlist rules of 13.4 item 3 that need no parsing of statements: model cards, local paths.
fn netlist_rules(cx: &mut Ctx, e: &Entry, file: &str, text: &str, net: &spectre::Netlist) {
    for (line, what) in &net.forbidden {
        let w = what.to_ascii_lowercase();
        if w == "model" || w == ".model" || w == "library" || w == "section" || w == ".lib" {
            cx.err(e, format!("{file}:{line}: '{what}': no model cards or libraries in a netlist (13.4)"));
        }
    }
    for (line, what) in spectre::local_details(text, &[]) {
        cx.err(e, format!("{file}:{line}: {what} (13.4)"));
    }
}

fn read_netlists(cx: &mut Ctx, e: &Entry, t: &Node) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let list = t.get("files").and_then(|f| f.get("netlist")).and_then(Node::as_seq);
    match list {
        Some(l) if !l.is_empty() => {
            let mut seen = BTreeSet::new();
            for x in l {
                let Some(p) = x.as_str() else {
                    cx.err(e, "files.netlist: paths, strings");
                    continue;
                };
                if !seen.insert(p.to_string()) {
                    cx.err(e, format!("files.netlist: {p} twice"));
                }
                match std::fs::read(e.dir.join(p)) {
                    Ok(b) => out.push((p.to_string(), String::from_utf8_lossy(&b).into_owned())),
                    Err(_) => cx.err(e, format!("files.netlist: {p} is not in the object")),
                }
            }
        }
        _ => cx.err(e, "files.netlist: one or more files"),
    }
    out
}

fn ckt(
    cx: &mut Ctx,
    e: &Entry,
    t: Option<&Node>,
    deps: &BTreeSet<String>,
    file_deps: &BTreeSet<String>,
    _paths: &BTreeSet<String>,
) -> Box<dyn Fn(&str) -> bool> {
    let mut allowed: BTreeSet<String> = BTreeSet::new();
    let Some(t) = t else {
        cx.err(e, "no ckt.yaml (13.3)");
        return Box::new(move |p: &str| allowed.contains(p));
    };
    unknown_keys(cx, e, t, &["ifc", "subckt", "form", "files", "uses", "process"], "ckt.yaml");
    if let Some(f) = t.get("files") {
        unknown_keys(cx, e, f, &["netlist"], "ckt.yaml: files");
    }
    let ifc = s(t, "ifc").unwrap_or("");
    if !names::is_named(ifc) || names::prefix_of(ifc) != "ifc" {
        cx.err(e, "ckt.yaml: ifc must name an interface (13.2)");
    } else if !deps.contains(ifc) {
        cx.err(e, format!("ckt.yaml: ifc {ifc} is not in dependencies.toa (13.4)"));
    }
    let subckt = s(t, "subckt").unwrap_or("");
    if !names::is_subckt_name(subckt) {
        cx.err(e, format!("ckt.yaml: subckt '{subckt}' is not of the form [A-Za-z_][A-Za-z0-9_]*"));
    }
    let form = s(t, "form").unwrap_or("");
    if !names::is_word(form) {
        cx.err(e, "ckt.yaml: form must be of the form [a-z][a-z0-9_-]* (13.2)");
    }
    if t.get("process").is_some() && s(t, "process").is_none() {
        cx.err(e, "ckt.yaml: process must be a string");
    }
    let mut uses: BTreeMap<String, String> = BTreeMap::new();
    if let Some(u) = t.get("uses") {
        match u.as_map() {
            Some(m) => {
                for (k, v) in m {
                    let v = v.as_str().unwrap_or("");
                    if !names::is_subckt_name(&k.text) {
                        cx.err(e, format!("ckt.yaml: uses: the key '{}' is not a subcircuit name", k.text));
                    }
                    if !names::is_named(v) || names::prefix_of(v) != "ckt" {
                        cx.err(e, format!("ckt.yaml: uses.{}: '{v}' is not the name of a circuit", k.text));
                    } else if !deps.contains(v) {
                        cx.err(e, format!("ckt.yaml: uses.{} {v} is not in dependencies.toa (13.4)", k.text));
                    } else if let Some(c) = cx.find(e, v) {
                        if c.prefix != "ckt" {
                            cx.err(e, format!("ckt.yaml: uses.{}: {v} is not a circuit", k.text));
                        }
                    }
                    uses.insert(k.text.to_ascii_lowercase(), v.to_string());
                }
            }
            None => cx.err(e, "ckt.yaml: uses must be a mapping"),
        }
    }
    let netlists = read_netlists(cx, e, t);
    let mut defined: BTreeMap<String, usize> = BTreeMap::new();
    let mut ports_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut masters: BTreeSet<String> = BTreeSet::new();
    let mut queue: Vec<(String, String)> = netlists.clone();
    let mut done: BTreeSet<String> = BTreeSet::new();
    while let Some((file, text)) = queue.pop() {
        if !done.insert(file.clone()) {
            continue;
        }
        allowed.insert(file.clone());
        if file.ends_with(".va") || file.ends_with(".vams") {
            // Verilog-A modules count as subcircuits (13.2): `module name(a, b, c);`
            let flat = text.replace('\n', " ");
            for part in flat.split("module ").skip(1) {
                let name: String = part.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                let rest = part[name.len()..].trim_start();
                let ports = rest
                    .strip_prefix('(')
                    .and_then(|r| r.split_once(')'))
                    .map(|(p, _)| p.split(',').filter(|x| !x.trim().is_empty()).count())
                    .unwrap_or(0);
                if !name.is_empty() {
                    defined.insert(name.to_ascii_lowercase(), ports);
                }
            }
            continue;
        }
        let mut problems = Vec::new();
        for r in netlist_files(e, &file, &text, &mut problems) {
            if !done.contains(&r) {
                if let Ok(b) = std::fs::read(e.dir.join(&r)) {
                    if r.ends_with(".scs")
                        || r.ends_with(".sp")
                        || r.ends_with(".cir")
                        || r.ends_with(".va")
                        || r.ends_with(".vams")
                    {
                        queue.push((r.clone(), String::from_utf8_lossy(&b).into_owned()));
                    }
                }
                allowed.insert(r);
            }
        }
        for p in problems {
            cx.err(e, p);
        }
        match spectre::parse(&text) {
            Ok(net) => {
                netlist_rules(cx, e, &file, &text, &net);
                for st in &net.outside {
                    cx.warn(
                        e,
                        format!("{file}:{}: not a definition at the outermost level (13.4 item 4)", st.start + 1),
                    );
                }
                for sc in &net.subckts {
                    ports_of.insert(sc.name.to_ascii_lowercase(), sc.ports.clone());
                    if defined.insert(sc.name.to_ascii_lowercase(), sc.ports.len()).is_some() {
                        cx.warn(e, format!("{file}: {} defined twice, without regard to case (13.4)", sc.name));
                    }
                    for i in &sc.instances {
                        masters.insert(i.master.clone());
                    }
                }
            }
            Err(err) => cx.warn(e, format!("{file}: cannot read it ({err}); its subcircuits are not checked")),
        }
    }
    match defined.get(&subckt.to_ascii_lowercase()) {
        None if !netlists.is_empty() => {
            cx.err(e, format!("the subcircuit {subckt} is not defined in files.netlist (13.4)"))
        }
        Some(n) => {
            // 13.4 item 9: the terminals of the interface's symbol that are names are ports of
            // the subcircuit (a warning)
            if let Some(i) = cx.find(e, ifc) {
                if let Ok(text) = std::fs::read_to_string(i.dir.join("symbol.rnl")) {
                    let ports = ports_of.get(&subckt.to_ascii_lowercase()).cloned().unwrap_or_default();
                    let stray: Vec<String> =
                        symbol_terminal_names(&text).into_iter().filter(|t| !ports.contains(t)).collect();
                    if !stray.is_empty() {
                        cx.warn(
                            e,
                            format!(
                                "the symbol of {ifc} has terminals that are no ports of {subckt}: {} (13.4 item 9)",
                                stray.join(", ")
                            ),
                        );
                    }
                }
            }
            if let Some((_, pins)) = ifc_pins(cx, e, ifc) {
                let w: usize = pins.iter().map(|(_, w)| w).sum();
                if w != *n {
                    cx.err(e, format!("{subckt} has {n} ports, its interface {w} pins by width (13.4)"));
                }
            }
        }
        None => {}
    }
    for k in uses.keys() {
        if defined.contains_key(k) {
            cx.err(e, format!("uses: {k} is defined in this object (13.4)"));
        }
        if !masters.iter().any(|m| m.eq_ignore_ascii_case(k)) {
            cx.err(e, format!("uses: {k} is not instantiated (13.4)"));
        }
    }
    let devices: Vec<&String> = masters
        .iter()
        .filter(|m| {
            !defined.contains_key(&m.to_ascii_lowercase())
                && !uses.contains_key(&m.to_ascii_lowercase())
                && !is_primitive(m)
        })
        .collect();
    if !devices.is_empty() && file_deps.is_empty() {
        cx.warn(
            e,
            format!(
                "{} device(s) such as {} and no device definition file in dependencies.file (13.4 item 6)",
                devices.len(),
                devices[0]
            ),
        );
    }
    if devices.is_empty() && ["transistor", "passive", "gates"].contains(&form) {
        cx.warn(e, format!("form {form}, but no devices of a process"));
    }
    Box::new(move |p: &str| allowed.contains(p))
}

fn tbn(
    cx: &mut Ctx,
    e: &Entry,
    t: Option<&Node>,
    deps: &BTreeSet<String>,
    _paths: &BTreeSet<String>,
) -> Box<dyn Fn(&str) -> bool> {
    let mut allowed: BTreeSet<String> = BTreeSet::new();
    let mut entry_dir: Option<String> = None;
    let Some(t) = t else {
        cx.err(e, "no tbn.yaml (14.3)");
        return Box::new(move |p: &str| {
            allowed.contains(p) || entry_dir.as_ref().is_some_and(|d| p.starts_with(d.as_str()))
        });
    };
    unknown_keys(
        cx,
        e,
        t,
        &["ifc", "socket", "probes", "files", "analyze", "metrics", "parameters", "options", "simulators"],
        "tbn.yaml",
    );
    let ifc = s(t, "ifc").unwrap_or("");
    if !names::is_named(ifc) || names::prefix_of(ifc) != "ifc" {
        cx.err(e, "tbn.yaml: ifc must name an interface (14.2)");
    } else if !deps.contains(ifc) {
        cx.err(e, format!("tbn.yaml: ifc {ifc} is not in dependencies.toa (14.4)"));
    }
    let socket = s(t, "socket").unwrap_or("");
    if !names::is_subckt_name(socket) {
        cx.err(e, format!("tbn.yaml: socket '{socket}' is not of the form [A-Za-z_][A-Za-z0-9_]*"));
    }
    let mut probes = BTreeSet::new();
    for (i, p) in t.get("probes").and_then(Node::as_seq).unwrap_or(&[]).iter().enumerate() {
        unknown_keys(cx, e, p, &["name", "description"], &format!("tbn.yaml: probes[{i}]"));
        let n = s(p, "name").unwrap_or("");
        if !names::is_pin_name(n) {
            cx.err(e, format!("tbn.yaml: probes[{i}].name '{n}'"));
        }
        if s(p, "description").is_none() {
            cx.err(e, format!("tbn.yaml: probes[{i}] must have a description (14.2)"));
        }
        if !probes.insert(n.to_string()) {
            cx.err(e, format!("tbn.yaml: the probe {n} twice (14.4)"));
        }
    }
    // analyze
    match t.get("analyze") {
        Some(a) => {
            unknown_keys(cx, e, a, &["entry", "python", "results", "packages"], "tbn.yaml: analyze");
            match s(a, "entry") {
                Some(en) if e.dir.join(en).is_file() => {
                    allowed.insert(en.to_string());
                    entry_dir = Some(en.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default());
                }
                Some(en) => cx.err(e, format!("tbn.yaml: analyze.entry {en} is not in the object (14.4)")),
                None => cx.err(e, "tbn.yaml: analyze.entry must be written (14.2)"),
            }
            if s(a, "python").is_none() {
                cx.err(e, "tbn.yaml: analyze.python must be written (14.2)");
            }
            match s(a, "results") {
                Some("psfascii") | Some("nutascii") => {}
                other => cx.err(e, format!("tbn.yaml: analyze.results {other:?}: psfascii or nutascii (14.2)")),
            }
            if let Some(p) = s(a, "packages") {
                if e.dir.join(p).is_file() {
                    allowed.insert(p.to_string());
                } else {
                    cx.err(e, format!("tbn.yaml: analyze.packages {p} is not in the object"));
                }
            }
        }
        None => cx.err(e, "tbn.yaml: analyze must be written (14.2)"),
    }
    // metrics
    let mut ids = BTreeSet::new();
    match t.get("metrics").and_then(Node::as_seq) {
        Some(l) if !l.is_empty() => {
            for (i, m) in l.iter().enumerate() {
                let at = format!("tbn.yaml: metrics[{i}]");
                unknown_keys(cx, e, m, &["id", "unit", "better", "tolerance", "description"], &at);
                let id = s(m, "id").unwrap_or("");
                if !names::is_pin_name(id) {
                    cx.err(e, format!("{at}.id '{id}'"));
                }
                if !ids.insert(id.to_string()) {
                    cx.err(e, format!("{at}: the metric {id} twice (14.4)"));
                }
                if s(m, "unit").is_none() {
                    cx.err(e, format!("{at}.unit must be written"));
                }
                if !matches!(s(m, "better"), Some("lower" | "higher" | "none")) {
                    cx.err(e, format!("{at}.better: lower, higher or none"));
                }
                let tol = m.get("tolerance");
                let num =
                    |k: &str| tol.and_then(|x| x.get(k)).map(|v| matches!(v.value, Value::Int(_) | Value::Float(_)));
                match (num("abs"), num("rel")) {
                    (None, None) => cx.err(e, format!("{at}.tolerance: abs, rel or both (14.2)")),
                    (Some(false), _) | (_, Some(false)) => cx.err(e, format!("{at}.tolerance: numbers")),
                    _ => {}
                }
            }
        }
        _ => cx.err(e, "tbn.yaml: metrics: one or more (14.2)"),
    }
    let params: BTreeSet<String> =
        t.get("parameters").and_then(Node::as_map).unwrap_or(&[]).iter().map(|(k, _)| k.text.clone()).collect();
    for (k, v) in t.get("parameters").and_then(Node::as_map).unwrap_or(&[]) {
        unknown_keys(cx, e, v, &["unit", "description", "default"], &format!("tbn.yaml: parameters.{}", k.text));
        if let Some(d) = v.get("default") {
            if matches!(d.value, Value::Seq(_) | Value::Map(_) | Value::Null) {
                cx.err(e, format!("tbn.yaml: parameters.{}.default: one number, string or boolean (14.2)", k.text));
            }
        }
        if v.get("unit").is_none() {
            cx.warn(e, format!("tbn.yaml: parameters.{} has no unit", k.text));
        }
    }
    let mut options = BTreeSet::new();
    for (k, v) in t.get("options").and_then(Node::as_map).unwrap_or(&[]) {
        unknown_keys(cx, e, v, &["description", "default"], &format!("tbn.yaml: options.{}", k.text));
        if !names::is_option_name(&k.text) {
            cx.err(e, format!("tbn.yaml: the option {} is not of the form [a-z][a-z0-9_]* (14.2)", k.text));
        }
        if params.contains(&k.text) {
            cx.err(e, format!("tbn.yaml: {} is both an option and a parameter (14.4)", k.text));
        }
        options.insert(k.text.clone());
    }
    for (i, sm) in t.get("simulators").and_then(Node::as_seq).unwrap_or(&[]).iter().enumerate() {
        unknown_keys(cx, e, sm, &["name", "version", "flags"], &format!("tbn.yaml: simulators[{i}]"));
        if s(sm, "name").is_none() {
            cx.err(e, format!("tbn.yaml: simulators[{i}].name must be written"));
        }
    }
    // the netlist
    let netlists = read_netlists(cx, e, t);
    let pins = ifc_pins(cx, e, ifc).map(|(_, p)| p.iter().map(|(_, w)| w).sum::<usize>());
    let mut instances = Vec::new();
    let mut has_rnl = false;
    for (k, (file, text)) in netlists.iter().enumerate() {
        let rnl_lines: Vec<String> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_string()).collect();
        if rnl::records(&rnl_lines).map_or(true, |r| !r.is_empty()) {
            has_rnl = true;
        }
        allowed.insert(file.clone());
        let mut problems = Vec::new();
        for r in netlist_files(e, file, text, &mut problems) {
            allowed.insert(r);
        }
        for p in problems {
            cx.err(e, p);
        }
        let net = match spectre::parse(text) {
            Ok(n) => n,
            Err(err) => {
                cx.warn(e, format!("{file}: cannot read it ({err})"));
                continue;
            }
        };
        netlist_rules(cx, e, file, text, &net);
        if net.subckts.iter().any(|s| s.name.eq_ignore_ascii_case(socket)) {
            cx.err(e, format!("{file}: defines the socket {socket} (14.4)"));
        }
        if k > 0 {
            continue;
        }
        let lines: Vec<&str> = text.split('\n').collect();
        for st in spectre::statements(&lines) {
            let w: Vec<String> = st
                .text
                .split(|c: char| c.is_whitespace() || c == '(' || c == ')')
                .filter(|x| !x.is_empty())
                .map(String::from)
                .collect();
            let Some(first) = w.first() else { continue };
            if first.eq_ignore_ascii_case("parameters") {
                for p in &w[1..] {
                    let name = p.split('=').next().unwrap_or("");
                    if params.contains(name) {
                        cx.err(e, format!("{file}:{}: declares the parameter {name} (14.3)", st.start + 1));
                    }
                }
            }
            if w.get(1).is_some_and(|x| x == "options") {
                for p in &w[2..] {
                    let name = p.split('=').next().unwrap_or("");
                    if options.contains(name) {
                        cx.err(e, format!("{file}:{}: sets the option {name} (14.3)", st.start + 1));
                    }
                }
            }
            // an instance of the socket: `name (nodes) socket ...`
            if let Some(open) = st.text.find('(') {
                if let Some(close) = st.text.find(')') {
                    let master = st.text[close + 1..].split_whitespace().next().unwrap_or("");
                    if master.eq_ignore_ascii_case(socket) && open < close {
                        let nodes = st.text[open + 1..close].split_whitespace().count();
                        let name = st.text[..open].trim().to_string();
                        if let Some(n) = pins {
                            if n != nodes {
                                cx.err(
                                    e,
                                    format!(
                                        "{file}:{}: {name} has {nodes} nodes, the interface {n} pins by width (14.4)",
                                        st.start + 1
                                    ),
                                );
                            }
                        }
                        instances.push(name);
                    }
                }
            }
        }
        if instances.is_empty() {
            cx.err(e, format!("{file}: no instance of the socket {socket} (14.4)"));
        }
        // <instance>.<name> must be a probe
        for inst in &instances {
            let mut used = Vec::new();
            let mut inside = BTreeSet::new();
            let map: BTreeMap<String, String> = probes.iter().map(|p| (p.clone(), p.clone())).collect();
            for l in text.split('\n').filter(|l| !spectre::is_comment(l)) {
                crate::tbn::probe_names(l, inst, &map, &mut used, &mut inside);
            }
            for x in inside {
                cx.err(e, format!("{file}: {x} is not a probe of the testbench (14.4)"));
            }
        }
    }
    if !netlists.is_empty() && !has_rnl {
        cx.note(
            e,
            format!(
                "{}: no RNL drawing records (export the testbench cell with rnl-virtuoso and pass --drawing to maestro)",
                netlists[0].0
            ),
        );
    }
    let _ = ANALYSES;
    Box::new(move |p: &str| allowed.contains(p) || entry_dir.as_ref().is_some_and(|d| p.starts_with(d.as_str())))
}

/// Merge a config into a test (15.2 rule 1).
fn merge(
    into: &mut serde_json::Map<String, J>,
    from: &serde_json::Map<String, J>,
    clash: &mut Vec<String>,
    path: &str,
) {
    for (k, v) in from {
        let at = format!("{path}{k}");
        if v.is_null() {
            into.remove(k);
            continue;
        }
        match (into.get_mut(k), v) {
            (Some(J::Object(a)), J::Object(b)) => merge(a, b, clash, &format!("{at}.")),
            (Some(J::Array(a)), J::Array(b)) => {
                for x in b {
                    if !a.contains(x) {
                        a.push(x.clone());
                    }
                }
            }
            (Some(J::Object(_)), _) | (Some(_), J::Object(_)) | (Some(J::Array(_)), _) | (Some(_), J::Array(_)) => {
                clash.push(at);
            }
            _ => {
                // a mapping without its nulls
                let v = match v {
                    J::Object(m) => {
                        J::Object(m.iter().filter(|(_, x)| !x.is_null()).map(|(a, b)| (a.clone(), b.clone())).collect())
                    }
                    other => other.clone(),
                };
                into.insert(k.clone(), v);
            }
        }
    }
}

const CONFIG_KEYS: [&str; 9] =
    ["tbn", "dut", "adp", "probes", "models", "options", "parameters", "statistics", "requirements"];

fn tpl(
    cx: &mut Ctx,
    e: &Entry,
    t: Option<&Node>,
    deps: &BTreeSet<String>,
    file_deps: &BTreeSet<String>,
) -> Box<dyn Fn(&str) -> bool> {
    let Some(t) = t else {
        cx.err(e, "no tpl.yaml (15.3)");
        return Box::new(|_: &str| false);
    };
    unknown_keys(cx, e, t, &["configs", "tests"], "tpl.yaml");
    let mut configs: BTreeMap<String, serde_json::Map<String, J>> = BTreeMap::new();
    match t.get("configs").and_then(Node::as_map) {
        Some(m) => {
            for (k, v) in m {
                if !names::is_config_name(&k.text) {
                    cx.err(e, format!("tpl.yaml: the config name '{}' (15.2)", k.text));
                }
                unknown_keys(cx, e, v, &CONFIG_KEYS, &format!("tpl.yaml: configs.{}", k.text));
                for key in ["tbn", "dut", "adp"] {
                    if let Some(n) = s(v, key) {
                        if !deps.contains(n) {
                            cx.err(
                                e,
                                format!("tpl.yaml: configs.{}.{key} {n} is not in dependencies.toa (15.4)", k.text),
                            );
                        }
                        if names::prefix_of(n) != if key == "dut" { "ckt" } else { key } {
                            cx.err(e, format!("tpl.yaml: configs.{}.{key}: {n} has the wrong prefix", k.text));
                        }
                    }
                }
                for (i, m) in v.get("models").and_then(Node::as_seq).unwrap_or(&[]).iter().enumerate() {
                    match s(m, "file") {
                        Some(f) if file_deps.contains(f) => {}
                        Some(f) => cx.err(
                            e,
                            format!("tpl.yaml: configs.{}.models[{i}]: {f} is not in dependencies.file (15.4)", k.text),
                        ),
                        None => cx.err(e, format!("tpl.yaml: configs.{}.models[{i}] has no file", k.text)),
                    }
                }
                if let Some(st) = v.get("statistics") {
                    statistics(cx, e, st, &format!("tpl.yaml: configs.{}.statistics", k.text), false);
                }
                match json(v) {
                    J::Object(o) => {
                        configs.insert(k.text.clone(), o);
                    }
                    _ => cx.err(e, format!("tpl.yaml: configs.{} must be a mapping", k.text)),
                }
            }
        }
        None => cx.err(e, "tpl.yaml: configs must be a mapping (15.2)"),
    }
    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut test_names: BTreeSet<String> = BTreeSet::new();
    let Some(rows) = t.get("tests").and_then(Node::as_seq) else {
        cx.err(e, "tpl.yaml: tests must be a list (15.2)");
        return Box::new(|_: &str| false);
    };
    for (r, row) in rows.iter().enumerate() {
        let at = format!("tpl.yaml: tests[{r}]");
        let Some(items) = row.as_seq() else {
            cx.err(e, format!("{at}: a list of config names"));
            continue;
        };
        let mut lists: Vec<Vec<String>> = Vec::new();
        for it in items {
            match &it.value {
                Value::Str(n) => lists.push(vec![n.clone()]),
                Value::Seq(l) => lists.push(l.iter().filter_map(Node::as_str).map(String::from).collect()),
                _ => cx.err(e, format!("{at}: a config name or a list of them")),
            }
        }
        for l in &lists {
            for n in l {
                used.insert(n.clone());
                if !configs.contains_key(n) {
                    cx.err(e, format!("{at}: the config {n} is not defined (15.4)"));
                }
            }
        }
        // 15.4 item 2: one tbn per row, no config twice
        let mut seen = BTreeSet::new();
        for l in &lists {
            for n in l {
                if !seen.insert(n.clone()) && lists.iter().filter(|x| x.contains(n)).count() > 1 {
                    cx.err(e, format!("{at}: the config {n} twice in the row (15.4)"));
                }
            }
        }
        let tbn_positions =
            lists.iter().filter(|l| l.iter().any(|n| configs.get(n).is_some_and(|c| c.contains_key("tbn")))).count();
        if tbn_positions > 1 {
            cx.err(e, format!("{at}: more than one config writes tbn (15.4)"));
        }
        let combos = {
            let mut out: Vec<Vec<String>> = vec![Vec::new()];
            for l in &lists {
                let mut next = Vec::new();
                for o in &out {
                    for x in l {
                        let mut v = o.clone();
                        v.push(x.clone());
                        next.push(v);
                    }
                }
                out = next;
            }
            out
        };
        if combos.len() > 100_000 {
            cx.warn(e, format!("{at}: {} tests; not each checked", combos.len()));
            continue;
        }
        for combo in combos {
            let name = combo.join("/");
            if !test_names.insert(name.clone()) {
                cx.err(e, format!("{at}: the test {name} twice (15.4)"));
            }
            let mut merged = serde_json::Map::new();
            let mut clash = Vec::new();
            for n in &combo {
                if let Some(c) = configs.get(n) {
                    merge(&mut merged, c, &mut clash, "");
                }
            }
            for c in clash {
                cx.err(e, format!("test {name}: {c} is a mapping on one side and not on the other (15.4)"));
            }
            test_check(cx, e, &name, &merged);
        }
    }
    for n in configs.keys() {
        if !used.contains(n) {
            cx.warn(e, format!("tpl.yaml: the config {n} is used by no test (15.4)"));
        }
    }
    Box::new(|_: &str| false)
}

/// 15.4 items 4 and 5 for one test, with the testbench when it is in the library.
fn test_check(cx: &mut Ctx, e: &Entry, name: &str, t: &serde_json::Map<String, J>) {
    let (Some(tbn), Some(_dut)) = (t.get("tbn").and_then(J::as_str), t.get("dut").and_then(J::as_str)) else {
        cx.err(e, format!("test {name}: no tbn or no dut (15.4)"));
        return;
    };
    let Some(tb) = cx.find(e, tbn) else { return };
    let Some(Ok(tf)) = &tb.type_file else { return };
    let probes: BTreeSet<String> = tf
        .get("probes")
        .and_then(Node::as_seq)
        .unwrap_or(&[])
        .iter()
        .filter_map(|p| s(p, "name"))
        .map(String::from)
        .collect();
    let given: BTreeSet<String> =
        t.get("probes").and_then(J::as_object).map(|m| m.keys().cloned().collect()).unwrap_or_default();
    if probes != given {
        cx.err(e, format!("test {name}: probes {:?}, the testbench has {:?} (15.4)", given, probes));
    }
    let params = tf.get("parameters").and_then(Node::as_map).unwrap_or(&[]);
    let pv = t.get("parameters").and_then(J::as_object);
    for k in pv.map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default() {
        if !params.iter().any(|(p, _)| p.text == k) {
            cx.err(e, format!("test {name}: the parameter {k} is not one of the testbench (15.4)"));
        }
    }
    for (p, v) in params {
        if v.get("default").is_none() && !pv.is_some_and(|m| m.contains_key(&p.text)) {
            cx.err(e, format!("test {name}: the parameter {} has no value and no default (15.4)", p.text));
        }
    }
    let opts = tf.get("options").and_then(Node::as_map).unwrap_or(&[]);
    for k in t.get("options").and_then(J::as_object).map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default()
    {
        if !opts.iter().any(|(p, _)| p.text == k) {
            cx.err(e, format!("test {name}: the option {k} is not declared by the testbench (15.4)"));
        }
    }
    let ids: BTreeSet<String> = tf
        .get("metrics")
        .and_then(Node::as_seq)
        .unwrap_or(&[])
        .iter()
        .filter_map(|m| s(m, "id"))
        .map(String::from)
        .collect();
    for k in
        t.get("requirements").and_then(J::as_object).map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default()
    {
        if !ids.contains(&k) {
            cx.err(e, format!("test {name}: a requirement on {k}, which is no metric of the testbench (15.4)"));
        }
    }
    if let Some(d) = t.get("dut").and_then(J::as_str) {
        if let (Some(c), Some(tbifc)) = (cx.find(e, d), s(tf, "ifc")) {
            if let Some(Ok(ct)) = &c.type_file {
                if s(ct, "ifc") != Some(tbifc) && t.get("adp").is_none() {
                    cx.err(
                        e,
                        format!(
                            "test {name}: the testbench and the circuit have different interfaces and no adp (15.4)"
                        ),
                    );
                }
            }
        }
    }
}

/// The statistics of a Monte Carlo run (16.3); `mode` is required in a record, not in a plan.
fn statistics(cx: &mut Ctx, e: &Entry, st: &Node, at: &str, record: bool) {
    unknown_keys(cx, e, st, &["method", "sampling", "points", "seed", "first", "last", "mode"], at);
    if !matches!(s(st, "method"), Some("mismatch" | "process" | "both")) {
        cx.err(e, format!("{at}.method: mismatch, process or both (16.3)"));
    }
    if !matches!(s(st, "sampling"), Some("random" | "lds" | "lhs")) {
        cx.err(e, format!("{at}.sampling: random, lds or lhs (16.3)"));
    }
    let int = |k: &str| match st.get(k).map(|v| &v.value) {
        Some(Value::Int(i)) => Some(*i),
        _ => None,
    };
    let points = int("points");
    if !points.is_some_and(|p| p >= 1) {
        cx.err(e, format!("{at}.points: an integer from 1 (16.3)"));
    }
    if !int("seed").is_some_and(|x| x >= 1) {
        cx.err(e, format!("{at}.seed: a positive integer (16.3)"));
    }
    let first = int("first").unwrap_or(1);
    let last = int("last").or(points).unwrap_or(1);
    if first < 1 || points.is_some_and(|p| last > p) || last < first {
        cx.err(e, format!("{at}: 1 <= first <= last <= points (16.3)"));
    }
    match s(st, "mode") {
        Some("each" | "batch") => {}
        None if !record => {}
        other => cx.err(e, format!("{at}.mode {other:?}: each or batch (16.3)")),
    }
}

fn lib(cx: &mut Ctx, e: &Entry, t: Option<&Node>, deps: &BTreeSet<String>) -> Box<dyn Fn(&str) -> bool> {
    if deps.is_empty() {
        cx.err(e, "dependencies.toa: at least one member (19.5)");
    }
    if let Some(t) = t {
        unknown_keys(cx, e, t, &["members"], "lib.yaml");
        for (k, v) in t.get("members").and_then(Node::as_map).unwrap_or(&[]) {
            if !deps.contains(&k.text) {
                cx.err(e, format!("lib.yaml: members.{} is not in dependencies.toa (19.5)", k.text));
            }
            unknown_keys(cx, e, v, &["label", "group"], &format!("lib.yaml: members.{}", k.text));
        }
    }
    Box::new(|_: &str| false)
}
