//! From an export of rnl-virtuoso to TOA 0.2 drafts: an interface (`ifc`, chapter 12) and a
//! circuit (`ckt`, chapter 13) for every cell with ports.
//!
//! Two passes. The first reads and checks every cell; a cell that fails takes the cells above
//! it along, since a circuit cannot leave a subcircuit out of `uses`. The second builds the
//! drafts of the cells left.
//!
//! Devices of the process are not objects. A circuit that instantiates them lists a device
//! definition file in `dependencies.file` (13.1): a file of the user's, or one this tool writes
//! from the device table, with an empty subcircuit for each device (`--device-file`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::config::{CellNames, Device};
use crate::export::{Definition, Export, Kind, Mode};
use crate::library::Draft;
use crate::names;
use crate::rnl::{self, OwnSymbol};
use crate::spectre;
use crate::yaml::{self, Y};

/// The largest netlist read.
pub const MAX_FILE: usize = 64 * 1024 * 1024;

/// Package files whose licence is known: those rnl-virtuoso writes. Others need theirs given
/// (`--package-license`).
const PACKAGES: [(&str, &str); 2] = [("eda-symbol.rnl", "CC0-1.0"), ("eda-style.rnl", "CC0-1.0")];

/// The licence of a package file a circuit carries, when it is known or given.
fn package_license<'a>(name: &str, opts: &'a Options) -> Option<&'a str> {
    match PACKAGES.iter().find(|(n, _)| *n == name) {
        Some((_, l)) => Some(l),
        None => opts.package_licenses.get(name).map(String::as_str),
    }
}

/// A device definition file: what circuits with devices of the process depend on (13.1).
#[derive(Debug, Clone, Default)]
pub struct DeviceFile {
    /// Where it is, or is to be written.
    pub path: PathBuf,
    /// Write it from the device table, rather than read one the user has.
    pub write: bool,
    /// Strings that must be in it (`match`, 3.3.1).
    pub matches: Vec<String>,
    /// Leave out its SHA-256, when its exact bytes may not be made public.
    pub no_sha256: bool,
}

/// What the user gives.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The licence of the design, an SPDX expression.
    pub license: String,
    /// The full text of a `LicenseRef-` licence.
    pub license_file: Option<PathBuf>,
    /// The name of the process, for display only (13.2).
    pub process: Option<String>,
    pub author: Option<String>,
    /// Source library to the short name of its circuits in readable names.
    pub ckt_names: BTreeMap<String, String>,
    /// `LIBRARY/CELL` to names, titles and descriptions.
    pub names: BTreeMap<String, CellNames>,
    pub devices: Vec<Device>,
    /// Libraries not exported (the user's choice, such as a PDK, standard cells or a vendor's
    /// Verilog-A library): their cells are devices, never objects. A circuit that instantiates
    /// them depends on the device definition file, where each is an empty subcircuit.
    pub skip_libs: BTreeSet<String>,
    /// Cells that are standard cells, by name: for an export without foreign cells, whose
    /// report does not say which library an instance's master is from.
    pub standard_cells: BTreeSet<String>,
    pub allow_partial: bool,
    /// Package file name to its licence, for packages other than eda-symbol and eda-style.
    pub package_licenses: BTreeMap<String, String>,
    /// Package files that every circuit carries only the part of that it uses, under a name of
    /// its own (`<package>/<subcircuit>`).
    pub trim_packages: BTreeSet<String>,
    pub device_file: Option<DeviceFile>,
}

/// The cells that were not turned into objects, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Skipped {
    pub cell: String,
    pub reason: String,
}

/// What converting gives: the drafts, what was left out, and what to tell the user.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub drafts: Vec<Draft>,
    pub skipped: Vec<Skipped>,
    pub messages: Vec<String>,
    /// The device definition file to write, when the tool makes one: path and bytes.
    pub device_file: Option<(PathBuf, Vec<u8>)>,
    /// A title for a new library.
    pub title: String,
}

/// A cell after the first pass.
struct Cell {
    key: String,
    def: Definition,
    view: Option<String>,
    original: String,
    /// The netlist lines with the block symbol taken out.
    lines: Vec<String>,
    sub: spectre::Subckt,
    symbol: Option<OwnSymbol>,
    /// Package files of the header: basename and bytes.
    packages: Vec<(String, Vec<u8>)>,
    /// The pins of the interface: a name and a width (a bus is one pin over consecutive ports).
    pins: Vec<(String, usize)>,
    /// What to tell the user about this cell.
    notes: Vec<String>,
    module: String,
    ckt_name: String,
    names: CellNames,
    /// The `global` statements of the outermost level: left out (`global 0`) or kept.
    globals: spectre::Globals,
}

