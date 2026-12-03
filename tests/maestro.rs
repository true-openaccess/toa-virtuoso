//! Exporting the made-up Maestro view `fixtures/maestro` as testbenches and a test plan.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use toa_virtuoso::{check, library, maestro, tbn, tpl};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/maestro")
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

/// A library with the interface and circuit of the block measured, as drafts.
fn library_with_inv(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    copy_dir(&fixture().join("library"), &d);
    library::init(&d, "Demo").unwrap();
    d
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Export the one test of the view, with a configuration or with the defaults.
fn export(lib: &Path, cfg: Option<&str>, defaults: bool) -> Result<(maestro::Setup, tbn::TestOut), String> {
    export_with(lib, cfg, defaults, &|t| t.to_string())
}

/// The same, with the netlist changed first.
fn export_with(
    lib: &Path,
    cfg: Option<&str>,
    defaults: bool,
    edit: &dyn Fn(&str) -> String,
) -> Result<(maestro::Setup, tbn::TestOut), String> {
    let setup = maestro::read(&fixture().join("view")).unwrap();
    let entries = library::scan(lib);
    let cfg = cfg.map(|c| toa_core::manifest::parse(c.as_bytes()).unwrap());
    let sh = tbn::Shared {
        setup: &setup,
        entries: &entries,
        cfg: cfg.as_ref(),
        license: "MIT",
        author: None,
        defaults,
        cell: "tb_inv",
        source: "DEMO/tb_inv",
        veriloga: None,
        other_views: None,
        skip_libs: &std::collections::BTreeSet::new(),
        view_tag: None,
    };
    let text = edit(&read(&fixture().join("netlists/DEMO_tb_inv_1/input.scs")));
    let out = tbn::export(&sh, &tbn::TestInput { test: &setup.tests[0], netlist: &text, drawing: None })?;
    Ok((setup.clone(), out))
}

const CONFIG: &str = "metrics:\n  delay:\n    unit: s\n    tolerance: {abs: 1.0e-12}\n  swing:\n    unit: V\n    better: none\n    tolerance: {rel: 0.01}\nparameters:\n  CL: {unit: F, description: Load}\n";

fn file(d: &library::Draft, n: &str) -> String {
    String::from_utf8(d.files.iter().find(|(f, _)| f == n).unwrap().1.clone()).unwrap()
}

#[test]
fn exports_a_test_as_a_testbench() {
    let lib = library_with_inv("maestro-tbn");
    let (_, r) = export(&lib, Some(CONFIG), false).unwrap();
    assert_eq!((r.dut_instance.as_str(), r.socket.as_str(), r.dut.as_str()), ("I0", "INV", "ckt_draft-inv"));
    assert_eq!(r.draft.name, "tbn_draft-tb-inv-1");
    assert_eq!(r.draft.label, "inv/tb-inv-1.g1");
    let ids: Vec<&str> = r.metrics.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["delay", "swing"]);
    assert_eq!(r.metrics[0].better, "lower", "from the spec lt");
    assert_eq!(r.metrics[0].requirement, Some((None, Some(2e-11))));
    let skipped: Vec<&str> = r.skipped.iter().map(|(o, _)| o.as_str()).collect();
    assert_eq!(skipped, ["bw", "ymax(VT(\"/OUT\"))"]);
    assert!(r.notes.iter().any(|n| n.contains("UNUSED")));
    assert!(!r.notes.iter().any(|n| n.contains("uses the design variable")), "{:?}", r.notes);
    // the node inside the block that the testbench names is a probe
    assert_eq!(r.probes, [("Y".to_string(), "Y".to_string())]);

    let y = file(&r.draft, "toa.yaml");
    assert!(y.starts_with("toa: 1\ntype: tbn\n") && y.contains("dependencies:\n  toa:\n  - ifc_draft-inv\n"), "{y}");
    let t = file(&r.draft, "tbn.yaml");
    assert!(t.starts_with("ifc: ifc_draft-inv\nsocket: INV\nprobes:\n- {name: \"Y\", description:"), "{t}");
    assert!(t.contains("analyze: {entry: analyze/main.py, python: \">=3.6\", results: psfascii}\n"), "{t}");
    assert!(t.contains("- {id: delay, unit: s, better: lower, tolerance: {abs: 1.0e-12}"), "{t}");
    // the default of CL is the value ADE netlists (the global sweep wins over the test's own, and
    // its first value is taken); VDD the test's (the global one is off)
    assert!(t.contains("  CL: {unit: F, description: Load, default: 5.0e-15}\n"), "{t}");
    assert!(t.contains("  VDD: {description: The design variable VDD of the Maestro view, default: 0.9}\n"), "{t}");
    assert!(t.contains("options:\n  temp: {description: Temperature in degrees Celsius, default: 27}\n"), "{t}");
    assert!(!t.contains("/pdk/"), "{t}");

    let n = file(&r.draft, "tb.scs");
    assert!(!n.contains("parameters"), "the conditions declare the parameters: {n}");
    assert!(!n.contains("temp="), "a declared option is not set: {n}");
    assert!(n.contains("tnom=27") && n.contains("I0 (IN OUT VDD 0) INV\n"), "{n}");
    assert!(!n.contains("subckt INV") && !n.contains("include") && !n.contains("sensfile"), "{n}");
    assert!(n.contains("save I0.Y\n"), "{n}");
    let py = file(&r.draft, "analyze/main.py");
    assert!(py.contains("(\"delay\", lambda R: (cross(VT(R, \"/OUT\"), 0.45, 1.0, \"falling\") - 1e-10)),"), "{py}");
    assert!(file(&r.draft, "README.md").contains("| `delay` | s |"));
}

