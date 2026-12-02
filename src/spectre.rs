//! Reading the Spectre netlist of one cell, as rnl-virtuoso writes it: its subcircuit, the
//! ports, the parameters and the instances, and what TOA does not allow in a netlist.
//!
//! Only the statements are read; the netlist itself is never rewritten by this module.

/// One statement: its text with continuations joined and comments removed, and the lines it
/// spans (`start..end`, counted from 0).
#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub text: String,
    pub start: usize,
    pub end: usize,
}

/// A comment line of Spectre: `//` or `*` first (RNL records are such lines).
pub fn is_comment(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("//") || t.starts_with('*')
}

/// The part of a line before a `//` comment that is not inside quotes.
fn code_part(line: &str) -> &str {
    let mut quoted = false;
    let b = line.as_bytes();
    for i in 0..b.len() {
        match b[i] {
            b'"' => quoted = !quoted,
            b'/' if !quoted && b.get(i + 1) == Some(&b'/') => return &line[..i],
            _ => {}
        }
    }
    line
}

/// The statements of a netlist, given as lines without their line ends.
pub fn statements(lines: &[&str]) -> Vec<Stmt> {
    let mut out = Vec::new();
    let mut cur: Option<Stmt> = None;
    for (i, line) in lines.iter().enumerate() {
        if cur.is_none() && is_comment(line) {
            continue;
        }
        let code = code_part(line).trim_end();
        let (text, more) = match code.strip_suffix('\\') {
            Some(t) => (t, true),
            None => (code, false),
        };
        match cur.as_mut() {
            Some(s) => {
                s.text.push(' ');
                s.text.push_str(text.trim());
                s.end = i + 1;
            }
            None if text.trim().is_empty() && !more => continue,
            None => cur = Some(Stmt { text: text.trim().to_string(), start: i, end: i + 1 }),
        }
        if !more {
            out.extend(cur.take());
        }
    }
    out.extend(cur);
    out
}

/// Words of a statement, with `(` and `)` as words of their own; quoted text stays one word.
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in text.chars() {
        if quoted {
            cur.push(c);
            if c == '"' {
                quoted = false;
            }
            continue;
        }
        match c {
            '"' => {
                quoted = true;
                cur.push(c);
            }
            '(' | ')' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                out.push(c.to_string());
            }
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `name=value` pairs of a `parameters` statement: split at spaces outside brackets and quotes.
fn assignments(text: &str) -> Vec<(String, String)> {
    let mut parts = Vec::new();
    let (mut depth, mut quoted, mut cur) = (0i32, false, String::new());
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            '(' | '[' | '{' if !quoted => depth += 1,
            ')' | ']' | '}' if !quoted => depth -= 1,
            c if c.is_whitespace() && depth == 0 && !quoted => {
                if !cur.is_empty() {
                    parts.push(std::mem::take(&mut cur));
                }
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    // `a = 1` written with spaces: join the pieces back around `=`.
    let mut joined: Vec<String> = Vec::new();
    for p in parts {
        match joined.last_mut() {
            Some(last) if last.ends_with('=') || p.starts_with('=') => last.push_str(&p),
            _ => joined.push(p),
        }
    }
    joined
        .into_iter()
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (k.trim().to_string(), v.trim().to_string()),
            None => (p, String::new()),
        })
        .collect()
}

/// An instance: its name, its master and the line where it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    pub name: String,
    pub master: String,
    pub line: usize,
    /// The nodes it connects, in order.
    pub nodes: Vec<String>,
}

/// A subcircuit definition.
#[derive(Debug, Clone, PartialEq)]
pub struct Subckt {
    pub name: String,
    pub ports: Vec<String>,
    /// The line of `subckt` and the line after `ends`.
    pub start: usize,
    pub end: usize,
    pub parameters: Vec<(String, String)>,
    pub instances: Vec<Instance>,
}

/// What a netlist holds.
#[derive(Debug, Clone, Default)]
pub struct Netlist {
    pub subckts: Vec<Subckt>,
    /// Statements outside every subcircuit, other than `simulator` and `global`.
    pub outside: Vec<Stmt>,
    /// Statements that TOA does not allow in a netlist, with their lines (from 1).
    pub forbidden: Vec<(usize, String)>,
}

