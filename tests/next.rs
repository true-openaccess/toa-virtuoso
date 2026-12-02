//! Exporting again into a library of sealed objects: `next` makes the drafts next generations of
//! the objects (base), removes those that did not change, and `lib` freezes the newest only.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use toa_virtuoso::config::Device;
use toa_virtuoso::next::{self, Decision};
use toa_virtuoso::{convert, export, library};

mod common;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/small")
}

fn scratch(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

fn options() -> convert::Options {
    let dev = |model: &str, kind: &str| Device {
        model: model.into(),
        terminals: vec!["d".into(), "g".into(), "s".into(), "b".into()],
        kind: Some(kind.into()),
    };
    convert::Options {
        license: "MIT".into(),
        process: Some("demo28".into()),
        devices: vec![dev("nmos*", "nmos"), dev("pmos*", "pmos")],
        ..Default::default()
    }
}

/// The drafts of an export into the library (the device definition file beside it).
fn export_into(export_dir: &Path, lib: &Path) {
    let mut o = options();
    o.device_file = Some(convert::DeviceFile {
        path: lib.parent().unwrap().join("demo-devices.scs"),
        write: true,
        ..Default::default()
    });
    let plan = convert::plan(&export::read(export_dir).unwrap(), &o).unwrap();
    if !lib.exists() {
        library::init(lib, &plan.title).unwrap();
    }
    let (p, b) = plan.device_file.clone().unwrap();
    std::fs::write(p, b).unwrap();
    library::write(lib, &plan.drafts).unwrap();
}

fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            if e.path().is_dir() {
                stack.push(e.path());
            } else {
                out.push((
                    e.path().strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/"),
                    std::fs::read(e.path()).unwrap(),
                ));
            }
        }
    }
    out
}

/// A small stand-in for `toa seal` (7.1), enough for this test: from the bottom up, the names of
/// sealed drafts written as their objects, history.json from base, the directory renamed to the
/// object name, the readable name into the library's list. Returns draft name -> object name.
fn seal(lib: &Path) -> BTreeMap<String, String> {
    let labels = library::labels(lib).unwrap();
    let mut sealed: BTreeMap<String, String> = BTreeMap::new();
    let mut list = std::fs::read_to_string(lib.join("library.source.jsonl"))
        .unwrap_or_else(|_| "{\"toa\": \"source/2\"}\n".into());
    loop {
        let drafts: Vec<String> = library::scan(lib).into_iter().filter(|e| e.is_draft()).map(|e| e.name).collect();
        if drafts.is_empty() {
            break;
        }
        let mut progress = false;
        for d in drafts {
            let dir = lib.join(&d);
            let fs = files(&dir);
            let pending = fs.iter().any(|(_, b)| {
                std::str::from_utf8(b)
                    .map(|t| next::draft_names(t).iter().any(|n| n != &d && !sealed.contains_key(n)))
                    .unwrap_or(false)
            });
            if pending {
                continue;
            }
            let mut fs: Vec<(String, Vec<u8>)> = fs
                .into_iter()
                .map(|(p, b)| {
                    let b = match String::from_utf8(b.clone()) {
                        Ok(t) => next::replace_names(&t, &sealed).into_bytes(),
                        Err(_) => b,
                    };
                    (p, b)
                })
                .collect();
            let manifest = toa_core::manifest::parse(&fs.iter().find(|(p, _)| p == "toa.yaml").unwrap().1).unwrap();
            if let Some(base) = manifest.get("base").and_then(toa_core::manifest::Node::as_str) {
                let parent = std::fs::read(lib.join(base).join("history.json"))
                    .ok()
                    .map(|b| toa_core::history::read(&b).unwrap());
                fs.push((
                    "history.json".into(),
                    toa_core::history::write(&toa_core::history::of(base, parent.as_ref())),
                ));
            }
            let refs: Vec<(&str, &[u8])> = fs.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
            let h = toa_core::hash::hash_files(toa_core::hash::Algorithm::Sha1, &refs).unwrap();
            let obj = format!("{}_{h}", d.split('_').next().unwrap());
            std::fs::remove_dir_all(&dir).unwrap();
            if !lib.join(&obj).exists() {
                for (p, b) in &fs {
                    let fp = lib.join(&obj).join(p);
                    std::fs::create_dir_all(fp.parent().unwrap()).unwrap();
                    std::fs::write(fp, b).unwrap();
                }
                let label = labels.get(&d).map(|(l, _)| l.clone()).unwrap_or_default();
                list.push_str(&format!("{{\"object\": \"{obj}\", \"label\": \"{label}\"}}\n"));
            }
            sealed.insert(d, obj);
            progress = true;
        }
        assert!(progress, "drafts naming each other in a ring");
    }
    std::fs::write(lib.join("library.source.jsonl"), list).unwrap();
    sealed
}

fn manifest(lib: &Path, name: &str) -> String {
    std::fs::read_to_string(lib.join(name).join("toa.yaml")).unwrap()
}

