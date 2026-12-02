//! Next generations (7.1, 3.4): drafts exported again into a library that holds sealed objects.
//!
//! The tools write fresh drafts, with no `base`. Exported again into a library whose objects were
//! sealed from an earlier export, every draft has a predecessor: the newest object of the same
//! type and title (the one no other object names as `base`). [`plan`] decides for each draft,
//! from the bottom of the tree up:
//!
//! - **unchanged:** its files are those of its predecessor (but `history.json`, and the `base`
//!   line of the predecessor's `toa.yaml`), once the drafts it names that are unchanged are
//!   written as their objects. The draft is removed and its name written as the object.
//! - **next:** it differs, or names a draft that is next or new. It gets `base: <predecessor>`
//!   after the `toa:` line, as `toa draft` writes it, and its readable name the next generation.
//! - **new:** no object of its type and title. It stays as it is.
//!
//! Drafts that have `base` already are left as they are. Sealing (`toa seal`) does the rest; a
//! draft decided next whose content turns out the same as its predecessor's goes back to it then.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use toa_core::manifest::Node;

use crate::library::{self, Entry};
use crate::names;

/// What becomes of one draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// The same as this object.
    Unchanged(String),
    /// The next generation of this object, of this generation.
    Next(String, u64),
    /// No object of its type and title.
    New,
    /// It has `base` already.
    HasBase,
}

/// The decisions, by draft name.
pub type Plan = BTreeMap<String, Decision>;

/// The files of a draft or an object, by their paths with `/`, `history.json` left out.
fn files(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    fn walk(d: &Path, root: &Path, out: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
        let rd = std::fs::read_dir(d).map_err(|e| format!("{}: {e}", d.display()))?;
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out)?;
            } else {
                let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                if rel != "history.json" {
                    out.insert(rel, std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?);
                }
            }
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out)?;
    Ok(out)
}

/// The draft names written in a text: `<prefix>_draft-<tag>`, whole.
pub fn draft_names(text: &str) -> Vec<String> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(k) = text[i..].find("_draft-") {
        let at = i + k;
        let mut s = at;
        while s > 0 && b[s - 1].is_ascii_lowercase() {
            s -= 1;
        }
        let mut e = at + "_draft-".len();
        while e < b.len() && (b[e].is_ascii_lowercase() || b[e].is_ascii_digit() || b[e] == b'-') {
            e += 1;
        }
        let before_ok = s == 0 || !(b[s - 1].is_ascii_alphanumeric() || b[s - 1] == b'_');
        if s < at && e > at + "_draft-".len() && before_ok && names::is_draft(&text[s..e]) {
            out.push(text[s..e].to_string());
        }
        i = e.max(at + 1);
    }
    out
}

/// A text with the draft names of `map` written as what they map to (whole names only).
pub fn replace_names(text: &str, map: &BTreeMap<String, String>) -> String {
    if map.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let b = text.as_bytes();
    let mut i = 0;
    while let Some(k) = text[i..].find("_draft-") {
        let at = i + k;
        let mut s = at;
        while s > 0 && b[s - 1].is_ascii_lowercase() {
            s -= 1;
        }
        let mut e = at + "_draft-".len();
        while e < b.len() && (b[e].is_ascii_lowercase() || b[e].is_ascii_digit() || b[e] == b'-') {
            e += 1;
        }
        let before_ok = s == 0 || !(b[s - 1].is_ascii_alphanumeric() || b[s - 1] == b'_');
        if before_ok && s >= last {
            if let Some(to) = map.get(&text[s..e]) {
                out.push_str(&text[last..s]);
                out.push_str(to);
                last = e;
            }
        }
        i = e.max(at + 1);
    }
    out.push_str(&text[last..]);
    out
}

fn field<'a>(e: &'a Entry, key: &str) -> Option<&'a str> {
    e.manifest.as_ref().ok().and_then(|m| m.get(key)).and_then(Node::as_str)
}

/// `toa.yaml` without its `base` line.
fn without_base(b: &[u8]) -> Vec<u8> {
    let t = String::from_utf8_lossy(b);
    let mut out = String::new();
    for line in t.split_inclusive('\n') {
        if !line.starts_with("base:") {
            out.push_str(line);
        }
    }
    out.into_bytes()
}

