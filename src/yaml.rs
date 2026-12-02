//! Writing manifests in the subset of YAML that TOA reads (3.2.3).
//!
//! Only what this tool needs: block mappings, block sequences of scalars or one-line flow
//! mappings, and scalars. Every file written is read back with `toa-core` before it is kept.

use toa_core::manifest::{plain_value, Value};

/// A value to write.
#[derive(Debug, Clone, PartialEq)]
pub enum Y {
    /// A string, plain when that reads back as the same string, else in double quotes.
    Str(String),
    /// A number as written in the source, such as `2` or `0.5`: plain when TOA reads it as a
    /// number, else written as a string.
    Num(String),
    /// A block sequence.
    Seq(Vec<Y>),
    /// A block mapping.
    Map(Vec<(String, Y)>),
    /// A mapping on one line, `{a: b, c: d}`.
    Flow(Vec<(String, Y)>),
    /// A sequence on one line, `[a, b]`.
    FlowSeq(Vec<Y>),
}

impl Y {
    pub fn s(s: impl Into<String>) -> Y {
        Y::Str(s.into())
    }

    /// A number in the form TOA reads as one (3.2.3).
    pub fn num(v: f64) -> Y {
        Y::Num(number_text(v))
    }
}

/// Round to 12 significant digits, so that 0.3 + 0.05 is written 0.35.
pub fn round(v: f64) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    format!("{v:.11e}").parse().unwrap_or(v)
}

/// A number as TOA's YAML reads it (3.2.3): an integer, or a decimal with a point and, when it
/// has one, an exponent with a sign, such as 0.55 or 1.0e-12.
pub fn number_text(v: f64) -> String {
    let r = round(v);
    if r.fract() == 0.0 && r.abs() < 1e15 {
        return format!("{}", r as i64);
    }
    let s = format!("{r}");
    if s.len() <= 16 && (r.abs() >= 1e-4 || r == 0.0) {
        return s;
    }
    let e = format!("{r:e}");
    let (m, x) = e.split_once('e').unwrap_or((&e, "0"));
    let m = if m.contains('.') { m.to_string() } else { format!("{m}.0") };
    let x = if x.starts_with('-') { x.to_string() } else { format!("+{x}") };
    format!("{m}e{x}")
}

/// Characters a plain scalar may not start with (rule 11).
const INDICATORS: &str = "-?:,[]{}#&*!|>'\"%@`";

fn plain_ok(s: &str, in_flow: bool) -> bool {
    if s.is_empty() || s.starts_with(' ') || s.ends_with(' ') || s.ends_with(':') {
        return false;
    }
    if s.starts_with(|c| INDICATORS.contains(c)) || s.contains(": ") || s.contains(" #") {
        return false;
    }
    if s.chars().any(|c| c.is_control() || matches!(c, '\u{85}' | '\u{2028}' | '\u{2029}')) {
        return false;
    }
    if in_flow && s.contains([',', '[', ']', '{', '}']) {
        return false;
    }
    matches!(plain_value(s), Ok(Value::Str(ref v)) if v == s)
}

