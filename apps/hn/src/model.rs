//! Core data types and pure logic for the Hacker News client.
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FeedKind {
    #[default]
    Top,
    Best,
    New,
    Ask,
    Show,
    Jobs,
    Saved,
}

impl FeedKind {
    pub fn from_index(i: i32) -> FeedKind {
        match i {
            1 => FeedKind::Best,
            2 => FeedKind::New,
            3 => FeedKind::Ask,
            4 => FeedKind::Show,
            5 => FeedKind::Jobs,
            6 => FeedKind::Saved,
            _ => FeedKind::Top,
        }
    }

    pub fn to_index(self) -> i32 {
        match self {
            FeedKind::Top => 0,
            FeedKind::Best => 1,
            FeedKind::New => 2,
            FeedKind::Ask => 3,
            FeedKind::Show => 4,
            FeedKind::Jobs => 5,
            FeedKind::Saved => 6,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            FeedKind::Top => "top",
            FeedKind::Best => "best",
            FeedKind::New => "new",
            FeedKind::Ask => "ask",
            FeedKind::Show => "show",
            FeedKind::Jobs => "jobs",
            FeedKind::Saved => "saved",
        }
    }

    pub fn firebase_endpoint(self) -> Option<&'static str> {
        match self {
            FeedKind::Top => Some("topstories"),
            FeedKind::Best => Some("beststories"),
            FeedKind::New => Some("newstories"),
            FeedKind::Ask => Some("askstories"),
            FeedKind::Show => Some("showstories"),
            FeedKind::Jobs => Some("jobstories"),
            FeedKind::Saved => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommentSort {
    #[default]
    Default,
    Newest,
    MostReplies,
}

impl CommentSort {
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => CommentSort::Newest,
            2 => CommentSort::MostReplies,
            _ => CommentSort::Default,
        }
    }

