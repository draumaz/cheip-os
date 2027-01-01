//! Clean HTML parser tailored to Hacker News comment and Ask HN markup.
use super::model::{extract_domain, parse_hn_item_id, LinkItem};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedHtml {
    pub text: String,
    pub code: String,
    pub links: Vec<LinkItem>,
}

/// Decodes common named, decimal (`&#123;`), and hex (`&#x27;`) HTML entities.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(rel) = s[i + 1..].find(';') {
                if rel > 0 && rel <= 12 {
                    let ent = &s[i + 1..i + 1 + rel];
                    if let Some(ch) = decode_entity(ent) {
                        out.push_str(&ch);
                        i += rel + 2;
                        continue;
                    }
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn decode_entity(ent: &str) -> Option<String> {
    let named = match ent {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "mdash" => "—",
        "ndash" => "–",
        "hellip" => "…",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        _ => "",
    };
    if !named.is_empty() {
        return Some(named.into());
    }
    if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
        let code = u32::from_str_radix(hex, 16).ok()?;
        return char::from_u32(code).map(|c| c.to_string());
    }
    if let Some(dec) = ent.strip_prefix('#') {
        let code = dec.parse::<u32>().ok()?;
        return char::from_u32(code).map(|c| c.to_string());
    }
    None
}

fn extract_href(attrs: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let idx = lower.find("href=")?;
    let rest = attrs[idx + 5..].trim_start();
    if let Some(q) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') {
        let inner = &rest[1..];
        let end = inner.find(q)?;
        Some(decode_entities(&inner[..end]))
    } else {
        let end = rest.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(rest.len());
        Some(decode_entities(&rest[..end]))
    }
}

fn compact_link_label(url: &str, text: &str) -> String {
    let cleaned = text.trim();
    if !cleaned.is_empty() && !cleaned.starts_with("http://") && !cleaned.starts_with("https://") {
        let mut s: String = cleaned.chars().take(36).collect();
        if cleaned.chars().count() > 36 {
            s.push('…');
        }
        return s;
    }
    if let Some(id) = parse_hn_item_id(url) {
        return format!("HN #{id}");
    }
    let dom = extract_domain(url);
    if !dom.is_empty() {
        return dom;
    }
    let mut s: String = url.chars().take(32).collect();
    if url.chars().count() > 32 {
        s.push('…');
    }
    s
}

/// Parses HN comment/story HTML into plain wrapped prose, optional monospace code,
/// and deduplicated clickable links.
pub fn parse_hn_html(raw: &str) -> ParsedHtml {
    if raw.is_empty() {
        return ParsedHtml::default();
    }
    let mut text = String::with_capacity(raw.len());
    let mut code = String::new();
    let mut links: Vec<LinkItem> = Vec::new();
    let mut in_pre = false;
    let mut in_code = false;
    let mut current_href: Option<String> = None;
    let mut current_link_text = String::new();
    let mut i = 0;

    let push_para_break = |buf: &mut String| {
        let trimmed_len = buf.trim_end_matches([' ', '\t']).len();
        buf.truncate(trimmed_len);
        if !buf.is_empty() && !buf.ends_with("\n\n") {
            if buf.ends_with('\n') {
                buf.push('\n');
            } else {
                buf.push_str("\n\n");
            }
        }
    };

    while i < raw.len() {
        let rest = &raw[i..];
        if let Some(lt) = rest.find('<') {
            if lt > 0 {
                let chunk = decode_entities(&rest[..lt]);
                if in_pre || (in_code && code_looks_block(&chunk)) {
                    code.push_str(&chunk);
                } else {
                    if current_href.is_some() {
                        current_link_text.push_str(&chunk);
                    } else {
                        text.push_str(&chunk);
                    }
                }
            }
            let tag_start = i + lt;
            let Some(gt_rel) = raw[tag_start..].find('>') else {
                let tail = decode_entities(&raw[tag_start..]);
                if in_pre {
                    code.push_str(&tail);
                } else {
                    text.push_str(&tail);
                }
                break;
            };
            let tag_body = raw[tag_start + 1..tag_start + gt_rel].trim();
            i = tag_start + gt_rel + 1;

            let lower = tag_body.to_ascii_lowercase();
            if lower == "p" || lower.starts_with("p ") {
                if !in_pre {
                    push_para_break(&mut text);
                }
            } else if lower == "/p" {
                if !in_pre {
                    push_para_break(&mut text);
                }
            } else if lower == "br" || lower == "br/" || lower == "br /" {
                if in_pre {
                    code.push('\n');
                } else if !text.ends_with('\n') {
                    text.push('\n');
                }
            } else if lower == "pre" || lower.starts_with("pre ") {
                in_pre = true;
                if !code.is_empty() && !code.ends_with('\n') {
                    code.push_str("\n\n");
                }
            } else if lower == "/pre" {
                in_pre = false;
                if !text.ends_with('\n') && !text.is_empty() {
                    text.push('\n');
                }
            } else if lower == "code" || lower.starts_with("code ") {
                in_code = true;
            } else if lower == "/code" {
                in_code = false;
            } else if lower.starts_with("a ") || lower == "a" {
                if !in_pre {
                    current_href = extract_href(tag_body);
                    current_link_text.clear();
                }
            } else if lower == "/a" {
                if let Some(url) = current_href.take() {
                    let display = compact_link_label(&url, &current_link_text);
                    text.push_str(&display);
                    if (url.starts_with("http://") || url.starts_with("https://"))
                        && !links.iter().any(|l| l.url == url)
                    {
                        links.push(LinkItem {
                            hn_id: parse_hn_item_id(&url),
                            label: display,
                            url,
                        });
                    }
                    current_link_text.clear();
                }
            } else if lower == "i" || lower == "/i" || lower == "em" || lower == "/em" {
                // Keep text readable without raw tags.
            } else if lower == "b" || lower == "/b" || lower == "strong" || lower == "/strong" {
                // Keep text readable without raw tags.
            } else if lower == "li" {
                push_para_break(&mut text);
                text.push_str("• ");
            }
        } else {
            let chunk = decode_entities(rest);
            if in_pre {
                code.push_str(&chunk);
            } else if current_href.is_some() {
                current_link_text.push_str(&chunk);
            } else {
                text.push_str(&chunk);
            }
            break;
        }
    }

    if let Some(url) = current_href.take() {
        let display = compact_link_label(&url, &current_link_text);
        text.push_str(&display);
        if (url.starts_with("http://") || url.starts_with("https://"))
            && !links.iter().any(|l| l.url == url)
        {
            links.push(LinkItem {
                hn_id: parse_hn_item_id(&url),
                label: display,
                url,
            });
        }
    }

    let cleaned_text = normalize_paragraphs(&text);
    let cleaned_code = code.trim_matches('\n').to_string();
    ParsedHtml { text: cleaned_text, code: cleaned_code, links }
}

