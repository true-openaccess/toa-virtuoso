//! The report of an export of a Maestro view for its designer (`maestro --report`): the tests
//! exported and not, with why; the outputs left out; what the tool guessed (units and
//! tolerances of metrics, `--defaults`) and what is missing (units of parameters), with a
//! configuration to fill in and export again with. It is not part of the library.

use toa_core::manifest::{Node, Value};

use crate::tbn::TestOut;
use crate::yaml::{self, Y};

/// What the report is about.
pub struct View<'a> {
    /// The library, cell and (when not `maestro`) the view.
    pub source: &'a str,
    pub outs: &'a [TestOut],
    /// Tests that were not exported, with why.
    pub failed: &'a [(String, String)],
    /// Tests the view has disabled.
    pub disabled: &'a [String],
    /// The test plan, when one was made.
    pub plan: Option<&'a str>,
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

fn code(s: &str) -> String {
    let s = s.replace('\n', " ");
    if s.contains('`') {
        format!("`` {s} ``")
    } else {
        format!("`{s}`")
    }
}

/// The parameters of a testbench without a unit, with their defaults, from its `tbn.yaml`.
fn unitless(o: &TestOut) -> Vec<(String, String)> {
    let Some((_, bytes)) = o.draft.files.iter().find(|(n, _)| n == "tbn.yaml") else { return Vec::new() };
    let Ok(t) = toa_core::manifest::parse(bytes) else { return Vec::new() };
    let mut out = Vec::new();
    for (k, v) in t.get("parameters").and_then(Node::as_map).unwrap_or(&[]) {
        if v.get("unit").is_none() {
            let d = match v.get("default").map(|d| &d.value) {
                Some(Value::Str(s)) => s.clone(),
                Some(Value::Int(i)) => i.to_string(),
                Some(Value::Float(f)) => yaml::number_text(*f),
                _ => String::new(),
            };
            out.push((k.text.clone(), d));
        }
    }
    out
}

/// The unit an output's name hints at, when it hints at one: `pwr` a power, `td` a time.
fn hinted(name: &str) -> Option<&'static str> {
    let n = name.to_ascii_lowercase();
    let has =
        |ws: &[&str]| ws.iter().any(|w| n == *w || n.starts_with(&format!("{w}_")) || n.ends_with(&format!("_{w}")));
    if has(&["pwr", "power", "pdiss"]) {
        Some("W")
    } else if has(&["td", "tpd", "delay", "period", "trise", "tfall", "tr", "tf"]) {
        Some("s")
    } else if has(&["freq", "fclk", "bw", "ugb", "ugf", "gbw"]) {
        Some("Hz")
    } else if has(&["energy", "ener"]) {
        Some("J")
    } else {
        None
    }
}

