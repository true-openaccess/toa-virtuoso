//! The RNL records of a netlist that rnl-virtuoso wrote, and the few changes TOA needs:
//!
//! - the cell's own block symbol leaves the circuit for the interface's symbol package;
//! - the header record names the symbol packages of the subcircuits and the `@DEVICE`s;
//! - paths of packages point into the object.
//!
//! A record is a run of comment lines (RNL 0.4, 2.x): the carrier (`//` or `*`) in column 1,
//! then the text. This module changes only those lines; netlist statements stay byte for byte.

use std::collections::BTreeSet;

use crate::names::rnl_quote;

/// One record: its lines `start..=end` (the `@RNL` line and the closing `}` line).
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub start: usize,
    pub end: usize,
    pub carrier: &'static str,
    /// The text of the first line after the carrier, such as ` @RNL(type="header") {`.
    pub head: String,
}

impl Record {
    pub fn is_header(&self) -> bool {
        self.head.contains("type=\"header\"")
    }
}

fn carrier_of(line: &str) -> Option<&'static str> {
    if line.starts_with("//") {
        Some("//")
    } else if line.starts_with('*') {
        Some("*")
    } else {
        None
    }
}

/// The scanner state of RNL text: strings (a quote written twice inside), `/* */` comments
/// and the depth of brackets.
#[derive(Default, Clone, Copy)]
struct Scan {
    string: bool,
    comment: bool,
    depth: i32,
}

/// One statement of a record body: where it starts and ends, as (line, byte) in the body lines,
/// and whether a `;` ends it.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub start: (usize, usize),
    pub end: (usize, usize),
    pub semicolon: bool,
}

/// Split the body of a record (lines without carriers) into its top-level statements.
fn split(body: &[String]) -> Result<Vec<Span>, String> {
    let mut out = Vec::new();
    let mut st = Scan::default();
    let mut start: Option<(usize, usize)> = None;
    let mut last = (0, 0);
    for (li, line) in body.iter().enumerate() {
        let b = line.as_bytes();
        let mut i = 0;
        while i < b.len() {
            let c = b[i];
            if st.comment {
                if c == b'*' && b.get(i + 1) == Some(&b'/') {
                    st.comment = false;
                    i += 1;
                }
            } else if st.string {
                if c == b'"' {
                    if b.get(i + 1) == Some(&b'"') {
                        i += 1;
                    } else {
                        st.string = false;
                    }
                }
                last = (li, i + 1);
            } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
                st.comment = true;
                i += 1;
            } else if !c.is_ascii_whitespace() {
                if start.is_none() {
                    start = Some((li, i));
                }
                match c {
                    b'"' => st.string = true,
                    b'{' | b'[' | b'(' => st.depth += 1,
                    b'}' | b']' | b')' => st.depth -= 1,
                    b';' if st.depth == 0 => {
                        out.push(Span { start: start.take().unwrap_or((li, i)), end: (li, i + 1), semicolon: true });
                    }
                    _ => {}
                }
                last = (li, i + 1);
            }
            i += 1;
        }
    }
    if st.string || st.comment || st.depth != 0 {
        return Err("a record whose brackets, strings or comments do not close".into());
    }
    if let Some(s) = start {
        out.push(Span { start: s, end: last, semicolon: false });
    }
    Ok(out)
}

/// The records of a netlist given as lines.
pub fn records(lines: &[String]) -> Result<Vec<Record>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = &lines[i];
        let Some(carrier) = carrier_of(line) else {
            i += 1;
            continue;
        };
        let text = &line[carrier.len()..];
        let t = text.strip_prefix(' ').unwrap_or(text);
        if !t.starts_with("@RNL") {
            i += 1;
            continue;
        }
        let mut st = Scan::default();
        let mut opened = false;
        let mut j = i;
        loop {
            let Some(l) = lines.get(j) else {
                return Err(format!("line {}: a record that does not close", i + 1));
            };
            let Some(body) = l.strip_prefix(carrier) else {
                return Err(format!("line {}: a record cut off at line {}", i + 1, j + 1));
            };
            let b = body.as_bytes();
            let mut k = 0;
            while k < b.len() {
                let c = b[k];
                if st.comment {
                    if c == b'*' && b.get(k + 1) == Some(&b'/') {
                        st.comment = false;
                        k += 1;
                    }
                } else if st.string {
                    if c == b'"' {
                        if b.get(k + 1) == Some(&b'"') {
                            k += 1;
                        } else {
                            st.string = false;
                        }
                    }
                } else if c == b'/' && b.get(k + 1) == Some(&b'*') {
                    st.comment = true;
                    k += 1;
                } else if c == b'"' {
                    st.string = true;
                } else if c == b'{' || c == b'(' || c == b'[' {
                    if c == b'{' {
                        opened = true;
                    }
                    st.depth += 1;
                } else if c == b'}' || c == b')' || c == b']' {
                    st.depth -= 1;
                }
                k += 1;
            }
            if opened && st.depth == 0 {
                break;
            }
            j += 1;
        }
        out.push(Record { start: i, end: j, carrier, head: text.to_string() });
        i = j + 1;
    }
    Ok(out)
}

fn body_lines(lines: &[String], r: &Record) -> Vec<String> {
    if r.end <= r.start {
        // A record on one line: its statements are on the line of `@RNL`, and not read here.
        return Vec::new();
    }
    lines[r.start + 1..r.end].iter().map(|l| l[r.carrier.len()..].to_string()).collect()
}

/// The `path="…"` values in the header record.
pub fn header_paths(lines: &[String], header: &Record) -> Vec<String> {
    let mut out = Vec::new();
    for l in &lines[header.start..=header.end] {
        let mut rest = l.as_str();
        while let Some(k) = rest.find("path=\"") {
            let after = &rest[k + 6..];
            match after.find('"') {
                Some(e) => {
                    out.push(after[..e].to_string());
                    rest = &after[e + 1..];
                }
                None => break,
            }
        }
    }
    out
}

