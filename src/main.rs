//! `toa-virtuoso`: turn Virtuoso designs into TOA 0.2 drafts.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use toa_virtuoso::{check, config, convert, export, library, maestro, names, next, tbn, tpl, VERSION};

const USAGE: &str = "usage:
  toa-virtuoso convert EXPORT_DIR --into LIBRARY --license EXPR [options]
      turn an export of rnl-virtuoso 0.10 or later (Spectre, one file per cell) into TOA 0.2
      drafts: an interface (ifc) and a circuit (ckt) for every cell with ports, written side by
      side at the root of LIBRARY, a git repository
  toa-virtuoso convert DIR --netlists --source NAME --into LIBRARY --license EXPR [options]
      the same from a directory of Spectre netlists with RNL 0.4 drawings, one subcircuit each,
      read without a report of rnl-virtuoso; NAME stands for the source library
  toa-virtuoso maestro VIEW_DIR --netlists DIR --into LIBRARY --license EXPR [options]
      export a Maestro view (maestro.sdb, active.state; migrate an ADE XL view with
      maeMigrateADEXLToMaestro first): a testbench (tbn) for each enabled test and one test plan
      (tpl). DIR holds the netlist ADE writes for each test (maeCreateNetlistForCorner),
      DIR/<test>/input.scs or DIR/<test>/netlist/input.scs. The circuits measured must be in
      LIBRARY already, as drafts or objects
  toa-virtuoso next LIBRARY [--dry-run]
      after exporting again into a library of sealed objects: each draft whose files are those of
      the newest object of its type and title is removed and its name written as that object;
      each other draft with such an object becomes its next generation (base, and the readable
      name of that generation); drafts with no such object stay new. Run before lib
  toa-virtuoso lib LIBRARY --name NAME --title TEXT --license EXPR [--author TEXT] [--dry-run]
      a frozen library (lib) of the drafts of LIBRARY and of its objects that no draft or object
      follows (base), with their readable names; the next generation of a sealed frozen library
      of the same title
  toa-virtuoso check LIBRARY
      check the drafts and objects of a library against TOA 0.2, as sealing would
  toa-virtuoso --version | --help

options of convert:
  --init                  make LIBRARY a new library first when it is not one
  --license EXPR          the licence of the design, an SPDX expression; circuits add the
                          CC0-1.0 of the symbol packages they carry
  --license-file FILE     the text of a LicenseRef- licence, put into every object
  --process NAME          the name of the process, shown with the circuits (13.2)
  --author TEXT           a credit written into every object
  --ckt-name LIB=NAME     the short name of the circuits of a source library in their readable
                          names (default: from the library's name)
  --names FILE            module names, titles and descriptions of interfaces, by LIBRARY/CELL
  --devices FILE          the device table: @DEVICE lines and terminals for the models it matches
  --skip-lib LIB          a library not exported (a PDK, standard cells, a vendor's Verilog-A
                          library: the user's choice): its cells are devices, in the device
                          definition file, never objects; may be given more than once, and the
                          device table may list them (skip-libs). --external-lib is its old name
  --standard-cells FILE   cells that are standard cells, one name a line: for an export of
                          rnl-virtuoso 0.10 without foreign cells (--external=false), whose
                          report does not name their library; from 0.11.0 the report's
                          masters do, and this is not used
  --device-file FILE      the device definition file circuits with devices depend on (13.1);
                          with --write-device-file, written there by this tool from the devices
                          used and the device table, else one of the user's that is read
  --write-device-file     write the device definition file (see above)
  --device-match TEXT     a string the device definition file must hold (match, 3.3.1); may be
                          given more than once
  --no-sha256             leave the SHA-256 of the device definition file out
  --allow-partial         convert what can be when rnl-virtuoso could not export some cells
  --netlists, --source NAME   read a directory of netlists (see above)
  --package-license FILE=EXPR the licence of an RNL package file other than eda-symbol and
                          eda-style; may be given more than once
  --trim-package FILE     every circuit carries only the part of this package file that it uses
  --dry-run               say what would be written, and write nothing

options of maestro:
  --config FILE           units, tolerances and descriptions of metrics, probes, units of
                          parameters, the simulator's version and flags (TOA YAML; README.md)
  --defaults              fill in what the configuration does not give: a unit guessed from the
                          expression (else 'unknown') and a tolerance of 0.1 %, said so in the
                          metric's description
  --drawing CELL=DIR      an export of the testbench cell CELL by rnl-virtuoso, for its drawing
  --model-sums FILE       SHA-256 of model files, as sha256sum writes them (hash, two spaces,
                          the path Maestro has)
  --model-match NAME=TEXT a string the model file NAME must hold; may be given more than once
  --veriloga DIR          where the Verilog-A files the netlists include are, by their absolute
                          paths (/a/b.va is DIR/a/b.va); the testbench carries them
  --other-views DIR       exports by rnl-virtuoso of other schematic views that tests simulate
                          in place of schematics, such as schematic_ideal: the view V of the
                          cell C is DIR/V/C (export it with --view V --hierarchy=false)
  --skip-lib LIB          a library not exported (as for convert): its Verilog-A modules that the
                          circuits of other views instantiate are devices, its Verilog-A files
                          models of the test plan (match; their SHA-256 with --va-sha256, not for
                          a public library); the configuration may list them (skip-libs)
  --device-dir DIR        where the device definition files of those libraries are written,
                          <library>-devices.scs; a file there already keeps its devices
  --report FILE           a report for the designer of the view (Markdown): the tests exported
                          and not, the outputs left out, the units and tolerances guessed and
                          a configuration to fill in; written also with --dry-run
  --source LIB/CELL       the library and cell of the view (default: from VIEW_DIR)
  --title TEXT            the title of the test plan
  --author TEXT, --init, --dry-run   as for convert
exit codes: 0 done, 1 problems found, 2 usage error";

fn usage(msg: &str) -> ExitCode {
    eprintln!("toa-virtuoso: {msg}\n{USAGE}");
    ExitCode::from(2)
}

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("toa-virtuoso: {msg}");
    ExitCode::from(1)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("--help") | Some("-h") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some("--version") => {
            println!("toa-virtuoso {VERSION}");
            ExitCode::SUCCESS
        }
        Some("convert") => run_convert(&args[1..]),
        Some("maestro") => run_maestro(&args[1..]),
        Some("lib") => run_lib(&args[1..]),
        Some("next") => run_next(&args[1..]),
        Some("check") => match args.get(1..) {
            Some([dir]) => run_check(PathBuf::from(dir)),
            _ => usage("check takes one library directory"),
        },
        Some(other) => usage(&format!("unknown command '{other}'")),
    }
}

