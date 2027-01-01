//! Official Hacker News Firebase API & Algolia HN Search API client.
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::Deserialize;

use super::html::plain_text;
use super::model::{
    extract_domain, now_unix, CommentNode, FeedKind, SearchFilter, SearchSort, StoryItem,
    ThreadData, UserActivity, UserProfile,
};

const FIREBASE: &str = "https://hacker-news.firebaseio.com/v0";
const ALGOLIA: &str = "https://hn.algolia.com/api/v1";

pub fn make_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(6))
        .timeout_read(Duration::from_secs(12))
        .user_agent("CheipOS-HN/1.0 (+https://cheipstudio.org/cheip-os)")
        .build()
}

#[derive(Debug, Deserialize)]
struct FbItem {
    id: i64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    by: Option<String>,
    #[serde(default)]
    score: Option<i32>,
    #[serde(default)]
    descendants: Option<i32>,
    #[serde(default)]
    time: Option<i64>,
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    kids: Option<Vec<i64>>,
    #[serde(default)]
    deleted: bool,
    #[serde(default)]
    dead: bool,
}

#[derive(Debug, Deserialize)]
struct AlgoliaItem {
    id: i64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    points: Option<i32>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    created_at_i: Option<i64>,
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    children: Vec<AlgoliaItem>,
}

#[derive(Debug, Deserialize)]
struct AlgoliaSearchResp {
    #[serde(default)]
    hits: Vec<AlgoliaHit>,
}