/// Change the header record: each `path` to the value `repath` gives, and the statements `add`
/// at its end, each on a line of its own like the statements before them.
pub fn edit_header(
    lines: &mut Vec<String>,
    header: &Record,
    repath: &dyn Fn(&str) -> String,
    add: &[String],
) -> Result<(), String> {
    for l in &mut lines[header.start..=header.end] {
        let mut out = String::new();
        let mut rest = l.as_str();
        while let Some(k) = rest.find("path=\"") {
            let after = &rest[k + 6..];
            let Some(e) = after.find('"') else { break };
            out.push_str(&rest[..k + 6]);
            out.push_str(&repath(&after[..e]));
            out.push('"');
            rest = &after[e + 1..];
        }
        out.push_str(rest);
        *l = out;
    }
    if add.is_empty() {
        return Ok(());
    }
    let body = body_lines(lines, header);
    let spans = split(&body)?;
    let Some(last) = spans.last() else {
        return Err("an empty header record".into());
    };
    let c = header.carrier;
    if last.end.0 + 1 != body.len() {
        return Err("a header record whose last statement does not end on the line before its close".into());
    }
    let last_line = header.start + 1 + last.end.0;
    let indent: String = lines[last_line][c.len()..].chars().take_while(|c| *c == ' ').collect();
    if !last.semicolon {
        let l = &mut lines[last_line];
        let at = c.len() + last.end.1;
        l.insert(at, ';');
    }
    let new: Vec<String> = add
        .iter()
        .enumerate()
        .map(|(i, s)| format!("{c}{indent}{s}{}", if i + 1 < add.len() { ";" } else { "" }))
        .collect();
    let at = header.end;
    lines.splice(at..at, new);
    Ok(())
}

/// How a subcircuit draws itself, as its records say.
#[derive(Debug, Clone, PartialEq)]
pub enum Drawn {
    /// A symbol defined in the subcircuit itself (rnl-virtuoso's `%block_symbol`), or copied from
    /// a package the netlist uses: `<name> = @DEFINE-SYMBOL… { … }`, without a closing `;`.
    Defined(String),
    /// A symbol that no package of the netlist defines, so one of the standard series, by its
    /// `$` name.
    Standard(String),
}

/// The symbol a subcircuit sets for itself (`# @SET-SYMBOL… X`), taken out of it.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnSymbol {
    pub drawn: Drawn,
    /// The arguments of `@SET-SYMBOL` as written, such as `(terminals=[…])`; empty when none.
    pub args: String,
}

