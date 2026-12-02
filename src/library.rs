//! The library this tool writes into (TOA 0.2, 6.1 and 6.2): a git repository with every draft
//! side by side at its root, so that drafts that name each other are in one directory (7.1).
//!
//! Readable names and groups (6.2) belong to the person who puts objects into a library, and a
//! source list may only name objects, not drafts (5.1). Until the frozen library is made, this
//! tool keeps them in a file of its own at the root of the library, `toa-virtuoso.yaml`:
//!
//! ```yaml
//! labels:
//!   ckt_draft-amp-core: {label: amp-core/amp-core.g1, group: mylib}
//! ```
//!
//! The readable names are those `toa seal` gives (`toa_types::readable::label`, 6.2): one rule,
//! shared with `toa`; the groups are this tool's.
//!
//! [`frozen`] makes the frozen library (`lib`) of every draft and object of the library, with
//! these labels in its `lib.yaml` (19.2).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use toa_core::manifest::{self, Node};

use crate::names;
use crate::yaml::{self, Y};

/// The tool's own file at the root of a library.
pub const LABELS: &str = "toa-virtuoso.yaml";

/// One draft to write: its name, which is also its directory at the root, and its files.
#[derive(Debug, Clone)]
pub struct Draft {
    pub prefix: &'static str,
    /// The draft name, such as `ifc_draft-amp-core`.
    pub name: String,
    /// The readable name proposed (6.2), such as `amp-core/mylib.g1`.
    pub label: String,
    /// The group, such as the source library `mylib`.
    pub group: String,
    pub files: Vec<(String, Vec<u8>)>,
}

/// A draft or an object found in a library.
#[derive(Debug, Clone)]
pub struct Entry {
    /// The directory name: an object name or a draft name.
    pub name: String,
    pub prefix: String,
    pub dir: PathBuf,
    /// Relative to the library, with `/`.
    pub rel: String,
    /// `toa.yaml` as read, or why it could not be.
    pub manifest: Result<Node, String>,
    /// `<prefix>.yaml` as read, when there is one, or why it could not be read.
    pub type_file: Option<Result<Node, String>>,
}

impl Entry {
    pub fn is_draft(&self) -> bool {
        names::is_draft(&self.name)
    }

    /// The `dependencies.toa` of its manifest: names, the `object` of mappings.
    pub fn dependencies(&self) -> Vec<String> {
        column(self.manifest.as_ref().ok(), "dependencies", "toa")
    }
}

