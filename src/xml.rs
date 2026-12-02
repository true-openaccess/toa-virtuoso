//! A small reader of the XML that Virtuoso writes for ADE setups (`maestro.sdb`, `active.state`):
//! elements, attributes in double quotes, text and the five predefined entities. Enough for
//! these files, not a general XML parser.

/// An element: its name, attributes, the text directly in it (trimmed, children's text not
/// included) and its children.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct El {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<El>,
}

impl El {
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }

    /// The first child of that name.
    pub fn child(&self, name: &str) -> Option<&El> {
        self.children.iter().find(|c| c.name == name)
    }

    /// Every child of that name.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a El> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// The first child of that name whose attribute `Name` is `n` (the form of `active.state`).
    pub fn named(&self, name: &str, n: &str) -> Option<&El> {
        self.children.iter().find(|c| c.name == name && c.attr("Name") == Some(n))
    }

    /// The first element of that name and `Name` attribute at any depth below this one.
    pub fn find_named(&self, name: &str, n: &str) -> Option<&El> {
        for c in &self.children {
            if c.name == name && c.attr("Name") == Some(n) {
                return Some(c);
            }
            if let Some(f) = c.find_named(name, n) {
                return Some(f);
            }
        }
        None
    }

    /// The text of `<child>` or, in `maestro.sdb`, of `<child><value>…</value></child>`.
    pub fn value_of(&self, child: &str) -> Option<String> {
        let c = self.child(child)?;
        Some(match c.child("value") {
            Some(v) => v.text.clone(),
            None => c.text.clone(),
        })
    }
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(j) = rest.find(';') else { break };
        let ent = &rest[1..j];
        let rep = match ent {
            "quot" => Some('"'),
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match rep {
            Some(c) => {
                out.push(c);
                rest = &rest[j + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Parse a document into its root element.
pub fn parse(text: &str) -> Result<El, String> {
    let b = text.as_bytes();
    let mut i = 0;
    let mut stack: Vec<El> = vec![El::default()];
    let mut texts: Vec<String> = vec![String::new()];
    while i < b.len() {
        if b[i] != b'<' {
            let j = text[i..].find('<').map_or(b.len(), |k| i + k);
            texts.last_mut().unwrap().push_str(&text[i..j]);
            i = j;
            continue;
        }
        if text[i..].starts_with("<?") {
            i = text[i..].find("?>").map(|k| i + k + 2).ok_or("an unclosed <?")?;
            continue;
        }
        if text[i..].starts_with("<!--") {
            i = text[i..].find("-->").map(|k| i + k + 3).ok_or("an unclosed comment")?;
            continue;
        }
        if text[i..].starts_with("<![CDATA[") {
            let k = text[i..].find("]]>").ok_or("an unclosed CDATA")?;
            texts.last_mut().unwrap().push_str(&text[i + 9..i + k]);
            i += k + 3;
            continue;
        }
        let close = text[i..].find('>').map(|k| i + k).ok_or("an unclosed tag")?;
        let tag = &text[i + 1..close];
        i = close + 1;
        if let Some(name) = tag.strip_prefix('/') {
            let mut el = stack.pop().ok_or("a closing tag without an opening one")?;
            if el.name != name.trim() {
                return Err(format!("</{}> closes <{}>", name.trim(), el.name));
            }
            el.text = unescape(texts.pop().unwrap_or_default().trim());
            if stack.is_empty() {
                return Err("a closing tag without an opening one".into());
            }
            stack.last_mut().unwrap().children.push(el);
            continue;
        }
        let (tag, empty) = match tag.strip_suffix('/') {
            Some(t) => (t, true),
            None => (tag, false),
        };
        let name_end = tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len());
        let mut el = El { name: tag[..name_end].to_string(), ..El::default() };
        let mut rest = &tag[name_end..];
        loop {
            rest = rest.trim_start();
            if rest.is_empty() {
                break;
            }
            let eq = rest.find('=').ok_or(format!("an attribute without a value in <{}>", el.name))?;
            let key = rest[..eq].trim().to_string();
            let after = rest[eq + 1..].trim_start();
            let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'').ok_or("an unquoted attribute")?;
            let end = after[1..].find(quote).ok_or("an unclosed attribute")? + 1;
            el.attrs.push((key, unescape(&after[1..end])));
            rest = &after[end + 1..];
        }
        if empty {
            stack.last_mut().unwrap().children.push(el);
        } else {
            stack.push(el);
            texts.push(String::new());
        }
    }
    if stack.len() != 1 {
        return Err(format!("<{}> is not closed", stack.last().map(|e| e.name.as_str()).unwrap_or("")));
    }
    let mut root = stack.pop().unwrap();
    match root.children.len() {
        1 => Ok(root.children.remove(0)),
        _ => Err("a document without exactly one root element".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_mixed_content_and_attributes() {
        let d = parse(
            "<?xml version=\"1.0\"?>\n<setupdb version=\"6\">maestro\n <tests><test enabled=\"1\">T1\n  <tool>ADE</tool>\n <option>cell\n <value>c&amp;d</value></option></test></tests>\n <x Name=\"&quot;1&quot;\"/></setupdb>",
        )
        .unwrap();
        assert_eq!(d.name, "setupdb");
        assert_eq!(d.text, "maestro");
        assert_eq!(d.attr("version"), Some("6"));
        let t = d.child("tests").unwrap().child("test").unwrap();
        assert_eq!(t.text, "T1");
        assert_eq!(t.value_of("tool").as_deref(), Some("ADE"));
        assert_eq!(t.value_of("option").as_deref(), Some("c&d"));
        assert_eq!(d.named("x", "\"1\"").map(|e| e.name.as_str()), Some("x"));
        assert!(parse("<a><b></a>").is_err());
    }
}
