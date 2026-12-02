//! Reading an export of rnl-virtuoso: `export-report.json` of a cell export or
//! `library-report.json` of a library export, and the files it names.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// The oldest rnl-virtuoso that writes RNL 0.4.
pub const OLDEST: (u32, u32, u32) = (0, 10, 0);

/// One subcircuit definition of the export: a cell and its file.
#[derive(Debug, Clone, PartialEq)]
pub struct Definition {
    pub library: String,
    pub cell: String,
    pub subcircuit: String,
    /// The name as the netlist writes it (`amp\-core` for `amp-core`), from rnl-virtuoso
    /// 0.11.0 on.
    pub netlist_name: Option<String>,
    /// Relative to the export directory, with `/`.
    pub file: String,
}

/// How an export treats the cell an instance draws (rnl-virtuoso 0.11.0 on, `masters`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Its subcircuit is in the export.
    Exported,
    /// Another library's cell that the export leaves out (the external-cell option off).
    External,
    /// Left out because the export has no subcircuits, or only the current level.
    Omitted,
    /// A cell of a library the export skips.
    Skipped,
    /// No subcircuit of its own in the netlist: a device, a model or a Verilog-A module.
    Primitive,
}

impl Kind {
    fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "exported" => Kind::Exported,
            "external" => Kind::External,
            "omitted" => Kind::Omitted,
            "skipped" => Kind::Skipped,
            "primitive" => Kind::Primitive,
            _ => return None,
        })
    }
}

/// The instances of one cell and view, as the report groups them.
#[derive(Debug, Clone, PartialEq)]
pub struct Master {
    pub library: String,
    pub cell: String,
    pub view: String,
    pub kind: Kind,
    /// Each spelling the netlist uses for it.
    pub netlist_names: Vec<String>,
    pub instances: usize,
    /// No symbol library maps it.
    pub unmapped: bool,
}

/// A cell that rnl-virtuoso could not export.
#[derive(Debug, Clone, PartialEq)]
pub struct Failed {
    pub library: String,
    pub cell: String,
    pub stage: String,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// A cell export of rnl-virtuoso.
    Cell,
    /// A library export of rnl-virtuoso.
    Library,
    /// A directory of netlists with RNL 0.4 drawings, one subcircuit each, read without a report.
    Netlists,
}

/// What the report says.
#[derive(Debug, Clone)]
pub struct Export {
    pub dir: PathBuf,
    pub mode: Mode,
    /// The version of rnl-virtuoso.
    pub version: String,
    /// The source library.
    pub library: String,
    /// The cell exported, for a cell export.
    pub top: Option<String>,
    /// The view of that cell.
    pub view: Option<String>,
    pub schematic_views: Vec<String>,
    pub definitions: Vec<Definition>,
    /// `(library, cell)` of instances that no symbol library maps; for a cell export only.
    pub unmapped: Vec<(String, String)>,
    /// What the report says of the cells the instances draw (rnl-virtuoso 0.11.0 on).
    pub masters: Option<Vec<Master>>,
    /// The libraries the export skipped (`--skip-library`, 0.11.0 on).
    pub skipped_libraries: Vec<String>,
    /// Whether the netlists keep the netlister's line with the time it ran
    /// (`--generated-on-line`, 0.11.0 on); `None` for an older report, which keeps it.
    pub generated_on_line: Option<bool>,
    pub notes: Vec<String>,
    pub warnings: Vec<String>,
    pub failed: Vec<Failed>,
    /// Paths of the machine that exported, from the report: never to be copied into objects.
    pub local_paths: Vec<String>,
    /// The day the report was written, `YYYY-MM-DD` (UTC), from the file's time.
    pub date: Option<String>,
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(String::from)
}

/// `0.10.0` and the like.
pub fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut it = v.trim_start_matches('v').split(['.', '-', '+']);
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next().unwrap_or("0").parse().ok()?))
}