/// The names of a column of `dependencies` or `references`: strings, and the `object` or `file`
/// of mappings.
pub fn column(m: Option<&Node>, field: &str, col: &str) -> Vec<String> {
    let key = if col == "file" { "file" } else { "object" };
    m.and_then(|m| m.get(field))
        .and_then(|d| d.get(col))
        .and_then(Node::as_seq)
        .map(|s| {
            s.iter()
                .filter_map(|i| i.as_str().or_else(|| i.get(key).and_then(Node::as_str)))
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

/// Read a file in the YAML subset of TOA (3.2.3).
pub fn read_yaml(path: &Path) -> Result<Node, String> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    manifest::parse(&b)
        .map_err(|p| format!("{}: {}", path.display(), p.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("; ")))
}

fn scan_dir(dir: &Path, root: &Path, out: &mut Vec<Entry>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut items: Vec<_> = rd.flatten().collect();
    items.sort_by_key(|e| e.file_name());
    for e in items {
        let n = e.file_name().to_string_lossy().to_string();
        let p = e.path();
        if n.starts_with('.') || !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        if names::is_named(&n) {
            let prefix = names::prefix_of(&n).to_string();
            let tf = p.join(format!("{prefix}.yaml"));
            out.push(Entry {
                rel: p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/"),
                manifest: read_yaml(&p.join("toa.yaml")),
                type_file: tf.exists().then(|| read_yaml(&tf)),
                name: n,
                prefix,
                dir: p,
            });
        } else {
            scan_dir(&p, root, out);
        }
    }
}

/// Every draft and object of a library, at any depth (6.2), in the order of their paths.
pub fn scan(root: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    scan_dir(root, root, &mut out);
    out
}

/// Make a new library: a git repository in the SHA-1 object format (6.1), `.gitattributes` with
/// `* -text`, and `library.yaml`.
pub fn init(dir: &Path, title: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !dir.join(".git").exists() {
        let out = std::process::Command::new("git")
            .args(["init", "-q", "-b", "main", "--object-format=sha1"])
            .current_dir(dir)
            .output()
            .map_err(|e| format!("cannot run git: {e}"))?;
        if !out.status.success() {
            return Err(format!("git init failed: {}", String::from_utf8_lossy(&out.stderr)));
        }
    }
    let ga = dir.join(".gitattributes");
    if !ga.exists() {
        std::fs::write(&ga, "* -text\n").map_err(|e| format!("{}: {e}", ga.display()))?;
    }
    let ly = dir.join("library.yaml");
    if !ly.exists() {
        let text = yaml::write_checked(&[("toa".into(), Y::s("library/1")), ("title".into(), Y::s(title))])?;
        std::fs::write(&ly, text).map_err(|e| format!("{}: {e}", ly.display()))?;
    }
    Ok(())
}

/// Check that a directory is a library this tool may write into.
pub fn check_writable(dir: &Path) -> Result<(), String> {
    if !dir.join(".git").exists() {
        return Err(format!("{} is not a git repository; give --init to make a new library there", dir.display()));
    }
    let ga = std::fs::read_to_string(dir.join(".gitattributes")).unwrap_or_default();
    if !ga.lines().any(|l| l.trim() == "* -text") {
        return Err(format!("{}: .gitattributes must have the line '* -text' (6.1)", dir.display()));
    }
    Ok(())
}

/// The labels and groups kept in the library's own file.
pub fn labels(dir: &Path) -> Result<BTreeMap<String, (String, String)>, String> {
    let p = dir.join(LABELS);
    let mut out = BTreeMap::new();
    if !p.exists() {
        return Ok(out);
    }
    let top = read_yaml(&p)?;
    for (k, v) in top.get("labels").and_then(Node::as_map).unwrap_or(&[]) {
        let get = |f: &str| v.get(f).and_then(Node::as_str).unwrap_or_default().to_string();
        out.insert(k.text.clone(), (get("label"), get("group")));
    }
    Ok(out)
}

/// Write the tool's own file of labels.
pub fn write_labels(dir: &Path, labels: &BTreeMap<String, (String, String)>) -> Result<(), String> {
    let m: Vec<(String, Y)> = labels
        .iter()
        .map(|(k, (l, g))| {
            let mut f = vec![("label".to_string(), Y::s(l))];
            if !g.is_empty() {
                f.push(("group".into(), Y::s(g)));
            }
            (k.clone(), Y::Flow(f))
        })
        .collect();
    let text = yaml::write_checked(&[("labels".into(), Y::Map(m))])?;
    std::fs::write(dir.join(LABELS), text).map_err(|e| format!("{LABELS}: {e}"))
}

/// Finds the manifests and type files of the drafts about to be written and of the drafts and
/// objects of the library, for the readable names (6.2).
struct Find<'a> {
    drafts: &'a [Draft],
    entries: Vec<Entry>,
}

impl Find<'_> {
    fn file(&self, name: &str, file: &str) -> Option<Node> {
        if let Some(d) = self.drafts.iter().find(|d| d.name == name) {
            return d.files.iter().find(|(p, _)| p == file).and_then(|(_, b)| manifest::parse_as(b, file).ok());
        }
        let e = self.entries.iter().find(|e| e.name == name)?;
        if file == "toa.yaml" {
            e.manifest.as_ref().ok().cloned()
        } else {
            e.type_file.as_ref().and_then(|t| t.as_ref().ok()).cloned()
        }
    }
}

