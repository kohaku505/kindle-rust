use std::os::fd::AsRawFd;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::Rgb8Pixel;
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, RenderingRotation, RepaintBufferType,
};
use slint::platform::{EventLoopProxy, Platform, PlatformError, WindowAdapter};

use crate::framebuffer::Framebuffer;
use crate::accelerometer::Accelerometer;
use crate::power::{arm_wakealarm, find_wakealarm, suspend_to_mem};
use crate::pagekeys::{map_page_key, page_key_config_snapshot, PageKey, PageKeys};
use crate::powerkey::PowerKey;
use crate::touch::TouchInput;
use crate::wakeup::{self, KindleEventLoopProxy, Queue, Wakeup};
use crate::{OnWakeCallback, PageKeyCallback, PowerKeyCallback, WakeSchedule};

// Animations get redrawn at most ~30 fps. E-ink can't keep up with anything
// faster, so quicker wakes would just waste battery.
const ANIMATION_FRAME: Duration = Duration::from_millis(33);

pub(crate) struct KindlePlatform {
    pub(crate) window: Rc<MinimalSoftwareWindow>,
    start: Instant,
    queue: Queue,
    wakeup: Wakeup,
    quit_flag: Arc<AtomicBool>,
    pub(crate) wake_schedule: Arc<Mutex<Option<WakeSchedule>>>,
    pub(crate) on_wake: OnWakeCallback,
    black_and_white: Arc<AtomicBool>,
    rotation: Arc<AtomicU32>,
    force_full_refresh: Arc<AtomicBool>,
    power_key_passive: Arc<AtomicBool>,
    pub(crate) on_power_key: PowerKeyCallback,
    pub(crate) on_page_key: PageKeyCallback,
}

impl KindlePlatform {
    pub(crate) fn new(
        wake_schedule: Arc<Mutex<Option<WakeSchedule>>>,
        on_wake: OnWakeCallback,
        black_and_white: Arc<AtomicBool>,
        rotation: Arc<AtomicU32>,
        force_full_refresh: Arc<AtomicBool>,
        power_key_passive: Arc<AtomicBool>,
        on_power_key: PowerKeyCallback,
        on_page_key: PageKeyCallback,
    ) -> std::io::Result<Self> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        let wakeup = wakeup::make_wakeup()?;
        Ok(Self {
            window,
            start: Instant::now(),
            queue: Arc::new(Mutex::new(Vec::new())),
            wakeup,
            quit_flag: Arc::new(AtomicBool::new(false)),
            wake_schedule,
            on_wake,
            black_and_white,
            rotation,
            force_full_refresh,
            power_key_passive,
            on_power_key,
            on_page_key,
        })
    }

    /// Suspend the device to RAM once it's been idle for `stay_awake` with no
    /// pending work, then arm the wakealarm to bring it back. Returns `true`
    /// if a suspend cycle ran (the caller should restart the event loop).
    fn suspend_if_idle(
        &self,
        frame_buffer: &Framebuffer,
        wakealarm: Option<&Path>,
        last_interaction: &mut Instant,
        force_suspend: bool,
    ) -> bool {
        let (Some(schedule), Some(wakealarm_path)) = (
            *self.wake_schedule.lock().expect("wake schedule poisoned"),
            wakealarm,
        ) else {
            return false;
        };

        // Pending Slint timers don't block suspend: they'll just fire on
        // resume (a 1 Hz clock timer would otherwise pin the device awake).
        let nothing_pending = !self.window.has_active_animations()
            && self
                .queue
                .lock()
                .expect("event loop closure queue poisoned")
                .is_empty();
        if (!force_suspend && last_interaction.elapsed() < schedule.stay_awake) || !nothing_pending {
            return false;
        }

        frame_buffer.wait_for_update_complete();

        // If arming fails we still suspend, sleeping to save battery is better than
        // staying awake.
        if let Err(e) = arm_wakealarm(wakealarm_path, schedule.wake_interval) {
            log::error!(
                "failed to arm RTC wakealarm: {e}; device may only wake on user input this cycle"
            );
        }
        if let Err(e) = suspend_to_mem() {
            log::error!("suspend-to-RAM failed: {e}");
        }

        // Start a fresh stay_awake window so the consumer's app
        // gets at least that long to react.
        *last_interaction = Instant::now();
        // Fire the consumer's on-wake callback (if any) before any rendering
        // this cycle, so e.g. an HTTP poll runs before the next draw shows
        // stale data.
        if let Some(callback) = self.on_wake.borrow_mut().as_mut() {
            callback();
        }
        true
    }
}