#[test]
fn exports_the_view_as_a_test_plan() {
    let lib = library_with_inv("maestro-tpl");
    let (setup, r) = export(&lib, Some(CONFIG), false).unwrap();
    let sums: BTreeMap<String, String> = [("/pdk/models/demo.scs".to_string(), "ab".repeat(32))].into();
    let matches = BTreeMap::new();
    let o = tpl::Options {
        license: "MIT",
        author: None,
        title: None,
        cell: "tb_inv",
        view_tag: None,
        source: "DEMO/tb_inv",
        sums: &sums,
        matches: &matches,
        va_sha256: false,
    };
    let p = tpl::build(&setup, std::slice::from_ref(&r), &o).unwrap();
    assert_eq!(p.draft.name, "tpl_draft-tb-inv");
    let y = file(&p.draft, "toa.yaml");
    assert!(
        y.contains("  toa:\n  - tbn_draft-tb-inv-1\n  - ckt_draft-inv\n  file:\n  - {file: demo.scs, sha256: abab"),
        "{y}"
    );
    let t = file(&p.draft, "tpl.yaml");
    // the test and its requirement from the spec; the global sweep of CL; the corners: nom with
    // the test's models, hot with them too (it has none of its own), the group ss split by its two
    // temperatures; ff is disabled for the test, off is disabled
    assert!(t.contains("  tb_inv_1:\n    tbn: tbn_draft-tb-inv-1\n    dut: ckt_draft-inv\n    probes: {\"Y\": \"Y\"}\n    requirements:\n      delay: {max: 2.0e-11}\n"), "{t}");
    assert!(t.contains("  CL_0:\n    parameters: {CL: 5.0e-15}\n"), "{t}");
    assert!(t.contains("  nom:\n    models: [{file: demo.scs, section: tt}]\n"), "{t}");
    assert!(t.contains("  hot:\n    models: [{file: demo.scs, section: tt}]\n    options: {temp: 85}\n"), "{t}");
    assert!(t.contains("  ss_1:\n    models: [{file: demo.scs, section: ss}]\n    options: {temp: 125}\n"), "{t}");
    assert!(t.ends_with("tests:\n- [tb_inv_1, [CL_0, CL_1, CL_2], [nom, hot, ss_0, ss_1]]\n"), "{t}");
    assert!(!t.contains("ff") && !t.contains("off"), "{t}");

    // written into the library, the check finds no error: probes, parameters and requirements
    // of every expanded test fit the testbench
    library::write(&lib, &[r.draft.clone(), p.draft.clone()]).unwrap();
    let found = check::library(&lib).unwrap();
    assert!(found.iter().all(|f| !f.error), "{found:#?}");

    // a test plan that gives a parameter the testbench has not is found
    let tp = lib.join("tpl_draft-tb-inv/tpl.yaml");
    std::fs::write(&tp, read(&tp).replace("{CL: 5.0e-15}", "{CL: 5.0e-15, VIN: 1}")).unwrap();
    let msgs: Vec<String> = check::library(&lib).unwrap().iter().map(|f| f.to_string()).collect();
    assert!(
        msgs.iter().any(|m| m.contains("test tb_inv_1/CL_0/nom: the parameter VIN is not one of the testbench")),
        "{msgs:#?}"
    );
}

#[test]
fn refuses_a_circuit_that_is_not_what_ade_netlisted() {
    let lib = library_with_inv("maestro-differs");
    let f = lib.join("ckt_draft-inv/INV.scs");
    std::fs::write(&f, read(&f).replace("w=500n", "w=600n")).unwrap();
    let e = export(&lib, Some(CONFIG), false).unwrap_err();
    assert!(e.contains("no instance of the testbench is a circuit of the library"), "{e}");
    assert!(e.contains("1 statement(s) only in the ADE netlist"), "{e}");
}

#[test]
fn asks_for_units_or_fills_in_defaults() {
    let lib = library_with_inv("maestro-defaults");
    let e = export(&lib, Some("metrics:\n  delay: {unit: s, tolerance: {abs: 1.0e-12}}\n"), false).unwrap_err();
    assert!(e.contains("swing") && e.contains("--defaults"), "{e}");
    let (_, r) = export(&lib, None, true).unwrap();
    let swing = r.metrics.iter().find(|m| m.id == "swing").unwrap();
    assert_eq!(swing.unit, "V", "guessed from peakToPeak(VT(...))");
    assert_eq!(swing.tolerance, [("rel".to_string(), "1.0e-3".to_string())]);
    assert!(swing.description.contains("defaults of toa-virtuoso"), "{}", swing.description);
}

#[test]
fn measures_otherwise_and_adds_metrics_from_the_configuration() {
    let lib = library_with_inv("maestro-expression");
    let cfg = "metrics:\n  delay:\n    unit: s\n    tolerance: {abs: 1.0e-12}\n  swing:\n    expression: peakToPeak(VT(\"/OUT\")) / VAR(\"VDD\")\n    unit: '1'\n    tolerance: {rel: 0.01}\n  vmax:\n    expression: ymax(VT(\"/OUT\"))\n    unit: V\n    tolerance: {abs: 0.001}\n";
    let (_, r) = export(&lib, Some(cfg), false).unwrap();
    let ids: Vec<&str> = r.metrics.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["delay", "swing", "vmax"]);
    assert_eq!(r.metrics[1].ade_expression.as_deref(), Some("peakToPeak(VT(\"/OUT\"))"));
    let py = file(&r.draft, "analyze/main.py");
    assert!(py.contains("(peakToPeak(VT(R, \"/OUT\")) / VAR(R, \"VDD\"))"), "{py}");
}

#[test]
fn puts_the_nodes_of_the_block_in_the_order_of_its_ports() {
    // ADE orders the ports of INV otherwise than the circuit (its CDF termOrder): matched by name,
    // and the testbench's instance gets the circuit's order
    let lib = library_with_inv("maestro-order");
    let edit = |t: &str| {
        t.replace("subckt INV IN OUT VDD \\\n        VSS", "subckt INV Y A VSS VDD")
            .replace("MP (OUT IN VDD VDD)", "MP (Y A VDD VDD)")
            .replace("MN (OUT IN VSS VSS)", "MN (Y A VSS VSS)")
            .replace("I0 (IN OUT VDD 0) INV", "I0 (OUT IN 0 VDD) INV")
    };
    assert!(edit(&read(&fixture().join("netlists/DEMO_tb_inv_1/input.scs"))).contains("subckt INV Y A VSS VDD"));
    let (_, r) = export_with(&lib, Some(CONFIG), false, &edit).unwrap();
    let n = file(&r.draft, "tb.scs");
    assert!(n.contains("I0 (IN OUT VDD 0) INV\n"), "{n}");
    // a stale symbol: fewer nodes than ports
    let e =
        export_with(&lib, Some(CONFIG), false, &|t: &str| t.replace("I0 (IN OUT VDD 0) INV", "I0 (IN OUT VDD) INV"))
            .unwrap_err();
    assert!(e.contains("I0 has 3 nodes, the subcircuit INV 4 ports"), "{e}");
}

#[test]
fn bus_bits_and_foundry_cells_match() {
    // rnl-virtuoso writes bus bits A_0 where ADE writes A\<0\>; ADE netlists a standard cell the
    // circuit has as a device from the cell's schematic: both still match
    let lib = library_with_inv("maestro-bits");
    let f = lib.join("ckt_draft-inv/INV.scs");
    let t = read(&f)
        .replace("subckt INV A Y VDD VSS", "subckt INV A_0 Y VDD VSS")
        .replace("MN (Y A VSS VSS)", "MN (Y A_0 VSS VSS)")
        .replace("MP (Y A VDD VDD)", "MP (Y A_0 VDD VDD)")
        .replace("ends INV", "    XB (Y nb VDD VSS) BUFX1\nends INV");
    std::fs::write(&f, t).unwrap();
    let edit = |t: &str| {
        t.replace(
            "subckt INV IN OUT VDD \\\n        VSS",
            "subckt BUFX1 A Z VDD VSS\n    M0 (Z A VDD VDD) pmos_demo\nends BUFX1\nsubckt INV A\\<0\\> OUT VDD VSS",
        )
        .replace("MP (OUT IN VDD VDD)", "MP (OUT A\\<0\\> VDD VDD)")
        .replace(
            "MN (OUT IN VSS VSS) nmos_demo l=30n w=500n",
            "MN (OUT A\\<0\\> VSS VSS) nmos_demo l=30n w=500n\n    XB (OUT nb VDD VSS) BUFX1",
        )
    };
    let (_, r) = export_with(&lib, Some(CONFIG), false, &edit).unwrap();
    assert_eq!(r.dut, "ckt_draft-inv");
    // the standard cell's subcircuit is part of the block, not of the testbench
    assert!(!file(&r.draft, "tb.scs").contains("BUFX1"));
}

