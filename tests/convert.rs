//! Converting the made-up export `fixtures/small` into TOA 0.2 drafts and checking what is
//! written.

use std::path::{Path, PathBuf};

use toa_virtuoso::config::Device;
use toa_virtuoso::{check, convert, export, library, spectre};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/small")
}

/// A fresh directory for one test.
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
    convert::Options {
        license: "MIT".into(),
        process: Some("demo28".into()),
        devices: vec![
            Device {
                model: "nmos*".into(),
                terminals: vec!["d".into(), "g".into(), "s".into(), "b".into()],
                kind: Some("nmos".into()),
            },
            Device {
                model: "pmos*".into(),
                terminals: vec!["d".into(), "g".into(), "s".into(), "b".into()],
                kind: Some("pmos".into()),
            },
            Device { model: "mom*".into(), terminals: vec!["p".into(), "n".into()], kind: Some("c".into()) },
        ],
        skip_libs: ["stdlib".to_string()].into(),
        ..Default::default()
    }
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Convert the fixture into a new library, with a device definition file written beside it.
fn converted(name: &str) -> (PathBuf, convert::Plan) {
    let dir = scratch(name);
    let mut o = options();
    o.device_file = Some(convert::DeviceFile { path: dir.join("demo-devices.scs"), write: true, ..Default::default() });
    let plan = convert::plan(&export::read(&fixture()).unwrap(), &o).unwrap();
    let lib = dir.join("library");
    library::init(&lib, &plan.title).unwrap();
    let (p, b) = plan.device_file.clone().unwrap();
    std::fs::write(p, b).unwrap();
    library::write(&lib, &plan.drafts).unwrap();
    (lib, plan)
}

#[test]
fn converts_the_small_export() {
    let (lib, plan) = converted("small-library");
    assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
    let names: Vec<&str> = plan.drafts.iter().map(|d| d.name.as_str()).collect();
    // By LIBRARY/CELL: DEMO/AMP, DEMO/TOP, SHARED/BUF.
    assert_eq!(
        names,
        ["ifc_draft-amp", "ckt_draft-amp", "ifc_draft-top", "ckt_draft-top", "ifc_draft-buf", "ckt_draft-buf"]
    );
    assert!(plan.messages.iter().all(|m| !m.contains("no @DEVICE")), "{:?}", plan.messages);
    assert_eq!(read(&lib.join(".gitattributes")), "* -text\n");
    assert_eq!(read(&lib.join("library.yaml")), "toa: library/1\ntitle: Virtuoso export of DEMO/TOP\n");

    // The interface: ten fields at most in the manifest, the pins in ifc.yaml.
    assert_eq!(
        read(&lib.join("ifc_draft-top/toa.yaml")),
        "toa: 1\ntype: ifc\ntitle: TOP\ndescription: Interface of the Virtuoso cell DEMO/TOP.\nlicense: MIT\n"
    );
    assert_eq!(
        read(&lib.join("ifc_draft-top/ifc.yaml")),
        "module: top\npins:\n- {name: IN}\n- {name: OUT}\n- {name: VDD}\n- {name: VSS}\n- {name: D, width: 2}\n"
    );
    let sym = read(&lib.join("ifc_draft-top/symbol.rnl"));
    assert!(sym.contains("@PACKAGE(name=\"top-sym\", version=\"0.1\")"), "{sym}");
    assert!(sym.contains("# @SELECT-INSTANCE(model=\"TOP\", recursive=true) => @SET-SYMBOL(terminals=[\"IN\", \"OUT\", \"VDD\", \"VSS\", \"D_1\", \"D_0\"]) $TOP_BLOCK\n}\n"), "{sym}");

    // The circuit of the top: its interface and subcircuits in dependencies.toa, the device
    // definition file in dependencies.file, what it is in ckt.yaml.
    let ckt = lib.join("ckt_draft-top");
    let y = read(&ckt.join("toa.yaml"));
    assert!(y.starts_with("toa: 1\ntype: ckt\ntitle: TOP from DEMO\n"), "{y}");
    assert!(y.contains("license: MIT AND CC0-1.0\n"), "{y}");
    assert!(y.contains("dependencies:\n  toa:\n  - ifc_draft-top\n  - ckt_draft-amp\n  - ckt_draft-buf\n  file:\n  - {file: demo-devices.scs, sha256: \""), "{y}");
    assert_eq!(
        read(&ckt.join("ckt.yaml")),
        "ifc: ifc_draft-top\nsubckt: TOP\nform: gates\nprocess: demo28\nfiles:\n  netlist: [TOP.scs]\n\
         uses:\n  AMP: ckt_draft-amp\n  BUF: ckt_draft-buf\n"
    );
    let net = read(&ckt.join("TOP.scs"));
    assert_eq!(spectre::electrical(&net), spectre::electrical(&read(&fixture().join("TOP.scs"))));
    assert!(!net.contains("block_symbol"), "{net}");
    assert!(net.contains("//   @USE-PACKAGE(name=\"amp-sym\", version=\"0.1\");\n//   @USE-PACKAGE(name=\"buf-sym\", version=\"0.1\")\n// }\n"), "{net}");
    assert_eq!(read(&ckt.join("eda-symbol.rnl")), read(&fixture().join("eda-symbol.rnl")));

    // A circuit of devices: @DEVICE lines; its parameters stay in the netlist.
    let amp = lib.join("ckt_draft-amp");
    let c = read(&amp.join("ckt.yaml"));
    assert!(c.contains("form: transistor\n") && !c.contains("uses:") && !c.contains("parameters"), "{c}");
    assert!(read(&amp.join("AMP.scs"))
        .contains("//   @DEVICE(model=\"nmos*\", terminals=[\"d\", \"g\", \"s\", \"b\"], type=\"nmos\");"));
    // A cell of another library: package paths into the object.
    let buf = lib.join("ckt_draft-buf");
    let net = read(&buf.join("BUF.scs"));
    assert!(net.contains("path=\"eda-symbol.rnl\"") && !net.contains("../"), "{net}");
    assert!(read(&buf.join("ckt.yaml")).contains("form: mixed\n"));

    // The device definition file: an empty subcircuit of each device, terminals from the table.
    let dev = read(&lib.parent().unwrap().join("demo-devices.scs"));
    assert!(dev.contains("subckt nmos_demo (d g s b)\nends nmos_demo\n"), "{dev}");
    assert!(dev.contains("subckt INVX1 (t1 t2 t3 t4)\nends INVX1\n"), "{dev}");

    // Readable names and groups, kept for the frozen library: the readable names toa seal gives
    // (<module>/<tag>.g1), the groups the tool's
    let labels = read(&lib.join(library::LABELS));
    assert!(labels.contains("  ckt_draft-buf: {label: buf/buf.g1, group: shared}\n"), "{labels}");

    // The self-check finds nothing wrong.
    let found = check::library(&lib).unwrap();
    assert!(found.is_empty(), "{found:#?}");

    // The frozen library lists every draft, with the labels.
    let d = library::frozen(&lib, "demo", "Demo", "MIT", None, "About.").unwrap();
    library::write(&lib, std::slice::from_ref(&d)).unwrap();
    let l = read(&lib.join("lib_draft-demo/toa.yaml"));
    assert!(l.contains("dependencies:\n  toa:\n  - ckt_draft-amp\n  - ckt_draft-buf\n"), "{l}");
    assert!(read(&lib.join("lib_draft-demo/lib.yaml")).contains("  ifc_draft-top: {label: top, group: demo}\n"));
    // its README by readable names: the names of drafts would stay in it when they are sealed
    let r = read(&lib.join("lib_draft-demo/README.md"));
    assert!(r.contains("| `top` |") && !r.contains("_draft-"), "{r}");
    assert!(check::library(&lib).unwrap().is_empty());

    // Writing again changes nothing and says why.
    let err = library::write(&lib, &plan.drafts).unwrap_err();
    assert!(err.contains("exists already"), "{err}");
}

