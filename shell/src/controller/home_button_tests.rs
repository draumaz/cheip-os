// Exercise the real Slint bindings and controller, with no device I/O.
use super::{on_key, touch_feedback_ms, wire};
use crate::keys::{HomeGesture::*, Key::*};
use crate::store::{Data, Store};
use crate::{
    AppOpts, AppWindow, Clock, Nova, Phone, ScreenId, Settings, Setup, ShareG, Shell, SimG, Sys,
};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, Model};
use std::rc::Rc;

struct Headless;

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

#[test]
fn recents_preview_fits_all_display_sizes_and_respects_rotation() {
    use slint::platform::WindowEvent;
    use slint::PhysicalSize;

    slint::platform::set_platform(Box::new(Headless)).unwrap();
    let ui = AppWindow::new().unwrap();
    let window = ui.window();
    for scale_factor in [1.75, 2.0, 2.16] {
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor });
        window.set_size(PhysicalSize::new(720, 1280));
        assert!(ui.invoke_preview_fits(360, 640, 52., 52.));
        assert!(ui.invoke_preview_fits(360, 640, 187.2, 247.104));
        assert!(!ui.invoke_preview_fits(359, 640, 52., 52.));
        assert!(!ui.invoke_preview_fits(640, 360, 52., 52.));
        assert!(!ui.invoke_preview_fits(0, 0, 52., 52.));

        window.set_size(PhysicalSize::new(1280, 720));
        assert!(ui.invoke_preview_fits(640, 360, 224., 126.));
        assert!(!ui.invoke_preview_fits(640, 360, 52., 52.));
        assert!(!ui.invoke_preview_fits(360, 640, 224., 126.));
    }
}

