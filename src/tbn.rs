//! One test of a Maestro (ADE Assembler) view as a TOA 0.2 testbench (`tbn`, chapter 14).
//!
//! What is read:
//! - the test in the Maestro view (`maestro.sdb`, `active.state`): its outputs, its own variables,
//!   the global variables;
//! - the netlist ADE writes for the test (`maeCreateNetlistForCorner`, `input.scs`): the
//!   testbench's own statements, the analyses and options, and the subcircuits of the block
//!   measured;
//! - the library, which holds the interface and circuit of the block measured, as drafts or
//!   objects;
//! - optionally, an export of the testbench cell by rnl-virtuoso, for its drawing, and a
//!   configuration with what Virtuoso does not record (units, tolerances).
//!
//! What is written: a draft with `toa.yaml`, `tbn.yaml`, the testbench netlist `tb.scs` (no models,
//! no block measured, no parameters declared, no temperature set: 14.3), `analyze/main.py` (the outputs
//! translated by [`crate::calc`]) and `README.md`. The conditions (models, corners, sweeps) and the
//! requirements go into the test plan ([`crate::tpl`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use toa_core::manifest::{Node, Value};

use crate::calc;
use crate::library::{Draft, Entry};
use crate::maestro::{self, Setup, Test};
use crate::names;
use crate::rnl;
use crate::spectre;
use crate::yaml::{self, Y};

/// The runtime of the analysis script; the translated metrics are appended to it.
pub const RUNTIME: &str = include_str!("../tb/analyze_runtime.py");

/// Packages of rnl-virtuoso carried as they are, with their licence.
const PACKAGES: [&str; 2] = ["eda-symbol.rnl", "eda-style.rnl"];

/// Spectre analyses, to tell an analysis statement from an instance.
pub const ANALYSES: [&str; 25] = [
    "tran", "dc", "ac", "noise", "xf", "sp", "stb", "pz", "pss", "pac", "pnoise", "pxf", "psp", "pstb", "qpss", "qpac",
    "qpnoise", "qpxf", "hb", "hbac", "hbnoise", "hbxf", "envlp", "sens", "sweep",
];

/// What every test of a view shares.
pub struct Shared<'a> {
    pub setup: &'a Setup,
    /// The drafts and objects of the library.
    pub entries: &'a [Entry],
    /// The configuration, when one is given.
    pub cfg: Option<&'a Node>,
    pub license: &'a str,
    pub author: Option<&'a str>,
    /// Fill in what the configuration does not give: units guessed from the expressions, a
    /// tolerance of 0.1 %, said so in each metric's description.
    pub defaults: bool,
    /// The name of the Maestro cell, for the names of drafts.
    pub cell: &'a str,
    /// The library and cell of the Maestro view, for descriptions.
    pub source: &'a str,
    /// Where the Verilog-A files that netlists include are, by their absolute paths: the file
    /// `/a/b.va` is `<root>/a/b.va`.
    pub veriloga: Option<&'a Path>,
    /// Exports of other schematic views by rnl-virtuoso, such as `schematic_ideal`, that tests
    /// simulate in place of schematics: the view `V` of the cell `C` is `<root>/V/C`.
    pub other_views: Option<&'a Path>,
    /// Libraries not exported: their Verilog-A modules are devices, not carried; their files go
    /// into the models of the test plan.
    pub skip_libs: &'a BTreeSet<String>,
    /// The name of the Maestro view in the names of drafts, when it is not `maestro`.
    pub view_tag: Option<&'a str>,
}

/// One metric of the testbench.
#[derive(Debug, Clone)]
pub struct Metric {
    pub id: String,
    pub output: String,
    pub expression: String,
    /// The output's expression in ADE, when the configuration replaced it.
    pub ade_expression: Option<String>,
    pub python: String,
    pub unit: String,
    pub better: String,
    pub tolerance: Vec<(String, String)>,
    pub description: String,
    /// The requirement from the spec of ADE: lower and upper bound.
    pub requirement: Option<(Option<f64>, Option<f64>)>,
    /// What of it the tool filled in (`--defaults`) rather than the configuration gave: `id`,
    /// `unit`, `tolerance`.
    pub defaults: Vec<String>,
}

/// What exporting a test gives.
#[derive(Debug, Clone)]
pub struct TestOut {
    pub test: String,
    /// The Virtuoso library and cell of the testbench, from Maestro.
    pub tb_lib: String,
    pub tb_cell: String,
    /// Whether `tb.scs` carries an RNL schematic drawing (`--drawing`).
    pub has_drawing: bool,
    pub draft: Draft,
    /// The circuit measured: a draft or object name of the library.
    pub dut: String,
    pub ifc: String,
    pub module: String,
    pub socket: String,
    pub dut_instance: String,
    /// Probe name to the net of the circuit.
    pub probes: Vec<(String, String)>,
    /// The parameters of the testbench and their defaults.
    pub parameters: Vec<(String, Y)>,
    pub metrics: Vec<Metric>,
    /// The model files of the test, with their sections, as ADE has them (paths).
    pub models: Vec<(String, String)>,
    /// Outputs left out, with why.
    pub skipped: Vec<(String, String)>,
    pub notes: Vec<String>,
    /// Circuits the test needs besides those of the library: Verilog-A models of subcircuits and
    /// the variants of the circuits above them ([`variants`]).
    pub extra: Vec<Draft>,
    /// Verilog-A files of libraries not exported that the netlist includes: models of the test.
    pub va_models: Vec<VaModel>,
    /// The modules of those files that circuits instantiate, for the device definition files:
    /// library, module, its ports.
    pub devices: Vec<(String, String, Vec<String>)>,
}

/// A Verilog-A file of a library not exported, as a model of the test plan.
#[derive(Debug, Clone, PartialEq)]
pub struct VaModel {
    /// The name the test plan gives it: `<cell>.va`.
    pub name: String,
    /// Where ADE has it.
    pub path: String,
    pub sha256: String,
    /// Strings it holds, for `match`: `module <name>` of each module.
    pub matches: Vec<String>,
}

/// The library and cell of a Verilog-A file by its path, `…/<library>/<cell>/<view>/<file>`.
pub fn va_library(path: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() < 4 {
        return None;
    }
    let n = parts.len();
    Some((parts[n - 4].to_string(), parts[n - 3].to_string()))
}

/// The device definition file of a library not exported: `<library>-devices.scs`.
pub fn device_file_name(lib: &str) -> String {
    format!("{}-devices.scs", names::mapped(lib))
}

/// A statement of the ADE netlist at its top level, with its lines.
#[derive(Debug, Clone)]
struct Top {
    text: String,
    lines: Vec<String>,
}

fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in s.chars() {
        if c == '"' {
            quoted = !quoted;
            cur.push(c);
        } else if !quoted && (c.is_whitespace() || c == '(' || c == ')') {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            if c == '(' || c == ')' {
                out.push(c.to_string());
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The name and master of an instance statement `name (nodes) master params`, and its nodes.
fn instance(text: &str) -> Option<(String, Vec<String>, String)> {
    let w = words(text);
    let name = w.first()?.clone();
    if w.get(1).map(String::as_str) != Some("(") {
        return None;
    }
    let close = w.iter().position(|x| x == ")")?;
    let nodes = w[2..close].to_vec();
    let master = w.get(close + 1)?.clone();
    Some((name, nodes, master))
}

/// A subcircuit of the ADE netlist: name, ports and the statements of its body.
#[derive(Debug, Clone)]
struct Sub {
    name: String,
    ports: Vec<String>,
    body: Vec<String>,
    /// The cell and view ADE netlisted it from, by the comments before it (`// Cell name: …`):
    /// ADE may name the subcircuit otherwise, such as `UNIT_CAP_schematic`.
    cell: String,
    view: Option<String>,
}

/// Whether a view is by its name a layout extraction (`calibre`, `av_extracted`, `starrc`…)
/// rather than another schematic.
fn is_extracted(view: &str) -> bool {
    let v = view.to_ascii_lowercase();
    ["calibre", "extract", "pex", "qrc", "starrc", "xact", "rcx", "lpe"].iter().any(|k| v.contains(k))
}

impl Sub {
    /// Whether ADE netlisted it from another view than the schematic: a config view binds the
    /// cell to a view such as `schematic_ideal`.
    fn other_view(&self) -> Option<&str> {
        self.view.as_deref().filter(|v| *v != "schematic")
    }
}

/// The ADE netlist read: its statements outside subcircuits, its subcircuits, the model files.
struct Ade {
    top: Vec<Top>,
    subs: Vec<Sub>,
    parameters: Vec<(String, String)>,
    models: Vec<(String, String)>,
    others: Vec<String>,
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches('"').to_string()
}

fn read_ade(text: &str) -> Result<Ade, String> {
    let lines: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let mut ade =
        Ade { top: Vec::new(), subs: Vec::new(), parameters: Vec::new(), models: Vec::new(), others: Vec::new() };
    let mut open: Option<Sub> = None;
    let mut params_seen = false;
    for st in spectre::statements(&lines) {
        let w = words(&st.text);
        let Some(first) = w.first() else { continue };
        let key = first.to_ascii_lowercase();
        if let Some(more) = st.text.strip_prefix('+') {
            match (open.as_mut(), ade.top.last_mut()) {
                (Some(sub), _) if !sub.body.is_empty() => {
                    let last = sub.body.last_mut().unwrap();
                    last.push(' ');
                    last.push_str(more.trim());
                }
                (None, Some(t)) => {
                    t.text.push(' ');
                    t.text.push_str(more.trim());
                    t.lines.extend(lines[st.start..st.end].iter().map(|l| l.to_string()));
                }
                _ => return Err(format!("line {}: a continuation without a statement", st.start + 1)),
            }
            continue;
        }
        if let Some(sub) = open.as_mut() {
            if key == "ends" {
                ade.subs.push(open.take().unwrap());
            } else {
                sub.body.push(st.text.clone());
            }
            continue;
        }
        match key.as_str() {
            "subckt" | "inline" => {
                let w: Vec<String> = w.into_iter().filter(|x| x != "(" && x != ")").collect();
                let at = if key == "inline" { 2 } else { 1 };
                let name = w.get(at).cloned().ok_or("a subckt without a name")?;
                // the comments ADE writes before it: `// Cell name: X`, `// View name: Y`
                let (mut cell, mut view) = (None, None);
                for l in lines[..st.start].iter().rev().take(12) {
                    let l = l.trim();
                    if !l.starts_with("//") {
                        break;
                    }
                    if let Some(c) = l.strip_prefix("// Cell name:") {
                        cell.get_or_insert(c.trim().to_string());
                    } else if let Some(v) = l.strip_prefix("// View name:") {
                        view.get_or_insert(v.trim().to_string());
                    }
                }
                // comments that are not about this subcircuit: its name is the cell's, or the
                // cell's with something after it
                if !cell.as_ref().is_some_and(|c| name == *c || name.starts_with(&format!("{c}_"))) {
                    (cell, view) = (None, None);
                }
                open = Some(Sub {
                    cell: cell.unwrap_or_else(|| name.clone()),
                    view,
                    name,
                    ports: w[at + 1..].to_vec(),
                    body: Vec::new(),
                });
            }
            // the first parameters statement is ADE's design variables; later ones (such as the
            // Iteration of transient noise runs) stay in the netlist as they are
            "parameters" if !params_seen => {
                params_seen = true;
                for p in st.text["parameters".len()..].split_whitespace() {
                    if let Some((k, v)) = p.split_once('=') {
                        ade.parameters.push((k.to_string(), v.to_string()));
                    }
                }
            }
            "include" => {
                let file = w.get(1).map(|f| unquote(f)).ok_or("an include without a file")?;
                let section = w.iter().find_map(|x| x.strip_prefix("section=")).map(unquote).unwrap_or_default();
                ade.models.push((file, section));
            }
            "ahdl_include" | "hdl_include" | "dspf_include" | "pspice_include" => {
                ade.others.push(st.text.clone());
            }
            _ => ade.top.push(Top {
                text: st.text.clone(),
                lines: lines[st.start..st.end].iter().map(|l| l.to_string()).collect(),
            }),
        }
    }
    if let Some(s) = open {
        return Err(format!("the subcircuit {} is not closed", s.name));
    }
    Ok(ade)
}

/// A circuit of the library, as far as matching it needs.
#[derive(Debug, Clone)]
struct Ckt {
    name: String,
    ifc: String,
    subckt: String,
    ports: Vec<String>,
    body: Vec<String>,
    uses: BTreeMap<String, String>,
    base: Option<String>,
    /// A circuit that stands for another (it has `references`): a variant or another view.
    variant: bool,
    /// Another view of a cell than its schematic, which a test simulates: not in the library yet.
    other: Option<Other>,
}

/// Another schematic view of a cell, exported by rnl-virtuoso (`--other-views`).
#[derive(Debug, Clone)]
struct Other {
    cell: String,
    view: String,
    /// The export: its directory and the netlist of the cell in it.
    dir: PathBuf,
    file: String,
    /// The circuit of the cell's schematic, whose interface it has.
    schematic: String,
}

fn read_ckts(entries: &[Entry]) -> Vec<Ckt> {
    let mut out = Vec::new();
    for e in entries.iter().filter(|e| e.prefix == "ckt") {
        let Some(Ok(t)) = &e.type_file else { continue };
        let Some(net) = t
            .get("files")
            .and_then(|f| f.get("netlist"))
            .and_then(Node::as_seq)
            .and_then(|s| s.first())
            .and_then(Node::as_str)
        else {
            continue;
        };
        let Ok(text) = std::fs::read_to_string(e.dir.join(net)) else { continue };
        let Ok(ade) = read_ade(&text) else { continue };
        let subckt = t.get("subckt").and_then(Node::as_str).unwrap_or_default().to_string();
        let Some(sub) = ade.subs.iter().find(|s| s.name == subckt) else { continue };
        let mut uses = BTreeMap::new();
        for (k, v) in t.get("uses").and_then(Node::as_map).unwrap_or(&[]) {
            if let Some(c) = v.as_str() {
                uses.insert(k.text.clone(), c.to_string());
            }
        }
        out.push(Ckt {
            name: e.name.clone(),
            ifc: t.get("ifc").and_then(Node::as_str).unwrap_or_default().to_string(),
            subckt,
            ports: sub.ports.clone(),
            body: sub.body.clone(),
            uses,
            base: e.manifest.as_ref().ok().and_then(|m| m.get("base")).and_then(Node::as_str).map(String::from),
            variant: e.manifest.as_ref().ok().is_some_and(|m| m.get("references").is_some()),
            other: None,
        });
    }
    out
}

/// A statement with its nodes renamed: words equal to a key of `map` become its value.
fn renamed(stmt: &str, map: &BTreeMap<String, String>) -> String {
    words(stmt).into_iter().map(|w| bits(&map.get(&w).cloned().unwrap_or(w))).collect::<Vec<_>>().join(" ")
}

/// A name with its bus bits spelled one way: ADE writes `STEP\<0\>`, rnl-virtuoso `STEP_0`.
fn bits(w: &str) -> String {
    w.replace("\\<", "_").replace("\\>", "").replace('<', "_").replace('>', "")
}

/// Normalize bus-bit indices (`<n>` or `[n]` to `_n`) for matching drawing net/instance names to
/// unescaped Spectre netlist names.
fn bus_key(w: &str) -> String {
    bits(w).replace('[', "_").replace(']', "")
}

/// Remove Spectre backslash escapes (`DOUT_F\<13\>` -> `DOUT_F<13>`), matching how RNL reads
/// Spectre netlist identifiers.
fn spectre_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            } else {
                out.push(c);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// What matching the ADE netlist against the library needs.
struct Match<'a> {
    subs: &'a [Sub],
    ckts: &'a [Ckt],
    /// The Verilog-A modules the netlist includes.
    va: &'a BTreeSet<String>,
    /// Subcircuits ADE netlisted from another view than the schematic, by their names in the
    /// ADE netlist: that view as a circuit, or why there is none.
    views: &'a BTreeMap<String, Result<Ckt, String>>,
}

/// Whether the subcircuit `sub` of the ADE netlist is the circuit `ckt`: the same statements, the
/// ports matched by position, and every subcircuit it instantiates the circuit its `uses` names.
///
/// A subcircuit of the circuit may be a Verilog-A module of `va` in the ADE
/// netlist (a config view binds the cell to its Verilog-A view): such children go into `bound`
/// as (circuit, subcircuit), for variants of the circuit to be made ([`variants`]), with the order
/// of the module's ports: for each port of the module, the place of the port of the schematic it
/// is (the instances may connect the module's ports in another order than the schematic's).
///
/// A subcircuit may also be netlisted from another view of its cell, such as `schematic_ideal`
/// (a config view binds it): it is then matched against that view, exported by rnl-virtuoso,
/// and goes into `viewed` as (circuit, subcircuit) to the name of that view's circuit.
fn same_va(sub: &Sub, ckt: &Ckt, m: &Match, f: &mut Found, why: &mut Vec<String>) -> bool {
    let (subs, ckts, va) = (m.subs, m.ckts, m.va);
    if sub.ports.len() != ckt.ports.len() {
        why.push(format!("{}: {} ports in ADE, {} in {}", sub.name, sub.ports.len(), ckt.ports.len(), ckt.name));
        return false;
    }
    // ports by name when both have the same names (ADE may order them otherwise: the CDF termOrder),
    // else by position
    let mut map: BTreeMap<String, String> = if same_names(&sub.ports, &ckt.ports) {
        BTreeMap::new()
    } else {
        sub.ports.iter().cloned().zip(ckt.ports.iter().cloned()).collect()
    };
    // subcircuits ADE names otherwise than their cells: `UNIT_CAP_schematic`
    for s in subs.iter().filter(|s| s.name != s.cell) {
        map.entry(s.name.clone()).or_insert_with(|| s.cell.clone());
    }
    let none = BTreeMap::new();
    // instances of children the test has as Verilog-A: the same instance, master and parameters,
    // the same nets in the module's order of ports
    // (a circuit of another view carries the Verilog-A modules of cells without a schematic: their
    // instances may connect the module otherwise than rnl-virtuoso wrote them, in the order of the
    // symbol's pins, and give it parameters)
    let is_va = |m: &str| {
        va.contains(m) && (ckt.uses.contains_key(m) || ckt.other.is_some()) && !subs.iter().any(|s| s.name == m)
    };
    let mut ade_rest: Vec<&String> = Vec::new();
    for st in &sub.body {
        let Some((name, nodes, master)) = instance(st).filter(|(_, _, m)| is_va(m)) else {
            ade_rest.push(st);
            continue;
        };
        let Some(other) =
            ckt.body.iter().find(|x| instance(x).is_some_and(|(n, _, m)| bits(&n) == bits(&name) && m == master))
        else {
            why.push(format!("{}: no instance {name} of {master} in {}", sub.name, ckt.name));
            return false;
        };
        let (their_name, theirs, _) = instance(other).unwrap();
        // the parameters: what follows the master
        let params = |t: &str| {
            let after = t.rfind(')').map(|i| t[i + 1..].trim_start()).unwrap_or("");
            renamed(after.strip_prefix(master.as_str()).unwrap_or(after), &map)
        };
        let ours: Vec<String> = nodes.iter().map(|n| bits(map.get(n).unwrap_or(n))).collect();
        let theirs: Vec<String> = theirs.iter().map(|n| bits(n)).collect();
        let mut perm = Vec::new();
        for n in &ours {
            match theirs.iter().enumerate().filter(|(_, t)| *t == n).map(|(j, _)| j).collect::<Vec<_>>().as_slice() {
                [j] if !perm.contains(j) => perm.push(*j),
                _ => {
                    why.push(format!(
                        "{}: {name} of {master} connects the net {n} otherwise than in {}",
                        sub.name, ckt.name
                    ));
                    return false;
                }
            }
        }
        if perm.len() != theirs.len() {
            why.push(format!("{}: {name} of {master} differs from the one in {}", sub.name, ckt.name));
            return false;
        }
        // the parameters of the Verilog-A view's instance (its CDF) go with the model; the
        // schematic's instance may have none
        let given = params(st);
        if !params(other).trim().is_empty() && params(other) != given {
            why.push(format!("{}: {name} of {master} has other parameters than the one in {}", sub.name, ckt.name));
            return false;
        }
        let raw = st.rfind(')').map(|i| st[i + 1..].trim()).unwrap_or("");
        let raw = raw.strip_prefix(master.as_str()).unwrap_or(raw).trim().to_string();
        // (parameters the circuit's instance has already need no subcircuit around the module)
        let raw = if params(other).trim().is_empty() { raw } else { String::new() };
        if !ckt.uses.contains_key(&master) {
            f.pins.insert((ckt.name.clone(), their_name.clone()), (master.clone(), perm, raw));
            continue;
        }
        let key = (ckt.name.clone(), master.clone());
        if f.bound.get(&key).is_some_and(|(p, r)| *p != perm || *r != raw) {
            why.push(format!("{}: the instances of {master} connect or set it in different ways", sub.name));
            return false;
        }
        f.bound.insert(key, (perm, raw));
    }
    let mut a: Vec<String> = ade_rest.iter().map(|s| renamed(s, &map)).collect();
    let mut b: Vec<String> = ckt
        .body
        .iter()
        .filter(|s| !instance(s).is_some_and(|(_, _, m)| is_va(&m)))
        .map(|s| renamed(s, &none))
        .collect();
    a.sort();
    b.sort();
    if a != b {
        let only_a: Vec<&String> = a.iter().filter(|x| !b.contains(x)).collect();
        let only_b = b.iter().filter(|x| !a.contains(x)).count();
        why.push(format!(
            "{}: {} statement(s) only in the ADE netlist (such as '{}'), {} only in {}",
            sub.name,
            only_a.len(),
            only_a.first().map(|s| s.as_str()).unwrap_or(""),
            only_b,
            ckt.name
        ));
        return false;
    }
    for st in &sub.body {
        let Some((_, _, master)) = instance(st) else { continue };
        let Some(child) = subs.iter().find(|s| s.name == master) else {
            // a subcircuit of the circuit that the ADE netlist does not define as one: the test
            // binds that cell to another view (a config view: Verilog-A, a netlist, a layout
            // extraction), so it does not simulate this circuit
            if ckt.uses.contains_key(&master) {
                if va.contains(&master) {
                    continue;
                }
                why.push(format!(
                    "{}: the test simulates {master} with another view than its schematic (a config view binds it)",
                    ckt.name
                ));
                return false;
            }
            continue;
        };
        let cell = child.cell.as_str();
        if let Some(view) = child.other_view() {
            if !ckt.uses.contains_key(cell) {
                why.push(format!("{}: {cell} is not in the uses of {}", sub.name, ckt.name));
                return false;
            }
            match m.views.get(&child.name) {
                Some(Ok(c)) => {
                    if !same_va(child, c, m, f, why) {
                        return false;
                    }
                    let key = (ckt.name.clone(), cell.to_string());
                    if f.viewed.get(&key).is_some_and(|n| *n != c.name) {
                        why.push(format!("{}: the test simulates {cell} with different views", ckt.name));
                        return false;
                    }
                    f.viewed.insert(key, c.name.clone());
                }
                Some(Err(e)) => {
                    why.push(e.clone());
                    return false;
                }
                None => {
                    why.push(format!("{}: the test simulates {cell} with its view {view}", ckt.name));
                    return false;
                }
            }
            continue;
        }
        let Some(c) = ckt.uses.get(cell).and_then(|n| ckts.iter().find(|c| &c.name == n)) else {
            if ckt.uses.contains_key(cell) {
                why.push(format!("{}: the circuit {} of its uses is not in the library", ckt.name, cell));
                return false;
            }
            // a cell the circuit has as a device, such as a standard cell, which ADE netlists
            // from the schematic of its library: not part of the design
            continue;
        };
        if !same_va(child, c, m, f, why) {
            return false;
        }
    }
    true
}

/// Children a test simulates with another view than their schematic: (circuit, subcircuit) to
/// the circuit of that view ([`Other`]).
type Viewed = BTreeMap<(String, String), String>;

/// Instances of Verilog-A modules in circuits of other views: (circuit, instance) to the module,
/// the order of its ports (as in [`Bound`]) and the parameters ADE gives it.
type Pins = BTreeMap<(String, String), Pin>;

/// A module, the order of its ports and the parameters given.
type Pin = (String, Vec<usize>, String);

/// What matching a circuit found.
#[derive(Debug, Default)]
struct Found {
    bound: Bound,
    viewed: Viewed,
    pins: Pins,
}

/// The circuit of a cell's schematic in the library: of several generations the one no other
/// has as its base; not a variant.
fn schematic_of<'a>(cell: &str, ckts: &'a [Ckt]) -> Option<&'a Ckt> {
    let found: Vec<&Ckt> = ckts.iter().filter(|c| c.subckt == cell && !c.variant && c.other.is_none()).collect();
    let last: Vec<&Ckt> =
        found.iter().copied().filter(|c| !found.iter().any(|o| o.base.as_deref() == Some(&c.name))).collect();
    match last.as_slice() {
        [c] => Some(c),
        _ => None,
    }
}