fn double_quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{85}' => out.push_str("\\N"),
            '\u{2028}' => out.push_str("\\L"),
            '\u{2029}' => out.push_str("\\P"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A string as a scalar.
pub fn scalar(s: &str, in_flow: bool) -> String {
    if plain_ok(s, in_flow) {
        s.to_string()
    } else {
        double_quoted(s)
    }
}

fn number(s: &str) -> String {
    match plain_value(s) {
        Ok(Value::Int(_)) | Ok(Value::Float(_)) => s.to_string(),
        _ => scalar(s, true),
    }
}

fn inline(v: &Y) -> String {
    match v {
        Y::Str(s) => scalar(s, true),
        Y::Num(s) => number(s),
        Y::Flow(m) | Y::Map(m) => {
            let items: Vec<String> = m.iter().map(|(k, v)| format!("{}: {}", scalar(k, true), inline(v))).collect();
            format!("{{{}}}", items.join(", "))
        }
        Y::FlowSeq(items) | Y::Seq(items) => {
            let items: Vec<String> = items.iter().map(inline).collect();
            format!("[{}]", items.join(", "))
        }
    }
}

fn block(out: &mut String, entries: &[(String, Y)], indent: usize) {
    let pad = " ".repeat(indent);
    for (k, v) in entries {
        let key = scalar(k, false);
        match v {
            Y::Map(m) if !m.is_empty() => {
                out.push_str(&format!("{pad}{key}:\n"));
                block(out, m, indent + 2);
            }
            Y::Seq(items) if !items.is_empty() => {
                out.push_str(&format!("{pad}{key}:\n"));
                for item in items {
                    out.push_str(&format!("{pad}- {}\n", inline(item)));
                }
            }
            Y::Str(s) => out.push_str(&format!("{pad}{key}: {}\n", scalar(s, false))),
            other => out.push_str(&format!("{pad}{key}: {}\n", inline(other))),
        }
    }
}

/// A whole manifest from its top mapping.
pub fn write(top: &[(String, Y)]) -> String {
    let mut out = String::new();
    block(&mut out, top, 0);
    out
}

/// The value as JSON, to compare with what `toa-core` reads back.
pub fn to_json(v: &Y) -> serde_json::Value {
    match v {
        Y::Str(s) => s.clone().into(),
        Y::Num(s) => match plain_value(s) {
            Ok(Value::Int(i)) => i.into(),
            Ok(Value::Float(f)) => f.into(),
            _ => s.clone().into(),
        },
        Y::Seq(items) | Y::FlowSeq(items) => items.iter().map(to_json).collect(),
        Y::Map(m) | Y::Flow(m) => serde_json::Value::Object(m.iter().map(|(k, v)| (k.clone(), to_json(v))).collect()),
    }
}

/// Write a manifest and read it back: what `toa-core` reads must be what was meant.
pub fn write_checked(top: &[(String, Y)]) -> Result<String, String> {
    let text = write(top);
    let node = toa_core::manifest::parse(text.as_bytes()).map_err(|p| {
        let msgs: Vec<String> = p.iter().map(|p| p.to_string()).collect();
        format!("the manifest written does not read back: {}\n{text}", msgs.join("; "))
    })?;
    let meant = to_json(&Y::Map(top.to_vec()));
    let read = toa_core::manifest::to_json(&node);
    if meant != read {
        return Err(format!("the manifest written reads back as something else:\n{text}"));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalars() {
        assert_eq!(scalar("amp-core-v1", false), "amp-core-v1");
        assert_eq!(scalar("AMP_CORE_V1.scs", false), "AMP_CORE_V1.scs");
        assert_eq!(scalar("on", false), "\"on\"");
        assert_eq!(scalar("2026-11-24", false), "\"2026-11-24\"");
        assert_eq!(scalar("a: b", false), "\"a: b\"");
        assert_eq!(scalar("a, b", true), "\"a, b\"");
        assert_eq!(scalar("a, b", false), "a, b");
        assert_eq!(scalar("say \"x\"\\", false), "say \"x\"\\");
        assert_eq!(scalar("\"x\"", false), "\"\\\"x\\\"\"");
        assert_eq!(number("2"), "2");
        assert_eq!(number("1u"), "\"1u\"");
    }

    #[test]
    fn manifests_read_back() {
        let top = vec![
            ("type".to_string(), Y::s("ckt")),
            ("license".to_string(), Y::s("MIT AND CC0-1.0")),
            ("description".to_string(), Y::s("Schematic of the Virtuoso cell LIB/A (view schematic).")),
            ("files".to_string(), Y::Map(vec![("netlist".into(), Y::Seq(vec![Y::s("A.scs")]))])),
            ("pins".to_string(), Y::Seq(vec![Y::Flow(vec![("name".into(), Y::s("VDD"))])])),
            (
                "parameters".to_string(),
                Y::Map(vec![("w".into(), Y::Num("2".into())), ("l".into(), Y::Num("30n".into()))]),
            ),
            ("empty".to_string(), Y::Map(vec![])),
        ];
        let text = write_checked(&top).unwrap();
        assert!(text.contains("pins:\n- {name: VDD}\n"), "{text}");
        assert!(text.contains("  w: 2\n  l: \"30n\"\n"), "{text}");
    }
}
