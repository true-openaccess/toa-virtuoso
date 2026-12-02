//! Reading the setup of a Maestro (ADE Assembler) cellview from its files: `maestro.sdb` for the
//! tests, the global variables and sweeps, corners and specs, and `active.state` for each test's
//! analyses, outputs, variables and model files. An ADE XL view (`adexl`, `data.sdb`) is first
//! migrated to Maestro in Virtuoso (`maeMigrateADEXLToMaestro`); its old state files are not read.

use std::path::{Path, PathBuf};

use crate::xml::{self, El};

/// An output of a test: a signal to save or plot, or an expression.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    /// The name given in ADE, if any.
    pub name: Option<String>,
    /// The name ADE shows: the name, else the expression or the signal.
    pub unique: String,
    pub expression: Option<String>,
    pub signal: Option<String>,
    /// Saved by the netlist (a signal output with the save box ticked).
    pub save: bool,
}

/// A design variable: its value as written in ADE (a number with a scale factor, an expression
/// or a sweep such as `{From/To}Linear:300m:50m:700m{From/To}`).
#[derive(Debug, Clone, PartialEq)]
pub struct Var {
    pub name: String,
    pub value: String,
    pub enabled: bool,
}

/// A spec of an output: `lt`, `gt`, `min` (minimize), `max` (maximize), `range`, `tol`.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub test: String,
    pub output: String,
    pub kind: String,
    pub min: String,
    pub max: String,
}

/// A model file of a corner: the file, its sections (several make a corner group) and the test it
/// is for (`All`, or one test).
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub file: String,
    pub sections: Vec<String>,
    pub test: String,
}

/// A corner: variables (temperature among them) and model files with sections.
#[derive(Debug, Clone, PartialEq)]
pub struct Corner {
    pub name: String,
    pub enabled: bool,
    pub vars: Vec<(String, String)>,
    pub models: Vec<Model>,
    /// Tests this corner does not run.
    pub disabled_tests: Vec<String>,
    /// The model group it uses in place of its own models.
    pub model_group: Option<String>,
    /// A corner of fixed statistical variables, made from a sample of a Monte Carlo run.
    pub statistical: bool,
    /// Specs set for this corner only.
    pub specs: usize,
}