/// Another view of a cell as a circuit to match: the export of rnl-virtuoso in
/// `<root>/<view>/<cell>`, with the interface of the cell's schematic.
fn read_other(root: &Path, sub: &Sub, ckts: &[Ckt]) -> Result<Ckt, String> {
    let view = sub.other_view().unwrap_or_default();
    let cell = &sub.cell;
    let dir = root.join(view).join(cell);
    if !dir.is_dir() {
        return Err(format!(
            "the test simulates {cell} with its view {view}: export that view with rnl-virtuoso into {} (--other-views)",
            dir.display()
        ));
    }
    let export = crate::export::read(&dir)?;
    let def = export
        .definitions
        .iter()
        .find(|d| &d.cell == cell)
        .ok_or(format!("{}: the export does not define {cell}", dir.display()))?;
    if let Some(v) = export.view.as_deref().filter(|v| *v != view) {
        return Err(format!("{}: an export of the view {v}, not {view}", dir.display()));
    }
    let text = std::fs::read_to_string(dir.join(&def.file)).map_err(|e| format!("{}: {e}", def.file))?;
    let ade = read_ade(&text).map_err(|e| format!("{}: {e}", def.file))?;
    let s = ade.subs.iter().find(|s| s.name == def.subcircuit).ok_or(format!("{}: no subcircuit {cell}", def.file))?;
    let sch = schematic_of(cell, ckts).ok_or(format!("{cell}: no circuit of its schematic in the library"))?;
    // rnl-virtuoso writes the ports of a view it exports alone in the view's own order: the
    // circuit has them in the schematic's, its interface's (view_draft)
    if s.ports.len() != sch.ports.len() || !same_names(&s.ports, &sch.ports) {
        return Err(format!("the view {view} of {cell} has other ports than its schematic"));
    }
    let mut uses = BTreeMap::new();
    for st in &s.body {
        if let Some((_, _, master)) = instance(st) {
            if let Some(c) = schematic_of(&master, ckts) {
                uses.insert(master, c.name.clone());
            }
        }
    }
    Ok(Ckt {
        name: format!("view:{cell}/{view}"),
        ifc: sch.ifc.clone(),
        subckt: s.name.clone(),
        ports: sch.ports.clone(),
        body: s.body.clone(),
        uses,
        base: None,
        variant: true,
        other: Some(Other {
            cell: cell.clone(),
            view: view.to_string(),
            dir,
            file: def.file.clone(),
            schematic: sch.name.clone(),
        }),
    })
}

/// Children a test simulates as Verilog-A: (circuit, subcircuit) to the order of the module's ports
/// and the parameters its instances give it.
type Bound = BTreeMap<(String, String), (Vec<usize>, String)>;

/// Whether two lists of ports have the same names, bus bits spelled either way.
fn same_names(a: &[String], b: &[String]) -> bool {
    let x: BTreeSet<String> = a.iter().map(|p| bits(p)).collect();
    let y: BTreeSet<String> = b.iter().map(|p| bits(p)).collect();
    x.len() == a.len() && x == y
}

/// Every subcircuit of the ADE netlist reachable from `name`.
fn tree(name: &str, subs: &[Sub], out: &mut BTreeSet<String>) {
    if !out.insert(name.to_string()) {
        return;
    }
    if let Some(s) = subs.iter().find(|s| s.name == name) {
        for st in &s.body {
            if let Some((_, _, m)) = instance(st) {
                if subs.iter().any(|s| s.name == m) {
                    tree(&m, subs, out);
                }
            }
        }
    }
}

/// The name of each analysis of the netlist by its type: `pss pss fund=…` gives pss → pss.
fn analyses_of(top: &[Top]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for t in top {
        let w = words(&t.text);
        let Some(name) = w.first() else { continue };
        let ty = if w.get(1).map(String::as_str) == Some("(") {
            w.iter().position(|x| x == ")").and_then(|i| w.get(i + 1))
        } else {
            w.get(1)
        };
        if let Some(ty) = ty {
            if ANALYSES.contains(&ty.as_str()) {
                out.entry(ty.clone()).or_insert(name.clone());
            }
        }
    }
    out
}

pub fn config_str(n: Option<&Node>) -> Option<String> {
    match n.map(|n| &n.value) {
        Some(Value::Str(s)) => Some(s.clone()),
        Some(Value::Int(i)) => Some(i.to_string()),
        Some(Value::Float(f)) => Some(yaml::number_text(*f)),
        _ => None,
    }
}

fn number_text(n: &Node) -> Option<String> {
    match &n.value {
        Value::Int(i) => Some(i.to_string()),
        Value::Float(f) => Some(yaml::number_text(*f)),
        _ => None,
    }
}

/// The unit of a calculator expression, when its outermost function tells it.
pub fn guess_unit(expr: &str) -> Option<&'static str> {
    use calc::{Arg, E};
    fn first(args: &[Arg]) -> Option<&E> {
        args.iter().find_map(|a| match a {
            Arg::Pos(e) => Some(e),
            _ => None,
        })
    }
    fn unit(e: &E) -> Option<&'static str> {
        match e {
            E::Call(f, args) => match f.as_str() {
                "VT" | "VS" | "VDC" | "VF" | "VN" | "v" | "VTIMEAVG" => Some("V"),
                "IT" | "IS" | "IDC" | "IF" | "i" => Some("A"),
                "delay" | "riseTime" | "fallTime" | "period" | "cross" | "settlingTime" | "overshoot_time" => Some("s"),
                "freq" | "frequency" | "bandwidth" | "gainBwProd" | "unityGainFreq" | "unityGain" => Some("Hz"),
                "dB20" | "dB10" | "db" | "db10" | "db20" | "gainMargin" | "dBm" => Some("dB"),
                "phaseMargin" | "phaseDeg" => Some("deg"),
                "integ" => match first(args).and_then(unit) {
                    Some("A") => Some("C"),
                    _ => None,
                },
                "value" | "average" | "ymax" | "ymin" | "rms" | "peakToPeak" | "abs" | "mag" | "clip" | "sample"
                | "leafValue" | "dft" | "max" | "min" | "real" => first(args).and_then(unit),
                _ => None,
            },
            E::Neg(x) => unit(x),
            E::Bin('+' | '-', a, b) => match (unit(a), unit(b)) {
                (Some(x), Some(y)) if x == y => Some(x),
                _ => None,
            },
            _ => None,
        }
    }
    calc::parse(expr).ok().as_ref().and_then(unit)
}

/// The inputs of one test.
pub struct TestInput<'a> {
    pub test: &'a Test,
    /// The text of the netlist ADE writes for it.
    pub netlist: &'a str,
    /// An export of the testbench cell by rnl-virtuoso, for its drawing.
    pub drawing: Option<&'a Path>,
}

/// The configuration of a test: `tests.<test>.<key>`, else `<key>` at the top.
fn cfg_get<'a>(cfg: Option<&'a Node>, test: &str, key: &str) -> Option<&'a Node> {
    let cfg = cfg?;
    cfg.get("tests").and_then(|t| t.get(test)).and_then(|t| t.get(key)).or_else(|| cfg.get(key))
}

