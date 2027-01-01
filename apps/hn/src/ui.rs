//! Hacker News UI state machine and Slint wiring.
//! All network, HTML extraction, and disk I/O run off the UI thread.
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::api;
use super::html;
use super::model::{
    self, CommentNode, CommentSort, FeedKind, FlatComment, ReaderDoc, SearchFilter, SearchSort,
    StoryItem, ThreadData, UserProfile,
};
use super::reader;
use super::store::{self, AppState};
use super::Win;
use crate::{HnComment, HnG, HnLink, HnReaderBlock, HnStory, HnUserItem};

const PAGE_SIZE: usize = 25;
const MAX_MEM_THREADS: usize = 16;
const MAX_MEM_READERS: usize = 8;

/// Platform hooks supplied by `shell/src/ctl_hn.rs`.
pub struct Host {
    pub tr: fn(&str) -> String,
    pub open_url: fn(&Win, &str),
    pub share: fn(&Win, &str, &str),
    pub copy: fn(&str),
    pub net_ok: fn() -> bool,
    pub pref: fn(&str) -> Option<String>,
    pub settings: fn(&Win),
    pub haptic: fn(&Win),
}

pub static HOST: OnceLock<Host> = OnceLock::new();

fn tr(s: &str) -> String {
    HOST.get().map(|h| (h.tr)(s)).unwrap_or_else(|| s.to_string())
}

fn net_ok() -> bool {
    HOST.get().map(|h| (h.net_ok)()).unwrap_or(true)
}

fn pref(k: &str) -> Option<String> {
    HOST.get().and_then(|h| (h.pref)(k))
}

fn haptic(ui: &Win) {
    if let Some(h) = HOST.get() {
        (h.haptic)(ui);
    }
}

static FEED_GEN: AtomicU64 = AtomicU64::new(0);
static THREAD_GEN: AtomicU64 = AtomicU64::new(0);
static READER_GEN: AtomicU64 = AtomicU64::new(0);
static SEARCH_GEN: AtomicU64 = AtomicU64::new(0);
static USER_GEN: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct FeedCache {
    ids: Vec<i64>,
    items: Vec<StoryItem>,
    loaded_count: usize,
    initialized: bool,
}

#[derive(Default)]
struct St {
    started: bool,
    agent: Option<ureq::Agent>,
    state: AppState,
    feed: FeedKind,
    feeds: HashMap<FeedKind, FeedCache>,
    mem_threads: HashMap<i64, ThreadData>,
    mem_thread_order: Vec<i64>,
    mem_readers: HashMap<String, ReaderDoc>,
    mem_reader_order: Vec<String>,
    current_story: Option<StoryItem>,
    current_thread: Option<ThreadData>,
    collapsed: HashSet<i64>,
    comment_sort: CommentSort,
    comment_filter: String,
    flat_comments: Vec<FlatComment>,
    action_comment_id: i64,
    search_sort: SearchSort,
    search_filter: SearchFilter,
    search_items: Vec<StoryItem>,
    last_root_jump: Option<usize>,
    /// Tap action preference: 0 Comments, 1 Reader, 2 Browser
    tap_pref: i32,
    dim_read: bool,
}

impl St {
    fn agent(&mut self) -> ureq::Agent {
        if let Some(a) = &self.agent {
            a.clone()
        } else {
            let a = api::make_agent();
            self.agent = Some(a.clone());
            a
        }
    }

    fn put_mem_thread(&mut self, td: ThreadData) {
        let id = td.story.id;
        self.mem_threads.insert(id, td);
        self.mem_thread_order.retain(|x| *x != id);
        self.mem_thread_order.push(id);
        while self.mem_thread_order.len() > MAX_MEM_THREADS {
            let old = self.mem_thread_order.remove(0);
            self.mem_threads.remove(&old);
        }
    }

    fn put_mem_reader(&mut self, doc: ReaderDoc) {
        let url = doc.url.clone();
        self.mem_readers.insert(url.clone(), doc);
        self.mem_reader_order.retain(|x| x != &url);
        self.mem_reader_order.push(url);
        while self.mem_reader_order.len() > MAX_MEM_READERS {
            let old = self.mem_reader_order.remove(0);
            self.mem_readers.remove(&old);
        }
    }
}

thread_local! {
    static ST: Rc<RefCell<St>> = Rc::new(RefCell::new(St::default()));
    static TOAST: slint::Timer = slint::Timer::default();
}

fn st() -> Rc<RefCell<St>> {
    ST.with(|s| s.clone())
}

fn toast(ui: &Win, text: &str) {
    let g = ui.global::<HnG>();
    g.set_toast(text.into());
    let w = ui.as_weak();
    let msg = text.to_string();
    TOAST.with(|tm| {
        tm.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_millis(2400),
            move || {
                if let Some(ui) = w.upgrade() {
                    let g = ui.global::<HnG>();
                    if g.get_toast() == msg.as_str() {
                        g.set_toast("".into());
                    }
                }
            },
        );
    });
}

fn story_to_ui(s: &StoryItem, app_st: &AppState, now_ts: i64) -> HnStory {
    let read = app_st.read.contains_key(&s.id);
    let unseen = if s.is_comment { 0 } else { app_st.unseen_comments(s.id, s.comments) };
    HnStory {
        id: s.id as i32,
        story_id: s.story_id as i32,
        title: s.title.as_str().into(),
        domain: s.domain.as_str().into(),
        url: s.url.as_str().into(),
        author: s.author.as_str().into(),
        points: s.points,
        comments: s.comments,
        unseen,
        time: model::relative_time(s.time, now_ts).into(),
        flair: s.flair().into(),
        saved: app_st.is_saved(s.id),
        read,
        is_comment: s.is_comment,
        snippet: s.snippet.as_str().into(),
        has_url: s.has_external_url(),
    }
}

fn flat_to_ui(c: &FlatComment) -> HnComment {
    let links: Vec<HnLink> = c
        .links
        .iter()
        .map(|l| HnLink {
            label: l.label.as_str().into(),
            url: l.url.as_str().into(),
            hn_id: l.hn_id.unwrap_or(0) as i32,
        })
        .collect();
    HnComment {
        id: c.id as i32,
        depth: c.depth.min(6) as i32,
        author: c.author.as_str().into(),
        time: c.time_str.as_str().into(),
        text: c.text.as_str().into(),
        code: c.code.as_str().into(),
        links: ModelRc::new(VecModel::from(links)),
        is_op: c.is_op,
        collapsed: c.collapsed,
        hidden: c.hidden_count as i32,
        root_idx: c.root_idx as i32,
        is_root: c.is_root,
    }
}