#[test]
fn a_cell_that_fails_takes_its_parents_along() {
    let dir = scratch("small-bad-port");
    copy_dir(&fixture(), &dir);
    let f = dir.join("SHARED/BUF.scs");
    let text = read(&f).replace("subckt BUF A Y VDD VSS", r"subckt BUF A\<0\> Y VDD VSS");
    std::fs::write(&f, text.replace(r#"@PIN(terminal="A")"#, r#"@PIN(terminal="A\<0\>")"#)).unwrap();
    let plan = convert::plan(&export::read(&dir).unwrap(), &options()).unwrap();
    let skipped: Vec<(&str, &str)> = plan.skipped.iter().map(|s| (s.cell.as_str(), s.reason.as_str())).collect();
    assert_eq!(skipped.len(), 2, "{skipped:?}");
    assert_eq!(skipped[0].0, "SHARED/BUF");
    assert!(skipped[0].1.contains("is not of the form"), "{skipped:?}");
    assert_eq!(skipped[1], ("DEMO/TOP", "uses SHARED/BUF, which is not exported"));
    let names: Vec<&str> = plan.drafts.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["ifc_draft-amp", "ckt_draft-amp"]);
}

#[test]
fn local_paths_includes_and_outer_statements_are_refused() {
    let edit = |name: &str, from: &str, to: &str| {
        let dir = scratch(name);
        copy_dir(&fixture(), &dir);
        let f = dir.join("AMP.scs");
        std::fs::write(&f, read(&f).replace(from, to)).unwrap();
        convert::plan(&export::read(&dir).unwrap(), &options()).unwrap()
    };
    let amp = "subckt AMP IN OUT VDD VSS\n";
    let plan = edit("small-local", amp, &format!("{amp}// from /home/someone/work/amp\n"));
    assert!(plan.skipped.iter().any(|s| s.cell == "DEMO/AMP" && s.reason.contains("local path")), "{:?}", plan.skipped);
    let plan = edit("small-include", amp, &format!("include \"models.scs\"\n{amp}"));
    assert!(
        plan.skipped.iter().any(|s| s.cell == "DEMO/AMP" && s.reason.contains("'include' is not allowed")),
        "{:?}",
        plan.skipped
    );
    let plan = edit("small-global", amp, &format!("parameters x=1\n{amp}"));
    assert!(
        plan.skipped.iter().any(|s| s.cell == "DEMO/AMP" && s.reason.contains("definitions only")),
        "{:?}",
        plan.skipped
    );
}

#[test]
fn what_is_not_guessed() {
    let ex = export::read(&fixture()).unwrap();
    // A LicenseRef- needs its text.
    let mut o = options();
    o.license = "LicenseRef-Demo".into();
    assert!(convert::plan(&ex, &o).unwrap_err().contains("--license-file"));
    // Two cells with one module name.
    let mut o = options();
    o.names
        .insert("DEMO/AMP".into(), toa_virtuoso::config::CellNames { name: Some("buf".into()), ..Default::default() });
    assert!(convert::plan(&ex, &o).unwrap_err().contains("the same module name"));
    // A device file of the user's must exist, and hold its match strings.
    let mut o = options();
    o.device_file = Some(convert::DeviceFile { path: scratch("no-devices").join("x.scs"), ..Default::default() });
    assert!(convert::plan(&ex, &o).unwrap_err().contains("no such device definition file"));
    // Without one, circuits with devices list no file, and the user is told.
    let plan = convert::plan(&ex, &options()).unwrap();
    assert!(plan.messages.iter().any(|m| m.contains("no device definition file")), "{:?}", plan.messages);
}

#[test]
fn a_device_file_of_the_users_is_named_by_its_hash_and_match() {
    let dir = scratch("small-users-devices");
    let f = dir.join("devices.cdl");
    std::fs::write(&f, "* Demo devices 1.2\n.subckt nmos_demo d g s b\n.ends\n").unwrap();
    let mut o = options();
    o.device_file =
        Some(convert::DeviceFile { path: f, matches: vec!["Demo devices 1.2".into()], ..Default::default() });
    let plan = convert::plan(&export::read(&fixture()).unwrap(), &o).unwrap();
    let amp = plan.drafts.iter().find(|d| d.name == "ckt_draft-amp").unwrap();
    let y = String::from_utf8(amp.files[0].1.clone()).unwrap();
    // (the hash is quoted when YAML would read it as a number)
    assert!(y.contains("- {file: devices.cdl, match: [Demo devices 1.2], sha256: "), "{y}");
    o.device_file.as_mut().unwrap().matches = vec!["Demo devices 2".into()];
    assert!(convert::plan(&export::read(&fixture()).unwrap(), &o).unwrap_err().contains("match string"));
}

#[test]
fn a_licence_of_its_own_goes_into_every_object() {
    let dir = scratch("small-licence");
    let text = dir.join("LICENSE-demo.txt");
    std::fs::write(&text, "Demo licence.\n").unwrap();
    let mut o = options();
    o.license = "LicenseRef-Demo".into();
    o.license_file = Some(text);
    let plan = convert::plan(&export::read(&fixture()).unwrap(), &o).unwrap();
    for d in &plan.drafts {
        assert!(d.files.iter().any(|(n, b)| n == "LICENSE-demo.txt" && b == b"Demo licence.\n"), "{}", d.name);
    }
    let lib = dir.join("library");
    library::init(&lib, "x").unwrap();
    library::write(&lib, &plan.drafts).unwrap();
    assert!(read(&lib.join("ckt_draft-top/toa.yaml")).contains("license: LicenseRef-Demo AND CC0-1.0\n"));
    let found = check::library(&lib).unwrap();
    assert!(found.iter().all(|f| !f.error), "{found:#?}");
}

#[test]
fn old_exports_are_refused() {
    let dir = scratch("small-old");
    copy_dir(&fixture(), &dir);
    let f = dir.join("export-report.json");
    std::fs::write(&f, read(&f).replace("\"version\": \"0.10.0\"", "\"version\": \"0.9.6\"")).unwrap();
    let err = export::read(&dir).unwrap_err();
    assert!(err.contains("RNL 0.3"), "{err}");
}

#[test]
fn the_check_finds_broken_drafts() {
    let (lib, _) = converted("small-broken");
    let edit = |f: &str, from: &str, to: &str| {
        let p = lib.join(f);
        let t = read(&p);
        assert!(t.contains(from), "{f}: {t}");
        std::fs::write(&p, t.replace(from, to)).unwrap();
    };
    // a field none of the ten; a draft name where no object is named; a used circuit not in
    // the dependencies; an image (not a file of an interface in 0.2); no symbol
    edit("ifc_draft-amp/toa.yaml", "license: MIT\n", "license: MIT\nname: amp\n");
    edit("ckt_draft-top/ckt.yaml", "process: demo28\n", "process: ifc_draft-top\n");
    edit("ckt_draft-top/toa.yaml", "  - ckt_draft-buf\n", "");
    std::fs::write(lib.join("ifc_draft-top/block.png"), b"png").unwrap();
    std::fs::remove_file(lib.join("ifc_draft-buf/symbol.rnl")).unwrap();
    edit("ifc_draft-buf/toa.yaml", "type: ifc\n", "type: ifc\nbase: ifc_draft-gone\n");
    let msgs: Vec<String> = check::library(&lib).unwrap().iter().map(|f| f.to_string()).collect();
    let has = |s: &str| msgs.iter().any(|m| m.contains(s));
    assert!(has("error: ifc_draft-amp: toa.yaml: the field name is none of the ten"), "{msgs:#?}");
    assert!(has("error: ckt_draft-top: ckt.yaml.process: a draft name where no object is named"), "{msgs:#?}");
    assert!(has("error: ckt_draft-top: ckt.yaml.uses.BUF: ckt_draft-buf is not in dependencies.toa"), "{msgs:#?}");
    assert!(has("error: ifc_draft-top: block.png: not a file a ifc holds"), "{msgs:#?}");
    assert!(has("warning: ifc_draft-buf: no symbol.rnl"), "{msgs:#?}");
    assert!(has("error: ifc_draft-buf: toa.yaml: base ifc_draft-gone is not in this directory"), "{msgs:#?}");
}

#[test]
fn converts_netlists_without_a_report() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/netlists");
    let ex = export::read_netlists(&dir, "demo").unwrap();
    assert!(ex.notes.iter().any(|n| n.contains("top.scs defines no subcircuit")), "{:?}", ex.notes);
    let mut o = convert::Options { license: "CC0-1.0".into(), process: Some("demo180".into()), ..Default::default() };
    // A package other than eda-symbol and eda-style needs its licence.
    assert_eq!(convert::plan(&ex, &o).unwrap_err(), "no cell could be converted");
    o.package_licenses.insert("pkg.rnl".into(), "CC0-1.0".into());
    let plan = convert::plan(&ex, &o).unwrap();
    assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
    let lib = scratch("netlists-library");
    library::init(&lib, &plan.title).unwrap();
    library::write(&lib, &plan.drafts).unwrap();
    // A symbol of a package of the netlists: copied into the interface's package.
    let blk = read(&lib.join("ifc_draft-blk/symbol.rnl"));
    assert!(blk.starts_with("/* Symbol of the subcircuit blk of demo. */"), "{blk}");
    assert!(blk.contains("# @SELECT-INSTANCE(model=\"blk\", recursive=true) => @SET-SYMBOL $BLK_BLOCK\n}"), "{blk}");
    // A symbol of the standard series: referred to, with the subcircuit's arguments.
    let inv = read(&lib.join("ifc_draft-inv/symbol.rnl"));
    assert!(inv.contains("=> @SET-SYMBOL(terminals=[[1, \"a\"], [2, \"y\"]]) $INVERTER\n}"), "{inv}");
    // The circuits carry the package, which their header names, under the design's licence.
    let ckt = lib.join("ckt_draft-blk");
    let y = read(&ckt.join("toa.yaml"));
    assert!(
        y.contains("license: CC0-1.0\n") && y.contains("description: Netlist of the subcircuit blk of demo.\n"),
        "{y}"
    );
    assert!(read(&ckt.join("ckt.yaml")).contains("form: composition\n"));
    let net = read(&ckt.join("blk.scs"));
    assert!(!net.contains("SET-SYMBOL") && net.contains("@USE-PACKAGE(name=\"inv-sym\", version=\"0.1\")"), "{net}");
    assert_eq!(read(&ckt.join("pkg.rnl")), read(&dir.join("pkg.rnl")));
    assert!(read(&lib.join("library.yaml")).contains("title: Subcircuits of demo\n"));
    let found = check::library(&lib).unwrap();
    assert!(found.iter().all(|f| !f.error), "{found:#?}");
}
/// The RNL of what is written, read by the `rnl` tool (core 0.6 or later): every circuit with
/// the symbol packages of its subcircuits, and every symbol package on its own. Needs `rnl` on
/// the PATH; run with `cargo test -- --ignored`.
#[test]
#[ignore]
fn rnl_reads_what_is_written() {
    let lib = scratch("small-rnl");
    let plan = convert::plan(&export::read(&fixture()).unwrap(), &options()).unwrap();
    library::init(&lib, "x").unwrap();
    library::write(&lib, &plan.drafts).unwrap();
    let packages = scratch("small-rnl-packages");
    for d in plan.drafts.iter().filter(|d| d.prefix == "ifc") {
        let name = d.label.clone();
        std::fs::copy(lib.join(&d.name).join("symbol.rnl"), packages.join(format!("{name}-sym.rnl"))).unwrap();
    }
    let run = |file: &Path| {
        let out = std::process::Command::new("rnl")
            .arg("check")
            .arg(file)
            .arg("--path")
            .arg(&packages)
            .output()
            .expect("rnl on the PATH");
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{}:\n{text}", file.display());
        text
    };
    for d in &plan.drafts {
        for (f, _) in &d.files {
            if f.ends_with(".scs") || f == "symbol.rnl" {
                let text = run(&lib.join(&d.name).join(f));
                println!("{}/{f}:\n{text}", d.name);
            }
        }
    }
}