/// The generation of an object (3.4): the length of its `history.json` plus one.
pub fn generation(dir: &Path) -> u64 {
    std::fs::read(dir.join("history.json"))
        .ok()
        .and_then(|b| toa_core::history::read(&b).ok())
        .map_or(toa_core::history::FIRST, |h| h.generation())
}

/// The newest objects of each type and title: the objects no other object names as `base`.
fn newest_all(entries: &[Entry]) -> BTreeMap<(String, String), Vec<String>> {
    let bases: BTreeSet<&str> = entries.iter().filter(|e| !e.is_draft()).filter_map(|e| field(e, "base")).collect();
    let mut by: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for e in entries.iter().filter(|e| !e.is_draft()) {
        if let Some(t) = field(e, "title") {
            if !bases.contains(e.name.as_str()) {
                by.entry((e.prefix.clone(), t.to_string())).or_default().push(e.name.clone());
            }
        }
    }
    by
}

/// The tag of a draft in a readable name that sealing made from it, `<module>/<tag>.g<N>`.
fn tag_of_label(label: &str) -> Option<&str> {
    let rest = label.rsplit_once('/').map_or(label, |(_, r)| r);
    let (tag, g) = rest.rsplit_once(".g")?;
    g.bytes().all(|c| c.is_ascii_digit()).then_some(tag)
}

/// The newest object of each type and title: the objects no other object names as `base`.
/// A type and title with more than one is not usable: its objects are listed instead.
pub fn newest(entries: &[Entry]) -> BTreeMap<(String, String), Result<String, Vec<String>>> {
    let bases: BTreeSet<&str> = entries.iter().filter(|e| !e.is_draft()).filter_map(|e| field(e, "base")).collect();
    let mut by: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for e in entries.iter().filter(|e| !e.is_draft()) {
        if let Some(t) = field(e, "title") {
            if !bases.contains(e.name.as_str()) {
                by.entry((e.prefix.clone(), t.to_string())).or_default().push(e.name.clone());
            }
        }
    }
    by.into_iter().map(|(k, v)| (k, if v.len() == 1 { Ok(v[0].clone()) } else { Err(v) })).collect()
}

/// Decide what becomes of every draft of a library (see the module).
pub fn plan(dir: &Path) -> Result<Plan, String> {
    let entries = library::scan(dir);
    let newest = newest_all(&entries);
    let labels = library::object_labels(dir, &entries);
    let by_name: BTreeMap<&str, &Entry> = entries.iter().map(|e| (e.name.as_str(), e)).collect();
    let drafts: Vec<&Entry> = entries.iter().filter(|e| e.is_draft()).collect();
    let draft_set: BTreeSet<&str> = drafts.iter().map(|e| e.name.as_str()).collect();
    let mut out = Plan::new();
    let mut content: BTreeMap<String, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
    let mut named: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for d in &drafts {
        if let Err(e) = &d.manifest {
            return Err(format!("{}: {e}", d.name));
        }
        let fs = files(&d.dir)?;
        let mut n = BTreeSet::new();
        for b in fs.values() {
            if let Ok(t) = std::str::from_utf8(b) {
                n.extend(draft_names(t).into_iter().filter(|x| x != &d.name && draft_set.contains(x.as_str())));
            }
        }
        named.insert(d.name.clone(), n);
        content.insert(d.name.clone(), fs);
        if field(d, "base").is_some() {
            out.insert(d.name.clone(), Decision::HasBase);
        }
    }
    loop {
        let mut progress = false;
        for d in &drafts {
            if out.contains_key(&d.name) {
                continue;
            }
            let deps = &named[&d.name];
            if deps.iter().any(|x| !out.contains_key(x)) {
                continue;
            }
            progress = true;
            let title = field(d, "title").unwrap_or_default().to_string();
            let Some(cands) = newest.get(&(d.prefix.clone(), title.clone())) else {
                out.insert(d.name.clone(), Decision::New);
                continue;
            };
            let map: BTreeMap<String, String> = deps
                .iter()
                .filter_map(|x| match &out[x] {
                    Decision::Unchanged(o) => Some((x.clone(), o.clone())),
                    _ => None,
                })
                .collect();
            let mine: BTreeMap<String, Vec<u8>> = content[&d.name]
                .iter()
                .map(|(p, b)| {
                    let b = match std::str::from_utf8(b) {
                        Ok(t) => replace_names(t, &map).into_bytes(),
                        Err(_) => b.clone(),
                    };
                    (p.clone(), b)
                })
                .collect();
            let all_unchanged = deps.iter().all(|x| matches!(out[x], Decision::Unchanged(_)));
            let mut same = None;
            if all_unchanged {
                for c in cands {
                    let mut theirs = files(&by_name[c.as_str()].dir)?;
                    if let Some(m) = theirs.get_mut("toa.yaml") {
                        *m = without_base(m);
                    }
                    if mine == theirs {
                        same = Some(c.clone());
                        break;
                    }
                }
            }
            if let Some(c) = same {
                out.insert(d.name.clone(), Decision::Unchanged(c));
                continue;
            }
            // several of the same title: the one whose readable name carries this draft's tag
            let tag = d.name.split_once("_draft-").map(|(_, t)| t).unwrap_or_default();
            let pred = if cands.len() == 1 {
                cands[0].clone()
            } else {
                let by_tag: Vec<&String> =
                    cands.iter().filter(|c| labels.get(*c).and_then(|(l, _)| tag_of_label(l)) == Some(tag)).collect();
                match by_tag.as_slice() {
                    [one] => (*one).clone(),
                    _ => {
                        return Err(format!(
                            "{}: more than one newest object of its type and title ({}), none the same and none                              with its tag in its readable name: which one it follows cannot be told",
                            d.name,
                            cands.join(", ")
                        ))
                    }
                }
            };
            let g = generation(&by_name[pred.as_str()].dir) + 1;
            out.insert(d.name.clone(), Decision::Next(pred, g));
        }
        if !progress {
            break;
        }
    }
    let stuck: Vec<&str> = drafts.iter().map(|d| d.name.as_str()).filter(|n| !out.contains_key(*n)).collect();
    if !stuck.is_empty() {
        return Err(format!("drafts that name each other in a ring: {}", stuck.join(", ")));
    }
    Ok(out)
}

