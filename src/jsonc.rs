use anyhow::Result;
use serde_json::Value;

/// JSON with comments and trailing commas, as VS Code accepts it.
pub(crate) fn parse_jsonc(data: &[u8]) -> Result<Value> {
    let text = String::from_utf8_lossy(data);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    Ok(serde_json::from_str(&strip_jsonc(text))?)
}

fn strip_jsonc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                out.push(ch);
                while let Some(ch) = chars.next() {
                    out.push(ch);
                    match ch {
                        '\\' => {
                            if let Some(escaped) = chars.next() {
                                out.push(escaped);
                            }
                        }
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '/' if chars.peek() == Some(&'/') => {
                for ch in chars.by_ref() {
                    if ch == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut previous = '\0';
                for ch in chars.by_ref() {
                    if previous == '*' && ch == '/' {
                        break;
                    }
                    previous = ch;
                }
                out.push(' ');
            }
            _ => out.push(ch),
        }
    }
    // Drop commas that only precede a closing bracket.
    let mut cleaned = String::with_capacity(out.len());
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in out.char_indices() {
        if in_string {
            cleaned.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
        } else if ch == ',' && out[index + 1..].trim_start().starts_with(['}', ']']) {
            continue;
        }
        cleaned.push(ch);
    }
    cleaned
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bom_comments_and_escaped_quotes_preserve_string_values() {
        let text = "\u{feff}{\"value\":\"\\\"//text\", /* block */}";
        assert_eq!(parse_jsonc(text.as_bytes()).unwrap()["value"], "\"//text");
        assert!(parse_jsonc(b"[1/* separate */2]").is_err());
    }
}