#[test]
fn variables_used_only_by_others_and_unnamed_outputs() {
    let lib = library_with_inv("maestro-vars");
    // VDD is written with a variable the testbench uses nowhere else
    let edit =
        |t: &str| t.replace("parameters CL=5e-15 UNUSED=1 VDD=0.9", "parameters CL=5e-15 UNUSED=1 VS=1 VDD=0.9*VS");
    let (_, r) = export_with(&lib, None, true, &edit).unwrap();
    let names: Vec<&str> = r.parameters.iter().map(|(k, _)| k.as_str()).collect();
    assert!(names.contains(&"VS") && names.contains(&"VDD") && !names.contains(&"UNUSED"), "{names:?}");
    let t = file(&r.draft, "tbn.yaml");
    assert!(t.contains("default: \"0.9*VS\"}"), "{t}");
    // with the defaults, the unnamed output ymax(VT("/OUT")) gets an id by its place
    let m = r.metrics.iter().find(|m| m.id == "output4").expect("output4");
    assert!(m.description.contains("id"), "{}", m.description);
}

#[test]
fn makes_verilog_a_variants_of_the_block() {
    // the block BUF2 is two INVs; the test's config binds INV to its Verilog-A view. Second time
    // round, the module's ports are in another order than the schematic's, and the Verilog-A
    // view's instances give it a parameter: a subcircuit around the module takes care of both
    for permuted in [false, true] {
        va_variant(permuted);
    }
}

fn va_variant(permuted: bool) {
    let lib = library_with_inv(if permuted { "maestro-va-order" } else { "maestro-va" });
    let w = |p: &str, t: &str| {
        let f = lib.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    };
    w("ifc_draft-buf2/toa.yaml", "toa: 1\ntype: ifc\ntitle: BUF2\nlicense: MIT\n");
    w("ifc_draft-buf2/ifc.yaml", "module: buf2\npins:\n- {name: A}\n- {name: \"Y\"}\n- {name: VDD}\n- {name: VSS}\n");
    w(
        "ckt_draft-buf2/toa.yaml",
        "toa: 1\ntype: ckt\ntitle: BUF2 from DEMO\nlicense: MIT\ndependencies:\n  toa:\n  - ifc_draft-buf2\n  - ckt_draft-inv\n",
    );
    w(
        "ckt_draft-buf2/ckt.yaml",
        "ifc: ifc_draft-buf2\nsubckt: BUF2\nform: composition\nfiles:\n  netlist: [BUF2.scs]\nuses:\n  INV: ckt_draft-inv\n",
    );
    w("ckt_draft-buf2/BUF2.scs", "// RNL cell DEMO/BUF2\nsubckt BUF2 A Y VDD VSS\n    X1 (A m VDD VSS) INV\n    X2 (m Y VDD VSS) INV\nends BUF2\n");
    w("ckt_draft-buf2/README.md", "# BUF2\n");
    let va = lib.parent().unwrap().join("maestro-va-files");
    let _ = std::fs::remove_dir_all(&va);
    let vf = va.join("lib/INV/veriloga/veriloga.va");
    std::fs::create_dir_all(vf.parent().unwrap()).unwrap();
    let ports = if permuted { "Y, A, VDD, VSS" } else { "A, Y, VDD, VSS" };
    std::fs::write(
        &vf,
        format!(
            "`include \"disciplines.vams\"\nmodule INV({ports});\ninout {ports};\nelectrical {ports};\nendmodule\n"
        ),
    )
    .unwrap();
    let body = if permuted {
        "    X1 (m A VDD VSS) INV td=1n\n    X2 (Y m VDD VSS) INV td=1n\n"
    } else {
        "    X1 (A m VDD VSS) INV\n    X2 (m Y VDD VSS) INV\n"
    };
    let edit = |t: &str| {
        t.replace(
            "subckt INV IN OUT VDD \\\n        VSS\n    MP (OUT IN VDD VDD) pmos_demo l=30n w=1u\n    MN (OUT IN VSS VSS) nmos_demo l=30n w=500n\nends INV",
            &format!("subckt BUF2 A Y VDD VSS\n{body}ends BUF2"),
        )
        .replace("I0 (IN OUT VDD 0) INV", "I0 (IN OUT VDD 0) BUF2")
            + "ahdl_include \"/lib/INV/veriloga/veriloga.va\"\n"
    };
    let setup = maestro::read(&fixture().join("view")).unwrap();
    let entries = library::scan(&lib);
    let cfg = toa_core::manifest::parse(CONFIG.as_bytes()).unwrap();
    let sh = tbn::Shared {
        setup: &setup,
        entries: &entries,
        cfg: Some(&cfg),
        license: "MIT",
        author: None,
        defaults: false,
        cell: "tb_inv",
        source: "DEMO/tb_inv",
        veriloga: Some(&va),
        other_views: None,
        skip_libs: &std::collections::BTreeSet::new(),
        view_tag: None,
    };
    let text = edit(&read(&fixture().join("netlists/DEMO_tb_inv_1/input.scs")));
    assert!(text.contains("subckt BUF2") && !text.contains("subckt INV"), "{text}");
    let r = tbn::export(&sh, &tbn::TestInput { test: &setup.tests[0], netlist: &text, drawing: None }).unwrap();
    let names: Vec<&str> = r.extra.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert_eq!(names[0], "ckt_draft-inv-va");
    assert!(names[1].starts_with("ckt_draft-buf2-va-") && r.dut == names[1], "{names:?} {}", r.dut);
    let get = |d: &library::Draft, f: &str| {
        String::from_utf8(d.files.iter().find(|(n, _)| n == f).unwrap().1.clone()).unwrap()
    };
    let va_ckt = &r.extra[0];
    if permuted {
        // the model listed beside the subcircuit around it, so that toa writes its ahdl_include
        // (and renames its module where names clash); the subcircuit does not include it itself
        let c = get(va_ckt, "ckt.yaml");
        assert!(c.contains("subckt: INV_pins\nform: va\nfiles:\n  netlist: [INV_pins.scs, INV.va]\n"), "{c}");
        let w = get(va_ckt, "INV_pins.scs");
        assert!(
            w.contains("lang=spectre\nsubckt INV_pins A Y VDD VSS\n    I0 (Y A VDD VSS) INV td=1n\nends INV_pins\n"),
            "{w}"
        );
        assert!(!w.contains("ahdl_include"), "{w}");
    } else {
        assert!(get(va_ckt, "ckt.yaml").contains("subckt: INV\nform: va\n"), "{}", get(va_ckt, "ckt.yaml"));
    }
    assert!(get(va_ckt, "toa.yaml").contains("- {object: ckt_draft-inv, note:"), "{}", get(va_ckt, "toa.yaml"));
    let variant = &r.extra[1];
    assert!(get(variant, "ckt.yaml").contains("  INV: ckt_draft-inv-va\n"), "{}", get(variant, "ckt.yaml"));
    let y = get(variant, "toa.yaml");
    assert!(
        y.contains("  - ckt_draft-inv-va\n") && y.contains("references:\n  toa:\n  - {object: ckt_draft-buf2, note:"),
        "{y}"
    );
    // the model is in the circuit, not in the testbench
    assert!(!file(&r.draft, "tb.scs").contains("ahdl_include"), "{}", file(&r.draft, "tb.scs"));
    // all of it checks
    let mut drafts = r.extra.clone();
    drafts.push(r.draft.clone());
    library::write(&lib, &drafts).unwrap();
    let found = check::library(&lib).unwrap();
    assert!(found.iter().all(|f| !f.error), "{found:#?}");
}