impl OwnSymbol {
    /// The definition, when the symbol has one here.
    pub fn definition(&self) -> Option<&str> {
        match &self.drawn {
            Drawn::Defined(d) => Some(d),
            Drawn::Standard(_) => None,
        }
    }
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn span_text(body: &[String], s: &Span) -> String {
    let mut out = String::new();
    for (li, line) in body.iter().enumerate().take(s.end.0 + 1).skip(s.start.0) {
        let from = if li == s.start.0 { s.start.1 } else { 0 };
        let to = if li == s.end.0 { s.end.1 } else { line.len() };
        out.push_str(&line[from..to]);
        if li != s.end.0 {
            out.push('\n');
        }
    }
    out
}

fn mentions(text: &str, name: &str) -> bool {
    let mut from = 0;
    while let Some(k) = text[from..].find(name) {
        let after = from + k + name.len();
        if text[after..].chars().next().is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_')) {
            return true;
        }
        from = after;
    }
    false
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `# @SET-SYMBOL(args) X` read: the arguments as written and the symbol reference `%x` or `$X`.
fn self_set(statement: &str) -> Option<(String, String)> {
    let t = statement.trim().trim_end_matches(';').trim_end();
    let rest = t.strip_prefix('#')?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim_start().strip_prefix("@SET-SYMBOL")?;
    let (args, rest) = if rest.starts_with('(') {
        let mut depth = 0;
        let mut quoted = false;
        let mut end = None;
        for (i, c) in rest.char_indices() {
            match c {
                '"' => quoted = !quoted,
                '(' | '[' if !quoted => depth += 1,
                ')' | ']' if !quoted => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        let e = end?;
        (rest[..e].to_string(), &rest[e..])
    } else {
        (String::new(), rest)
    };
    let r = rest.trim();
    let sigil = r.chars().next().filter(|c| *c == '%' || *c == '$')?;
    let name = &r[1..];
    if name.is_empty() || !name.chars().all(is_name_char) {
        return None;
    }
    Some((args, format!("{sigil}{name}")))
}

/// The definition `$name = @DEFINE-SYMBOL… { … }` at the start of a line of a package text,
/// dedented, without a closing `;`.
pub fn package_definition(text: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(k) = text[from..].find(name) {
        let at = from + k;
        from = at + name.len();
        let line_start = text[..at].rfind('\n').map(|i| i + 1).unwrap_or(0);
        if !text[line_start..at].trim().is_empty() {
            continue;
        }
        let after = &text[at + name.len()..];
        if after.chars().next().is_some_and(is_name_char) || !norm(after).starts_with("= @DEFINE-SYMBOL") {
            continue;
        }
        // To the brace that closes the first one after @DEFINE-SYMBOL.
        let b = text.as_bytes();
        let open = at + name.len() + after.find('{')?;
        let (mut depth, mut quoted, mut i) = (0i32, false, open);
        while i < b.len() {
            match b[i] {
                b'"' if quoted && b.get(i + 1) == Some(&b'"') => i += 1,
                b'"' => quoted = !quoted,
                b'{' if !quoted => depth += 1,
                b'}' if !quoted => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        if depth != 0 {
            return None;
        }
        let indent = at - line_start;
        let lines: Vec<String> = text[at..=i]
            .split('\n')
            .map(|l| {
                let cut = l.len() - l.trim_start_matches(' ').len();
                l[cut.min(indent)..].to_string()
            })
            .collect();
        return Some(lines.join("\n"));
    }
    None
}

/// Take out of the records of lines `from..to` (a subcircuit) the symbol it sets for itself:
/// the statement `# @SET-SYMBOL… X` and, when `X` is a `%` name of the subcircuit (as
/// rnl-virtuoso writes `%block_symbol`), its definition. A `$` name is looked up in `packages`
/// (the texts of the packages the netlist names), and its definition copied when one defines
/// it; otherwise it is a symbol of the standard series. The statements taken out must stand on
/// lines of their own. `None` when the subcircuit sets no symbol for itself.
pub fn take_own_symbol(
    lines: &mut Vec<String>,
    from: usize,
    to: usize,
    packages: &[String],
) -> Result<Option<OwnSymbol>, String> {
    let recs: Vec<Record> =
        records(lines)?.into_iter().filter(|r| r.start > from && r.end < to && !r.is_header()).collect();
    struct Found {
        rec: Record,
        set: Span,
        def: Option<Span>,
        args: String,
        target: String,
        spans: Vec<Span>,
        body: Vec<String>,
    }
    let mut found: Option<Found> = None;
    for r in recs {
        let body = body_lines(lines, &r);
        let spans = split(&body)?;
        for s in &spans {
            let Some((args, target)) = self_set(&span_text(&body, s)) else { continue };
            if found.is_some() {
                return Err("the subcircuit sets its own symbol twice".into());
            }
            let def = if target.starts_with('%') {
                let d = spans.iter().find(|d| {
                    let t = span_text(&body, d);
                    t.starts_with(&target) && norm(&t[target.len()..]).starts_with("= @DEFINE-SYMBOL")
                });
                Some(
                    d.ok_or(format!("{target} is set as the subcircuit's symbol but not defined in its record"))?
                        .clone(),
                )
            } else {
                None
            };
            found = Some(Found {
                rec: r.clone(),
                set: s.clone(),
                def,
                args,
                target,
                spans: spans.clone(),
                body: body.clone(),
            });
        }
    }
    let Some(Found { rec, set, def, args, target, spans, body }) = found else {
        return Ok(None);
    };
    if target.starts_with('%') {
        for s in &spans {
            if Some(s) != def.as_ref() && *s != set && mentions(&span_text(&body, s), &target) {
                return Err(format!("{target} is used by another statement of the subcircuit"));
            }
        }
    }
    let whole = |s: &Span| body[s.start.0][..s.start.1].trim().is_empty() && body[s.end.0][s.end.1..].trim().is_empty();
    if !whole(&set) || def.as_ref().is_some_and(|d| !whole(d)) {
        return Err("the subcircuit's own symbol does not stand on lines of its own".into());
    }
    let drawn = match &def {
        Some(def) => {
            // The definition, without the record's indentation and the closing `;`.
            let indent = def.start.1;
            let mut text = Vec::new();
            for (li, l) in body.iter().enumerate().take(def.end.0 + 1).skip(def.start.0) {
                let cut = l.len() - l.trim_start_matches(' ').len();
                let mut t = l[cut.min(indent)..].to_string();
                if li == def.end.0 && def.semicolon {
                    t = t.trim_end().strip_suffix(';').unwrap_or(&t).to_string();
                }
                text.push(t);
            }
            Drawn::Defined(text.join("\n"))
        }
        None => match packages.iter().find_map(|p| package_definition(p, &target)) {
            Some(d) => Drawn::Defined(d),
            None => Drawn::Standard(target.clone()),
        },
    };
    // Remove the statements; when one was last, the statement before it is last now.
    let removed: Vec<&Span> = std::iter::once(&set).chain(def.as_ref()).collect();
    let mut drop: Vec<usize> = removed.iter().flat_map(|s| s.start.0..=s.end.0).collect();
    drop.sort_unstable();
    let kept: Vec<&Span> = spans.iter().filter(|s| !removed.contains(s)).collect();
    let mut new_body: Vec<String> = Vec::new();
    for (li, l) in body.iter().enumerate() {
        if !drop.contains(&li) {
            new_body.push(l.clone());
        }
    }
    let was_last = spans.last().is_some_and(|l| removed.contains(&l));
    if was_last {
        if let Some(prev) = kept.last() {
            if prev.semicolon {
                // Its line, counted in the new body.
                let shift = drop.iter().filter(|d| **d < prev.end.0).count();
                let li = prev.end.0 - shift;
                let l = &mut new_body[li];
                let at = prev.end.1 - 1;
                if l.as_bytes().get(at) == Some(&b';') {
                    l.remove(at);
                }
            }
        }
    }
    let c = rec.carrier;
    let replacement: Vec<String> = if kept.is_empty() {
        Vec::new()
    } else {
        let mut v = vec![lines[rec.start].clone()];
        v.extend(new_body.into_iter().map(|l| format!("{c}{l}")));
        v.push(lines[rec.end].clone());
        v
    };
    lines.splice(rec.start..=rec.end, replacement);
    Ok(Some(OwnSymbol { drawn, args }))
}

/// The terminals each pin of a symbol definition binds, pin by pin: `terminal="…"` gives one,
/// `terminal=[…]` (a bus pin) gives each string of the list, in its order. Numbered terminals
/// are left out.
pub fn pin_groups(definition: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut rest = definition;
    while let Some(k) = rest.find("terminal=") {
        let after = &rest[k + 9..];
        let (inside, next) = if let Some(list) = after.strip_prefix('[') {
            match list.find(']') {
                Some(e) => (&list[..e], &list[e + 1..]),
                None => break,
            }
        } else {
            let e = after.find([',', ')']).unwrap_or(after.len());
            (&after[..e], &after[e..])
        };
        let mut group = Vec::new();
        let mut s = inside;
        while let Some(a) = s.find('"') {
            let mut value = Vec::new();
            let b = &s.as_bytes()[a + 1..];
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'"' {
                    if b.get(i + 1) == Some(&b'"') {
                        value.push(b'"');
                        i += 2;
                        continue;
                    }
                    break;
                }
                value.push(b[i]);
                i += 1;
            }
            group.push(String::from_utf8_lossy(&value).into_owned());
            s = &s[(a + 1 + i + 1).min(s.len())..];
        }
        if !group.is_empty() {
            out.push(group);
        }
        rest = next;
    }
    out
}

/// Every terminal that the pins of a symbol definition bind.
pub fn pin_terminals(definition: &str) -> Vec<String> {
    pin_groups(definition).into_iter().flatten().collect()
}

/// The `$` names a text refers to.
pub fn dollar_names(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'$' {
            let start = i;
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            if i > start + 1 {
                out.insert(text[start..i].to_string());
            }
        } else {
            i += 1;
        }
    }
    out
}

/// The value of `key="…"` in a statement.
fn quoted_value(text: &str, key: &str) -> Option<String> {
    let at = text.find(&format!("{key}=\""))? + key.len() + 2;
    let end = text[at..].find('"')?;
    Some(text[at..at + end].to_string())
}

fn glob(p: &[u8], s: &[u8]) -> bool {
    match (p.first(), s.first()) {
        (None, None) => true,
        (Some(b'*'), _) => glob(&p[1..], s) || (!s.is_empty() && glob(p, &s[1..])),
        (Some(b'?'), Some(_)) => glob(&p[1..], &s[1..]),
        (Some(a), Some(b)) if a == b => glob(&p[1..], &s[1..]),
        _ => false,
    }
}

/// A record of a package file, at the top level (no comment carrier): its lines `start..=end`.
fn package_records(lines: &[String]) -> Result<Vec<(usize, usize)>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if !lines[i].starts_with("@RNL") {
            i += 1;
            continue;
        }
        let mut st = Scan::default();
        let mut opened = false;
        let mut j = i;
        'record: loop {
            let Some(l) = lines.get(j) else {
                return Err(format!("line {}: a record that does not close", i + 1));
            };
            let b = l.as_bytes();
            let mut k = 0;
            while k < b.len() {
                let c = b[k];
                if st.comment {
                    if c == b'*' && b.get(k + 1) == Some(&b'/') {
                        st.comment = false;
                        k += 1;
                    }
                } else if st.string {
                    if c == b'"' {
                        if b.get(k + 1) == Some(&b'"') {
                            k += 1;
                        } else {
                            st.string = false;
                        }
                    }
                } else if c == b'/' && b.get(k + 1) == Some(&b'*') {
                    st.comment = true;
                    k += 1;
                } else if c == b'"' {
                    st.string = true;
                } else if c == b'{' || c == b'(' || c == b'[' {
                    opened |= c == b'{';
                    st.depth += 1;
                } else if c == b'}' || c == b')' || c == b']' {
                    st.depth -= 1;
                    if opened && st.depth == 0 {
                        break 'record;
                    }
                }
                k += 1;
            }
            j += 1;
        }
        out.push((i, j));
        i = j + 1;
    }
    Ok(out)
}