/// Export one test of the view as a testbench draft (nothing is written here).
pub fn export(sh: &Shared, input: &TestInput) -> Result<TestOut, String> {
    let test = input.test;
    let setup = sh.setup;
    let mut notes = Vec::new();
    let mut skipped = Vec::new();
    let ade = read_ade(input.netlist)?;
    // Verilog-A that the testbench itself uses is carried; other included files are not
    let mut va_files: Vec<(String, String, Vec<String>)> = Vec::new(); // (path, text, modules)
    for st in &ade.others {
        let w = words(st);
        let path = w.get(1).map(|p| unquote(p)).unwrap_or_default();
        if !w[0].eq_ignore_ascii_case("ahdl_include") {
            return Err(format!("the netlist includes {path}, a file this tool does not carry (DSPF and the like)"));
        }
        let Some(root) = sh.veriloga else {
            return Err(format!(
                "the netlist includes the Verilog-A file {path}; give the directory of Verilog-A files with --veriloga"
            ));
        };
        let local = root.join(path.trim_start_matches('/'));
        let text = std::fs::read_to_string(&local).map_err(|e| format!("{}: {e}", local.display()))?;
        let modules: Vec<String> = text
            .lines()
            .filter_map(|l| l.trim_start().strip_prefix("module "))
            .filter_map(|r| r.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next())
            .map(String::from)
            .collect();
        for l in text.lines() {
            if let Some(inc) = l.trim_start().strip_prefix("`include") {
                let f = inc.trim().trim_matches('"');
                if !["disciplines.vams", "constants.vams", "discipline.h", "constants.h"].contains(&f) {
                    return Err(format!("{path} includes {f}, which this tool does not carry"));
                }
            }
        }
        va_files.push((path, text, modules));
    }
    // Verilog-A of libraries not exported: module -> library
    let mut skipped_mods: BTreeMap<String, String> = BTreeMap::new();
    let mut va_models: Vec<VaModel> = Vec::new();
    for (path, text, modules) in &va_files {
        let Some((lib, cell)) = va_library(path).filter(|(l, _)| sh.skip_libs.contains(l)) else { continue };
        for m in modules {
            skipped_mods.insert(m.clone(), lib.clone());
        }
        let h =
            toa_core::hash::digest(toa_core::hash::Algorithm::Sha256, text.as_bytes()).map_err(|e| format!("{e:?}"))?;
        let mut name = format!("{cell}.va");
        let mut k = 2;
        while va_models.iter().any(|v| v.name.eq_ignore_ascii_case(&name)) {
            name = format!("{cell}_{k}.va");
            k += 1;
        }
        va_models.push(VaModel {
            name,
            path: path.clone(),
            sha256: toa_core::hash::hex(&h),
            matches: modules.iter().map(|m| format!("module {m}")).collect(),
        });
    }
    let modelled: BTreeSet<&str> = test.models.iter().map(|(f, _)| f.as_str()).collect();
    let corner_files: BTreeSet<&str> =
        setup.corners.iter().flat_map(|c| c.models.iter().map(|m| m.file.as_str())).collect();
    for (file, _) in &ade.models {
        if !modelled.contains(file.as_str()) && !corner_files.contains(file.as_str()) {
            return Err(format!(
                "the netlist includes {}, which is no model file of the test: a stimulus or other file this tool does not carry",
                file.rsplit('/').next().unwrap_or(file)
            ));
        }
    }

    // The block measured: an instance whose master is a circuit of the library.
    let ckts = read_ckts(sh.entries);
    let va_modules: BTreeSet<String> = va_files.iter().flat_map(|(_, _, ms)| ms.iter().cloned()).collect();
    // subcircuits netlisted from other views: each as a circuit, from its export
    let mut views: BTreeMap<String, Result<Ckt, String>> = BTreeMap::new();
    for s in &ade.subs {
        if let Some(v) = s.other_view() {
            let c = match sh.other_views {
                _ if is_extracted(v) => Err(format!(
                    "the test simulates {} with its view {v}, a layout extraction, which this tool does not export",
                    s.cell
                )),
                Some(root) => read_other(root, s, &ckts),
                None => Err(format!(
                    "the test simulates {} with its view {v}: export that view with rnl-virtuoso and give the exports with --other-views",
                    s.cell
                )),
            };
            views.insert(s.name.clone(), c);
        }
    }
    let m = Match { subs: &ade.subs, ckts: &ckts, va: &va_modules, views: &views };
    let mut bound: Bound = BTreeMap::new();
    let mut viewed: Viewed = BTreeMap::new();
    let mut pins: Pins = BTreeMap::new();
    let mut dut: Option<(Vec<String>, String, Ckt)> = None;
    let mut why = Vec::new();
    for t in &ade.top {
        let Some((name, nodes, master)) = instance(&t.text) else { continue };
        let Some(sub) = ade.subs.iter().find(|s| s.name == master) else { continue };
        if nodes.len() != sub.ports.len() {
            why.push(format!(
                "{name} has {} nodes, the subcircuit {master} {} ports: its symbol and schematic differ",
                nodes.len(),
                sub.ports.len()
            ));
            continue;
        }
        // the block in another view: that view's circuit
        let found: Vec<&Ckt> = match views.get(&master) {
            Some(Ok(c)) => vec![c],
            Some(Err(e)) => {
                why.push(e.clone());
                continue;
            }
            // (not a variant: the test makes its own again, with the same name)
            None => ckts.iter().filter(|c| c.subckt == sub.cell && !c.variant).collect(),
        };
        if found.is_empty() {
            why.push(format!("{master}: no circuit of the library defines it"));
            continue;
        }
        let mut found_of: BTreeMap<String, Found> = BTreeMap::new();
        let matching: Vec<&Ckt> = found
            .into_iter()
            .filter(|c| {
                let mut f = Found::default();
                let ok = same_va(sub, c, &m, &mut f, &mut why);
                found_of.insert(c.name.clone(), f);
                ok
            })
            .collect();
        if matching.is_empty() {
            continue;
        }
        // several generations of one circuit: the one no other has as its base
        let chosen: Vec<&Ckt> =
            matching.iter().copied().filter(|c| !matching.iter().any(|o| o.base.as_deref() == Some(&c.name))).collect();
        let [c] = chosen.as_slice() else {
            let names: Vec<&str> = matching.iter().map(|c| c.name.as_str()).collect();
            return Err(format!("{master}: several circuits of the library match ({})", names.join(", ")));
        };
        match &mut dut {
            // several instances of the block: each is an instance of the socket (14.3)
            Some((names, m, d)) if *m == master && d.name == c.name => names.push(name.clone()),
            Some((n, m, _)) => {
                return Err(format!("two instances are blocks of the library: {} ({m}) and {name} ({master})", n[0]))
            }
            None => {
                Found { bound, viewed, pins } = found_of.remove(&c.name).unwrap_or_default();
                dut = Some((vec![name.clone()], master.clone(), (*c).clone()))
            }
        }
    }
    let Some((dut_insts, socket, ckt)) = dut else {
        // instances of cells that the netlist does not define: bound to a netlist, an extracted
        // view or Verilog-A, so no circuit of the library can be what the test simulates
        for t in &ade.top {
            let Some((name, _, master)) = instance(&t.text) else { continue };
            if !ade.subs.iter().any(|s| s.name == master)
                && !crate::convert::is_primitive(&master)
                && !ANALYSES.contains(&master.as_str())
            {
                why.push(format!("{name} is an instance of {master}, which the netlist does not define as a subcircuit (a netlist, extracted or Verilog-A view)"));
            }
        }
        for (f, _) in &ade.models {
            if f.contains(".pex.") || f.ends_with(".dspf") || f.ends_with(".spf") {
                why.push(format!("it includes the post-layout netlist {}", f.rsplit('/').next().unwrap_or(f)));
            }
        }
        if why.is_empty() {
            why.push("it instantiates no subcircuit".into());
        }
        return Err(format!("no instance of the testbench is a circuit of the library: {}", why.join("; ")));
    };
    let ifc_entry = sh
        .entries
        .iter()
        .find(|e| e.name == ckt.ifc)
        .ok_or(format!("the interface {} of {} is not in the library", ckt.ifc, ckt.name))?;
    let module = match &ifc_entry.type_file {
        Some(Ok(t)) => t.get("module").and_then(Node::as_str).unwrap_or_default().to_string(),
        _ => return Err(format!("{}: no readable ifc.yaml", ckt.ifc)),
    };
    // subcircuits the test simulates as Verilog-A: a circuit of each model, and a variant of each
    // circuit above it; the test measures the variant of the block (13.1)
    let (dut_name, extra) = if bound.is_empty() && viewed.is_empty() && ckt.other.is_none() {
        (ckt.name.clone(), Vec::new())
    } else {
        let mut all = ckts.clone();
        all.extend(views.values().filter_map(|v| v.as_ref().ok()).cloned());
        let (n, d) = variants(
            sh,
            &all,
            &ckt,
            &Found { bound: bound.clone(), viewed: viewed.clone(), pins },
            &va_files,
            &skipped_mods,
        )?;
        let mut list: Vec<String> = bound.keys().map(|(_, m)| format!("{m} as Verilog-A")).collect();
        list.dedup();
        let mut shown = BTreeSet::new();
        let others = viewed.values().filter_map(|n| all.iter().find(|c| &c.name == n));
        for o in others.chain(ckt.other.is_some().then_some(&ckt)) {
            if let Some(x) = &o.other {
                if shown.insert(o.name.clone()) {
                    list.push(format!("{} with its view {}", x.cell, x.view));
                }
            }
        }
        notes.push(format!("the test simulates {}: it measures the circuit {n}", list.join(", ")));
        (n, d)
    };
    // Verilog-A modules that circuits of other views carry
    let carried: BTreeSet<String> = views
        .values()
        .filter_map(|v| v.as_ref().ok())
        .filter(|c| c.name == ckt.name || viewed.values().any(|n| *n == c.name))
        .flat_map(|c| {
            c.body.iter().filter_map(|st| instance(st).map(|(_, _, m)| m)).filter(|m| !c.uses.contains_key(m))
        })
        .filter(|m| va_modules.contains(m) && !skipped_mods.contains_key(m))
        .collect();
    // the modules of libraries not exported that circuits of other views instantiate: devices
    let mut devices: Vec<(String, String, Vec<String>)> = Vec::new();
    for c in views.values().filter_map(|v| v.as_ref().ok()) {
        if !(c.name == ckt.name || viewed.values().any(|n| *n == c.name)) {
            continue;
        }
        for m in c.body.iter().filter_map(|st| instance(st).map(|(_, _, m)| m)) {
            let Some(lib) = skipped_mods.get(&m) else { continue };
            if devices.iter().any(|(_, d, _)| *d == m) {
                continue;
            }
            let text = va_files.iter().find(|(_, _, ms)| ms.contains(&m)).map(|(_, t, _)| t.as_str()).unwrap_or("");
            let ports = va_port_bits(text, &m).ok_or(format!("cannot read the ports of the Verilog-A module {m}"))?;
            devices.push((lib.clone(), m, ports));
        }
    }
    let mut dropped = BTreeSet::new();
    tree(&socket, &ade.subs, &mut dropped);
    // a Verilog-A module inside the block measured: the test simulates another circuit
    for s in ade.subs.iter().filter(|s| dropped.contains(&s.name)) {
        for st in &s.body {
            if let Some((_, _, m)) = instance(st) {
                if bound.keys().any(|(_, b)| *b == m) || carried.contains(&m) || skipped_mods.contains_key(&m) {
                    continue;
                }
                if let Some((p, _, _)) = va_files.iter().find(|(_, _, ms)| ms.contains(&m)) {
                    return Err(format!(
                        "the test simulates {m} inside the block measured with Verilog-A ({}), not with its schematic (a config view binds it)",
                        p.rsplit('/').nth(2).unwrap_or(p)
                    ));
                }
            }
        }
    }
    // the Verilog-A files of the testbench, named after their cells: `<dir>/<cell>/veriloga/veriloga.va`
    let mut va_out: Vec<(String, Vec<u8>)> = Vec::new();
    // (modules the testbench instantiates itself, outside the block: a file only the circuits of
    // other views instantiate goes with them)
    let mut outside: BTreeSet<String> = BTreeSet::new();
    let bodies = ade.subs.iter().filter(|s| !dropped.contains(&s.name)).flat_map(|s| s.body.iter());
    for st in ade.top.iter().map(|t| &t.text).chain(bodies) {
        if let Some((_, _, m)) = instance(st) {
            outside.insert(m);
        }
    }
    let theirs = |ms: &[String]| {
        ms.iter().any(|m| carried.contains(m)) && ms.iter().all(|m| carried.contains(m) || !outside.contains(m))
    };
    let skipped_file = |ms: &[String]| ms.iter().any(|m| skipped_mods.contains_key(m));
    for (path, text, _) in va_files
        .iter()
        .filter(|(_, _, ms)| !ms.iter().any(|m| bound.keys().any(|(_, b)| b == m)) && !theirs(ms) && !skipped_file(ms))
    {
        let name = va_name(path, &va_out).trim_start_matches("veriloga/").to_string();
        if path.contains("/dfII/samples/") {
            notes.push(format!(
                "the Verilog-A file {name} comes from the samples of the simulator; its licence is the vendor's"
            ));
        }
        va_out.push((format!("veriloga/{name}"), text.clone().into_bytes()));
    }
    // Nodes inside the block measured that the testbench names become probes: from the
    // configuration (probe: net), else named after the net.
    let mut net_probe: BTreeMap<String, String> = BTreeMap::new();
    if let Some(map) = cfg_get(sh.cfg, &test.name, "probes").and_then(Node::as_map) {
        for (k, v) in map {
            let net = config_str(Some(v)).ok_or(format!("probes/{}: the net of the probe, a string", k.text))?;
            if !names::is_pin_name(&k.text) {
                return Err(format!("the probe name {} is not of the form [a-zA-Z][a-zA-Z0-9_]*", k.text));
            }
            net_probe.insert(net, k.text.clone());
        }
    }
    let mut inside: BTreeSet<String> = BTreeSet::new();
    let mut scan = |text: &str| {
        let mut sink = Vec::new();
        probe_all(text, &dut_insts, &net_probe, &mut sink, &mut inside);
    };
    for t in &ade.top {
        scan(&t.text);
    }
    for s in ade.subs.iter().filter(|s| !dropped.contains(&s.name)) {
        for b in &s.body {
            scan(b);
        }
    }
    for path in &inside {
        let net = path.split_once('.').map(|(_, n)| n.to_string()).unwrap_or_default();
        if net_probe.contains_key(&net) {
            continue;
        }
        let mut name = names::identifier(&net);
        while net_probe.values().any(|p| p.eq_ignore_ascii_case(&name)) {
            name.push('_');
        }
        notes.push(format!("the net {net} inside the block measured is the probe {name}"));
        net_probe.insert(net, name);
    }

    // Parameters: the design variables the testbench's own statements use, with their nominal
    // values as defaults; the circuit's own uses of design variables are noted.
    let mut used_words = BTreeSet::new();
    for t in &ade.top {
        for w in t.text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            used_words.insert(w.to_string());
        }
    }
    for s in ade.subs.iter().filter(|s| !dropped.contains(&s.name)) {
        for st in &s.body {
            for w in st.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
                used_words.insert(w.to_string());
            }
        }
    }
    // words of the parameter values of the circuit's statements (after `=`), not its nodes
    let mut dut_words = BTreeSet::new();
    for s in ade.subs.iter().filter(|s| dropped.contains(&s.name)) {
        for st in &s.body {
            let after = st.rfind(')').map(|i| &st[i + 1..]).unwrap_or(st);
            for part in after.split_whitespace().filter_map(|p| p.split_once('=').map(|(_, v)| v)) {
                for w in part.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
                    dut_words.insert(w.to_string());
                }
            }
        }
    }
    // a design variable used by another one that the testbench uses is used too (VDD1P8="1.8*vscale")
    loop {
        let more: Vec<String> = ade
            .parameters
            .iter()
            .filter(|(k, _)| used_words.contains(k))
            .flat_map(|(_, v)| {
                v.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map(String::from).collect::<Vec<_>>()
            })
            .filter(|w| !w.is_empty() && !used_words.contains(w) && ade.parameters.iter().any(|(k, _)| k == w))
            .collect();
        if more.is_empty() {
            break;
        }
        used_words.extend(more);
    }
    let mut parameters: Vec<(String, Y)> = Vec::new();
    for (name, ade_value) in &ade.parameters {
        if dut_words.contains(name) {
            notes.push(format!(
                "the circuit measured uses the design variable {name}: a circuit fixes it as a number (13.2), \
                 and the circuit exported by rnl-virtuoso still names it"
            ));
        }
        if !used_words.contains(name) {
            if !dut_words.contains(name) {
                notes.push(format!("the design variable {name} is not used by the testbench: left out"));
            }
            continue;
        }
        if !names::is_subckt_name(name) {
            return Err(format!("the design variable {name} is not a name a testbench parameter can have"));
        }
        // the nominal: the value ADE netlists for the nominal point, which already follows
        // Maestro's precedence (global over the test's own; the first value of a sweep)
        let ade_value = ade_value.trim_matches('"');
        let default = match maestro::number(ade_value) {
            Some(n) => Y::num(n),
            None => {
                notes.push(format!("the default of {name} is the expression {ade_value}"));
                Y::s(ade_value)
            }
        };
        parameters.push((name.clone(), default));
    }

    // ADE's order of the ports of the block, when it differs from the circuit's: for each port of
    // the circuit, its place in ADE's
    let reorder: Option<Vec<usize>> = ade.subs.iter().find(|s| s.name == socket).and_then(|s| {
        let a: Vec<String> = s.ports.iter().map(|p| bits(p)).collect();
        let b: Vec<String> = ckt.ports.iter().map(|p| bits(p)).collect();
        (a != b && same_names(&s.ports, &ckt.ports))
            .then(|| b.iter().filter_map(|p| a.iter().position(|q| q == p)).collect())
    });
    // The testbench netlist.
    let mut temp: Option<String> = None;
    let mut body: Vec<String> = Vec::new();
    let mut after_instances = None;
    for t in &ade.top {
        let w = words(&t.text);
        let first = w.first().cloned().unwrap_or_default();
        let lower = first.to_ascii_lowercase();
        if lower == "simulator" || lower == "global" {
            continue;
        }
        if w.get(1).map(String::as_str) == Some("options") {
            for x in &w {
                if let Some(v) = x.strip_prefix("temp=") {
                    temp = Some(v.to_string());
                }
            }
            if after_instances.is_none() {
                after_instances = Some(body.len());
            }
            // a path relative to ADE's run directory, outside the object; and temp, an option the
            // testbench declares and so does not set (14.3)
            let mut lines = t.lines.clone();
            for l in &mut lines {
                for key in ["sensfile=", "temp="] {
                    let at = l
                        .match_indices(key)
                        .map(|(i, _)| i)
                        .find(|&i| i == 0 || l.as_bytes()[i - 1].is_ascii_whitespace());
                    if let Some(i) = at {
                        let rest = &l[i..];
                        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                        l.replace_range(i..i + end, "");
                    }
                }
            }
            body.extend(lines);
            continue;
        }
        if ANALYSES.contains(&w.get(1).map(String::as_str).unwrap_or("")) && after_instances.is_none() {
            after_instances = Some(body.len());
        }
        // an instance of the block whose ports ADE orders otherwise than the circuit: its nodes
        // in the circuit's order, so that the socket's ports are the interface's pins in order
        if let (Some((name, nodes, master)), Some(order)) = (instance(&t.text), &reorder) {
            if master == socket && dut_insts.contains(&name) {
                if nodes.len() != order.len() {
                    return Err(format!(
                        "{name} has {} nodes, the subcircuit {socket} {} ports: its symbol and schematic differ",
                        nodes.len(),
                        order.len()
                    ));
                }
                let new: Vec<&str> = order.iter().map(|&k| nodes[k].as_str()).collect();
                let rest = t.text[t.text.find(')').map(|i| i + 1).unwrap_or(0)..].trim_start();
                body.push(format!("{name} ({}) {rest}", new.join(" ")));
                notes.push(format!("the nodes of {name} are put in the order of the ports of {}", ckt.name));
                continue;
            }
        }
        body.extend(t.lines.clone());
    }
    for s in ade.subs.iter().filter(|s| !dropped.contains(&s.name)) {
        notes.push(format!(
            "the subcircuit {} is part of the testbench, not of the block measured: kept in tb.scs",
            s.name
        ));
    }

    // Draft name computed here so notes (such as missing --drawing) can name it directly.
    let mut short = short_name(sh.cell, &test.name);
    if let Some(v) = sh.view_tag {
        short = tagged(&short, sh.cell, v);
    }
    let tag = names::tags(std::slice::from_ref(&short)).remove(0);
    let draft_name = format!("tbn_draft-{tag}");

    // The drawing, from rnl-virtuoso.
    let mut header: Vec<String> = Vec::new();
    let mut drawing: Vec<String> = Vec::new();
    let mut packages: Vec<(String, Vec<u8>)> = Vec::new();
    let has_drawing = if let Some(dir) = input.drawing {
        let merged = merge_drawing(dir, &module, &body, &dut_insts, &ade.subs, &dropped, &va_files, &mut notes)?;
        header = merged.header;
        drawing = merged.drawing;
        packages = merged.packages;
        true
    } else {
        let tb_cell_ref = if test.lib.is_empty() { test.cell.clone() } else { format!("{}/{}", test.lib, test.cell) };
        notes.push(format!(
            "testbench {draft_name} has no schematic drawing: export {tb_cell_ref} with rnl-virtuoso and pass --drawing {}=<dir>",
            test.cell
        ));
        false
    };

    let mut used_probes: Vec<String> = Vec::new();
    let mut left: BTreeSet<String> = BTreeSet::new();
    for l in body.iter_mut() {
        *l = probe_all(l, &dut_insts, &net_probe, &mut used_probes, &mut left);
    }
    let mut sub_lines: Vec<String> = Vec::new();
    for s in ade.subs.iter().filter(|s| !dropped.contains(&s.name)) {
        sub_lines.push(format!("subckt {} {}", s.name, s.ports.join(" ")));
        for b in &s.body {
            sub_lines.push(format!("    {}", probe_all(b, &dut_insts, &net_probe, &mut used_probes, &mut left)));
        }
        sub_lines.push(format!("ends {}", s.name));
    }
    let probes: Vec<(String, String)> = used_probes
        .iter()
        .map(|p| (p.clone(), net_probe.iter().find(|(_, q)| *q == p).map(|(n, _)| n.clone()).unwrap_or_default()))
        .collect();

    let mut tb = Vec::new();
    tb.push(format!(
        "// The test {} of the Maestro view {}, exported by toa-virtuoso: the testbench of the module {module}.",
        test.name, sh.source
    ));
    tb.extend(header.iter().cloned());
    tb.push("simulator lang=spectre".into());
    tb.push("global 0".into());
    // the parameters are declared with the conditions of each run (7.6), not here
    let split = after_instances.unwrap_or(body.len());
    tb.extend(body[..split].iter().cloned());
    tb.extend(drawing.iter().cloned());
    tb.extend(body[split..].iter().cloned());
    tb.extend(sub_lines);
    for (f, _) in &va_out {
        tb.push(format!("ahdl_include \"{f}\""));
    }
    let tb_text = tb.join("\n") + "\n";

    // Metrics.
    let analyses = analyses_of(&ade.top);
    let ran: BTreeSet<&str> = test.analyses.iter().map(String::as_str).collect();
    let cfg_metrics = cfg_get(sh.cfg, &test.name, "metrics");
    let mut signals: BTreeSet<String> = BTreeSet::new();
    let mut missing = Vec::new();
    let mut metrics: Vec<Metric> = Vec::new();
    let mut candidates: Vec<(String, Option<String>, Option<String>)> = test
        .outputs
        .iter()
        .filter_map(|o| o.expression.clone().map(|e| (o.unique.clone(), Some(e), o.name.clone())))
        .collect();
    for (k, c) in cfg_metrics.and_then(Node::as_map).unwrap_or(&[]) {
        if test.outputs.iter().any(|o| o.unique == k.text) {
            continue;
        }
        if c.get("expression").is_some() {
            candidates.push((k.text.clone(), None, Some(k.text.clone())));
        }
    }
    for (unique, ade_expr, name) in &candidates {
        let conf = cfg_metrics.and_then(|m| m.get(unique));
        let Some(expr) = conf.and_then(|c| config_str(c.get("expression"))).or_else(|| ade_expr.clone()) else {
            continue;
        };
        let py = match calc::to_python(&expr) {
            Ok(p) => p,
            Err(e) => {
                skipped.push((unique.clone(), format!("not translated: {e}; write it by hand")));
                continue;
            }
        };
        let not_run: Vec<&String> = py.analyses.iter().filter(|a| !ran.contains(a.as_str())).collect();
        if !not_run.is_empty() {
            let list: Vec<&str> = not_run.iter().map(|s| s.as_str()).collect();
            skipped
                .push((unique.clone(), format!("needs the analysis {}, which the test does not run", list.join(", "))));
            continue;
        }
        let mut unnamed = false;
        let id_src = match conf.and_then(|c| config_str(c.get("id"))).or_else(|| name.clone()) {
            Some(i) => i,
            // with the defaults, an output without a name gets one by its place among the outputs
            None if sh.defaults => {
                unnamed = true;
                let k = test.outputs.iter().position(|o| o.unique == *unique).unwrap_or(0);
                format!("output{k}")
            }
            None => {
                skipped.push((
                    unique.clone(),
                    "an output without a name (give it an id in the configuration to keep it)".into(),
                ));
                continue;
            }
        };
        let id = if names::is_pin_name(&id_src) { id_src.clone() } else { names::identifier(&id_src) };
        if id != id_src {
            notes.push(format!("the output {id_src} is the metric {id}"));
        }
        if metrics.iter().any(|m| m.id.eq_ignore_ascii_case(&id)) {
            skipped.push((unique.clone(), format!("a second output named {id}")));
            continue;
        }
        let mut guessed = Vec::new();
        let unit = match conf.and_then(|c| config_str(c.get("unit"))) {
            Some(u) => u,
            None if sh.defaults => {
                guessed.push("unit");
                guess_unit(&expr).unwrap_or("unknown").to_string()
            }
            None => {
                missing.push(unique.clone());
                continue;
            }
        };
        let replaced = ade_expr.as_deref() != Some(expr.as_str());
        let spec = setup.specs.iter().find(|s| s.output == *unique && s.test == test.name).filter(|_| !replaced);
        let mut requirement = None;
        if let Some(s) = spec {
            let n = |v: &str| maestro::number(v);
            requirement = match s.kind.as_str() {
                "lt" => n(&s.max).map(|v| (None, Some(v))),
                "gt" => n(&s.min).map(|v| (Some(v), None)),
                "range" => match (n(&s.min), n(&s.max)) {
                    (None, None) => None,
                    (a, b) => Some((a, b)),
                },
                // minimize / maximize, with the target ADE shows
                "min" => n(&s.min).map(|v| (None, Some(v))),
                "max" => n(&s.max).or_else(|| n(&s.min)).map(|v| (Some(v), None)),
                _ => None,
            };
            if requirement.is_none() {
                notes.push(format!("the spec of {unique} ({} {} {}) is not a requirement here", s.kind, s.min, s.max));
            }
        } else if ade_expr.is_some()
            && replaced
            && setup.specs.iter().any(|s| s.output == *unique && s.test == test.name)
        {
            notes.push(format!(
                "the spec of {unique} in ADE is on its expression there, not on the one of the configuration: no requirement"
            ));
        }
        let better = config_str(conf.and_then(|c| c.get("better"))).unwrap_or_else(|| {
            match spec.map(|s| s.kind.as_str()) {
                Some("lt") | Some("min") => "lower",
                Some("gt") | Some("max") => "higher",
                _ => "none",
            }
            .to_string()
        });
        let mut tolerance = Vec::new();
        if let Some(t) = conf.and_then(|c| c.get("tolerance")) {
            for k in ["abs", "rel"] {
                if let Some(v) = t.get(k).and_then(number_text) {
                    tolerance.push((k.to_string(), v));
                }
            }
        }
        if tolerance.is_empty() {
            if sh.defaults {
                guessed.push("tolerance");
                tolerance.push(("rel".into(), "1.0e-3".into()));
            } else {
                return Err(format!("the metric {id} has no tolerance in the configuration"));
            }
        }
        let mut description = config_str(conf.and_then(|c| c.get("description")))
            .unwrap_or_else(|| format!("The ADE output {} of the test {}.", expr.replace('\n', " "), test.name));
        if unnamed {
            guessed.insert(0, "id");
        }
        if !guessed.is_empty() {
            description.push_str(&format!(
                " Its {} are defaults of toa-virtuoso, not given by the designer.",
                guessed.join(" and ")
            ));
        }
        signals.extend(py.signals.iter().cloned());
        metrics.push(Metric {
            id,
            output: unique.clone(),
            expression: expr.clone(),
            ade_expression: ade_expr.clone().filter(|a| *a != expr),
            python: py.code,
            unit,
            better,
            tolerance,
            description,
            requirement,
            defaults: guessed.iter().map(|g| g.to_string()).collect(),
        });
    }
    if !missing.is_empty() {
        return Err(format!(
            "outputs without a unit and tolerance in the configuration (under metrics, by the name ADE shows; \
             or give --defaults): {}",
            missing.join(", ")
        ));
    }
    if metrics.is_empty() {
        let why: Vec<String> = skipped.iter().map(|(o, w)| format!("{o}: {w}")).collect();
        return Err(format!("no output of the test could be made a metric: {}", why.join("; ")));
    }

    // The names the netlist saves the outputs under, in the order ADE wrote them.
    let mut signal_map = Vec::new();
    let saved: Vec<&str> = test.outputs.iter().filter(|o| o.save).filter_map(|o| o.signal.as_deref()).collect();
    if let Some(save) = ade.top.iter().find(|t| t.text.starts_with("save ")) {
        let mut sink = (Vec::new(), BTreeSet::new());
        let items: Vec<String> = save
            .text
            .split_whitespace()
            .skip(1)
            .map(|s| probe_all(s, &dut_insts, &net_probe, &mut sink.0, &mut sink.1))
            .collect();
        if items.len() == saved.len() {
            signal_map = saved.iter().map(|s| s.to_string()).zip(items).collect();
        } else {
            notes.push(format!(
                "the save statement has {} signals, the outputs {} saved ones: signals are found by their names",
                items.len(),
                saved.len()
            ));
        }
    }
    for s in &signals {
        if !signal_map.iter().any(|(a, _)| a == s) && !saved.contains(&s.as_str()) {
            notes.push(format!(
                "the signal {s} is read by a metric but not saved by the netlist: check that the results have it"
            ));
        }
    }

    // analyze.py
    let mut py = RUNTIME.replace("\r\n", "\n");
    py.push_str("\nSIGNALS.update({\n");
    for (a, b) in &signal_map {
        py.push_str(&format!("    {}: {},\n", py_str(a), py_str(b)));
    }
    py.push_str("})\nANALYSES.update({\n");
    for (ty, name) in &analyses {
        py.push_str(&format!("    {}: {},\n", py_str(ty), py_str(name)));
    }
    py.push_str("})\n\nMETRICS = [\n");
    for m in &metrics {
        py.push_str(&format!("    # {}: {}\n", m.id, m.expression.replace('\n', " ")));
        py.push_str(&format!("    ({}, lambda R: {}),\n", py_str(&m.id), m.python));
    }
    py.push_str("]\n\nif __name__ == \"__main__\":\n    sys.exit(main(sys.argv))\n");

    // toa.yaml
    let title =
        config_str(sh.cfg.and_then(|c| c.get("tests")).and_then(|t| t.get(&test.name)).and_then(|t| t.get("title")))
            .unwrap_or_else(|| format!("{} of {module}", test.name));
    let description = format!(
        "The test {} of the Maestro view {}, exported by toa-virtuoso: stimuli, loads, analyses and outputs.",
        test.name, sh.source
    );
    let mut top: Vec<(String, Y)> = vec![
        ("toa".into(), Y::Num("1".into())),
        ("type".into(), Y::s("tbn")),
        ("title".into(), Y::s(&title)),
        ("description".into(), Y::s(description)),
        ("license".into(), Y::s(license_of(sh.license, &packages))),
    ];
    if let Some(a) = sh.author {
        top.push(("author".into(), Y::s(a)));
    }
    top.push(("dependencies".into(), Y::Map(vec![("toa".into(), Y::Seq(vec![Y::s(&ckt.ifc)]))])));

    // tbn.yaml
    let mut tf: Vec<(String, Y)> = vec![("ifc".into(), Y::s(&ckt.ifc)), ("socket".into(), Y::s(&socket))];
    if !probes.is_empty() {
        tf.push((
            "probes".into(),
            Y::Seq(
                probes
                    .iter()
                    .map(|(p, net)| {
                        Y::Flow(vec![
                            ("name".into(), Y::s(p)),
                            (
                                "description".into(),
                                Y::s(format!("The net {net} of the block measured, as the test names it")),
                            ),
                        ])
                    })
                    .collect(),
            ),
        ));
    }
    tf.push(("files".into(), Y::Map(vec![("netlist".into(), Y::FlowSeq(vec![Y::s("tb.scs")]))])));
    let sim_cfg = sh.cfg.and_then(|c| c.get("simulator"));
    let mut sim = vec![("name".to_string(), Y::s("spectre"))];
    if let Some(v) = config_str(sim_cfg.and_then(|s| s.get("version"))) {
        sim.push(("version".into(), Y::s(v)));
    }
    let flags: Vec<String> = match sim_cfg.and_then(|s| s.get("flags")).and_then(Node::as_seq) {
        Some(f) => f.iter().filter_map(Node::as_str).map(String::from).collect(),
        None => vec!["+escchars".into()],
    };
    sim.push(("flags".into(), Y::FlowSeq(flags.iter().map(Y::s).collect())));
    tf.push(("simulators".into(), Y::Seq(vec![Y::Flow(sim)])));
    tf.push((
        "analyze".into(),
        Y::Flow(vec![
            ("entry".into(), Y::s("analyze/main.py")),
            ("python".into(), Y::s(">=3.6")),
            ("results".into(), Y::s("psfascii")),
        ]),
    ));
    tf.push((
        "metrics".into(),
        Y::Seq(
            metrics
                .iter()
                .map(|m| {
                    Y::Flow(vec![
                        ("id".into(), Y::s(&m.id)),
                        ("unit".into(), Y::s(&m.unit)),
                        ("better".into(), Y::s(&m.better)),
                        (
                            "tolerance".into(),
                            Y::Flow(m.tolerance.iter().map(|(k, v)| (k.clone(), Y::Num(v.clone()))).collect()),
                        ),
                        ("description".into(), Y::s(&m.description)),
                    ])
                })
                .collect(),
        ),
    ));
    if !parameters.is_empty() {
        let pc = cfg_get(sh.cfg, &test.name, "parameters");
        let ps: Vec<(String, Y)> = parameters
            .iter()
            .map(|(k, d)| {
                let c = pc.and_then(|p| p.get(k));
                let mut f = Vec::new();
                if let Some(u) = c.and_then(|c| config_str(c.get("unit"))) {
                    f.push(("unit".to_string(), Y::s(u)));
                }
                let desc = c
                    .and_then(|c| config_str(c.get("description")))
                    .unwrap_or_else(|| format!("The design variable {k} of the Maestro view"));
                f.push(("description".to_string(), Y::s(desc)));
                f.push(("default".to_string(), d.clone()));
                (k.clone(), Y::Flow(f))
            })
            .collect();
        tf.push(("parameters".into(), Y::Map(ps)));
    }
    let mut temp_opt = vec![("description".to_string(), Y::s("Temperature in degrees Celsius"))];
    match temp.as_deref().and_then(maestro::number) {
        Some(t) => temp_opt.push(("default".into(), Y::num(t))),
        None => notes.push("the test sets no temperature: the option temp has no default".into()),
    }
    tf.push(("options".into(), Y::Map(vec![("temp".into(), Y::Flow(temp_opt))])));

    // README.md
    let mut readme = format!(
        "# {title}\n\nThe test `{}` of the Maestro view `{}`, exported by toa-virtuoso {}. It measures the module `{module}`.\n\n",
        test.name,
        sh.source,
        crate::VERSION
    );
    readme.push_str("## Files\n\n- `tb.scs`: the testbench's own netlist: stimuli, loads, the block measured as an instance of the socket, the analyses and options. It holds no models, no circuit of the block, and declares no parameters.\n");
    readme.push_str("- `analyze/main.py`: the outputs of the test, translated from the Virtuoso calculator into Python (standard library only). Called as `analyze/main.py <results> <output>` on the PSF ASCII results.\n");
    for (p, _) in &packages {
        readme.push_str(&format!("- `{p}`: an RNL package of rnl-virtuoso that the drawing uses (CC0-1.0).\n"));
    }
    readme.push_str(&format!(
        "\nThe block measured is the instance `{}` of the socket `{socket}`.\n\n## Metrics\n\n| id | unit | expression |\n|---|---|---|\n",
        dut_insts.join("`, `")
    ));
    for m in &metrics {
        let mut e = format!("`{}`", m.expression.replace('|', "\\|"));
        if let Some(a) = &m.ade_expression {
            e.push_str(&format!(" (in place of the ADE output `{}`)", a.replace('|', "\\|")));
        }
        readme.push_str(&format!("| `{}` | {} | {e} |\n", m.id, m.unit));
    }
    if metrics.iter().any(|m| m.expression.contains("VAR(")) {
        readme.push_str("\n`VAR(\"x\")` is the value of x in the conditions of the run, which the run writes into `<results>/conditions.json`.\n");
    }
    if !skipped.is_empty() {
        readme.push_str("\nOutputs of the test that are not metrics here:\n\n");
        for (o, why) in &skipped {
            readme.push_str(&format!("- `{}`: {why}\n", o.replace('`', "'")));
        }
    }

    let mut files = vec![
        ("toa.yaml".to_string(), yaml::write_checked(&top)?.into_bytes()),
        ("tbn.yaml".to_string(), yaml::write_checked(&tf)?.into_bytes()),
        ("tb.scs".to_string(), tb_text.into_bytes()),
        ("analyze/main.py".to_string(), py.into_bytes()),
        ("README.md".to_string(), readme.into_bytes()),
    ];
    for (p, b) in packages {
        files.push((p, b));
    }
    files.extend(va_out);
    Ok(TestOut {
        test: test.name.clone(),
        tb_lib: test.lib.clone(),
        tb_cell: test.cell.clone(),
        has_drawing,
        draft: Draft {
            prefix: "tbn",
            name: draft_name,
            label: format!("{module}/{short}.g1"),
            group: module.clone(),
            files,
        },
        dut: dut_name,
        ifc: ckt.ifc.clone(),
        module,
        socket,
        dut_instance: dut_insts.join(", "),
        probes,
        parameters,
        metrics,
        models: test.models.clone(),
        va_models,
        devices,
        skipped,
        notes,
        extra,
    })
}