/// An export by rnl-virtuoso of the view `schematic_ideal` of INV, under `<root>/schematic_ideal/INV`:
/// a controlled source and a Verilog-A model of the simulator's samples.
fn ideal_inv_export(root: &Path) {
    let d = root.join("schematic_ideal/INV");
    let _ = std::fs::remove_dir_all(root);
    std::fs::create_dir_all(&d).unwrap();
    for f in ["eda-symbol.rnl", "eda-style.rnl"] {
        std::fs::copy(fixture().join("../small").join(f), d.join(f)).unwrap();
    }
    std::fs::write(
        d.join("export-report.json"),
        r#"{"version": "0.10.0", "format": "spectre", "source": {"library": "DEMO", "cell": "INV", "view": "schematic_ideal"},
 "top": "INV", "schematic_views": ["schematic"],
 "definitions": [{"library": "DEMO", "cell": "INV", "subcircuit": "INV", "file": "INV.scs"}]}"#,
    )
    .unwrap();
    std::fs::write(
        d.join("INV.scs"),
        "// RNL cell DEMO/INV\n// @RNL(type=\"header\") {\n//   @VERSION(\"0.4\");\n//   @USE-PACKAGE(name=\"rnl-std-all\", version=\"0.4\");\n\
         //   @USE-PACKAGE(name=\"eda-symbol\", version=\"0.2\", path=\"eda-symbol.rnl\");\n\
         //   @USE-PACKAGE(name=\"eda-style\", version=\"0.2\", path=\"eda-style.rnl\")\n// }\n\
         subckt INV Y A VSS \\\n        VDD\n    E0 (Y VSS A VSS) vcvs gain=-1\n    X0 (A Y) samp td=1p\n    X1 (Y A) samp\n\
         // @RNL(author=\"rnl-virtuoso\") {\n//   %block_symbol = @DEFINE-SYMBOL(box=[-2, -2, 2, 2]) {\n\
         //     @LINE {(-2, 2) (2, 0) (-2, -2) (-2, 2)};\n//     (-2, 0) @PIN(terminal=\"A\");\n//     (2, 0) @PIN(terminal=\"Y\");\n\
         //     (0, 2) @PIN(terminal=\"VDD\");\n//     (0, -2) @PIN(terminal=\"VSS\")\n//   };\n//   # @SET-SYMBOL %block_symbol\n// }\nends INV\n",
    )
    .unwrap();
}

/// The same INV as ADE netlists it from `schematic_ideal`, and the model it includes.
const IDEAL_INV: &str = "// Library name: DEMO\n// Cell name: INV\n// View name: schematic_ideal\nsubckt INV A Y VDD VSS\n    E0 (Y VSS A VSS) vcvs gain=-1\n    X0 (A Y) samp td=1p\n    X1 (A Y) samp td=2p\nends INV\n";

#[test]
fn makes_circuits_of_other_views() {
    // the config view of the test binds INV to its view schematic_ideal: first inside the block
    // BUF2, then as the block itself
    for inside in [true, false] {
        other_view(inside, false);
    }
}

#[test]
fn modules_of_a_library_not_exported_are_devices() {
    // the Verilog-A module samp is a cell of ahdlLib, a library the user does not export: the
    // circuit of the view does not carry it, depends on a device definition file instead, and the
    // test plan has its file as a model
    other_view(true, true);
}

