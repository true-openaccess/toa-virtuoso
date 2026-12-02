//! Translating the expressions of ADE outputs (the Virtuoso calculator, a subset of SKILL) into
//! Python that calls the runtime of `tb/analyze_runtime.py`.
//!
//! Only the functions in [`FUNCTIONS`] are translated; an expression with another one is
//! reported, and its metric has to be written by hand.

use std::collections::BTreeSet;

/// An expression.
#[derive(Debug, Clone, PartialEq)]
pub enum E {
    Num(f64),
    Str(String),
    /// A quoted symbol, `'pss`.
    Sym(String),
    /// A bare name: `nil`, `t` or a variable.
    Name(String),
    Call(String, Vec<Arg>),
    Bin(char, Box<E>, Box<E>),
    Pow(Box<E>, Box<E>),
    Neg(Box<E>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    Pos(E),
    Key(String, E),
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Sym(String),
    Name(String),
    Key(String),
    Open,
    Close,
    Op(char),
    Pow,
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let ident = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '(' {
            out.push(Tok::Open);
            i += 1;
        } else if ch == ')' {
            out.push(Tok::Close);
            i += 1;
        } else if ch == '*' && c.get(i + 1) == Some(&'*') {
            out.push(Tok::Pow);
            i += 2;
        } else if "+-*/".contains(ch) {
            out.push(Tok::Op(ch));
            i += 1;
        } else if ch == '"' {
            let mut v = String::new();
            i += 1;
            while i < c.len() && c[i] != '"' {
                if c[i] == '\\' && i + 1 < c.len() {
                    i += 1;
                }
                v.push(c[i]);
                i += 1;
            }
            if i >= c.len() {
                return Err("a string that does not end".into());
            }
            i += 1;
            out.push(Tok::Str(v));
        } else if ch == '\'' || ch == '?' {
            let start = i + 1;
            i += 1;
            while i < c.len() && ident(c[i]) {
                i += 1;
            }
            let name: String = c[start..i].iter().collect();
            if name.is_empty() {
                return Err(format!("{ch} without a name"));
            }
            out.push(if ch == '\'' { Tok::Sym(name) } else { Tok::Key(name) });
        } else if ch.is_ascii_digit() || (ch == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let start = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            if i < c.len() && (c[i] == 'e' || c[i] == 'E') {
                let mut j = i + 1;
                if j < c.len() && (c[j] == '+' || c[j] == '-') {
                    j += 1;
                }
                if j < c.len() && c[j].is_ascii_digit() {
                    i = j;
                    while i < c.len() && c[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            // a scale factor, as in 2p or 10M
            if i < c.len() && "TGMKkmunpfa".contains(c[i]) && !c.get(i + 1).is_some_and(|d| ident(*d)) {
                i += 1;
            }
            let text: String = c[start..i].iter().collect();
            let v = crate::maestro::number(&text).ok_or(format!("not a number: {text}"))?;
            out.push(Tok::Num(v));
        } else if ident(ch) {
            let start = i;
            while i < c.len() && ident(c[i]) {
                i += 1;
            }
            out.push(Tok::Name(c[start..i].iter().collect()));
        } else {
            return Err(format!("a character the calculator syntax here does not have: {ch}"));
        }
    }
    Ok(out)
}

struct P {
    t: Vec<Tok>,
    i: usize,
}

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }

    fn expr(&mut self) -> Result<E, String> {
        let mut e = self.term()?;
        while let Some(Tok::Op(op @ ('+' | '-'))) = self.peek().cloned() {
            self.i += 1;
            e = E::Bin(op, Box::new(e), Box::new(self.term()?));
        }
        Ok(e)
    }

    fn term(&mut self) -> Result<E, String> {
        let mut e = self.unary()?;
        while let Some(Tok::Op(op @ ('*' | '/'))) = self.peek().cloned() {
            self.i += 1;
            e = E::Bin(op, Box::new(e), Box::new(self.unary()?));
        }
        Ok(e)
    }

    fn unary(&mut self) -> Result<E, String> {
        if self.peek() == Some(&Tok::Op('-')) {
            self.i += 1;
            return Ok(E::Neg(Box::new(self.unary()?)));
        }
        let base = self.primary()?;
        if self.peek() == Some(&Tok::Pow) {
            self.i += 1;
            return Ok(E::Pow(Box::new(base), Box::new(self.unary()?)));
        }
        Ok(base)
    }

    fn primary(&mut self) -> Result<E, String> {
        let t = self.peek().cloned().ok_or("an expression that ends too early")?;
        self.i += 1;
        Ok(match t {
            Tok::Num(v) => E::Num(v),
            Tok::Str(s) => E::Str(s),
            Tok::Sym(s) => E::Sym(s),
            Tok::Open => {
                let e = self.expr()?;
                if self.peek() != Some(&Tok::Close) {
                    return Err("a ( without )".into());
                }
                self.i += 1;
                e
            }
            Tok::Name(n) if self.peek() == Some(&Tok::Open) => {
                self.i += 1;
                let mut args = Vec::new();
                loop {
                    match self.peek().cloned() {
                        Some(Tok::Close) => {
                            self.i += 1;
                            break;
                        }
                        Some(Tok::Key(k)) => {
                            self.i += 1;
                            args.push(Arg::Key(k, self.expr()?));
                        }
                        Some(_) => args.push(Arg::Pos(self.expr()?)),
                        None => return Err(format!("{n}( without )")),
                    }
                }
                E::Call(n, args)
            }
            Tok::Name(n) => E::Name(n),
            other => return Err(format!("unexpected {other:?}")),
        })
    }
}

/// Parse an expression of the calculator.
pub fn parse(s: &str) -> Result<E, String> {
    let mut p = P { t: lex(s)?, i: 0 };
    let e = p.expr()?;
    if p.i != p.t.len() {
        return Err(format!("unexpected {:?} after the expression", p.t[p.i]));
    }
    Ok(e)
}

/// The functions translated: the calculator's name, the runtime's name, whether it reads the
/// results (and takes them first), and the analysis it reads when it always reads one.
///
/// Not checked against the calculator, as no simulation was run (`tb/analyze_runtime.py` says
/// what it assumes): `db` (taken as dB20), `stddev`, `delayMeasure`, `value` with `?period`,
/// and reading `VDC`, `IDC` (the DC operating point) and `vfreq`, `ifreq` from the results.
pub const FUNCTIONS: [(&str, &str, bool, Option<&str>); 37] = [
    ("sqrt", "sqrt", false, None),
    ("abs", "abs_", false, None),
    ("mag", "mag", false, None),
    ("dB20", "dB20", false, None),
    ("dB10", "dB10", false, None),
    ("exp", "exp", false, None),
    ("log10", "log10", false, None),
    ("int", "int_", false, None),
    ("clip", "clip", false, None),
    ("integ", "integ", false, None),
    ("iinteg", "integ", false, None),
    ("average", "average", false, None),
    ("ymax", "ymax", false, None),
    ("ymin", "ymin", false, None),
    ("peakToPeak", "peakToPeak", false, None),
    ("value", "value", false, None),
    ("cross", "cross", false, None),
    ("vtime", "vtime", true, Some("pss")),
    ("itime", "itime", true, Some("pss")),
    ("VT", "VT", true, Some("tran")),
    ("IT", "IT", true, Some("tran")),
    ("v", "VT", true, Some("tran")),
    ("i", "IT", true, Some("tran")),
    ("getData", "getData", true, None),
    ("rfInputNoise", "rfInputNoise", true, Some("pnoise")),
    ("rfOutputNoise", "rfOutputNoise", true, Some("pnoise")),
    ("max", "max", false, None),
    ("min", "min", false, None),
    ("VAR", "VAR", true, None),
    ("pow", "pow_", false, None),
    ("db", "dB20", false, None),
    ("stddev", "stddev", false, None),
    ("delayMeasure", "delayMeasure", false, None),
    ("vfreq", "vfreq", true, None),
    ("ifreq", "ifreq", true, None),
    ("VDC", "VDC", true, Some("dc")),
    ("IDC", "IDC", true, Some("dc")),
];

/// The keywords translated, beyond `?result` and `?interpolate`, by function: the calculator's
/// name and the runtime's.
const KEYWORDS: [(&str, &str, &str); 9] = [
    ("value", "extrapolate", "extrapolate"),
    ("value", "period", "period"),
    ("value", "xName", "xname"),
    ("delayMeasure", "edge1", "edge1"),
    ("delayMeasure", "nth1", "nth1"),
    ("delayMeasure", "value1", "value1"),
    ("delayMeasure", "edge2", "edge2"),
    ("delayMeasure", "nth2", "nth2"),
    ("delayMeasure", "value2", "value2"),
];

/// Functions whose first argument is the analysis, a symbol: `vtime('pss "/OUT")`.
fn takes_analysis(name: &str) -> bool {
    matches!(name, "vtime" | "itime" | "vfreq" | "ifreq")
}

/// What translating an expression gives: the Python expression (with `R` the results), the
/// signals it reads and the analyses it needs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Python {
    pub code: String,
    pub signals: BTreeSet<String>,
    pub analyses: BTreeSet<String>,
}