/// Options: `--name value` pairs and flags, in the order given, and the one positional argument.
struct Args {
    positional: Option<String>,
    pairs: Vec<(String, String)>,
    flags: BTreeSet<String>,
}

fn parse_args(args: &[String], flags: &[&str], valued: &[&str]) -> Result<Args, String> {
    let mut out = Args { positional: None, pairs: Vec::new(), flags: BTreeSet::new() };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if flags.contains(&a.as_str()) {
            out.flags.insert(a.clone());
        } else if valued.contains(&a.as_str()) {
            let v = it.next().ok_or(format!("{a} needs a value"))?;
            out.pairs.push((a.clone(), v.clone()));
        } else if a.starts_with('-') {
            return Err(format!("unknown option {a}"));
        } else if out.positional.is_none() {
            out.positional = Some(a.clone());
        } else {
            return Err(format!("one directory only, not also '{a}'"));
        }
    }
    Ok(out)
}

impl Args {
    fn one(&self, k: &str) -> Option<String> {
        self.pairs.iter().rev().find(|(a, _)| a == k).map(|(_, v)| v.clone())
    }
    fn all(&self, k: &str) -> Vec<String> {
        self.pairs.iter().filter(|(a, _)| a == k).map(|(_, v)| v.clone()).collect()
    }
    fn flag(&self, k: &str) -> bool {
        self.flags.contains(k)
    }
}

