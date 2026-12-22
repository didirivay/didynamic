#[derive(Debug, Clone)]
enum PropItem {
    Other(String),
    Entry {
        key: String,
        value: String,
        raw_original: Option<String>,
    },
}

#[derive(Debug, Clone, Default)]
pub struct JavaProps {
    items: Vec<PropItem>,
}

fn ends_with_odd_backslashes(s: &str) -> bool {
    let count = s.bytes().rev().take_while(|&b| b == b'\\').count();
    count % 2 == 1
}

fn unescape_java_prop(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut utf16_units: Vec<u16> = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            i += 1;
            match chars[i] {
                't' => utf16_units.push(b'\t' as u16),
                'n' => utf16_units.push(b'\n' as u16),
                'r' => utf16_units.push(b'\r' as u16),
                'f' => utf16_units.push(0x0C),
                '\\' => utf16_units.push(b'\\' as u16),
                'u' if i + 4 < chars.len() => {
                    let hex: String = chars[i + 1..=i + 4].iter().collect();
                    if let Ok(code) = u16::from_str_radix(&hex, 16) {
                        utf16_units.push(code);
                        i += 4;
                    } else {
                        utf16_units.push(chars[i] as u16);
                    }
                }
                other => {
                    let mut buf = [0u16; 2];
                    for u in other.encode_utf16(&mut buf) {
                        utf16_units.push(*u);
                    }
                }
            }
        } else {
            let mut buf = [0u16; 2];
            for u in chars[i].encode_utf16(&mut buf) {
                utf16_units.push(*u);
            }
        }
        i += 1;
    }
    String::from_utf16_lossy(&utf16_units)
}

fn escape_java_prop(s: &str, is_key: bool) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for (idx, ch) in s.chars().enumerate() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{000C}' => out.push_str("\\f"),
            '=' => out.push_str("\\="),
            ':' => out.push_str("\\:"),
            '#' => out.push_str("\\#"),
            '!' => out.push_str("\\!"),
            ' ' if is_key || idx == 0 => out.push_str("\\ "),
            c if ('\u{0020}'..='\u{007E}').contains(&c) => out.push(c),
            c => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{u:04X}"));
                }
            }
        }
    }
    out
}

fn parse_entry_line(logical: &str) -> Option<(String, String)> {
    let trimmed_start = logical.trim_start_matches([' ', '\t', '\u{000C}']);
    if trimmed_start.is_empty() || trimmed_start.starts_with('#') || trimmed_start.starts_with('!') {
        return None;
    }

    let chars: Vec<char> = trimmed_start.chars().collect();
    let mut key_end = chars.len();
    let mut val_start = chars.len();
    let mut escaped = false;

    for (idx, &c) in chars.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
            continue;
        }
        if c == '=' || c == ':' || c == ' ' || c == '\t' || c == '\u{000C}' {
            key_end = idx;
            let mut j = idx;
            while j < chars.len() && (chars[j] == ' ' || chars[j] == '\t' || chars[j] == '\u{000C}') {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '=' || chars[j] == ':') {
                j += 1;
                while j < chars.len()
                    && (chars[j] == ' ' || chars[j] == '\t' || chars[j] == '\u{000C}')
                {
                    j += 1;
                }
            }
            val_start = j;
            break;
        }
    }

    let raw_key: String = chars[..key_end].iter().collect();
    let raw_val: String = if val_start <= chars.len() {
        chars[val_start..].iter().collect()
    } else {
        String::new()
    };
    Some((unescape_java_prop(&raw_key), unescape_java_prop(&raw_val)))
}

impl JavaProps {
    pub fn parse(raw: &str) -> Self {
        let mut items = Vec::new();
        let physical_lines: Vec<&str> = raw
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .collect();

        // Drop single trailing empty line caused by final newline
        let total = if physical_lines.last() == Some(&"") {
            physical_lines.len().saturating_sub(1)
        } else {
            physical_lines.len()
        };

        let mut i = 0;
        while i < total {
            let first = physical_lines[i];
            let trimmed = first.trim_start_matches([' ', '\t', '\u{000C}']);
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
                items.push(PropItem::Other(first.to_string()));
                i += 1;
                continue;
            }

            let mut raw_block = first.to_string();
            let mut logical = first.to_string();
            while ends_with_odd_backslashes(&logical) && i + 1 < total {
                logical.pop(); // remove line-continuation backslash
                i += 1;
                let next_phys = physical_lines[i];
                raw_block.push_str("\r\n");
                raw_block.push_str(next_phys);
                logical.push_str(next_phys.trim_start_matches([' ', '\t', '\u{000C}']));
            }

            if let Some((key, value)) = parse_entry_line(&logical) {
                items.push(PropItem::Entry {
                    key,
                    value,
                    raw_original: Some(raw_block),
                });
            } else {
                items.push(PropItem::Other(raw_block));
            }
            i += 1;
        }