/// The options of the Monte Carlo mode of a setup, as written (empty when not set).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MonteCarlo {
    pub method: String,
    pub points: String,
    pub sampling: String,
    pub seed: String,
    pub first: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Test {
    pub name: String,
    pub enabled: bool,
    pub lib: String,
    pub cell: String,
    pub view: String,
    pub simulator: String,
    /// The test's own variables (used where a global one is disabled or absent).
    pub vars: Vec<Var>,
    /// The analyses it runs.
    pub analyses: Vec<String>,
    pub outputs: Vec<Output>,
    /// Model files and sections that are enabled (`#` in ADE disables one).
    pub models: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Setup {
    pub dir: PathBuf,
    pub mode: String,
    pub tests: Vec<Test>,
    pub vars: Vec<Var>,
    /// `<allvarsdisabled>1</allvarsdisabled>`: every global variable is off.
    pub all_vars_disabled: bool,
    pub corners: Vec<Corner>,
    pub specs: Vec<Spec>,
    /// The options of the Monte Carlo mode, when the setup has them.
    pub monte_carlo: Option<MonteCarlo>,
    /// Sweeps of device parameters (`<parameters>`), which are not exported.
    pub device_parameters: bool,
}

/// The value of an `<option>NAME<value>…</value></option>` among the children of `el`.
fn option(el: &El, name: &str) -> String {
    el.all("option").find(|o| o.text == name).and_then(|o| o.child("value")).map(|v| v.text.clone()).unwrap_or_default()
}

fn vars_of(el: Option<&El>) -> Vec<Var> {
    let Some(el) = el else { return Vec::new() };
    el.all("var")
        .map(|v| Var {
            name: v.text.clone(),
            value: v.value_of("value").unwrap_or_default(),
            enabled: v.attr("enabled") != Some("0"),
        })
        .collect()
}

/// A field of `active.state` decoded: strings without their quotes, `nil` as nothing, other
/// SKILL values as written.
fn field(el: &El, name: &str) -> Option<String> {
    let f = el.named("field", name)?;
    let t = f.text.as_str();
    if t == "nil" || t.is_empty() {
        return None;
    }
    if f.attr("Type") == Some("string") {
        let inner = t.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(t);
        return Some(inner.replace("\\\"", "\"").replace("\\\\", "\\"));
    }
    Some(t.to_string())
}

/// A SKILL list of lists of strings, such as the `modelFiles` of ADE:
/// `(("file" "section") ("# file" "section"))`.
pub fn skill_string_lists(s: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut cur: Option<Vec<String>> = None;
    let mut depth = 0;
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' => {
                depth += 1;
                if depth == 2 {
                    cur = Some(Vec::new());
                }
            }
            b')' => {
                if depth == 2 {
                    out.extend(cur.take());
                }
                depth -= 1;
            }
            b'"' => {
                let mut j = i + 1;
                let mut v = String::new();
                while j < b.len() && b[j] != b'"' {
                    if b[j] == b'\\' && j + 1 < b.len() {
                        j += 1;
                    }
                    v.push(b[j] as char);
                    j += 1;
                }
                if let Some(c) = cur.as_mut() {
                    c.push(v);
                }
                i = j;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn read_state(path: &Path, test: &mut Test) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = xml::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let Some(t) = root.all("Test").find(|t| t.attr("Name") == Some(test.name.as_str())) else {
        return Err(format!("{}: no test {}", path.display(), test.name));
    };
    if let Some(an) = t.named("component", "analyses").and_then(|c| c.child("analyses")) {
        for a in an.all("analysis") {
            let on = a.named("partition", "fields").and_then(|p| field(p, "enable"));
            if on.as_deref() == Some("(t)") || on.as_deref() == Some("t") {
                test.analyses.push(a.attr("Name").unwrap_or_default().to_string());
            }
        }
    }
    if let Some(list) = t.named("component", "outputs").and_then(|c| c.find_named("field", "outputList")) {
        for o in &list.children {
            let name = field(o, "name");
            let expression = field(o, "expression");
            let signal = field(o, "signal");
            let unique = field(o, "uniqueName")
                .or_else(|| name.clone())
                .or_else(|| expression.clone())
                .or_else(|| signal.clone())
                .unwrap_or_default();
            let save = field(o, "save").as_deref() == Some("t");
            test.outputs.push(Output { name, unique, expression, signal, save });
        }
    }
    if let Some(m) = t.named("component", "modelSetup").and_then(|c| field(c, "modelFiles")) {
        for l in skill_string_lists(&m) {
            if let [file, section, ..] = l.as_slice() {
                if !file.trim_start().starts_with('#') {
                    test.models.push((file.clone(), section.clone()));
                }
            }
        }
    }
    Ok(())
}

/// Read the setup of a Maestro cellview directory.
pub fn read(dir: &Path) -> Result<Setup, String> {
    let sdb = dir.join("maestro.sdb");
    let text = std::fs::read_to_string(&sdb).map_err(|e| format!("{}: {e}", sdb.display()))?;
    let root = xml::parse(&text).map_err(|e| format!("{}: {e}", sdb.display()))?;
    let active = root.child("active").ok_or(format!("{}: no active setup", sdb.display()))?;
    let mut setup = Setup {
        dir: dir.to_path_buf(),
        mode: active.child("currentmode").map(|m| m.text.clone()).unwrap_or_default(),
        tests: Vec::new(),
        vars: vars_of(active.child("vars")),
        all_vars_disabled: active.child("allvarsdisabled").is_some_and(|e| e.text == "1"),
        corners: Vec::new(),
        specs: Vec::new(),
        monte_carlo: None,
        device_parameters: active
            .child("parameters")
            .is_some_and(|p| p.all("location").any(|l| l.all("parameter").any(|x| x.attr("enabled") != Some("0")))),
    };
    if let Some(m) = active.child("runoptions").and_then(|r| r.all("mode").find(|m| m.text == "Monte Carlo Sampling")) {
        let get = |k: &str| {
            m.all("runoption")
                .find(|o| o.text == k)
                .and_then(|o| o.child("value"))
                .map(|v| v.text.clone())
                .unwrap_or_default()
        };
        setup.monte_carlo = Some(MonteCarlo {
            method: get("mcmethod"),
            points: get("mcnumpoints"),
            sampling: get("samplingmode"),
            seed: get("montecarloseed"),
            first: get("mcstartingrunnumber"),
        });
    }
    for t in active.child("tests").map(|t| t.all("test").collect::<Vec<_>>()).unwrap_or_default() {
        let opts = t.child("tooloptions");
        let get = |k: &str| opts.map(|o| option(o, k)).unwrap_or_default();
        let mut test = Test {
            name: t.text.clone(),
            enabled: t.attr("enabled") != Some("0"),
            lib: get("lib"),
            cell: get("cell"),
            view: get("view"),
            simulator: get("sim"),
            vars: vars_of(t.child("vars")),
            analyses: Vec::new(),
            outputs: Vec::new(),
            models: Vec::new(),
        };
        let state = get("state");
        let path = get("path").replace("$AXL_SETUPDB_DIR", &dir.to_string_lossy());
        let file = if state == "active" || state.is_empty() {
            dir.join("active.state")
        } else {
            PathBuf::from(&path).join(format!("{state}.state"))
        };
        read_state(&file, &mut test)?;
        setup.tests.push(test);
    }
    if let Some(cs) = active.child("corners") {
        for c in cs.all("corner") {
            let vars = c
                .child("vars")
                .map(|v| v.all("var").map(|x| (x.text.clone(), x.value_of("value").unwrap_or_default())).collect())
                .unwrap_or_default();
            let mut models = Vec::new();
            if let Some(ms) = c.child("models") {
                for m in ms.all("model").filter(|m| m.attr("enabled") != Some("0")) {
                    let file = m.child("modelfile").map(|f| f.text.clone()).unwrap_or_else(|| m.text.clone());
                    let sections = m
                        .child("modelsection")
                        .map(|s| {
                            s.text
                                .split(',')
                                .map(|x| x.trim().trim_matches('"').to_string())
                                .filter(|x| !x.is_empty())
                                .collect()
                        })
                        .unwrap_or_default();
                    let test = m.child("modeltest").map(|t| t.text.clone()).unwrap_or_else(|| "All".into());
                    models.push(Model { file, sections, test });
                }
            }
            setup.corners.push(Corner {
                name: c.text.clone(),
                enabled: c.attr("enabled") != Some("0"),
                vars,
                models,
                disabled_tests: c
                    .child("disabledtests")
                    .map(|d| d.all("test").map(|t| t.text.clone()).collect())
                    .unwrap_or_default(),
                model_group: c.child("modelgroupname").map(|g| g.text.clone()).filter(|g| !g.is_empty()),
                statistical: c.child("statvars").is_some(),
                specs: c.child("specs").map(|s| s.all("spec").count()).unwrap_or(0),
            });
        }
    }
    if let Some(ss) = active.child("specs") {
        for s in ss.all("spec") {
            let t = |k: &str| s.child(k).map(|x| x.text.clone()).unwrap_or_default();
            setup.specs.push(Spec {
                test: t("testname"),
                output: t("resname"),
                kind: t("specType"),
                min: t("min"),
                max: t("max"),
            });
        }
    }
    Ok(setup)
}

/// A number written with a scale factor as ADE and Spectre write them (`550m`, `2.5e+09`,
/// `100u`, `1G`), or nothing when it is not a plain number.
pub fn number(s: &str) -> Option<f64> {
    let s = s.trim();
    if let Ok(v) = s.parse::<f64>() {
        return Some(v);
    }
    let scale = [
        ("T", 1e12),
        ("G", 1e9),
        ("M", 1e6),
        ("K", 1e3),
        ("k", 1e3),
        ("m", 1e-3),
        ("u", 1e-6),
        ("n", 1e-9),
        ("p", 1e-12),
        ("f", 1e-15),
        ("a", 1e-18),
    ];
    for (suffix, f) in scale {
        if let Some(head) = s.strip_suffix(suffix) {
            if let Ok(v) = head.parse::<f64>() {
                return Some(round(v * f));
            }
        }
    }
    None
}

/// Round to 12 significant digits, so that 0.3 + 0.05 is written 0.35.
pub fn round(v: f64) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    format!("{v:.11e}").parse().unwrap_or(v)
}