/// Statements that bring in other files or model cards: never in a TOA netlist (type
/// specification of circuits, checks at sealing, item 3).
const FORBIDDEN: [&str; 14] = [
    "include",
    "ahdl_include",
    "hdl_include",
    "dspf_include",
    "pspice_include",
    "#include",
    ".include",
    ".inc",
    ".lib",
    ".model",
    "model",
    "library",
    "section",
    "simulatoroptions",
];

/// What [`drop_global_ground`] did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Globals {
    /// Statements `global 0` taken out.
    pub dropped: usize,
    /// Other `global` statements at the outermost level, kept: their line (from 1) and text.
    pub kept: Vec<(usize, String)>,
}

/// The text without the line `// Generated on: <time>` that Cadence's netlister writes in the
/// header of a root cell's netlist (the first such line before the first statement): the time
/// of the export would make each export of the same cell another object. Nothing else is
/// changed. Whether a line was left out is given back.
pub fn drop_generated_on(text: &str) -> (String, bool) {
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let t = line.trim_end_matches('\n');
        if t.starts_with("// Generated on:") {
            let mut out = String::with_capacity(text.len());
            out.push_str(&text[..offset]);
            out.push_str(&text[offset + line.len()..]);
            return (out, true);
        }
        if !t.trim().is_empty() && !is_comment(t) {
            break;
        }
        offset += line.len();
    }
    (text.to_string(), false)
}

/// The text without the statements `global 0` at its outermost level: node 0 is the global
/// ground of Spectre anyway, so the circuit stays the same, and 13.4 item 4 wants only
/// definitions there. A `global` with other nets (a supply) is kept and given back.
pub fn drop_global_ground(text: &str) -> (String, Globals) {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut g = Globals::default();
    let mut drop: Vec<usize> = Vec::new();
    let mut depth = 0usize;
    for st in statements(&lines) {
        let w = words(&st.text);
        let Some(first) = w.first() else { continue };
        let key = first.to_ascii_lowercase();
        if key == "subckt" || (key == "inline" && w.get(1).is_some_and(|s| s.eq_ignore_ascii_case("subckt"))) {
            depth += 1;
        } else if key == "ends" {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && key == "global" {
            let nets: Vec<&String> = w[1..].iter().filter(|x| *x != "(" && *x != ")").collect();
            if nets.len() == 1 && nets[0] == "0" {
                drop.extend(st.start..st.end.max(st.start + 1));
                g.dropped += 1;
            } else {
                g.kept.push((st.start + 1, st.text.clone()));
            }
        }
    }
    if drop.is_empty() {
        return (text.to_string(), g);
    }
    let kept: Vec<&str> = lines.iter().enumerate().filter(|(i, _)| !drop.contains(i)).map(|(_, l)| *l).collect();
    (kept.join("\n"), g)
}

/// Read a netlist. Nested definitions and unclosed ones are errors.
pub fn parse(text: &str) -> Result<Netlist, String> {
    let lines: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let mut net = Netlist::default();
    let mut open: Option<Subckt> = None;
    for st in statements(&lines) {
        let w = words(&st.text);
        let Some(first) = w.first() else { continue };
        let key = first.to_ascii_lowercase();
        let at = st.start + 1;
        let (is_def, rest) = match key.as_str() {
            "subckt" => (true, &w[1..]),
            "inline" if w.get(1).is_some_and(|s| s.eq_ignore_ascii_case("subckt")) => (true, &w[2..]),
            _ => (false, &w[..]),
        };
        if is_def {
            if open.is_some() {
                return Err(format!("line {at}: a subcircuit defined inside another"));
            }
            let Some(name) = rest.first() else {
                return Err(format!("line {at}: subckt without a name"));
            };
            let ports = rest[1..].iter().filter(|p| *p != "(" && *p != ")").cloned().collect();
            open = Some(Subckt {
                name: name.clone(),
                ports,
                start: st.start,
                end: st.end,
                parameters: Vec::new(),
                instances: Vec::new(),
            });
            continue;
        }
        if key == "ends" {
            let Some(mut s) = open.take() else {
                return Err(format!("line {at}: ends without subckt"));
            };
            if let Some(n) = w.get(1) {
                if *n != s.name {
                    return Err(format!("line {at}: ends {n} closes subckt {}", s.name));
                }
            }
            s.end = st.end;
            net.subckts.push(s);
            continue;
        }
        if FORBIDDEN.contains(&key.as_str()) {
            net.forbidden.push((at, first.clone()));
            continue;
        }
        let Some(s) = open.as_mut() else {
            if key != "simulator" {
                net.outside.push(st);
            }
            continue;
        };
        if key == "parameters" {
            let body = st.text[first.len()..].trim();
            s.parameters.extend(assignments(body));
            continue;
        }
        if let Some(inst) = instance(&w, at) {
            s.instances.push(inst);
        } else {
            return Err(format!("line {at}: cannot read the statement '{}'", st.text));
        }
    }
    if let Some(s) = open {
        return Err(format!("subckt {} is not closed", s.name));
    }
    Ok(net)
}

/// `name (nodes) master params` or, without brackets, `name nodes master params`.
fn instance(w: &[String], line: usize) -> Option<Instance> {
    let name = w.first()?.clone();
    if w.get(1).map(String::as_str) == Some("(") {
        let close = w.iter().position(|x| x == ")")?;
        let master = w.get(close + 1)?;
        if master.contains('=') || master == "(" {
            return None;
        }
        return Some(Instance { name, master: master.clone(), line, nodes: w[2..close].to_vec() });
    }
    let end = w.iter().position(|x| x.contains('=')).unwrap_or(w.len());
    if end < 2 {
        return None;
    }
    Some(Instance { name, master: w[end - 1].clone(), line, nodes: w[1..end - 1].to_vec() })
}

/// Lines (from 1) that hold a local path or one of the given words (user and host names).
/// Comment carriers at the start of a line are not paths.
pub fn local_details(text: &str, words: &[String]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        let body = line.trim_start();
        let body = body.strip_prefix("//").or_else(|| body.strip_prefix('*')).unwrap_or(body);
        if let Some(p) = local_path(body) {
            out.push((i + 1, format!("local path {p}")));
        }
        for w in words {
            if contains_word(body, w) {
                out.push((i + 1, format!("'{w}'")));
            }
        }
    }
    out
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-' || c == '+'
}

