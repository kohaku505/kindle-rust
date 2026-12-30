//! Slint platform backend for Kindles.
//!
//! # Usage
//!
//! ```no_run
//! slint::include_modules!();
//!
//! static DEFAULT_FONT: &[u8] = include_bytes!("../ui/MyFont.ttf");
//! static SERIF_FONT: &[u8] = include_bytes!("../ui/MySerif.ttf");
//!
//! fn main() {
//!     let backend = slint_backend_kindle::install(DEFAULT_FONT)
//!         .expect("failed to install Kindle backend");
//!     let app = AppWindow::new().expect("failed to create window");
//!     backend.register_font_from_memory(SERIF_FONT).expect("failed to register font");
//!     app.run().expect("event loop error");
//! }
//! ```

mod accelerometer;
mod framebuffer;
mod pagekeys;
mod platform;
mod power;
mod powerkey;
mod touch;
mod wakeup;

use platform::KindlePlatform;
pub use pagekeys::{
    map_page_key, page_key_config_snapshot, set_page_key_config, PageKey, PageKeyConfig,
    PageKeyMode, PAGEKEYS_CONFIG_FILE,
};

/// Background orientation tracker used by the session manager during stock/USB
/// phases. `bma_interrupt` only reports on change, so tracking it while our
/// launcher is not running keeps device-orientation.txt current across a USB
/// handoff. Exits after `max_secs` as a safety bound if never killed.
pub fn run_orientation_watcher(max_secs: u64) {
    let Some(mut accel) = accelerometer::Accelerometer::open() else {
        return;
    };
    let path = "/mnt/us/kindle-oasis/launcher/data/device-orientation.txt";
    let deadline = std::time::Instant::now() + Duration::from_secs(max_secs);
    loop {
        let mut pfd = libc::pollfd {
            fd: accel.fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let remain = deadline.saturating_duration_since(std::time::Instant::now());
        if remain.is_zero() {
            break;
        }
        let timeout = remain.as_millis().min(1000) as libc::c_int;
        let ret = unsafe { libc::poll(&mut pfd, 1, timeout) };
        if ret > 0 && pfd.revents & libc::POLLIN != 0 {
            if let Some(rot) = accel.poll() {
                if let Some(parent) = std::path::Path::new(path).parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                // Atomic replace: the session manager may SIGTERM us at the
                // USB-unplug rotation edge. A direct truncate+write raced with
                // that kill and left a zero-byte orientation file.
                let tmp = format!("{path}.tmp.{}", std::process::id());
                if std::fs::write(&tmp, format!("{rot}\n")).is_ok() {
                    let _ = std::fs::rename(&tmp, path);
                    eprintln!("[orientation-watcher] rotation={rot} saved atomically");
                }
            }
        }
    }
    eprintln!("[orientation-watcher] exit");
}
use slint::platform::WindowAdapter;
use slint::platform::software_renderer::MinimalSoftwareWindow;
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static DEVICE_ROTATION: AtomicU32 = AtomicU32::new(0);
static ALLOW_LANDSCAPE: AtomicBool = AtomicBool::new(false);
/// Landscape rotation (90/270) is opt-in. With it disabled, only portrait
/// upright/upside-down poses are applied and landscape poses are ignored.
pub fn set_allow_landscape(enabled: bool) {
    ALLOW_LANDSCAPE.store(enabled, Ordering::Relaxed);
}
pub fn allow_landscape() -> bool {
    ALLOW_LANDSCAPE.load(Ordering::Relaxed)
}
/// Pick the clockwise rotation to apply from the latest raw sensor pose.
/// Portrait 0/180 always apply; landscape applies only when enabled. While
/// landscape is disabled, landscape poses keep the last accepted portrait.
pub(crate) fn applied_rotation(raw: u32, last_portrait: u32, allow_landscape: bool) -> u32 {
    let raw = raw % 360;
    if allow_landscape || matches!(raw, 0 | 180) {
        raw
    } else if last_portrait % 360 == 180 {
        180
    } else {
        0
    }
}
/// Current accelerometer rotation (0/90/180/270) for applications that must
/// relayout, not merely repaint, when the device orientation changes.
pub fn device_rotation() -> u32 {
    DEVICE_ROTATION.load(Ordering::Relaxed)
}
pub(crate) fn set_device_rotation(rotation: u32) {
    DEVICE_ROTATION.store(rotation % 360, Ordering::Relaxed);
}

#[cfg(test)]
mod rotation_mode_tests {
    use super::applied_rotation;

    #[test]
    fn landscape_disabled_accepts_only_portrait() {
        assert_eq!(applied_rotation(0, 0, false), 0);
        assert_eq!(applied_rotation(180, 180, false), 180);
        assert_eq!(applied_rotation(90, 0, false), 0);
        assert_eq!(applied_rotation(270, 0, false), 0);
        assert_eq!(applied_rotation(90, 180, false), 180);
        assert_eq!(applied_rotation(270, 180, false), 180);
    }

    #[test]
    fn landscape_enabled_applies_all_four_rotations() {
        for rotation in [0, 90, 180, 270] {
            assert_eq!(applied_rotation(rotation, 0, true), rotation);
            assert_eq!(applied_rotation(rotation, 180, true), rotation);
        }
    }

    #[test]
    fn invalid_last_portrait_falls_back_to_zero() {
        assert_eq!(applied_rotation(90, 90, false), 0);
        assert_eq!(applied_rotation(270, 270, false), 0);
    }
}

pub(crate) type OnWakeCallback = Rc<RefCell<Option<Box<dyn FnMut()>>>>;
/// Returns true when the app wants the backend to enter suspend-to-RAM after
/// the current frame has been drawn and flushed to the panel.
pub(crate) type PowerKeyCallback = Rc<RefCell<Option<Box<dyn FnMut() -> bool>>>>;
pub(crate) type PageKeyCallback = Rc<RefCell<Option<Box<dyn FnMut(PageKey)>>>>;

/// Handle for requesting a full-screen GC16 refresh on the next rendered
/// frame. Useful when switching between dark artwork and light app surfaces,
/// where an automatic partial waveform leaves readable ghost pixels.
#[derive(Clone)]
pub struct FullRefreshHandle {
    flag: Arc<AtomicBool>,
}

impl FullRefreshHandle {
    pub fn request(&self) {
        self.flag.store(true, Ordering::Release);
    }
}

/// How often to wake from suspend-to-RAM and how long to stay awake afterwards.
///
/// Pass to [`KindleBackend::set_wake_schedule`] to opt in. Without it, the
/// backend never suspends the SoC — the event loop just blocks in `poll(2)`,
/// which is fine for plugged-in use but burns battery.
///
/// Touch activity during the awake window resets `stay_awake`, exactly like
/// the device's normal idle timer.
#[derive(Debug, Clone, Copy)]
pub struct WakeSchedule {
    /// Time between scheduled wakes from suspend.
    pub wake_interval: Duration,
    /// How long to stay awake after a wake or the last touch.
    pub stay_awake: Duration,
}

/// Typestate markers
pub struct NoSchedule;
pub struct Scheduled;

/// Returned by [`install`]. Use it to add more fonts and configure power.
///
/// A new backend is [`NoSchedule`]. Calling
/// [`set_wake_schedule`](KindleBackend::set_wake_schedule) turns it into a
/// [`Scheduled`] one, and only that form has
/// [`on_wake`](KindleBackend::on_wake) — so you can't set a wake callback
/// without first setting up a wake schedule.
pub struct KindleBackend<State = NoSchedule> {
    window: Rc<MinimalSoftwareWindow>,
    wake_schedule: Arc<Mutex<Option<WakeSchedule>>>,
    on_wake: OnWakeCallback,
    black_and_white: Arc<AtomicBool>,
    rotation: Arc<AtomicU32>,
    force_full_refresh: Arc<AtomicBool>,
    power_key_passive: Arc<AtomicBool>,
    on_power_key: PowerKeyCallback,
    on_page_key: PageKeyCallback,
    _state: PhantomData<State>,
}

impl<State> KindleBackend<State> {
    /// Add an extra font (TTF/OTF) from bytes.
    ///
    /// Call this **after** you've created your window (e.g. `AppWindow::new()`).
    /// Fonts can't be added before then because Slint hasn't set up its font
    /// system yet.
    pub fn register_font_from_memory(
        &self,
        data: &'static [u8],
    ) -> Result<(), slint::PlatformError> {
        self.window
            .renderer()
            .register_font_from_memory(data)
            .map_err(|e| slint::PlatformError::Other(format!("{e}")))
    }

    /// Render in **pure black and white** (bilevel) mode: force every pixel to
    /// pure black or white, with no grey levels at all. Useful on devices where
    /// greyscale rendering causes a flicker through black to be displayed.
    ///
    /// Off by default. A change takes effect on the next render, so set it
    /// before your first window draw, toggling it later only affects pixels
    /// redrawn after that.
    pub fn set_black_and_white(&self, enabled: bool) {
        self.black_and_white.store(enabled, Ordering::Relaxed);
    }

    /// Rotate the UI by 0, 90, 180 or 270 degrees relative to the starting orientation.
    pub fn set_rotation(&self, degrees: u32) {
        assert!(
            degrees.is_multiple_of(90),
            "rotation must be a multiple of 90 degrees, got {degrees}"
        );
        self.rotation.store(degrees % 360, Ordering::Relaxed);
    }

    /// Get a cheap cloneable handle that asks the render loop to use a
    /// full-screen GC16 clearing refresh for its next frame.
    pub fn full_refresh_handle(&self) -> FullRefreshHandle {
        FullRefreshHandle { flag: self.force_full_refresh.clone() }
    }

    /// Handle the hardware power button while the backend is awake. The
    /// callback runs on the UI event-loop thread. Returning `true` requests an
    /// immediate suspend-to-RAM once the current frame is on the panel.
    pub fn on_power_key<F: FnMut() -> bool + 'static>(&self, callback: F) {
        *self.on_power_key.borrow_mut() = Some(Box::new(callback));
    }

    /// Listen to KEY_POWER without EVIOCGRAB. Stock powerd remains the sole
    /// owner of physical sleep/wake and frontlight policy; the app only
    /// observes key edges to synchronize its artwork state.
    pub fn set_power_key_passive(&self) {
        self.power_key_passive.store(true, Ordering::Release);
    }

    /// Observe Oasis hardware page keys (gpiokey KEY_PAGEUP/KEY_PAGEDOWN) without
    /// grabbing the evdev node. Key edges are delivered on the event-loop thread.
    pub fn on_page_key<F: FnMut(PageKey) + 'static>(&self, callback: F) {
        *self.on_page_key.borrow_mut() = Some(Box::new(callback));
    }

    /// Switch state, keeping the same internals.
    fn into_state<Next>(self) -> KindleBackend<Next> {
        KindleBackend {
            window: self.window,
            wake_schedule: self.wake_schedule,
            on_wake: self.on_wake,
            black_and_white: self.black_and_white,
            rotation: self.rotation,
            force_full_refresh: self.force_full_refresh,
            power_key_passive: self.power_key_passive,
            on_power_key: self.on_power_key,
            on_page_key: self.on_page_key,
            _state: PhantomData,
        }
    }
}