fn other_view(inside: bool, skip: bool) {
    let tag = format!("{}{}", if inside { "inside" } else { "block" }, if skip { "-skip" } else { "" });
    let lib = library_with_inv(&format!("maestro-view-{tag}"));
    let w = |p: &str, t: &str| {
        let f = lib.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    };
    w("ifc_draft-buf2/toa.yaml", "toa: 1\ntype: ifc\ntitle: BUF2\nlicense: MIT\n");
    w("ifc_draft-buf2/ifc.yaml", "module: buf2\npins:\n- {name: A}\n- {name: \"Y\"}\n- {name: VDD}\n- {name: VSS}\n");
    w(
        "ckt_draft-buf2/toa.yaml",
        "toa: 1\ntype: ckt\ntitle: BUF2 from DEMO\nlicense: MIT\ndependencies:\n  toa:\n  - ifc_draft-buf2\n  - ckt_draft-inv\n",
    );
    w(
        "ckt_draft-buf2/ckt.yaml",
        "ifc: ifc_draft-buf2\nsubckt: BUF2\nform: composition\nfiles:\n  netlist: [BUF2.scs]\nuses:\n  INV: ckt_draft-inv\n",
    );
    w("ckt_draft-buf2/BUF2.scs", "// RNL cell DEMO/BUF2\nsubckt BUF2 A Y VDD VSS\n    X1 (A m VDD VSS) INV\n    X2 (m Y VDD VSS) INV\nends BUF2\n");
    w("ckt_draft-buf2/README.md", "# BUF2\n");
    let tmp = lib.parent().unwrap();
    let views = tmp.join(format!("maestro-views-{tag}"));
    ideal_inv_export(&views);
    let va = tmp.join(format!("maestro-view-va-{tag}"));
    let vf = va.join("cad/dfII/samples/artist/ahdlLib/samp/veriloga/veriloga.va");
    std::fs::create_dir_all(vf.parent().unwrap()).unwrap();
    std::fs::write(
        &vf,
        "`include \"disciplines.vams\"\nmodule samp(a, b);\ninout a, b;\nelectrical a, b;\nparameter real td = 0;\nendmodule\n",
    )
    .unwrap();
    let edit = |t: &str| {
        let old = "// Library name: DEMO\n// Cell name: INV\nsubckt INV IN OUT VDD \\\n        VSS\n    MP (OUT IN VDD VDD) pmos_demo l=30n w=1u\n    MN (OUT IN VSS VSS) nmos_demo l=30n w=500n\nends INV";
        let new = if inside {
            format!("{IDEAL_INV}// Library name: DEMO\n// Cell name: BUF2\n// View name: schematic\nsubckt BUF2 A Y VDD VSS\n    X1 (A m VDD VSS) INV\n    X2 (m Y VDD VSS) INV\nends BUF2")
        } else {
            IDEAL_INV.trim_end().to_string()
        };
        let t = t.replace(old, &new);
        let t = if inside { t.replace("I0 (IN OUT VDD 0) INV", "I0 (IN OUT VDD 0) BUF2") } else { t };
        t + "ahdl_include \"/cad/dfII/samples/artist/ahdlLib/samp/veriloga/veriloga.va\"\n"
    };
    let setup = maestro::read(&fixture().join("view")).unwrap();
    let entries = library::scan(&lib);
    let cfg = toa_core::manifest::parse(CONFIG.as_bytes()).unwrap();
    let skip_set: std::collections::BTreeSet<String> =
        if skip { ["ahdlLib".to_string()].into() } else { Default::default() };
    let mut sh = tbn::Shared {
        setup: &setup,
        entries: &entries,
        cfg: Some(&cfg),
        license: "MIT",
        author: None,
        defaults: false,
        cell: "tb_inv",
        source: "DEMO/tb_inv",
        veriloga: Some(&va),
        other_views: None,
        skip_libs: &skip_set,
        view_tag: None,
    };
    let text = edit(&read(&fixture().join("netlists/DEMO_tb_inv_1/input.scs")));
    assert!(text.contains("// View name: schematic_ideal\nsubckt INV A Y"), "{text}");
    let input = tbn::TestInput { test: &setup.tests[0], netlist: &text, drawing: None };
    // without the export of the view the test cannot be exported, and says what to give
    let e = tbn::export(&sh, &input).unwrap_err();
    assert!(e.contains("with its view schematic_ideal") && e.contains("--other-views"), "{e}");
    sh.other_views = Some(&views);
    let r = tbn::export(&sh, &input).unwrap();
    let names: Vec<&str> = r.extra.iter().map(|d| d.name.as_str()).collect();
    let get = |d: &library::Draft, f: &str| {
        String::from_utf8(d.files.iter().find(|(n, _)| n == f).unwrap_or_else(|| panic!("{f}")).1.clone()).unwrap()
    };
    assert_eq!(names[0], "ckt_draft-inv-schematic-ideal", "{names:?}");
    let ideal = &r.extra[0];
    let c = get(ideal, "ckt.yaml");
    let listed = if skip { "[INV.scs, INV_pins.scs]" } else { "[INV.scs, INV_pins.scs, veriloga/samp.va]" };
    assert_eq!(c, format!("ifc: ifc_draft-inv\nsubckt: INV\nform: mixed\nfiles:\n  netlist: {listed}\n"));
    if skip {
        let y = get(ideal, "toa.yaml");
        assert!(y.contains("file: ahdllib-devices.scs") && y.contains("subckt samp ("), "{y}");
        assert!(get(ideal, "README.md").contains("a library not exported"));
        assert!(!ideal.files.iter().any(|(f, _)| f.ends_with(".va")));
        assert_eq!(r.devices, [("ahdlLib".to_string(), "samp".to_string(), vec!["a".to_string(), "b".to_string()])]);
        assert_eq!(r.va_models.len(), 1);
        assert_eq!(
            (r.va_models[0].name.as_str(), r.va_models[0].matches.clone()),
            ("samp.va", vec!["module samp".to_string()])
        );
        // the test plan: the file a model of the test's own config, and a file dependency with match
        let sums = BTreeMap::new();
        let matches = BTreeMap::new();
        let o = tpl::Options {
            license: "MIT",
            author: None,
            title: None,
            cell: "tb_inv",
            view_tag: None,
            source: "DEMO/tb_inv",
            sums: &sums,
            matches: &matches,
            va_sha256: false,
        };
        let p = tpl::build(&setup, std::slice::from_ref(&r), &o).unwrap();
        let t = file(&p.draft, "tpl.yaml");
        assert!(t.contains("models: [{file: samp.va}]"), "{t}");
        let y = file(&p.draft, "toa.yaml");
        assert!(y.contains("{file: samp.va, match: [module samp]}"), "{y}");
    }
    // X1 connects the module in the order of the symbol's pins and without the parameter ADE gives
    // it: a subcircuit around the module; X0 needs none
    let pins = get(ideal, "INV_pins.scs");
    assert!(pins.contains("subckt samp_pins b a\n    I0 (a b) samp td=2p\nends samp_pins\n"), "{pins}");
    assert!(get(ideal, "INV.scs").contains("    X0 (A Y) samp td=1p\n    X1 (Y A) samp_pins\n"));
    let y = get(ideal, "toa.yaml");
    assert!(y.contains("license: MIT AND CC0-1.0\n") && y.contains("- {object: ckt_draft-inv, note:"), "{y}");
    assert!(!y.contains("base:"), "{y}");
    let n = get(ideal, "INV.scs");
    assert!(!n.contains("%block_symbol") && n.contains("X0 (A Y) samp td=1p"), "the interface has the symbol: {n}");
    // rnl-virtuoso wrote the ports in the order of the view: they are in the schematic's
    assert!(n.contains("\nsubckt INV A Y VDD VSS\n    E0"), "{n}");
    if !skip {
        assert!(get(ideal, "README.md").contains("samples of the simulator"));
    }
    if inside {
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names[1].starts_with("ckt_draft-buf2-var-") && r.dut == names[1], "{names:?} {}", r.dut);
        let v = &r.extra[1];
        assert!(get(v, "ckt.yaml").contains("  INV: ckt_draft-inv-schematic-ideal\n"), "{}", get(v, "ckt.yaml"));
        let y = get(v, "toa.yaml");
        assert!(y.contains("title: BUF2 from DEMO, as the test simulates it\n"), "{y}");
        assert!(y.contains("with INV with its view schematic_ideal"), "{y}");
    } else {
        assert_eq!(names.len(), 1, "{names:?}");
        assert_eq!(r.dut, "ckt_draft-inv-schematic-ideal");
    }
    assert!(r.notes.iter().any(|n| n.contains("INV with its view schematic_ideal")), "{:?}", r.notes);
    // the model goes with the circuit of the view, not with the testbench
    assert!(!file(&r.draft, "tb.scs").contains("ahdl_include"), "{}", file(&r.draft, "tb.scs"));
    assert!(!r.draft.files.iter().any(|(f, _)| f.starts_with("veriloga/")));
    let mut drafts = r.extra.clone();
    drafts.push(r.draft.clone());
    // sealing changes the names of drafts in the manifests, not in the text of a README
    for d in &drafts {
        let t = get(d, "README.md");
        assert!(!t.contains("_draft-"), "{}: {t}", d.name);
    }
    library::write(&lib, &drafts).unwrap();
    let found = check::library(&lib).unwrap();
    assert!(found.iter().all(|f| !f.error), "{found:#?}");
    // exported again with these circuits in the library: the same block, the same circuits (the
    // variant in the library is not taken for the block itself)
    let entries = library::scan(&lib);
    let again = tbn::export(&tbn::Shared { entries: &entries, ..sh }, &input).unwrap();
    assert_eq!(again.dut, r.dut);
    let names2: Vec<&str> = again.extra.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names2, names);
}