fn run_convert(args: &[String]) -> ExitCode {
    let a = match parse_args(
        args,
        &["--init", "--dry-run", "--allow-partial", "--netlists", "--write-device-file", "--no-sha256"],
        &[
            "--into",
            "--source",
            "--trim-package",
            "--package-license",
            "--license",
            "--license-file",
            "--process",
            "--author",
            "--ckt-name",
            "--names",
            "--devices",
            "--external-lib",
            "--skip-lib",
            "--device-file",
            "--device-match",
            "--standard-cells",
        ],
    ) {
        Ok(a) => a,
        Err(e) => return usage(&e),
    };
    let (Some(dir), Some(into)) = (a.positional.clone(), a.one("--into")) else {
        return usage("convert needs an export directory and --into");
    };
    let Some(license) = a.one("--license") else {
        return usage("--license must be given: the licence of the design is not guessed");
    };
    let mut opts = convert::Options { license, allow_partial: a.flag("--allow-partial"), ..Default::default() };
    let r: Result<(), String> = (|| {
        opts.trim_packages = a.all("--trim-package").into_iter().collect();
        for v in a.all("--package-license") {
            let (f, l) = v.split_once('=').ok_or("--package-license takes FILE=EXPR")?;
            toa_core::spdx::parse(l).map_err(|e| format!("--package-license {f}: {e}"))?;
            opts.package_licenses.insert(f.to_string(), l.to_string());
        }
        for v in a.all("--ckt-name") {
            let (l, n) = v.split_once('=').ok_or("--ckt-name takes LIB=NAME")?;
            opts.ckt_names.insert(l.to_string(), n.to_string());
        }
        opts.license_file = a.one("--license-file").map(PathBuf::from);
        opts.process = a.one("--process");
        opts.author = a.one("--author");
        if let Some(n) = a.one("--names") {
            opts.names = config::names(Path::new(&n))?;
        }
        if let Some(d) = a.one("--devices") {
            opts.devices = config::devices(Path::new(&d))?;
        }
        // --external-lib is the older name of --skip-lib
        opts.skip_libs = a.all("--skip-lib").into_iter().chain(a.all("--external-lib")).collect();
        if let Some(d) = a.one("--devices") {
            opts.skip_libs.extend(config::skip_libs(Path::new(&d))?);
        }
        if let Some(f) = a.one("--standard-cells") {
            let t = std::fs::read_to_string(&f).map_err(|e| format!("{f}: {e}"))?;
            opts.standard_cells =
                t.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect();
        }
        if let Some(f) = a.one("--device-file") {
            opts.device_file = Some(convert::DeviceFile {
                path: PathBuf::from(f),
                write: a.flag("--write-device-file"),
                matches: a.all("--device-match"),
                no_sha256: a.flag("--no-sha256"),
            });
        } else if a.flag("--write-device-file") {
            return Err("--write-device-file needs --device-file FILE".into());
        }
        Ok(())
    })();
    if let Err(e) = r {
        return usage(&e);
    }
    let dir = PathBuf::from(dir);
    let into = PathBuf::from(into);
    let read = if a.flag("--netlists") {
        match a.one("--source") {
            Some(s) => export::read_netlists(&dir, &s),
            None => return usage("--netlists needs --source NAME"),
        }
    } else {
        export::read(&dir)
    };
    let ex = match read {
        Ok(e) => e,
        Err(e) => return fail(e),
    };
    let plan = match convert::plan(&ex, &opts) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    for s in &plan.skipped {
        eprintln!("skipped {}: {}", s.cell, s.reason);
    }
    for m in &plan.messages {
        eprintln!("note: {m}");
    }
    let count = |p: &str| plan.drafts.iter().filter(|d| d.prefix == p).count();
    let what = format!("{} interface(s) and {} circuit(s)", count("ifc"), count("ckt"));
    if a.flag("--dry-run") {
        for d in &plan.drafts {
            println!("{}/  ({})", d.name, d.label);
        }
        if let Some((p, _)) = &plan.device_file {
            println!("device definition file {}", p.display());
        }
        println!("would write {what} into {}", into.display());
        return ExitCode::SUCCESS;
    }
    if a.flag("--init") {
        if let Err(e) = library::init(&into, &plan.title) {
            return fail(e);
        }
    }
    if let Some((p, b)) = &plan.device_file {
        if p.exists() && std::fs::read(p).ok().as_ref() != Some(b) {
            return fail(format!("{} exists with other content; nothing was written", p.display()));
        }
        if let Err(e) = std::fs::write(p, b) {
            return fail(format!("{}: {e}", p.display()));
        }
        println!("wrote the device definition file {}", p.display());
    }
    if let Err(e) = library::write(&into, &plan.drafts) {
        return fail(e);
    }
    println!("wrote {what} into {}", into.display());
    println!("next: toa-virtuoso check {}", into.display());
    ExitCode::SUCCESS
}

