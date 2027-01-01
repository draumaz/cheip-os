//! Motorola OneNav input. The FPC service classifies each contact, so the
//! shell never needs sensor images or access to biometric enrollment.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeGesture {
    Tap,
    Hold,
    Swipe,
}

#[cfg(feature = "native")]
const MANAGED: &str = "cheip-home-button";
#[cfg(feature = "native")]
const ONE_NAV: &str = "uinput-fpc";

#[cfg(feature = "native")]
pub(super) fn is_button(name: &str) -> bool {
    matches!(name, MANAGED | ONE_NAV)
}

// Motorola's uinput-fpc.kl. 614/615 are contact transitions and 618/619
// are vertical movements. Do not guess a tap from any of those events.
#[cfg(any(feature = "native", test))]
const TAP: u16 = 616;
#[cfg(any(feature = "native", test))]
const HOLD: u16 = 617;
#[cfg(any(feature = "native", test))]
const RIGHT: u16 = 620;
#[cfg(any(feature = "native", test))]
const LEFT: u16 = 621;

#[cfg(any(feature = "native", test))]
fn gesture(kind: u16, code: u16, value: i32) -> Option<HomeGesture> {
    // Only the initial EV_KEY press. Ignore autorepeat and release.
    if kind != 1 || value != 1 {
        return None;
    }
    match code {
        TAP => Some(HomeGesture::Tap),
        HOLD => Some(HomeGesture::Hold),
        LEFT | RIGHT => Some(HomeGesture::Swipe),
        _ => None,
    }
}

#[cfg(feature = "native")]
struct Button {
    // The kernel drops our request when this descriptor closes, even on a crash.
    enable: Option<std::fs::File>,
    input: crate::evdev_lite::Device,
}

#[cfg(feature = "native")]
impl Button {
    fn discover() -> Option<Self> {
        use crate::evdev_lite::Device;
        let (input, enable) = if let Some(input) = Device::named(MANAGED) {
            let enable = std::fs::File::open("/dev/input/cheip-home-button-enable").ok()?;
            (input, Some(enable))
        } else {
            (Device::named(ONE_NAV)?, None)
        };
        [TAP, HOLD, LEFT, RIGHT]
            .into_iter()
            .all(|k| input.has_key(k))
            .then_some(Self { enable, input })
    }

    fn request_input(&self) -> std::io::Result<()> {
        use std::os::fd::AsRawFd;
        if let Some(enable) = &self.enable {
            // ONENAV_ENABLE = _IO('N', 8). An evdev open alone must be inert.
            if unsafe { libc::ioctl(enable.as_raw_fd(), 0x4e08, 0 as libc::c_ulong) } < 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(())
    }
}

// Wake the worker when the lock screen or preference changes. The evdev
// fd is closed while inactive, so a driver can put the button to sleep.
#[cfg(feature = "native")]
pub fn listen_home_button(
    on_key: impl Fn(super::Key) + Send + 'static,
) -> std::io::Result<impl Fn(bool)> {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    let (control, receiver) = UnixStream::pair()?;
    control.set_nonblocking(true)?;
    let active = Arc::new(AtomicBool::new(false));
    let requested = active.clone();
    std::thread::Builder::new()
        .name("home-button".into())
        .spawn(move || {
            let _ = watch(receiver, &requested, &on_key);
            on_key(super::Key::HomeButtonAvailable(false));
        })?;
    Ok(move |value| {
        active.store(value, Ordering::Release);
        // If the buffer is full a wakeup is already pending.
        let _ = (&control).write(&[1]);
    })
}

#[cfg(feature = "native")]
fn watch(
    mut control: std::os::unix::net::UnixStream,
    active: &std::sync::atomic::AtomicBool,
    on_key: &impl Fn(super::Key),
) -> std::io::Result<()> {
    use super::Key;
    use std::io::{self, Read};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::sync::atomic::Ordering;

    // Watch before the initial scan, including permission changes after udev.
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut changes = unsafe { std::fs::File::from_raw_fd(fd) };
    let mask = libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_MOVED_FROM
        | libc::IN_MOVED_TO
        | libc::IN_ATTRIB;
    if unsafe { libc::inotify_add_watch(fd, c"/dev/input".as_ptr(), mask) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let readable = |fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let mut available = false;
    let mut dev: Option<Button> = None;
    let mut failed = false;
    loop {
        // Idle scans open the device only long enough to check its capabilities.
        if dev.is_none() && !failed {
            let mut candidate = Button::discover();
            let requested = active.load(Ordering::Acquire);
            if requested
                && candidate
                    .as_ref()
                    .is_some_and(|b| b.request_input().is_err())
            {
                // Leave the pill up until a device or permission change.
                failed = true;
                candidate = None;
            }
            if candidate.is_some() != available {
                available = candidate.is_some();
                on_key(Key::HomeButtonAvailable(available));
            }
            if requested {
                dev = candidate;
            }
        }
        let mut fds = [
            readable(control.as_raw_fd()),
            readable(fd),
            readable(dev.as_ref().map_or(-1, |b| b.input.as_raw_fd())),
        ];
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, -1) } < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if fds[0].revents != 0 {
            if control.read(&mut [0; 64])? == 0 {
                return Ok(());
            }
            if !active.load(Ordering::Acquire) {
                dev = None;
            }
            continue;
        }
        if fds[1].revents != 0 {
            changes.read(&mut [0; 4096])?;
            failed = false;
        }
        if fds[2].revents == 0 {
            continue;
        }
        let Some(d) = dev.as_mut() else { continue };
        match d.input.read_events() {
            Ok(events) => {
                for e in events {
                    if let Some(g) = gesture(e.kind, e.code, e.value) {
                        on_key(Key::HomeButton(g));
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => (),
            Err(_) => {
                // Restore on-screen gestures immediately on disconnect.
                dev = None;
                available = false;
                on_key(Key::HomeButtonAvailable(false));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_action_per_recognized_contact() {
        for (code, action) in [
            (616, HomeGesture::Tap),
            (617, HomeGesture::Hold),
            (620, HomeGesture::Swipe),
            (621, HomeGesture::Swipe),
        ] {
            let events = [
                (1, 614, 1),
                (1, 614, 0),
                (0, 0, 0),
                (1, code, 1),
                (1, code, 2),
                (1, code, 0),
                (1, 615, 1),
                (1, 615, 0),
            ];
            let seen: Vec<_> = events
                .into_iter()
                .filter_map(|(t, c, v)| gesture(t, c, v))
                .collect();
            assert_eq!(seen, [action]);
        }
    }

    #[test]
    fn ignore_unclassified_and_vertical_contacts() {
        for code in [102, 158, 614, 615, 618, 619, 622] {
            assert_eq!(gesture(1, code, 1), None);
        }
        assert_eq!(gesture(3, TAP, 1), None);
    }
}