fn push_feed(ui: &Win, s: &St) {
    let now_ts = model::now_unix();
    let g = ui.global::<HnG>();
    g.set_saved_count(s.state.saved.len() as i32);
    if s.feed == FeedKind::Saved {
        let rows: Vec<HnStory> = s
            .state
            .saved
            .iter()
            .map(|it| story_to_ui(it, &s.state, now_ts))
            .collect();
        g.set_stories(ModelRc::new(VecModel::from(rows)));
        g.set_has_more(false);
        g.set_feed_loading(false);
        g.set_feed_error("".into());
        return;
    }
    let cache = s.feeds.get(&s.feed);
    let rows: Vec<HnStory> = cache
        .map(|c| c.items.iter().map(|it| story_to_ui(it, &s.state, now_ts)).collect())
        .unwrap_or_default();
    let has_more = cache.map(|c| c.loaded_count < c.ids.len()).unwrap_or(false);
    g.set_stories(ModelRc::new(VecModel::from(rows)));
    g.set_has_more(has_more);
}

fn push_story_header(ui: &Win, story: &StoryItem, app_st: &AppState) {
    let now_ts = model::now_unix();
    let g = ui.global::<HnG>();
    g.set_active_story(story_to_ui(story, app_st, now_ts));
    if story.text_html.is_empty() {
        g.set_story_text("".into());
        g.set_story_code("".into());
        g.set_story_links(ModelRc::default());
    } else {
        let p = html::parse_hn_html(&story.text_html);
        g.set_story_text(p.text.into());
        g.set_story_code(p.code.into());
        let links: Vec<HnLink> = p
            .links
            .iter()
            .map(|l| HnLink {
                label: l.label.as_str().into(),
                url: l.url.as_str().into(),
                hn_id: l.hn_id.unwrap_or(0) as i32,
            })
            .collect();
        g.set_story_links(ModelRc::new(VecModel::from(links)));
    }
}

fn push_comments_full(ui: &Win, s: &mut St) {
    let now_ts = model::now_unix();
    let g = ui.global::<HnG>();
    let Some(td) = s.current_thread.as_ref() else {
        s.flat_comments.clear();
        g.set_comments(ModelRc::default());
        g.set_root_count(0);
        return;
    };
    let flat = model::flatten_comments(
        &td.comments,
        &s.collapsed,
        &td.story.author,
        s.comment_sort,
        &s.comment_filter,
        now_ts,
    );
    let root_count = flat.iter().filter(|c| c.is_root).count() as i32;
    let ui_rows: Vec<HnComment> = flat.iter().map(flat_to_ui).collect();
    s.flat_comments = flat;
    s.last_root_jump = None;
    g.set_comments(ModelRc::new(VecModel::from(ui_rows)));
    g.set_root_count(root_count);
    g.set_comment_sort(s.comment_sort.to_index());
}

fn push_reader_doc(ui: &Win, doc: &ReaderDoc) {
    let g = ui.global::<HnG>();
    g.set_reader_title(doc.title.as_str().into());
    g.set_reader_domain(doc.domain.as_str().into());
    g.set_reader_byline(doc.byline.as_str().into());
    g.set_reader_mins(doc.read_mins);
    g.set_reader_error("".into());
    g.set_reader_loading(false);
    let blocks: Vec<HnReaderBlock> = doc
        .blocks
        .iter()
        .map(|b| HnReaderBlock {
            kind: b.kind,
            text: b.text.as_str().into(),
        })
        .collect();
    g.set_reader_blocks(ModelRc::new(VecModel::from(blocks)));
}

fn push_recent_searches(ui: &Win, app_st: &AppState) {
    let v: Vec<SharedString> = app_st.recent_searches.iter().map(|x| x.as_str().into()).collect();
    ui.global::<HnG>().set_recent_searches(ModelRc::new(VecModel::from(v)));
}

fn push_user_profile(ui: &Win, prof: &UserProfile) {
    let now_ts = model::now_unix();
    let g = ui.global::<HnG>();
    g.set_user_name(prof.username.as_str().into());
    g.set_user_karma(prof.karma);
    g.set_user_created(model::format_created_date(prof.created).into());
    g.set_user_about(prof.about_text.as_str().into());
    g.set_user_loading(false);
    g.set_user_error("".into());
    let items: Vec<HnUserItem> = prof
        .recent
        .iter()
        .map(|a| HnUserItem {
            id: a.id as i32,
            story_id: a.story_id as i32,
            title: a.title.as_str().into(),
            snippet: a.snippet.as_str().into(),
            time: model::relative_time(a.time, now_ts).into(),
            points: a.points,
            is_comment: a.is_comment,
        })
        .collect();
    g.set_user_items(ModelRc::new(VecModel::from(items)));
}

pub fn apply_prefs(ui: &Win) {
    let tap = pref("hn_tap").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0).clamp(0, 2);
    let text_idx = pref("hn_text").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1).clamp(0, 2);
    let text_size = match text_idx {
        0 => 13,
        2 => 16,
        _ => 14,
    };
    let dim_read = pref("hn_dim_read").map(|v| v != "0").unwrap_or(true);
    let g = ui.global::<HnG>();
    g.set_text_size(text_size);
    g.set_dim_read(dim_read);
    let rc = st();
    let res = rc.try_borrow_mut().map(|mut s| {
        s.tap_pref = tap;
        s.dim_read = dim_read;
    });
    let _ = res;
}