#[test]
fn exported_again_the_changed_cells_are_next_generations() {
    let dir = scratch("next-cycle");
    let lib = dir.join("library");
    export_into(&fixture(), &lib);
    let first = seal(&lib);
    let amp1 = first["ckt_draft-amp"].clone();
    let top1 = first["ckt_draft-top"].clone();

    // exported again, nothing changed: every draft is its object, and next removes them all
    export_into(&fixture(), &lib);
    let plan = next::plan(&lib).unwrap();
    assert!(plan.values().all(|x| matches!(x, Decision::Unchanged(_))), "{plan:?}");
    assert_eq!(plan["ckt_draft-amp"], Decision::Unchanged(amp1.clone()));
    next::apply(&lib, &plan).unwrap();
    assert!(library::scan(&lib).iter().all(|e| !e.is_draft()));

    // AMP changed: AMP and TOP above it are the next generation, the rest stays as it was
    let changed = dir.join("export2");
    copy_dir(&fixture(), &changed);
    let p = changed.join("AMP.scs");
    let t = std::fs::read_to_string(&p).unwrap().replace("parameters gain=2", "parameters gain=3");
    std::fs::write(&p, t).unwrap();
    export_into(&changed, &lib);
    let plan = next::plan(&lib).unwrap();
    assert_eq!(plan["ckt_draft-amp"], Decision::Next(amp1.clone(), 2));
    assert_eq!(plan["ckt_draft-top"], Decision::Next(top1.clone(), 2));
    for (d, x) in &plan {
        if d != "ckt_draft-amp" && d != "ckt_draft-top" {
            assert!(matches!(x, Decision::Unchanged(_)), "{d}: {x:?}");
        }
    }
    next::apply(&lib, &plan).unwrap();
    // the drafts left: base after the toa: line, the unchanged written as their objects
    let top = manifest(&lib, "ckt_draft-top");
    assert!(top.starts_with(&format!("toa: 1\nbase: {top1}\n")), "{top}");
    assert!(!next::draft_names(&top).iter().any(|n| n != "ckt_draft-amp"), "{top}");
    assert!(top.contains("ckt_draft-amp") && top.contains(&first["ckt_draft-buf"]), "{top}");
    assert!(!lib.join("ifc_draft-amp").exists());
    let labels = library::labels(&lib).unwrap();
    assert!(labels["ckt_draft-amp"].0.ends_with(".g2"), "{:?}", labels["ckt_draft-amp"]);
    assert!(!labels.contains_key("ifc_draft-amp"));
    // next again: they have base already, nothing changes
    let again = next::plan(&lib).unwrap();
    assert!(again.values().all(|x| *x == Decision::HasBase), "{again:?}");

    // sealed, then frozen: the newest only, and the next frozen library follows the first
    let second = seal(&lib);
    let lib1 = library::frozen(&lib, "small", "Small", "MIT", None, "about").unwrap();
    let members = String::from_utf8(lib1.files[0].1.clone()).unwrap();
    assert!(members.contains(&second["ckt_draft-amp"]) && !members.contains(&amp1), "{members}");
    assert!(!members.contains("base:") && lib1.label == "small.g1");
    library::write(&lib, std::slice::from_ref(&lib1)).unwrap();
    let lib1 = seal(&lib)["lib_draft-small"].clone();
    let lib2 = library::frozen(&lib, "small", "Small", "MIT", None, "about").unwrap();
    let text = String::from_utf8(lib2.files[0].1.clone()).unwrap();
    assert!(text.starts_with(&format!("toa: 1\nbase: {lib1}\n")), "{text}");
    assert_eq!(lib2.label, "small.g2");
    let names = String::from_utf8(lib2.files.iter().find(|(p, _)| p == "lib.yaml").unwrap().1.clone()).unwrap();
    assert!(names.contains(&format!("{}: {{label: ", second["ckt_draft-amp"])), "{names}");
}

#[test]
fn readable_names_base_lines_and_draft_names() {
    assert_eq!(next::next_label("amp/small.g1", 2), "amp/small.g2");
    assert_eq!(next::next_label("amp", 2), "amp");
    assert_eq!(next::with_base("toa: 1\ntype: ckt\n", "ckt_x"), "toa: 1\nbase: ckt_x\ntype: ckt\n");
    assert_eq!(
        next::draft_names("a ckt_draft-x-va and ckt_draft-x, not x_ckt_draft-y"),
        vec!["ckt_draft-x-va".to_string(), "ckt_draft-x".to_string()]
    );
    let m: BTreeMap<String, String> = [("ckt_draft-x".to_string(), "ckt_1".to_string())].into();
    assert_eq!(next::replace_names("ckt_draft-x-va ckt_draft-x.", &m), "ckt_draft-x-va ckt_1.");
}

#[test]
fn the_readable_names_are_those_toa_seal_writes() {
    let Some(toa) = common::toa_bin() else {
        eprintln!("no toa (set TOA or put toa on PATH): the readable names were not compared with toa seal's");
        return;
    };
    let dir = scratch("labels-as-toa");
    let lib = dir.join("library");
    export_into(&fixture(), &lib);
    let f = library::frozen(&lib, "small", "Small", "MIT", None, "about").unwrap();
    library::write(&lib, std::slice::from_ref(&f)).unwrap();
    let n = common::sealed_labels_agree(&toa, &lib, false);
    // the interfaces and circuits of the three cells, and the frozen library
    assert!(n >= 7, "{n} compared");
}