impl Platform for KindlePlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.start.elapsed()
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(KindleEventLoopProxy {
            queue: self.queue.clone(),
            write_fd: self.wakeup.write.clone(),
            quit_flag: self.quit_flag.clone(),
        }))
    }

    fn run_event_loop(&self) -> Result<(), PlatformError> {
        let loop_started = Instant::now();
        let mut frame_buffer = Framebuffer::open()
            .map_err(|e| PlatformError::Other(format!("failed to open /dev/fb0: {e}")))?;
        eprintln!(
            "[backend] framebuffer opened in {} ms",
            loop_started.elapsed().as_millis()
        );

        let mut touch_input = TouchInput::open(frame_buffer.width, frame_buffer.height)
            .map_err(|e| PlatformError::Other(format!("failed to open touch input: {e}")))?;
        eprintln!(
            "[backend] touch opened in {} ms",
            loop_started.elapsed().as_millis()
        );

        // kindle-rust: the first Slint frame repaints the full window, so do not
        // clear the panel to white and force a blocking GC16 refresh here.
        // That pre-clear caused a visible white flash on every launcher launch
        // (boot autostart and returning from KOReader) before the real UI appeared.

        let width = frame_buffer.width as usize;
        let mut rgb_buffer = vec![Rgb8Pixel::default(); width * frame_buffer.height as usize];
        let mut gray_buffer = vec![0u8; width];

        let render_offset = launch_render_offset();
        let with_offset = |app_rotation: u32| (app_rotation + render_offset) % 360;
        let mut applied_rotation = self.rotation.load(Ordering::Relaxed);
        self.window
            .set_size(rotated_size(&frame_buffer, with_offset(applied_rotation)));

        let wakeup_read_fd = self.wakeup.read.as_raw_fd();

        // Wakealarm path is probed once. If the device doesn't expose one
        // (e.g. running on a dev host), the suspend cycle stays disabled even
        // if a schedule is configured.
        let wakealarm = find_wakealarm().ok();
        // The power key is grabbed only when the consumer installed a handler.
        let power_key = if self.on_power_key.borrow().is_some() {
            PowerKey::open(self.power_key_passive.load(Ordering::Acquire))
        } else {
            None
        };
        let power_fd = power_key.as_ref().map(|k| k.fd()).unwrap_or(-1);
        // Oasis hardware page turn buttons live on their own gpiokey evdev node.
        let page_keys = PageKeys::open();
        let page_fd = page_keys.as_ref().map(|k| k.fd()).unwrap_or(-1);
        let mut accelerometer = Accelerometer::open();
        let accel_fd = accelerometer.as_ref().map(|a| a.fd()).unwrap_or(-1);
        let driver_rotation = accelerometer.as_ref().and_then(|a| a.initial_rotation());
        // A new process (launcher -> reader handoff, or opening a book) must
        // start in the orientation the device is already held in. bma_interrupt
        // is change-driven, so waiting for the next orientation event would
        // leave the loading splash in portrait until the user turns the device.
        let file_rotation: Option<u32> = std::fs::read_to_string(ORIENTATION_FILE)
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .filter(|r| matches!(r, 0 | 90 | 180 | 270));
        // The orientation file is only a cache and can be stale across a USB
        // handoff / stock phase. Prefer the kernel-cached ABS pose; without a
        // valid driver pose, use the cache only for 0/180 so an old landscape
        // value can never start the UI sideways. The first live BMA event
        // still takes over immediately.
        let cached_portrait = file_rotation.filter(|r| matches!(r, 0 | 180));
        let initial_raw_rotation = driver_rotation.or(cached_portrait).unwrap_or(0);
        let mut last_portrait_rotation = match initial_raw_rotation {
            0 => 0,
            180 => 180,
            _ => cached_portrait.unwrap_or(0),
        };
        let mut allow_landscape = crate::allow_landscape();
        let mut auto_rotation = crate::applied_rotation(
            initial_raw_rotation,
            last_portrait_rotation,
            allow_landscape,
        );
        if driver_rotation.is_some() {
            write_orientation_file(initial_raw_rotation);
        }
        eprintln!(
            "[backend] startup rotation={} raw={} last_portrait={} source={} file={:?} driver={:?} allow_landscape={}",
            auto_rotation,
            initial_raw_rotation,
            last_portrait_rotation,
            if driver_rotation.is_some() {
                "driver-ABS"
            } else if cached_portrait.is_some() {
                "file-portrait"
            } else {
                "default0"
            },
            file_rotation,
            driver_rotation,
            allow_landscape
        );
        crate::set_device_rotation(auto_rotation);
        let mut latest_raw_rotation = initial_raw_rotation;
        let mut force_suspend = false;
        let mut last_interaction = Instant::now();
        eprintln!(
            "[backend] setup complete in {} ms",
            loop_started.elapsed().as_millis()
        );

        loop {
            // A suspend cycle restarts the loop with a fresh stay-awake window.
            // Oasis profile: stock powerd is the sole owner of suspend/resume.
            // Upstream's raw /sys/power/state + RTC wakealarm path stays
            // disabled here even if an application installs a wake schedule.
            const RAW_SUSPEND_ENABLED: bool = false;
            if RAW_SUSPEND_ENABLED
                && self.suspend_if_idle(
                &frame_buffer,
                wakealarm.as_deref(),
                &mut last_interaction,
                force_suspend,
            ) {
                force_suspend = false;
                continue;
            }

            // Wait for touch event or wakeup from application thread.
            // -1 means "wait forever," which lets the CPU go to sleep.
            let timeout_ms: libc::c_int = match (
                self.window.has_active_animations(),
                slint::platform::duration_until_next_timer_update(),
            ) {
                (true, Some(d)) => duration_to_ms(d.min(ANIMATION_FRAME)),
                (true, None) => duration_to_ms(ANIMATION_FRAME),
                (false, Some(d)) => duration_to_ms(d),
                (false, None) => -1,
            };

            // [0] - touch events file descriptor
            // [1] - wakeup pipe for userland application threads
            let mut file_descriptors = [
                libc::pollfd {
                    fd: touch_input.fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: wakeup_read_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: power_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: page_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: accel_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];

            // Block until an fd has activity or the timeout expires.
            // Retry on EINTR, bail on any other error.
            // SAFETY: fds is a valid 2-element array while poll runs.
            let poll_result = unsafe {
                libc::poll(
                    file_descriptors.as_mut_ptr(),
                    file_descriptors.len() as libc::nfds_t,
                    timeout_ms,
                )
            };
            if poll_result < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return Err(PlatformError::Other(format!("poll failed: {err}")));
            }

            // Bail if either file descriptor has died to avoid waiting forever on input
            let err_bits = libc::POLLERR | libc::POLLHUP | libc::POLLNVAL;
            if (file_descriptors[0].revents | file_descriptors[1].revents | file_descriptors[2].revents | file_descriptors[3].revents) & err_bits != 0 {
                return Err(PlatformError::Other(format!(
                    "poll: input fd died (touch revents={:#x}, wakeup revents={:#x})",
                    file_descriptors[0].revents, file_descriptors[1].revents
                )));
            }

            // Empty the pipe before running closures so any new wakeup that arrives
            // while a closure runs still triggers another loop iteration.
            if file_descriptors[1].revents & libc::POLLIN != 0 {
                wakeup::drain(&self.wakeup.read);
                let pending: Vec<_> = self
                    .queue
                    .lock()
                    .expect("event loop closure queue poisoned")
                    .drain(..)
                    .collect();
                for c in pending {
                    c();
                }
            }

            if let Some(keys) = &power_key {
                if file_descriptors[2].revents & libc::POLLIN != 0 {
                    for _key in keys.poll_pressed() {
                        if let Some(callback) = self.on_power_key.borrow_mut().as_mut() {
                            if callback() {
                                force_suspend = true;
                            }
                        }
                    }
                }
            }

            if let Some(keys) = &page_keys {
                if file_descriptors[3].revents & libc::POLLIN != 0 {
                    for raw_key in keys.poll_pressed() {
                        last_interaction = Instant::now();
                        // Page-key semantics are per displayed orientation and now data-driven.
                        // Defaults preserve the hardware-verified hand-feel:
                        //   0 / 270 : raw KEY_PAGEUP(A)->Next, KEY_PAGEDOWN(B)->Previous
                        //   90 / 180: pair swapped
                        // The launcher can override each orientation independently to
                        // Standard / Swapped / Off through the shared page-keys config.
                        let cfg = page_key_config_snapshot();
                        let mode = cfg.mode_for_rotation(auto_rotation);
                        let mapped = map_page_key(raw_key, auto_rotation, &cfg);
                        eprintln!(
                            "[backend] raw page key {:?} auto_rotation={} mode={:?} mapped={:?}",
                            raw_key, auto_rotation, mode, mapped
                        );
                        if let Some(key) = mapped {
                            if let Some(callback) = self.on_page_key.borrow_mut().as_mut() {
                                callback(key);
                            }
                        }
                    }
                }
            }
            if let Some(accel) = accelerometer.as_mut() {
                if file_descriptors[4].revents & libc::POLLIN != 0 {
                    if let Some(raw_rotation) = accel.poll() {
                        latest_raw_rotation = raw_rotation;
                        if matches!(raw_rotation, 0 | 180) {
                            last_portrait_rotation = raw_rotation;
                        }
                        write_orientation_file(raw_rotation);
                    }
                }
            }

            // Check early for quit before doing more work
            if self.quit_flag.load(Ordering::SeqCst) {
                break;
            }

            // Touch activity counts as user interaction, so it resets the
            // suspend countdown
            if file_descriptors[0].revents & libc::POLLIN != 0 {
                last_interaction = Instant::now();
            }

            touch_input.poll(&self.window, applied_rotation);
            slint::platform::update_timers_and_animations();

            // Recompute after touch callbacks so changing the landscape switch
            // takes effect in the same event-loop iteration, using the latest
            // raw pose without requiring another physical turn.
            let allow_landscape_now = crate::allow_landscape();
            let desired_rotation = crate::applied_rotation(
                latest_raw_rotation,
                last_portrait_rotation,
                allow_landscape_now,
            );
            if allow_landscape_now != allow_landscape || desired_rotation != auto_rotation {
                if allow_landscape_now != allow_landscape {
                    eprintln!(
                        "[backend] allow_landscape={} raw={} last_portrait={} applied={}",
                        allow_landscape_now,
                        latest_raw_rotation,
                        last_portrait_rotation,
                        desired_rotation
                    );
                    allow_landscape = allow_landscape_now;
                }
                auto_rotation = desired_rotation;
                crate::set_device_rotation(auto_rotation);
            }

            let black_and_white = self.black_and_white.load(Ordering::Relaxed);

            let app_rotation = (self.rotation.load(Ordering::Relaxed) + auto_rotation) % 360;
            let rotation_changed = app_rotation != applied_rotation;
            if rotation_changed {
                applied_rotation = app_rotation;
                self.window
                    .set_size(rotated_size(&frame_buffer, with_offset(app_rotation)));
                self.window.request_redraw();
            }
            self.window.draw_if_needed(|renderer| {
                renderer.set_rendering_rotation(match with_offset(applied_rotation) {
                    90 => RenderingRotation::Rotate90,
                    180 => RenderingRotation::Rotate180,
                    270 => RenderingRotation::Rotate270,
                    _ => RenderingRotation::NoRotation,
                });
                if rotation_changed {
                    renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
                    renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
                }
                let render_started = Instant::now();
                let dirty = renderer.render(&mut rgb_buffer, width);
                let origin = dirty.bounding_box_origin();
                let size = dirty.bounding_box_size();
                let render_done = Instant::now();
                let (x0, y0) = (origin.x as usize, origin.y as usize);
                let (w, h) = (size.width as usize, size.height as usize);

                let gray = &mut gray_buffer[..w];
                for row in 0..h {
                    let start = (y0 + row) * width + x0;
                    let rgb = &rgb_buffer[start..start + w];
                    for (g, p) in gray.iter_mut().zip(rgb.iter()) {
                        let value =
                            ((77 * p.r as u32 + 150 * p.g as u32 + 29 * p.b as u32) >> 8) as u8;
                        // Black-and-white mode forces pure black/white based on threshold
                        *g = if black_and_white {
                            if value < 128 { 0x00 } else { 0xff }
                        } else {
                            value
                        };
                    }
                    frame_buffer.write_line(y0 + row, x0..x0 + w, gray);
                }
                let write_done = Instant::now();
           
                // Rotation changes rewrite every pixel. Artwork <-> app
                // transitions may also request a quality GC16 clearing pass:
                // AUTO partial refresh leaves visible dark-art ghosts on a
                // light shelf (for example behind the battery label).
                let force_full_refresh = self.force_full_refresh.swap(false, Ordering::AcqRel);
                if rotation_changed || force_full_refresh {
                    frame_buffer.refresh_full();
                } else {
                    frame_buffer.refresh_region(origin, size);
                }
                let refresh_done = Instant::now();
                eprintln!(
                    "[backend] frame region={}x{}@{},{} render_ms={} write_ms={} refresh_ms={} loop_total_ms={}",
                    size.width,
                    size.height,
                    origin.x,
                    origin.y,
                    render_done.duration_since(render_started).as_millis(),
                    write_done.duration_since(render_done).as_millis(),
                    refresh_done.duration_since(write_done).as_millis(),
                    loop_started.elapsed().as_millis()
                );
            });
        }

        Ok(())
    }
}