impl KindleBackend<NoSchedule> {
    /// Turn on the wake-from-suspend cycle.
    ///
    /// The device sleeps once your app has been idle for `stay_awake`, then
    /// wakes every `wake_interval` (or earlier, e.g. on a button press) so it
    /// can refresh.
    ///
    /// Returns a [`Scheduled`] backend that lets you set
    /// [`on_wake`](KindleBackend::on_wake).
    pub fn set_wake_schedule(self, schedule: WakeSchedule) -> KindleBackend<Scheduled> {
        *self.wake_schedule.lock().expect("wake schedule poisoned") = Some(schedule);
        self.into_state()
    }
}

impl KindleBackend<Scheduled> {
    /// Change the wake schedule.
    ///
    /// The new schedule takes effect the next time the device is awake (it
    /// can't be reached while asleep).
    pub fn set_wake_schedule(&self, schedule: WakeSchedule) {
        *self.wake_schedule.lock().expect("wake schedule poisoned") = Some(schedule);
    }

    /// Turn the wake cycle back off.
    ///
    /// Forgets the [`on_wake`](KindleBackend::on_wake) callback, since it can't
    /// fire anymore. Takes effect the next time the device is awake.
    pub fn clear_wake_schedule(self) -> KindleBackend<NoSchedule> {
        *self.wake_schedule.lock().expect("wake schedule poisoned") = None;
        *self.on_wake.borrow_mut() = None;
        self.into_state()
    }