struct MergedDrawing {
    header: Vec<String>,
    drawing: Vec<String>,
    packages: Vec<(String, Vec<u8>)>,
}

fn safe_export_rel(p: &str) -> bool {
    !p.is_empty()
        && !p.starts_with('/')
        && !p.contains('\\')
        && !p.contains(':')
        && p.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
}

/// Match schematic ports `sch_ports` to ADE/Verilog-A ports `ade_ports` by normalized bus-bit name.
/// Returns `(ade_to_sch, sch_to_ade_1based)` when every port matches 1-to-1 and agrees with
/// `exp_nodes` vs `ade_nodes` (when `exp_nodes` is available).
fn match_port_order(
    sch_ports: &[String],
    ade_ports: &[String],
    exp_nodes: Option<&[String]>,
    ade_nodes: &[String],
) -> Option<(Vec<usize>, Vec<usize>)> {
    let n = sch_ports.len();
    if n == 0 || ade_ports.len() != n || ade_nodes.len() != n {
        return None;
    }
    let sch_keys: Vec<String> = sch_ports.iter().map(|p| bus_key(p)).collect();
    let ade_keys: Vec<String> = ade_ports.iter().map(|p| bus_key(p)).collect();
    let mut ade_to_sch = Vec::with_capacity(n);
    let mut used = vec![false; n];
    for ak in &ade_keys {
        let mut found = None;
        for (i, sk) in sch_keys.iter().enumerate() {
            if sk == ak {
                if found.is_some() || used[i] {
                    return None;
                }
                found = Some(i);
            }
        }
        let i = found?;
        used[i] = true;
        ade_to_sch.push(i);
    }
    let mut sch_to_ade = vec![0usize; n];
    for (j, &i) in ade_to_sch.iter().enumerate() {
        sch_to_ade[i] = j + 1;
    }
    if let Some(exp) = exp_nodes {
        if exp.len() != n {
            return None;
        }
        for i in 0..n {
            let j = sch_to_ade[i] - 1;
            if bus_key(&ade_nodes[j]) != bus_key(&spectre_unescape(&exp[i])) {
                return None;
            }
        }
    }
    Some((ade_to_sch, sch_to_ade))
}