fn basename(p: &str) -> &str {
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

/// `a/b` joined with `../c`, staying inside the export: `a/c`.
fn join_inside(dir: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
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

pub fn license_with_packages(design: &str, carried: &[&str]) -> String {
    let mut extra: Vec<&str> = carried.iter().copied().filter(|l| *l != design).collect();
    extra.sort_unstable();
    extra.dedup();
    if extra.is_empty() {
        return design.to_string();
    }
    let design =
        if design.contains(" OR ") || design.contains(" WITH ") { format!("({design})") } else { design.to_string() };
    format!("{design} AND {}", extra.join(" AND "))
}

/// `LSB_5`, `LSB\<5\>` and `LSB<5>` are bit 5 of `LSB`.
fn bus_member(port: &str) -> Option<(&str, u64)> {
    let (base, index) = if let Some(s) = port.strip_suffix(r"\>") {
        s.rsplit_once(r"\<")?
    } else if let Some(s) = port.strip_suffix('>') {
        s.rsplit_once('<')?
    } else {
        port.rsplit_once('_')?
    };
    if base.is_empty() || index.is_empty() || !index.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((base, index.parse().ok()?))
}

/// The pins of an interface from the ports of its subcircuit and the pins of its symbol (12.2):
/// a symbol pin that binds several terminals is a bus, one pin with a `width`, when its ports are
/// consecutive in the subcircuit and share a base name such as `LSB` of `LSB_5`…`LSB_0`. Every
/// other port is a pin of its own, named as the port. Also says which buses could not be one pin.
pub fn pins_of(ports: &[String], groups: &[Vec<String>]) -> (Vec<(String, usize)>, Vec<String>) {
    let mut notes = Vec::new();
    // The first port of each bus, and its pin.
    let mut buses: BTreeMap<usize, (String, usize)> = BTreeMap::new();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for g in groups.iter().filter(|g| g.len() > 1) {
        let mut at: Vec<usize> = g.iter().filter_map(|m| ports.iter().position(|p| p == m)).collect();
        at.sort_unstable();
        at.dedup();
        let shown = format!("[{}]", g.join(", "));
        if at.len() != g.len() || at.windows(2).any(|w| w[1] != w[0] + 1) {
            notes.push(format!("the bus {shown} is not on consecutive ports; one pin for each"));
            continue;
        }
        // A symbol may draw one bus at several pins: the same ports are the same bus.
        if buses.get(&at[0]).is_some_and(|(_, w)| *w == g.len()) {
            continue;
        }
        let (first, last) = (at[0], at[at.len() - 1]);
        if buses.iter().any(|(s, (_, w))| first < s + w && *s <= last) {
            notes.push(format!("the bus {shown} overlaps another bus of the symbol; one pin for each"));
            continue;
        }
        let bits: Vec<Option<(&str, u64)>> = g.iter().map(|m| bus_member(m)).collect();
        let base = match bits.first() {
            Some(Some((b, _))) if bits.iter().all(|x| x.is_some_and(|(xb, _)| xb == *b)) => b.to_string(),
            _ => {
                notes.push(format!("the bus {shown} has no common base name; one pin for each"));
                continue;
            }
        };
        let clash = ports.iter().any(|p| p.eq_ignore_ascii_case(&base)) || taken.contains(&base.to_ascii_lowercase());
        if !names::is_pin_name(&base) || clash {
            notes.push(format!("the bus {shown} cannot be named '{base}'; one pin for each"));
            continue;
        }
        taken.insert(base.to_ascii_lowercase());
        buses.insert(at[0], (base, g.len()));
    }
    let mut pins = Vec::new();
    let mut i = 0;
    while i < ports.len() {
        match buses.get(&i) {
            Some((name, width)) => {
                pins.push((name.clone(), *width));
                i += width;
            }
            None => {
                pins.push((ports[i].clone(), 1));
                i += 1;
            }
        }
    }
    (pins, notes)
}

/// Device types of RNL 0.4 (`@DEVICE(type=…)`, SPICE letters) that are passive.
const PASSIVE: [&str; 3] = ["r", "c", "l"];

/// Passive primitives of Spectre itself: the RNL host knows them, so they need no `@DEVICE`.
pub const SPECTRE_PASSIVE: [&str; 3] = ["resistor", "capacitor", "inductor"];

/// Other primitives of Spectre: they need no `@DEVICE` either, and count as active devices.
pub const SPECTRE_ACTIVE: [&str; 17] = [
    "vsource",
    "isource",
    "vcvs",
    "vccs",
    "ccvs",
    "cccs",
    "switch",
    "diode",
    "relay",
    "delay",
    "bsource",
    "iprobe",
    "port",
    "nport",
    "pvcvs",
    "pvccs",
    "mutual_inductor",
];

/// Whether a master is a primitive of Spectre, which needs no device definition.
pub fn is_primitive(m: &str) -> bool {
    SPECTRE_PASSIVE.contains(&m) || SPECTRE_ACTIVE.contains(&m)
}

/// The `form` of a circuit from what its own netlist holds (13.2): devices of the process (any
/// active one, or one of no known type, with or without passive ones) make `transistor`; only
/// passive devices of the process `passive`; only cells of a standard-cell library `gates`; only
/// elements of the simulator itself (`resistor`, `vsource`…) `ideal`; several of these in one
/// level `mixed`; only other circuits `composition`. Instances of other circuits may go with each.
pub fn form_of(active: bool, passive: bool, cells: bool, ideal: bool) -> &'static str {
    let devices = if active {
        Some("transistor")
    } else if passive {
        Some("passive")
    } else {
        None
    };
    let kinds: Vec<&str> =
        devices.into_iter().chain(cells.then_some("gates")).chain(ideal.then_some("ideal")).collect();
    match kinds.as_slice() {
        [] => "composition",
        [one] => one,
        _ => "mixed",
    }
}

/// The first pass for one cell: everything that can fail.
/// A legal subcircuit name (13.2) for one that is not: every character other than letters, digits
/// and `_` becomes `_`, and a leading digit gets `_` in front. `amp-core` gives `amp_core`.
pub fn legal_subckt(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if s.as_bytes().first().is_some_and(|c| c.is_ascii_digit()) {
        s.insert(0, '_');
    }
    s
}

/// A name as Spectre writes it: characters other than letters, digits and `_` after a backslash.
fn spectre_escaped(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c.to_string() } else { format!("\\{c}") }).collect()
}

/// A netlist with whole words renamed in its statements (not in comments, so not in RNL records).
pub fn rename_words(text: &str, map: &BTreeMap<String, String>) -> String {
    if map.is_empty() {
        return text.to_string();
    }
    let lines: Vec<String> = text
        .split('\n')
        .map(|l| {
            if spectre::is_comment(l) {
                return l.to_string();
            }
            let mut out = String::new();
            let mut word = String::new();
            let flush = |w: &mut String, out: &mut String| {
                out.push_str(map.get(w.as_str()).map(String::as_str).unwrap_or(w));
                w.clear();
            };
            for c in l.chars() {
                if c.is_whitespace() || c == '(' || c == ')' {
                    flush(&mut word, &mut out);
                    out.push(c);
                } else {
                    word.push(c);
                }
            }
            flush(&mut word, &mut out);
            out
        })
        .collect();
    lines.join("\n")
}