#[test]
fn physical_navigation_requires_an_available_selected_button_and_an_unlocked_screen() {
    slint::platform::set_platform(Box::new(Headless)).unwrap();
    let ui = AppWindow::new().unwrap();
    let shell = ui.global::<Shell>();
    shell.set_show_splash(false);
    let mut data = Data::first_start();
    data.prefs.insert("p_nav_buttons".into(), "3".into());
    let state = wire(
        &ui,
        Store::memory(data),
        chrono::Local::now().naive_local(),
        false,
    );
    let sys = ui.global::<Sys>();
    shell.set_screen(ScreenId::Home);
    let has_row = || {
        ui.global::<Settings>()
            .get_rows()
            .iter()
            .any(|r| r.key == "navbtn:3")
    };
    let settings = ui.global::<Settings>();
    settings.invoke_open_page("gestures".into());

    // At startup a saved selection alone cannot hide the pill.
    assert!(sys.get_gesture_nav());
    assert!(!has_row());
    on_key(HomeButton(Hold));
    assert_eq!(shell.get_screen(), ScreenId::Home);
    on_key(HomeButtonAvailable(true));
    assert!(has_row());
    assert!(sys.get_home_button_active());
    assert!(!sys.get_gesture_nav());
    assert!(!sys.get_nav_buttons());

    assert!(touch_feedback_ms(&ui, false).is_some());
    sys.invoke_pref("touch_strength".into(), 2);
    assert_eq!(touch_feedback_ms(&ui, false), Some(55));
    sys.invoke_pref("touchvib".into(), 0);
    assert_eq!(touch_feedback_ms(&ui, false), None);
    // Disabling feedback must leave navigation enabled.
    shell.set_controls_open(true);
    shell.set_volume_hud(true);
    on_key(HomeButton(Swipe));
    assert!(!shell.get_volume_hud());
    assert!(shell.get_controls_open());
    on_key(HomeButton(Swipe));
    assert!(!shell.get_controls_open());
    let hints = Rc::new(std::cell::Cell::new(0));
    ui.on_start_recents({
        let hints = hints.clone();
        move || hints.set(hints.get() + 1)
    });
    ui.global::<AppOpts>().set_open(true);
    on_key(HomeButton(Hold));
    assert!(!ui.global::<AppOpts>().get_open());
    assert_eq!(shell.get_screen(), ScreenId::Switcher);
    on_key(HomeButton(Hold));
    assert_eq!(shell.get_screen(), ScreenId::Switcher);
    on_key(HomeButton(Swipe));
    assert_eq!(shell.get_screen(), ScreenId::Home);
    assert_eq!(hints.get(), 0, "unscaled navigation");
    ui.set_scaled_transitions(true);
    sys.set_eco_on(true);
    on_key(HomeButton(Hold));
    assert_eq!(shell.get_screen(), ScreenId::Switcher);
    assert_eq!(hints.get(), 0, "Battery Saver");
    on_key(HomeButton(Swipe));
    sys.set_eco_on(false);
    on_key(HomeButton(Hold));
    on_key(HomeButton(Hold));
    assert_eq!(hints.get(), 1, "one hint per entry");
    on_key(HomeButton(Swipe));
    ui.set_scaled_transitions(false);
    // Back inside an app should pop just one page.
    shell.set_app_id("settings".into());
    shell.set_app_open(true);
    crate::ctl_settings::go(&ui, "display");
    settings.invoke_row_clicked("nav:gestures".into());
    assert!(has_row());
    let gestures_page = settings.get_page();
    assert_ne!(gestures_page, "display");
    ui.global::<ShareG>().set_open(true);
    on_key(HomeButton(Swipe));
    assert!(!ui.global::<ShareG>().get_open());
    assert_eq!(settings.get_page(), gestures_page);
    on_key(HomeButton(Swipe));
    assert_eq!(settings.get_page(), "display");
    assert!(shell.get_app_open());
    on_key(HomeButton(Tap));
    assert!(!shell.get_app_open());
    assert_eq!(shell.get_screen(), ScreenId::Home);

    sys.invoke_pref("touchvib".into(), 1);
    sys.set_haptics_paused(true);
    assert_eq!(touch_feedback_ms(&ui, false), None);
    shell.set_screen(ScreenId::Lock);
    on_key(HomeButton(Tap));
    on_key(HomeButton(Hold));
    on_key(HomeButton(Swipe));
    assert_eq!(shell.get_screen(), ScreenId::Lock);
    shell.set_screen(ScreenId::Home);
    shell.set_screen_off(true);
    on_key(HomeButton(Hold));
    shell.set_screen_off(false);
    ui.global::<Setup>().set_show(true);
    on_key(HomeButton(Hold));
    ui.global::<Setup>().set_show(false);
    assert_eq!(shell.get_screen(), ScreenId::Home);

    shell.set_power_menu(true);
    on_key(HomeButton(Hold));
    shell.set_power_menu(false);
    ui.global::<Phone>().set_incoming(true);
    on_key(HomeButton(Hold));
    ui.global::<Phone>().set_incoming(false);
    ui.global::<Phone>().set_in_call(true);
    on_key(HomeButton(Hold));
    ui.global::<Phone>().set_in_call(false);
    ui.global::<Nova>().set_call_full(true);
    ui.global::<Nova>().set_call_on(true);
    on_key(HomeButton(Hold));
    ui.global::<Nova>().set_call_on(false);
    ui.global::<Nova>().set_call_full(false);
    ui.global::<SimG>().set_shown(true);
    on_key(HomeButton(Hold));
    ui.global::<SimG>().set_shown(false);
    ui.global::<Clock>().set_ringing(true);
    on_key(HomeButton(Hold));
    ui.global::<Clock>().set_ringing(false);
    shell.set_show_splash(true);
    on_key(HomeButton(Hold));
    shell.set_show_splash(false);
    assert_eq!(shell.get_screen(), ScreenId::Home);

    settings.invoke_open_page("gestures".into());
    assert!(has_row());
    on_key(HomeButtonAvailable(false));
    assert!(sys.get_gesture_nav());
    assert!(!has_row());
    on_key(HomeButtonAvailable(true));
    assert!(!sys.get_gesture_nav());
    for mode in [0, 1, 2] {
        sys.invoke_pref("nav_buttons".into(), mode);
        on_key(HomeButton(Hold));
        assert_eq!(shell.get_screen(), ScreenId::Home);
        assert_eq!(sys.get_gesture_nav(), mode != 1);
        assert_eq!(sys.get_nav_buttons(), mode == 1);
    }
    sys.set_has_nav_keys(true);
    assert!(!sys.get_gesture_nav());
    settings.invoke_row_clicked("navbtn:3".into());
    slint::platform::update_timers_and_animations();
    assert!(sys.get_home_button_active());
    assert_eq!(state.borrow().store.data.prefs["p_nav_buttons"], "3");
}