fn run_maestro(args: &[String]) -> ExitCode {
    let a = match parse_args(
        args,
        &["--init", "--dry-run", "--defaults", "--va-sha256"],
        &[
            "--netlists",
            "--into",
            "--license",
            "--config",
            "--drawing",
            "--model-sums",
            "--model-match",
            "--source",
            "--title",
            "--author",
            "--veriloga",
            "--other-views",
            "--report",
            "--skip-lib",
            "--device-dir",
        ],
    ) {
        Ok(a) => a,
        Err(e) => return usage(&e),
    };
    let (Some(view), Some(nets), Some(into), Some(license)) =
        (a.positional.clone(), a.one("--netlists"), a.one("--into"), a.one("--license"))
    else {
        return usage("maestro needs VIEW_DIR, --netlists, --into and --license");
    };
    if let Err(e) = toa_core::spdx::parse(&license) {
        return usage(&format!("--license: {e}"));
    }
    let view = PathBuf::from(view);
    let into = PathBuf::from(into);
    let source = a.one("--source").unwrap_or_else(|| {
        let abs = std::fs::canonicalize(&view).unwrap_or(view.clone());
        let cell =
            abs.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let lib = abs
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        format!("{lib}/{cell}")
    });
    let cell = source.rsplit('/').next().unwrap_or(&source).to_string();
    // a cell may have several Maestro views, such as maestro_noise beside maestro: the names of
    // the drafts of another than maestro carry its name (noise), and descriptions say the view
    let view_name = view.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let view_tag = (!view_name.is_empty() && view_name != "maestro")
        .then(|| names::mapped(view_name.strip_prefix("maestro_").unwrap_or(&view_name)));
    let source = if view_tag.is_some() { format!("{source}/{view_name}") } else { source };
    let setup = match maestro::read(&view) {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    let cfg = match a.one("--config").map(|c| library::read_yaml(Path::new(&c))).transpose() {
        Ok(c) => c,
        Err(e) => return fail(e),
    };
    let mut drawings: BTreeMap<String, PathBuf> = BTreeMap::new();
    for d in a.all("--drawing") {
        let Some((c, p)) = d.split_once('=') else { return usage("--drawing takes CELL=DIR") };
        drawings.insert(c.to_string(), PathBuf::from(p));
    }
    let mut sums: BTreeMap<String, String> = BTreeMap::new();
    if let Some(f) = a.one("--model-sums") {
        match std::fs::read_to_string(&f) {
            Ok(t) => {
                for l in t.lines() {
                    if let Some((h, p)) = l.split_once("  ") {
                        sums.insert(p.trim_start_matches('*').to_string(), h.to_string());
                    }
                }
            }
            Err(e) => return fail(format!("{f}: {e}")),
        }
    }
    let mut matches: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for m in a.all("--model-match") {
        let Some((n, t)) = m.split_once('=') else { return usage("--model-match takes NAME=TEXT") };
        matches.entry(n.to_string()).or_default().push(t.to_string());
    }
    if a.flag("--init") && !a.flag("--dry-run") {
        if let Err(e) = library::init(&into, &format!("Virtuoso export of {source}")) {
            return fail(e);
        }
    }
    let entries = library::scan(&into);
    let author = a.one("--author");
    let va_root = a.one("--veriloga").map(PathBuf::from);
    let views_root = a.one("--other-views").map(PathBuf::from);
    let mut skip_libs: BTreeSet<String> = a.all("--skip-lib").into_iter().collect();
    if let Some(c) = a.one("--config") {
        match config::skip_libs(Path::new(&c)) {
            Ok(l) => skip_libs.extend(l),
            Err(e) => return fail(e),
        }
    }
    let sh = tbn::Shared {
        setup: &setup,
        entries: &entries,
        cfg: cfg.as_ref(),
        license: &license,
        author: author.as_deref(),
        defaults: a.flag("--defaults"),
        cell: &cell,
        source: &source,
        veriloga: va_root.as_deref(),
        other_views: views_root.as_deref(),
        view_tag: view_tag.as_deref(),
        skip_libs: &skip_libs,
    };
    let mut outs = Vec::new();
    let mut failed = Vec::new();
    for t in setup.tests.iter().filter(|t| t.enabled) {
        let Some(path) = tbn::netlist_of(Path::new(&nets), &t.name) else {
            failed.push((t.name.clone(), "no netlist for it in the netlists directory".to_string()));
            continue;
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                failed.push((t.name.clone(), format!("{}: {e}", path.display())));
                continue;
            }
        };
        let input = tbn::TestInput { test: t, netlist: &text, drawing: drawings.get(&t.cell).map(PathBuf::as_path) };
        match tbn::export(&sh, &input) {
            Ok(o) => outs.push(o),
            Err(e) => failed.push((t.name.clone(), e)),
        }
    }
    for t in setup.tests.iter().filter(|t| !t.enabled) {
        println!("test {}: disabled in the view; not exported", t.name);
    }
    for (t, why) in &failed {
        eprintln!("test {t}: not exported: {why}");
    }
    for o in &outs {
        println!(
            "test {}: testbench {} ({}), the block {} ({}) is {}",
            o.test, o.draft.name, o.draft.label, o.dut_instance, o.socket, o.dut
        );
        for m in &o.metrics {
            let req = match m.requirement {
                Some((lo, hi)) => {
                    let n = |x: Option<f64>| x.map(toa_virtuoso::yaml::number_text).unwrap_or_default();
                    format!(", requirement [{}, {}]", n(lo), n(hi))
                }
                None => String::new(),
            };
            println!("  metric {} [{}], better {}{req}: {}", m.id, m.unit, m.better, m.expression.replace('\n', " "));
        }
        for (out, why) in &o.skipped {
            println!("  left out {out}: {why}");
        }
        for (p, n) in &o.probes {
            println!("  probe {p}: the net {n}");
        }
        for n in &o.notes {
            println!("  note: {n}");
        }
    }
    let disabled: Vec<String> = setup.tests.iter().filter(|t| !t.enabled).map(|t| t.name.clone()).collect();
    let report = |plan: Option<&str>| -> Result<(), String> {
        let Some(f) = a.one("--report") else { return Ok(()) };
        let text = toa_virtuoso::report::markdown(&toa_virtuoso::report::View {
            source: &source,
            outs: &outs,
            failed: &failed,
            disabled: &disabled,
            plan,
        });
        std::fs::write(&f, text).map_err(|e| format!("{f}: {e}"))?;
        println!("wrote the report {f}");
        Ok(())
    };
    if outs.is_empty() {
        if let Err(e) = report(None) {
            return fail(e);
        }
        return fail("no test of the view could be exported");
    }
    let topts = tpl::Options {
        license: &license,
        author: author.as_deref(),
        title: a.one("--title"),
        cell: &cell,
        view_tag: view_tag.as_deref(),
        source: &source,
        sums: &sums,
        matches: &matches,
        va_sha256: a.flag("--va-sha256"),
    };
    let plan = match tpl::build(&setup, &outs, &topts) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    if let Err(e) = report(Some(&plan.draft.name)) {
        return fail(e);
    }
    println!(
        "test plan {} ({}): {} test row(s), {} config(s)",
        plan.draft.name, plan.draft.label, plan.tests, plan.configs
    );
    for n in &plan.notes {
        println!("  note: {n}");
    }
    // the circuits of Verilog-A models and their variants: once each, and not again when the
    // library has them already (another view or an earlier run made them)
    let mut drafts: Vec<library::Draft> = Vec::new();
    for o in &outs {
        for d in &o.extra {
            if drafts.iter().any(|x| x.name == d.name) {
                continue;
            }
            if entries.iter().any(|e| e.name == d.name) {
                println!("  {} is in the library already: kept as it is", d.name);
                continue;
            }
            println!("circuit {} ({})", d.name, d.label);
            drafts.push(d.clone());
        }
    }
    // the device definition files of the libraries not exported: an empty subcircuit for each
    // module the circuits instantiate, added to what a file has already
    let mut devices: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
    for o in &outs {
        for (lib, m, ports) in &o.devices {
            devices.entry(lib.clone()).or_default().insert(m.clone(), ports.clone());
        }
    }
    let mut device_files: Vec<(PathBuf, String)> = Vec::new();
    if !devices.is_empty() {
        let Some(dir) = a.one("--device-dir") else {
            let libs: Vec<&String> = devices.keys().collect();
            return fail(format!(
                "circuits instantiate cells of libraries not exported ({}); give --device-dir for their device definition files",
                libs.iter().map(|l| l.as_str()).collect::<Vec<_>>().join(", ")
            ));
        };
        for (lib, ms) in &devices {
            let path = Path::new(&dir).join(tbn::device_file_name(lib));
            let old = std::fs::read_to_string(&path).unwrap_or_default();
            let mut text = if old.is_empty() {
                format!(
                    "// Devices of {lib}, a library not exported: an empty subcircuit for each, with the ports of its\n\
                     // Verilog-A module, to check netlists against. Written by toa-virtuoso. Not for simulation.\n\
                     simulator lang=spectre\n"
                )
            } else {
                old.clone()
            };
            let mut added = 0;
            for (m, ports) in ms {
                if !text.contains(&format!("subckt {m} (")) {
                    text.push_str(&format!("subckt {m} ({})\nends {m}\n", ports.join(" ")));
                    added += 1;
                }
            }
            if text != old {
                println!("device definition file {} ({lib}): {added} device(s) added", path.display());
                device_files.push((path, text));
            }
        }
    }
    drafts.extend(outs.into_iter().map(|o| o.draft));
    drafts.push(plan.draft);
    if a.flag("--dry-run") {
        println!("would write {} draft(s) into {}", drafts.len(), into.display());
        return ExitCode::SUCCESS;
    }
    for (p, t) in &device_files {
        if let Err(e) = std::fs::write(p, t) {
            return fail(format!("{}: {e}", p.display()));
        }
    }
    if let Err(e) = library::write(&into, &drafts) {
        return fail(e);
    }
    println!("wrote {} draft(s) into {}", drafts.len(), into.display());
    if failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn run_lib(args: &[String]) -> ExitCode {
    let a = match parse_args(args, &["--dry-run"], &["--name", "--title", "--license", "--author"]) {
        Ok(a) => a,
        Err(e) => return usage(&e),
    };
    let (Some(dir), Some(name), Some(title), Some(license)) =
        (a.positional.clone(), a.one("--name"), a.one("--title"), a.one("--license"))
    else {
        return usage("lib needs LIBRARY, --name, --title and --license");
    };
    let dir = PathBuf::from(dir);
    let about = format!("A frozen library of the drafts and objects of this library, made by toa-virtuoso {VERSION}.");
    let d = match library::frozen(&dir, &name, &title, &license, a.one("--author").as_deref(), &about) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };
    let n =
        toa_virtuoso::library::column(toa_core::manifest::parse(&d.files[0].1).ok().as_ref(), "dependencies", "toa")
            .len();
    if a.flag("--dry-run") {
        println!("would write {} with {n} member(s)", d.name);
        return ExitCode::SUCCESS;
    }
    if let Err(e) = library::write(&dir, std::slice::from_ref(&d)) {
        return fail(e);
    }
    println!("wrote {} with {n} member(s)", d.name);
    ExitCode::SUCCESS
}