fn read_cell(
    export: &Export,
    def: &Definition,
    opts: &Options,
    renames: &BTreeMap<String, String>,
) -> Result<Cell, String> {
    let key = format!("{}/{}", def.library, def.cell);
    let path = export.dir.join(&def.file);
    let bytes = std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", def.file))?;
    if bytes.len() > MAX_FILE {
        return Err(format!("{} is larger than 64 MiB", def.file));
    }
    let original = String::from_utf8(bytes).map_err(|_| format!("{} is not UTF-8", def.file))?;
    if original.contains('\r') {
        return Err(format!("{} has CR line ends; copy the export without converting them", def.file));
    }
    // subcircuits whose names TOA does not allow get legal ones, here and where they are used
    let original = rename_words(&original, renames);
    // the time of the export in the netlister's header is left out, so that exporting the same
    // cell again gives the same object
    let (original, _) = spectre::drop_generated_on(&original);
    // `global 0` at the outermost level is left out; another `global` is kept, and said
    let (original, globals) = spectre::drop_global_ground(&original);
    let net = spectre::parse(&original).map_err(|e| format!("{}: {e}", def.file))?;
    if let Some((line, what)) = net.forbidden.first() {
        return Err(format!("{}:{line}: '{what}' is not allowed in a TOA netlist (13.4)", def.file));
    }
    // 13.2: the outermost level holds definitions only. rnl-virtuoso writes nothing else; a
    // netlist that does is not changed by this tool.
    if let Some(st) = net.outside.iter().find(|st| !st.text.trim_start().to_ascii_lowercase().starts_with("global")) {
        return Err(format!(
            "{}:{}: a statement outside the subcircuit; the outermost level of a circuit holds definitions only (13.2)",
            def.file,
            st.start + 1
        ));
    }
    let mut global_notes = Vec::new();
    for (line, text) in &globals.kept {
        global_notes.push(format!(
            "{}:{line}: '{text}' is kept at the outermost level, where 13.4 item 4 wants only definitions: a net global to the whole simulation",
            def.file
        ));
    }
    let sub = match net.subckts.as_slice() {
        [] => return Err("no subcircuit: a cell without ports, such as a testbench".into()),
        [s] => s.clone(),
        _ => return Err(format!("{} defines {} subcircuits; one per cell is read", def.file, net.subckts.len())),
    };
    if sub.name != def.subcircuit {
        return Err(format!("{} defines {}, the report says {}", def.file, sub.name, def.subcircuit));
    }
    if !names::is_subckt_name(&sub.name) {
        return Err(format!("the subcircuit name '{}' is not of the form [A-Za-z_][A-Za-z0-9_]*", sub.name));
    }
    if sub.ports.is_empty() {
        return Err("no ports: a testbench".into());
    }
    let mut seen = BTreeSet::new();
    for p in &sub.ports {
        if !seen.insert(p.to_ascii_lowercase()) {
            return Err(format!("two ports named '{p}', without regard to case"));
        }
    }
    // a parameter without a default, such as a CDF parameter the instances give: allowed, but the
    // circuit cannot be the block measured (13.2)
    let mut param_notes = Vec::new();
    for (k, v) in &sub.parameters {
        if v.is_empty() {
            param_notes.push(format!(
                "the parameter {k} has no default value: the circuit cannot be the block measured (13.2)"
            ));
        }
    }
    let words = export.local_words();
    if let Some((line, what)) = spectre::local_details(&original, &words).first() {
        return Err(format!("{}:{line}: {what} must not be in an object", def.file));
    }
    let mut lines: Vec<String> = original.split('\n').map(String::from).collect();
    let recs = rnl::records(&lines).map_err(|e| format!("{}: {e}", def.file))?;
    let header = recs
        .first()
        .filter(|r| r.is_header() && r.end < sub.start)
        .ok_or(format!("{}: no RNL header record before the subcircuit", def.file))?;
    if !lines[header.start..=header.end].iter().any(|l| l.contains("@VERSION(\"0.4\")")) {
        return Err(format!("{}: the header does not say @VERSION(\"0.4\")", def.file));
    }
    let dir = def.file.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let mut packages = Vec::new();
    for p in rnl::header_paths(&lines, header) {
        let name = basename(&p).to_string();
        if package_license(&name, opts).is_none() {
            return Err(format!(
                "{}: the package file {p} is not eda-symbol or eda-style; give its licence with --package-license {name}=EXPR",
                def.file
            ));
        }
        let at = join_inside(dir, &p).ok_or(format!("{}: the package path {p} leaves the export", def.file))?;
        let bytes = std::fs::read(export.dir.join(&at)).map_err(|e| format!("cannot read {at}: {e}"))?;
        if !packages.iter().any(|(n, _): &(String, Vec<u8>)| *n == name) {
            packages.push((name, bytes));
        }
    }
    let texts: Vec<String> = packages.iter().map(|(_, b)| String::from_utf8_lossy(b).into_owned()).collect();
    let symbol =
        rnl::take_own_symbol(&mut lines, sub.start, sub.end, &texts).map_err(|e| format!("{}: {e}", def.file))?;
    let definition = symbol.as_ref().and_then(|s| s.definition());
    for t in definition.map(rnl::pin_terminals).unwrap_or_default() {
        if !sub.ports.contains(&t) {
            return Err(format!("the symbol has a pin for '{t}', which is not a port"));
        }
    }
    let groups = definition.map(rnl::pin_groups).unwrap_or_default();
    let (pins, notes) = pins_of(&sub.ports, &groups);
    for (name, width) in &pins {
        if *width == 1 && !names::is_pin_name(name) {
            return Err(format!("the port '{name}' is not of the form [a-zA-Z][a-zA-Z0-9_]* (12.2)"));
        }
    }
    let cell_names = opts.names.get(&key).cloned().unwrap_or_default();
    let module = match &cell_names.name {
        Some(n) if names::is_module(n) => n.clone(),
        Some(n) => {
            return Err(format!("the name '{n}' of the names file is not of the form [a-z][a-z0-9]*(-[a-z0-9]+)*"))
        }
        None => names::module_name(&def.cell)?,
    };
    let ckt_name = match opts.ckt_names.get(&def.library) {
        Some(n) => n.clone(),
        None => names::mapped(&def.library),
    };
    Ok(Cell {
        key,
        def: def.clone(),
        view: export.view_of(def),
        original,
        lines,
        sub,
        symbol,
        packages,
        pins,
        notes: notes
            .into_iter()
            .chain(param_notes)
            .chain(global_notes)
            .map(|n| format!("{}/{}: {n}", def.library, def.cell))
            .collect(),
        globals,
        module,
        ckt_name,
        names: cell_names,
    })
}

fn check_options(opts: &Options) -> Result<(), String> {
    let e = toa_core::spdx::parse(&opts.license).map_err(|e| format!("--license: {e}"))?;
    if !e.refs.is_empty() && opts.license_file.is_none() {
        return Err(format!("--license names {}; give its text with --license-file", e.refs.join(", ")));
    }
    for (lib, n) in &opts.ckt_names {
        if !names::is_module(n) {
            return Err(format!("--ckt-name {lib}={n}: not of the form [a-z][a-z0-9]*(-[a-z0-9]+)*"));
        }
    }
    if let Some(df) = &opts.device_file {
        let name = basename(&df.path.to_string_lossy()).to_string();
        if toa_core::tree::component_problem(&name, false).is_some() {
            return Err(format!("the device file name '{name}' is not a valid file name (3.1)"));
        }
        if !df.write && !df.path.is_file() {
            return Err(format!("{}: no such device definition file", df.path.display()));
        }
        if df.no_sha256 && df.matches.is_empty() {
            return Err("a device definition file without its SHA-256 needs --device-match".into());
        }
    }
    Ok(())
}