fn code_looks_block(s: &str) -> bool {
    s.contains('\n')
}

fn normalize_paragraphs(s: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    let mut empty_run = 0usize;
    for raw_line in s.lines() {
        let line = raw_line.trim_end();
        if line.trim().is_empty() {
            if !lines.is_empty() && empty_run == 0 {
                lines.push("");
                empty_run = 1;
            }
        } else {
            lines.push(line);
            empty_run = 0;
        }
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

/// Converts HN HTML to a single flat plain-text string (for copying / previews).
pub fn plain_text(raw: &str) -> String {
    let p = parse_hn_html(raw);
    if p.code.is_empty() {
        p.text
    } else if p.text.is_empty() {
        p.code
    } else {
        format!("{}\n\n{}", p.text, p.code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_named_and_numeric_entities() {
        assert_eq!(
            decode_entities("Rock &amp; roll &#x27;26&#39; &mdash; &lt;fast&gt; &quot;ok&quot;"),
            "Rock & roll '26' — <fast> \"ok\""
        );
    }

    #[test]
    fn parses_paragraphs_code_and_links() {
        let html = r#"First &amp; second.<p>&gt; quoted line<p><pre><code>fn main() {
    println!("hi");
}</code></pre><p>See <a href="https://news.ycombinator.com/item?id=42000123" rel="nofollow">https:&#x2F;&#x2F;news.ycombinator.com&#x2F;item?id=42000123</a> and <a href="https://example.org/docs/guide">docs</a>."#;
        let p = parse_hn_html(html);
        assert!(p.text.contains("First & second."));
        assert!(p.text.contains("> quoted line"));
        assert!(p.text.contains("HN #42000123"));
        assert!(p.text.contains("docs"));
        assert_eq!(p.code, "fn main() {\n    println!(\"hi\");\n}");
        assert_eq!(p.links.len(), 2);
        assert_eq!(p.links[0].hn_id, Some(42000123));
        assert_eq!(p.links[1].url, "https://example.org/docs/guide");
        assert_eq!(p.links[1].label, "docs");
    }

    #[test]
    fn deduplicates_links_and_handles_empty() {
        assert_eq!(parse_hn_html(""), ParsedHtml::default());
        let html = r#"<a href="https://example.com">a</a> <a href="https://example.com">b</a>"#;
        let p = parse_hn_html(html);
        assert_eq!(p.links.len(), 1);
    }
}