/// The reading of real netlists: every cell of an older export (rnl-virtuoso 0.9, RNL 0.3, whose
/// records have the same structure) is parsed and its block symbol taken out, without changing a
/// statement. Give the export with TOA_VIRTUOSO_OLD_EXPORT; run with `cargo test -- --ignored`.
#[test]
#[ignore]
fn reads_a_real_export() {
    let Ok(dir) = std::env::var("TOA_VIRTUOSO_OLD_EXPORT") else {
        panic!("set TOA_VIRTUOSO_OLD_EXPORT to an export directory");
    };
    let dir = PathBuf::from(dir);
    let report: serde_json::Value = serde_json::from_str(&read(&dir.join("export-report.json"))).unwrap();
    let subs: std::collections::BTreeSet<String> = report["definitions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["subcircuit"].as_str().unwrap().to_string())
        .collect();
    let (mut instances, mut symbols, mut children, mut bus_pins) = (0, 0, 0, 0);
    for d in report["definitions"].as_array().unwrap() {
        let file = d["file"].as_str().unwrap();
        let text = read(&dir.join(file));
        let net = spectre::parse(&text).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert!(net.forbidden.is_empty() && net.outside.is_empty(), "{file}");
        assert_eq!(net.subckts.len(), 1, "{file}");
        let s = &net.subckts[0];
        assert!(s.ports.iter().all(|p| toa_virtuoso::names::is_pin_name(p)), "{file}: {:?}", s.ports);
        instances += s.instances.len();
        children += s.instances.iter().filter(|i| subs.contains(&i.master)).count();
        let mut lines: Vec<String> = text.split('\n').map(String::from).collect();
        let b = toa_virtuoso::rnl::take_own_symbol(&mut lines, s.start, s.end, &[])
            .unwrap_or_else(|e| panic!("{file}: {e}"));
        let after = lines.join("\n");
        assert_eq!(spectre::electrical(&after), spectre::electrical(&text), "{file}");
        assert!(toa_virtuoso::rnl::records(&lines).is_ok(), "{file}");
        if let Some(b) = b {
            symbols += 1;
            let d = b.definition().unwrap();
            for t in toa_virtuoso::rnl::pin_terminals(d) {
                assert!(s.ports.contains(&t), "{file}: pin {t}");
            }
            let (pins, notes) = convert::pins_of(&s.ports, &toa_virtuoso::rnl::pin_groups(d));
            let widths: usize = pins.iter().map(|(_, w)| w).sum();
            assert_eq!(widths, s.ports.len(), "{file}");
            let buses: Vec<String> = pins.iter().filter(|(_, w)| *w > 1).map(|(n, w)| format!("{n}[{w}]")).collect();
            bus_pins += buses.len();
            println!("{file}: {} ports, {} pins; buses {}; {notes:?}", s.ports.len(), pins.len(), buses.join(" "));
        }
        assert!(spectre::local_details(&text, &[]).is_empty(), "{file}: {:?}", spectre::local_details(&text, &[]));
    }
    println!(
        "{} cells, {instances} instances ({children} of exported subcircuits), {symbols} block symbols, {bus_pins} bus pins",
        subs.len()
    );
    assert_eq!(instances as u64, report["statistics"]["instances"].as_u64().unwrap());
}

#[test]
fn standard_cells_by_name() {
    // an export without foreign cells names no library for them: --standard-cells does
    let ex = export::read(&fixture()).unwrap();
    let mut o = options();
    o.skip_libs.clear();
    let top = |plan: &convert::Plan| {
        let d = plan.drafts.iter().find(|d| d.name == "ckt_draft-top").unwrap();
        String::from_utf8(d.files.iter().find(|(f, _)| f == "ckt.yaml").unwrap().1.clone()).unwrap()
    };
    assert!(top(&convert::plan(&ex, &o).unwrap()).contains("form: transistor\n"), "INVX1 taken for a device");
    o.standard_cells.insert("INVX1".into());
    assert!(top(&convert::plan(&ex, &o).unwrap()).contains("form: gates\n"));
}

#[test]
fn the_masters_of_the_report_say_what_each_master_is() {
    // rnl-virtuoso 0.11.0 skipped SHARED (no definition of BUF) and left out the foreign stdlib
    // (external); the report says so in masters, and no --standard-cells is needed
    let dir = scratch("small-masters");
    copy_dir(&fixture(), &dir);
    let p = dir.join("export-report.json");
    let mut r: serde_json::Value = serde_json::from_str(&read(&p)).unwrap();
    r["version"] = "0.11.0".into();
    r["definitions"].as_array_mut().unwrap().retain(|d| d["library"] != "SHARED");
    for d in r["definitions"].as_array_mut().unwrap() {
        d["netlist_name"] = d["subcircuit"].clone();
    }
    r["skipped_libraries"] = serde_json::json!(["SHARED"]);
    r["generated_on_line"] = true.into();
    let m = |lib: &str, cell: &str, view: &str, kind: &str| {
        serde_json::json!({"library": lib, "cell": cell, "view": view, "kind": kind,
            "netlist_names": [cell], "instances": 1, "unmapped": kind != "exported"})
    };
    r["masters"] = serde_json::json!([
        m("DEMO", "AMP", "schematic", "exported"),
        m("SHARED", "BUF", "schematic", "skipped"),
        m("stdlib", "INVX1", "schematic", "external"),
        m("pdk", "nmos_demo", "spectre", "primitive"),
        m("pdk", "pmos_demo", "spectre", "primitive"),
        m("pdk", "mom_demo", "spectre", "primitive"),
    ]);
    std::fs::write(&p, serde_json::to_string_pretty(&r).unwrap()).unwrap();
    let ex = export::read(&dir).unwrap();
    assert_eq!(ex.skipped_libraries, ["SHARED"]);
    assert_eq!(ex.generated_on_line, Some(true));
    let masters = ex.masters.as_ref().unwrap();
    assert_eq!((masters[1].kind, masters[2].kind), (export::Kind::Skipped, export::Kind::External));
    let top = |plan: &convert::Plan, f: &str| {
        let d = plan.drafts.iter().find(|d| d.name == "ckt_draft-top").unwrap();
        String::from_utf8(d.files.iter().find(|(n, _)| n == f).unwrap().1.clone()).unwrap()
    };
    let mut o = options();
    o.skip_libs.clear();
    o.standard_cells.insert("INVX1".into());
    let plan = convert::plan(&ex, &o).unwrap();
    let has = |s: &str| plan.messages.iter().any(|m| m.contains(s));
    assert!(has("SHARED: a library rnl-virtuoso skipped"), "{:?}", plan.messages);
    assert!(has("export with --generated-on-line=false"), "{:?}", plan.messages);
    assert!(has("--standard-cells is not needed"), "{:?}", plan.messages);
    // stdlib is not named: its cell is a device, and the message says what to do
    assert!(has("stdlib: 1 cell(s) of another library that the export leaves out (INVX1)"), "{:?}", plan.messages);
    assert!(!top(&plan, "ckt.yaml").contains("BUF:"), "{}", top(&plan, "ckt.yaml"));
    assert!(!top(&plan, "ckt.yaml").contains("form: gates"), "{}", top(&plan, "ckt.yaml"));
    // named a library not exported: by its library, whatever its kind
    o.skip_libs.insert("stdlib".into());
    o.standard_cells.clear();
    let plan = convert::plan(&ex, &o).unwrap();
    assert!(!plan.messages.iter().any(|m| m.contains("leaves out")), "{:?}", plan.messages);
    let mut o2 = options();
    o2.skip_libs = ["stdlib".to_string()].into();
    o2.devices.retain(|d| !d.model.starts_with("nmos") && !d.model.starts_with("pmos") && !d.model.starts_with("mom"));
    let only_cells = convert::plan(&ex, &o2).unwrap();
    // without devices of its own, TOP is made of AMP and cells of libraries not exported
    let t = top(&only_cells, "ckt.yaml");
    assert!(t.contains("form: gates\n"), "{t}");
    // analogLib skipped: its capacitor is still an element of Spectre, no cell of a library
    // not exported (TOP's form is mixed, not gates)
    let tp = dir.join("TOP.scs");
    std::fs::write(&tp, read(&tp).replace("ends TOP", "    C9 (OUT VSS) capacitor c=1p\nends TOP")).unwrap();
    let mut r2 = r.clone();
    r2["skipped_libraries"] = serde_json::json!(["SHARED", "analogLib"]);
    let mut cap = m("analogLib", "cap", "spectre", "skipped");
    cap["netlist_names"] = serde_json::json!(["capacitor"]);
    r2["masters"].as_array_mut().unwrap().push(cap);
    std::fs::write(&p, serde_json::to_string_pretty(&r2).unwrap()).unwrap();
    let ex2 = export::read(&dir).unwrap();
    let plan = convert::plan(&ex2, &o2).unwrap();
    assert!(top(&plan, "ckt.yaml").contains("form: mixed\n"), "{}", top(&plan, "ckt.yaml"));
    assert!(
        !plan.messages.iter().any(|m| m.contains("analogLib: a library not exported whose")),
        "{:?}",
        plan.messages
    );
    // a PDK named a library not exported: the device table declares some of its cells, so all
    // are devices, those it does not declare too, and said so
    let mut o3 = options();
    o3.skip_libs = ["pdk".to_string()].into();
    o3.devices.retain(|d| !d.model.starts_with("mom"));
    let plan = convert::plan(&ex, &o3).unwrap();
    assert!(
        plan.messages.iter().any(|m| m.contains("pdk: a library not exported whose 2 cell(s) are devices")
            && m.contains("its 1 other(s) are devices too: mom_demo")),
        "{:?}",
        plan.messages
    );
    let o4 = options();
    let plain = convert::plan(&ex, &o4).unwrap();
    let mut o5 = options();
    o5.skip_libs.insert("pdk".into());
    let with_pdk = convert::plan(&ex, &o5).unwrap();
    // the PDK's devices stay devices: the circuits are as with the PDK not named
    for d in &plain.drafts {
        let e = with_pdk.drafts.iter().find(|x| x.name == d.name).unwrap();
        let y = |x: &library::Draft| x.files.iter().find(|(n, _)| n == "ckt.yaml").map(|(_, b)| b.clone());
        assert_eq!(y(d), y(e), "{}", d.name);
    }
}

#[test]
fn exporting_again_gives_the_same_objects_whatever_the_time() {
    // Cadence's netlister writes the time of the export in a root cell's header: left out
    let names = |stamp: &str| {
        let dir = scratch(&format!("small-stamp-{}", stamp.len()));
        copy_dir(&fixture(), &dir);
        let p = dir.join("AMP.scs");
        let t = read(&p);
        let t = t.replacen("subckt AMP", &format!("// Generated on: {stamp}\n// Design cell name: AMP\nsubckt AMP"), 1);
        std::fs::write(&p, t).unwrap();
        let plan = convert::plan(&export::read(&dir).unwrap(), &options()).unwrap();
        let amp = plan.drafts.iter().find(|d| d.name == "ckt_draft-amp").unwrap();
        let text = String::from_utf8(amp.files.iter().find(|(n, _)| n == "AMP.scs").unwrap().1.clone()).unwrap();
        assert!(!text.contains("Generated on") && text.contains("// Design cell name: AMP\nsubckt AMP"), "{text}");
        text
    };
    assert_eq!(names("Nov 28 03:17:12 2026"), names("Nov 28 14:00:43 2026 (again)"));
}

#[test]
fn the_global_ground_is_left_out_and_other_globals_kept() {
    let dir = scratch("small-global-ground");
    copy_dir(&fixture(), &dir);
    let edit = |f: &str, from: &str, to: &str| {
        let p = dir.join(f);
        let t = read(&p);
        assert!(t.contains(from), "{f}");
        std::fs::write(&p, t.replace(from, to)).unwrap();
    };
    // as rnl-virtuoso writes some cells: global 0 at the outermost level; and a global supply
    edit("AMP.scs", "subckt AMP IN OUT VDD VSS", "simulator lang=spectre\nglobal 0\n\nsubckt AMP IN OUT VDD VSS");
    edit("SHARED/BUF.scs", "subckt BUF A Y VDD VSS", "global 0 vdd\\!\nsubckt BUF A Y VDD VSS");
    let plan = convert::plan(&export::read(&dir).unwrap(), &options()).unwrap();
    assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
    let file = |d: &str, f: &str| {
        let d = plan.drafts.iter().find(|x| x.name == d).unwrap();
        String::from_utf8(d.files.iter().find(|(n, _)| n == f).unwrap().1.clone()).unwrap()
    };
    let amp = file("ckt_draft-amp", "AMP.scs");
    assert!(!amp.contains("global") && amp.contains("simulator lang=spectre\n\nsubckt AMP"), "{amp}");
    assert!(file("ckt_draft-amp", "README.md").contains("`global 0` that rnl-virtuoso writes"));
    assert!(file("ckt_draft-buf", "BUF.scs").contains("global 0 vdd\\!\n"));
    assert!(file("ckt_draft-buf", "README.md").contains("a net global to the whole simulation"));
    assert!(plan.messages.iter().any(|m| m.contains("'global 0 vdd\\!' is kept")), "{:?}", plan.messages);
    // the check warns of what stays at the outermost level, as 13.4 item 4 says
    let lib = dir.join("library");
    library::init(&lib, "x").unwrap();
    library::write(&lib, &plan.drafts).unwrap();
    let found = check::library(&lib).unwrap();
    assert!(found.iter().all(|f| !f.error), "{found:#?}");
    let w: Vec<&check::Finding> = found.iter().filter(|f| f.message.contains("outermost level")).collect();
    assert_eq!(w.len(), 1, "{found:#?}");
    assert_eq!(w[0].object, "ckt_draft-buf");
}

#[test]
fn names_that_are_no_subcircuit_names_and_parameters_without_defaults() {
    let dir = scratch("small-renamed");
    copy_dir(&fixture(), &dir);
    let edit = |f: &str, from: &str, to: &str| {
        let p = dir.join(f);
        let t = read(&p);
        assert!(t.contains(from), "{f}");
        std::fs::write(&p, t.replace(from, to)).unwrap();
    };
    // a cell named B-UF: Spectre writes B\-UF
    edit("export-report.json", "\"subcircuit\": \"BUF\"", "\"subcircuit\": \"B-UF\"");
    edit("SHARED/BUF.scs", "subckt BUF A Y VDD VSS", r"subckt B\-UF A Y VDD VSS");
    edit("SHARED/BUF.scs", "ends BUF", r"ends B\-UF");
    edit("TOP.scs", "I1 (mid OUT VDD VSS) BUF", r"I1 (mid OUT VDD VSS) B\-UF");
    // a parameter the instances give, without a default
    edit("AMP.scs", "parameters gain=2", "parameters gain");
    let plan = convert::plan(&export::read(&dir).unwrap(), &options()).unwrap();
    assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
    assert!(plan.messages.iter().any(|m| m.contains("B-UF is renamed B_UF")), "{:?}", plan.messages);
    assert!(plan.messages.iter().any(|m| m.contains("the parameter gain has no default value")), "{:?}", plan.messages);
    let file = |d: &str, f: &str| {
        let d = plan.drafts.iter().find(|x| x.name == d).unwrap();
        String::from_utf8(d.files.iter().find(|(n, _)| n == f).unwrap().1.clone()).unwrap()
    };
    assert!(file("ckt_draft-buf", "ckt.yaml").contains("subckt: B_UF\n"));
    assert!(file("ckt_draft-buf", "BUF.scs").contains("subckt B_UF A Y VDD VSS\n"));
    assert!(file("ckt_draft-buf", "README.md").contains(r"it is `B\-UF`"));
    assert!(file("ckt_draft-top", "ckt.yaml").contains("  B_UF: ckt_draft-buf\n"));
    assert!(file("ckt_draft-top", "TOP.scs").contains("I1 (mid OUT VDD VSS) B_UF\n"));
    let lib = dir.join("library");
    library::init(&lib, "x").unwrap();
    library::write(&lib, &plan.drafts).unwrap();
    let found = check::library(&lib).unwrap();
    assert!(found.iter().all(|f| !f.error), "{found:#?}");
}

#[test]
fn symbol_terminals_that_are_no_ports() {
    // 13.4 item 9: the terminals of the interface's symbol that are names are ports of the
    // circuit's subcircuit; a warning, the drafts still seal
    let dir = scratch("small-symbol-ports");
    copy_dir(&fixture(), &dir);
    let plan = convert::plan(&export::read(&dir).unwrap(), &options()).unwrap();
    let lib = dir.join("library");
    library::init(&lib, "x").unwrap();
    library::write(&lib, &plan.drafts).unwrap();
    let warned = |lib: &Path| {
        check::library(lib).unwrap().into_iter().filter(|f| f.message.contains("13.4 item 9")).collect::<Vec<_>>()
    };
    assert!(warned(&lib).is_empty());
    let sym = lib.join("ifc_draft-amp/symbol.rnl");
    let t = read(&sym);
    assert!(t.contains("terminal=\"IN\""), "{t}");
    std::fs::write(&sym, t.replace("terminal=\"IN\"", "terminal=\"INPUT\"")).unwrap();
    let w = warned(&lib);
    assert_eq!(w.len(), 1, "{w:#?}");
    assert!(!w[0].error && w[0].object == "ckt_draft-amp" && w[0].message.contains(": INPUT (13.4 item 9)"), "{w:#?}");
}

#[test]
fn cells_of_a_library_not_exported_are_devices() {
    // SHARED is a library the user does not export: its cell BUF is no object; TOP instantiates it
    // as a device, whose terminals in the device definition file are the ports of its subcircuit
    let dir = scratch("small-skip-lib");
    let mut o = options();
    o.skip_libs.insert("SHARED".into());
    o.device_file = Some(convert::DeviceFile { path: dir.join("devices.scs"), write: true, ..Default::default() });
    let plan = convert::plan(&export::read(&fixture()).unwrap(), &o).unwrap();
    let names: Vec<&str> = plan.drafts.iter().map(|d| d.name.as_str()).collect();
    assert!(!names.iter().any(|n| n.contains("buf")), "{names:?}");
    assert!(plan.messages.iter().any(|m| m.contains("SHARED: a library not exported")), "{:?}", plan.messages);
    let (_, dev) = plan.device_file.clone().unwrap();
    let dev = String::from_utf8(dev).unwrap();
    assert!(dev.contains("subckt BUF (A Y VDD VSS)\nends BUF\n"), "{dev}");
    let top = plan.drafts.iter().find(|d| d.name == "ckt_draft-top").unwrap();
    let get = |f: &str| String::from_utf8(top.files.iter().find(|(n, _)| n == f).unwrap().1.clone()).unwrap();
    assert!(!get("ckt.yaml").contains("BUF:"), "not in uses: {}", get("ckt.yaml"));
    assert!(get("toa.yaml").contains("- {file: devices.scs, sha256:"), "{}", get("toa.yaml"));
}