fn load_feed(ui: &Win, kind: FeedKind, force: bool) {
    let g = ui.global::<HnG>();
    g.set_feed(kind.to_index());

    let (agent, need_fetch) = {
        let rc = st();
        let mut s = rc.borrow_mut();
        s.feed = kind;
        if kind == FeedKind::Saved {
            push_feed(ui, &s);
            return;
        }
        // Populate instantly from disk cache if this tab hasn't been touched yet.
        let cached_empty = s.feeds.get(&kind).map(|c| c.items.is_empty()).unwrap_or(true);
        if cached_empty {
            let disk = store::load_cached_feed(kind);
            if !disk.is_empty() {
                let entry = s.feeds.entry(kind).or_default();
                entry.items = disk;
            }
        }
        let already_fresh = s.feeds.get(&kind).map(|c| c.initialized).unwrap_or(false);
        push_feed(ui, &s);
        let a = s.agent();
        (a, force || !already_fresh)
    };

    if !need_fetch {
        g.set_feed_loading(false);
        g.set_feed_error("".into());
        return;
    }

    if !net_ok() {
        g.set_feed_loading(false);
        g.set_feed_error(tr("Network access is turned off for Hacker News").into());
        return;
    }

    let gen = FEED_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    g.set_feed_loading(true);
    g.set_feed_error("".into());
    let w = ui.as_weak();

    std::thread::spawn(move || {
        let ids = match api::fetch_feed_ids(&agent, kind) {
            Ok(v) => v,
            Err(e) => {
                let _ = slint::invoke_from_event_loop(move || {
                    if FEED_GEN.load(Ordering::SeqCst) != gen {
                        return;
                    }
                    if let Some(ui) = w.upgrade() {
                        let g = ui.global::<HnG>();
                        g.set_feed_loading(false);
                        let empty = g.get_stories().row_count() == 0;
                        if empty {
                            g.set_feed_error(e.into());
                        } else {
                            toast(&ui, &tr("Offline — showing saved stories"));
                        }
                    }
                });
                return;
            }
        };
        let end = PAGE_SIZE.min(ids.len());
        let items = api::fetch_stories(&agent, &ids[..end]);
        store::save_cached_feed(kind, &items);
        let _ = slint::invoke_from_event_loop(move || {
            if FEED_GEN.load(Ordering::SeqCst) != gen {
                return;
            }
            if let Some(ui) = w.upgrade() {
                let rc = st();
                let mut s = rc.borrow_mut();
                let entry = s.feeds.entry(kind).or_default();
                entry.ids = ids;
                entry.loaded_count = end;
                entry.items = items;
                entry.initialized = true;
                if s.feed == kind {
                    push_feed(&ui, &s);
                    let g = ui.global::<HnG>();
                    g.set_feed_loading(false);
                    g.set_feed_error("".into());
                    g.set_feed_scroll_gen(g.get_feed_scroll_gen() + if force { 1 } else { 0 });
                }
            }
        });
    });
}

fn load_more_feed(ui: &Win) {
    let (kind, agent, next_ids, next_end) = {
        let rc = st();
        let mut s = rc.borrow_mut();
        let kind = s.feed;
        if kind == FeedKind::Saved {
            return;
        }
        let Some(c) = s.feeds.get(&kind) else { return };
        if c.loaded_count >= c.ids.len() {
            return;
        }
        let end = (c.loaded_count + PAGE_SIZE).min(c.ids.len());
        let slice = c.ids[c.loaded_count..end].to_vec();
        let a = s.agent();
        (kind, a, slice, end)
    };
    if !net_ok() {
        toast(ui, &tr("Network access is turned off for Hacker News"));
        return;
    }
    let gen = FEED_GEN.load(Ordering::SeqCst);
    let g = ui.global::<HnG>();
    if g.get_loading_more() {
        return;
    }
    g.set_loading_more(true);
    let w = ui.as_weak();
    std::thread::spawn(move || {
        let more = api::fetch_stories(&agent, &next_ids);
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = w.upgrade() {
                let g = ui.global::<HnG>();
                g.set_loading_more(false);
                if FEED_GEN.load(Ordering::SeqCst) != gen {
                    return;
                }
                let rc = st();
                let mut s = rc.borrow_mut();
                if let Some(c) = s.feeds.get_mut(&kind) {
                    c.loaded_count = next_end;
                    for it in more {
                        if !c.items.iter().any(|x| x.id == it.id) {
                            c.items.push(it);
                        }
                    }
                    let saved_copy = c.items.clone();
                    store::save_cached_feed(kind, &saved_copy);
                }
                if s.feed == kind {
                    push_feed(&ui, &s);
                }
            }
        });
    });
}

fn find_story_by_id(s: &St, id: i64) -> Option<StoryItem> {
    if let Some(c) = s.feeds.get(&s.feed) {
        if let Some(it) = c.items.iter().find(|x| x.id == id) {
            return Some(it.clone());
        }
    }
    if let Some(it) = s.state.saved.iter().find(|x| x.id == id) {
        return Some(it.clone());
    }
    if let Some(it) = s.search_items.iter().find(|x| x.id == id || x.story_id == id) {
        return Some(it.clone());
    }
    for cache in s.feeds.values() {
        if let Some(it) = cache.items.iter().find(|x| x.id == id) {
            return Some(it.clone());
        }
    }
    None
}

fn open_story(ui: &Win, id: i64, force_mode: Option<i32>) {
    let story = {
        let rc = st();
        let s = rc.borrow();
        find_story_by_id(&s, id).unwrap_or_else(|| StoryItem {
            id,
            story_id: id,
            title: format!("HN #{id}"),
            ..Default::default()
        })
    };
    open_story_item(ui, story, force_mode);
}

