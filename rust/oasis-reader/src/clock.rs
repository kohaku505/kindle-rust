//! Local wall clock for the shelf and reader footers (HH:MM, 24-hour).

/// Format an hour/minute pair with a leading zero; always 24-hour notation.
#[cfg_attr(not(test), allow(dead_code))]
pub fn format_hhmm(hour: i32, minute: i32) -> String {
    format!("{:02}:{:02}", hour.rem_euclid(24), minute.rem_euclid(60))
}

#[cfg(unix)]
pub fn current_hhmm() -> String {
    // The PW3 session has no usable /etc/localtime or TZ for libc: localtime_r
    // logs 14:33 while the shell/user wall clock is 22:33 GMT+8. The device is
    // configured for China Standard Time, so format UTC+8 explicitly from a
    // reentrant UTC conversion instead of silently showing UTC.
    const LOCAL_UTC_OFFSET_SECONDS: libc::time_t = 8 * 3600;
    // SAFETY: `now` and the zero-initialised `tm` are valid writable locals;
    // gmtime_r writes into the caller-provided struct and is reentrant.
    let hour_minute = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let local = now.wrapping_add(LOCAL_UTC_OFFSET_SECONDS);
        let mut tm: libc::tm = std::mem::zeroed();
        if now == -1 || libc::gmtime_r(&local, &mut tm).is_null() {
            None
        } else {
            Some((tm.tm_hour, tm.tm_min))
        }
    };
    hour_minute
        .map(|(hour, minute)| format_hhmm(hour, minute))
        .unwrap_or_else(|| "--:--".to_string())
}

#[cfg(not(unix))]
pub fn current_hhmm() -> String {
    "--:--".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_24_hour_clock_with_leading_zeroes() {
        assert_eq!(format_hhmm(0, 0), "00:00");
        assert_eq!(format_hhmm(9, 5), "09:05");
        assert_eq!(format_hhmm(13, 37), "13:37");
        assert_eq!(format_hhmm(23, 59), "23:59");
    }
}