/// What a package file holds, statement by statement.
struct Statement {
    text: String,
    /// The `$` name it defines (`$X = …`), if it is a definition.
    defines: Option<String>,
    /// For a rule of instances by model, `# @SELECT-INSTANCE(model="…") => …`: the model.
    model: Option<String>,
}

fn statements_of(lines: &[String], start: usize, end: usize) -> Result<(String, Vec<Statement>), String> {
    let head = lines[start].clone();
    // A record on one line has its statements after `{`; such records are kept whole.
    if end == start {
        return Ok((head, Vec::new()));
    }
    let body: Vec<String> = lines[start + 1..end].to_vec();
    let mut out = Vec::new();
    for s in split(&body)? {
        let text = span_text(&body, &s);
        let text = text.trim_end().trim_end_matches(';').trim_end().to_string();
        let defines = text.strip_prefix('$').and_then(|r| {
            let name: String = r.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            r[name.len()..].trim_start().starts_with('=').then(|| format!("${name}"))
        });
        let model = (text.starts_with('#') && text.contains("@SELECT-INSTANCE("))
            .then(|| quoted_value(&text[..text.find("=>").unwrap_or(text.len())], "model"))
            .flatten();
        out.push(Statement { text, defines, model });
    }
    Ok((head, out))
}

/// The part of a package that one netlist uses, as a package of its own named `name`: the
/// `@DEVICE`s of the models the netlist instantiates (`masters`), the rules of instances whose
/// model is one of them, every other statement that is not a definition, and the definitions
/// that the netlist's records (`used`, the `$` names they hold) and all those statements need,
/// following definitions that refer to definitions. The order of statements is kept.
pub fn trim_package(
    text: &str,
    used: &BTreeSet<String>,
    masters: &BTreeSet<String>,
    name: &str,
    about: &str,
) -> Result<String, String> {
    let lines: Vec<String> = text.split('\n').map(String::from).collect();
    let recs = package_records(&lines)?;
    let matches = |model: &str| masters.iter().any(|m| glob(model.as_bytes(), m.as_bytes()));
    let mut records = Vec::new();
    for (start, end) in &recs {
        records.push(statements_of(&lines, *start, *end)?);
    }
    let Some(((header_head, _), _)) = records.split_first() else {
        return Err("a package without records".into());
    };
    if !header_head.contains("type=\"header\"") {
        return Err("a package whose first record is not its header".into());
    }
    // What is kept regardless of definitions; then the definitions they need.
    let mut keep: Vec<Vec<bool>> = Vec::new();
    let mut needed: BTreeSet<String> = used.clone();
    for (ri, (_, stmts)) in records.iter().enumerate() {
        let mut k = Vec::new();
        for s in stmts {
            let kept = if ri == 0 {
                match quoted_value(&s.text, "model").filter(|_| s.text.starts_with("@DEVICE")) {
                    Some(m) => matches(&m),
                    None => true,
                }
            } else if s.defines.is_some() {
                false
            } else {
                s.model.as_deref().is_none_or(matches)
            };
            if kept {
                needed.extend(dollar_names(&s.text));
            }
            k.push(kept);
        }
        keep.push(k);
    }
    loop {
        let mut more = false;
        for (ri, (_, stmts)) in records.iter().enumerate() {
            for (si, s) in stmts.iter().enumerate() {
                if keep[ri][si] {
                    continue;
                }
                if s.defines.as_ref().is_some_and(|d| needed.contains(d)) {
                    keep[ri][si] = true;
                    needed.extend(dollar_names(&s.text));
                    more = true;
                }
            }
        }
        if !more {
            break;
        }
    }
    let mut out = format!("/* {about} */\n");
    for (ri, ((head, stmts), (start, end))) in records.iter().zip(&recs).enumerate() {
        if *end == *start {
            out.push_str(&lines[*start]);
            out.push('\n');
            continue;
        }
        let kept: Vec<String> = stmts
            .iter()
            .zip(&keep[ri])
            .filter(|(_, k)| **k)
            .map(|(s, _)| {
                if ri == 0 && s.text.starts_with("@PACKAGE(") {
                    match quoted_value(&s.text, "name") {
                        Some(old) => {
                            s.text.replacen(&format!("name=\"{old}\""), &format!("name={}", rnl_quote(name)), 1)
                        }
                        None => s.text.clone(),
                    }
                } else {
                    s.text.clone()
                }
            })
            .collect();
        if ri > 0 && kept.is_empty() {
            continue;
        }
        out.push_str(head);
        out.push('\n');
        if !kept.is_empty() {
            out.push_str("  ");
            out.push_str(&kept.join(";\n  "));
            out.push('\n');
        }
        out.push_str(&lines[*end]);
        out.push('\n');
    }
    Ok(out)
}

/// The name a package file gives itself in its header (`@PACKAGE(name="…")`).
pub fn package_name_of(text: &str) -> Option<String> {
    let at = text.find("@PACKAGE(")?;
    quoted_value(&text[at..], "name")
}

/// The symbol package of an interface: the subcircuit's own symbol under `$symbol`, or a
/// symbol of the standard series by its own name, and a rule that draws every instance of the
/// subcircuit with it. The rule keeps the arguments of the subcircuit's `@SET-SYMBOL`; without
/// them, it binds the terminals by position, in the order of the ports, unless the symbol binds
/// its pins by number only. `about` is the comment at the top.
pub fn symbol_package(
    package: &str,
    symbol: &str,
    own: &OwnSymbol,
    model: &str,
    ports: &[String],
    about: &str,
) -> String {
    let terminals: Vec<String> = ports.iter().map(|p| rnl_quote(p)).collect();
    let by_position = format!("(terminals=[{}])", terminals.join(", "));
    let (head, body, target, args) = match &own.drawn {
        Drawn::Defined(d) => {
            let name_end = d.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(d.len());
            let definition = format!("${symbol}{}", &d[name_end..]).replace('\n', "\n  ");
            let named = !pin_terminals(d).is_empty();
            let args = if !own.args.is_empty() {
                own.args.clone()
            } else if named {
                by_position
            } else {
                String::new()
            };
            (String::new(), format!("  {definition};\n"), format!("${symbol}"), args)
        }
        Drawn::Standard(name) => {
            let args = if own.args.is_empty() { by_position } else { own.args.clone() };
            (";\n  @USE-PACKAGE(name=\"rnl-std-all\", version=\"0.4\")".to_string(), String::new(), name.clone(), args)
        }
    };
    format!(
        "/* {about} */\n\
         @RNL(type=\"header\") {{\n  @VERSION(\"0.4\");\n  @PACKAGE(name={}, version=\"0.1\"){head}\n}}\n\
         @RNL {{\n{body}  # @SELECT-INSTANCE(model={}, recursive=true) => @SET-SYMBOL{args} {target}\n}}\n",
        rnl_quote(package),
        rnl_quote(model),
    )
}