/// The values of a variable: one for a plain value, several for a sweep. An error for a form
/// this tool does not read.
pub fn values(value: &str) -> Result<Vec<f64>, String> {
    let v = value.trim();
    if let Some(n) = number(v) {
        return Ok(vec![n]);
    }
    let inner = |tag: &str| v.strip_prefix(&format!("{{{tag}}}")).and_then(|r| r.strip_suffix(&format!("{{{tag}}}")));
    // a:step:b, written without the braces
    if let [a, step, b] = v.split(':').collect::<Vec<_>>().as_slice() {
        if let (Some(a), Some(step), Some(b)) = (number(a), number(step), number(b)) {
            if step > 0.0 && b >= a {
                let n = ((b - a) / step + 1e-9).floor() as usize;
                return Ok((0..=n).map(|i| round(a + step * i as f64)).collect());
            }
        }
    }
    if let Some(r) = inner("From/To") {
        let parts: Vec<&str> = r.split(':').collect();
        if let ["Linear", a, step, b] = parts.as_slice() {
            let (a, step, b) = (number(a), number(step), number(b));
            if let (Some(a), Some(step), Some(b)) = (a, step, b) {
                if step > 0.0 && b >= a {
                    let n = ((b - a) / step + 1e-9).floor() as usize;
                    return Ok((0..=n).map(|i| round(a + step * i as f64)).collect());
                }
            }
        }
        return Err(format!("a sweep this tool does not read: {value}"));
    }
    let list = inner("Inclusion List").unwrap_or(v);
    let items: Vec<Option<f64>> = list.split([',', ' ']).filter(|s| !s.trim().is_empty()).map(number).collect();
    if items.len() > 1 && items.iter().all(Option::is_some) {
        return Ok(items.into_iter().flatten().collect());
    }
    Err(format!("a value this tool does not read: {value}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_numbers_and_sweeps() {
        assert_eq!(number("550m"), Some(0.55));
        assert_eq!(number("2.5e+09"), Some(2.5e9));
        assert_eq!(number("100u"), Some(1e-4));
        assert_eq!(number("VCM/2"), None);
        assert_eq!(
            values("{From/To}Linear:300m:50m:700m{From/To}").unwrap(),
            [0.3, 0.35, 0.4, 0.45, 0.5, 0.55, 0.6, 0.65, 0.7]
        );
        assert_eq!(values("{Inclusion List}5f, 10f, 20f{Inclusion List}").unwrap(), [5e-15, 1e-14, 2e-14]);
        assert_eq!(values("0.9").unwrap(), [0.9]);
        assert_eq!(values("0.3:0.1:0.5").unwrap(), [0.3, 0.4, 0.5]);
        assert_eq!(values("27,-40,85").unwrap(), [27.0, -40.0, 85.0]);
        assert!(values("{Center/Span}Linear:1:1:3{Center/Span}").is_err());
    }

    #[test]
    fn reads_model_files() {
        let l = skill_string_lists("((\"/a/m.scs\" \"tt\") (\"# /a/t.scs\" \"ss\"))");
        assert_eq!(l, [vec!["/a/m.scs".to_string(), "tt".into()], vec!["# /a/t.scs".to_string(), "ss".into()]]);
    }
}