    pub fn to_index(self) -> i32 {
        match self {
            CommentSort::Default => 0,
            CommentSort::Newest => 1,
            CommentSort::MostReplies => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchSort {
    #[default]
    Relevance,
    Date,
}

impl SearchSort {
    pub fn from_index(i: i32) -> Self {
        if i == 1 { SearchSort::Date } else { SearchSort::Relevance }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchFilter {
    #[default]
    All,
    Story,
    Ask,
    Show,
    Comment,
}

impl SearchFilter {
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => SearchFilter::Story,
            2 => SearchFilter::Ask,
            3 => SearchFilter::Show,
            4 => SearchFilter::Comment,
            _ => SearchFilter::All,
        }
    }

    pub fn algolia_tag(self) -> &'static str {
        match self {
            SearchFilter::All => "",
            SearchFilter::Story => "story",
            SearchFilter::Ask => "ask_hn",
            SearchFilter::Show => "show_hn",
            SearchFilter::Comment => "comment",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkItem {
    pub label: String,
    pub url: String,
    pub hn_id: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryItem {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub domain: String,
    pub author: String,
    pub points: i32,
    pub comments: i32,
    pub time: i64,
    pub kind: String,
    pub text_html: String,
    /// Used when displaying a comment hit inside search/user activity.
    #[serde(default)]
    pub snippet: String,
    #[serde(default)]
    pub is_comment: bool,
    #[serde(default)]
    pub story_id: i64,
}

impl StoryItem {
    pub fn flair(&self) -> &'static str {
        story_flair(&self.title, &self.kind)
    }

    pub fn has_external_url(&self) -> bool {
        !self.url.is_empty() && !self.url.starts_with("https://news.ycombinator.com/item")
    }

    pub fn hn_url(&self) -> String {
        format!("https://news.ycombinator.com/item?id={}", self.id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentNode {
    pub id: i64,
    pub author: String,
    pub text_html: String,
    pub time: i64,
    pub children: Vec<CommentNode>,
}

impl CommentNode {
    pub fn descendant_count(&self) -> usize {
        self.children.iter().map(|c| 1 + c.descendant_count()).sum()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadData {
    pub story: StoryItem,
    pub comments: Vec<CommentNode>,
    pub fetched_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatComment {
    pub id: i64,
    pub depth: usize,
    pub author: String,
    pub time_str: String,
    pub text: String,
    pub code: String,
    pub links: Vec<LinkItem>,
    pub is_op: bool,
    pub collapsed: bool,
    pub hidden_count: usize,
    pub root_idx: usize,
    pub is_root: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReaderBlock {
    /// 0 = heading, 1 = paragraph, 2 = quote, 3 = code, 4 = list item
    pub kind: i32,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReaderDoc {
    pub url: String,
    pub title: String,
    pub domain: String,
    pub byline: String,
    pub read_mins: i32,
    pub blocks: Vec<ReaderBlock>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserActivity {
    pub id: i64,
    pub story_id: i64,
    pub title: String,
    pub snippet: String,
    pub time: i64,
    pub points: i32,
    pub is_comment: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserProfile {
    pub username: String,
    pub karma: i32,
    pub created: i64,
    pub about_text: String,
    pub recent: Vec<UserActivity>,
}

pub fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn relative_time(unix_ts: i64, now_ts: i64) -> String {
    if unix_ts <= 0 {
        return String::new();
    }
    let diff = (now_ts - unix_ts).max(0);
    if diff < 60 {
        "now".into()
    } else if diff < 3600 {
        format!("{}m", diff / 60)
    } else if diff < 86_400 {
        format!("{}h", diff / 3600)
    } else if diff < 86_400 * 30 {
        format!("{}d", diff / 86_400)
    } else if diff < 86_400 * 365 {
        format!("{}mo", (diff / (86_400 * 30)).max(1))
    } else {
        format!("{}y", (diff / (86_400 * 365)).max(1))
    }
}

pub fn format_created_date(unix_ts: i64) -> String {
    if unix_ts <= 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp(unix_ts, 0)
        .map(|d| d.format("%b %Y").to_string())
        .unwrap_or_default()
}

pub fn extract_domain(url_str: &str) -> String {
    if url_str.is_empty() {
        return String::new();
    }
    let parsed = url::Url::parse(url_str).ok();
    let host = parsed
        .as_ref()
        .and_then(|u| u.host_str())
        .unwrap_or_else(|| {
            let s = url_str.split("://").nth(1).unwrap_or(url_str);
            s.split(['/', '?', '#']).next().unwrap_or("")
        });
    let host = host.strip_prefix("www.").unwrap_or(host);
    let host = host.strip_prefix("m.").unwrap_or(host);
    if matches!(host, "github.com" | "gitlab.com" | "x.com" | "twitter.com") {
        if let Some(ref u) = parsed {
            if let Some(seg) = u.path_segments().and_then(|mut s| s.next()).filter(|s| !s.is_empty()) {
                return format!("{host}/{seg}");
            }
        }
    }
    host.to_string()
}

pub fn story_flair(title: &str, kind: &str) -> &'static str {
    if kind == "job" {
        return "Job";
    }
    let lower = title.to_ascii_lowercase();
    if lower.starts_with("ask hn:") || lower.starts_with("ask hn ") {
        "Ask HN"
    } else if lower.starts_with("show hn:") || lower.starts_with("show hn ") {
        "Show HN"
    } else if lower.starts_with("launch hn:") || lower.starts_with("launch hn ") {
        "Launch HN"
    } else if lower.starts_with("tell hn:") || lower.starts_with("tell hn ") {
        "Tell HN"
    } else {
        ""
    }
}

pub fn parse_hn_item_id(url_str: &str) -> Option<i64> {
    let u = url::Url::parse(url_str).ok()?;
    let host = u.host_str()?;
    if host != "news.ycombinator.com" && host != "www.news.ycombinator.com" {
        return None;
    }
    if u.path() != "/item" {
        return None;
    }
    u.query_pairs()
        .find(|(k, _)| k == "id")
        .and_then(|(_, v)| v.parse::<i64>().ok())
}

fn node_matches(node: &CommentNode, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    if node.author.to_ascii_lowercase().contains(q) {
        return true;
    }
    let parsed = super::html::parse_hn_html(&node.text_html);
    parsed.text.to_ascii_lowercase().contains(q)
        || parsed.code.to_ascii_lowercase().contains(q)
}

fn subtree_matches(node: &CommentNode, q: &str) -> bool {
    node_matches(node, q) || node.children.iter().any(|c| subtree_matches(c, q))
}

fn sort_nodes<'a>(nodes: &'a [CommentNode], sort: CommentSort) -> Vec<&'a CommentNode> {
    let mut v: Vec<&'a CommentNode> = nodes.iter().collect();
    match sort {
        CommentSort::Default => {}
        CommentSort::Newest => v.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| b.id.cmp(&a.id))),
        CommentSort::MostReplies => v.sort_by(|a, b| {
            b.descendant_count()
                .cmp(&a.descendant_count())
                .then_with(|| b.time.cmp(&a.time))
        }),
    }
    v
}

/// Flattens the nested comment tree into the exact visible row list for Slint.
pub fn flatten_comments(
    roots: &[CommentNode],
    collapsed: &HashSet<i64>,
    op: &str,
    sort: CommentSort,
    filter: &str,
    now_ts: i64,
) -> Vec<FlatComment> {
    let q = filter.trim().to_ascii_lowercase();
    let mut out = Vec::new();
    let sorted_roots = sort_nodes(roots, sort);
    let mut root_counter = 0usize;

    fn walk(
        node: &CommentNode,
        depth: usize,
        root_idx: usize,
        collapsed: &HashSet<i64>,
        op: &str,
        sort: CommentSort,
        q: &str,
        now_ts: i64,
        out: &mut Vec<FlatComment>,
    ) {
        if !q.is_empty() && !subtree_matches(node, q) {
            return;
        }
        let is_collapsed = q.is_empty() && collapsed.contains(&node.id);
        let total_desc = node.descendant_count();
        let parsed = super::html::parse_hn_html(&node.text_html);
        out.push(FlatComment {
            id: node.id,
            depth,
            author: if node.author.is_empty() { "[deleted]".into() } else { node.author.clone() },
            time_str: relative_time(node.time, now_ts),
            text: parsed.text,
            code: parsed.code,
            links: parsed.links,
            is_op: !op.is_empty() && node.author == op,
            collapsed: is_collapsed,
            hidden_count: if is_collapsed { total_desc } else { 0 },
            root_idx,
            is_root: depth == 0,
        });
        if is_collapsed {
            return;
        }
        let kids = sort_nodes(&node.children, sort);
        for kid in kids {
            walk(kid, depth + 1, root_idx, collapsed, op, sort, q, now_ts, out);
        }
    }

    for r in sorted_roots {
        if !q.is_empty() && !subtree_matches(r, &q) {
            continue;
        }
        walk(r, 0, root_counter, collapsed, op, sort, &q, now_ts, &mut out);
        root_counter += 1;
    }
    out
}

/// Counts total comments in a forest.
pub fn count_comments(roots: &[CommentNode]) -> usize {
    roots.iter().map(|c| 1 + c.descendant_count()).sum()
}

/// Collects all comment IDs that have at least one child (or all root IDs).
pub fn root_ids(roots: &[CommentNode]) -> Vec<i64> {
    roots.iter().map(|c| c.id).collect()
}

/// Finds the full raw node matching an ID so we can compute exact descendant count on splice.
pub fn find_comment(roots: &[CommentNode], id: i64) -> Option<&CommentNode> {
    for c in roots {
        if c.id == id {
            return Some(c);
        }
        if let Some(found) = find_comment(&c.children, id) {
            return Some(found);
        }
    }
    None
}

/// Finds the root comment ID containing the given comment ID.
pub fn find_root_id(roots: &[CommentNode], target_id: i64) -> Option<i64> {
    for r in roots {
        if r.id == target_id || find_comment(&r.children, target_id).is_some() {
            return Some(r.id);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_time_buckets() {
        let now = 1_700_000_000;
        assert_eq!(relative_time(now - 5, now), "now");
        assert_eq!(relative_time(now - 120, now), "2m");
        assert_eq!(relative_time(now - 7200, now), "2h");
        assert_eq!(relative_time(now - 86_400 * 3, now), "3d");
        assert_eq!(relative_time(now - 86_400 * 65, now), "2mo");
        assert_eq!(relative_time(now - 86_400 * 400, now), "1y");
        assert_eq!(relative_time(now + 100, now), "now");
        assert_eq!(relative_time(0, now), "");
    }

    #[test]
    fn domain_and_flair_helpers() {
        assert_eq!(extract_domain("https://www.rust-lang.org/learn"), "rust-lang.org");
        assert_eq!(extract_domain("https://github.com/rust-lang/rust"), "github.com/rust-lang");
        assert_eq!(extract_domain("https://m.example.com/a/b"), "example.com");
        assert_eq!(extract_domain(""), "");

        assert_eq!(story_flair("Show HN: Fast reader", "story"), "Show HN");
        assert_eq!(story_flair("Ask HN: Best Linux phone?", "story"), "Ask HN");
        assert_eq!(story_flair("Launch HN: Acme (YC W26)", "story"), "Launch HN");
        assert_eq!(story_flair("Tell HN: Thank you", "story"), "Tell HN");
        assert_eq!(story_flair("Hiring Rust engineers", "job"), "Job");
        assert_eq!(story_flair("Kernel 7.0 released", "story"), "");

        assert_eq!(parse_hn_item_id("https://news.ycombinator.com/item?id=42001234"), Some(42001234));
        assert_eq!(parse_hn_item_id("https://example.com/item?id=42"), None);
    }

    #[test]
    fn flatten_sort_collapse_and_filter() {
        let tree = vec![
            CommentNode {
                id: 1,
                author: "alice".into(),
                text_html: "Root one".into(),
                time: 100,
                children: vec![
                    CommentNode {
                        id: 2,
                        author: "op".into(),
                        text_html: "OP reply".into(),
                        time: 150,
                        children: vec![CommentNode {
                            id: 3,
                            author: "bob".into(),
                            text_html: "Deep mention of rust".into(),
                            time: 180,
                            children: vec![],
                        }],
                    },
                ],
            },
            CommentNode {
                id: 4,
                author: "carol".into(),
                text_html: "Root two newer".into(),
                time: 200,
                children: vec![],
            },
        ];

        let mut collapsed = HashSet::new();
        let flat = flatten_comments(&tree, &collapsed, "op", CommentSort::Default, "", 300);
        assert_eq!(flat.len(), 4);
        assert!(flat[1].is_op);
        assert_eq!(flat[0].root_idx, 0);
        assert_eq!(flat[3].root_idx, 1);

        collapsed.insert(1);
        let flat_col = flatten_comments(&tree, &collapsed, "op", CommentSort::Default, "", 300);
        assert_eq!(flat_col.len(), 2);
        assert!(flat_col[0].collapsed);
        assert_eq!(flat_col[0].hidden_count, 2);

        let flat_new = flatten_comments(&tree, &HashSet::new(), "op", CommentSort::Newest, "", 300);
        assert_eq!(flat_new[0].id, 4);

        let flat_replies = flatten_comments(&tree, &HashSet::new(), "op", CommentSort::MostReplies, "", 300);
        assert_eq!(flat_replies[0].id, 1);

        let flat_filter = flatten_comments(&tree, &collapsed, "op", CommentSort::Default, "rust", 300);
        assert_eq!(flat_filter.len(), 3);
        assert_eq!(flat_filter[2].id, 3);
        assert_eq!(find_root_id(&tree, 3), Some(1));
        assert_eq!(find_root_id(&tree, 4), Some(4));
    }
}
