//! Hacker News inside the shell: modules live in apps/hn/src.
//! Here only what ties it to the system: translations, browser link launch,
//! share sheet, clipboard, network permission, preferences, haptics.
#[path = "../../apps/hn/src/api.rs"]
mod api;
#[path = "../../apps/hn/src/html.rs"]
mod html;
#[path = "../../apps/hn/src/model.rs"]
mod model;
#[path = "../../apps/hn/src/reader.rs"]
mod reader;
#[path = "../../apps/hn/src/store.rs"]
mod store;
#[path = "../../apps/hn/src/ui.rs"]
mod ui;

pub type Win = crate::AppWindow;

pub fn wire(ui: &Win) {
    let _ = ui::HOST.set(ui::Host {
        tr: crate::i18n::tr,
        open_url: |ui, url| crate::ctl_wl::open_url(ui, url),
        share: |ui, title, text| crate::ctl_share::share(ui, title, text),
        copy: crate::controller::clip_copied,
        net_ok: || crate::perms::allowed("hn", "net"),
        pref: |k| {
            crate::controller::shared()
                .and_then(|st| st.try_borrow().ok().and_then(|s| s.store.data.prefs.get(k).cloned()))
        },
        settings: |ui| slint::ComponentHandle::global::<crate::Shell>(ui).invoke_app_info("hn".into()),
        haptic: |ui| slint::ComponentHandle::global::<crate::Shell>(ui).invoke_haptic(),
    });
    ui::wire(ui);
}

pub fn reapply(ui: &Win) {
    ui::apply_prefs(ui);
}

pub fn cache_kb() -> u64 {
    ui::cache_kb()
}

pub fn clear_cache(ui: &Win) {
    ui::clear_cache(ui);
}

pub fn forget() {
    ui::forget();
}

pub fn preview(ui: &Win, mode: &str) {
    ui::demo(ui, mode);
}