    /// Run `callback` once each time the device wakes from a scheduled suspend.
    ///
    /// Fires on the event-loop (UI) thread, after resume but before the next
    /// render. The right place to refresh state that should be current when
    /// the screen redraws after waking up, like polling an HTTP API, reading a sensor, etc.
    /// Don't rely on a `slint::Timer` to align with `wake_interval`; Slint timers
    /// run on their own schedule and may fire before or after the wake.
    ///
    /// Replaces any previously-set callback. Not invoked on the initial start of the app.
    pub fn on_wake<F: FnMut() + 'static>(&self, callback: F) {
        *self.on_wake.borrow_mut() = Some(Box::new(callback));
    }
}

/// Set up the Kindle backend and use `font_data` as the default font.
///
/// You **must** pass a font. The Kindle doesn't ship any usable system fonts,
/// so without one Slint will crash the first time it tries to draw text.
/// We write the font to a temp file and point Slint at it through an
/// environment variable so it gets used everywhere a font is needed.
///
/// Call this once at startup, before creating any windows. Use the returned
/// [`KindleBackend`] to add more fonts later.
///
/// # Errors
///
/// Fails if the temp file can't be written, or if Slint already has a
/// platform set up.
pub fn install(font_data: &[u8]) -> Result<KindleBackend, slint::PlatformError> {
    let path = std::env::temp_dir().join("slint-kindle-default.ttf");
    std::fs::write(&path, font_data)
        .map_err(|e| slint::PlatformError::Other(format!("failed to stage default font: {e}")))?;

    // SAFETY: install() runs once at startup before any threads exist, so nothing else can read this env var at the same time.
    unsafe {
        std::env::set_var("SLINT_DEFAULT_FONT", &path);
    }

    let wake_schedule = Arc::new(Mutex::new(None));
    let on_wake: OnWakeCallback = Rc::new(RefCell::new(None));
    let on_power_key: PowerKeyCallback = Rc::new(RefCell::new(None));
    let on_page_key: PageKeyCallback = Rc::new(RefCell::new(None));
    let black_and_white = Arc::new(AtomicBool::new(false));
    let rotation = Arc::new(AtomicU32::new(0));
    let force_full_refresh = Arc::new(AtomicBool::new(false));
    let power_key_passive = Arc::new(AtomicBool::new(false));
    let platform = KindlePlatform::new(
        wake_schedule.clone(),
        on_wake.clone(),
        black_and_white.clone(),
        rotation.clone(),
        force_full_refresh.clone(),
        power_key_passive.clone(),
        on_power_key.clone(),
        on_page_key.clone(),
    )
    .map_err(|e| slint::PlatformError::Other(format!("failed to init Kindle platform: {e}")))?;
    let window = platform.window.clone();
    pagekeys::reload_page_key_config();
    slint::platform::set_platform(Box::new(platform))
        .map_err(|e| slint::PlatformError::Other(format!("{e}")))?;
    Ok(KindleBackend {
        window,
        wake_schedule,
        on_wake,
        black_and_white,
        rotation,
        force_full_refresh,
        power_key_passive,
        on_power_key,
        on_page_key,
        _state: PhantomData,
    })
}