fn open_story_item(ui: &Win, story: StoryItem, force_mode: Option<i32>) {
    let target_id = if story.is_comment && story.story_id > 0 { story.story_id } else { story.id };
    let mode = force_mode.unwrap_or_else(|| {
        let rc = st();
        let tap = rc.borrow().tap_pref;
        tap
    });
    if mode == 2 && story.has_external_url() {
        if let Some(h) = HOST.get() {
            (h.open_url)(ui, &story.url);
        }
        let rc = st();
        let mut s = rc.borrow_mut();
        s.state.mark_read(target_id, story.comments);
        store::save_state(&s.state);
        push_feed(ui, &s);
        return;
    }

    let detail_tab = if mode == 1 && story.has_external_url() { 1 } else { 0 };
    let g = ui.global::<HnG>();
    g.set_detail_open(true);
    g.set_detail_tab(detail_tab);
    g.set_in_thread_search(false);
    g.set_thread_filter("".into());
    g.set_thread_error("".into());
    g.set_reader_error("".into());
    g.set_reader_blocks(ModelRc::default());
    g.set_reader_title("".into());
    g.set_detail_scroll_gen(g.get_detail_scroll_gen() + 1);

    let (agent, had_mem, disk_cached) = {
        let rc = st();
        let mut s = rc.borrow_mut();
        s.current_story = Some(story.clone());
        s.collapsed.clear();
        s.comment_filter.clear();
        s.state.mark_read(target_id, story.comments);
        store::save_state(&s.state);
        push_feed(ui, &s);
        push_story_header(ui, &story, &s.state);

        if let Some(td) = s.mem_threads.get(&target_id).cloned() {
            s.current_thread = Some(td);
            push_comments_full(ui, &mut s);
            (s.agent(), true, false)
        } else {
            s.current_thread = None;
            s.flat_comments.clear();
            g.set_comments(ModelRc::default());
            g.set_root_count(0);
            let disk = store::load_cached_thread(target_id);
            if let Some(td) = disk {
                s.current_thread = Some(td.clone());
                s.put_mem_thread(td);
                push_comments_full(ui, &mut s);
                (s.agent(), false, true)
            } else {
                (s.agent(), false, false)
            }
        }
    };

    if detail_tab == 1 && story.has_external_url() {
        load_reader(ui, &story.url);
    }

    if !net_ok() {
        g.set_thread_loading(false);
        if !had_mem && !disk_cached {
            g.set_thread_error(tr("Network access is turned off for Hacker News").into());
        }
        return;
    }

    let gen = THREAD_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    g.set_thread_loading(true);
    let w = ui.as_weak();
    let agent_t = agent;
    std::thread::spawn(move || {
        let res = api::fetch_thread(&agent_t, target_id);
        let _ = slint::invoke_from_event_loop(move || {
            if THREAD_GEN.load(Ordering::SeqCst) != gen {
                return;
            }
            if let Some(ui) = w.upgrade() {
                let g = ui.global::<HnG>();
                g.set_thread_loading(false);
                match res {
                    Ok(td) => {
                        let save_td = td.clone();
                        std::thread::spawn(move || store::save_cached_thread(&save_td));
                        let rc = st();
                        let mut s = rc.borrow_mut();
                        let total = model::count_comments(&td.comments) as i32;
                        s.state.mark_read(target_id, total);
                        store::save_state(&s.state);
                        let cur_snap = if let Some(cur) = s.current_story.as_mut() {
                            if cur.id == target_id || cur.story_id == target_id {
                                if !td.story.title.is_empty() {
                                    cur.title = td.story.title.clone();
                                }
                                if !td.story.url.is_empty() {
                                    cur.url = td.story.url.clone();
                                    cur.domain = td.story.domain.clone();
                                }
                                if !td.story.text_html.is_empty() {
                                    cur.text_html = td.story.text_html.clone();
                                }
                                cur.comments = total;
                                cur.points = td.story.points.max(cur.points);
                                if cur.author.is_empty() {
                                    cur.author = td.story.author.clone();
                                }
                                Some(cur.clone())
                            } else {
                                None
                            }
                        } else {
                            None
                        };
                        if let Some(cur) = cur_snap.as_ref() {
                            push_story_header(&ui, cur, &s.state);
                        }
                        s.current_thread = Some(td.clone());
                        s.put_mem_thread(td);
                        push_comments_full(&ui, &mut s);
                        push_feed(&ui, &s);
                        g.set_thread_error("".into());
                    }
                    Err(e) => {
                        if !had_mem && !disk_cached {
                            g.set_thread_error(e.into());
                        }
                    }
                }
            }
        });
    });
}

fn load_reader(ui: &Win, url: &str) {
    let g = ui.global::<HnG>();
    if url.is_empty() {
        g.set_reader_loading(false);
        g.set_reader_error(tr("This story has no external article link").into());
        return;
    }
    let agent = {
        let rc = st();
        let mut s = rc.borrow_mut();
        if let Some(doc) = s.mem_readers.get(url).cloned() {
            push_reader_doc(ui, &doc);
            return;
        }
        s.agent()
    };
    if !net_ok() {
        g.set_reader_loading(false);
        g.set_reader_error(tr("Network access is turned off for Hacker News").into());
        return;
    }
    let gen = READER_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    g.set_reader_loading(true);
    g.set_reader_error("".into());
    g.set_reader_blocks(ModelRc::default());
    let target_url = url.to_string();
    let w = ui.as_weak();
    std::thread::spawn(move || {
        let res = reader::fetch_reader(&agent, &target_url);
        let _ = slint::invoke_from_event_loop(move || {
            if READER_GEN.load(Ordering::SeqCst) != gen {
                return;
            }
            if let Some(ui) = w.upgrade() {
                match res {
                    Ok(doc) => {
                        let rc = st();
                        rc.borrow_mut().put_mem_reader(doc.clone());
                        push_reader_doc(&ui, &doc);
                    }
                    Err(e) => {
                        let g = ui.global::<HnG>();
                        g.set_reader_loading(false);
                        g.set_reader_error(e.into());
                    }
                }
            }
        });
    });
}

/// Surgical collapse/expand: splices only the affected descendant slice in `VecModel`
/// so Slint preserves exact scroll position without rebuilding the entire comment list.
fn toggle_comment_collapse(ui: &Win, id: i64) {
    haptic(ui);
    let rc = st();
    let mut s = rc.borrow_mut();
    let Some(pos) = s.flat_comments.iter().position(|c| c.id == id) else { return };
    if !s.comment_filter.trim().is_empty() {
        return;
    }
    let g = ui.global::<HnG>();
    let model_rc = g.get_comments();
    let Some(vec_model) = model_rc.as_any().downcast_ref::<VecModel<HnComment>>() else {
        // Fallback: full refresh
        if s.collapsed.contains(&id) {
            s.collapsed.remove(&id);
        } else {
            s.collapsed.insert(id);
        }
        push_comments_full(ui, &mut s);
        return;
    };

    if s.collapsed.contains(&id) {
        // Expand: re-flatten this subtree and splice right after `pos`.
        s.collapsed.remove(&id);
        let Some(td) = s.current_thread.as_ref() else { return };
        let Some(node) = model::find_comment(&td.comments, id) else { return };
        let parent_depth = s.flat_comments[pos].depth;
        let parent_root = s.flat_comments[pos].root_idx;
        let now_ts = model::now_unix();
        let mut kids_flat = model::flatten_comments(
            &node.children,
            &s.collapsed,
            &td.story.author,
            s.comment_sort,
            "",
            now_ts,
        );
        for k in &mut kids_flat {
            k.depth += parent_depth + 1;
            k.root_idx = parent_root;
            k.is_root = false;
        }
        s.flat_comments[pos].collapsed = false;
        s.flat_comments[pos].hidden_count = 0;
        let updated_row = flat_to_ui(&s.flat_comments[pos]);
        vec_model.set_row_data(pos, updated_row);
        for (offset, k) in kids_flat.into_iter().enumerate() {
            vec_model.insert(pos + 1 + offset, flat_to_ui(&k));
            s.flat_comments.insert(pos + 1 + offset, k);
        }
    } else {
        // Collapse: remove every consecutive row with depth > parent depth.
        let parent_depth = s.flat_comments[pos].depth;
        let mut end = pos + 1;
        while end < s.flat_comments.len() && s.flat_comments[end].depth > parent_depth {
            end += 1;
        }
        let hidden = s
            .current_thread
            .as_ref()
            .and_then(|td| model::find_comment(&td.comments, id))
            .map(|n| n.descendant_count())
            .unwrap_or(end - pos - 1);
        s.collapsed.insert(id);
        s.flat_comments[pos].collapsed = true;
        s.flat_comments[pos].hidden_count = hidden;
        vec_model.set_row_data(pos, flat_to_ui(&s.flat_comments[pos]));
        for _ in (pos + 1)..end {
            vec_model.remove(pos + 1);
            s.flat_comments.remove(pos + 1);
        }
    }
}