fn run_next(args: &[String]) -> ExitCode {
    let a = match parse_args(args, &["--dry-run"], &[]) {
        Ok(a) => a,
        Err(e) => return usage(&e),
    };
    let Some(dir) = a.positional.clone() else {
        return usage("next needs LIBRARY");
    };
    let dir = PathBuf::from(dir);
    if let Err(e) = library::check_writable(&dir) {
        return fail(e);
    }
    let plan = match next::plan(&dir) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    let mut counts = [0usize; 4];
    for (d, x) in &plan {
        let (i, what) = match x {
            next::Decision::Unchanged(o) => (0, format!("unchanged: {o}")),
            next::Decision::Next(o, g) => (1, format!("generation {g}, base {o}")),
            next::Decision::New => (2, "new".to_string()),
            next::Decision::HasBase => (3, "has base already".to_string()),
        };
        counts[i] += 1;
        println!("{d}: {what}");
    }
    let verb = if a.flag("--dry-run") { "would be" } else { "are" };
    println!(
        "{} draft(s): {} unchanged {verb} removed, {} {verb} next generations, {} new, {} had base already",
        plan.len(),
        counts[0],
        counts[1],
        counts[2],
        counts[3]
    );
    if a.flag("--dry-run") {
        return ExitCode::SUCCESS;
    }
    match next::apply(&dir, &plan) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(e),
    }
}

fn run_check(dir: PathBuf) -> ExitCode {
    match check::library(&dir) {
        Err(e) => fail(e),
        Ok(found) => {
            let errors = found.iter().filter(|f| f.level == check::Level::Error).count();
            let warnings = found.iter().filter(|f| f.level == check::Level::Warning).count();
            let notes = found.iter().filter(|f| f.level == check::Level::Note).count();
            let mut by_object: BTreeMap<&str, usize> = BTreeMap::new();
            for f in &found {
                println!("{f}");
                *by_object.entry(&f.object).or_default() += 1;
            }
            let n = library::scan(&dir).len();
            if notes > 0 {
                println!(
                    "{errors} error(s), {warnings} warning(s), {notes} note(s) in {} of {n} draft(s) and object(s)",
                    by_object.len()
                );
            } else {
                println!(
                    "{errors} error(s), {warnings} warning(s) in {} of {n} draft(s) and object(s)",
                    by_object.len()
                );
            }
            ExitCode::from(if errors > 0 { 1 } else { 0 })
        }
    }
}