/// A day from seconds since 1970 (UTC), without a date library.
fn day(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

fn safe_relative(p: &str) -> bool {
    !p.is_empty()
        && !p.starts_with('/')
        && !p.contains('\\')
        && !p.contains(':')
        && p.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
}

/// Read the report of an export directory.
pub fn read(dir: &Path) -> Result<Export, String> {
    let (mode, file) = if dir.join("export-report.json").is_file() {
        (Mode::Cell, dir.join("export-report.json"))
    } else if dir.join("library-report.json").is_file() {
        (Mode::Library, dir.join("library-report.json"))
    } else {
        return Err(format!(
            "{}: no export-report.json or library-report.json; is it an export of rnl-virtuoso?",
            dir.display()
        ));
    };
    let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let r: Value = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    let version = text(&r, "version").ok_or(format!("{}: no version", file.display()))?;
    match parse_version(&version) {
        Some(v) if v >= OLDEST => {}
        _ => {
            return Err(format!(
                "{}: rnl-virtuoso {version} writes RNL 0.3; TOA needs RNL 0.4, from rnl-virtuoso {}.{}.{}",
                file.display(),
                OLDEST.0,
                OLDEST.1,
                OLDEST.2
            ))
        }
    }
    let format = text(&r, "format").unwrap_or_default();
    if format != "spectre" {
        return Err(format!("{}: the format is '{format}'; only Spectre exports are read", file.display()));
    }
    let (library, top, view) = match mode {
        Mode::Cell => {
            let s = r.get("source").ok_or(format!("{}: no source", file.display()))?;
            (text(s, "library").unwrap_or_default(), text(s, "cell"), text(s, "view"))
        }
        Mode::Library | Mode::Netlists => (text(&r, "library").unwrap_or_default(), None, None),
    };
    let mut definitions = Vec::new();
    for d in r.get("definitions").and_then(Value::as_array).into_iter().flatten() {
        let get = |k| text(d, k).ok_or(format!("{}: a definition without {k}", file.display()));
        let def = Definition {
            library: get("library")?,
            cell: get("cell")?,
            subcircuit: get("subcircuit")?,
            netlist_name: text(d, "netlist_name"),
            file: get("file")?,
        };
        if !safe_relative(&def.file) {
            return Err(format!(
                "{}: the file '{}' is not a relative path inside the export",
                file.display(),
                def.file
            ));
        }
        definitions.push(def);
    }
    if definitions.is_empty() {
        return Err(format!(
            "{}: no subcircuit definitions; was it exported with hierarchy and one file per cell?",
            file.display()
        ));
    }
    let unmapped = strings(r.get("unmapped_cells"))
        .into_iter()
        .filter_map(|s| s.split_once('/').map(|(l, c)| (l.to_string(), c.to_string())))
        .collect();
    let mut failed = Vec::new();
    for f in r.get("failed_cells").and_then(Value::as_array).into_iter().flatten() {
        failed.push(Failed {
            library: text(f, "library").unwrap_or_default(),
            cell: text(f, "cell").unwrap_or_default(),
            stage: text(f, "stage").unwrap_or_default(),
            reason: text(f, "reason").unwrap_or_default(),
        });
    }
    let masters = match r.get("masters") {
        None | Some(Value::Null) => None,
        Some(v) => Some(read_masters(v).map_err(|e| format!("{}: masters: {e}", file.display()))?),
    };
    let local_paths = ["output_directory", "work_directory"].iter().filter_map(|k| text(&r, k)).collect();
    let date = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| day(d.as_secs()));
    Ok(Export {
        dir: dir.to_path_buf(),
        mode,
        version,
        library,
        top,
        view,
        schematic_views: strings(r.get("schematic_views")),
        definitions,
        unmapped,
        masters,
        skipped_libraries: strings(r.get("skipped_libraries")),
        generated_on_line: r.get("generated_on_line").and_then(Value::as_bool),
        notes: strings(r.get("notes")),
        warnings: strings(r.get("warnings")),
        failed,
        local_paths,
        date,
    })
}