/// Parse an RNL quoted string starting at `b[start] == b'"'`, returning `(unescaped, next_byte)`.
fn parse_rnl_string(s: &str, start: usize) -> Option<(String, usize)> {
    let b = s.as_bytes();
    if b.get(start) != Some(&b'"') {
        return None;
    }
    let mut out = String::new();
    let mut i = start + 1;
    while i < b.len() {
        if b[i] == b'"' {
            if b.get(i + 1) == Some(&b'"') {
                out.push('"');
                i += 2;
                continue;
            }
            return Some((out, i + 1));
        }
        let ch = s[i..].chars().next()?;
        out.push(ch);
        i += ch.len_utf8();
    }
    None
}

/// Parse `(terminals=["a", "b", ...])` from `@SET-SYMBOL` arguments, when it is a flat list of
/// terminal names.
pub fn parse_terminals_arg(args: &str) -> Option<Vec<String>> {
    let k = args.find("terminals=")?;
    let rest = args[k + 10..].trim_start();
    let inner = rest.strip_prefix('[')?;
    if inner.trim_start().starts_with('[') {
        return None;
    }
    let end = inner.find(']')?;
    let list = &inner[..end];
    let mut out = Vec::new();
    let mut i = 0;
    let b = list.as_bytes();
    while i < b.len() {
        if b[i] == b'"' {
            let (val, next) = parse_rnl_string(list, i)?;
            out.push(val);
            i = next;
        } else {
            i += 1;
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Instances that a drawing record already assigns a symbol to via `@SET-SYMBOL`.
pub fn styled_instances(lines: &[String], rec: &Record) -> Result<BTreeSet<String>, String> {
    let mut out = BTreeSet::new();
    let body = body_lines(lines, rec);
    for s in split(&body)? {
        let text = span_text(&body, &s);
        let Some(at) = text.find("@SET-SYMBOL") else { continue };
        let before = &text[..at];
        let b = before.as_bytes();
        let mut i = 0;
        let mut comment = false;
        while i < b.len() {
            if comment {
                if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    comment = false;
                    i += 2;
                } else {
                    i += 1;
                }
            } else if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                comment = true;
                i += 2;
            } else if b[i] == b'"' {
                match parse_rnl_string(before, i) {
                    Some((_, next)) => i = next,
                    None => break,
                }
            } else if b[i] == b'#' {
                if b.get(i + 1) == Some(&b'"') {
                    if let Some((name, next)) = parse_rnl_string(before, i + 1) {
                        out.insert(name);
                        i = next;
                        continue;
                    }
                } else if b.get(i + 1).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
                    let start = i + 1;
                    let mut end = start;
                    while end < b.len() && (b[end].is_ascii_alphanumeric() || b[end] == b'_') {
                        end += 1;
                    }
                    out.insert(before[start..end].to_string());
                    i = end;
                    continue;
                }
                i += 1;
            } else {
                i += 1;
            }
        }
    }
    Ok(out)
}

