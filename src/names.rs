//! Names: how Virtuoso names become TOA names, and the forms TOA 0.2 asks of names.
//!
//! One rule for every name the tool makes (the `module` of an interface, the tags of drafts): lower
//! case, every run of characters other than letters and digits becomes one `-`, and no `-` at
//! either end. Names of the source that TOA keeps as they are (subcircuits, ports) are only
//! checked.

/// The name made by the one rule: `AMP_CORE_V1` gives `amp-core-v1`.
pub fn mapped(source: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in source.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if gap && !out.is_empty() {
                out.push('-');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    out
}

fn lower_alnum(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// The `module` of an interface (12.2): `[a-z][a-z0-9]*(-[a-z0-9]+)*`.
pub fn is_module(s: &str) -> bool {
    let mut parts = s.split('-');
    let first = parts.next().unwrap_or("");
    first.as_bytes().first().is_some_and(|c| c.is_ascii_lowercase()) && lower_alnum(first) && parts.all(lower_alnum)
}

/// The module name made from a source name by the one rule.
pub fn module_name(source: &str) -> Result<String, String> {
    let n = mapped(source);
    if is_module(&n) {
        Ok(n)
    } else {
        Err(format!(
            "'{source}' gives the module name '{n}', which is not of the form [a-z][a-z0-9]*(-[a-z0-9]+)*; \
             give one in the names file"
        ))
    }
}

/// The name of a pin, a metric, a probe (12.2, 14.2): `[a-zA-Z][a-zA-Z0-9_]*`.
pub fn is_pin_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && b[0].is_ascii_alphabetic() && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

/// The name of a subcircuit, a socket, a key of `uses` (13.2): `[A-Za-z_][A-Za-z0-9_]*`.
pub fn is_subckt_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && (b[0].is_ascii_alphabetic() || b[0] == b'_')
        && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

/// The name of an option of a testbench (14.2): `[a-z][a-z0-9_]*`.
pub fn is_option_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b[0].is_ascii_lowercase()
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

/// A word such as `form` or `kind` (13.2, 16.2): `[a-z][a-z0-9_-]*`.
pub fn is_word(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b[0].is_ascii_lowercase()
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

/// The name of a config of a test plan (15.2): `[A-Za-z0-9][A-Za-z0-9_.-]*`.
pub fn is_config_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
}

/// A name of a probe or parameter made from a source name: every character other than letters,
/// digits and `_` becomes `_`, and a leading digit or `_` gets `n` in front.
pub fn identifier(source: &str) -> String {
    let mut s: String = source.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if !s.as_bytes().first().is_some_and(|c| c.is_ascii_alphabetic()) {
        s.insert(0, 'n');
    }
    s
}

/// A config name made from a source name: characters other than those allowed become `_`.
pub fn config_name(source: &str) -> String {
    let mut s: String = source
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') { c } else { '_' })
        .collect();
    if !s.as_bytes().first().is_some_and(|c| c.is_ascii_alphanumeric()) {
        s.insert(0, 'c');
    }
    s
}

/// The RNL package that holds the symbol of an interface: `<module>-sym` (12.3).
pub fn package_name(module: &str) -> String {
    format!("{module}-sym")
}

/// The `$` name of the symbol in that package, without the `$`: `AMP_CORE_V1_BLOCK`. The suffix
/// keeps it apart from the names of the standard series and of `eda-symbol`, which a block
/// named like `inverter` would otherwise hide.
pub fn symbol_name(module: &str) -> String {
    format!("{}_BLOCK", module.to_ascii_uppercase().replace('-', "_"))
}

/// The longest tag this tool makes. A draft name may be 64 characters (2.4), and
/// `<prefix>_draft-` takes 10 of them for the three-letter types; 40 keeps the names valid for
/// tools of 0.1 too, which allowed no more.
pub const MAX_TAG: usize = 40;

/// Draft tags (2.4) for names, in order: the name itself, cut to `MAX_TAG` characters when
/// longer, with a number added when two names meet.
pub fn tags(names: &[String]) -> Vec<String> {
    let mut used = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for n in names {
        let cut = |s: &str, len: usize| s[..s.len().min(len)].trim_end_matches('-').to_string();
        let mut tag = cut(n, MAX_TAG);
        let mut i = 2;
        while used.contains(&tag) {
            let suffix = format!("-{i}");
            tag = format!("{}{suffix}", cut(n, MAX_TAG - suffix.len()));
            i += 1;
        }
        used.insert(tag.clone());
        out.push(tag);
    }
    out
}

/// A prefix (2.1): a lower-case letter and 1 to 7 lower-case letters or digits.
pub fn is_prefix(s: &str) -> bool {
    let b = s.as_bytes();
    (2..=8).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// Whether a string is a draft name `<prefix>_draft-<tag>` (2.4): the tag one or more lower-case
/// letters, digits or hyphens, starting with a letter or digit, the whole at most 64 characters.
pub fn is_draft(s: &str) -> bool {
    let Some((p, rest)) = s.split_once('_') else { return false };
    let Some(tag) = rest.strip_prefix("draft-") else { return false };
    let b = tag.as_bytes();
    s.len() <= 64
        && is_prefix(p)
        && !b.is_empty()
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// Whether a string is an object name `<prefix>_<40 lower-case hex>` (2.1).
pub fn is_object(s: &str) -> bool {
    let Some((p, h)) = s.split_once('_') else { return false };
    is_prefix(p) && h.len() == 40 && h.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// Whether a string is an object name or a draft name.
pub fn is_named(s: &str) -> bool {
    is_object(s) || is_draft(s)
}

/// The prefix of an object or draft name.
pub fn prefix_of(s: &str) -> &str {
    s.split('_').next().unwrap_or("")
}

/// A string in RNL: double quotes, a quote written twice (as rnl-virtuoso writes them).
pub fn rnl_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_one_rule() {
        assert_eq!(mapped("AMP_CORE_V1"), "amp-core-v1");
        assert_eq!(mapped("SUB_BUF_unit"), "sub-buf-unit");
        assert_eq!(mapped("_exp__res_"), "exp-res");
        assert_eq!(module_name("IO_RING_V1").unwrap(), "io-ring-v1");
        assert!(module_name("2026_DEMO_AMP").is_err());
        assert!(module_name("___").is_err());
    }

    #[test]
    fn forms() {
        assert!(is_module("diff-amp") && is_module(&"a".repeat(80)));
        assert!(!is_module("DiffAmp") && !is_module("a--b") && !is_module("1a"));
        assert!(is_pin_name("LSB_5") && !is_pin_name("LSB<5>") && !is_pin_name("_a"));
        assert!(is_subckt_name("_x1") && !is_subckt_name("a-b"));
        assert!(is_option_name("temp") && !is_option_name("Temp"));
        assert!(is_config_name("VCM_0.3") && is_config_name("0ss") && !is_config_name("_a") && !is_config_name("a/b"));
        assert_eq!(identifier("stage.OUTP"), "stage_OUTP");
        assert_eq!(identifier("1x"), "n1x");
        assert_eq!(config_name("C_fast_0"), "C_fast_0");
        assert_eq!(config_name("a b"), "a_b");
        assert_eq!(symbol_name("amp-core-v1"), "AMP_CORE_V1_BLOCK");
    }

    #[test]
    fn tags_are_short_and_distinct() {
        let long = format!("{}-x", "a".repeat(MAX_TAG - 1));
        let t = tags(&[long.clone(), format!("{}-y", "a".repeat(MAX_TAG - 1)), "b".into()]);
        assert_eq!(t[0], "a".repeat(MAX_TAG - 1));
        assert_eq!(t[1], format!("{}-2", "a".repeat(MAX_TAG - 2)));
        assert_eq!(t[2], "b");
        assert!(t.iter().all(|t| toa_core::name::is_tag(t)));
        assert!(is_draft(&format!("tbn_draft-{}", t[1])));
        assert!(
            is_draft(&format!("tbn_draft-{}", "a".repeat(54))) && !is_draft(&format!("tbn_draft-{}", "a".repeat(55)))
        );
        assert!(is_object("ckt_0123456789abcdef0123456789abcdef01234567") && !is_object("ckt_0123"));
        assert!(!is_draft("ckt_draft-") && !is_draft("Ckt_draft-a") && !is_draft("ckt_draft--a"));
    }
}
