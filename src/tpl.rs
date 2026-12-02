//! A Maestro (ADE Assembler) view as a TOA 0.2 test plan (`tpl`, chapter 15), following 15.5:
//!
//! - each test is a testbench ([`crate::tbn`]) and one config with `tbn`, `dut`, `probes` and the
//!   requirements from the specs; no models;
//! - each corner is a config with its models, temperature and variables; a corner group is split
//!   by its values into `<corner>_<k>`, as Maestro names them; the nominal corner is the config
//!   `nom`, with the test's own models;
//! - each value of a global sweep is a config `<variable>_<k>`;
//! - one row per test: the test, the sweeps, then the corners, so that a corner's variables win
//!   over the global ones as in Maestro; Monte Carlo adds a row with a config `mc`.
//!
//! A config whose content differs between tests (the nominal models of two tests, say) is written
//! once per test, `<name>.<test>`. Not exported: optimization, device parameter sweeps,
//! statistical corners, models for one test only, model groups, specs for one corner, the run
//! environment and the state of the user interface.

use std::collections::{BTreeMap, BTreeSet};

use crate::library::Draft;
use crate::maestro::{self, Setup};
use crate::names;
use crate::tbn::TestOut;
use crate::yaml::{self, Y};

/// What the user gives.
pub struct Options<'a> {
    pub license: &'a str,
    pub author: Option<&'a str>,
    pub title: Option<String>,
    /// The Maestro cell, and `<library>/<cell>` for the descriptions.
    pub cell: &'a str,
    /// The name of the Maestro view in the names of drafts, when it is not `maestro`.
    pub view_tag: Option<&'a str>,
    pub source: &'a str,
    /// The SHA-256 of model files, by the path Maestro writes.
    pub sums: &'a BTreeMap<String, String>,
    /// Strings that must be in model files (`match`), by file name.
    pub matches: &'a BTreeMap<String, Vec<String>>,
    /// Write the SHA-256 of the Verilog-A files of libraries not exported (not for a public
    /// library: their bytes may not be public).
    pub va_sha256: bool,
}

/// What building the test plan gives.
pub struct Out {
    pub draft: Draft,
    pub tests: usize,
    pub configs: usize,
    pub notes: Vec<String>,
}