/// All `%name` local identifiers mentioned in a record (outside strings and comments).
pub fn local_names(lines: &[String], rec: &Record) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let text = body_lines(lines, rec).join("\n");
    let b = text.as_bytes();
    let mut i = 0;
    let mut comment = false;
    while i < b.len() {
        if comment {
            if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                comment = false;
                i += 2;
            } else {
                i += 1;
            }
        } else if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            comment = true;
            i += 2;
        } else if b[i] == b'"' {
            match parse_rnl_string(&text, i) {
                Some((_, next)) => i = next,
                None => break,
            }
        } else if b[i] == b'%' && b.get(i + 1).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
            let start = i;
            let mut end = i + 1;
            while end < b.len() && (b[end].is_ascii_alphanumeric() || b[end] == b'_') {
                end += 1;
            }
            out.insert(text[start..end].to_string());
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// Rewrite instance references, numeric terminal references, and net references in the body of an
/// RNL drawing record (leaving strings and comments untouched), and optionally prepend statements
/// (without trailing `;`, formatted with the record's carrier and indentation) right after the
/// opening line.
pub fn rewrite_drawing(
    lines: &[String],
    rec: &Record,
    map_inst: &mut dyn FnMut(&str) -> Option<String>,
    map_term: &dyn Fn(&str, usize) -> Option<usize>,
    map_net: &mut dyn FnMut(&str) -> Option<String>,
    prepend: &[String],
) -> Result<Vec<String>, String> {
    let rewrite_body = |body: &str,
                        map_inst: &mut dyn FnMut(&str) -> Option<String>,
                        map_net: &mut dyn FnMut(&str) -> Option<String>|
     -> String {
        let mut out = String::with_capacity(body.len());
        let b = body.as_bytes();
        let mut i = 0;
        let mut comment = false;
        while i < b.len() {
            if comment {
                if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    out.push_str("*/");
                    comment = false;
                    i += 2;
                } else {
                    let ch = body[i..].chars().next().unwrap();
                    out.push(ch);
                    i += ch.len_utf8();
                }
                continue;
            }
            if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                out.push_str("/*");
                comment = true;
                i += 2;
                continue;
            }
            if b[i] == b'"' {
                if let Some((_, next)) = parse_rnl_string(body, i) {
                    out.push_str(&body[i..next]);
                    i = next;
                    continue;
                }
            }
            if b[i] == b'#' {
                let parsed = if b.get(i + 1) == Some(&b'"') {
                    parse_rnl_string(body, i + 1)
                } else if b.get(i + 1).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
                    let start = i + 1;
                    let mut end = start;
                    while end < b.len() && (b[end].is_ascii_alphanumeric() || b[end] == b'_') {
                        end += 1;
                    }
                    Some((body[start..end].to_string(), end))
                } else {
                    None
                };
                if let Some((inst, next)) = parsed {
                    let resolved = match map_inst(&inst) {
                        Some(r) => {
                            if r != inst {
                                out.push('#');
                                out.push_str(&rnl_quote(&r));
                            } else {
                                out.push_str(&body[i..next]);
                            }
                            r
                        }
                        None => {
                            out.push_str(&body[i..next]);
                            inst
                        }
                    };
                    i = next;
                    // Optional `:N` numeric terminal reference (not `::pin` or `:name`).
                    if b.get(i) == Some(&b':') && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
                        let dstart = i + 1;
                        let mut dend = dstart;
                        while dend < b.len() && b[dend].is_ascii_digit() {
                            dend += 1;
                        }
                        let followed_by_ident = b.get(dend).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_');
                        if !followed_by_ident {
                            if let Ok(k) = body[dstart..dend].parse::<usize>() {
                                if let Some(new_k) = map_term(&resolved, k) {
                                    out.push(':');
                                    out.push_str(&new_k.to_string());
                                    i = dend;
                                    continue;
                                }
                            }
                        }
                    }
                    continue;
                }
            }
            if b[i] == b'&' {
                if b.get(i + 1) == Some(&b'"') {
                    if let Some((net, next)) = parse_rnl_string(body, i + 1) {
                        match map_net(&net) {
                            Some(mapped) if mapped != net => {
                                out.push('&');
                                out.push_str(&rnl_quote(&mapped));
                            }
                            _ => out.push_str(&body[i..next]),
                        }
                        i = next;
                        continue;
                    }
                } else if b.get(i + 1).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
                    let start = i + 1;
                    let mut end = start;
                    while end < b.len() && (b[end].is_ascii_alphanumeric() || b[end] == b'_') {
                        end += 1;
                    }
                    let ident = &body[start..end];
                    // Check for bus range `&NAME<a:b>`.
                    if b.get(end) == Some(&b'<') {
                        if let Some(gt) = body[end + 1..].find('>') {
                            let inside = &body[end + 1..end + 1 + gt];
                            if let Some((a_s, b_s)) = inside.split_once(':') {
                                if let (Ok(a), Ok(b_end)) = (a_s.parse::<i64>(), b_s.parse::<i64>()) {
                                    let bits_range: Vec<i64> =
                                        if a >= b_end { (b_end..=a).rev().collect() } else { (a..=b_end).collect() };
                                    let mut all_same = true;
                                    let mut mapped_bits = Vec::with_capacity(bits_range.len());
                                    for bit in bits_range {
                                        let bit_name = format!("{ident}<{bit}>");
                                        match map_net(&bit_name) {
                                            Some(m) => {
                                                if m != bit_name {
                                                    all_same = false;
                                                }
                                                mapped_bits.push(m);
                                            }
                                            None => mapped_bits.push(bit_name),
                                        }
                                    }
                                    let slice_end = end + 1 + gt + 1;
                                    if all_same {
                                        out.push_str(&body[i..slice_end]);
                                    } else {
                                        out.push('{');
                                        for (idx, m) in mapped_bits.iter().enumerate() {
                                            if idx > 0 {
                                                out.push(' ');
                                            }
                                            out.push('&');
                                            out.push_str(&rnl_quote(m));
                                        }
                                        out.push('}');
                                    }
                                    i = slice_end;
                                    continue;
                                }
                            }
                        }
                    }
                    match map_net(ident) {
                        Some(mapped) if mapped != ident => {
                            out.push('&');
                            out.push_str(&rnl_quote(&mapped));
                        }
                        _ => out.push_str(&body[i..end]),
                    }
                    i = end;
                    continue;
                }
            }
            let ch = body[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
        out
    };

    let c = rec.carrier;
    if rec.start == rec.end {
        // One-line record: rewrite inside `{ ... }`.
        let line = &lines[rec.start];
        let Some(open) = line.find('{') else {
            return Ok(vec![line.clone()]);
        };
        let Some(close) = line.rfind('}') else {
            return Ok(vec![line.clone()]);
        };
        let rewritten = rewrite_body(&line[open + 1..close], map_inst, map_net);
        if prepend.is_empty() {
            return Ok(vec![format!("{}{rewritten}{}", &line[..open + 1], &line[close..])]);
        }
        let mut out = vec![line[..open + 1].to_string()];
        for stmt in prepend {
            for sl in stmt.split('\n') {
                out.push(format!("{c}   {sl}"));
            }
            if let Some(last) = out.last_mut() {
                last.push(';');
            }
        }
        let trimmed = rewritten.trim();
        if !trimmed.is_empty() {
            out.push(format!("{c}   {trimmed}"));
        }
        out.push(format!("{c} {}", &line[close..]));
        return Ok(out);
    }

    let body_vec = body_lines(lines, rec);
    let indent: String = body_vec
        .iter()
        .find(|l| !l.trim().is_empty())
        .map(|l| l.chars().take_while(|ch| *ch == ' ').collect())
        .unwrap_or_else(|| "   ".to_string());
    let joined = body_vec.join("\n");
    let rewritten = rewrite_body(&joined, map_inst, map_net);
    let mut out = Vec::new();
    out.push(lines[rec.start].clone());
    let has_existing = !rewritten.trim().is_empty();
    for (idx, stmt) in prepend.iter().enumerate() {
        let needs_semi = has_existing || idx + 1 < prepend.len();
        let stmt_lines: Vec<&str> = stmt.split('\n').collect();
        for (li, sl) in stmt_lines.iter().enumerate() {
            let suffix = if li + 1 == stmt_lines.len() && needs_semi { ";" } else { "" };
            out.push(format!("{c}{indent}{sl}{suffix}"));
        }
    }
    for l in rewritten.split('\n') {
        out.push(format!("{c}{l}"));
    }
    out.push(lines[rec.end].clone());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<String> {
        s.split('\n').map(String::from).collect()
    }

    const CELL: &str = "// RNL cell LIB/A
// @RNL(type=\"header\") {
//   @VERSION(\"0.4\");
//   @USE-PACKAGE(name=\"rnl-std-all\", version=\"0.4\");
//   @USE-PACKAGE(name=\"rnl-std-fill\") {};
//   @USE-PACKAGE(name=\"eda-symbol\", version=\"0.2\", path=\"../eda-symbol.rnl\");
//   @USE-PACKAGE(name=\"eda-style\", version=\"0.2\", path=\"../eda-style.rnl\")
// }
subckt A IN OUT
    I0 (IN OUT) B