/// The report, in Markdown.
pub fn markdown(v: &View) -> String {
    let mut s = format!(
        "# Export of the Maestro view {}\n\nWritten by toa-virtuoso {} for the designer of the view to check. It is not part of the library.\n\n",
        v.source,
        crate::VERSION
    );
    let total = v.outs.len() + v.failed.len();
    s.push_str(&format!(
        "{} of {total} enabled test(s) exported{}{}.\n\n",
        v.outs.len(),
        v.plan.map(|p| format!(", in the test plan `{p}`")).unwrap_or_default(),
        if v.disabled.is_empty() { String::new() } else { format!("; {} disabled in the view", v.disabled.len()) }
    ));

    s.push_str("## Tests exported\n\n");
    if v.outs.is_empty() {
        s.push_str("None.\n\n");
    } else {
        s.push_str(
            "| Test | Testbench | Block measured | Metrics | Outputs left out | Drawing |\n|---|---|---|---|---|---|\n",
        );
        for o in v.outs {
            s.push_str(&format!(
                "| {} | `{}` | `{}` | {} | {} | {} |\n",
                code(&o.test),
                o.draft.name,
                o.dut,
                o.metrics.len(),
                o.skipped.len(),
                if o.has_drawing { "yes" } else { "no" }
            ));
        }
        s.push('\n');
    }

    let no_drawing: Vec<&TestOut> = v.outs.iter().filter(|o| !o.has_drawing).collect();
    if !no_drawing.is_empty() {
        s.push_str("## Testbenches without a drawing\n\n");
        s.push_str("These testbenches were exported without `--drawing`, so `tb.scs` has no RNL schematic drawing (optional in TOA 0.2, but viewers such as Gazettoa cannot draw the testbench schematic). Export each testbench cell with `rnl-virtuoso` and re-run `maestro` with the `--drawing` option below:\n\n");
        s.push_str("| Test | Testbench | Cell to export | Option |\n|---|---|---|---|\n");
        for o in &no_drawing {
            let cell_ref = if o.tb_lib.is_empty() { o.tb_cell.clone() } else { format!("{}/{}", o.tb_lib, o.tb_cell) };
            s.push_str(&format!(
                "| {} | `{}` | `{}` | `--drawing {}=<dir>` |\n",
                code(&o.test),
                o.draft.name,
                cell_ref,
                o.tb_cell
            ));
        }
        s.push('\n');
    }

    s.push_str("## Tests not exported\n\n");
    if v.failed.is_empty() && v.disabled.is_empty() {
        s.push_str("None.\n\n");
    } else {
        for (t, why) in v.failed {
            s.push_str(&format!("- {}: {}\n", code(t), why.replace('\n', " ")));
        }
        for t in v.disabled {
            s.push_str(&format!("- {}: disabled in the view.\n", code(t)));
        }
        s.push('\n');
    }

    let left: Vec<(&str, &(String, String))> =
        v.outs.iter().flat_map(|o| o.skipped.iter().map(move |x| (o.test.as_str(), x))).collect();
    if !left.is_empty() {
        s.push_str("## Outputs left out of the tests exported\n\nTo keep one, change the output in ADE, or give it in the configuration (`metrics.<output>.expression`).\n\n");
        for (t, (out, why)) in left {
            s.push_str(&format!("- {} / {}: {}\n", code(t), code(out), why.replace('\n', " ")));
        }
        s.push('\n');
    }

    // what the tool guessed, metric by metric
    let guessed: Vec<(&TestOut, &crate::tbn::Metric)> =
        v.outs.iter().flat_map(|o| o.metrics.iter().filter(|m| !m.defaults.is_empty()).map(move |m| (o, m))).collect();
    let unitless: Vec<(&TestOut, String, String)> =
        v.outs.iter().flat_map(|o| unitless(o).into_iter().map(move |(n, d)| (o, n, d))).collect();
    if !v.outs.is_empty() {
        s.push_str("## To confirm: what the tool guessed\n\n");
    }
    if v.outs.is_empty() {
    } else if guessed.is_empty() {
        s.push_str("Nothing: every metric has its unit and tolerance from the configuration.\n\n");
    } else {
        s.push_str(
            "Maestro does not record the unit or tolerance of an output. These the tool guessed (`--defaults`): the unit from the outermost function of the expression (`unknown` when it could not), the tolerance 0.1 %. Please check each, especially an `unknown` unit and a unit that the output's name contradicts.\n\n\
             | Test | Metric | ADE output | Expression | Unit | Tolerance | Guessed | Look at |\n|---|---|---|---|---|---|---|---|\n",
        );
        for (o, m) in &guessed {
            let tol: Vec<String> = m.tolerance.iter().map(|(k, v)| format!("{k} {v}")).collect();
            let unit = if m.unit == "unknown" { "**unknown**".to_string() } else { format!("`{}`", m.unit) };
            let look = match hinted(&m.id) {
                Some(h) if m.unit == "unknown" => format!("no unit guessed; the name suggests `{h}`"),
                _ if m.unit == "unknown" => "no unit guessed".to_string(),
                Some(h) if h != m.unit && m.defaults.iter().any(|d| d == "unit") => {
                    format!("the name suggests `{h}`")
                }
                _ => String::new(),
            };
            s.push_str(&format!(
                "| {} | `{}` | {} | {} | {unit} | {} | {} | {look} |\n",
                code(&o.test),
                m.id,
                code(&cell(&m.output)),
                code(&cell(&m.expression)),
                tol.join(", "),
                m.defaults.join(", ")
            ));
        }
        s.push('\n');
    }
    if !unitless.is_empty() {
        s.push_str("## To give: units of parameters\n\nThe design variables that became parameters of the testbenches have no unit (Maestro does not record one). A unit is optional, but helps whoever runs the test.\n\n| Test | Parameter | Default |\n|---|---|---|\n");
        for (o, n, d) in &unitless {
            s.push_str(&format!("| {} | `{n}` | {} |\n", code(&o.test), code(d)));
        }
        s.push('\n');
    }
    if !guessed.is_empty() || !unitless.is_empty() {
        s.push_str(&format!(
            "## A configuration to fill in\n\nThe guesses above as a configuration. Correct what is wrong, give the units of the parameters (each `#` line), and export again with `--config <this file>`; what the configuration gives is then no longer a default.\n\n```yaml\n{}```\n",
            config(&guessed, &unitless)
        ));
    }
    s
}

/// The configuration of the guesses: `tests.<test>.metrics.<output>` and the parameters
/// without a unit as comments.
pub fn config(guessed: &[(&TestOut, &crate::tbn::Metric)], unitless: &[(&TestOut, String, String)]) -> String {
    let mut tests: Vec<&str> = Vec::new();
    for t in guessed.iter().map(|(o, _)| o.test.as_str()).chain(unitless.iter().map(|(o, _, _)| o.test.as_str())) {
        if !tests.contains(&t) {
            tests.push(t);
        }
    }
    let mut s = String::from("tests:\n");
    for t in tests {
        s.push_str(&format!("  {}:\n", yaml::scalar(t, false)));
        let ms: Vec<&&crate::tbn::Metric> = guessed.iter().filter(|(o, _)| o.test == t).map(|(_, m)| m).collect();
        if !ms.is_empty() {
            s.push_str("    metrics:\n");
            for m in ms {
                let mut item = vec![];
                if m.defaults.iter().any(|d| d == "id") {
                    item.push(("id".to_string(), Y::s(&m.id)));
                }
                item.push(("unit".to_string(), Y::s(&m.unit)));
                let tol: Vec<(String, Y)> = m.tolerance.iter().map(|(k, v)| (k.clone(), Y::Num(v.clone()))).collect();
                item.push(("tolerance".to_string(), Y::Flow(tol)));
                let line = yaml::write(&[(m.output.clone(), Y::Flow(item))]);
                s.push_str(&format!("      {}   # guessed: {}\n", line.trim_end(), m.defaults.join(", ")));
            }
        }
        let ps: Vec<&String> = unitless.iter().filter(|(o, _, _)| o.test == t).map(|(_, n, _)| n).collect();
        if !ps.is_empty() {
            s.push_str("    # parameters:\n");
            for n in ps {
                s.push_str(&format!("    #   {}: {{unit: }}\n", yaml::scalar(n, false)));
            }
        }
    }
    s
}
