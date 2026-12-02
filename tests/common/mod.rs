//! Helpers the tests share: sealing with the real `toa`.

use std::path::{Path, PathBuf};

use toa_virtuoso::library;

/// The `toa` executable to seal with: `$TOA`, else `toa` found on `PATH`. Returns `None` when
/// neither is present; panics if `TOA_TEST_REQUIRE_TOA` is set and `toa` is missing.
pub fn toa_bin() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("TOA") {
        let path = PathBuf::from(p);
        assert!(path.is_file(), "TOA={} does not exist", path.display());
        return Some(path);
    }
    let name = if cfg!(windows) { "toa.exe" } else { "toa" };
    if let Some(paths) = std::env::var_os("PATH") {
        if let Some(found) = std::env::split_paths(&paths).map(|d| d.join(name)).find(|p| p.is_file()) {
            return Some(found);
        }
    }
    if std::env::var_os("TOA_TEST_REQUIRE_TOA").is_some_and(|v| !v.is_empty()) {
        panic!("TOA_TEST_REQUIRE_TOA is set, but no `toa` binary was found (set TOA or add `toa` to PATH)");
    }
    None
}

/// Seal a library with `toa seal ./` and compare, draft by draft, the readable name in the tool's
/// own file with the one `toa seal` wrote into the list beside the new object. Returns how many
/// were compared.
/// With `force`, checks of content let pass (`-f`): only for a made-up fixture whose content the
/// comparison does not care about.
pub fn sealed_labels_agree(toa: &Path, lib: &Path, force: bool) -> usize {
    let labels = library::labels(lib).unwrap();
    let mut args = vec!["--no-workspace", "--offline", "--json", "seal", "./"];
    if force {
        args.push("-f");
    }
    let out = std::process::Command::new(toa).args(&args).current_dir(lib).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "toa seal: {text}{}", String::from_utf8_lossy(&out.stderr));
    let mut n = 0;
    for line in text.lines() {
        let r: serde_json::Value = serde_json::from_str(line).unwrap();
        if r["kind"] != "sealed" || r["how"] != "new" {
            continue;
        }
        let (d, o) = (r["draft"].as_str().unwrap(), r["object"].as_str().unwrap());
        let list = std::fs::read_to_string(lib.join(format!("{o}.source.jsonl"))).unwrap();
        let first: serde_json::Value = serde_json::from_str(list.lines().nth(1).unwrap()).unwrap();
        // the drafts this tool wrote; a fixture's drafts copied in have no readable name of its
        let Some((ours, _)) = labels.get(d) else { continue };
        assert_eq!(Some(ours.as_str()), first["label"].as_str(), "{d} -> {o}");
        n += 1;
    }
    n
}