fn collapse_root_of(ui: &Win, id: i64) {
    let root_id = {
        let rc = st();
        let s = rc.borrow();
        s.current_thread.as_ref().and_then(|td| model::find_root_id(&td.comments, id))
    };
    if let Some(rid) = root_id {
        let already = st().borrow().collapsed.contains(&rid);
        if !already {
            toggle_comment_collapse(ui, rid);
        }
        toast(ui, &tr("Thread collapsed"));
    }
}

fn toggle_collapse_all(ui: &Win) {
    haptic(ui);
    let rc = st();
    let mut s = rc.borrow_mut();
    let Some(td) = s.current_thread.as_ref() else { return };
    let rids = model::root_ids(&td.comments);
    if rids.is_empty() {
        return;
    }
    let all_collapsed = rids.iter().all(|id| s.collapsed.contains(id));
    if all_collapsed {
        s.collapsed.clear();
        toast(ui, &tr("All expanded"));
    } else {
        for id in rids {
            s.collapsed.insert(id);
        }
        toast(ui, &tr("All collapsed"));
    }
    push_comments_full(ui, &mut s);
}

fn run_search(ui: &Win, query: &str) {
    let q = query.trim().to_string();
    let g = ui.global::<HnG>();
    if q.is_empty() {
        g.set_search_results(ModelRc::default());
        g.set_search_loading(false);
        g.set_search_error("".into());
        return;
    }
    if !net_ok() {
        g.set_search_loading(false);
        g.set_search_error(tr("Network access is turned off for Hacker News").into());
        return;
    }
    let (agent, sort, filter) = {
        let rc = st();
        let mut s = rc.borrow_mut();
        s.state.push_search(&q);
        store::save_state(&s.state);
        push_recent_searches(ui, &s.state);
        (s.agent(), s.search_sort, s.search_filter)
    };
    let gen = SEARCH_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    g.set_search_loading(true);
    g.set_search_error("".into());
    let w = ui.as_weak();
    std::thread::spawn(move || {
        let res = api::search_hn(&agent, &q, sort, filter);
        let _ = slint::invoke_from_event_loop(move || {
            if SEARCH_GEN.load(Ordering::SeqCst) != gen {
                return;
            }
            if let Some(ui) = w.upgrade() {
                let g = ui.global::<HnG>();
                g.set_search_loading(false);
                match res {
                    Ok(items) => {
                        let now_ts = model::now_unix();
                        let rc = st();
                        let mut s = rc.borrow_mut();
                        let rows: Vec<HnStory> = items
                            .iter()
                            .map(|it| story_to_ui(it, &s.state, now_ts))
                            .collect();
                        s.search_items = items;
                        g.set_search_results(ModelRc::new(VecModel::from(rows)));
                        g.set_search_error("".into());
                    }
                    Err(e) => g.set_search_error(e.into()),
                }
            }
        });
    });
}

fn open_user(ui: &Win, username: &str) {
    let uname = username.trim().to_string();
    if uname.is_empty() || uname == "[deleted]" {
        return;
    }
    let g = ui.global::<HnG>();
    g.set_user_open(true);
    g.set_user_name(uname.as_str().into());
    g.set_user_karma(0);
    g.set_user_created("".into());
    g.set_user_about("".into());
    g.set_user_items(ModelRc::default());
    g.set_user_error("".into());

    if !net_ok() {
        g.set_user_loading(false);
        g.set_user_error(tr("Network access is turned off for Hacker News").into());
        return;
    }
    let agent = st().borrow_mut().agent();
    let gen = USER_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    g.set_user_loading(true);
    let w = ui.as_weak();
    std::thread::spawn(move || {
        let res = api::fetch_user(&agent, &uname);
        let _ = slint::invoke_from_event_loop(move || {
            if USER_GEN.load(Ordering::SeqCst) != gen {
                return;
            }
            if let Some(ui) = w.upgrade() {
                match res {
                    Ok(prof) => push_user_profile(&ui, &prof),
                    Err(e) => {
                        let g = ui.global::<HnG>();
                        g.set_user_loading(false);
                        g.set_user_error(e.into());
                    }
                }
            }
        });
    });
}