fn py_num(v: f64) -> String {
    let s = format!("{v:?}");
    if s.contains('e') || s.contains('.') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{s}.0")
    }
}

fn py_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn emit(e: &E, out: &mut Python) -> Result<String, String> {
    Ok(match e {
        E::Num(v) => py_num(*v),
        E::Str(s) => py_str(s),
        E::Sym(s) => py_str(s),
        E::Name(n) if n == "nil" => "None".into(),
        E::Name(n) if n == "t" => "True".into(),
        E::Name(n) => return Err(format!("the name {n} (a design variable?) is not translated")),
        E::Neg(a) => format!("(-{})", emit(a, out)?),
        E::Pow(a, b) => format!("({} ** {})", emit(a, out)?, emit(b, out)?),
        E::Bin(op, a, b) => format!("({} {op} {})", emit(a, out)?, emit(b, out)?),
        E::Call(name, args) => {
            let Some((_, py, reads, analysis)) = FUNCTIONS.iter().find(|f| f.0 == name) else {
                return Err(format!("the function {name} is not translated"));
            };
            let mut parts: Vec<String> = Vec::new();
            if *reads {
                parts.push("R".into());
            }
            let mut result = None;
            for (i, a) in args.iter().enumerate() {
                match a {
                    Arg::Pos(x) => {
                        // the signal of a function that reads results
                        if *reads {
                            if let E::Str(s) = x {
                                if s.starts_with('/') {
                                    out.signals.insert(s.clone());
                                }
                            }
                            if i == 0 && takes_analysis(name) && matches!(x, E::Sym(_)) {
                                if let E::Sym(s) = x {
                                    out.analyses.insert(s.clone());
                                }
                            }
                        }
                        parts.push(emit(x, out)?);
                    }
                    Arg::Key(k, x) => {
                        let key = match k.as_str() {
                            "result" => "result",
                            "interpolate" => "interpolate",
                            other => match KEYWORDS.iter().find(|(f, kw, _)| f == name && *kw == other) {
                                Some((_, _, py)) => py,
                                None => return Err(format!("the keyword ?{other} of {name} is not translated")),
                            },
                        };
                        if key == "result" {
                            if let E::Str(s) = x {
                                result = Some(s.clone());
                            }
                        }
                        parts.push(format!("{key}={}", emit(x, out)?));
                    }
                }
            }
            if *reads && name != "VAR" {
                match (result, analysis) {
                    (Some(r), _) => {
                        out.analyses.insert(r);
                    }
                    (None, Some(a)) if !takes_analysis(name) => {
                        out.analyses.insert(a.to_string());
                    }
                    (None, None) if !takes_analysis(name) => {
                        out.analyses.insert("tran".into());
                    }
                    _ => {}
                }
            }
            format!("{py}({})", parts.join(", "))
        }
    })
}

