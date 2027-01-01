//! Lightweight native Reader Mode extractor for external HN links.
use std::io::Read;

use scraper::{ElementRef, Html, Selector};

use super::model::{extract_domain, ReaderBlock, ReaderDoc};

const MAX_BODY_BYTES: usize = 1_500_000;
const MAX_BLOCKS: usize = 250;

pub fn fetch_reader(agent: &ureq::Agent, url: &str) -> Result<ReaderDoc, String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("Unsupported link address".into());
    }
    let resp = agent
        .get(url)
        .set("Accept", "text/html,application/xhtml+xml;q=0.9,*/*;q=0.1")
        .call()
        .map_err(|e| format!("Could not load page: {e}"))?;

    let ctype = resp.content_type().to_ascii_lowercase();
    if !ctype.is_empty() && !ctype.contains("html") && !ctype.contains("text/plain") {
        return Err("This link is not an article. Open it in Browser instead.".into());
    }

    let mut body = String::new();
    let mut reader = resp.into_reader().take(MAX_BODY_BYTES as u64);
    let mut buf = Vec::new();
    reader
        .read_to_end(&mut buf)
        .map_err(|e| format!("Could not read page: {e}"))?;
    body.push_str(&String::from_utf8_lossy(&buf));

    extract_article(url, &body)
}

fn clean_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_meta(doc: &Html, selector: &str) -> String {
    let Ok(sel) = Selector::parse(selector) else {
        return String::new();
    };
    doc.select(&sel)
        .next()
        .and_then(|el| el.value().attr("content"))
        .map(clean_ws)
        .unwrap_or_default()
}

fn should_skip_tag(name: &str) -> bool {
    matches!(
        name,
        "script" | "style" | "noscript" | "svg" | "form" | "nav" | "footer" | "aside" | "iframe" | "button"
    )
}

fn has_noise_hint(el: &ElementRef<'_>) -> bool {
    let id = el.value().attr("id").unwrap_or("").to_ascii_lowercase();
    let cls = el.value().attr("class").unwrap_or("").to_ascii_lowercase();
    let combined = format!("{id} {cls}");
    for kw in [
        "sidebar", "comment", "cookie", "consent", "newsletter", "subscribe", "share-", "social-",
        "breadcrumb", "masthead", "navbar", "footer", "related-posts", "ad-slot", "popup", "modal",
    ] {
        if combined.contains(kw) {
            return true;
        }
    }
    false
}

fn text_density_score(el: &ElementRef<'_>) -> usize {
    let Ok(p_sel) = Selector::parse("p") else {
        return 0;
    };
    let mut score = 0usize;
    for p in el.select(&p_sel) {
        let t = clean_ws(&p.text().collect::<String>());
        if t.len() >= 30 {
            score += t.len();
        }
    }
    if el.value().name() == "article" {
        score = score.saturating_mul(3) / 2;
    } else if el.value().name() == "main" {
        score = score.saturating_mul(5) / 4;
    }
    if has_noise_hint(el) {
        score /= 4;
    }
    score
}

fn walk_blocks(el: ElementRef<'_>, title: &str, out: &mut Vec<ReaderBlock>) {
    if out.len() >= MAX_BLOCKS {
        return;
    }
    let name = el.value().name();
    if should_skip_tag(name) {
        return;
    }
    if matches!(name, "div" | "section" | "aside") && has_noise_hint(&el) {
        return;
    }

    match name {
        "h1" | "h2" | "h3" | "h4" => {
            let t = clean_ws(&el.text().collect::<String>());
            if !t.is_empty() && t.len() < 240 && !t.eq_ignore_ascii_case(title) {
                out.push(ReaderBlock { kind: 0, text: t });
            }
            return;
        }
        "pre" => {
            let raw = el.text().collect::<String>();
            let trimmed = raw.trim_matches('\n').trim_end();
            if !trimmed.is_empty() {
                let capped: String = trimmed.chars().take(4000).collect();
                out.push(ReaderBlock { kind: 3, text: capped });
            }
            return;
        }
        "blockquote" => {
            let t = clean_ws(&el.text().collect::<String>());
            if t.len() >= 10 {
                out.push(ReaderBlock { kind: 2, text: t });
            }
            return;
        }
        "p" => {
            let t = clean_ws(&el.text().collect::<String>());
            if t.len() >= 12 {
                out.push(ReaderBlock { kind: 1, text: t });
            }
            return;
        }
        "li" => {
            let t = clean_ws(&el.text().collect::<String>());
            if t.len() >= 6 && t.len() <= 1200 {
                out.push(ReaderBlock { kind: 4, text: t });
            }
            return;
        }
        _ => {}
    }

    for child in el.children() {
        if let Some(child_el) = ElementRef::wrap(child) {
            walk_blocks(child_el, title, out);
        }
    }
}