impl toa_types::Lookup for Find<'_> {
    fn manifest(&self, name: &str) -> Option<Node> {
        self.file(name, "toa.yaml")
    }
    fn type_file(&self, name: &str) -> Option<Node> {
        self.file(name, &format!("{}.yaml", names::prefix_of(name)))
    }
}

/// The generation at the end of a readable name, `.g<N>`; 1 without one.
fn generation_of(label: &str) -> u64 {
    label.rsplit_once(".g").and_then(|(_, g)| g.parse().ok()).unwrap_or(1)
}

/// The readable name `toa seal` gives a draft (6.2): using `toa_types::readable::label`, the
/// short name the draft's tag, the generation the one the tool proposed. None when it cannot be
/// made (a module definition not found, an evidence record, which takes the time it is sealed).
pub fn toa_label(d: &Draft, drafts: &[Draft], dir: &Path) -> Option<String> {
    label_with(d, &Find { drafts, entries: scan(dir) })
}

fn label_with(d: &Draft, find: &Find) -> Option<String> {
    let m = d.files.iter().find(|(p, _)| p == "toa.yaml").and_then(|(_, b)| manifest::parse(b).ok())?;
    let tf = format!("{}.yaml", d.prefix);
    let t = d.files.iter().find(|(p, _)| *p == tf).and_then(|(_, b)| manifest::parse_as(b, &tf).ok());
    let short = d.name.split_once("_draft-").map(|(_, t)| t);
    toa_types::readable::label(d.prefix, &m, t.as_ref(), short, generation_of(&d.label), None, find)
}

/// Write drafts at the root of a library, and their labels: the readable names `toa seal` will
/// give them ([`toa_label`]), else the ones the tool proposed. Nothing is written when a draft's
/// directory exists already.
pub fn write(dir: &Path, drafts: &[Draft]) -> Result<(), String> {
    check_writable(dir)?;
    for d in drafts {
        let p = dir.join(&d.name);
        if p.exists() {
            return Err(format!("{} exists already; nothing was written", p.display()));
        }
    }
    for d in drafts {
        let p = dir.join(&d.name);
        for (f, b) in &d.files {
            let fp = p.join(f);
            if let Some(parent) = fp.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            std::fs::write(&fp, b).map_err(|e| format!("{}: {e}", fp.display()))?;
        }
    }
    let mut l = labels(dir)?;
    let find = Find { drafts, entries: scan(dir) };
    for d in drafts {
        let label = label_with(d, &find).unwrap_or_else(|| d.label.clone());
        l.insert(d.name.clone(), (label, d.group.clone()));
    }
    write_labels(dir, &l)
}

/// The readable names and groups of the objects of a library, from its list
/// (`library.source.jsonl`) and, for an object it does not list, the list beside the object.
pub fn object_labels(dir: &Path, entries: &[Entry]) -> BTreeMap<String, (String, String)> {
    let mut out = BTreeMap::new();
    let mut read = |text: &str, only: Option<&str>| {
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
            let Some(o) = v.get("object").and_then(|o| o.as_str()) else { continue };
            if only.is_some_and(|n| n != o) || out.contains_key(o) {
                continue;
            }
            let get = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
            if !get("label").is_empty() {
                out.insert(o.to_string(), (get("label"), get("group")));
            }
        }
    };
    if let Ok(t) = std::fs::read_to_string(dir.join("library.source.jsonl")) {
        read(&t, None);
    }
    for e in entries.iter().filter(|e| !e.is_draft()) {
        if let Some(parent) = e.dir.parent() {
            if let Ok(t) = std::fs::read_to_string(parent.join(format!("{}.source.jsonl", e.name))) {
                read(&t, Some(&e.name));
            }
        }
    }
    out
}