/// Translate an expression into Python.
pub fn to_python(expression: &str) -> Result<Python, String> {
    let e = parse(expression)?;
    let mut out = Python::default();
    out.code = emit(&e, &mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_calculator_outputs() {
        let p = to_python("sqrt(integ(rfInputNoise(\"V**2/Hz\" ?result \"pnoise\") 10000000 2.5e+09 \" \"))").unwrap();
        assert_eq!(
            p.code,
            "sqrt(integ(rfInputNoise(R, \"V**2/Hz\", result=\"pnoise\"), 10000000.0, 2500000000.0, \" \"))"
        );
        assert_eq!(p.analyses.iter().collect::<Vec<_>>(), ["pnoise"]);
        let p =
            to_python("cross((vtime('pss \"/OUTP\") + vtime('pss \"/OUTN\")) 0.45 1 \"rising\" nil nil nil)").unwrap();
        assert_eq!(
            p.code,
            "cross((vtime(R, \"pss\", \"/OUTP\") + vtime(R, \"pss\", \"/OUTN\")), 0.45, 1.0, \"rising\", None, None, None)"
        );
        assert_eq!(p.signals.iter().collect::<Vec<_>>(), ["/OUTN", "/OUTP"]);
        assert_eq!(p.analyses.iter().collect::<Vec<_>>(), ["pss"]);
        let p = to_python("average(int((value(VT(\"/OUTP\") 2e-10) + 0.45)))").unwrap();
        assert_eq!(p.analyses.iter().collect::<Vec<_>>(), ["tran"]);
        let p = to_python(
            "(average(average(clip(getData(\"/V1/PLUS\" ?result \"tran\") 1e-10 3e-10 ?interpolate nil))) * 2e-10)",
        )
        .unwrap();
        assert!(p.code.contains("interpolate=None"));
        // value at a time with ?extrapolate; the keyword only for value
        let p = to_python("value(VT(\"/DOUT\") 2.2e-05 ?extrapolate nil)").unwrap();
        assert_eq!(p.code, "value(VT(R, \"/DOUT\"), 2.2e-5, extrapolate=None)");
        assert!(to_python("ymax(VT(\"/OUT\") ?extrapolate t)").unwrap_err().contains("?extrapolate of ymax"));
    }

    #[test]
    fn translates_additional_calculator_functions() {
        let p = to_python("stddev(value(v(\"/VOUT\" ?result \"tran\") 1.4e-07 ?period 1.5e-07 ?xName \"time\")) / 0.7")
            .unwrap();
        assert_eq!(
            p.code,
            "(stddev(value(VT(R, \"/VOUT\", result=\"tran\"), 1.4e-7, period=1.5e-7, xname=\"time\")) / 0.7)"
        );
        assert_eq!(p.analyses.iter().collect::<Vec<_>>(), ["tran"]);
        let p =
            to_python("value(VT(\"/DOUT\") 1e-09 ?period 1.25e-09 ?xName \"cycle\" ?extrapolate nil) + 0.5").unwrap();
        assert!(p.code.contains("period=1.25e-9, xname=\"cycle\", extrapolate=None"), "{}", p.code);
        let p = to_python("((VDC(\"/A\") - VDC(\"/B\")) / (IDC(\"/V0/PLUS\") - IDC(\"/V1/PLUS\"))) * 2").unwrap();
        assert_eq!(
            p.code,
            "(((VDC(R, \"/A\") - VDC(R, \"/B\")) / (IDC(R, \"/V0/PLUS\") - IDC(R, \"/V1/PLUS\"))) * 2.0)"
        );
        assert_eq!(p.analyses.iter().collect::<Vec<_>>(), ["dc"]);
        assert_eq!(p.signals.len(), 4);
        let p = to_python("db(vfreq('ac \"/VN\"))").unwrap();
        assert_eq!(p.code, "dB20(vfreq(R, \"ac\", \"/VN\"))");
        assert_eq!(p.analyses.iter().collect::<Vec<_>>(), ["ac"], "the analysis of vfreq, not tran");
        let p = to_python("pow(integ(pow(clip(getData(\"out\" ?result \"pnoise\") 1000 50000000) 2)) 0.5)").unwrap();
        assert_eq!(
            p.code,
            "pow_(integ(pow_(clip(getData(R, \"out\", result=\"pnoise\"), 1000.0, 50000000.0), 2.0)), 0.5)"
        );
        let p = to_python(
            "delayMeasure(VT(\"/CLK\") VT(\"/DONE\") ?edge1 \"rising\" ?nth1 20 ?value1 0.9 ?edge2 \"rising\" ?nth2 20 ?value2 0.9)",
        )
        .unwrap();
        assert_eq!(
            p.code,
            "delayMeasure(VT(R, \"/CLK\"), VT(R, \"/DONE\"), edge1=\"rising\", nth1=20.0, value1=0.9, edge2=\"rising\", nth2=20.0, value2=0.9)"
        );
        // keywords of delayMeasure that are not read
        assert!(to_python("delayMeasure(VT(\"/A\") VT(\"/B\") ?td1 1n)").unwrap_err().contains("?td1"));
        assert_eq!(to_python("x * 2p").unwrap_err(), "the name x (a design variable?) is not translated");
        assert!(to_python("bandwidth(VF(\"/OUT\") 3 \"low\")").unwrap_err().contains("bandwidth"));
        assert_eq!(to_python("-2p * 3").unwrap().code, "((-2e-12) * 3.0)");
        let p = to_python("-(integ(itime('pss \"/V1/PLUS\") 0 2e-10 \" \") * VAR(\"VDD\"))").unwrap();
        assert_eq!(p.code, "(-(integ(itime(R, \"pss\", \"/V1/PLUS\"), 0.0, 2e-10, \" \") * VAR(R, \"VDD\")))");
        assert_eq!(p.analyses.iter().collect::<Vec<_>>(), ["pss"], "VAR reads the conditions, not an analysis");
    }
}