        Self { items }
    }

    pub fn get(&self, target_key: &str) -> Option<&str> {
        self.items.iter().rev().find_map(|item| match item {
            PropItem::Entry { key, value, .. } if key == target_key => Some(value.as_str()),
            _ => None,
        })
    }

    pub fn set(&mut self, target_key: &str, new_value: &str) {
        let mut updated_first = false;
        self.items.retain_mut(|item| match item {
            PropItem::Entry {
                key,
                value,
                raw_original,
            } if key == target_key => {
                if !updated_first {
                    *value = new_value.to_string();
                    *raw_original = None;
                    updated_first = true;
                    true
                } else {
                    false
                }
            }
            _ => true,
        });
        if !updated_first {
            self.items.push(PropItem::Entry {
                key: target_key.to_string(),
                value: new_value.to_string(),
                raw_original: None,
            });
        }
    }

    pub fn to_properties_string(&self) -> String {
        let mut out = String::new();
        for item in &self.items {
            match item {
                PropItem::Other(line) => {
                    out.push_str(line);
                    out.push_str("\r\n");
                }
                PropItem::Entry {
                    raw_original: Some(raw),
                    ..
                } => {
                    out.push_str(raw);
                    out.push_str("\r\n");
                }
                PropItem::Entry {
                    key,
                    value,
                    raw_original: None,
                } => {
                    out.push_str(&escape_java_prop(key, true));
                    out.push('=');
                    out.push_str(&escape_java_prop(value, false));
                    out.push_str("\r\n");
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_java_props_roundtrips_cookies_and_unicode() {
        let original = "#Metrolist desktop settings\r\n\
innerTubeCookie=SAPISID\\=abc/123\\:xyz; __Secure-3PAPISID\\=qwe+rty\\=\\=\r\n\
accountName=Didi \\u2014 Musik \\uD83C\\uDFB5\r\n\
playerConfig=https\\://example.com/a\\:b?x\\=1\\#top\r\n";

        let mut props = JavaProps::parse(original);
        assert_eq!(
            props.get("innerTubeCookie"),
            Some("SAPISID=abc/123:xyz; __Secure-3PAPISID=qwe+rty==")
        );
        assert_eq!(props.get("accountName"), Some("Didi \u{2014} Musik \u{1F3B5}"));
        assert_eq!(
            props.get("playerConfig"),
            Some("https://example.com/a:b?x=1#top")
        );

        props.set("remoteApiEnabled", "true");
        props.set(
            "remoteApiClients",
            r#"[{"id":"0123456789abcdef","name":"Dynamic Island","tokenHash":"deadbeef","createdAt":1700000000000}]"#,
        );

        let serialized = props.to_properties_string();
        assert!(serialized.contains(
            "innerTubeCookie=SAPISID\\=abc/123\\:xyz; __Secure-3PAPISID\\=qwe+rty\\=\\="
        ));

        let reparsed = JavaProps::parse(&serialized);
        assert_eq!(
            reparsed.get("innerTubeCookie"),
            Some("SAPISID=abc/123:xyz; __Secure-3PAPISID=qwe+rty==")
        );
        assert_eq!(reparsed.get("accountName"), Some("Didi \u{2014} Musik \u{1F3B5}"));
        assert_eq!(reparsed.get("remoteApiEnabled"), Some("true"));
        assert_eq!(
            reparsed.get("remoteApiClients"),
            Some(r#"[{"id":"0123456789abcdef","name":"Dynamic Island","tokenHash":"deadbeef","createdAt":1700000000000}]"#)
        );
    }

    #[test]
    fn test_java_props_duplicate_keys_and_uppercase_backslash_u() {
        let raw = "remoteApiEnabled=false\r\ninstallDir=C:\\\\Uface\\\\Metrolist\r\nremoteApiEnabled=true\r\n";
        let mut props = JavaProps::parse(raw);
        // Capital \U followed by 4 hex digits is NOT a Java .properties unicode escape
        let raw_single_u = "winPath=C:\\Uface\\App\r\n";
        let p_u = JavaProps::parse(raw_single_u);
        assert_eq!(p_u.get("winPath"), Some("C:UfaceApp"));

        assert_eq!(props.get("installDir"), Some("C:\\Uface\\Metrolist"));
        assert_eq!(props.get("remoteApiEnabled"), Some("true"));

        props.set("remoteApiEnabled", "false");
        let reparsed = JavaProps::parse(&props.to_properties_string());
        assert_eq!(reparsed.get("remoteApiEnabled"), Some("false"));
    }
}