/// A path such as `/home/a/b`, `~/x`, `C:\x` or `\\host\share`, starting at a word boundary.
fn local_path(s: &str) -> Option<String> {
    let chars: Vec<char> = s.chars().collect();
    for i in 0..chars.len() {
        let boundary = i == 0 || " \t\"'=(,[".contains(chars[i - 1]);
        if !boundary {
            continue;
        }
        let rest: String = chars[i..].iter().collect();
        if rest.starts_with("~/") || rest.starts_with("\\\\") {
            return Some(rest.split_whitespace().next().unwrap_or("").to_string());
        }
        if chars.len() > i + 2 && chars[i].is_ascii_alphabetic() && chars[i + 1] == ':' && chars[i + 2] == '\\' {
            return Some(rest.split_whitespace().next().unwrap_or("").to_string());
        }
        if chars[i] == '/' {
            // At least two segments: /a/b.
            let mut j = i + 1;
            let mut segments = 0;
            loop {
                let start = j;
                while j < chars.len() && is_name_char(chars[j]) {
                    j += 1;
                }
                if j == start {
                    break;
                }
                segments += 1;
                if j < chars.len() && chars[j] == '/' {
                    j += 1;
                } else {
                    break;
                }
            }
            if segments >= 2 {
                return Some(chars[i..j].iter().collect());
            }
        }
    }
    None
}

