//! Local persistence (saved stories, read counts, recent searches) and bounded disk cache.
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::model::{FeedKind, StoryItem, ThreadData};

const MAX_READ_ENTRIES: usize = 500;
const MAX_RECENT_SEARCHES: usize = 10;
const MAX_CACHED_THREADS: usize = 20;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AppState {
    #[serde(default)]
    pub saved: Vec<StoryItem>,
    /// story id -> last seen comment count
    #[serde(default)]
    pub read: HashMap<i64, i32>,
    #[serde(default)]
    pub read_order: Vec<i64>,
    #[serde(default)]
    pub recent_searches: Vec<String>,
}

impl AppState {
    pub fn is_saved(&self, id: i64) -> bool {
        self.saved.iter().any(|s| s.id == id)
    }

    pub fn toggle_saved(&mut self, story: &StoryItem) -> bool {
        if let Some(pos) = self.saved.iter().position(|s| s.id == story.id) {
            self.saved.remove(pos);
            false
        } else {
            self.saved.insert(0, story.clone());
            true
        }
    }

    pub fn mark_read(&mut self, id: i64, comments: i32) {
        self.read.insert(id, comments.max(0));
        self.read_order.retain(|x| *x != id);
        self.read_order.push(id);
        while self.read_order.len() > MAX_READ_ENTRIES {
            let oldest = self.read_order.remove(0);
            self.read.remove(&oldest);
        }
    }

    pub fn unseen_comments(&self, id: i64, current: i32) -> i32 {
        match self.read.get(&id) {
            Some(&prev) if current > prev => current - prev,
            _ => 0,
        }
    }

    pub fn push_search(&mut self, q: &str) {
        let trimmed = q.trim();
        if trimmed.is_empty() {
            return;
        }
        self.recent_searches.retain(|x| !x.eq_ignore_ascii_case(trimmed));
        self.recent_searches.insert(0, trimmed.to_string());
        self.recent_searches.truncate(MAX_RECENT_SEARCHES);
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

pub fn data_dir() -> PathBuf {
    home_dir().join(".local/share/cheip-hn")
}

pub fn cache_dir() -> PathBuf {
    home_dir().join(".cache/cheip-hn")
}

fn atomic_write(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("tmp");
    if fs::write(&tmp, bytes).is_ok() {
        let _ = fs::rename(&tmp, path);
    }
}

pub fn load_state() -> AppState {
    let p = data_dir().join("state.json");
    fs::read_to_string(p)
        .ok()
        .and_then(|t| serde_json::from_str::<AppState>(&t).ok())
        .unwrap_or_default()
}

pub fn save_state(st: &AppState) {
    if let Ok(bytes) = serde_json::to_vec(st) {
        atomic_write(&data_dir().join("state.json"), &bytes);
    }
}

pub fn load_cached_feed(kind: FeedKind) -> Vec<StoryItem> {
    if kind == FeedKind::Saved {
        return Vec::new();
    }
    let p = cache_dir().join(format!("feed_{}.json", kind.slug()));
    fs::read_to_string(p)
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<StoryItem>>(&t).ok())
        .unwrap_or_default()
}

pub fn save_cached_feed(kind: FeedKind, items: &[StoryItem]) {
    if kind == FeedKind::Saved {
        return;
    }
    let p = cache_dir().join(format!("feed_{}.json", kind.slug()));
    if let Ok(bytes) = serde_json::to_vec(items) {
        atomic_write(&p, &bytes);
    }
}

pub fn load_cached_thread(id: i64) -> Option<ThreadData> {
    let p = cache_dir().join(format!("thread_{id}.json"));
    fs::read_to_string(p)
        .ok()
        .and_then(|t| serde_json::from_str::<ThreadData>(&t).ok())
}

pub fn save_cached_thread(td: &ThreadData) {
    let dir = cache_dir();
    let p = dir.join(format!("thread_{}.json", td.story.id));
    if let Ok(bytes) = serde_json::to_vec(td) {
        atomic_write(&p, &bytes);
    }
    prune_thread_cache(&dir);
}

fn prune_thread_cache(dir: &Path) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = p.file_name()?.to_str()?;
            if !name.starts_with("thread_") || !name.ends_with(".json") {
                return None;
            }
            let modified = e.metadata().ok()?.modified().ok()?;
            Some((modified, p))
        })
        .collect();
    if files.len() <= MAX_CACHED_THREADS {
        return;
    }
    files.sort_by_key(|(t, _)| *t);
    let drop_n = files.len() - MAX_CACHED_THREADS;
    for (_, p) in files.into_iter().take(drop_n) {
        let _ = fs::remove_file(p);
    }
}

pub fn cache_kb() -> u64 {
    let dir = cache_dir();
    let bytes: u64 = fs::read_dir(dir)
        .map(|rd| rd.flatten().filter_map(|e| e.metadata().ok().map(|m| m.len())).sum())
        .unwrap_or(0);
    bytes / 1024
}

pub fn clear_cache() {
    let _ = fs::remove_dir_all(cache_dir());
}

pub fn forget_all() {
    let _ = fs::remove_dir_all(cache_dir());
    let _ = fs::remove_dir_all(data_dir());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_read_and_recent_searches() {
        let mut st = AppState::default();
        let s = StoryItem {
            id: 7,
            title: "Test".into(),
            comments: 10,
            ..Default::default()
        };
        assert!(st.toggle_saved(&s));
        assert!(st.is_saved(7));
        assert!(!st.toggle_saved(&s));
        assert!(!st.is_saved(7));

        st.mark_read(7, 10);
        assert_eq!(st.unseen_comments(7, 15), 5);
        assert_eq!(st.unseen_comments(7, 10), 0);
        assert_eq!(st.unseen_comments(8, 20), 0);

        for i in 0..14 {
            st.push_search(&format!("query-{i}"));
        }
        assert_eq!(st.recent_searches.len(), MAX_RECENT_SEARCHES);
        assert_eq!(st.recent_searches[0], "query-13");
        st.push_search("QUERY-13");
        assert_eq!(st.recent_searches.len(), MAX_RECENT_SEARCHES);
    }
}
