//! A short utilization hint for the UI thread after an idle Home hold.
//! The first preview and card layout need to reach the GPU before its
//! initial busy sample. Leave the governors and hardware limits alone.

use std::mem::size_of;
use std::time::Duration;

// sched_attr v1 adds the two utilization fields to libc's v0 layout.
#[repr(C)]
struct Attr {
    base: libc::sched_attr,
    min: u32,
    max: u32,
}

impl Attr {
    fn current() -> Option<Self> {
        // SAFETY: all fields are integers. pid 0 selects this thread, and
        // the kernel is given exactly the size of the writable buffer.
        let mut attr: Self = unsafe { std::mem::zeroed() };
        let size = size_of::<Self>() as u32;
        let rc = unsafe { libc::syscall(libc::SYS_sched_getattr, 0, &mut attr, size, 0) };
        (rc == 0 && attr.base.size == size).then_some(attr)
    }

    fn set_min(&mut self, min: u32) -> bool {
        self.base.sched_flags =
            (libc::SCHED_FLAG_KEEP_ALL | libc::SCHED_FLAG_UTIL_CLAMP_MIN) as u64;
        self.min = min;
        // SAFETY: this is the same thread and checked layout as above.
        unsafe { libc::syscall(libc::SYS_sched_setattr, 0, self as *const Self, 0) == 0 }
    }
}

const FULL: u32 = 1024;

pub(super) fn start() {
    let Some(mut a) = Attr::current() else { return };
    // Respect an existing policy, including another transition in progress.
    if a.min != 0 || a.max != FULL || a.base.sched_flags != 0 || !a.set_min(FULL) {
        return;
    }
    slint::Timer::single_shot(Duration::from_millis(150), || {
        if let Some(mut a) = Attr::current() {
            if a.min == FULL {
                a.set_min(0);
            }
        }
    });
}
