//! Oasis BMA222E orientation input (`/dev/input/event2`, name `bma_interrupt`).
//!
//! Evidence from the device's stock rootfs: `lib/udev/bin/bma2x2_setup.sh`
//! enables interrupt 10 (orientation, up/down) on `bma2x2`; the udev rule says
//! Xorg consumes the interrupt-based `bma_interrupt` event node instead of the
//! polling `bma2x2` node. Disassembly of `bma2x2_irq_work_func` in the stock
//! `bma2x2.ko` shows it emits `input_event(dev, EV_ABS=3, code=0x18, value)`
//! followed by SYN_REPORT. Values 15..22 map to the eight orientation names in
//! the driver: upward portrait upright / upside-down / landscape left / right,
//! then the four downward-looking variants. The polling node emits no events,
//! which is why reading event1 produced no samples.

#[repr(C)]
struct InputEvent {
    timestamp_seconds: u32,
    timestamp_microseconds: u32,
    kind: u16,
    code: u16,
    value: i32,
}

#[repr(C)]
#[derive(Default)]
struct InputAbsinfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

const EV_ABS: u16 = 3;
/// ABS code emitted by bma2x2_irq_work_func (decimal 24, 0x18).
const BMA_ORIENTATION_CODE: u16 = 0x18;
/// Highest value the driver emits: orientation 15..22 inclusive.
const ORIENT_FIRST: i32 = 15;
const ORIENT_LAST: i32 = 22;

fn eviocgabs_value(fd: libc::c_int, code: u16) -> Option<i32> {
    let mut info = InputAbsinfo::default();
    let request: libc::c_ulong = (2 << 30)
        | ((std::mem::size_of::<InputAbsinfo>() as libc::c_ulong) << 16)
        | ((b'E' as libc::c_ulong) << 8)
        | (code as libc::c_ulong);
    let ret = unsafe { libc::ioctl(fd, request as _, &mut info) };
    if ret >= 0 { Some(info.value) } else { None }
}

/// Read the latest XYZ accelerometer registers cached by the bma2x2 polling
/// input node (`/dev/input/event1`). Diagnostic only for now: logged next to
/// every orientation event so the gravity-axis sign/rotation mapping can be
/// calibrated against the hardware orientation enum without guessing.
pub(crate) fn read_poll_xyz() -> Option<(i32, i32, i32)> {
    let c_path = std::ffi::CString::new("/dev/input/event1").ok()?;
    let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
    if fd < 0 {
        return None;
    }
    let x = eviocgabs_value(fd, 0);
    let y = eviocgabs_value(fd, 1);
    let z = eviocgabs_value(fd, 2);
    unsafe { libc::close(fd) };
    match (x, y, z) {
        (Some(x), Some(y), Some(z)) => Some((x, y, z)),
        _ => None,
    }
}

pub(crate) struct Accelerometer {
    fd: libc::c_int,
    rotation: u32,
    reported: bool,
    debug_left: u32,
    initial_rotation: Option<u32>,
}

impl Accelerometer {
    pub(crate) fn open() -> Option<Self> {
        let path = "/dev/input/event2";
        let c_path = std::ffi::CString::new(path).ok()?;
        let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
        if fd < 0 {
            eprintln!("[backend] accelerometer {path} not available");
            return None;
        }
        // bma_interrupt is change-driven: it does not replay an event to a new
        // reader. The input core still caches the last absolute value, so query
        // EVIOCGABS(0x18) at open time. Without this, a process started after
        // the user already turned the device (for example after USB handoff)
        // kept the stale orientation file value until the next physical turn.
        let mut absinfo = InputAbsinfo::default();
        let request: libc::c_ulong = (2 << 30)
            | ((std::mem::size_of::<InputAbsinfo>() as libc::c_ulong) << 16)
            | ((b'E' as libc::c_ulong) << 8)
            | (BMA_ORIENTATION_CODE as libc::c_ulong);
        let mut initial_rotation = None;
        let ret = unsafe { libc::ioctl(fd, request as _, &mut absinfo) };
        if ret >= 0 {
            let orientation = absinfo.value;
            if (ORIENT_FIRST..=ORIENT_LAST).contains(&orientation) {
                initial_rotation = Some(Self::rotation_for(orientation));
                eprintln!(
                    "[backend] accelerometer initial ABS orientation={orientation} rotation={}",
                    initial_rotation.unwrap()
                );
            } else {
                eprintln!("[backend] accelerometer initial ABS value={orientation} (not an orientation enum)");
            }
        } else {
            eprintln!("[backend] accelerometer EVIOCGABS failed errno={}", std::io::Error::last_os_error());
        }
        eprintln!("[backend] bma2x2 poll XYZ={:?}", read_poll_xyz());
        eprintln!("[backend] accelerometer orientation listener: {path} (bma_interrupt, auto rotation)");
        let rotation = initial_rotation.unwrap_or(0);
        Some(Self {
            fd,
            rotation,
            reported: initial_rotation.is_some(),
            debug_left: 24,
            initial_rotation,
        })
    }

    pub(crate) fn initial_rotation(&self) -> Option<u32> {
        self.initial_rotation
    }

    pub(crate) fn fd(&self) -> libc::c_int {
        self.fd
    }

    /// Map stock bma2x2 orientation enum to clockwise Slint rendering rotation.
    /// Portrait drives the current UI; landscape values rotate the whole shelf.
    fn rotation_for(orientation: i32) -> u32 {
        match orientation {
            15 | 19 => 0,   // portrait upright (upward / downward looking)
            16 | 20 => 180, // portrait upside-down
            // Hardware test: bma enum "landscape left" needs the opposite
            // clockwise rendering rotation than the first guess.
            17 | 21 => 270, // hardware landscape left
            18 | 22 => 90,  // hardware landscape right
            _ => 0,
        }
    }

    /// Drain pending evdev events and return the new rotation when changed.
    pub(crate) fn poll(&mut self) -> Option<u32> {
        let mut changed = None;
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
            if self.debug_left > 0 || event.kind == EV_ABS {
                if self.debug_left > 0 {
                    self.debug_left -= 1;
                }
                eprintln!(
                    "[backend] accel raw kind={} code=0x{:x} value={}",
                    event.kind, event.code, event.value
                );
            }
            if event.kind == EV_ABS && event.code == BMA_ORIENTATION_CODE {
                let orientation = event.value;
                if (ORIENT_FIRST..=ORIENT_LAST).contains(&orientation) {
                    let rotation = Self::rotation_for(orientation);
                    if !self.reported || rotation != self.rotation {
                        self.reported = true;
                        self.rotation = rotation;
                        eprintln!(
                            "[backend] accelerometer bma orientation={orientation} rotation={rotation} poll_xyz={:?}",
                            read_poll_xyz()
                        );
                        changed = Some(rotation);
                    }
                } else if self.debug_left > 0 {
                    eprintln!("[backend] accelerometer unknown orientation value={orientation}");
                }
            }
        }
        changed
    }
}

impl Drop for Accelerometer {
    fn drop(&mut self) {
        unsafe { libc::close(self.fd); }
    }
}