#[derive(Debug, Deserialize)]
struct AlgoliaHit {
    #[serde(rename = "objectID", default)]
    object_id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    story_title: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    story_url: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    points: Option<i32>,
    #[serde(default)]
    num_comments: Option<i32>,
    #[serde(default)]
    created_at_i: Option<i64>,
    #[serde(default)]
    story_id: Option<i64>,
    #[serde(default)]
    comment_text: Option<String>,
    #[serde(default)]
    story_text: Option<String>,
    #[serde(default, rename = "_tags")]
    tags: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct AlgoliaUser {
    username: String,
    #[serde(default)]
    karma: Option<i32>,
    #[serde(default)]
    about: Option<String>,
    #[serde(default)]
    created_at_i: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct FbUser {
    id: String,
    #[serde(default)]
    karma: Option<i32>,
    #[serde(default)]
    about: Option<String>,
    #[serde(default)]
    created: Option<i64>,
}

fn fb_to_story(item: FbItem) -> Option<StoryItem> {
    if item.deleted || item.dead {
        return None;
    }
    let title = item.title?;
    if title.is_empty() {
        return None;
    }
    let url = item.url.unwrap_or_default();
    let domain = extract_domain(&url);
    Some(StoryItem {
        id: item.id,
        title,
        domain,
        url,
        author: item.by.unwrap_or_default(),
        points: item.score.unwrap_or(0),
        comments: item.descendants.unwrap_or(0),
        time: item.time.unwrap_or(0),
        kind: item.kind.unwrap_or_else(|| "story".into()),
        text_html: item.text.unwrap_or_default(),
        snippet: String::new(),
        is_comment: false,
        story_id: item.id,
    })
}

pub fn fetch_feed_ids(agent: &ureq::Agent, feed: FeedKind) -> Result<Vec<i64>, String> {
    let ep = feed.firebase_endpoint().ok_or_else(|| "Not a remote feed".to_string())?;
    let url = format!("{FIREBASE}/{ep}.json");
    let ids: Vec<i64> = agent
        .get(&url)
        .call()
        .map_err(|e| format!("Network error: {e}"))?
        .into_json()
        .map_err(|e| format!("Invalid feed response: {e}"))?;
    Ok(ids)
}

fn fetch_fb_item(agent: &ureq::Agent, id: i64) -> Option<FbItem> {
    let url = format!("{FIREBASE}/item/{id}.json");
    agent.get(&url).call().ok()?.into_json::<FbItem>().ok()
}

/// Fetches a page of story items in parallel while preserving exact HN ranking order.
pub fn fetch_stories(agent: &ureq::Agent, ids: &[i64]) -> Vec<StoryItem> {
    if ids.is_empty() {
        return Vec::new();
    }
    let workers = ids.len().min(6);
    let results: Arc<Mutex<Vec<Option<StoryItem>>>> = Arc::new(Mutex::new(vec![None; ids.len()]));
    let cursor = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ids_arc = Arc::new(ids.to_vec());

    let mut handles = Vec::with_capacity(workers);
    for _ in 0..workers {
        let a = agent.clone();
        let res = results.clone();
        let cur = cursor.clone();
        let id_list = ids_arc.clone();
        handles.push(thread::spawn(move || loop {
            let idx = cur.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if idx >= id_list.len() {
                break;
            }
            if let Some(item) = fetch_fb_item(&a, id_list[idx]).and_then(fb_to_story) {
                if let Ok(mut g) = res.lock() {
                    g[idx] = Some(item);
                }
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    results
        .lock()
        .map(|g| g.iter().filter_map(|x| x.clone()).collect())
        .unwrap_or_default()
}

fn convert_algolia_children(items: Vec<AlgoliaItem>) -> Vec<CommentNode> {
    items
        .into_iter()
        .filter_map(|c| {
            let text_html = c.text.unwrap_or_default();
            let children = convert_algolia_children(c.children);
            // Skip completely empty deleted leaves.
            if text_html.is_empty() && children.is_empty() {
                return None;
            }
            Some(CommentNode {
                id: c.id,
                author: c.author.unwrap_or_default(),
                text_html,
                time: c.created_at_i.unwrap_or(0),
                children,
            })
        })
        .collect()
}

fn count_tree(nodes: &[CommentNode]) -> i32 {
    nodes.iter().map(|c| 1 + count_tree(&c.children)).sum()
}

fn fetch_thread_algolia(agent: &ureq::Agent, id: i64) -> Result<ThreadData, String> {
    let url = format!("{ALGOLIA}/items/{id}");
    let item: AlgoliaItem = agent
        .get(&url)
        .call()
        .map_err(|e| format!("Network error: {e}"))?
        .into_json()
        .map_err(|e| format!("Invalid thread response: {e}"))?;
    let story_url = item.url.unwrap_or_default();
    let comments = convert_algolia_children(item.children);
    let total = count_tree(&comments);
    let story = StoryItem {
        id: item.id,
        title: item.title.unwrap_or_default(),
        domain: extract_domain(&story_url),
        url: story_url,
        author: item.author.unwrap_or_default(),
        points: item.points.unwrap_or(0),
        comments: total,
        time: item.created_at_i.unwrap_or(0),
        kind: item.kind.unwrap_or_else(|| "story".into()),
        text_html: item.text.unwrap_or_default(),
        snippet: String::new(),
        is_comment: false,
        story_id: item.id,
    };
    Ok(ThreadData {
        story,
        comments,
        fetched_at: now_unix(),
    })
}

fn fetch_fb_comments_bounded(agent: &ureq::Agent, kids: &[i64], depth: usize, budget: &mut usize) -> Vec<CommentNode> {
    if kids.is_empty() || depth > 2 || *budget == 0 {
        return Vec::new();
    }
    let take = kids.len().min(*budget).min(24);
    *budget -= take;
    let slice = &kids[..take];
    let mut out = Vec::new();
    for &kid in slice {
        if let Some(it) = fetch_fb_item(agent, kid) {
            if it.deleted || it.dead {
                continue;
            }
            let children = if let Some(sub) = it.kids {
                fetch_fb_comments_bounded(agent, &sub, depth + 1, budget)
            } else {
                Vec::new()
            };
            out.push(CommentNode {
                id: it.id,
                author: it.by.unwrap_or_default(),
                text_html: it.text.unwrap_or_default(),
                time: it.time.unwrap_or(0),
                children,
            });
        }
    }
    out
}

fn fetch_thread_firebase(agent: &ureq::Agent, id: i64) -> Result<ThreadData, String> {
    let item = fetch_fb_item(agent, id).ok_or_else(|| "Could not load story".to_string())?;
    let kids = item.kids.clone().unwrap_or_default();
    let story = fb_to_story(item).ok_or_else(|| "Story was deleted".to_string())?;
    let mut budget = 40usize;
    let comments = fetch_fb_comments_bounded(agent, &kids, 0, &mut budget);
    Ok(ThreadData {
        story,
        comments,
        fetched_at: now_unix(),
    })
}

pub fn fetch_thread(agent: &ureq::Agent, id: i64) -> Result<ThreadData, String> {
    match fetch_thread_algolia(agent, id) {
        Ok(td) if !td.story.title.is_empty() || !td.comments.is_empty() => Ok(td),
        _ => fetch_thread_firebase(agent, id),
    }
}

pub fn search_hn(
    agent: &ureq::Agent,
    query: &str,
    sort: SearchSort,
    filter: SearchFilter,
) -> Result<Vec<StoryItem>, String> {
    let q = utf8_percent_encode(query.trim(), NON_ALPHANUMERIC).to_string();
    let endpoint = match sort {
        SearchSort::Relevance => "search",
        SearchSort::Date => "search_by_date",
    };
    let tag = filter.algolia_tag();
    let url = if tag.is_empty() {
        format!("{ALGOLIA}/{endpoint}?query={q}&hitsPerPage=30")
    } else {
        format!("{ALGOLIA}/{endpoint}?query={q}&tags={tag}&hitsPerPage=30")
    };
    let resp: AlgoliaSearchResp = agent
        .get(&url)
        .call()
        .map_err(|e| format!("Search failed: {e}"))?
        .into_json()
        .map_err(|e| format!("Invalid search response: {e}"))?;
    Ok(resp.hits.into_iter().filter_map(hit_to_story).collect())
}

fn hit_to_story(h: AlgoliaHit) -> Option<StoryItem> {
    let id = h.object_id.parse::<i64>().ok()?;
    let is_comment = h.tags.iter().any(|t| t == "comment") || h.comment_text.is_some();
    let story_id = h.story_id.unwrap_or(id);
    if is_comment {
        let title = h.story_title.or(h.title).unwrap_or_else(|| "Comment".into());
        let raw_c = h.comment_text.unwrap_or_default();
        let snippet: String = plain_text(&raw_c).replace('\n', " ").chars().take(180).collect();
        return Some(StoryItem {
            id,
            title,
            url: h.story_url.or(h.url).unwrap_or_default(),
            domain: String::new(),
            author: h.author.unwrap_or_default(),
            points: h.points.unwrap_or(0),
            comments: 0,
            time: h.created_at_i.unwrap_or(0),
            kind: "comment".into(),
            text_html: raw_c,
            snippet,
            is_comment: true,
            story_id,
        });
    }
    let title = h.title.or(h.story_title)?;
    if title.is_empty() {
        return None;
    }
    let url = h.url.or(h.story_url).unwrap_or_default();
    let kind = if h.tags.iter().any(|t| t == "job") { "job" } else { "story" };
    Some(StoryItem {
        id,
        title,
        domain: extract_domain(&url),
        url,
        author: h.author.unwrap_or_default(),
        points: h.points.unwrap_or(0),
        comments: h.num_comments.unwrap_or(0),
        time: h.created_at_i.unwrap_or(0),
        kind: kind.into(),
        text_html: h.story_text.unwrap_or_default(),
        snippet: String::new(),
        is_comment: false,
        story_id: id,
    })
}

pub fn fetch_user(agent: &ureq::Agent, username: &str) -> Result<UserProfile, String> {
    let u = username.trim();
    if u.is_empty() {
        return Err("Empty username".into());
    }
    let enc = utf8_percent_encode(u, NON_ALPHANUMERIC).to_string();
    let (uname, karma, created, about_html) = match agent.get(&format!("{ALGOLIA}/users/{enc}")).call() {
        Ok(r) => {
            let au: AlgoliaUser = r.into_json().map_err(|e| format!("Invalid user data: {e}"))?;
            (au.username, au.karma.unwrap_or(0), au.created_at_i.unwrap_or(0), au.about.unwrap_or_default())
        }
        Err(_) => {
            let fu: FbUser = agent
                .get(&format!("{FIREBASE}/user/{enc}.json"))
                .call()
                .map_err(|e| format!("Could not load user: {e}"))?
                .into_json()
                .map_err(|e| format!("Invalid user data: {e}"))?;
            (fu.id, fu.karma.unwrap_or(0), fu.created.unwrap_or(0), fu.about.unwrap_or_default())
        }
    };

    let recent = agent
        .get(&format!("{ALGOLIA}/search_by_date?tags=author_{enc}&hitsPerPage=20"))
        .call()
        .ok()
        .and_then(|r| r.into_json::<AlgoliaSearchResp>().ok())
        .map(|resp| {
            resp.hits
                .into_iter()
                .filter_map(|h| {
                    let s = hit_to_story(h)?;
                    Some(UserActivity {
                        id: s.id,
                        story_id: s.story_id,
                        title: s.title,
                        snippet: s.snippet,
                        time: s.time,
                        points: s.points,
                        is_comment: s.is_comment,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(UserProfile {
        username: uname,
        karma,
        created,
        about_text: plain_text(&about_html),
        recent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_algolia_thread_payload() {
        let json = r#"{
            "id": 100,
            "title": "Show HN: Cheip HN",
            "url": "https://example.org/hn",
            "author": "emma",
            "points": 142,
            "created_at_i": 1700000000,
            "type": "story",
            "text": null,
            "children": [
                {
                    "id": 101,
                    "author": "alice",
                    "text": "Nice and fast!",
                    "created_at_i": 1700000100,
                    "children": [
                        {
                            "id": 102,
                            "author": "emma",
                            "text": "Thanks!",
                            "created_at_i": 1700000200,
                            "children": []
                        }
                    ]
                },
                {
                    "id": 103,
                    "author": null,
                    "text": null,
                    "created_at_i": 1700000300,
                    "children": []
                }
            ]
        }"#;
        let item: AlgoliaItem = serde_json::from_str(json).unwrap();
        let children = convert_algolia_children(item.children);
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].id, 101);
        assert_eq!(children[0].children.len(), 1);
        assert_eq!(count_tree(&children), 2);
    }

    #[test]
    fn parses_algolia_search_hits() {
        let json = r#"{
            "hits": [
                {
                    "objectID": "42",
                    "title": "Rust on Phones",
                    "url": "https://www.example.com/rust",
                    "author": "bob",
                    "points": 90,
                    "num_comments": 15,
                    "created_at_i": 1700000000,
                    "_tags": ["story"]
                },
                {
                    "objectID": "99",
                    "story_id": 42,
                    "story_title": "Rust on Phones",
                    "comment_text": "Works great on <b>ARM64</b>!",
                    "author": "carol",
                    "created_at_i": 1700000050,
                    "_tags": ["comment"]
                }
            ]
        }"#;
        let resp: AlgoliaSearchResp = serde_json::from_str(json).unwrap();
        let items: Vec<StoryItem> = resp.hits.into_iter().filter_map(hit_to_story).collect();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].domain, "example.com");
        assert!(!items[0].is_comment);
        assert!(items[1].is_comment);
        assert_eq!(items[1].story_id, 42);
        assert_eq!(items[1].snippet, "Works great on ARM64!");
    }
}