fn contains_word(s: &str, w: &str) -> bool {
    if w.is_empty() {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    let w = w.to_ascii_lowercase();
    let mut from = 0;
    while let Some(k) = lower[from..].find(&w) {
        let a = from + k;
        let b = a + w.len();
        let before = lower[..a].chars().next_back().is_none_or(|c| !c.is_ascii_alphanumeric());
        let after = lower[b..].chars().next().is_none_or(|c| !c.is_ascii_alphanumeric());
        if before && after {
            return true;
        }
        from = a + 1;
    }
    false
}

/// The netlist without comment lines and with continuations joined: the electrical content,
/// to compare before and after the RNL records were changed.
pub fn electrical(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    statements(&lines).into_iter().map(|s| s.text).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_of_the_export_is_left_out_of_the_header_only() {
        let head = "// @RNL(type=\"header\") {\n// Generated for: spectre\n// }\n// Generated on: Nov 28 14:03:30 2026\n// Design cell name: X\nsimulator lang=spectre\n";
        let body = "subckt X a b\n// Generated on: in the body\nR0 (a b) resistor r=1\nends X\n";
        let (t, dropped) = drop_generated_on(&format!("{head}{body}"));
        assert!(dropped);
        assert_eq!(
            t,
            format!("// @RNL(type=\"header\") {{\n// Generated for: spectre\n// }}\n// Design cell name: X\nsimulator lang=spectre\n{body}")
        );
        // none in the header: nothing changes, not even a comment of that name after a statement
        let (t, dropped) = drop_generated_on(body);
        assert!(!dropped && t == body);
    }

    #[test]
    fn leaves_out_the_global_ground() {
        let t = "// x\nsimulator lang=spectre\nglobal 0\nglobal 0 VDD\\!\nsubckt A a\n    global 0\nends A\n";
        let (out, g) = drop_global_ground(t);
        assert_eq!(out, "// x\nsimulator lang=spectre\nglobal 0 VDD\\!\nsubckt A a\n    global 0\nends A\n");
        assert_eq!(g, Globals { dropped: 1, kept: vec![(4, "global 0 VDD\\!".to_string())] });
        // what is kept is not a definition: the outermost level shows it
        assert_eq!(parse(&out).unwrap().outside.len(), 1);
        assert_eq!(drop_global_ground("subckt A a\nends A\n").1, Globals::default());
    }

    const NET: &str = "// RNL cell LIB/TOP
// @RNL(type=\"header\") {
//   @VERSION(\"0.4\")
// }
subckt TOP A B \\
        VDD VSS
    parameters w=1u  n = 2 expr=(a + b)
    I0 (A net1 VDD VSS) INV
    I1 (net1 B VDD VSS) INV // a note
    M0 (B A VSS VSS) nmos_demo l=30n w=1u \\
        nf=2
    C0 VDD VSS cap c=1p
// @RNL(author=\"rnl-virtuoso\") {
//   #\"I0\" @PLACE(0, 0)
// }
ends TOP
";

    #[test]
    fn reads_a_subcircuit() {
        let n = parse(NET).unwrap();
        assert_eq!(n.subckts.len(), 1);
        let s = &n.subckts[0];
        assert_eq!(s.name, "TOP");
        assert_eq!(s.ports, ["A", "B", "VDD", "VSS"]);
        assert_eq!(
            s.parameters,
            [("w".into(), "1u".into()), ("n".into(), "2".into()), ("expr".into(), "(a + b)".into())]
        );
        let masters: Vec<&str> = s.instances.iter().map(|i| i.master.as_str()).collect();
        assert_eq!(masters, ["INV", "INV", "nmos_demo", "cap"]);
        assert!(n.forbidden.is_empty() && n.outside.is_empty());
        // subckt, parameters, I0, I1, M0, C0, ends.
        assert_eq!(electrical(NET).len(), 7);
    }

    #[test]
    fn finds_what_toa_forbids() {
        let n = parse("simulator lang=spectre\ninclude \"/x/y.scs\" section=tt\nsubckt A (p n)\nends A\n").unwrap();
        assert_eq!(n.forbidden, [(2, "include".to_string())]);
        assert!(parse("subckt A p\nsubckt B q\nends B\nends A\n").is_err());
        assert!(parse("subckt A p\n").is_err());
    }

    #[test]
    fn finds_local_details() {
        let text = "// RNL cell MYLIB/AMP_CORE\n//   (0, 11) @TEXT(\"1/2\")\n// see /home/someone/x\nI0 (a b) res r=1 // ~/x\n";
        let found = local_details(text, &["someone".into()]);
        let lines: Vec<usize> = found.iter().map(|f| f.0).collect();
        assert_eq!(lines, [3, 3, 4]);
    }
}