/// A directory of netlists, read without a report: every `*.scs` file directly in `dir` that
/// defines exactly one subcircuit is a cell of the library `source`. Files that define none,
/// such as a testbench or a list of includes, are left out and named in `notes`.
pub fn read_netlists(dir: &Path, source: &str) -> Result<Export, String> {
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".scs"))
        .collect();
    files.sort();
    let mut definitions = Vec::new();
    let mut notes = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(dir.join(&f)).map_err(|e| format!("{f}: {e}"))?;
        let net = crate::spectre::parse(&text).map_err(|e| format!("{f}: {e}"))?;
        match net.subckts.as_slice() {
            [] => notes.push(format!("{f} defines no subcircuit; left out")),
            [s] => definitions.push(Definition {
                library: source.to_string(),
                cell: s.name.clone(),
                subcircuit: s.name.clone(),
                netlist_name: None,
                file: f.clone(),
            }),
            _ => return Err(format!("{f} defines {} subcircuits; one per file is read", net.subckts.len())),
        }
    }
    if definitions.is_empty() {
        return Err(format!("{}: no netlist defines a subcircuit", dir.display()));
    }
    Ok(Export {
        dir: dir.to_path_buf(),
        mode: Mode::Netlists,
        version: String::new(),
        library: source.to_string(),
        top: None,
        view: None,
        schematic_views: Vec::new(),
        definitions,
        unmapped: Vec::new(),
        masters: None,
        skipped_libraries: Vec::new(),
        generated_on_line: None,
        notes,
        warnings: Vec::new(),
        failed: Vec::new(),
        local_paths: Vec::new(),
        date: None,
    })
}

/// `masters`: a list of `{library, cell, view, kind, netlist_names, instances, unmapped}`.
fn read_masters(v: &Value) -> Result<Vec<Master>, String> {
    let list = v.as_array().ok_or("not a list")?;
    let mut out = Vec::new();
    for m in list {
        let get = |k: &str| text(m, k).ok_or(format!("an entry without {k}"));
        let kind = get("kind")?;
        out.push(Master {
            library: get("library")?,
            cell: get("cell")?,
            view: text(m, "view").unwrap_or_default(),
            kind: Kind::parse(&kind)
                .ok_or(format!("the kind '{kind}' is none of exported, external, omitted, skipped, primitive"))?,
            netlist_names: strings(m.get("netlist_names")),
            instances: m.get("instances").and_then(Value::as_u64).unwrap_or(0) as usize,
            unmapped: m.get("unmapped").and_then(Value::as_bool).unwrap_or(false),
        });
    }
    Ok(out)
}

impl Export {
    /// How objects name where a definition came from: "the Virtuoso cell LIB/CELL", or "the
    /// subcircuit CELL of SOURCE" for netlists read without a report.
    pub fn about(&self, d: &Definition) -> String {
        match self.mode {
            Mode::Netlists => format!("the subcircuit {} of {}", d.cell, d.library),
            _ => format!("the Virtuoso cell {}/{}", d.library, d.cell),
        }
    }

    /// User and host names taken from the paths of the report, such as `someone` from
    /// `/home/someone/…`: words that must not appear in an object.
    pub fn local_words(&self) -> Vec<String> {
        let mut out = Vec::new();
        for p in &self.local_paths {
            let parts: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
            if let Some(i) = parts.iter().position(|s| *s == "home" || *s == "Users" || *s == "users") {
                if let Some(user) = parts.get(i + 1) {
                    out.push(user.to_string());
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// The view of a definition, when the report tells it.
    pub fn view_of(&self, d: &Definition) -> Option<String> {
        if self.top.as_deref() == Some(d.cell.as_str()) && self.library == d.library {
            return self.view.clone();
        }
        match self.schematic_views.as_slice() {
            [one] => Some(one.clone()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_days() {
        assert_eq!(parse_version("0.10.0"), Some((0, 10, 0)));
        assert!(parse_version("0.9.6").unwrap() < OLDEST);
        assert_eq!(day(0), "1970-01-01");
        assert_eq!(day(1_795_478_400), "2026-11-24");
    }

    #[test]
    fn paths() {
        assert!(safe_relative("shared/buf.scs"));
        assert!(!safe_relative("../x.scs") && !safe_relative("/x") && !safe_relative("a//b"));
    }
}