/// Merge an `rnl-virtuoso` export of the testbench cell into `tb.scs`:
/// - rewrites header package paths and adds the DUT interface symbol package;
/// - attaches schematic block symbols (and remaps numeric wire terminals) for non-DUT instances
///   whose schematic definitions are in the export (such as instances bound by config to Verilog-A);
/// - maps bus-bit net names (`DOUT_F_13` -> `DOUT_F<13>`) to match the ADE netlist;
/// - verifies that every instance and every net named in the drawing exists in the ADE netlist.
#[allow(clippy::too_many_arguments)]
fn merge_drawing(
    dir: &Path,
    module: &str,
    body: &[String],
    dut_insts: &[String],
    ade_subs: &[Sub],
    dropped: &BTreeSet<String>,
    va_files: &[(String, String, Vec<String>)],
    notes: &mut Vec<String>,
) -> Result<MergedDrawing, String> {
    let report: serde_json::Value = serde_json::from_slice(
        &std::fs::read(dir.join("export-report.json")).map_err(|e| format!("{}: {e}", dir.display()))?,
    )
    .map_err(|e| format!("{}: {e}", dir.display()))?;
    let entry = report["entry"].as_str().ok_or("the export has no entry")?;
    if !safe_export_rel(entry) {
        return Err(format!("{}: the entry '{entry}' is not a relative path inside the export", dir.display()));
    }
    let etext = std::fs::read_to_string(dir.join(entry)).map_err(|e| format!("{entry}: {e}"))?;
    let mut elines: Vec<String> = etext.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_string()).collect();
    let recs = rnl::records(&elines)?;
    let Some(h) = recs.first().filter(|r| r.head.contains("type=\"header\"")) else {
        return Err(format!("{entry}: no header record"));
    };
    let h = h.clone();
    rnl::edit_header(
        &mut elines,
        &h,
        &|p| p.rsplit('/').next().unwrap_or(p).to_string(),
        &[format!("@USE-PACKAGE(name={}, version=\"0.1\")", names::rnl_quote(&names::package_name(module)))],
    )?;
    let recs = rnl::records(&elines)?;
    if recs.len() <= 1 {
        return Err(format!("{entry}: no drawing records"));
    }
    let header = elines[recs[0].start..=recs[0].end].to_vec();
    let mut packages: Vec<(String, Vec<u8>)> = Vec::new();
    for p in PACKAGES {
        if header.iter().any(|l| l.contains(&format!("path=\"{p}\""))) {
            let b = std::fs::read(dir.join(p)).map_err(|e| format!("{p}: {e}"))?;
            packages.push((p.to_string(), b));
        }
    }
    let pkg_texts: Vec<String> = packages.iter().map(|(_, b)| String::from_utf8_lossy(b).into_owned()).collect();

    // Top-level instances and nets actually written in tb.scs (after any DUT port reordering).
    let body_ade = read_ade(&body.join("\n"))?;
    let mut ade_insts: BTreeMap<String, (Vec<String>, String)> = BTreeMap::new();
    let mut ade_nets: BTreeSet<String> = BTreeSet::from(["0".to_string()]);
    for t in &body_ade.top {
        let Some((name, nodes, master)) = instance(&t.text) else { continue };
        if ANALYSES.contains(&master.as_str()) || master == "options" || master == "info" {
            continue;
        }
        let uname = spectre_unescape(&name);
        let unodes: Vec<String> = nodes.iter().map(|n| spectre_unescape(n)).collect();
        for n in &unodes {
            ade_nets.insert(n.clone());
        }
        ade_insts.insert(uname, (unodes, master));
    }
    let mut ade_nets_by_bits: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for n in &ade_nets {
        ade_nets_by_bits.entry(bus_key(n)).or_default().push(n.clone());
    }
    let mut ade_insts_by_bits: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for k in ade_insts.keys() {
        ade_insts_by_bits.entry(bus_key(k)).or_default().push(k.clone());
    }

    // Top-level instances in the rnl-virtuoso drawing netlist (schematic port order).
    let mut exp_insts: BTreeMap<String, (Vec<String>, String)> = BTreeMap::new();
    if let Ok(exp_ade) = read_ade(&etext) {
        for t in &exp_ade.top {
            let Some((name, nodes, master)) = instance(&t.text) else { continue };
            if ANALYSES.contains(&master.as_str()) || master == "options" || master == "info" {
                continue;
            }
            exp_insts.insert(spectre_unescape(&name), (nodes, master));
        }
    }

    let mut already_styled: BTreeSet<String> = BTreeSet::new();
    let mut used_locals: BTreeSet<String> = BTreeSet::new();
    for r in &recs[1..] {
        already_styled.extend(rnl::styled_instances(&elines, r)?);
        used_locals.extend(rnl::local_names(&elines, r));
    }

    // Subcircuit definitions in the rnl-virtuoso drawing export (cell, subcircuit, file).
    let mut defs: Vec<(String, String, String)> = Vec::new();
    for d in report["definitions"].as_array().into_iter().flatten() {
        let (Some(cell), Some(sub), Some(file)) = (d["cell"].as_str(), d["subcircuit"].as_str(), d["file"].as_str())
        else {
            continue;
        };
        if safe_export_rel(file) {
            defs.push((cell.to_string(), sub.to_string(), file.to_string()));
        }
    }

    // Attach schematic symbols and wire-terminal remappings for non-DUT instances whose subcircuits
    // were replaced (e.g. config-bound to Verilog-A) or kept without RNL records in tb.scs.
    let dut_set: BTreeSet<String> = dut_insts.iter().map(|d| spectre_unescape(d)).collect();
    let already_styled_keys: BTreeSet<String> = already_styled.iter().map(|s| bus_key(s)).collect();
    let mut prepend: Vec<String> = Vec::new();
    let mut inst_remap: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut sym_cache: BTreeMap<String, (String, rnl::OwnSymbol, Vec<String>)> = BTreeMap::new();
    let mut next_sym = 0usize;

    for (ade_inst, (ade_nodes, ade_master)) in &ade_insts {
        if dut_set.contains(ade_inst)
            || already_styled.contains(ade_inst)
            || already_styled_keys.contains(&bus_key(ade_inst))
        {
            continue;
        }
        let exp_entry = exp_insts
            .get(ade_inst)
            .or_else(|| exp_insts.iter().find(|(k, _)| bus_key(k) == bus_key(ade_inst)).map(|(_, v)| v));
        let exp_master = exp_entry.map(|(_, m)| m.as_str()).unwrap_or(ade_master.as_str());
        let Some((_, subcircuit, file)) =
            defs.iter().find(|(c, s, _)| s == exp_master || c == exp_master || s == ade_master || c == ade_master)
        else {
            continue;
        };

        // Read the schematic definition's subcircuit ports and own symbol.
        let cached = if let Some(c) = sym_cache.get(file) {
            Some(c.clone())
        } else {
            let dtext = std::fs::read_to_string(dir.join(file)).map_err(|e| format!("{file}: {e}"))?;
            let dtext = dtext.replace("\r\n", "\n");
            let dnet = spectre::parse(&dtext).map_err(|e| format!("{file}: {e}"))?;
            let Some(dsub) = dnet.subckts.iter().find(|s| s.name == *subcircuit) else {
                continue;
            };
            let mut dlines: Vec<String> = dtext.split('\n').map(String::from).collect();
            let Some(own) = rnl::take_own_symbol(&mut dlines, dsub.start, dsub.end, &pkg_texts)
                .map_err(|e| format!("{file}: {e}"))?
            else {
                continue;
            };
            Some((String::new(), own, dsub.ports.clone()))
        };
        let Some((cached_ref, own, sch_ports)) = cached else { continue };

        // Determine the instance's actual port order in tb.scs (Verilog-A module or local subckt).
        let ade_ports: Option<Vec<String>> = va_files
            .iter()
            .find(|(_, _, ms)| ms.contains(ade_master))
            .and_then(|(_, text, _)| va_port_bits(text, ade_master))
            .or_else(|| {
                ade_subs.iter().find(|s| !dropped.contains(&s.name) && s.name == *ade_master).map(|s| s.ports.clone())
            })
            .or_else(|| {
                let (exp_nodes, _) = exp_entry?;
                if exp_nodes.len() == sch_ports.len()
                    && ade_nodes.len() == sch_ports.len()
                    && exp_nodes.iter().zip(ade_nodes).all(|(a, b)| bus_key(&spectre_unescape(a)) == bus_key(b))
                {
                    Some(sch_ports.clone())
                } else {
                    None
                }
            });
        let Some(ade_ports) = ade_ports else {
            notes.push(format!(
                "the drawing cannot bind the schematic symbol of {ade_inst} ({ade_master}): its port order in tb.scs could not be read"
            ));
            continue;
        };
        let exp_nodes_slice = exp_entry.map(|(n, _)| n.as_slice());
        let Some((ade_to_sch, sch_to_ade)) = match_port_order(&sch_ports, &ade_ports, exp_nodes_slice, ade_nodes)
        else {
            notes.push(format!(
                "the drawing cannot bind the schematic symbol of {ade_inst} ({ade_master}): its ports in tb.scs do not match {file}"
            ));
            continue;
        };

        // Build `@SET-SYMBOL` arguments matching the instance's node order in tb.scs before
        // emitting the symbol definition, so a skipped instance never leaves an unused symbol.
        let is_identity = sch_to_ade.iter().enumerate().all(|(i, &p)| p == i + 1);
        let set_args = if let Some(own_terms) = rnl::parse_terminals_arg(&own.args) {
            if own_terms.len() == sch_ports.len() {
                let mapped: Vec<String> = ade_to_sch.iter().map(|&i| names::rnl_quote(&own_terms[i])).collect();
                format!("(terminals=[{}])", mapped.join(", "))
            } else {
                own.args.clone()
            }
        } else if !own.args.is_empty() {
            own.args.clone()
        } else {
            let named = matches!(own.drawn, rnl::Drawn::Standard(_))
                || !own.definition().map(rnl::pin_terminals).unwrap_or_default().is_empty();
            if named {
                let mapped: Vec<String> = ade_to_sch.iter().map(|&i| names::rnl_quote(&sch_ports[i])).collect();
                format!("(terminals=[{}])", mapped.join(", "))
            } else if is_identity {
                String::new()
            } else {
                notes.push(format!(
                    "the drawing cannot bind the schematic symbol of {ade_inst} ({ade_master}): numbered pins with reordered ports"
                ));
                continue;
            }
        };

        // Ensure the symbol definition is emitted once.
        let sym_ref = if !cached_ref.is_empty() {
            cached_ref
        } else {
            let sref = match &own.drawn {
                rnl::Drawn::Defined(def_str) => {
                    let sym_name = loop {
                        let candidate = format!("%tb_symbol_{next_sym}");
                        next_sym += 1;
                        if used_locals.insert(candidate.clone()) {
                            break candidate;
                        }
                    };
                    let name_end = def_str.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(def_str.len());
                    prepend.push(format!("{sym_name}{}", &def_str[name_end..]));
                    sym_name
                }
                rnl::Drawn::Standard(std_name) => std_name.clone(),
            };
            sym_cache.insert(file.clone(), (sref.clone(), own.clone(), sch_ports.clone()));
            sref
        };
        prepend.push(format!("#{} @SET-SYMBOL{set_args} {sym_ref}", names::rnl_quote(ade_inst)));
        if !is_identity {
            inst_remap.insert(ade_inst.clone(), sch_to_ade);
        }
    }

    let mut missing_insts: BTreeSet<String> = BTreeSet::new();
    let mut missing_nets: BTreeSet<String> = BTreeSet::new();
    let mut drawing: Vec<String> = Vec::new();
    for (idx, r) in recs[1..].iter().enumerate() {
        let extra = if idx == 0 { prepend.as_slice() } else { &[] };
        let rewritten = rnl::rewrite_drawing(
            &elines,
            r,
            &mut |inst| {
                if ade_insts.contains_key(inst) {
                    Some(inst.to_string())
                } else {
                    match ade_insts_by_bits.get(&bus_key(inst)).map(Vec::as_slice) {
                        Some([one]) => Some(one.clone()),
                        _ => {
                            missing_insts.insert(inst.to_string());
                            None
                        }
                    }
                }
            },
            &|inst, k| inst_remap.get(inst).and_then(|m| m.get(k.checked_sub(1)?).copied()),
            &mut |net| {
                if ade_nets.contains(net) {
                    Some(net.to_string())
                } else {
                    match ade_nets_by_bits.get(&bus_key(net)).map(Vec::as_slice) {
                        Some([one]) => Some(one.clone()),
                        _ => {
                            missing_nets.insert(net.to_string());
                            None
                        }
                    }
                }
            },
            extra,
        )?;
        drawing.extend(rewritten);
    }

    let mut mismatches = Vec::new();
    if !missing_insts.is_empty() {
        mismatches.push(format!(
            "instance(s) not in the ADE netlist: {}",
            missing_insts.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    if !missing_nets.is_empty() {
        mismatches.push(format!(
            "net(s) not in the ADE netlist: {}",
            missing_nets.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    if !mismatches.is_empty() {
        return Err(format!("the drawing does not match the ADE netlist: {}", mismatches.join("; ")));
    }
    Ok(MergedDrawing { header, drawing, packages })
}

/// Strip Verilog-A `//` and `/* ... */` comments so comment text is not parsed as declarations.
fn strip_va_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(b.len());
            out.push(' ');
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// The ports of the Verilog-A module `name` bit by bit, as instances connect them: `DOUT_3`…
/// `DOUT_0` for `output [3:0] DOUT`. `None` when the file cannot be read so far.
fn va_port_bits(text: &str, name: &str) -> Option<Vec<String>> {
    let clean = strip_va_comments(text);
    let flat = clean.replace(['\r', '\n'], " ");
    let pat = format!("module {name}");
    let rest = flat.match_indices(&pat).find_map(|(at, _)| {
        let before_ok = at == 0 || !flat[..at].chars().last().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        if !before_ok {
            return None;
        }
        let after = &flat[at + pat.len()..];
        let after_ok = after.chars().next().is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        after_ok.then_some(after)
    })?;
    let open = rest.find('(')?;
    if !rest[..open].trim().is_empty() {
        return None;
    }
    let close = rest.find(')')?;
    let ports: Vec<String> =
        rest[open + 1..close].split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    let body = &rest[close..rest.find("endmodule").unwrap_or(rest.len())];
    let mut range: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    for st in body.split(';') {
        let st = st.trim();
        let first = st.split_whitespace().next().unwrap_or("");
        if !["input", "output", "inout", "electrical", "voltage", "current", "wreal", "logic", "wire"].contains(&first)
        {
            continue;
        }
        let Some(o) = st.find('[') else { continue };
        let Some(c) = st[o..].find(']') else { continue };
        let Some((a, b)) = st[o + 1..o + c].split_once(':') else { continue };
        let (Ok(a), Ok(b)) = (a.trim().parse::<i64>(), b.trim().parse::<i64>()) else { continue };
        for n in st[o + c + 1..].split(',') {
            range.insert(n.trim().to_string(), (a, b));
        }
    }
    let mut out = Vec::new();
    for p in ports {
        match range.get(&p) {
            Some(&(a, b)) => {
                let bits: Vec<i64> = if a >= b { (b..=a).rev().collect() } else { (a..=b).collect() };
                out.extend(bits.into_iter().map(|i| format!("{p}_{i}")));
            }
            None => out.push(p),
        }
    }
    Some(out)
}

/// The module of an interface of the library and its number of pins by width.
fn module_of(sh: &Shared, ifc: &str) -> Result<(String, usize), String> {
    let e = sh.entries.iter().find(|e| e.name == ifc).ok_or(format!("{ifc} is not in the library"))?;
    let t = e.type_file.as_ref().and_then(|t| t.as_ref().ok()).ok_or(format!("{ifc}: no readable ifc.yaml"))?;
    let width: usize = t
        .get("pins")
        .and_then(Node::as_seq)
        .unwrap_or(&[])
        .iter()
        .map(|p| match p.get("width").map(|w| &w.value) {
            Some(Value::Int(w)) => *w as usize,
            _ => 1,
        })
        .sum();
    Ok((t.get("module").and_then(Node::as_str).unwrap_or_default().to_string(), width))
}

/// `text` with every object name of `map` replaced, as a whole name: `ckt_draft-a` does not
/// change `ckt_draft-a2`.
fn replace_names(text: &str, map: &BTreeMap<String, String>) -> String {
    let mut out = text.to_string();
    for (old, new) in map {
        let mut s = String::new();
        let mut rest = out.as_str();
        while let Some(i) = rest.find(old.as_str()) {
            let before = if i > 0 { rest[..i].chars().last() } else { s.chars().last() };
            let after = rest[i + old.len()..].chars().next();
            let part = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            s.push_str(&rest[..i]);
            s.push_str(if part(before) || part(after) { old.as_str() } else { new.as_str() });
            rest = &rest[i + old.len()..];
        }
        s.push_str(rest);
        out = s;
    }
    out
}

/// The Verilog-A file of a cell as an object carries it: `<dir>/<cell>/veriloga/veriloga.va`
/// becomes `veriloga/<cell>.va`; another name is kept. A second file of the same name gets `_2`.
fn va_name(path: &str, taken: &[(String, Vec<u8>)]) -> String {
    let parts: Vec<&str> = path.rsplit('/').collect();
    let base =
        if parts.len() > 2 && parts[1] == "veriloga" { format!("{}.va", parts[2]) } else { parts[0].to_string() };
    let mut name = base.clone();
    let mut k = 2;
    while taken.iter().any(|(n, _)| n.eq_ignore_ascii_case(&format!("veriloga/{name}"))) {
        name = format!("{}_{k}.va", base.trim_end_matches(".va"));
        k += 1;
    }
    format!("veriloga/{name}")
}

/// The circuits a test needs when it simulates subcircuits of the block otherwise than their
/// schematics (13.1):
/// - for each subcircuit it simulates as Verilog-A, a circuit `form: va` with the model, the
///   schematic's interface and a reference to the schematic's circuit;
/// - for each it simulates with another schematic view, such as `schematic_ideal`, a circuit of
///   that view as rnl-virtuoso exported it, with the schematic's interface, a reference to the
///   schematic's circuit, the Verilog-A models it instantiates, and `uses` as the test binds them;
/// - for each circuit above one, up to the block, a variant: its files, its `uses` and
///   dependencies on the new circuits, a reference to it and no `base`.
///
/// Gives the name of the block's circuit and the drafts.
fn variants(
    sh: &Shared,
    ckts: &[Ckt],
    top: &Ckt,
    found: &Found,
    va_files: &[(String, String, Vec<String>)],
    skipped_mods: &BTreeMap<String, String>,
) -> Result<(String, Vec<Draft>), String> {
    let (bound, viewed) = (&found.bound, &found.viewed);
    let entry = |n: &str| sh.entries.iter().find(|e| e.name == n).ok_or(format!("{n} is not in the library"));
    let find = |n: &str| ckts.iter().find(|c| c.name == n).ok_or(format!("{n} is not in the library"));
    let mut drafts: Vec<Draft> = Vec::new();
    // circuit of the library -> what the test simulates in its place: a Verilog-A model, another
    // view (by its name in `ckts`)
    let mut repl: BTreeMap<String, String> = BTreeMap::new();
    for ((parent, cell), other) in viewed {
        let child = find(parent)?.uses.get(cell).ok_or(format!("{cell} is not in the uses of {parent}"))?;
        if repl.get(child).is_some_and(|o| o != other) {
            return Err(format!("the test simulates {cell} with different views in different places"));
        }
        repl.insert(child.clone(), other.clone());
    }
    // circuit (of the library or another view) -> its draft in this test
    let mut new_name: BTreeMap<String, String> = BTreeMap::new();
    // the models
    for ((parent, master), (perm, given)) in bound {
        let p = find(parent)?;
        let child = p.uses.get(master).ok_or(format!("{master} is not in the uses of {parent}"))?;
        if new_name.contains_key(child) {
            continue;
        }
        if repl.contains_key(child) {
            return Err(format!(
                "the test simulates {master} as Verilog-A in one place and with another view in another"
            ));
        }
        let c = find(child)?;
        let (path, text, _) =
            va_files.iter().find(|(_, _, ms)| ms.contains(master)).ok_or(format!("no Verilog-A for {master}"))?;
        let (module, width) = module_of(sh, &c.ifc)?;
        match va_port_bits(text, master).map(|b| b.len()) {
            Some(n) if n == width => {}
            Some(n) => {
                return Err(format!(
                    "the Verilog-A module {master} has {n} ports bit by bit, its interface {width} pins by width"
                ))
            }
            None => return Err(format!("cannot read the ports of the Verilog-A module {master}")),
        }
        let tag = names::tags(&[names::mapped(&format!("{module}-va"))]).remove(0);
        let name = format!("ckt_draft-{tag}");
        let file = format!("{master}.va");
        // the module's ports in another order than the schematic's: a subcircuit with the
        // schematic's ports around the module, so that the circuit's ports are the interface's pins
        let identity = perm.iter().enumerate().all(|(k, j)| k == *j);
        let wrapper = (!identity || !given.is_empty()).then(|| {
            let w = format!("{master}_pins");
            let nodes: Vec<&str> = perm.iter().map(|&j| c.ports[j].as_str()).collect();
            let text = format!(
                "// The Verilog-A module {master} with the ports of its schematic in their order, and the\n\
                 // parameters the Verilog-A view gives it. Written by toa-virtuoso.\n\
                 simulator lang=spectre\n\
                 subckt {w} {}\n    I0 ({}) {master}{}\nends {w}\n",
                c.ports.join(" "),
                nodes.join(" "),
                if given.is_empty() { String::new() } else { format!(" {given}") }
            );
            (w, text)
        });
        let mut top_y = vec![
            ("toa".to_string(), Y::Num("1".into())),
            ("type".into(), Y::s("ckt")),
            ("title".into(), Y::s(format!("{master} as Verilog-A"))),
            (
                "description".into(),
                Y::s(format!(
                    "The Verilog-A model of {master} that the Maestro view {} simulates in place of its schematic.",
                    sh.source
                )),
            ),
            ("license".into(), Y::s(sh.license)),
        ];
        if let Some(a) = sh.author {
            top_y.push(("author".into(), Y::s(a)));
        }
        top_y.push(("dependencies".into(), Y::Map(vec![("toa".into(), Y::Seq(vec![Y::s(&c.ifc)]))])));
        top_y.push((
            "references".into(),
            Y::Map(vec![(
                "toa".into(),
                Y::Seq(vec![Y::Flow(vec![
                    ("object".into(), Y::s(&c.name)),
                    ("note".into(), Y::s("the schematic this Verilog-A model stands for")),
                ])]),
            )]),
        ));
        // the model listed, so that toa writes its ahdl_include and renames its module if need be
        let (subckt, listed) = match &wrapper {
            Some((w, _)) => (w.clone(), vec![Y::s(format!("{w}.scs")), Y::s(&file)]),
            None => (master.clone(), vec![Y::s(&file)]),
        };
        let ckt_y = vec![
            ("ifc".to_string(), Y::s(&c.ifc)),
            ("subckt".into(), Y::s(&subckt)),
            ("form".into(), Y::s("va")),
            ("files".into(), Y::Map(vec![("netlist".into(), Y::FlowSeq(listed))])),
        ];
        let readme = format!(
            "# {master} as Verilog-A\n\nThe Verilog-A view of `{master}`, which the Maestro view `{}` simulates in place of the schematic (a config view binds it). The schematic is {}.\n\n- `{file}`: the Verilog-A model{}.\n{}",
            sh.source,
            circuit_ref(&c.name),
            if path.contains("/dfII/samples/") { ", from the samples of the simulator (its licence is the vendor's)" } else { "" },
            match &wrapper {
                Some((w, _)) => format!("- `{w}.scs`: the subcircuit `{w}`: the module with the ports of the schematic in their order, and the parameters the Verilog-A view gives its instances.\n"),
                None => String::new(),
            }
        );
        drafts.push(Draft {
            prefix: "ckt",
            name: name.clone(),
            label: format!("{module}/va.g1"),
            group: module.clone(),
            files: {
                let mut f = vec![
                    ("toa.yaml".into(), yaml::write_checked(&top_y)?.into_bytes()),
                    ("ckt.yaml".into(), yaml::write_checked(&ckt_y)?.into_bytes()),
                    (file, text.clone().into_bytes()),
                    ("README.md".into(), readme.into_bytes()),
                ];
                if let Some((w, t)) = &wrapper {
                    f.push((format!("{w}.scs"), t.clone().into_bytes()));
                }
                f
            },
        });
        new_name.insert(child.clone(), name);
    }
    // what the test changes, for names and notes: the Verilog-A models, then the other views
    let modules: BTreeSet<&String> = bound.keys().map(|(_, m)| m).collect();
    let mut set: Vec<String> = modules.iter().map(|m| m.to_string()).collect();
    let mut said: Vec<String> = modules.iter().map(|m| format!("{m} as Verilog-A")).collect();
    // in the order of the cells, as the drafts are named: not of the names of the circuits, which
    // sealing changes, so that the tag stays what it was
    let mut views = BTreeSet::new();
    for other in repl.values().chain(top.other.is_some().then_some(&top.name)) {
        let o = find(other)?.other.as_ref().ok_or(format!("{other} is no other view"))?;
        views.insert((names::mapped(&o.cell), o.cell.clone(), o.view.clone()));
    }
    for (_, cell, view) in &views {
        set.push(format!("{cell}/{view}"));
        said.push(format!("{cell} with its view {view}"));
    }
    let h = toa_core::hash::digest(toa_core::hash::Algorithm::Sha1, set.join(",").as_bytes())
        .map_err(|e| format!("{e:?}"))?;
    let short = toa_core::hash::hex(&h)[..6].to_string();
    let word = if viewed.is_empty() && top.other.is_none() { "va" } else { "var" };
    // children before parents, through what the test simulates
    fn order(c: &str, ckts: &[Ckt], repl: &BTreeMap<String, String>, out: &mut Vec<String>) {
        let c = repl.get(c).map(String::as_str).unwrap_or(c);
        if out.iter().any(|x| x == c) {
            return;
        }
        if let Some(x) = ckts.iter().find(|x| x.name == c) {
            for u in x.uses.values() {
                order(u, ckts, repl, out);
            }
        }
        out.push(c.to_string());
    }
    let mut todo: Vec<String> = Vec::new();
    order(&top.name, ckts, &repl, &mut todo);
    // the circuit the test simulates for `u` of a `uses`
    let target = |u: &str, new_name: &BTreeMap<String, String>| -> Option<String> {
        let u = repl.get(u).map(String::as_str).unwrap_or(u);
        new_name.get(u).cloned()
    };
    for c in &todo {
        if new_name.contains_key(c) {
            continue;
        }
        let Ok(ck) = find(c) else { continue };
        if let Some(o) = &ck.other {
            let changed = ck.uses.values().any(|u| target(u, &new_name).is_some());
            let pins: Vec<(&String, &Pin)> =
                found.pins.iter().filter(|((c2, _), _)| c2 == c).map(|((_, i), v)| (i, v)).collect();
            let d = view_draft(
                sh,
                ck,
                o,
                &|u| target(u, &new_name),
                va_files,
                skipped_mods,
                &pins,
                changed.then_some(short.as_str()),
            )?;
            let name = d.name.clone();
            drafts.push(d);
            new_name.insert(c.clone(), name);
            continue;
        }
        if !ck.uses.values().any(|u| target(u, &new_name).is_some()) {
            continue;
        }
        let e = entry(c)?;
        let (module, _) = module_of(sh, &ck.ifc)?;
        let tag = names::tags(&[names::mapped(&format!("{module}-{word}-{short}"))]).remove(0);
        let name = format!("ckt_draft-{tag}");
        let title =
            e.manifest.as_ref().ok().and_then(|m| m.get("title")).and_then(Node::as_str).unwrap_or(c).to_string();
        // the names to change in its files: each circuit it uses to the one the test simulates
        let changes: BTreeMap<String, String> =
            ck.uses.values().filter_map(|u| target(u, &new_name).map(|t| (u.clone(), t))).collect();
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        let mut stack = vec![e.dir.clone()];
        while let Some(d) = stack.pop() {
            for f in std::fs::read_dir(&d).map_err(|err| format!("{}: {err}", d.display()))?.flatten() {
                let p = f.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                let rel = p.strip_prefix(&e.dir).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                if rel == "history.json" {
                    continue;
                }
                let mut b = std::fs::read(&p).map_err(|err| format!("{}: {err}", p.display()))?;
                if rel == "toa.yaml" || rel == "ckt.yaml" {
                    let mut t = String::from_utf8(b).map_err(|_| format!("{rel} of {c} is not UTF-8"))?;
                    t = replace_names(&t, &changes);
                    if rel == "toa.yaml" {
                        if t.lines().any(|l| l.starts_with("references:")) {
                            return Err(format!("{c} has references already; this tool does not merge them"));
                        }
                        let what = if word == "va" { "with Verilog-A models" } else { "as the test simulates it" };
                        let mut lines: Vec<String> = t
                            .lines()
                            .filter(|l| !l.starts_with("base:"))
                            .map(|l| {
                                if l.starts_with("title:") {
                                    format!("title: {}", yaml::scalar(&format!("{title}, {what}"), false))
                                } else {
                                    l.to_string()
                                }
                            })
                            .collect();
                        lines.push("references:".into());
                        lines.push("  toa:".into());
                        let note = if word == "va" {
                            format!("the circuit this variant stands for, with {} as Verilog-A", set.join(", "))
                        } else {
                            format!("the circuit this variant stands for, with {}", said.join(", "))
                        };
                        lines.push(format!("  - {{object: {c}, note: {}}}", yaml::scalar(&note, true)));
                        t = lines.join("\n") + "\n";
                        toa_core::manifest::parse(t.as_bytes()).map_err(|p| {
                            format!(
                                "the variant of {c}: {}",
                                p.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("; ")
                            )
                        })?;
                    }
                    b = t.into_bytes();
                }
                if rel == "README.md" {
                    let mut t = String::from_utf8_lossy(&b).into_owned();
                    if word == "va" {
                        t.push_str(&format!(
                            "\nThis is a variant of {} for the Maestro view `{}`, which simulates {} as Verilog-A (a config view binds them); see `references`.\n",
                            circuit_ref(c),
                            sh.source,
                            set.join(", ")
                        ));
                    } else {
                        t.push_str(&format!(
                            "\nThis is a variant of {} for the Maestro view `{}`, which simulates {} (a config view binds them); see `references`.\n",
                            circuit_ref(c),
                            sh.source,
                            said.join(", ")
                        ));
                    }
                    b = t.into_bytes();
                }
                files.push((rel, b));
            }
        }
        files.sort();
        drafts.push(Draft {
            prefix: "ckt",
            name: name.clone(),
            label: format!("{module}/{word}-{short}.g1"),
            group: module,
            files,
        });
        new_name.insert(c.clone(), name);
    }
    let top_name = repl.get(&top.name).unwrap_or(&top.name);
    let dut = new_name.get(top_name).cloned().ok_or("no variant of the block was made")?;
    Ok((dut, drafts))
}

/// The circuit of another schematic view of a cell (13.1): the netlist rnl-virtuoso exported,
/// without the cell's own symbol (the interface of the schematic has it), the Verilog-A models
/// it instantiates, and `uses` as the test binds them (`target`). Named after the module and the
/// view, and the set of changes of the test (`changed`) when it uses circuits the test changes.
#[allow(clippy::too_many_arguments)]
fn view_draft(
    sh: &Shared,
    ck: &Ckt,
    o: &Other,
    target: &dyn Fn(&str) -> Option<String>,
    va_files: &[(String, String, Vec<String>)],
    skipped_mods: &BTreeMap<String, String>,
    pins: &[(&String, &Pin)],
    changed: Option<&str>,
) -> Result<Draft, String> {
    let export = crate::export::read(&o.dir)?;
    let path = o.dir.join(&o.file);
    let original = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    // (`global 0` and the time of the export left out, as convert does)
    let (original, _) = spectre::drop_generated_on(&original);
    let (original, globals) = spectre::drop_global_ground(&original);
    if !globals.kept.is_empty() {
        return Err(format!(
            "{}: '{}' at the outermost level; this tool does not make that a circuit of another view yet",
            o.file, globals.kept[0].1
        ));
    }
    if original.contains('\r') {
        return Err(format!("{}: CR line ends; copy the export without converting them", path.display()));
    }
    let net = spectre::parse(&original).map_err(|e| format!("{}: {e}", o.file))?;
    if let Some((line, what)) = net.forbidden.first() {
        return Err(format!("{}:{line}: '{what}' is not allowed in a TOA netlist (13.4)", o.file));
    }
    let sub =
        net.subckts.iter().find(|s| s.name == ck.subckt).ok_or(format!("{}: no subcircuit {}", o.file, ck.subckt))?;
    if net.subckts.len() != 1 || !net.outside.is_empty() {
        return Err(format!(
            "{}: more than the subcircuit {}; export the view without its hierarchy",
            o.file, ck.subckt
        ));
    }
    if let Some((line, what)) = spectre::local_details(&original, &export.local_words()).first() {
        return Err(format!("{}:{line}: {what} must not be in an object", o.file));
    }
    let mut lines: Vec<String> = original.split('\n').map(String::from).collect();
    let recs = rnl::records(&lines).map_err(|e| format!("{}: {e}", o.file))?;
    let header = recs
        .first()
        .filter(|r| r.is_header() && r.end < sub.start)
        .ok_or(format!("{}: no RNL header record before the subcircuit", o.file))?
        .clone();
    let base = |p: &str| p.rsplit(['/', '\\']).next().unwrap_or(p).to_string();
    let mut packages: Vec<(String, Vec<u8>)> = Vec::new();
    for p in rnl::header_paths(&lines, &header) {
        let name = base(&p);
        if !["eda-symbol.rnl", "eda-style.rnl"].contains(&name.as_str()) {
            return Err(format!("{}: the package file {p} is not eda-symbol or eda-style", o.file));
        }
        if p.contains("..") || p.starts_with('/') {
            return Err(format!("{}: the package path {p} leaves the export", o.file));
        }
        let b = std::fs::read(o.dir.join(&p)).map_err(|e| format!("cannot read {p}: {e}"))?;
        if !packages.iter().any(|(n, _)| *n == name) {
            packages.push((name, b));
        }
    }
    let texts: Vec<String> = packages.iter().map(|(_, b)| String::from_utf8_lossy(b).into_owned()).collect();
    rnl::take_own_symbol(&mut lines, sub.start, sub.end, &texts).map_err(|e| format!("{}: {e}", o.file))?;
    // what each instance is
    let mut uses: BTreeMap<String, String> = BTreeMap::new();
    let mut carried: Vec<(String, Vec<u8>)> = Vec::new();
    let mut carried_from: Vec<String> = Vec::new();
    let (mut ideal, mut devices) = (false, BTreeSet::new());
    // modules of libraries not exported, by library: devices of the device definition files
    let mut skipped: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for i in &sub.instances {
        if let Some(u) = ck.uses.get(&i.master) {
            uses.insert(i.master.clone(), target(u).unwrap_or_else(|| u.clone()));
        } else if let Some(lib) = skipped_mods.get(&i.master) {
            skipped.entry(lib.clone()).or_default().insert(i.master.clone());
        } else if let Some((p, text, _)) = va_files.iter().find(|(_, _, ms)| ms.contains(&i.master)) {
            if !carried_from.contains(p) {
                let n = va_name(p, &carried);
                carried.push((n, text.clone().into_bytes()));
                carried_from.push(p.clone());
            }
        } else if crate::convert::is_primitive(&i.master) {
            ideal = true;
        } else {
            devices.insert(i.master.clone());
        }
    }
    if !devices.is_empty() {
        return Err(format!(
            "the view {} of {} has devices of the process ({}); this tool does not make that a circuit yet",
            o.view,
            o.cell,
            devices.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    // (cells of libraries not exported count as cells of another library, as standard cells do)
    let kinds: Vec<&str> = [(ideal, "ideal"), (!carried.is_empty(), "va"), (!skipped.is_empty(), "gates")]
        .iter()
        .filter(|(k, _)| *k)
        .map(|(_, n)| *n)
        .collect();
    let form = match kinds.as_slice() {
        [] => "composition",
        [one] => one,
        _ => "mixed",
    };
    // the symbols of the circuits it uses, from their interfaces
    let mut add: Vec<String> = Vec::new();
    let mut child_packages = BTreeSet::new();
    for u in ck.uses.values() {
        let ifc = sh
            .entries
            .iter()
            .find(|e| &e.name == u)
            .and_then(|e| e.type_file.as_ref()?.as_ref().ok()?.get("ifc")?.as_str().map(String::from))
            .ok_or(format!("{u}: no readable ckt.yaml"))?;
        let (module, _) = module_of(sh, &ifc)?;
        child_packages.insert(names::package_name(&module));
    }
    for p in &child_packages {
        add.push(format!("@USE-PACKAGE(name={}, version=\"0.1\")", names::rnl_quote(p)));
    }
    // instances of Verilog-A modules that ADE connects in another order than rnl-virtuoso wrote them
    // (the order of the symbol's pins), or gives parameters: each instantiates a subcircuit
    // `<module>_pins` instead, with the ports in rnl-virtuoso's order and the module inside, in its
    // own order and with the parameters, as ADE has it. The drawing stays as it is.
    let mut wrappers: Vec<(String, String, Vec<usize>, String)> = Vec::new();
    let mut rewired: Vec<(String, String, String)> = Vec::new();
    for (inst, (master, perm, raw)) in pins {
        if perm.iter().enumerate().all(|(k, j)| k == *j) && raw.is_empty() {
            continue;
        }
        let w = match wrappers.iter().find(|(_, m, p, r)| m == master && p == perm && r == raw) {
            Some((w, ..)) => w.clone(),
            None => {
                let n = wrappers.iter().filter(|(_, m, ..)| m == master).count();
                let w = if n == 0 { format!("{master}_pins") } else { format!("{master}_pins{}", n + 1) };
                wrappers.push((w.clone(), master.clone(), perm.clone(), raw.clone()));
                w
            }
        };
        rewired.push(((*inst).clone(), master.clone(), w));
    }
    for (inst, master, w) in &rewired {
        let start = (sub.start..sub.end.min(lines.len()))
            .find(|&k| lines[k].trim_start().starts_with(&format!("{inst} (")))
            .ok_or(format!("{}: the instance {inst} is not found", o.file))?;
        // the master: the first word after the `)` of the nodes, on that line or a later one of
        // the statement
        let mut at: Option<(usize, usize)> = None;
        let mut closed = false;
        for (k, l) in lines.iter().enumerate().skip(start) {
            let from = if closed {
                0
            } else {
                match l.find(')') {
                    Some(i) => {
                        closed = true;
                        i + 1
                    }
                    None => continue,
                }
            };
            let rest = &l[from..];
            let t = rest.trim_start();
            if t.is_empty() || t == "\\" {
                continue;
            }
            let after = t[master.len().min(t.len())..].chars().next();
            if t.starts_with(master.as_str()) && after.is_none_or(|c| c.is_whitespace() || c == '\\') {
                at = Some((k, from + rest.len() - t.len()));
            }
            break;
        }
        let (k, i) = at.ok_or(format!("{}: the master of {inst} is not found", o.file))?;
        lines[k].replace_range(i..i + master.len(), w);
    }
    let pins_file = format!("{}_pins.scs", ck.subckt);
    let pins_text = (!wrappers.is_empty()).then(|| {
        let mut t = String::from(
            "// Verilog-A modules with their ports in the order rnl-virtuoso wrote their instances (the\n\
             // order of the symbol's pins), and the parameters ADE gives them. Written by toa-virtuoso.\n\
             simulator lang=spectre\n",
        );
        for (w, master, perm, raw) in &wrappers {
            let text = va_files.iter().find(|(_, _, ms)| ms.contains(master)).map(|(_, t, _)| t.as_str()).unwrap_or("");
            let bits = va_port_bits(text, master)
                .filter(|b| b.len() == perm.len())
                .unwrap_or_else(|| (1..=perm.len()).map(|k| format!("p{k}")).collect());
            let mut ports = vec![String::new(); perm.len()];
            for (k, &j) in perm.iter().enumerate() {
                ports[j] = bits[k].clone();
            }
            let given = if raw.is_empty() { String::new() } else { format!(" {raw}") };
            t.push_str(&format!(
                "subckt {w} {}\n    I0 ({}) {master}{given}\nends {w}\n",
                ports.join(" "),
                bits.join(" ")
            ));
        }
        t
    });
    let recs = rnl::records(&lines).map_err(|e| format!("{}: {e}", o.file))?;
    rnl::edit_header(&mut lines, &recs[0], &|p| base(p), &add).map_err(|e| format!("{}: {e}", o.file))?;
    // the ports in the order of the schematic's, which the interface has
    let reordered = sub.ports != ck.ports;
    let mut expected = spectre::electrical(&original);
    for (inst, master, w) in &rewired {
        let old = format!(") {master}");
        if let Some(x) = expected.iter_mut().find(|x| x.starts_with(&format!("{inst} ("))) {
            if let Some(i) = x.rfind(&old) {
                x.replace_range(i..i + old.len(), &format!(") {w}"));
            }
        }
    }
    if reordered {
        // (the header record grew above it: the line is looked for)
        let head = format!("subckt {}", ck.subckt);
        let start = lines
            .iter()
            .position(|l| l.trim_start().strip_prefix(&head).is_some_and(|r| r.starts_with([' ', '\t', '\\'])))
            .ok_or("the subckt statement is not found")?;
        let mut end = start;
        while lines[end].trim_end().ends_with('\\') {
            end += 1;
        }
        let line = format!("subckt {} {}", ck.subckt, ck.ports.join(" "));
        let old = spectre::electrical(&lines[start..=end].join("\n"));
        lines.splice(start..=end, [line.clone()]);
        let at = expected.iter().position(|x| old.first() == Some(x)).ok_or("the subckt statement is not found")?;
        expected[at] = line;
    }
    let netlist = lines.join("\n");
    if spectre::electrical(&netlist) != expected {
        return Err(format!("{}: changing the RNL records changed the netlist; this is a bug of toa-virtuoso", o.file));
    }
    let (module, _) = module_of(sh, &ck.ifc)?;
    let stem = format!("{module}-{}", o.view);
    let tag = names::tags(&[names::mapped(&match changed {
        Some(h) => format!("{stem}-{h}"),
        None => stem,
    })])
    .remove(0);
    let name = format!("ckt_draft-{tag}");
    let netlist_name = base(&o.file);
    let mut listed = vec![Y::s(&netlist_name)];
    if pins_text.is_some() {
        listed.push(Y::s(&pins_file));
    }
    listed.extend(carried.iter().map(|(n, _)| Y::s(n)));
    let mut deps: Vec<String> = vec![ck.ifc.clone()];
    for u in uses.values() {
        if !deps.contains(u) {
            deps.push(u.clone());
        }
    }
    let carried_licences: Vec<&str> = packages.iter().map(|_| "CC0-1.0").collect();
    let licence = crate::convert::license_with_packages(sh.license, &carried_licences);
    let mut top_y = vec![
        ("toa".to_string(), Y::Num("1".into())),
        ("type".into(), Y::s("ckt")),
        ("title".into(), Y::s(format!("{}, view {}", o.cell, o.view))),
        (
            "description".into(),
            Y::s(format!(
                "The view {} of the Virtuoso cell {}, which the Maestro view {} simulates in place of its schematic; exported with rnl-virtuoso.",
                o.view, o.cell, sh.source
            )),
        ),
        ("license".into(), Y::s(licence)),
    ];
    if let Some(a) = sh.author {
        top_y.push(("author".into(), Y::s(a)));
    }
    let mut dep_y = vec![("toa".to_string(), Y::Seq(deps.iter().map(Y::s).collect()))];
    if !skipped.is_empty() {
        let files: Vec<Y> = skipped
            .iter()
            .map(|(lib, ms)| {
                Y::Flow(vec![
                    ("file".to_string(), Y::s(device_file_name(lib))),
                    ("match".into(), Y::FlowSeq(ms.iter().map(|m| Y::s(format!("subckt {m} ("))).collect())),
                ])
            })
            .collect();
        dep_y.push(("file".into(), Y::Seq(files)));
    }
    top_y.push(("dependencies".into(), Y::Map(dep_y)));
    top_y.push((
        "references".into(),
        Y::Map(vec![(
            "toa".into(),
            Y::Seq(vec![Y::Flow(vec![
                ("object".into(), Y::s(&o.schematic)),
                ("note".into(), Y::s(format!("the schematic of {}; this is its view {}", o.cell, o.view))),
            ])]),
        )]),
    ));
    let mut ckt_y = vec![
        ("ifc".to_string(), Y::s(&ck.ifc)),
        ("subckt".into(), Y::s(&ck.subckt)),
        ("form".into(), Y::s(form)),
        ("files".into(), Y::Map(vec![("netlist".into(), Y::FlowSeq(listed))])),
    ];
    if !uses.is_empty() {
        ckt_y.push(("uses".into(), Y::Map(uses.iter().map(|(k, v)| (k.clone(), Y::s(v))).collect())));
    }
    let mut readme = format!(
        "# {}, view {}\n\nThe view `{}` of the Virtuoso cell `{}`, which the Maestro view `{}` simulates in place of the schematic (a config view binds it); exported with rnl-virtuoso and turned into a TOA circuit with toa-virtuoso. The schematic is {}.\n\n- `{netlist_name}`: the Spectre netlist, with its drawing in RNL 0.4 records{}.\n",
        o.cell,
        o.view,
        o.view,
        o.cell,
        sh.source,
        circuit_ref(&o.schematic),
        if reordered {
            "; its ports are in the order of the schematic, which rnl-virtuoso wrote in the order of the view"
        } else {
            ""
        }
    );
    if !packages.is_empty() {
        let names: Vec<String> = packages.iter().map(|(n, _)| format!("`{n}`")).collect();
        readme
            .push_str(&format!("- {}: the symbol and style packages the drawing uses (CC0-1.0).\n", names.join(", ")));
    }
    if globals.dropped > 0 {
        readme.push_str("- The statement `global 0` that rnl-virtuoso writes at the outermost level is left out: node 0 is the global ground of Spectre anyway.\n");
    }
    if !wrappers.is_empty() {
        let list: Vec<String> = wrappers.iter().map(|(w, ..)| format!("`{w}`")).collect();
        readme.push_str(&format!(
            "- `{pins_file}`: the subcircuits {}: a Verilog-A model with its ports in the order the drawing connects them, and the parameters the Maestro view gives it.\n",
            list.join(", ")
        ));
    }
    for (lib, ms) in &skipped {
        let list: Vec<String> = ms.iter().map(|m| format!("`{m}`")).collect();
        readme.push_str(&format!(
            "- {}: cells of `{lib}`, a library not exported: devices, defined in the device definition file `{}` of `dependencies.file`; their Verilog-A is a model of the test plan.\n",
            list.join(", "),
            device_file_name(lib)
        ));
    }
    for ((n, _), p) in carried.iter().zip(&carried_from) {
        readme.push_str(&format!(
            "- `{n}`: a Verilog-A model it instantiates{}.\n",
            if p.contains("/dfII/samples/") {
                ", from the samples of the simulator (its licence is the vendor's)"
            } else {
                ""
            }
        ));
    }
    if uses.is_empty() {
        readme.push_str("- Subcircuits: none.\n");
    } else {
        let subs: Vec<String> = uses.keys().map(|k| format!("`{k}`")).collect();
        readme.push_str(&format!(
            "- Subcircuits, each a circuit of its own (see `uses`), as the Maestro view simulates them: {}.\n",
            subs.join(", ")
        ));
    }
    let mut files = vec![
        ("toa.yaml".to_string(), yaml::write_checked(&top_y)?.into_bytes()),
        ("ckt.yaml".to_string(), yaml::write_checked(&ckt_y)?.into_bytes()),
        (netlist_name, netlist.into_bytes()),
        ("README.md".to_string(), readme.into_bytes()),
    ];
    if let Some(t) = pins_text {
        files.push((pins_file, t.into_bytes()));
    }
    files.extend(packages);
    files.extend(carried);
    Ok(Draft { prefix: "ckt", name, label: format!("{module}/{}.g1", names::mapped(&o.view)), group: module, files })
}

/// The name of a test without the library that migrated views put in front: ADE XL names tests
/// `<library>:<cell>:<n>`, ADE L `<library>_<cell>_<n>`. When the test's name holds the cell's,
/// it starts there: `tb_inv:1` of `DEMO:tb_inv:1`, `_tb_inv_1` of `DEMO__tb_inv_1`.
pub fn test_name<'a>(cell: &str, test: &'a str) -> &'a str {
    match test.find(cell) {
        Some(i) if i > 0 && !cell.is_empty() => &test[i..],
        _ => test,
    }
}

/// The short name of a test in names of drafts and readable names: the test, after the Maestro
/// cell unless it starts with it, by the one rule: `tb-inv-1`, `tb-inv-tran`.
pub fn short_name(cell: &str, test: &str) -> String {
    let t = names::mapped(test_name(cell, test));
    let c = names::mapped(cell);
    if t.starts_with(&c) {
        t
    } else {
        names::mapped(&format!("{c}-{t}"))
    }
}

/// A short name with the name of the Maestro view after the cell's: `tb-amp-noise-1` for the
/// test 1 of the view `maestro_noise` of `tb_amp`, so that it stays when the name is cut short.
pub fn tagged(short: &str, cell: &str, view: &str) -> String {
    let c = names::mapped(cell);
    match short.strip_prefix(c.as_str()) {
        Some(rest) => names::mapped(&format!("{c}-{view}{rest}")),
        None => names::mapped(&format!("{view}-{short}")),
    }
}

/// The licence of a testbench: the design's, and CC0-1.0 of the drawing's packages.
fn license_of(design: &str, packages: &[(String, Vec<u8>)]) -> String {
    if packages.is_empty() || design == "CC0-1.0" {
        return design.to_string();
    }
    if design.contains(" OR ") || design.contains(" WITH ") {
        format!("({design}) AND CC0-1.0")
    } else {
        format!("{design} AND CC0-1.0")
    }
}

/// [`probe_names`] for each instance of the socket in turn.
fn probe_all(
    text: &str,
    insts: &[String],
    net_probe: &BTreeMap<String, String>,
    used: &mut Vec<String>,
    inside: &mut BTreeSet<String>,
) -> String {
    let mut t = text.to_string();
    for i in insts {
        t = probe_names(&t, i, net_probe, used, inside);
    }
    t
}

/// A text with `<inst>.<net>` written `<inst>.<probe>` for the nets that have a probe; names inside
/// the block that have none are collected in `inside`, the probes used in `used`.
pub fn probe_names(
    text: &str,
    inst: &str,
    net_probe: &BTreeMap<String, String>,
    used: &mut Vec<String>,
    inside: &mut BTreeSet<String>,
) -> String {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let pat = format!("{inst}.");
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(&pat) {
        let before = rest[..i].chars().last();
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if before.is_some_and(|c| ident(c) || c == '.') {
            out.push_str(&pat);
            rest = &rest[pat.len()..];
            continue;
        }
        let path_end = pat.len() + path_len(&rest[pat.len()..]);
        // ADE writes a bit of a bus inside the block `DATA\<3\>`, rnl-virtuoso's netlist `DATA_3`
        let path = &bits(&rest[pat.len()..path_end]);
        match net_probe.get(path) {
            Some(probe) => {
                out.push_str(&pat);
                out.push_str(probe);
                if !used.contains(probe) {
                    used.push(probe.clone());
                }
            }
            None => {
                if !path.is_empty() && !net_probe.values().any(|p| p == path) {
                    inside.insert(format!("{inst}.{path}"));
                }
                out.push_str(&pat);
                out.push_str(path);
            }
        }
        rest = &rest[path_end..];
    }
    out.push_str(rest);
    out
}

/// A circuit as a README names it: by its name once it is an object; a draft by what `references`
/// says, since sealing changes the names in the manifests, not in the text of a README.
fn circuit_ref(name: &str) -> String {
    if names::is_object(name) {
        format!("the circuit `{name}` (`references`)")
    } else {
        "the circuit `references` names".to_string()
    }
}

/// The length of a path at the start of `s`: names, dots and the bits of buses as ADE escapes
/// them (`\<3\>`).
fn path_len(s: &str) -> usize {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.' {
            i += 1;
        } else if s[i..].starts_with("\\<") {
            let digits = s[i + 2..].bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 || !s[i + 2 + digits..].starts_with("\\>") {
                break;
            }
            i += 2 + digits + 2;
        } else {
            break;
        }
    }
    i
}

fn py_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Where the netlist of a test is in a directory of netlists: `<dir>/<test>/input.scs` or
/// `<dir>/<test>/netlist/input.scs`, the test named as a config is (`:` and the like as `_`).
pub fn netlist_of(dir: &Path, test: &str) -> Option<PathBuf> {
    for name in [test.to_string(), names::config_name(test)] {
        for rel in ["input.scs", "netlist/input.scs"] {
            let p = dir.join(&name).join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_probes_in_place_of_nets() {
        let map: BTreeMap<String, String> = [("INTP".to_string(), "int_p".to_string())].into();
        let (mut used, mut inside) = (Vec::new(), BTreeSet::new());
        let s = probe_names("save V1:p I0.INTP XI0.INTN I0.INTN", "I0", &map, &mut used, &mut inside);
        assert_eq!(s, "save V1:p I0.int_p XI0.INTN I0.INTN");
        assert_eq!(used, ["int_p"]);
        assert_eq!(inside.iter().collect::<Vec<_>>(), ["I0.INTN"]);
        let (mut used, mut inside) = (Vec::new(), BTreeSet::new());
        let s = probe_names("pnoise ( I0.INTP I0.x.y ) pnoise", "I0", &map, &mut used, &mut inside);
        assert_eq!(s, "pnoise ( I0.int_p I0.x.y ) pnoise");
        assert!(inside.contains("I0.x.y"));
    }

    #[test]
    fn a_bit_of_a_bus_inside_the_block_is_a_probe_of_its_own() {
        let (mut used, mut inside) = (Vec::new(), BTreeSet::new());
        let text = r"save I0.I1.BUS\<3\> I0.I1.BUS\<0\> I0.A\<x\> OUT_B\<3\>";
        probe_names(text, "I0", &BTreeMap::new(), &mut used, &mut inside);
        assert_eq!(inside.iter().collect::<Vec<_>>(), ["I0.A", "I0.I1.BUS_0", "I0.I1.BUS_3"]);
        let map: BTreeMap<String, String> =
            [("I1.BUS_3".to_string(), "I1_BUS_3".to_string()), ("I1.BUS_0".to_string(), "I1_BUS_0".to_string())].into();
        let (mut used, mut inside) = (Vec::new(), BTreeSet::new());
        let s = probe_names(r"save I0.I1.BUS\<3\> I0.I1.BUS\<0\> OUT_B\<3\>", "I0", &map, &mut used, &mut inside);
        assert_eq!(s, r"save I0.I1_BUS_3 I0.I1_BUS_0 OUT_B\<3\>");
        assert_eq!(used, ["I1_BUS_3", "I1_BUS_0"]);
    }

    #[test]
    fn reads_instances_and_analyses() {
        assert_eq!(
            instance("I0 (CLK OUTN 0) AMP_CORE"),
            Some(("I0".to_string(), vec!["CLK".to_string(), "OUTN".into(), "0".into()], "AMP_CORE".to_string()))
        );
        assert_eq!(instance("pss pss fund=5G"), None);
        let top: Vec<Top> = [
            "pss  pss  fund=5G",
            "pnoise  (  I0.INTP  I0.INTN  )  pnoise  sweeptype=relative",
            "V1 (VDD 0) vsource dc=VDD",
        ]
        .iter()
        .map(|t| Top { text: t.to_string(), lines: vec![t.to_string()] })
        .collect();
        let a = analyses_of(&top);
        assert_eq!(a.get("pss").map(String::as_str), Some("pss"));
        assert_eq!(a.get("pnoise").map(String::as_str), Some("pnoise"));
        assert_eq!(a.len(), 2);
    }

    #[test]
    fn tells_extractions_from_other_schematics() {
        for v in ["calibre", "av_extracted", "starrc", "schematic_pex", "QRC"] {
            assert!(is_extracted(v), "{v}");
        }
        for v in ["schematic_ideal", "schematic_alt", "cmos_sch", "behavioral"] {
            assert!(!is_extracted(v), "{v}");
        }
        // the cell and view of a subcircuit, from the comments ADE writes before it
        let ade = read_ade("// Library name: L\n// Cell name: CAP\n// View name: schematic\nsubckt CAP_schematic A B\nends CAP_schematic\n// Cell name: X\nsubckt Y A\nends Y\n").unwrap();
        assert_eq!((ade.subs[0].cell.as_str(), ade.subs[0].view.as_deref()), ("CAP", Some("schematic")));
        assert_eq!(
            (ade.subs[1].cell.as_str(), ade.subs[1].view.as_deref()),
            ("Y", None),
            "comments about another cell"
        );
    }

    #[test]
    fn names_of_other_maestro_views() {
        assert_eq!(tagged(&short_name("_tb_amp", "LIB:_tb_amp:1"), "_tb_amp", "noise"), "tb-amp-noise-1");
        assert_eq!(tagged("other-1", "_tb_amp", "noise"), "noise-other-1");
    }

    #[test]
    fn guesses_units() {
        assert_eq!(guess_unit("average(VT(\"/OUT\"))"), Some("V"));
        assert_eq!(guess_unit("delay(?wf1 VT(\"/IN\") ?value1 0.45 ?wf2 VT(\"/OUT\") ?value2 0.45)"), Some("s"));
        assert_eq!(guess_unit("integ(IT(\"/V1/PLUS\") 0 1n)"), Some("C"));
        assert_eq!(guess_unit("VT(\"/A\") * 2"), None);
    }
}