/// The frozen library (19) of a library: its drafts, and its objects other than those a draft or
/// another object names as `base` (an older generation is left out once the next one is there),
/// frozen libraries left out. `dependencies.toa` lists them, `lib.yaml` their labels and groups
/// (of drafts from the tool's own file, of objects from the library's lists). When the library
/// has a sealed frozen library of the same title, the new one is its next generation (`base`).
pub fn frozen(
    dir: &Path,
    short: &str,
    title: &str,
    license: &str,
    author: Option<&str>,
    about: &str,
) -> Result<Draft, String> {
    if !names::is_module(short) {
        return Err(format!("'{short}' is not of the form [a-z][a-z0-9]*(-[a-z0-9]+)*"));
    }
    toa_core::spdx::parse(license).map_err(|e| format!("--license: {e}"))?;
    let mut labels = labels(dir)?;
    let all = scan(dir);
    for (o, l) in object_labels(dir, &all) {
        labels.entry(o).or_insert(l);
    }
    let superseded: std::collections::BTreeSet<String> = all
        .iter()
        .filter_map(|e| e.manifest.as_ref().ok().and_then(|m| m.get("base")).and_then(Node::as_str).map(String::from))
        .collect();
    let previous = match crate::next::newest(&all).get(&("lib".to_string(), title.to_string())) {
        Some(Ok(p)) => {
            let e = all.iter().find(|e| &e.name == p).map(|e| e.dir.clone()).unwrap_or_default();
            Some((p.clone(), crate::next::generation(&e) + 1))
        }
        Some(Err(several)) => {
            return Err(format!("more than one frozen library titled '{title}' is the newest: {}", several.join(", ")))
        }
        None => None,
    };
    let mut members: Vec<Entry> =
        all.into_iter().filter(|e| e.prefix != "lib" && !superseded.contains(&e.name)).collect();
    members.sort_by(|a, b| a.name.cmp(&b.name));
    if members.is_empty() {
        return Err(format!("{}: no drafts or objects to freeze", dir.display()));
    }
    let mut top = vec![("toa".to_string(), Y::Num("1".into()))];
    if let Some((p, _)) = &previous {
        top.push(("base".into(), Y::s(p)));
    }
    top.extend([("type".to_string(), Y::s("lib")), ("title".into(), Y::s(title))]);
    top.push(("license".into(), Y::s(license)));
    if let Some(a) = author {
        top.push(("author".into(), Y::s(a)));
    }
    top.push((
        "dependencies".into(),
        Y::Map(vec![("toa".into(), Y::Seq(members.iter().map(|e| Y::s(&e.name)).collect()))]),
    ));
    let mut m = Vec::new();
    for e in &members {
        if let Some((l, g)) = labels.get(&e.name) {
            let mut f = vec![("label".to_string(), Y::s(l))];
            if !g.is_empty() {
                f.push(("group".into(), Y::s(g)));
            }
            m.push((e.name.clone(), Y::Flow(f)));
        }
    }
    let mut files = vec![("toa.yaml".to_string(), yaml::write_checked(&top)?.into_bytes())];
    if !m.is_empty() {
        files.push(("lib.yaml".into(), yaml::write_checked(&[("members".into(), Y::Map(m))])?.into_bytes()));
    }
    // the objects by their readable names: the names of drafts would stay in the text when they
    // are sealed (sealing changes the names in the manifests); `toa.yaml` and `lib.yaml` have them
    let mut readme = format!(
        "# {title}\n\n{about}\n\nThe objects are the dependencies in `toa.yaml`; `lib.yaml` gives each its readable name.\n\n| Readable name | Title |\n|---|---|\n"
    );
    for e in &members {
        let t = e.manifest.as_ref().ok().and_then(|m| m.get("title")).and_then(Node::as_str).unwrap_or_default();
        let l = labels.get(&e.name).map(|(l, _)| l.as_str()).unwrap_or_default();
        readme.push_str(&format!("| `{l}` | {} |\n", t.replace('|', "\\|")));
    }
    files.push(("README.md".into(), readme.into_bytes()));
    let tag = names::tags(&[short.to_string()]).remove(0);
    Ok(Draft {
        prefix: "lib",
        name: format!("lib_draft-{tag}"),
        label: format!("{short}.g{}", previous.as_ref().map_or(1, |(_, g)| *g)),
        group: String::new(),
        files,
    })
}
