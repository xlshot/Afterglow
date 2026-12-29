//! How often to draw. The graphics driver waits for the screen by keeping a processor core busy,
//! so frames are started just before the screen wants them rather than right after the last one.
use std::time::Duration;

/// Frames a second while music plays: the screen's own rate, or an even share of a very fast one.
fn rate(screen: u32) -> f32 {
    let screen = if (24..=1000).contains(&screen) { screen as f32 } else { 60.0 };
    screen / (screen / 80.0).ceil()
}
/// How long to rest after a frame that took `spent` so far.
pub fn rest(screen: u32, spent: Duration) -> Duration { Duration::from_secs_f32(0.86 / rate(screen)).saturating_sub(spent) }

/// Pictures a second of the screen the window is on; 0 if that can't be told.
#[cfg(windows)]
pub fn refresh(frame: &eframe::Frame) -> u32 {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[repr(C)]
    struct Monitor { size: u32, areas: [i32; 8], flags: u32, name: [u16; 32] }
    #[repr(C)]
    struct Mode { before: [u16; 34], size: u16, extra: u16, between: [u32; 28], rate: u32, after: [u32; 8] }
    const _: () = assert!(size_of::<Monitor>() == 104 && size_of::<Mode>() == 220 && std::mem::offset_of!(Mode, size) == 68 && std::mem::offset_of!(Mode, rate) == 184);
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MonitorFromWindow(window: isize, or: u32) -> isize;
        fn GetMonitorInfoW(monitor: isize, info: *mut Monitor) -> i32;
        fn EnumDisplaySettingsW(name: *const u16, which: u32, mode: *mut Mode) -> i32;
    }
    let Ok(RawWindowHandle::Win32(h)) = frame.window_handle().map(|h| h.as_raw()) else { return 0 };
    let mut monitor = Monitor { size: size_of::<Monitor>() as u32, areas: [0; 8], flags: 0, name: [0; 32] };
    let mut mode = Mode { before: [0; 34], size: size_of::<Mode>() as u16, extra: 0, between: [0; 28], rate: 0, after: [0; 8] };
    unsafe {
        if GetMonitorInfoW(MonitorFromWindow(h.hwnd.get(), 2), &mut monitor) == 0 { return 0; }
        if EnumDisplaySettingsW(monitor.name.as_ptr(), u32::MAX, &mut mode) == 0 { return 0; }
    }
    mode.rate
}
#[cfg(not(windows))]
pub fn refresh(_: &eframe::Frame) -> u32 { 0 }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frames_keep_step_with_the_screen() {
        assert_eq!([0, 59, 60, 75, 120, 144, 240].map(|s| rate(s).round() as u32), [60, 59, 60, 75, 60, 72, 80]);
        // A frame is asked for a little before the screen needs it, and at once if there's no time left.
        let whole = rest(60, Duration::ZERO).as_secs_f32();
        assert!(whole < 1.0 / 60.0 && whole > 0.8 / 60.0);
        assert_eq!(rest(60, Duration::from_millis(30)), Duration::ZERO);
    }
}