fn basename(p: &str) -> &str {
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

/// A position of a row: the config names it may take, before their final names are chosen.
type Position = Vec<(String, Vec<(String, Y)>)>;

fn model_list(models: &[(String, String)]) -> Y {
    Y::FlowSeq(
        models
            .iter()
            .map(|(f, s)| {
                let mut m = vec![("file".to_string(), Y::s(basename(f)))];
                if !s.is_empty() {
                    m.push(("section".into(), Y::s(s)));
                }
                Y::Flow(m)
            })
            .collect(),
    )
}

/// The cartesian product of lists, the first list varying slowest.
fn product<T: Clone>(lists: &[Vec<T>]) -> Vec<Vec<T>> {
    let mut out: Vec<Vec<T>> = vec![Vec::new()];
    for l in lists {
        let mut next = Vec::new();
        for o in &out {
            for x in l {
                let mut v = o.clone();
                v.push(x.clone());
                next.push(v);
            }
        }
        out = next;
    }
    out
}

/// The statistics of the Monte Carlo mode (16.3), or why there are none.
fn statistics(setup: &Setup) -> Result<Option<Y>, String> {
    let Some(mc) = &setup.monte_carlo else { return Ok(None) };
    if setup.mode != "Monte Carlo Sampling" {
        return Ok(None);
    }
    let method = match mc.method.as_str() {
        "mismatch" => "mismatch",
        "process" => "process",
        "all" => "both",
        m => return Err(format!("the Monte Carlo method '{m}' has no statistics method of TOA")),
    };
    let sampling = match mc.sampling.as_str() {
        "lds" => "lds",
        "lhs" => "lhs",
        "random" | "standard" | "" => "random",
        s => return Err(format!("the sampling mode '{s}' has no sampling of TOA")),
    };
    let points: u64 =
        mc.points.trim().parse().map_err(|_| format!("the number of points '{}' is not a number", mc.points))?;
    // ADE writes 12345 into the netlist when the seed is left empty
    let seed: u64 = if mc.seed.trim().is_empty() {
        12345
    } else {
        mc.seed.trim().parse().map_err(|_| format!("the seed '{}' is not a number", mc.seed))?
    };
    let mut s = vec![
        ("method".to_string(), Y::s(method)),
        ("sampling".into(), Y::s(sampling)),
        ("points".into(), Y::Num(points.to_string())),
        ("seed".into(), Y::Num(seed.to_string())),
    ];
    if let Ok(f) = mc.first.trim().parse::<u64>() {
        if f > 1 {
            s.push(("first".into(), Y::Num(f.to_string())));
        }
    }
    Ok(Some(Y::Flow(s)))
}

/// Build the test plan of a view from its exported tests.
pub fn build(setup: &Setup, tests: &[TestOut], opts: &Options) -> Result<Out, String> {
    let mut notes: Vec<String> = Vec::new();
    if tests.is_empty() {
        return Err("no test of the view could be exported".into());
    }
    if setup.device_parameters {
        notes.push("the view sweeps device parameters; they change the design and are not exported (15.5)".into());
    }
    if setup.mode.contains("Optimization") {
        notes.push(format!("the run mode is '{}': optimization is not exported (15.5)", setup.mode));
    }
    let global: Vec<&maestro::Var> = if setup.all_vars_disabled {
        if !setup.vars.is_empty() {
            notes.push("every global variable is disabled (allvarsdisabled)".into());
        }
        Vec::new()
    } else {
        setup.vars.iter().filter(|v| v.enabled).collect()
    };
    let stats = match statistics(setup) {
        Ok(s) => s,
        Err(e) => {
            notes.push(format!("Monte Carlo not exported: {e}"));
            None
        }
    };
    let nominal_on = setup.corners.iter().find(|c| c.name == "_default").is_none_or(|c| c.enabled);

    // Rows of positions, per test.
    let mut test_names: Vec<String> = Vec::new();
    let mut rows: Vec<(usize, Vec<Position>)> = Vec::new();
    let mut model_paths: Vec<String> = Vec::new();
    let mut va_deps: Vec<crate::tbn::VaModel> = Vec::new();
    for (ti, t) in tests.iter().enumerate() {
        let mut tname = names::config_name(
            crate::tbn::test_name(opts.cell, &t.test).trim_start_matches(|c: char| !c.is_ascii_alphanumeric()),
        );
        while test_names.contains(&tname) {
            tname.push('_');
        }
        test_names.push(tname.clone());
        let params: BTreeSet<&str> = t.parameters.iter().map(|(k, _)| k.as_str()).collect();
        let mut body = vec![("tbn".to_string(), Y::s(&t.draft.name)), ("dut".into(), Y::s(&t.dut))];
        if !t.probes.is_empty() {
            body.push(("probes".into(), Y::Flow(t.probes.iter().map(|(p, n)| (p.clone(), Y::s(n))).collect())));
        }
        let req: Vec<(String, Y)> = t
            .metrics
            .iter()
            .filter_map(|m| {
                let (lo, hi) = m.requirement?;
                let mut r = Vec::new();
                if let Some(v) = lo {
                    r.push(("min".to_string(), Y::num(v)));
                }
                if let Some(v) = hi {
                    r.push(("max".to_string(), Y::num(v)));
                }
                Some((m.id.clone(), Y::Flow(r)))
            })
            .collect();
        if !req.is_empty() {
            body.push(("requirements".into(), Y::Map(req)));
        }
        // the Verilog-A files of libraries not exported: models of every row of the test, left of
        // the corners' models (rule 1 joins them)
        if !t.va_models.is_empty() {
            let list: Vec<(String, String)> = t.va_models.iter().map(|v| (v.name.clone(), String::new())).collect();
            body.push(("models".into(), model_list(&list)));
            for v in &t.va_models {
                match va_deps.iter().find(|x: &&crate::tbn::VaModel| x.name == v.name) {
                    Some(x) if x.sha256 != v.sha256 => {
                        return Err(format!("two Verilog-A files are both named {} in the test plan", v.name))
                    }
                    Some(_) => {}
                    None => va_deps.push(v.clone()),
                }
            }
        }
        let mut row: Vec<Position> = vec![vec![(tname.clone(), body)]];

        // Global sweeps.
        for v in &global {
            let vals = match maestro::values(&v.value) {
                Ok(x) => x,
                // a single value written as an expression (1.8*vscale): the testbench's default
                Err(_) if !v.value.contains(['{', ',', ':']) && !v.value.trim().contains(' ') => continue,
                Err(e) => {
                    notes.push(format!("{}: the global variable {}: {e}; not exported", t.test, v.name));
                    continue;
                }
            };
            if vals.len() < 2 {
                continue;
            }
            let is_temp = v.name == "temperature";
            if !is_temp && !params.contains(v.name.as_str()) {
                notes.push(format!(
                    "{}: the sweep of {} is no parameter of its testbench; left out of its row",
                    t.test, v.name
                ));
                continue;
            }
            let pos: Position = vals
                .iter()
                .enumerate()
                .map(|(k, x)| {
                    let content = if is_temp {
                        vec![("options".to_string(), Y::Flow(vec![("temp".into(), Y::num(*x))]))]
                    } else {
                        vec![("parameters".to_string(), Y::Flow(vec![(v.name.clone(), Y::num(*x))]))]
                    };
                    (names::config_name(&format!("{}_{k}", v.name)), content)
                })
                .collect();
            row.push(pos);
        }

        // Corners.
        let mut corners: Position = Vec::new();
        if nominal_on && !setup.corners.iter().any(|c| c.name == "_default" && c.disabled_tests.contains(&t.test)) {
            let ms: Vec<(String, String)> = t.models.clone();
            model_paths.extend(ms.iter().map(|(f, _)| f.clone()));
            let content = if ms.is_empty() { Vec::new() } else { vec![("models".to_string(), model_list(&ms))] };
            corners.push(("nom".into(), content));
        }
        for c in setup.corners.iter().filter(|c| c.name != "_default") {
            if !c.enabled || c.disabled_tests.contains(&t.test) {
                continue;
            }
            if c.statistical {
                if ti == 0 {
                    notes.push(format!("the corner {} fixes statistical variables; not exported (15.5)", c.name));
                }
                continue;
            }
            if c.model_group.is_some() {
                if ti == 0 {
                    notes.push(format!("the corner {} uses a model group; not exported", c.name));
                }
                continue;
            }
            if c.specs > 0 && ti == 0 {
                notes.push(format!("the corner {} sets {} spec(s) of its own; not exported", c.name, c.specs));
            }
            // the lists that make a corner group: each variable's values, each model's sections
            let mut lists: Vec<Vec<(String, String, String)>> = Vec::new();
            let mut bad = None;
            for (k, v) in &c.vars {
                if k != "temperature" && !params.contains(k.as_str()) {
                    notes.push(format!(
                        "{}: the corner {} sets {k}, which is no parameter of its testbench; left out",
                        t.test, c.name
                    ));
                    continue;
                }
                match maestro::values(v) {
                    Ok(xs) => {
                        lists.push(xs.iter().map(|x| ("var".to_string(), k.clone(), yaml::number_text(*x))).collect())
                    }
                    Err(e) => bad = Some(format!("{k}: {e}")),
                }
            }
            // a corner without models of its own runs with the test's models
            if !c.models.iter().any(|m| m.test == "All" || m.test == t.test) {
                for (f, s) in &t.models {
                    lists.push(vec![("model".to_string(), f.clone(), s.clone())]);
                }
            }
            for m in &c.models {
                if m.test != "All" {
                    if m.test != t.test {
                        continue;
                    }
                    notes.push(format!(
                        "the corner {} has a model file for the test {} only: written for that test",
                        c.name, m.test
                    ));
                }
                let secs = if m.sections.is_empty() { vec![String::new()] } else { m.sections.clone() };
                lists.push(secs.into_iter().map(|s| ("model".to_string(), m.file.clone(), s)).collect());
            }
            if let Some(b) = bad {
                notes.push(format!("{}: the corner {}: {b}; not exported", t.test, c.name));
                continue;
            }
            let combos = product(&lists);
            let group = combos.len() > 1;
            for (k, combo) in combos.iter().enumerate() {
                let mut models = Vec::new();
                let mut params_set = Vec::new();
                let mut temp = None;
                for (what, a, b) in combo {
                    match what.as_str() {
                        "model" => models.push((a.clone(), b.clone())),
                        _ if a == "temperature" => temp = Some(b.clone()),
                        _ => params_set.push((a.clone(), Y::Num(b.clone()))),
                    }
                }
                model_paths.extend(models.iter().map(|(f, _)| f.clone()));
                let mut content = Vec::new();
                if !models.is_empty() {
                    content.push(("models".to_string(), model_list(&models)));
                }
                if let Some(t) = temp {
                    content.push(("options".into(), Y::Flow(vec![("temp".into(), Y::Num(t))])));
                }
                if !params_set.is_empty() {
                    content.push(("parameters".into(), Y::Flow(params_set)));
                }
                let name = if group { format!("{}_{k}", c.name) } else { c.name.clone() };
                corners.push((names::config_name(&name), content));
            }
        }
        if corners.is_empty() {
            notes.push(format!("{}: no corner runs this test; it is left out of the plan", t.test));
            continue;
        }
        row.push(corners);
        rows.push((ti, row));
    }
    if rows.is_empty() {
        return Err("no test of the view runs in any corner".into());
    }

    // Final names: a config whose content differs between tests gets the test's name too.
    let mut contents: BTreeMap<String, Vec<Vec<(String, Y)>>> = BTreeMap::new();
    for (_, row) in &rows {
        for pos in row {
            for (n, c) in pos {
                let v = contents.entry(n.clone()).or_default();
                if !v.contains(c) {
                    v.push(c.clone());
                }
            }
        }
    }
    let mut configs: Vec<(String, Y)> = Vec::new();
    let mut lines: Vec<Y> = Vec::new();
    let mut mc_rows: Vec<Y> = Vec::new();
    for (ti, row) in &rows {
        let tname = &test_names[*ti];
        let mut items = Vec::new();
        for pos in row {
            let mut names_here = Vec::new();
            for (n, c) in pos {
                let shared = contents[n].len() == 1;
                let name = if shared { n.clone() } else { format!("{n}.{tname}") };
                if !configs.iter().any(|(k, _)| *k == name) {
                    configs.push((name.clone(), Y::Map(c.clone())));
                }
                names_here.push(name);
            }
            items.push(match names_here.as_slice() {
                [one] => Y::s(one),
                many => Y::FlowSeq(many.iter().map(Y::s).collect()),
            });
        }
        if stats.is_some() {
            let mut m = items.clone();
            m.push(Y::s("mc"));
            mc_rows.push(Y::FlowSeq(m));
        }
        lines.push(Y::FlowSeq(items));
    }
    if let Some(s) = &stats {
        configs.push(("mc".into(), Y::Map(vec![("statistics".into(), s.clone())])));
        notes.push("the view's run mode is Monte Carlo: every row is written again with the config mc".into());
    }
    lines.extend(mc_rows);
    // A config an empty mapping is written `{}`.
    for (_, c) in configs.iter_mut() {
        if let Y::Map(m) = c {
            if m.is_empty() {
                *c = Y::Flow(Vec::new());
            }
        }
    }

    // Model files: file dependencies, by file name.
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    for p in &model_paths {
        let b = basename(p).to_string();
        match files.get(&b) {
            Some(other) if other != p => {
                let same = matches!((opts.sums.get(other), opts.sums.get(p)), (Some(a), Some(b)) if a == b);
                if !same {
                    return Err(format!(
                        "two model files are both named {b}; a test plan names files by their names (15.2)"
                    ));
                }
            }
            _ => {
                files.insert(b, p.clone());
            }
        }
    }
    let mut file_deps = Vec::new();
    for (name, path) in &files {
        let mut item = vec![("file".to_string(), Y::s(name))];
        if let Some(m) = opts.matches.get(name) {
            item.push(("match".into(), Y::FlowSeq(m.iter().map(Y::s).collect())));
        }
        match opts.sums.get(path) {
            Some(h) => item.push(("sha256".into(), Y::s(h))),
            None if !opts.matches.contains_key(name) => {
                notes.push(format!("the model file {name} has no SHA-256 (--model-sums) and no match string"))
            }
            None => {}
        }
        file_deps.push(Y::Flow(item));
    }
    for v in &va_deps {
        if files.contains_key(&v.name) {
            return Err(format!("a model file and a Verilog-A file are both named {}", v.name));
        }
        let mut item = vec![
            ("file".to_string(), Y::s(&v.name)),
            ("match".into(), Y::FlowSeq(v.matches.iter().map(Y::s).collect())),
        ];
        if opts.va_sha256 {
            item.push(("sha256".into(), Y::s(&v.sha256)));
        }
        file_deps.push(Y::Flow(item));
    }

    let module = tests[rows[0].0].module.clone();
    let title =
        opts.title.clone().unwrap_or_else(|| format!("Tests of {} from the Maestro view {}", module, opts.source));
    let mut deps_toa: Vec<String> = Vec::new();
    for (ti, _) in &rows {
        for n in [&tests[*ti].draft.name, &tests[*ti].dut] {
            if !deps_toa.contains(n) {
                deps_toa.push(n.clone());
            }
        }
    }
    let mut deps = vec![("toa".to_string(), Y::Seq(deps_toa.iter().map(Y::s).collect()))];
    if !file_deps.is_empty() {
        deps.push(("file".into(), Y::Seq(file_deps)));
    }
    let mut top = vec![
        ("toa".to_string(), Y::Num("1".into())),
        ("type".into(), Y::s("tpl")),
        ("title".into(), Y::s(&title)),
        (
            "description".into(),
            Y::s(format!(
                "The tests, corners and sweeps of the Maestro view {}, exported by toa-virtuoso.",
                opts.source
            )),
        ),
        ("license".into(), Y::s(opts.license)),
    ];
    if let Some(a) = opts.author {
        top.push(("author".into(), Y::s(a)));
    }
    top.push(("dependencies".into(), Y::Map(deps)));
    let n_configs = configs.len();
    let tf = vec![("configs".to_string(), Y::Map(configs)), ("tests".into(), Y::Seq(lines))];

    let mut readme = format!(
        "# {title}\n\nThe Maestro view `{}`, exported by toa-virtuoso {} as a test plan: each test is a testbench and a config, each corner a config (a corner group split by its values into `<corner>_<k>`), the nominal corner the config `nom`, each value of a global sweep a config `<variable>_<k>`; one row per test, the corners on the right so that their variables win as in Maestro.\n\n",
        opts.source,
        crate::VERSION
    );
    readme.push_str("| Maestro test | Config | Testbench |\n|---|---|---|\n");
    for (ti, _) in &rows {
        readme.push_str(&format!("| `{}` | `{}` | `{}` |\n", tests[*ti].test, test_names[*ti], tests[*ti].draft.label));
    }
    if !notes.is_empty() {
        readme.push_str("\nWhat the export says:\n\n");
        for n in &notes {
            readme.push_str(&format!("- {n}\n"));
        }
    }
    let files = vec![
        ("toa.yaml".to_string(), yaml::write_checked(&top)?.into_bytes()),
        ("tpl.yaml".to_string(), yaml::write_checked(&tf)?.into_bytes()),
        ("README.md".to_string(), readme.into_bytes()),
    ];
    let short = match opts.view_tag {
        Some(v) => names::mapped(&format!("{}-{v}", opts.cell)),
        None => names::mapped(opts.cell),
    };
    let tag = names::tags(std::slice::from_ref(&short)).remove(0);
    Ok(Out {
        draft: Draft {
            prefix: "tpl",
            name: format!("tpl_draft-{tag}"),
            label: format!("{module}/{short}.g1"),
            group: module,
            files,
        },
        tests: rows.len(),
        configs: n_configs,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn products() {
        let p = product(&[vec![1, 2], vec![3, 4]]);
        assert_eq!(p, [vec![1, 3], vec![1, 4], vec![2, 3], vec![2, 4]]);
        assert_eq!(product::<u8>(&[]), [Vec::<u8>::new()]);
    }
}
