//! Minimal evdev reader for the hardware power button (KEY_POWER = 116).
//!
//! The reader owns the key exclusively while it presents an app-managed sleep
//! screen, so stock powerd does not simultaneously request its own screensaver.
//! Waking from kernel suspend still comes from the hardware/kernel; this fd
//! only delivers subsequent key events after resume.

#[repr(C)]
struct InputEvent {
    timestamp_seconds: u32,
    timestamp_microseconds: u32,
    kind: u16,
    code: u16,
    value: i32,
}

const EV_KEY: u16 = 1;
const KEY_POWER: u16 = 116;
const EVIOCGRAB: libc::c_ulong = 0x40044590;

pub(crate) struct PowerKey {
    fd: libc::c_int,
    passive: bool,
}

impl PowerKey {
    /// Find a device advertising KEY_POWER.
    /// Oasis profile always observes passively: stock powerd keeps exclusive
    /// ownership of sleep/wake, so EVIOCGRAB is never issued in this copy.
    pub(crate) fn open(_requested_grab: bool) -> Option<Self> {
        let passive = true;
        for n in 0..16 {
            let path = format!("/dev/input/event{n}");
            let c_path = std::ffi::CString::new(path.as_str()).ok()?;
            let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
            if fd < 0 {
                continue;
            }
            let mut key_bits = [0u8; 16];
            // EVIOCGBIT(EV_KEY, len) = _IOC(_IOC_READ, 'E', 0x20 + EV_KEY, len)
            let request: libc::c_ulong = (2 << 30)
                | ((key_bits.len() as libc::c_ulong) << 16)
                | ((b'E' as libc::c_ulong) << 8)
                | (0x20 + EV_KEY as libc::c_ulong);
            let ret = unsafe { libc::ioctl(fd, request as _, key_bits.as_mut_ptr()) };
            let byte = KEY_POWER as usize / 8;
            let bit = KEY_POWER as usize % 8;
            if ret < 0 || byte >= key_bits.len() || key_bits[byte] & (1 << bit) == 0 {
                unsafe { libc::close(fd) };
                continue;
            }
            if !passive && unsafe { libc::ioctl(fd, EVIOCGRAB as _, 1 as libc::c_int) } < 0 {
                unsafe { libc::close(fd) };
                continue;
            }
            if passive {
                eprintln!("[backend] power key passive listener (no grab): {path}");
            } else {
                eprintln!("[backend] power key grabbed: {path}");
            }
            return Some(Self { fd, passive });
        }
        eprintln!("[backend] power key device advertising KEY_POWER not found");
        None
    }

    pub(crate) fn fd(&self) -> libc::c_int {
        self.fd
    }

    /// Return pressed KEY_POWER events (value 1). Releases/repeats are ignored.
    pub(crate) fn poll_pressed(&self) -> Vec<u16> {
        let mut pressed = Vec::new();
        loop {
            let mut event = InputEvent {
                timestamp_seconds: 0,
                timestamp_microseconds: 0,
                kind: 0,
                code: 0,
                value: 0,
            };
            let n = unsafe {
                libc::read(
                    self.fd,
                    &mut event as *mut InputEvent as *mut libc::c_void,
                    std::mem::size_of::<InputEvent>(),
                )
            };
            if n <= 0 {
                break;
            }
            if event.kind == EV_KEY && event.code == KEY_POWER && event.value == 1 {
                pressed.push(event.code);
            }
        }
        pressed
    }
}

impl Drop for PowerKey {
    fn drop(&mut self) {
        if !self.passive {
            unsafe { libc::ioctl(self.fd, EVIOCGRAB as _, 0 as libc::c_int); }
        }
        unsafe { libc::close(self.fd); }
    }
}