/// The device definition file this tool writes: an empty Spectre subcircuit for every device,
/// with the terminals of the device table, or `t1`… by the number of nodes of its instances.
fn device_text(
    title: &str,
    devices: &BTreeMap<String, usize>,
    table: &[Device],
    ports: &BTreeMap<String, Vec<String>>,
    notes: &mut Vec<String>,
) -> String {
    let mut s = format!(
        "// {title}\n// Device definitions written by toa-virtuoso: an empty subcircuit with the terminals of each\n\
         // device, to check netlists and draw schematics against. Not for simulation.\nsimulator lang=spectre\n"
    );
    for (m, n) in devices {
        let terminals: Vec<String> = match table.iter().find(|d| d.matches(m)) {
            Some(d) if d.terminals.len() == *n => d.terminals.clone(),
            Some(d) => {
                notes.push(format!(
                    "the device table gives {m} {} terminals, its instances have {n}: written t1…t{n}",
                    d.terminals.len()
                ));
                (1..=*n).map(|i| format!("t{i}")).collect()
            }
            // a cell of a library not exported: the ports of its subcircuit
            None => match ports.get(m) {
                Some(p) if p.len() == *n => p.clone(),
                _ => (1..=*n).map(|i| format!("t{i}")).collect(),
            },
        };
        s.push_str(&format!("subckt {m} ({})\nends {m}\n", terminals.join(" ")));
    }
    s
}