const ORIENTATION_FILE: &str = "/mnt/us/kindle-oasis/launcher/data/device-orientation.txt";

fn write_orientation_file(rotation: u32) {
    if let Some(parent) = Path::new(ORIENTATION_FILE).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = format!("{ORIENTATION_FILE}.tmp.{}", std::process::id());
    if std::fs::write(&tmp, format!("{rotation}\n")).is_ok() {
        let _ = std::fs::rename(&tmp, ORIENTATION_FILE);
    }
}

fn duration_to_ms(d: Duration) -> libc::c_int {
    // Round up to at least 1 ms. A timeout of 0 makes poll skip the wait
    // entirely, which would spin the CPU if a tiny timer kept re-firing.
    d.as_millis().clamp(1, libc::c_int::MAX as u128) as libc::c_int
}

// 90 or 270 rotated window is landscape mode
fn rotated_size(fb: &Framebuffer, render_rotation: u32) -> slint::PhysicalSize {
    if render_rotation.is_multiple_of(180) {
        slint::PhysicalSize::new(fb.width, fb.height)
    } else {
        slint::PhysicalSize::new(fb.height, fb.width)
    }
}

/// Devices with an accelerometer let the framework flip its UI 180° when
/// held the other way up. Touch input then already arrives flipped, but the
/// framebuffer does not, so rendering has to compensate by whatever the
/// framework thinks is up when the app starts. Without the property the
/// command fails and the offset is 0.
///
/// ponytail: one subprocess at loop start; turning the device while the app runs
/// is not detected. Poll the accelerometer event node in the loop if needed.
fn launch_render_offset() -> u32 {
    // kindle-rust: PW3 has no accelerometer. The upstream probe waits for a
    // lipc-get-prop reply from the (suspended) stock window manager and was
    // measured at ~20 s in the exclusive session before the first frame.
    // This panel is fixed portrait, so no accelerometer-derived offset is needed.
    0
}