pub fn wire(ui: &Win) {
    let g = ui.global::<HnG>();

    let w = ui.as_weak();
    g.on_opened(move || {
        let Some(ui) = w.upgrade() else { return };
        apply_prefs(&ui);
        let already = {
            let rc = st();
            let mut s = rc.borrow_mut();
            if !s.started {
                s.started = true;
                s.state = store::load_state();
                push_recent_searches(&ui, &s.state);
                false
            } else {
                true
            }
        };
        if !already {
            load_feed(&ui, FeedKind::Top, false);
        } else {
            let rc = st();
            let s = rc.borrow();
            push_feed(&ui, &s);
        }
    });

    let w = ui.as_weak();
    g.on_select_feed(move |idx| {
        let Some(ui) = w.upgrade() else { return };
        haptic(&ui);
        load_feed(&ui, FeedKind::from_index(idx), false);
    });

    let w = ui.as_weak();
    g.on_refresh_feed(move || {
        let Some(ui) = w.upgrade() else { return };
        haptic(&ui);
        let kind = st().borrow().feed;
        load_feed(&ui, kind, true);
    });

    let w = ui.as_weak();
    g.on_load_more(move || {
        let Some(ui) = w.upgrade() else { return };
        load_more_feed(&ui);
    });

    let w = ui.as_weak();
    g.on_open_story(move |id, force_mode| {
        let Some(ui) = w.upgrade() else { return };
        haptic(&ui);
        let fm = if force_mode < 0 { None } else { Some(force_mode) };
        open_story(&ui, id as i64, fm);
    });

    let w = ui.as_weak();
    g.on_close_detail(move || {
        let Some(ui) = w.upgrade() else { return };
        ui.global::<HnG>().set_detail_open(false);
    });

    let w = ui.as_weak();
    g.on_set_detail_tab(move |tab| {
        let Some(ui) = w.upgrade() else { return };
        haptic(&ui);
        ui.global::<HnG>().set_detail_tab(tab);
        if tab == 1 {
            let url = st().borrow().current_story.as_ref().map(|s| s.url.clone()).unwrap_or_default();
            load_reader(&ui, &url);
        }
    });

    let w = ui.as_weak();
    g.on_refresh_thread(move || {
        let Some(ui) = w.upgrade() else { return };
        haptic(&ui);
        let story = st().borrow().current_story.clone();
        if let Some(s) = story {
            open_story_item(&ui, s, Some(0));
        }
    });

    let w = ui.as_weak();
    g.on_toggle_save(move |id| {
        let Some(ui) = w.upgrade() else { return };
        haptic(&ui);
        let rc = st();
        let mut s = rc.borrow_mut();
        let target = if let Some(cur) = s.current_story.as_ref().filter(|x| x.id == id as i64) {
            cur.clone()
        } else if let Some(it) = find_story_by_id(&s, id as i64) {
            it
        } else {
            return;
        };
        let saved = s.state.toggle_saved(&target);
        store::save_state(&s.state);
        if let Some(cur) = s.current_story.as_ref().filter(|x| x.id == id as i64) {
            push_story_header(&ui, cur, &s.state);
        }
        push_feed(&ui, &s);
        toast(&ui, &tr(if saved { "Saved for later" } else { "Removed from Saved" }));
    });

    let w = ui.as_weak();
    g.on_toggle_comment(move |id| {
        let Some(ui) = w.upgrade() else { return };
        toggle_comment_collapse(&ui, id as i64);
    });

    let w = ui.as_weak();
    g.on_comment_menu(move |id| {
        let Some(ui) = w.upgrade() else { return };
        haptic(&ui);
        let author = {
            let rc = st();
            let mut s = rc.borrow_mut();
            s.action_comment_id = id as i64;
            s.flat_comments
                .iter()
                .find(|c| c.id == id as i64)
                .map(|c| c.author.clone())
                .unwrap_or_default()
        };
        let g = ui.global::<HnG>();
        g.set_action_author(author.into());
        g.set_action_open(true);
    });

    let w = ui.as_weak();
    g.on_comment_action(move |action| {
        let Some(ui) = w.upgrade() else { return };
        ui.global::<HnG>().set_action_open(false);
        let cid = st().borrow().action_comment_id;
        let info = st()
            .borrow()
            .flat_comments
            .iter()
            .find(|c| c.id == cid)
            .map(|c| (c.author.clone(), c.text.clone(), c.code.clone()));
        match action {
            // 0: collapse root thread
            0 => collapse_root_of(&ui, cid),
            // 1: copy comment text
            1 => {
                if let Some((_, text, code)) = info {
                    let full = if code.is_empty() {
                        text
                    } else if text.is_empty() {
                        code
                    } else {
                        format!("{text}\n\n{code}")
                    };
                    if let Some(h) = HOST.get() {
                        (h.copy)(&full);
                    }
                    toast(&ui, &tr("Copied"));
                }
            }
            // 2: share comment link
            2 => {
                let url = format!("https://news.ycombinator.com/item?id={cid}");
                let title = info.map(|(a, _, _)| format!("Comment by {a}")).unwrap_or_else(|| "Hacker News".into());
                if let Some(h) = HOST.get() {
                    (h.share)(&ui, &title, &url);
                }
            }
            // 3: open author profile
            3 => {
                if let Some((author, _, _)) = info {
                    open_user(&ui, &author);
                }
            }
            _ => {}
        }
    });

    let w = ui.as_weak();
    g.on_set_comment_sort(move |idx| {
        let Some(ui) = w.upgrade() else { return };
        haptic(&ui);
        let rc = st();
        let mut s = rc.borrow_mut();
        s.comment_sort = CommentSort::from_index(idx);
        push_comments_full(&ui, &mut s);
    });

    let w = ui.as_weak();
    g.on_set_thread_filter(move |q| {
        let Some(ui) = w.upgrade() else { return };
        let rc = st();
        let mut s = rc.borrow_mut();
        s.comment_filter = q.to_string();
        push_comments_full(&ui, &mut s);
    });

    let w = ui.as_weak();
    g.on_collapse_all(move || {
        let Some(ui) = w.upgrade() else { return };
        toggle_collapse_all(&ui);
    });

    let w = ui.as_weak();
    g.on_jump_root(move |dir| {
        let Some(ui) = w.upgrade() else { return };
        haptic(&ui);
        let target = {
            let rc = st();
            let mut s = rc.borrow_mut();
            let roots: Vec<usize> = s
                .flat_comments
                .iter()
                .enumerate()
                .filter(|(_, c)| c.is_root)
                .map(|(i, _)| i)
                .collect();
            if roots.is_empty() {
                None
            } else {
                let next_pos = match s.last_root_jump {
                    None => if dir >= 0 { 0 } else { roots.len() - 1 },
                    Some(prev_row) => {
                        let cur_idx = roots.iter().position(|&r| r >= prev_row).unwrap_or(0);
                        if dir >= 0 {
                            (cur_idx + 1) % roots.len()
                        } else if cur_idx == 0 {
                            roots.len() - 1
                        } else {
                            cur_idx - 1
                        }
                    }
                };
                let row = roots[next_pos];
                s.last_root_jump = Some(row);
                Some(row)
            }
        };
        if let Some(row) = target {
            let g = ui.global::<HnG>();
            g.set_jump_row(row as i32);
            g.set_jump_gen(g.get_jump_gen() + 1);
        }
    });

    let w = ui.as_weak();
    g.on_open_url(move |url| {
        let Some(ui) = w.upgrade() else { return };
        let u = url.to_string();
        if let Some(hn_id) = model::parse_hn_item_id(&u) {
            open_story(&ui, hn_id, Some(0));
            return;
        }
        if !u.is_empty() {
            if let Some(h) = HOST.get() {
                (h.open_url)(&ui, &u);
            }
        }
    });

    let w = ui.as_weak();
    g.on_share_story(move |mode| {
        let Some(ui) = w.upgrade() else { return };
        let story = st().borrow().current_story.clone();
        if let Some(s) = story {
            let url = if mode == 1 && s.has_external_url() { s.url.clone() } else { s.hn_url() };
            if let Some(h) = HOST.get() {
                (h.share)(&ui, &s.title, &url);
            }
        }
    });

    let w = ui.as_weak();
    g.on_bump_text(move |delta| {
        let Some(ui) = w.upgrade() else { return };
        haptic(&ui);
        let g = ui.global::<HnG>();
        let next = (g.get_text_size() + delta).clamp(12, 20);
        g.set_text_size(next);
    });

    let w = ui.as_weak();
    g.on_open_search(move || {
        let Some(ui) = w.upgrade() else { return };
        let g = ui.global::<HnG>();
        g.set_search_open(true);
    });

    let w = ui.as_weak();
    g.on_run_search(move |q| {
        let Some(ui) = w.upgrade() else { return };
        run_search(&ui, &q);
    });

    let w = ui.as_weak();
    g.on_set_search_sort(move |idx| {
        let Some(ui) = w.upgrade() else { return };
        haptic(&ui);
        st().borrow_mut().search_sort = SearchSort::from_index(idx);
        let g = ui.global::<HnG>();
        g.set_search_sort(idx);
        let q = g.get_search_query().to_string();
        if !q.trim().is_empty() {
            run_search(&ui, &q);
        }
    });

    let w = ui.as_weak();
    g.on_set_search_filter(move |idx| {
        let Some(ui) = w.upgrade() else { return };
        haptic(&ui);
        st().borrow_mut().search_filter = SearchFilter::from_index(idx);
        let g = ui.global::<HnG>();
        g.set_search_filter(idx);
        let q = g.get_search_query().to_string();
        if !q.trim().is_empty() {
            run_search(&ui, &q);
        }
    });

    let w = ui.as_weak();
    g.on_open_user(move |uname| {
        let Some(ui) = w.upgrade() else { return };
        haptic(&ui);
        open_user(&ui, &uname);
    });

    let w = ui.as_weak();
    g.on_open_settings(move || {
        let Some(ui) = w.upgrade() else { return };
        if let Some(h) = HOST.get() {
            (h.settings)(&ui);
        }
    });
}