/// Convert an export: the first and second pass, nothing written yet.
pub fn plan(export: &Export, opts: &Options) -> Result<Plan, String> {
    check_options(opts)?;
    let mut plan = Plan::default();
    if !export.failed.is_empty() {
        let list: Vec<String> =
            export.failed.iter().map(|f| format!("{}/{} ({}: {})", f.library, f.cell, f.stage, f.reason)).collect();
        if !opts.allow_partial {
            return Err(format!(
                "rnl-virtuoso could not export {} cell(s): {}; use --allow-partial to convert the others",
                list.len(),
                list.join("; ")
            ));
        }
        for f in &export.failed {
            plan.skipped.push(Skipped {
                cell: format!("{}/{}", f.library, f.cell),
                reason: format!("rnl-virtuoso: {}", f.stage),
            });
        }
    }
    // Cells of libraries not exported, which an export with foreign cells has as definitions:
    // devices, with the ports of their subcircuits (the terminals of their symbols)
    let mut skipped_ports: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for d in export.definitions.iter().filter(|d| opts.skip_libs.contains(&d.library)) {
        let text = std::fs::read_to_string(export.dir.join(&d.file)).map_err(|e| format!("{}: {e}", d.file))?;
        let net = spectre::parse(&text).map_err(|e| format!("{}: {e}", d.file))?;
        if let Some(s) = net.subckts.iter().find(|s| s.name == d.subcircuit) {
            skipped_ports.insert(s.name.clone(), s.ports.clone());
        }
    }
    let skipped_libs: BTreeSet<&str> =
        export.definitions.iter().filter(|d| opts.skip_libs.contains(&d.library)).map(|d| d.library.as_str()).collect();
    for l in &skipped_libs {
        let n = export.definitions.iter().filter(|d| d.library == *l).count();
        plan.messages.push(format!("{l}: a library not exported (--skip-lib); its {n} cell(s) are devices"));
    }
    if export.generated_on_line == Some(true) {
        plan.messages.push(
            "the netlists keep the netlister's time line (// Generated on:); it is left out here, but export with --generated-on-line=false so that the export itself does not change"
                .into(),
        );
    }
    for l in &export.skipped_libraries {
        plan.messages.push(format!("{l}: a library rnl-virtuoso skipped (--skip-library); its cells are devices"));
    }
    // Pass 1. Subcircuits whose names TOA does not allow get legal ones (`amp\-core` becomes
    // `amp_core`); the original names go into the circuits' README.
    let mut renames: BTreeMap<String, String> = BTreeMap::new();
    let mut renamed_defs: Vec<Definition> = Vec::new();
    for d in export.definitions.iter().filter(|d| !opts.skip_libs.contains(&d.library)) {
        let mut d = d.clone();
        if !names::is_subckt_name(&d.subcircuit) {
            let new = legal_subckt(&d.subcircuit);
            // the name as the netlist writes it: from the report (0.11.0 on), else escaped here
            let written = d.netlist_name.clone().unwrap_or_else(|| spectre_escaped(&d.subcircuit));
            renames.insert(written, new.clone());
            plan.messages.push(format!("{}/{}: the subcircuit {} is renamed {new}", d.library, d.cell, d.subcircuit));
            d.subcircuit = new;
        }
        renamed_defs.push(d);
    }
    let mut defs: Vec<&Definition> = renamed_defs.iter().collect();
    defs.sort_by(|a, b| (&a.library, &a.cell).cmp(&(&b.library, &b.cell)));
    let mut by_sub: BTreeMap<String, String> = BTreeMap::new();
    for d in &defs {
        if let Some(other) = by_sub.insert(d.subcircuit.clone(), format!("{}/{}", d.library, d.cell)) {
            return Err(format!(
                "two cells define the subcircuit {}: {other} and {}/{}",
                d.subcircuit, d.library, d.cell
            ));
        }
    }
    let failed_cells: BTreeSet<&str> = export.failed.iter().map(|f| f.cell.as_str()).collect();
    let mut cells: BTreeMap<String, Cell> = BTreeMap::new();
    for d in defs {
        match read_cell(export, d, opts, &renames) {
            Ok(c) => {
                cells.insert(c.key.clone(), c);
            }
            Err(reason) => plan.skipped.push(Skipped { cell: format!("{}/{}", d.library, d.cell), reason }),
        }
    }
    // Module names must not meet: their symbol packages would.
    let mut by_module: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for c in cells.values() {
        by_module.entry(&c.module).or_default().push(&c.key);
    }
    let clashes: Vec<String> =
        by_module.iter().filter(|(_, v)| v.len() > 1).map(|(n, v)| format!("{n}: {}", v.join(", "))).collect();
    if !clashes.is_empty() {
        return Err(format!(
            "cells that would get the same module name; give names in a names file: {}",
            clashes.join("; ")
        ));
    }
    // A cell whose subcircuits are not all objects is left out, and so on upwards.
    loop {
        let gone: BTreeSet<String> = plan.skipped.iter().map(|s| s.cell.clone()).collect();
        let mut more = Vec::new();
        for c in cells.values() {
            for i in &c.sub.instances {
                if i.master == c.sub.name {
                    more.push((c.key.clone(), format!("instantiates itself ({})", i.name)));
                    break;
                }
                let lost = match by_sub.get(&i.master) {
                    Some(k) => gone.contains(k).then(|| k.clone()),
                    None => failed_cells.contains(i.master.as_str()).then(|| i.master.clone()),
                };
                if let Some(k) = lost {
                    more.push((c.key.clone(), format!("uses {k}, which is not exported")));
                    break;
                }
            }
        }
        if more.is_empty() {
            break;
        }
        for (k, reason) in more {
            cells.remove(&k);
            plan.skipped.push(Skipped { cell: k, reason });
        }
    }
    if cells.is_empty() {
        return Err("no cell could be converted".into());
    }
    for c in cells.values() {
        plan.messages.extend(c.notes.iter().cloned());
    }
    // Pass 2.
    let sub_to_key: BTreeMap<&str, &str> = cells.values().map(|c| (c.sub.name.as_str(), c.key.as_str())).collect();
    // Cells of libraries not exported, by the name the netlist calls them. With the masters of
    // the report (rnl-virtuoso 0.11.0 on), by their kind and library; else by the unmapped cells
    // of the libraries not exported and --standard-cells.
    let standard_cells: BTreeSet<&str> = match &export.masters {
        Some(masters) => {
            if !opts.standard_cells.is_empty() {
                plan.messages.push(
                    "--standard-cells is not needed: the report says which library each master is from (masters); left out"
                        .into(),
                );
            }
            // a cell of a library rnl-virtuoso skipped, or of one named here, whatever its kind: a
            // foundry's standard cells, which the netlister stops at, are primitives
            let not_exported =
                |m: &crate::export::Master| m.kind == Kind::Skipped || opts.skip_libs.contains(&m.library);
            let declared =
                |m: &crate::export::Master| m.netlist_names.iter().any(|n| opts.devices.iter().any(|d| d.matches(n)));
            // A library not exported whose cells the device table partly declares is a PDK: all
            // its cells are devices (the report cannot tell its devices from cells). The others,
            // such as standard cells, are cells of a library not exported.
            let mut by_lib: BTreeMap<&str, (usize, Vec<&str>)> = BTreeMap::new();
            for m in masters.iter().filter(|m| not_exported(m) && !m.netlist_names.iter().all(|n| is_primitive(n))) {
                let e = by_lib.entry(&m.library).or_default();
                if declared(m) {
                    e.0 += 1;
                } else {
                    e.1.push(&m.cell);
                }
            }
            let pdk: BTreeSet<&str> = by_lib.iter().filter(|(_, (n, _))| *n > 0).map(|(l, _)| *l).collect();
            for (l, (n, rest)) in &by_lib {
                if *n > 0 && !rest.is_empty() {
                    plan.messages.push(format!(
                        "{l}: a library not exported whose {n} cell(s) are devices of the device table, so its {} other(s) are devices too: {}; declare them",
                        rest.len(),
                        rest.join(", ")
                    ));
                }
            }
            let mut foreign: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            let mut set: BTreeSet<&str> = BTreeSet::new();
            for m in masters {
                if not_exported(m) {
                    if !pdk.contains(m.library.as_str()) {
                        // (an element of Spectre itself, such as analogLib's capacitor, stays one)
                        set.extend(m.netlist_names.iter().map(String::as_str).filter(|n| !is_primitive(n)));
                    }
                } else if m.kind == Kind::External {
                    foreign.entry(&m.library).or_default().push(&m.cell);
                }
            }
            for (l, cells) in foreign {
                plan.messages.push(format!(
                    "{l}: {} cell(s) of another library that the export leaves out ({}): export with foreign cells, or name the library with --skip-lib",
                    cells.len(),
                    cells.join(", ")
                ));
            }
            set.extend(skipped_ports.keys().map(String::as_str));
            set
        }
        None => {
            let set: BTreeSet<&str> = export
                .unmapped
                .iter()
                .filter(|(l, _)| opts.skip_libs.contains(l))
                .map(|(_, c)| c.as_str())
                .chain(opts.standard_cells.iter().map(String::as_str))
                .chain(skipped_ports.keys().map(String::as_str))
                .collect();
            if !opts.skip_libs.is_empty() && export.mode == Mode::Library && skipped_libs.is_empty() {
                plan.messages.push("a library export without foreign cells does not say which library a master is from; --skip-lib applies to the cells it has as definitions only, and --standard-cells names the others".into());
            }
            set
        }
    };
    let keys: Vec<&String> = cells.keys().collect();
    let tags = names::tags(&keys.iter().map(|k| cells[*k].module.clone()).collect::<Vec<_>>());
    let tag_of: BTreeMap<&str, &str> = keys.iter().zip(&tags).map(|(k, t)| (k.as_str(), t.as_str())).collect();
    let licence_text = match &opts.license_file {
        Some(p) => {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| n.starts_with("LICENSE"))
                .unwrap_or("LICENSE")
                .to_string();
            Some((name, std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?))
        }
        None => None,
    };

    // The devices of every cell, and the number of nodes each is instantiated with.
    let mut all_devices: BTreeMap<String, usize> = BTreeMap::new();
    let mut device_of_cell: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for key in &keys {
        let c = &cells[*key];
        for i in &c.sub.instances {
            if sub_to_key.contains_key(i.master.as_str()) || is_primitive(&i.master) {
                continue;
            }
            device_of_cell.entry(key.as_str()).or_default().insert(i.master.as_str());
            match all_devices.get(&i.master) {
                Some(n) if *n != i.nodes.len() => {
                    return Err(format!(
                        "{}: the device {} is instantiated with {} nodes here and {n} elsewhere",
                        c.key,
                        i.master,
                        i.nodes.len()
                    ))
                }
                _ => {
                    all_devices.insert(i.master.clone(), i.nodes.len());
                }
            }
        }
    }
    // The device definition file and how circuits name it.
    let mut file_dep: Option<Y> = None;
    if let Some(df) = &opts.device_file {
        let name = basename(&df.path.to_string_lossy()).to_string();
        let bytes = if df.write {
            let mut notes = Vec::new();
            let title = format!(
                "Devices of {}{}",
                export.library,
                opts.process.as_ref().map(|p| format!(", process {p}")).unwrap_or_default()
            );
            let text = device_text(&title, &all_devices, &opts.devices, &skipped_ports, &mut notes);
            plan.messages.extend(notes);
            plan.device_file = Some((df.path.clone(), text.clone().into_bytes()));
            text.into_bytes()
        } else {
            let b = std::fs::read(&df.path).map_err(|e| format!("{}: {e}", df.path.display()))?;
            if let Ok(net) = spectre::parse(&String::from_utf8_lossy(&b)) {
                let defined: BTreeSet<String> = net.subckts.iter().map(|s| s.name.clone()).collect();
                let missing: Vec<&str> =
                    all_devices.keys().filter(|m| !defined.contains(*m)).map(String::as_str).collect();
                if !missing.is_empty() && !net.subckts.is_empty() {
                    plan.messages.push(format!(
                        "{name} defines no subcircuit for {} (it may define them otherwise, as models)",
                        missing.join(", ")
                    ));
                }
            }
            b
        };
        let text = String::from_utf8_lossy(&bytes);
        for m in &df.matches {
            if !text.contains(m.as_str()) {
                return Err(format!("{name} does not contain the match string '{m}'"));
            }
        }
        let mut item = vec![("file".to_string(), Y::s(&name))];
        if !df.matches.is_empty() {
            item.push(("match".into(), Y::FlowSeq(df.matches.iter().map(Y::s).collect())));
        }
        if !df.no_sha256 {
            let h = toa_core::hash::digest(toa_core::hash::Algorithm::Sha256, &bytes).map_err(|e| format!("{e:?}"))?;
            item.push(("sha256".into(), Y::s(toa_core::hash::hex(&h))));
        }
        file_dep = Some(Y::Flow(item));
    } else if !all_devices.is_empty() {
        plan.messages.push(format!(
            "{} device(s) of the process are used and no device definition file is given (--device-file): \
             the circuits list no file dependency (13.1)",
            all_devices.len()
        ));
    }

    for key in &keys {
        let c = &cells[*key];
        let tag = tag_of[key.as_str()];
        let ifc_draft = format!("ifc_draft-{tag}");
        let ckt_draft = format!("ckt_draft-{tag}");
        let view = c.view.as_ref().map(|v| format!(" (view {v})")).unwrap_or_default();
        let source_name = format!("{}/{}", c.def.library, c.def.cell);
        let about = export.about(&c.def);
        let group = names::mapped(&c.def.library);

        // The interface.
        let mut ifc_files = Vec::new();
        let mut top = vec![
            ("toa".to_string(), Y::Num("1".into())),
            ("type".to_string(), Y::s("ifc")),
            ("title".into(), Y::s(c.names.title.clone().unwrap_or_else(|| c.def.cell.clone()))),
            (
                "description".into(),
                Y::s(c.names.description.clone().unwrap_or_else(|| format!("Interface of {about}."))),
            ),
            ("license".into(), Y::s(&opts.license)),
        ];
        if let Some(a) = &opts.author {
            top.push(("author".into(), Y::s(a)));
        }
        ifc_files.push(("toa.yaml".to_string(), yaml::write_checked(&top)?.into_bytes()));
        let pins = c
            .pins
            .iter()
            .map(|(n, w)| {
                let mut p = vec![("name".to_string(), Y::s(n))];
                if *w > 1 {
                    p.push(("width".to_string(), Y::Num(w.to_string())));
                }
                Y::Flow(p)
            })
            .collect();
        let ifc_yaml = vec![("module".to_string(), Y::s(&c.module)), ("pins".into(), Y::Seq(pins))];
        ifc_files.push(("ifc.yaml".to_string(), yaml::write_checked(&ifc_yaml)?.into_bytes()));
        match &c.symbol {
            Some(s) => {
                let pkg = rnl::symbol_package(
                    &names::package_name(&c.module),
                    &names::symbol_name(&c.module),
                    s,
                    &c.sub.name,
                    &c.sub.ports,
                    &match export.mode {
                        Mode::Netlists => format!("Symbol of {about}."),
                        _ => format!("Symbol of the Virtuoso cell {source_name}, exported by rnl-virtuoso."),
                    },
                );
                ifc_files.push(("symbol.rnl".to_string(), pkg.into_bytes()));
            }
            None => plan.messages.push(format!("{source_name}: no symbol of its own; its interface has no symbol.rnl")),
        }
        if let Some((n, t)) = &licence_text {
            ifc_files.push((n.clone(), t.clone()));
        }

        // The circuit: what each instance is.
        let mut uses: BTreeMap<&str, &str> = BTreeMap::new();
        let mut cells_std: BTreeSet<&str> = BTreeSet::new();
        let mut devices: BTreeSet<&str> = BTreeSet::new();
        for i in &c.sub.instances {
            if let Some(k) = sub_to_key.get(i.master.as_str()) {
                uses.insert(i.master.as_str(), k);
            } else if standard_cells.contains(i.master.as_str()) && !opts.devices.iter().any(|d| d.matches(&i.master)) {
                // (a device the device file declares stays a device, its library skipped or not)
                cells_std.insert(i.master.as_str());
            } else {
                devices.insert(i.master.as_str());
            }
        }
        let kind_of = |m: &str| opts.devices.iter().find(|d| d.matches(m)).and_then(|d| d.kind.clone());
        let passive = |m: &&str| kind_of(m).is_some_and(|k| PASSIVE.contains(&k.as_str()));
        let process = |m: &&str| !is_primitive(m);
        let form = form_of(
            devices.iter().filter(|m| process(m)).any(|m| !passive(m)),
            devices.iter().filter(|m| process(m)).any(passive),
            !cells_std.is_empty(),
            devices.iter().any(|m| is_primitive(m)),
        );
        let mut device_lines: Vec<String> = Vec::new();
        for d in &opts.devices {
            if devices.iter().any(|m| d.matches(m)) {
                device_lines.push(d.statement());
            }
        }
        let undeclared: Vec<&str> = devices
            .iter()
            .copied()
            .filter(|m| !is_primitive(m) && !opts.devices.iter().any(|d| d.matches(m)))
            .collect();
        if !undeclared.is_empty() && !opts.devices.is_empty() {
            plan.messages.push(format!("{source_name}: no @DEVICE for {}", undeclared.join(", ")));
        }
        let mut add: Vec<String> = Vec::new();
        let mut child_packages: BTreeSet<String> = BTreeSet::new();
        for k in uses.values() {
            child_packages.insert(names::package_name(&cells[*k].module));
        }
        for p in &child_packages {
            add.push(format!("@USE-PACKAGE(name={}, version=\"0.1\")", names::rnl_quote(p)));
        }
        add.extend(device_lines);
        let mut lines = c.lines.clone();
        let mut packages = c.packages.clone();
        // Packages carried only in the part this circuit uses, under a name of their own.
        let masters: BTreeSet<String> = c.sub.instances.iter().map(|i| i.master.clone()).collect();
        let used = rnl::dollar_names(&lines.join("\n"));
        let mut trimmed: Vec<(String, String)> = Vec::new();
        for (file, bytes) in &mut packages {
            if !opts.trim_packages.contains(file.as_str()) {
                continue;
            }
            let text = String::from_utf8_lossy(bytes).into_owned();
            let old = rnl::package_name_of(&text).ok_or(format!("{file}: no @PACKAGE name"))?;
            let new = format!("{old}/{}", c.sub.name);
            let about = format!(
                "The part of the package {old} that the subcircuit {} uses, taken out by toa-virtuoso.",
                c.sub.name
            );
            *bytes = rnl::trim_package(&text, &used, &masters, &new, &about)
                .map_err(|e| format!("{file}: {e}"))?
                .into_bytes();
            trimmed.push((old, new));
        }
        let recs = rnl::records(&lines)?;
        for l in &mut lines[recs[0].start..=recs[0].end] {
            for (old, new) in &trimmed {
                if l.contains("@USE-PACKAGE(") {
                    *l = l.replace(&format!("name=\"{old}\""), &format!("name={}", names::rnl_quote(new)));
                }
            }
        }
        rnl::edit_header(&mut lines, &recs[0], &|p| basename(p).to_string(), &add)
            .map_err(|e| format!("{}: {e}", c.def.file))?;
        let netlist = lines.join("\n");
        if spectre::electrical(&netlist) != spectre::electrical(&c.original) {
            return Err(format!(
                "{}: changing the RNL records changed the netlist; this is a bug of toa-virtuoso",
                c.def.file
            ));
        }
        let netlist_name = basename(&c.def.file).to_string();
        let carried: Vec<&str> = c.packages.iter().filter_map(|(n, _)| package_license(n, opts)).collect();
        let ckt_license = license_with_packages(&opts.license, &carried);
        let what = if export.mode == Mode::Netlists { "Netlist" } else { "Schematic" };
        let mut deps = vec![(
            "toa".to_string(),
            Y::Seq(
                std::iter::once(Y::s(&ifc_draft))
                    .chain(uses.values().map(|k| Y::s(format!("ckt_draft-{}", tag_of[*k]))))
                    .collect(),
            ),
        )];
        let has_devices = !devices.iter().all(|m| is_primitive(m)) || !cells_std.is_empty();
        if has_devices {
            if let Some(f) = &file_dep {
                deps.push(("file".into(), Y::Seq(vec![f.clone()])));
            }
        }
        let mut top = vec![
            ("toa".to_string(), Y::Num("1".into())),
            ("type".to_string(), Y::s("ckt")),
            ("title".into(), Y::s(format!("{} from {}", c.def.cell, c.def.library))),
            ("description".into(), Y::s(format!("{what} of {about}{view}."))),
            ("license".into(), Y::s(&ckt_license)),
        ];
        if let Some(a) = &opts.author {
            top.push(("author".into(), Y::s(a)));
        }
        top.push(("dependencies".into(), Y::Map(deps)));
        let mut ckt_yaml = vec![
            ("ifc".to_string(), Y::s(&ifc_draft)),
            ("subckt".into(), Y::s(&c.sub.name)),
            ("form".into(), Y::s(form)),
        ];
        if form != "composition" {
            if let Some(p) = &opts.process {
                ckt_yaml.push(("process".into(), Y::s(p)));
            }
        }
        ckt_yaml.push(("files".into(), Y::Map(vec![("netlist".into(), Y::FlowSeq(vec![Y::s(&netlist_name)]))])));
        if !uses.is_empty() {
            let m = uses.iter().map(|(sub, k)| (sub.to_string(), Y::s(format!("ckt_draft-{}", tag_of[*k])))).collect();
            ckt_yaml.push(("uses".into(), Y::Map(m)));
        }
        let mut ckt_files = vec![
            ("toa.yaml".to_string(), yaml::write_checked(&top)?.into_bytes()),
            ("ckt.yaml".to_string(), yaml::write_checked(&ckt_yaml)?.into_bytes()),
            (netlist_name.clone(), netlist.into_bytes()),
        ];
        for (n, b) in &packages {
            ckt_files.push((n.clone(), b.clone()));
        }
        let mut readme =
            ckt_readme(c, export, &view, &netlist_name, &uses, &cells_std, opts, has_devices, file_dep.is_some());
        if let Some((old, _)) = renames.iter().find(|(_, n)| **n == c.sub.name) {
            readme.push_str(&format!(
                "- The subcircuit is named `{}` here; in Virtuoso, and in the netlists rnl-virtuoso writes, it is `{old}`, which is no name a TOA subcircuit can have.\n",
                c.sub.name
            ));
        }
        if c.globals.dropped > 0 {
            readme.push_str("- The statement `global 0` that rnl-virtuoso writes at the outermost level is left out: node 0 is the global ground of Spectre anyway.\n");
        }
        for (_, text) in &c.globals.kept {
            readme.push_str(&format!(
                "- `{text}` stands at the outermost level of the netlist, as in Virtuoso: a net global to the whole simulation.\n"
            ));
        }
        for (old, new) in renames.iter().filter(|(_, n)| uses.contains_key(n.as_str())) {
            readme.push_str(&format!("- The subcircuit `{new}` it uses is `{old}` in Virtuoso.\n"));
        }
        ckt_files.push(("README.md".to_string(), readme.into_bytes()));
        if let Some((n, t)) = &licence_text {
            ckt_files.push((n.clone(), t.clone()));
        }

        plan.drafts.push(Draft {
            prefix: "ifc",
            name: ifc_draft,
            label: c.module.clone(),
            group: group.clone(),
            files: ifc_files,
        });
        plan.drafts.push(Draft {
            prefix: "ckt",
            name: ckt_draft,
            label: format!("{}/{}.g1", c.module, c.ckt_name),
            group,
            files: ckt_files,
        });
    }

    plan.title = match (&export.mode, &export.top) {
        (Mode::Cell, Some(top)) => format!("Virtuoso export of {}/{top}", export.library),
        (Mode::Netlists, _) => format!("Subcircuits of {}", export.library),
        _ => format!("Virtuoso export of the library {}", export.library),
    };
    if export.mode == Mode::Netlists {
        plan.messages.extend(export.notes.iter().cloned());
    } else if !export.notes.is_empty() || !export.warnings.is_empty() {
        plan.messages.push(format!(
            "rnl-virtuoso reported {} note(s) and {} warning(s); see its report",
            export.notes.len(),
            export.warnings.len()
        ));
    }
    Ok(plan)
}