/// The readable name of the next generation: `.g<N>` at its end set to the generation.
pub fn next_label(label: &str, generation: u64) -> String {
    match label.rfind(".g") {
        Some(i) if i + 2 < label.len() && label[i + 2..].bytes().all(|c| c.is_ascii_digit()) => {
            format!("{}.g{generation}", &label[..i])
        }
        _ => label.to_string(),
    }
}

/// `toa.yaml` with `base: <name>` after its `toa:` line.
pub fn with_base(text: &str, base: &str) -> String {
    let mut out = String::with_capacity(text.len() + base.len() + 8);
    let mut done = false;
    for line in text.split_inclusive('\n') {
        out.push_str(line);
        if !done && line.starts_with("toa:") {
            out.push_str(&format!("base: {base}\n"));
            done = true;
        }
    }
    out
}

/// Carry out a plan: unchanged drafts removed and their names written as their objects in the
/// other drafts and in the tool's own file of labels; next generations given `base` and the
/// readable name of their generation.
pub fn apply(dir: &Path, plan: &Plan) -> Result<(), String> {
    let map: BTreeMap<String, String> = plan
        .iter()
        .filter_map(|(d, x)| match x {
            Decision::Unchanged(o) => Some((d.clone(), o.clone())),
            _ => None,
        })
        .collect();
    for (d, x) in plan {
        let p = dir.join(d);
        if let Decision::Unchanged(_) = x {
            std::fs::remove_dir_all(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            continue;
        }
        for (rel, b) in files(&p)? {
            let fp = p.join(&rel);
            let Ok(t) = String::from_utf8(b) else { continue };
            let mut n = replace_names(&t, &map);
            if let (Decision::Next(base, _), "toa.yaml") = (x, rel.as_str()) {
                n = with_base(&n, base);
            }
            if n != t {
                std::fs::write(&fp, n).map_err(|e| format!("{}: {e}", fp.display()))?;
            }
        }
    }
    let mut labels = library::labels(dir)?;
    for (d, x) in plan {
        match x {
            Decision::Unchanged(_) => {
                labels.remove(d);
            }
            Decision::Next(_, g) => {
                if let Some((l, _)) = labels.get_mut(d) {
                    *l = next_label(l, *g);
                }
            }
            _ => {}
        }
    }
    library::write_labels(dir, &labels)
}
