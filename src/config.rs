//! The two files a user may give: the names file and the device table. Both are read with the
//! manifest reader of `toa-core`, so they keep the YAML subset of TOA (3.2.3).
//!
//! ```yaml
//! # names file
//! cells:
//!   MYLIB/amp_core: {name: amp-core, title: "Operational amplifier core"}
//!
//! # device table
//! devices:
//! - {model: "nmos*", terminals: [d, g, s, b], type: nmos}
//! ```

use std::collections::BTreeMap;
use std::path::Path;

use toa_core::manifest::{self, Node, Value};

use crate::names::rnl_quote;

/// What the names file says of one cell.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CellNames {
    pub name: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
}

/// One line of the device table.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    /// A model name; `*` stands for any run of characters, `?` for one.
    pub model: String,
    pub terminals: Vec<String>,
    pub kind: Option<String>,
}

impl Device {
    /// The `@DEVICE` statement of RNL 0.4.
    pub fn statement(&self) -> String {
        let terminals: Vec<String> = self.terminals.iter().map(|t| rnl_quote(t)).collect();
        let mut s = format!("@DEVICE(model={}, terminals=[{}]", rnl_quote(&self.model), terminals.join(", "));
        if let Some(k) = &self.kind {
            s.push_str(&format!(", type={}", rnl_quote(k)));
        }
        s.push(')');
        s
    }

    pub fn matches(&self, model: &str) -> bool {
        glob(self.model.as_bytes(), model.as_bytes())
    }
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

fn read(path: &Path) -> Result<Node, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    manifest::parse(&bytes).map_err(|p| {
        let msgs: Vec<String> = p.iter().map(|p| p.to_string()).collect();
        format!("{}: {}", path.display(), msgs.join("; "))
    })
}

fn string(n: &Node, what: &str) -> Result<String, String> {
    n.as_str().map(String::from).ok_or_else(|| format!("{what} must be a string"))
}

/// Read a names file: `cells`, a mapping from `LIBRARY/CELL` to `name`, `title`, `description`.
pub fn names(path: &Path) -> Result<BTreeMap<String, CellNames>, String> {
    let top = read(path)?;
    let mut out = BTreeMap::new();
    let Some(cells) = top.get("cells") else {
        return Ok(out);
    };
    let Some(map) = cells.as_map() else {
        return Err(format!("{}: cells must be a mapping", path.display()));
    };
    for (k, v) in map {
        if !k.text.contains('/') {
            return Err(format!("{}: '{}' is not LIBRARY/CELL", path.display(), k.text));
        }
        let mut c = CellNames::default();
        for (field, slot) in [("name", &mut c.name), ("title", &mut c.title), ("description", &mut c.description)] {
            if let Some(n) = v.get(field) {
                *slot = Some(string(n, &format!("{}: {}.{field}", path.display(), k.text))?);
            }
        }
        out.insert(k.text.clone(), c);
    }
    Ok(out)
}

/// The libraries not exported a configuration lists: `skip-libs`, a list of library names. Both
/// the device table of `convert` and the configuration of `maestro` may have it.
pub fn skip_libs(path: &Path) -> Result<Vec<String>, String> {
    let top = read(path)?;
    let Some(n) = top.get("skip-libs") else { return Ok(Vec::new()) };
    let Some(list) = n.as_seq() else {
        return Err(format!("{}: skip-libs must be a list of library names", path.display()));
    };
    list.iter().map(|l| string(l, &format!("{}: skip-libs", path.display()))).collect()
}

/// Read a device table: `devices`, a list of `{model, terminals, type}`.
pub fn devices(path: &Path) -> Result<Vec<Device>, String> {
    let top = read(path)?;
    let Some(list) = top.get("devices").and_then(Node::as_seq) else {
        return Err(format!("{}: devices must be a list", path.display()));
    };
    let mut out = Vec::new();
    for (i, d) in list.iter().enumerate() {
        let at = format!("{}: devices[{i}]", path.display());
        let model = string(d.get("model").ok_or(format!("{at}: no model"))?, &format!("{at}.model"))?;
        let terminals = match d.get("terminals").map(|t| &t.value) {
            Some(Value::Seq(items)) => {
                items.iter().map(|t| string(t, &format!("{at}.terminals"))).collect::<Result<Vec<_>, _>>()?
            }
            _ => return Err(format!("{at}: terminals must be a list")),
        };
        let kind = d.get("type").map(|t| string(t, &format!("{at}.type"))).transpose()?;
        out.push(Device { model, terminals, kind });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        let d = Device { model: "nmos*_demo".into(), terminals: vec!["d".into()], kind: Some("nmos".into()) };
        assert!(d.matches("nmos_lvt_demo") && d.matches("nmos_demo") && !d.matches("pmos_demo"));
        assert_eq!(d.statement(), "@DEVICE(model=\"nmos*_demo\", terminals=[\"d\"], type=\"nmos\")");
    }

    #[test]
    fn reads_both_files() {
        let dir = std::env::temp_dir().join(format!("toa-virtuoso-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let n = dir.join("names.yaml");
        std::fs::write(&n, "cells:\n  LIB/A_1: {name: a-one, title: \"First, A\"}\n").unwrap();
        let names = names(&n).unwrap();
        assert_eq!(names["LIB/A_1"].name.as_deref(), Some("a-one"));
        assert_eq!(names["LIB/A_1"].title.as_deref(), Some("First, A"));
        let d = dir.join("devices.yaml");
        std::fs::write(&d, "devices:\n- {model: \"nmos*\", terminals: [d, g, s, b], type: nmos}\n").unwrap();
        let devs = devices(&d).unwrap();
        assert_eq!(devs[0].terminals, ["d", "g", "s", "b"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