#[allow(clippy::too_many_arguments)]
fn ckt_readme(
    c: &Cell,
    export: &Export,
    view: &str,
    netlist: &str,
    uses: &BTreeMap<&str, &str>,
    std_cells: &BTreeSet<&str>,
    opts: &Options,
    devices: bool,
    device_file: bool,
) -> String {
    let mut s = match export.mode {
        Mode::Netlists => format!(
            "# {}\n\nNetlist of the subcircuit `{}` of `{}`, turned into a TOA circuit with toa-virtuoso.\n\n",
            c.def.cell, c.def.cell, c.def.library
        ),
        _ => format!(
            "# {}\n\nSchematic of the Virtuoso cell `{}/{}`{view}, exported with rnl-virtuoso and turned into a TOA circuit with toa-virtuoso.\n\n",
            c.def.cell, c.def.library, c.def.cell
        ),
    };
    s.push_str(&format!("- `{netlist}`: the Spectre netlist, with its drawing in RNL 0.4 records.\n"));
    let known: Vec<&(String, Vec<u8>)> =
        c.packages.iter().filter(|(n, _)| PACKAGES.iter().any(|(p, _)| p == n)).collect();
    if !known.is_empty() {
        let names: Vec<String> = known.iter().map(|(n, _)| format!("`{n}`")).collect();
        s.push_str(&format!("- {}: the symbol and style packages the drawing uses (CC0-1.0).\n", names.join(", ")));
    }
    for (n, _) in c.packages.iter().filter(|(n, _)| !PACKAGES.iter().any(|(p, _)| p == n)) {
        if opts.trim_packages.contains(n.as_str()) {
            s.push_str(&format!("- `{n}`: the part of an RNL package of the source that the drawing uses.\n"));
        } else {
            s.push_str(&format!("- `{n}`: an RNL package of the source that the drawing uses.\n"));
        }
    }
    if uses.is_empty() {
        s.push_str("- Subcircuits: none.\n");
    } else {
        let subs: Vec<String> = uses.keys().map(|k| format!("`{k}`")).collect();
        s.push_str(&format!("- Subcircuits, each a circuit of its own (see `uses`): {}.\n", subs.join(", ")));
    }
    if devices {
        let p = opts.process.as_ref().map(|p| format!(" of the process `{p}`")).unwrap_or_default();
        if device_file {
            s.push_str(&format!(
                "- The devices{p} are defined in the device definition file of `dependencies.file`; their models are not included.\n"
            ));
        } else {
            s.push_str(&format!("- The models of the devices{p} are not included.\n"));
        }
    }
    if !std_cells.is_empty() {
        s.push_str(&format!("- {} standard cell(s) of the process, not included.\n", std_cells.len()));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licences() {
        assert_eq!(license_with_packages("MIT", &["CC0-1.0", "CC0-1.0"]), "MIT AND CC0-1.0");
        assert_eq!(license_with_packages("MIT OR Apache-2.0", &["CC0-1.0"]), "(MIT OR Apache-2.0) AND CC0-1.0");
        assert_eq!(license_with_packages("CC0-1.0", &["CC0-1.0"]), "CC0-1.0");
        assert_eq!(license_with_packages("MIT", &[]), "MIT");
    }

    #[test]
    fn buses_become_one_pin() {
        let g = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let ports = g(&["IN", "LSB_5", "LSB_4", "LSB_3", "VDD", "B<1>", "B<0>", "X_1", "Y_0"]);
        let groups = vec![g(&["IN"]), g(&["LSB_3", "LSB_4", "LSB_5"]), g(&["B<1>", "B<0>"]), g(&["X_1", "Y_0"])];
        let (pins, notes) = pins_of(&ports, &groups);
        let pins: Vec<(&str, usize)> = pins.iter().map(|(n, w)| (n.as_str(), *w)).collect();
        assert_eq!(pins, [("IN", 1), ("LSB", 3), ("VDD", 1), ("B", 2), ("X_1", 1), ("Y_0", 1)]);
        assert_eq!(notes.len(), 1, "{notes:?}");
        // Not consecutive: each port is a pin.
        let (pins, notes) = pins_of(&g(&["A_1", "Q", "A_0"]), &[g(&["A_1", "A_0"])]);
        assert_eq!(pins.len(), 3);
        assert!(notes[0].contains("not on consecutive ports"));
        // A base name that is also a port.
        let (pins, _) = pins_of(&g(&["A", "A_1", "A_0"]), &[g(&["A_1", "A_0"])]);
        assert_eq!(pins.len(), 3);
        // One bus drawn at two pins is one bus; a bus over part of another is not.
        let (pins, notes) = pins_of(&g(&["A_1", "A_0", "B"]), &[g(&["A_1", "A_0"]), g(&["A_0", "A_1"]), g(&["A_0"])]);
        assert_eq!((pins.len(), notes.len()), (2, 0), "{notes:?}");
        let (pins, notes) = pins_of(&g(&["A_2", "A_1", "A_0"]), &[g(&["A_2", "A_1", "A_0"]), g(&["A_1", "A_0"])]);
        assert_eq!(pins, [("A".to_string(), 3)]);
        assert!(notes[0].contains("overlaps"), "{notes:?}");
        assert_eq!(bus_member(r"LSB\<5\>"), Some(("LSB", 5)));
    }

    #[test]
    fn forms() {
        assert_eq!(form_of(true, true, true, false), "mixed");
        assert_eq!(form_of(true, true, false, false), "transistor");
        assert_eq!(form_of(false, true, true, false), "mixed");
        assert_eq!(form_of(false, true, false, false), "passive");
        assert_eq!(form_of(false, false, true, false), "gates");
        assert_eq!(form_of(false, false, false, true), "ideal");
        assert_eq!(form_of(true, false, false, true), "mixed");
        assert_eq!(form_of(false, false, false, false), "composition");
    }

    #[test]
    fn joins() {
        assert_eq!(join_inside("shared", "../eda-symbol.rnl").as_deref(), Some("eda-symbol.rnl"));
        assert_eq!(join_inside("", "eda-symbol.rnl").as_deref(), Some("eda-symbol.rnl"));
        assert_eq!(join_inside("", "../x"), None);
    }
}