// @RNL(author=\"rnl-virtuoso\") {
//   %block_symbol = @DEFINE-SYMBOL(box=[-2, -2, 2, 2]) {
//     @LINE {(-2, -2) (2, 0) (-2, 2) (-2, -2)};
//     (-2, 0) @PIN(terminal=\"IN\");
//     (2, 0) @PIN(terminal=\"OUT\");
//     ? @TEXT(\"${name}\", key=\"name\") => @PLACE(0, 3)
//   };
//   # @SET-SYMBOL %block_symbol;
//   #\"I0\" @PLACE(0, 0) => @ORIENT(\"R0\")
// }
ends A
";

    #[test]
    fn finds_records() {
        let l = lines(CELL);
        let r = records(&l).unwrap();
        assert_eq!(r.len(), 2);
        assert!(r[0].is_header() && r[0].start == 1 && r[0].end == 7);
        assert_eq!((r[1].start, r[1].end), (10, 19));
        assert_eq!(header_paths(&l, &r[0]), ["../eda-symbol.rnl", "../eda-style.rnl"]);
    }

    #[test]
    fn moves_the_block_symbol_out() {
        let mut l = lines(CELL);
        let b = take_own_symbol(&mut l, 8, 20, &[]).unwrap().unwrap();
        let d = b.definition().unwrap();
        assert!(d.starts_with("%block_symbol = @DEFINE-SYMBOL(box=[-2, -2, 2, 2]) {\n  @LINE"), "{d}");
        assert!(d.ends_with("@PLACE(0, 3)\n}"), "{d}");
        let text = l.join("\n");
        assert!(!text.contains("block_symbol"));
        assert!(
            text.contains(
                "// @RNL(author=\"rnl-virtuoso\") {\n//   #\"I0\" @PLACE(0, 0) => @ORIENT(\"R0\")\n// }\nends A"
            ),
            "{text}"
        );
        assert_eq!(pin_terminals(b.definition().unwrap()), ["IN", "OUT"]);
        let p = symbol_package(
            "a-sym",
            "A_BLOCK",
            &b,
            "A",
            &["IN".into(), "OUT".into()],
            "Symbol of the Virtuoso cell LIB/A, exported by rnl-virtuoso.",
        );
        assert!(p.contains("  $A_BLOCK = @DEFINE-SYMBOL(box=[-2, -2, 2, 2]) {\n    @LINE"), "{p}");
        assert!(p.contains("# @SELECT-INSTANCE(model=\"A\", recursive=true) => @SET-SYMBOL(terminals=[\"IN\", \"OUT\"]) $A_BLOCK\n}"), "{p}");
    }

    #[test]
    fn last_statements_and_empty_records() {
        let src = CELL.replace(
            "//   # @SET-SYMBOL %block_symbol;\n//   #\"I0\" @PLACE(0, 0) => @ORIENT(\"R0\")\n",
            "//   #\"I0\" @PLACE(0, 0);\n//   # @SET-SYMBOL %block_symbol\n",
        );
        let mut l = lines(&src);
        take_own_symbol(&mut l, 8, 20, &[]).unwrap().unwrap();
        assert!(l.join("\n").contains("//   #\"I0\" @PLACE(0, 0)\n// }"), "{}", l.join("\n"));
        let only = CELL.replace(
            "//   # @SET-SYMBOL %block_symbol;\n//   #\"I0\" @PLACE(0, 0) => @ORIENT(\"R0\")\n",
            "//   # @SET-SYMBOL %block_symbol\n",
        );
        let mut l = lines(&only);
        take_own_symbol(&mut l, 8, 20, &[]).unwrap().unwrap();
        assert!(l.join("\n").contains("    I0 (IN OUT) B\nends A"), "{}", l.join("\n"));
    }

    #[test]
    fn symbols_set_by_name() {
        let cell = |set: &str| {
            format!("// @RNL(type=\"header\") {{\n//   @VERSION(\"0.4\")\n// }}\nsubckt A (a y vdd vss)\nM0 (y a vss vss) nmos_demo\n// @RNL {{\n//   {set};\n//   #M0 @PLACE(0, 0)\n// }}\nends A\n")
        };
        let package = "@RNL {\n  $TG_SYM = @DEFINE-SYMBOL(box=[-2, -2, 2, 2]) {\n    (-2, 0) @PIN(terminal=1);\n    @LINE { (-2, 0) (2, 0) }\n  };\n  $X = 1\n}\n".to_string();
        // From a package: copied.
        let mut l = lines(&cell("# @SET-SYMBOL $TG_SYM"));
        let s = take_own_symbol(&mut l, 3, 10, std::slice::from_ref(&package)).unwrap().unwrap();
        assert_eq!(s.definition(), Some("$TG_SYM = @DEFINE-SYMBOL(box=[-2, -2, 2, 2]) {\n  (-2, 0) @PIN(terminal=1);\n  @LINE { (-2, 0) (2, 0) }\n}"));
        assert!(!l.join("\n").contains("SET-SYMBOL"));
        let p = symbol_package("a-sym", "A_BLOCK", &s, "A", &["a".into(), "y".into()], "about");
        assert!(p.contains("  $A_BLOCK = @DEFINE-SYMBOL(box=[-2, -2, 2, 2]) {\n    (-2, 0) @PIN(terminal=1);"), "{p}");
        assert!(p.contains("=> @SET-SYMBOL $A_BLOCK\n}"), "{p}");
        // Of the standard series: referred to, with its arguments.
        let mut l = lines(&cell("# @SET-SYMBOL(terminals=[[1, \"a\"], [2, \"y\"]]) $INVERTER"));
        let s = take_own_symbol(&mut l, 3, 10, std::slice::from_ref(&package)).unwrap().unwrap();
        assert_eq!(s.drawn, Drawn::Standard("$INVERTER".into()));
        let p = symbol_package("a-sym", "A_BLOCK", &s, "A", &["a".into(), "y".into()], "about");
        assert!(p.contains("@USE-PACKAGE(name=\"rnl-std-all\", version=\"0.4\")\n}"), "{p}");
        assert!(p.contains("=> @SET-SYMBOL(terminals=[[1, \"a\"], [2, \"y\"]]) $INVERTER\n}"), "{p}");
        // Not a set of its own symbol.
        let mut l = lines(&cell("#M0 @SET-SYMBOL $NMOS"));
        assert!(take_own_symbol(&mut l, 3, 10, &[]).unwrap().is_none());
    }

    #[test]
    fn one_line_records() {
        let l = lines(
            "// @RNL(type=\"header\") { @VERSION(\"0.4\") }\n// @RNL { $A @REMOVE-FROM $B }\nsubckt A p\nends A\n",
        );
        let r = records(&l).unwrap();
        assert_eq!((r[1].start, r[1].end), (1, 1));
        let mut l2 = l.clone();
        assert!(take_own_symbol(&mut l2, 2, 4, &[]).unwrap().is_none());
    }

    #[test]
    fn trims_a_package_to_what_a_netlist_uses() {
        let pkg = "/* all of it */\n@RNL(type=\"header\") {\n  @VERSION(\"0.4\");\n  @PACKAGE(name=\"sem\", version=\"0.3\");\n  @DEVICE(model=\"nmos_demo\", terminals=[\"d\", \"g\", \"s\", \"b\"]);\n  @DEVICE(name=\"*\", model=\"x_1\", terminals=[\"a\"]);\n  @DEVICE(name=\"*\", model=\"y_2\", terminals=[\"a\"])\n}\n@RNL(author=\"m\") {\n  $S = @DEFINE-STYLE(bold=true) {};\n  $C = @DEFINE-SYMBOL { (0, 0) @PIN(terminal=1) };\n  $A = @DEFINE(roles=[[\"p\", \"instance\"]]) {\n    p @AS $C\n  };\n  $B = @DEFINE-SYMBOL { (0, 0) @PIN(terminal=1) };\n  $UNUSED = @DEFINE-STYLE(italic=true) {};\n  # @SELECT-INSTANCE(model=\"x_*\") => @SET-SYMBOL $B;\n  # @SELECT-INSTANCE(model=\"y_*\") => @SET-SYMBOL $UNUSED;\n  # @SELECT-USAGE(recursive=true) => @SET-STYLE $S\n}\n";
        let used: BTreeSet<String> = ["$A".to_string()].into();
        let masters: BTreeSet<String> = ["nmos_demo".to_string(), "x_1".to_string()].into();
        let t = trim_package(pkg, &used, &masters, "sem/top", "part of sem").unwrap();
        assert!(t.starts_with("/* part of sem */\n@RNL(type=\"header\") {\n"), "{t}");
        assert!(t.contains("@PACKAGE(name=\"sem/top\", version=\"0.3\")"), "{t}");
        assert!(t.contains("model=\"nmos_demo\"") && t.contains("model=\"x_1\"") && !t.contains("y_2"), "{t}");
        for kept in [
            "$A = @DEFINE",
            "$C = @DEFINE-SYMBOL",
            "$B = @DEFINE-SYMBOL",
            "$S = @DEFINE-STYLE",
            "model=\"x_*\"",
            "@SELECT-USAGE",
        ] {
            assert!(t.contains(kept), "{kept} missing:\n{t}");
        }
        assert!(!t.contains("$UNUSED") && !t.contains("model=\"y_*\""), "{t}");
        assert!(t.contains("  $A = @DEFINE(roles=[[\"p\", \"instance\"]]) {\n    p @AS $C\n  };\n"), "{t}");
        assert_eq!(package_name_of(&t).as_deref(), Some("sem/top"));
    }

    #[test]
    fn edits_the_header() {
        let mut l = lines(CELL);
        let r = records(&l).unwrap();
        let add = vec![
            "@USE-PACKAGE(name=\"b-sym\", version=\"0.1\")".to_string(),
            "@DEVICE(model=\"nmos*\", terminals=[\"d\", \"g\", \"s\", \"b\"], type=\"nmos\")".to_string(),
        ];
        edit_header(&mut l, &r[0], &|p| p.rsplit('/').next().unwrap().to_string(), &add).unwrap();
        let text = l.join("\n");
        assert!(text.contains("path=\"eda-style.rnl\");\n//   @USE-PACKAGE(name=\"b-sym\", version=\"0.1\");\n//   @DEVICE(model=\"nmos*\", terminals=[\"d\", \"g\", \"s\", \"b\"], type=\"nmos\")\n// }\nsubckt"), "{text}");
        assert!(!text.contains("../"));
    }

    #[test]
    fn rewrites_drawing_nets_terminals_and_prepends_symbols() {
        let src = "// @RNL(author=\"rnl-virtuoso\") {\n\
//   #\"R0\" @SET-SYMBOL(terminals=[\"p\", \"n\"]) $RESISTOR;\n\
//   #\"I33\" @PLACE(10, 20) => @ORIENT(\"R0\");\n\
//   %w0 = {&\"DOUT_F_1\" &\"DOUT_F_0\"} @WIRE(mode=\"straight\") {#\"I33\":1 #\"R0\":1};\n\
//   %w0 @TEXT(\"DOUT\\_F<1:0> &\"\"FAKE\"\" #\"\"X\"\"\", size=1);\n\
//   /* &\"COMMENT_NET\" #\"COMMENT_INST\":1 */\n\
//   %w1 = &\"MISSING\" @WIRE(mode=\"straight\") {#\"I33\":2 #\"R0\":2}\n\
// }\n";
        let ls = lines(src);
        let recs = records(&ls).unwrap();
        assert_eq!(recs.len(), 1);
        assert_eq!(styled_instances(&ls, &recs[0]).unwrap(), BTreeSet::from(["R0".to_string()]));
        assert_eq!(local_names(&ls, &recs[0]), BTreeSet::from(["%w0".to_string(), "%w1".to_string()]));

        let mut missing_nets = Vec::new();
        let mut seen_insts = Vec::new();
        let out = rewrite_drawing(
            &ls,
            &recs[0],
            &mut |inst| {
                seen_insts.push(inst.to_string());
                Some(inst.to_string())
            },
            &|inst, k| (inst == "I33").then_some(if k == 1 { 6 } else { 11 }),
            &mut |net| match net {
                "DOUT_F_1" => Some("DOUT_F<1>".to_string()),
                "DOUT_F_0" => Some("DOUT_F<0>".to_string()),
                other => {
                    missing_nets.push(other.to_string());
                    None
                }
            },
            &["%tb_symbol_0 = @DEFINE-SYMBOL {\n  (0, 0) @PIN(terminal=\"A\")\n}".to_string()],
        )
        .unwrap();
        let text = out.join("\n");
        assert!(
            text.contains("//   %tb_symbol_0 = @DEFINE-SYMBOL {\n//     (0, 0) @PIN(terminal=\"A\")\n//   };"),
            "{text}"
        );
        assert!(
            text.contains("{&\"DOUT_F<1>\" &\"DOUT_F<0>\"} @WIRE(mode=\"straight\") {#\"I33\":6 #\"R0\":1};"),
            "{text}"
        );
        assert!(text.contains("{#\"I33\":11 #\"R0\":2}"), "{text}");
        assert!(text.contains("@TEXT(\"DOUT\\_F<1:0> &\"\"FAKE\"\" #\"\"X\"\"\", size=1)"), "{text}");
        assert!(text.contains("/* &\"COMMENT_NET\" #\"COMMENT_INST\":1 */"), "{text}");
        assert_eq!(missing_nets, vec!["MISSING"]);
        assert!(!seen_insts.contains(&"COMMENT_INST".to_string()));
        assert_eq!(parse_terminals_arg("(terminals=[\"a\", \"b\"])"), Some(vec!["a".to_string(), "b".to_string()]));
    }
}