#[test]
fn reports_to_the_designer_what_was_guessed() {
    let lib = library_with_inv("maestro-report");
    let (_, r) = export(&lib, None, true).unwrap();
    let failed = vec![("DEMO:tb_inv:2".to_string(), "no output of the test could be made a metric".to_string())];
    let md = toa_virtuoso::report::markdown(&toa_virtuoso::report::View {
        source: "DEMO/tb_inv",
        outs: std::slice::from_ref(&r),
        failed: &failed,
        disabled: &[],
        plan: Some("tpl_draft-tb-inv"),
    });
    assert!(md.contains("1 of 2 enabled test(s) exported, in the test plan `tpl_draft-tb-inv`."), "{md}");
    assert!(md.contains("- `DEMO:tb_inv:2`: no output of the test could be made a metric"), "{md}");
    // the outputs left out, the guesses (the unnamed output got an id), the parameters
    assert!(md.contains("/ `bw`: "), "{md}");
    assert!(
        md.contains("| `swing` | `swing` | `peakToPeak(VT(\"/OUT\"))` | `V` | rel 1.0e-3 | unit, tolerance |"),
        "{md}"
    );
    assert!(
        md.contains("**unknown** | rel 1.0e-3 | unit, tolerance | no unit guessed; the name suggests `s` |"),
        "{md}"
    );
    assert!(md.contains("| `output4` |") && md.contains("id, unit, tolerance"), "{md}");
    assert!(md.contains("| `CL` | `5.0e-15` |"), "{md}");
    // the configuration in it reads, and exporting with it leaves nothing to the defaults
    let yaml = md.split("```yaml\n").nth(1).and_then(|t| t.split("```").next()).unwrap();
    toa_core::manifest::parse(yaml.as_bytes()).unwrap_or_else(|e| panic!("{e:?}\n{yaml}"));
    let (_, again) = export(&lib, Some(yaml), false).unwrap();
    assert_eq!(again.metrics.len(), r.metrics.len());
    assert!(again.metrics.iter().all(|m| m.defaults.is_empty()), "{:?}", again.metrics);
    assert!(again.metrics.iter().any(|m| m.id == "output4"));
}

mod common;

#[test]
fn the_readable_names_of_testbenches_and_plans_are_those_toa_seal_writes() {
    let Some(toa) = common::toa_bin() else {
        eprintln!("no toa (set TOA or put toa on PATH): the readable names were not compared with toa seal's");
        return;
    };
    let lib = library_with_inv("maestro-labels-as-toa");
    let (setup, r) = export(&lib, Some(CONFIG), false).unwrap();
    let sums: BTreeMap<String, String> = [("/pdk/models/demo.scs".to_string(), "ab".repeat(32))].into();
    let matches = BTreeMap::new();
    let o = tpl::Options {
        license: "MIT",
        author: None,
        title: None,
        cell: "tb_inv",
        view_tag: None,
        source: "DEMO/tb_inv",
        sums: &sums,
        matches: &matches,
        va_sha256: false,
    };
    let p = tpl::build(&setup, std::slice::from_ref(&r), &o).unwrap();
    library::write(&lib, &[r.draft.clone(), p.draft.clone()]).unwrap();
    let labels = library::labels(&lib).unwrap();
    assert_eq!(labels["tbn_draft-tb-inv-1"].0, "inv/tb-inv-1.g1");
    // the made-up circuit of the fixture uses devices and lists no device definition file, a check
    // of content that has nothing to do with readable names: let it pass
    assert_eq!(common::sealed_labels_agree(&toa, &lib, true), 2);
}

/// Write a minimal `rnl-virtuoso` export of the testbench `tb_inv` into `dir`.
fn write_tb_drawing(dir: &Path, entry_text: &str, extra_defs: &[(&str, &str, &str)]) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    for f in ["eda-symbol.rnl", "eda-style.rnl"] {
        std::fs::copy(fixture().join("../small").join(f), dir.join(f)).unwrap();
    }
    std::fs::write(dir.join("tb_inv.scs"), entry_text).unwrap();
    let mut defs = Vec::new();
    for (cell, file, text) in extra_defs {
        std::fs::write(dir.join(file), text).unwrap();
        defs.push(format!(r#"{{"library": "DEMO", "cell": "{cell}", "subcircuit": "{cell}", "file": "{file}"}}"#));
    }
    let report = format!(
        r#"{{"version": "0.11.0", "format": "spectre", "source": {{"library": "DEMO", "cell": "tb_inv", "view": "schematic"}},
 "entry": "tb_inv.scs", "definitions": [{}]}}"#,
        defs.join(", ")
    );
    std::fs::write(dir.join("export-report.json"), report).unwrap();
}

const TB_INV_DRAWING: &str = "// RNL cell DEMO/tb_inv
// @RNL(type=\"header\") {
//   @VERSION(\"0.4\");
//   @USE-PACKAGE(name=\"rnl-std-all\", version=\"0.4\");
//   @USE-PACKAGE(name=\"eda-symbol\", version=\"0.2\", path=\"eda-symbol.rnl\");
//   @USE-PACKAGE(name=\"eda-style\", version=\"0.2\", path=\"eda-style.rnl\")
// }
V0 (IN 0) vsource type=dc
V1 (VDD 0) vsource dc=0.9 type=dc
C0 (OUT 0) capacitor c=5f
I0 (IN OUT VDD 0) INV
// @RNL(author=\"rnl-virtuoso\") {
//   #\"V0\" @PLACE(0, 0) => @ORIENT(\"R0\");
//   #\"V1\" @PLACE(0, 10) => @ORIENT(\"R0\");
//   #\"C0\" @PLACE(20, 0) => @ORIENT(\"R0\");
//   #\"I0\" @PLACE(10, 0) => @ORIENT(\"R0\");
//   %w0 = &\"IN\" @WIRE(mode=\"straight\") {#\"V0\":1 #\"I0\":1};
//   %w1 = &\"OUT\" @WIRE(mode=\"straight\") {#\"I0\":2 #\"C0\":1};
//   %w2 = &\"VDD\" @WIRE(mode=\"straight\") {#\"V1\":1 #\"I0\":3};
//   %w3 = &\"0\" @WIRE(mode=\"straight\") {#\"V0\":2 #\"I0\":4 #\"C0\":2 #\"V1\":2}
// }
";