pub fn clear_cache(ui: &Win) {
    store::clear_cache();
    let rc = st();
    let mut s = rc.borrow_mut();
    s.state.read.clear();
    s.state.read_order.clear();
    s.mem_threads.clear();
    s.mem_thread_order.clear();
    s.mem_readers.clear();
    s.mem_reader_order.clear();
    store::save_state(&s.state);
    push_feed(ui, &s);
}

pub fn cache_kb() -> u64 {
    store::cache_kb()
}

pub fn forget() {
    store::forget_all();
    let rc = st();
    let _ = rc.try_borrow_mut().map(|mut s| {
        *s = St::default();
    });
}

/// Populates rich sample data for headless screenshots (`cheip-screens`).
pub fn demo(ui: &Win, mode: &str) {
    let now = model::now_unix();
    let stories = vec![
        StoryItem {
            id: 420101,
            story_id: 420101,
            title: "Show HN: Cheip HN – A 60fps native Rust & Slint reader for small phones".into(),
            url: "https://cheipstudio.org/hn-client".into(),
            domain: "cheipstudio.org".into(),
            author: "emma".into(),
            points: 384,
            comments: 142,
            time: now - 3600 * 3,
            kind: "story".into(),
            text_html: "We built a lightweight Hacker News client in pure Rust and Slint for phones with 1 GB of RAM.<p>No webviews, zero idle timers, and instant stale-while-revalidate caching.".into(),
            ..Default::default()
        },
        StoryItem {
            id: 420102,
            story_id: 420102,
            title: "Understanding GPU command batching on Adreno 506 with Freedreno".into(),
            url: "https://docs.mesa3d.org/drivers/freedreno.html".into(),
            domain: "docs.mesa3d.org".into(),
            author: "tomas".into(),
            points: 251,
            comments: 68,
            time: now - 3600 * 5,
            kind: "story".into(),
            ..Default::default()
        },
        StoryItem {
            id: 420103,
            story_id: 420103,
            title: "Ask HN: What small native Linux apps do you miss most on a phone?".into(),
            url: String::new(),
            domain: String::new(),
            author: "marta".into(),
            points: 196,
            comments: 214,
            time: now - 3600 * 7,
            kind: "story".into(),
            text_html: "Switching to a mainline Linux phone daily and curious which focused, offline-friendly utilities make the biggest quality-of-life difference.".into(),
            ..Default::default()
        },
        StoryItem {
            id: 420104,
            story_id: 420104,
            title: "Fast incremental layout without blurred drop shadows".into(),
            url: "https://github.com/slint-ui/slint".into(),
            domain: "github.com/slint-ui".into(),
            author: "olivier".into(),
            points: 147,
            comments: 39,
            time: now - 3600 * 10,
            kind: "story".into(),
            ..Default::default()
        },
        StoryItem {
            id: 420105,
            story_id: 420105,
            title: "Why sqlite WAL mode beats bespoke JSON caches for mobile feeds".into(),
            url: "https://sqlite.org/wal.html".into(),
            domain: "sqlite.org".into(),
            author: "nina".into(),
            points: 98,
            comments: 44,
            time: now - 3600 * 14,
            kind: "story".into(),
            ..Default::default()
        },
        StoryItem {
            id: 420106,
            story_id: 420106,
            title: "PostmarketOS (YC S25) is hiring embedded kernel engineers".into(),
            url: "https://postmarketos.org/jobs".into(),
            domain: "postmarketos.org".into(),
            author: "pmos_bot".into(),
            points: 1,
            comments: 0,
            time: now - 3600 * 16,
            kind: "job".into(),
            ..Default::default()
        },
    ];

    let comments = vec![
        CommentNode {
            id: 500001,
            author: "tomas".into(),
            time: now - 3600 * 2,
            text_html: "Avoiding intermediate blur passes is such an underrated win on mobile GPUs.<p>&gt; No webviews, zero idle timers<p>This alone makes scrolling feel noticeably sharper than Electron or WebView wrappers. Check out <a href=\"https://docs.mesa3d.org/drivers/freedreno.html\">Mesa Freedreno notes</a> for more tips.".into(),
            children: vec![
                CommentNode {
                    id: 500002,
                    author: "emma".into(),
                    time: now - 3600,
                    text_html: "Totally agree! We also keep icon paths cached and splice collapsed comment slices directly in VecModel so scroll position never jumps.<pre><code>vec_model.set_row_data(pos, row);\nvec_model.remove(pos + 1);</code></pre>".into(),
                    children: vec![
                        CommentNode {
                            id: 500003,
                            author: "marta".into(),
                            time: now - 1800,
                            text_html: "The +N unseen comment badge on the feed card is a fantastic quality-of-life touch too.".into(),
                            children: vec![],
                        },
                    ],
                },
            ],
        },
        CommentNode {
            id: 500004,
            author: "olivier".into(),
            time: now - 3600 * 2 + 900,
            text_html: "How does Reader Mode handle pages with heavy JavaScript? Falling back cleanly to the system browser is usually the best experience.".into(),
            children: vec![
                CommentNode {
                    id: 500005,
                    author: "nina".into(),
                    time: now - 2400,
                    text_html: "It extracts semantic article blocks and rejects pages under 40 words with a one-tap Open in Browser button.".into(),
                    children: vec![],
                },
            ],
        },
        CommentNode {
            id: 500006,
            author: "dario".into(),
            time: now - 600,
            text_html: "Collapsed thread sample: tap any comment body to fold its replies away immediately.".into(),
            children: vec![
                CommentNode {
                    id: 500007,
                    author: "sara".into(),
                    time: now - 400,
                    text_html: "Hidden reply one.".into(),
                    children: vec![],
                },
                CommentNode {
                    id: 500008,
                    author: "luca".into(),
                    time: now - 200,
                    text_html: "Hidden reply two.".into(),
                    children: vec![],
                },
            ],
        },
    ];

    let td = ThreadData {
        story: stories[0].clone(),
        comments,
        fetched_at: now,
    };

    let reader_doc = ReaderDoc {
        url: stories[0].url.clone(),
        title: "Designing a 60fps Hacker News Client for Small Linux Phones".into(),
        domain: "cheipstudio.org".into(),
        byline: "Emma".into(),
        read_mins: 4,
        blocks: vec![
            super::model::ReaderBlock {
                kind: 1,
                text: "Reading Hacker News on a pocketable Linux phone should feel instant, calm, and effortless. When the interface renders directly in Rust and Slint without embedding a heavyweight browser engine, every scroll frame stays crisp even on a modest Snapdragon 625.".into(),
            },
            super::model::ReaderBlock {
                kind: 0,
                text: "Zero-jitter comment folding".into(),
            },
            super::model::ReaderBlock {
                kind: 1,
                text: "Instead of rebuilding the entire discussion tree whenever you fold a thread, Cheip HN splices only the affected descendant slice inside Slint's VecModel. Your reading position never shifts, and the collapse animation stays out of your way.".into(),
            },
            super::model::ReaderBlock {
                kind: 2,
                text: "Great mobile software disappears behind the conversation. Speed is the foundation of comfort.".into(),
            },
            super::model::ReaderBlock {
                kind: 3,
                text: "let flat = flatten_comments(&tree, &collapsed, op, sort, \"\", now);\n// O(1) splice keeps scroll position locked".into(),
            },
            super::model::ReaderBlock {
                kind: 4,
                text: "Stale-while-revalidate caching opens your front page in zero milliseconds.".into(),
            },
            super::model::ReaderBlock {
                kind: 4,
                text: "Full Material 3 accent and light/dark theme harmony with the rest of Cheip OS.".into(),
            },
        ],
    };

    let prof = UserProfile {
        username: "emma".into(),
        karma: 4280,
        created: now - 86_400 * 365 * 5,
        about_text: "Building lightweight mobile Linux software, tinkering with Freedreno, and enjoying fast native UIs.".into(),
        recent: vec![
            super::model::UserActivity {
                id: 420101,
                story_id: 420101,
                title: stories[0].title.clone(),
                snippet: String::new(),
                time: now - 3600 * 3,
                points: 384,
                is_comment: false,
            },
            super::model::UserActivity {
                id: 500002,
                story_id: 420101,
                title: stories[0].title.clone(),
                snippet: "Totally agree! We also keep icon paths cached and splice collapsed comment slices directly in VecModel.".into(),
                time: now - 3600,
                points: 0,
                is_comment: true,
            },
        ],
    };

    {
        let rc = st();
        let mut s = rc.borrow_mut();
        s.started = true;
        s.feed = FeedKind::Top;
        s.state.saved = vec![stories[0].clone()];
        s.state.mark_read(420102, 56);
        s.state.mark_read(420105, 44);
        s.state.recent_searches = vec!["rust".into(), "freedreno".into(), "postmarketos".into()];
        let entry = s.feeds.entry(FeedKind::Top).or_default();
        entry.items = stories.clone();
        entry.ids = stories.iter().map(|x| x.id).collect();
        entry.loaded_count = stories.len();
        entry.initialized = true;
        s.current_story = Some(stories[0].clone());
        s.current_thread = Some(td.clone());
        s.collapsed.clear();
        s.collapsed.insert(500006);
        s.comment_filter.clear();
        s.search_items = vec![stories[0].clone(), stories[1].clone()];
        push_feed(ui, &s);
        push_recent_searches(ui, &s.state);
        push_story_header(ui, &stories[0], &s.state);
        push_comments_full(ui, &mut s);
    }

    let g = ui.global::<HnG>();
    g.set_text_size(14);
    g.set_dim_read(true);
    g.set_feed_loading(false);
    g.set_thread_loading(false);
    g.set_search_open(false);
    g.set_user_open(false);
    g.set_action_open(false);

    match mode {
        "thread" => {
            g.set_detail_open(true);
            g.set_detail_tab(0);
        }
        "reader" => {
            g.set_detail_open(true);
            g.set_detail_tab(1);
            push_reader_doc(ui, &reader_doc);
        }
        "search" => {
            g.set_detail_open(false);
            g.set_search_open(true);
            g.set_search_query("freedreno".into());
            let now_ts = model::now_unix();
            let rc = st();
            let s = rc.borrow();
            let rows: Vec<HnStory> = s
                .search_items
                .iter()
                .map(|it| story_to_ui(it, &s.state, now_ts))
                .collect();
            g.set_search_results(ModelRc::new(VecModel::from(rows)));
        }
        "user" => {
            g.set_detail_open(true);
            g.set_detail_tab(0);
            push_user_profile(ui, &prof);
            g.set_user_open(true);
        }
        _ => {
            g.set_detail_open(false);
        }
    }
}