pub fn extract_article(url: &str, html_body: &str) -> Result<ReaderDoc, String> {
    let doc = Html::parse_document(html_body);
    let mut title = extract_meta(&doc, r#"meta[property="og:title"]"#);
    if title.is_empty() {
        if let Ok(sel) = Selector::parse("h1") {
            if let Some(h1) = doc.select(&sel).next() {
                title = clean_ws(&h1.text().collect::<String>());
            }
        }
    }
    if title.is_empty() {
        if let Ok(sel) = Selector::parse("title") {
            if let Some(t) = doc.select(&sel).next() {
                title = clean_ws(&t.text().collect::<String>());
            }
        }
    }

    let mut byline = extract_meta(&doc, r#"meta[name="author"]"#);
    if byline.is_empty() {
        byline = extract_meta(&doc, r#"meta[property="article:author"]"#);
    }

    // Prefer semantic article/main nodes, falling back to highest text density container.
    let mut best_el: Option<ElementRef<'_>> = None;
    let mut best_score = 0usize;
    for sel_str in ["article", "main", r#"[role="main"]"#, "section", "div"] {
        let Ok(sel) = Selector::parse(sel_str) else { continue };
        for el in doc.select(&sel) {
            let s = text_density_score(&el);
            if s > best_score {
                best_score = s;
                best_el = Some(el);
            }
        }
        if matches!(sel_str, "article" | "main" | r#"[role="main"]"#) && best_score >= 300 {
            break;
        }
    }

    let root = match best_el {
        Some(el) => el,
        None => {
            let body_sel = Selector::parse("body").map_err(|_| "Parse error".to_string())?;
            doc.select(&body_sel)
                .next()
                .ok_or_else(|| "Article could not be extracted".to_string())?
        }
    };

    let mut blocks = Vec::new();
    walk_blocks(root, &title, &mut blocks);

    let words: usize = blocks
        .iter()
        .map(|b| b.text.split_whitespace().count())
        .sum();
    if words < 40 {
        return Err("This page looks dynamic or short. Open it in Browser instead.".into());
    }

    let read_mins = ((words + 219) / 220).max(1) as i32;
    Ok(ReaderDoc {
        url: url.to_string(),
        title: if title.is_empty() { extract_domain(url) } else { title },
        domain: extract_domain(url),
        byline,
        read_mins,
        blocks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_clean_article_and_skips_nav() {
        let sample = r#"
        <html>
          <head>
            <title>Fast Phones</title>
            <meta name="author" content="Jane Doe">
          </head>
          <body>
            <nav><p>Home About Contact Privacy Terms of service navigation links here.</p></nav>
            <article>
              <h1>Fast Phones</h1>
              <p>Modern mobile operating systems benefit tremendously from lightweight native interfaces that respect memory budgets and render smoothly on modest processors.</p>
              <h2>Why native matters</h2>
              <p>When every screen avoids heavy browser runtimes, scrolling feels immediate and battery life stretches effortlessly across the entire day without compromise.</p>
              <blockquote>Good software feels light in the hand and never gets between the reader and the words.</blockquote>
              <pre><code>let fps = 60;</code></pre>
              <ul>
                <li>Instant launch from cache without blank spinners</li>
                <li>Offline thread reading for long train rides</li>
              </ul>
            </article>
            <footer><p>Copyright 2027 Example Corp</p></footer>
          </body>
        </html>"#;

        let doc = extract_article("https://example.org/fast-phones", sample).expect("article");
        assert_eq!(doc.title, "Fast Phones");
        assert_eq!(doc.byline, "Jane Doe");
        assert_eq!(doc.domain, "example.org");
        assert!(doc.read_mins >= 1);
        assert!(doc.blocks.iter().any(|b| b.kind == 0 && b.text == "Why native matters"));
        assert!(doc.blocks.iter().any(|b| b.kind == 2 && b.text.contains("Good software")));
        assert!(doc.blocks.iter().any(|b| b.kind == 3 && b.text == "let fps = 60;"));
        assert!(doc.blocks.iter().any(|b| b.kind == 4 && b.text.contains("Instant launch")));
        assert!(!doc.blocks.iter().any(|b| b.text.contains("Copyright 2027")));
    }

    #[test]
    fn rejects_empty_or_spa_pages() {
        let err = extract_article("https://example.org", "<html><body><div id='root'></div></body></html>");
        assert!(err.is_err());
    }
}