#[test]
fn missing_drawing_hints_and_check_note() {
    let lib = library_with_inv("maestro-drawing-hint-none");
    let (_, r_none) = export(&lib, Some(CONFIG), false).unwrap();
    assert!(!r_none.has_drawing);
    assert!(
        r_none.notes.iter().any(|n| n.contains("has no schematic drawing")
            && n.contains("DEMO/tb_inv")
            && n.contains("--drawing tb_inv=<dir>")),
        "{:?}",
        r_none.notes
    );
    let md_none = toa_virtuoso::report::markdown(&toa_virtuoso::report::View {
        source: "DEMO/tb_inv",
        outs: std::slice::from_ref(&r_none),
        failed: &[],
        disabled: &[],
        plan: Some("tpl_draft-tb-inv"),
    });
    assert!(md_none.contains("## Testbenches without a drawing"), "{md_none}");
    assert!(md_none.contains("`DEMO/tb_inv`") && md_none.contains("`--drawing tb_inv=<dir>`"), "{md_none}");
    assert!(md_none.contains("| no |"), "{md_none}");

    library::write(&lib, std::slice::from_ref(&r_none.draft)).unwrap();
    let found_none = check::library(&lib).unwrap();
    assert!(found_none.iter().all(|f| !f.error), "{found_none:#?}");
    let notes_none: Vec<&check::Finding> = found_none.iter().filter(|f| f.level == check::Level::Note).collect();
    assert_eq!(notes_none.len(), 1, "{found_none:#?}");
    assert!(
        notes_none[0].to_string().starts_with("note: tbn_draft-tb-inv-1: tb.scs: no RNL drawing records"),
        "{}",
        notes_none[0]
    );

    // CLI maestro without --drawing exits 0 and prints the missing-drawing hint;
    // CLI check exits 0 and prints the note.
    let lib_cli = library_with_inv("maestro-drawing-hint-cli");
    let cfg_path = lib_cli.parent().unwrap().join("maestro-drawing-hint-cfg.yaml");
    let rep_path = lib_cli.parent().unwrap().join("maestro-drawing-hint-rep.md");
    std::fs::write(&cfg_path, CONFIG).unwrap();
    let bin = env!("CARGO_BIN_EXE_toa-virtuoso");
    let out = std::process::Command::new(bin)
        .args([
            "maestro",
            fixture().join("view").to_str().unwrap(),
            "--netlists",
            fixture().join("netlists").to_str().unwrap(),
            "--into",
            lib_cli.to_str().unwrap(),
            "--license",
            "MIT",
            "--config",
            cfg_path.to_str().unwrap(),
            "--source",
            "DEMO/tb_inv",
            "--report",
            rep_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("has no schematic drawing") && stdout.contains("--drawing tb_inv=<dir>"), "{stdout}");
    let rep = read(&rep_path);
    assert!(rep.contains("## Testbenches without a drawing"), "{rep}");

    let chk = std::process::Command::new(bin).args(["check", lib_cli.to_str().unwrap()]).output().unwrap();
    assert!(chk.status.success(), "stderr: {}", String::from_utf8_lossy(&chk.stderr));
    let chk_out = String::from_utf8_lossy(&chk.stdout);
    assert!(chk_out.contains("note: tbn_draft-tb-inv-view-1: tb.scs: no RNL drawing records"), "{chk_out}");
    assert!(chk_out.contains("0 error(s),") && chk_out.contains("1 note(s)"), "{chk_out}");

    // With --drawing: no missing-drawing hint, no report section, no check note.
    let lib_with = library_with_inv("maestro-drawing-hint-with");
    let draw_dir = lib_with.parent().unwrap().join("maestro-drawing-export");
    write_tb_drawing(&draw_dir, TB_INV_DRAWING, &[]);
    let setup = maestro::read(&fixture().join("view")).unwrap();
    let entries = library::scan(&lib_with);
    let cfg = toa_core::manifest::parse(CONFIG.as_bytes()).unwrap();
    let sh = tbn::Shared {
        setup: &setup,
        entries: &entries,
        cfg: Some(&cfg),
        license: "MIT",
        author: None,
        defaults: false,
        cell: "tb_inv",
        source: "DEMO/tb_inv",
        veriloga: None,
        other_views: None,
        skip_libs: &std::collections::BTreeSet::new(),
        view_tag: None,
    };
    let text = read(&fixture().join("netlists/DEMO_tb_inv_1/input.scs"));
    let r_with =
        tbn::export(&sh, &tbn::TestInput { test: &setup.tests[0], netlist: &text, drawing: Some(&draw_dir) }).unwrap();
    assert!(r_with.has_drawing);
    assert!(!r_with.notes.iter().any(|n| n.contains("has no schematic drawing")), "{:?}", r_with.notes);
    let md_with = toa_virtuoso::report::markdown(&toa_virtuoso::report::View {
        source: "DEMO/tb_inv",
        outs: std::slice::from_ref(&r_with),
        failed: &[],
        disabled: &[],
        plan: Some("tpl_draft-tb-inv"),
    });
    assert!(!md_with.contains("## Testbenches without a drawing"), "{md_with}");
    assert!(md_with.contains("| yes |"), "{md_with}");
    let tb_scs = file(&r_with.draft, "tb.scs");
    assert!(tb_scs.contains("@USE-PACKAGE(name=\"inv-sym\", version=\"0.1\")"), "{tb_scs}");
    assert!(file(&r_with.draft, "toa.yaml").contains("license: MIT AND CC0-1.0\n"));

    library::write(&lib_with, std::slice::from_ref(&r_with.draft)).unwrap();
    let found_with = check::library(&lib_with).unwrap();
    assert!(found_with.iter().all(|f| !f.error), "{found_with:#?}");
    assert!(found_with.iter().all(|f| f.level != check::Level::Note), "{found_with:#?}");
}

#[test]
fn drawing_renames_bus_bit_nets_and_rejects_unmatched_nets() {
    let lib = library_with_inv("maestro-drawing-bus");
    let setup = maestro::read(&fixture().join("view")).unwrap();
    let entries = library::scan(&lib);
    let cfg = toa_core::manifest::parse(CONFIG.as_bytes()).unwrap();
    let sh = tbn::Shared {
        setup: &setup,
        entries: &entries,
        cfg: Some(&cfg),
        license: "MIT",
        author: None,
        defaults: false,
        cell: "tb_inv",
        source: "DEMO/tb_inv",
        veriloga: None,
        other_views: None,
        skip_libs: &std::collections::BTreeSet::new(),
        view_tag: None,
    };
    let ade_text = read(&fixture().join("netlists/DEMO_tb_inv_1/input.scs")).replace(
        "C0 (OUT 0) capacitor c=CL",
        "C0 (OUT 0) capacitor c=CL\nR0 (DOUT_F\\<1\\> 0) resistor r=1k\nR1 (DOUT_F\\<0\\> 0) resistor r=1k",
    );

    // Drawing writes DOUT_F_1 / DOUT_F_0 where ADE wrote DOUT_F\<1\> / DOUT_F\<0\>.
    let draw_dir = lib.parent().unwrap().join("maestro-drawing-bus-export");
    let bus_drawing = TB_INV_DRAWING
        .replace(
            "I0 (IN OUT VDD 0) INV\n",
            "I0 (IN OUT VDD 0) INV\nR0 (DOUT_F_1 0) resistor r=1k\nR1 (DOUT_F_0 0) resistor r=1k\n",
        )
        .replace(
            "//   %w3 = &\"0\" @WIRE(mode=\"straight\") {#\"V0\":2 #\"I0\":4 #\"C0\":2 #\"V1\":2}\n",
            "//   #\"R0\" @PLACE(30, 0) => @ORIENT(\"R0\");\n//   #\"R1\" @PLACE(40, 0) => @ORIENT(\"R0\");\n//   %w3 = &\"0\" @WIRE(mode=\"straight\") {#\"V0\":2 #\"I0\":4 #\"C0\":2 #\"V1\":2 #\"R0\":2 #\"R1\":2};\n//   %w4 = {&\"DOUT_F_1\" &\"DOUT_F_0\"} @WIRE(mode=\"straight\") {#\"R0\":1 #\"R1\":1}\n",
        );
    write_tb_drawing(&draw_dir, &bus_drawing, &[]);
    let r = tbn::export(&sh, &tbn::TestInput { test: &setup.tests[0], netlist: &ade_text, drawing: Some(&draw_dir) })
        .unwrap();
    let tb_scs = file(&r.draft, "tb.scs");
    // The electrical netlist stays untouched.
    assert!(tb_scs.contains("R0 (DOUT_F\\<1\\> 0) resistor r=1k\n"), "{tb_scs}");
    assert!(tb_scs.contains("R1 (DOUT_F\\<0\\> 0) resistor r=1k\n"), "{tb_scs}");
    // The drawing rewrites bus-bit net names to match RNL's unescaped Spectre net names.
    assert!(tb_scs.contains("{&\"DOUT_F<1>\" &\"DOUT_F<0>\"} @WIRE"), "{tb_scs}");
    assert!(!tb_scs.contains("&\"DOUT_F_1\"") && !tb_scs.contains("&\"DOUT_F_0\""), "{tb_scs}");

    // Unmatched nets in the drawing are all reported as an error.
    let bad_dir = lib.parent().unwrap().join("maestro-drawing-bad-nets");
    let bad_drawing = bus_drawing.replace("&\"DOUT_F_1\"", "&\"MISSING_A\"").replace("&\"DOUT_F_0\"", "&\"MISSING_B\"");
    write_tb_drawing(&bad_dir, &bad_drawing, &[]);
    let err = tbn::export(&sh, &tbn::TestInput { test: &setup.tests[0], netlist: &ade_text, drawing: Some(&bad_dir) })
        .unwrap_err();
    assert!(err.contains("net(s) not in the ADE netlist"), "{err}");
    assert!(err.contains("MISSING_A") && err.contains("MISSING_B"), "{err}");
}

#[test]
fn drawing_binds_config_veriloga_symbols_and_remaps_terminals() {
    let lib = library_with_inv("maestro-drawing-va-sym");
    let va_root = lib.parent().unwrap().join("maestro-drawing-va-files");
    let _ = std::fs::remove_dir_all(&va_root);
    let vf = va_root.join("lib/OSC/veriloga/veriloga.va");
    std::fs::create_dir_all(vf.parent().unwrap()).unwrap();
    // Verilog-A port order is (VDD, VSS, EN, CLK), different from the schematic (CLK, EN, VDD, VSS).
    std::fs::write(
        &vf,
        "`include \"disciplines.vams\"\nmodule OSC(VDD, VSS, EN, CLK);\ninout VDD, VSS, EN, CLK;\nelectrical VDD, VSS, EN, CLK;\nendmodule\n",
    )
    .unwrap();

    let osc_scs = "// RNL cell DEMO/OSC
// @RNL(type=\"header\") {
//   @VERSION(\"0.4\");
//   @USE-PACKAGE(name=\"rnl-std-all\", version=\"0.4\")
// }
subckt OSC CLK EN VDD VSS
    R0 (CLK VSS) resistor r=1k
// @RNL(author=\"rnl-virtuoso\") {
//   %block_symbol = @DEFINE-SYMBOL(box=[-2, -2, 2, 2]) {
//     @LINE {(-2, -2) (2, -2) (2, 2) (-2, 2) (-2, -2)};
//     (2, 1) @PIN(terminal=\"CLK\");
//     (-2, 1) @PIN(terminal=\"EN\");
//     (0, 2) @PIN(terminal=\"VDD\");
//     (0, -2) @PIN(terminal=\"VSS\")
//   };
//   # @SET-SYMBOL %block_symbol
// }
ends OSC
";
    let tb_drawing = TB_INV_DRAWING
        .replace("I0 (IN OUT VDD 0) INV\n", "I0 (IN OUT VDD 0) INV\nI_OSC (IN OUT VDD 0) OSC\n")
        .replace(
            "//   %w3 = &\"0\" @WIRE(mode=\"straight\") {#\"V0\":2 #\"I0\":4 #\"C0\":2 #\"V1\":2}\n",
            "//   #\"I_OSC\" @PLACE(30, 0) => @ORIENT(\"R0\");\n//   %w3 = &\"0\" @WIRE(mode=\"straight\") {#\"V0\":2 #\"I0\":4 #\"C0\":2 #\"V1\":2 #\"I_OSC\":4};\n//   %w4 = &\"IN\" @WIRE(mode=\"straight\") {#\"I_OSC\":1};\n//   %w5 = &\"OUT\" @WIRE(mode=\"straight\") {#\"I_OSC\":2};\n//   %w6 = &\"VDD\" @WIRE(mode=\"straight\") {#\"I_OSC\":3}\n",
        );
    let draw_dir = lib.parent().unwrap().join("maestro-drawing-va-export");
    write_tb_drawing(&draw_dir, &tb_drawing, &[("OSC", "OSC.scs", osc_scs)]);

    // In ADE, I_OSC is bound to Verilog-A OSC with port order (VDD, VSS, EN, CLK) -> (VDD 0 OUT IN).
    let ade_text = read(&fixture().join("netlists/DEMO_tb_inv_1/input.scs"))
        .replace("I0 (IN OUT VDD 0) INV", "I0 (IN OUT VDD 0) INV\nI_OSC (VDD 0 OUT IN) OSC")
        + "ahdl_include \"/lib/OSC/veriloga/veriloga.va\"\n";

    let setup = maestro::read(&fixture().join("view")).unwrap();
    let entries = library::scan(&lib);
    let cfg = toa_core::manifest::parse(CONFIG.as_bytes()).unwrap();
    let sh = tbn::Shared {
        setup: &setup,
        entries: &entries,
        cfg: Some(&cfg),
        license: "MIT",
        author: None,
        defaults: false,
        cell: "tb_inv",
        source: "DEMO/tb_inv",
        veriloga: Some(&va_root),
        other_views: None,
        skip_libs: &std::collections::BTreeSet::new(),
        view_tag: None,
    };
    let r = tbn::export(&sh, &tbn::TestInput { test: &setup.tests[0], netlist: &ade_text, drawing: Some(&draw_dir) })
        .unwrap();
    let tb_scs = file(&r.draft, "tb.scs");
    assert!(tb_scs.contains("%tb_symbol_0 = @DEFINE-SYMBOL(box=[-2, -2, 2, 2])"), "{tb_scs}");
    assert!(
        tb_scs.contains("#\"I_OSC\" @SET-SYMBOL(terminals=[\"VDD\", \"VSS\", \"EN\", \"CLK\"]) %tb_symbol_0;"),
        "{tb_scs}"
    );
    // Schematic terminals 1:CLK->4, 2:EN->3, 3:VDD->1, 4:VSS->2.
    assert!(
        tb_scs
            .contains("%w3 = &\"0\" @WIRE(mode=\"straight\") {#\"V0\":2 #\"I0\":4 #\"C0\":2 #\"V1\":2 #\"I_OSC\":2};"),
        "{tb_scs}"
    );
    assert!(tb_scs.contains("%w4 = &\"IN\" @WIRE(mode=\"straight\") {#\"I_OSC\":4};"), "{tb_scs}");
    assert!(tb_scs.contains("%w5 = &\"OUT\" @WIRE(mode=\"straight\") {#\"I_OSC\":3};"), "{tb_scs}");
    assert!(tb_scs.contains("%w6 = &\"VDD\" @WIRE(mode=\"straight\") {#\"I_OSC\":1}"), "{tb_scs}");

    library::write(&lib, std::slice::from_ref(&r.draft)).unwrap();
    let found = check::library(&lib).unwrap();
    assert!(found.iter().all(|f| !f.error && f.level != check::Level::Note), "{found:#?}");
}
