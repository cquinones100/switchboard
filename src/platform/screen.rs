//! The scale of the screen a terminal's window is on: device pixels to a
//! point, as a hundredth (200 on a Retina screen), which the browser view
//! draws its page at (src/browser/zoom.rs).
//!
//! Nothing a terminal says names its screen, and its font's size doesn't
//! give it away: a small font on a Retina screen has the cells of a large
//! one elsewhere. macOS says where every window is and whose, with no
//! permission asked (only their titles need one), so the terminal's window
//! is found among those of the programs this one runs under, or, where a
//! terminal runs its shells from a daemon (iTerm2), of the app it names
//! itself as. Of several, it is the front one of those its cells fill but
//! for a title bar and padding, else (Switchboard in one of the terminal's
//! own splits) the front one: it is looked for as you attach or resize the
//! terminal, which is then in front. With every screen of one scale there
//! is nothing to find. On Linux nothing says it,
//! and the view goes by the font.

/// A rectangle on the desktop, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Area {
    /// How much of it another covers.
    fn shared(&self, other: &Area) -> f64 {
        let across = (self.x + self.w).min(other.x + other.w) - self.x.max(other.x);
        let down = (self.y + self.h).min(other.y + other.h) - self.y.max(other.y);
        across.max(0.0) * down.max(0.0)
    }
}

/// The most points a terminal's window has past its cells, across and down.
const PADDING: (f64, f64) = (60.0, 120.0);

/// A screen: where it is, and its scale in hundredths.
type Screen = (Area, u16);

/// The scale of the screen the window that shows `pixels` (0 where the
/// terminal didn't say) is mostly on, of `windows`, the front one first.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn scale_of(screens: &[Screen], windows: &[Area], pixels: (u16, u16)) -> Option<u16> {
    let &(_, first) = screens.first()?;
    if screens.iter().all(|(_, scale)| *scale == first) {
        return Some(first);
    }
    let on = |window: &Area| {
        let shared = screens
            .iter()
            .map(|(at, scale)| (window.shared(at), *scale));
        let most = shared.max_by(|a, b| a.0.total_cmp(&b.0));
        most.filter(|(shared, _)| *shared > 0.0).map(|(_, s)| s)
    };
    // Whether the cells fill the window but for its padding, title bar and
    // tabs, in points; one smaller than its cells isn't it.
    let filled = |window: &Area, scale: u16| {
        let scale = f64::from(scale) / 100.0;
        let across = window.w - f64::from(pixels.0) / scale;
        let down = window.h - f64::from(pixels.1) / scale;
        (-2.0..=PADDING.0).contains(&across) && (-2.0..=PADDING.1).contains(&down)
    };
    let placed: Vec<(&Area, u16)> = windows.iter().filter_map(|w| Some((w, on(w)?))).collect();
    let its = placed.iter().find(|(w, scale)| filled(w, *scale));
    its.or(placed.first()).map(|(_, scale)| *scale)
}

/// The scale of the screen this terminal's window is on, in hundredths, its
/// cells filling `pixels` and `app` what it names itself; none where the
/// system doesn't say.
#[cfg(target_os = "macos")]
pub fn scale(pixels: (u16, u16), app: &str) -> Option<u16> {
    let screens = macos::screens();
    let one_scale = screens.windows(2).all(|s| s[0].1 == s[1].1);
    let windows = if one_scale {
        Vec::new()
    } else {
        macos::windows(app)
    };
    scale_of(&screens, &windows, pixels)
}

#[cfg(not(target_os = "macos"))]
pub fn scale(_pixels: (u16, u16), _app: &str) -> Option<u16> {
    None
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{c_char, c_int, c_long, c_void};

    use super::{Area, Screen};

    type Ref = *const c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    impl From<CGRect> for Area {
        fn from(r: CGRect) -> Area {
            Area {
                x: r.x,
                y: r.y,
                w: r.w,
                h: r.h,
            }
        }
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        static kCGWindowOwnerPID: Ref;
        static kCGWindowOwnerName: Ref;
        static kCGWindowLayer: Ref;
        static kCGWindowBounds: Ref;
        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> Ref;
        fn CGRectMakeWithDictionaryRepresentation(dict: Ref, rect: *mut CGRect) -> bool;
        fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayBounds(display: u32) -> CGRect;
        fn CGDisplayCopyDisplayMode(display: u32) -> Ref;
        fn CGDisplayModeGetWidth(mode: Ref) -> usize;
        fn CGDisplayModeGetPixelWidth(mode: Ref) -> usize;
        fn CGDisplayModeRelease(mode: Ref);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFArrayGetCount(array: Ref) -> c_long;
        fn CFArrayGetValueAtIndex(array: Ref, at: c_long) -> Ref;
        fn CFDictionaryGetValue(dict: Ref, key: Ref) -> Ref;
        fn CFNumberGetValue(number: Ref, kind: c_long, out: *mut c_void) -> bool;
        fn CFStringGetCString(string: Ref, out: *mut c_char, size: c_long, encoding: u32) -> bool;
        fn CFRelease(of: Ref);
    }

    /// `kCGWindowListOptionOnScreenOnly`.
    const ON_SCREEN: u32 = 1;
    /// `kCFNumberSInt32Type`.
    const SINT32: c_long = 3;
    /// `kCFStringEncodingUTF8`.
    const UTF8: u32 = 0x0800_0100;

    /// The screens in use.
    pub fn screens() -> Vec<Screen> {
        let mut ids = [0u32; 16];
        let mut count = 0u32;
        // SAFETY: at most 16 ids written to 16, and how many.
        if unsafe { CGGetActiveDisplayList(16, ids.as_mut_ptr(), &raw mut count) } != 0 {
            return Vec::new();
        }
        ids.iter()
            .take(count as usize)
            .filter_map(|&id| {
                // SAFETY: the mode is released once read, and null checked.
                let (points, pixels, bounds) = unsafe {
                    let mode = CGDisplayCopyDisplayMode(id);
                    if mode.is_null() {
                        return None;
                    }
                    let widths = (
                        CGDisplayModeGetWidth(mode),
                        CGDisplayModeGetPixelWidth(mode),
                    );
                    CGDisplayModeRelease(mode);
                    (widths.0, widths.1, CGDisplayBounds(id))
                };
                let scale = (pixels * 100).checked_div(points)?;
                Some((bounds.into(), u16::try_from(scale).ok()?))
            })
            .collect()
    }

    /// The windows on screen of the programs this one runs under, else of
    /// the app `named`, the front one first.
    pub fn windows(named: &str) -> Vec<Area> {
        let above = programs_above();
        let all = on_screen();
        let ours = all.iter().filter(|w| above.contains(&w.pid));
        let ours: Vec<Area> = ours.map(|w| w.at).collect();
        if !ours.is_empty() {
            return ours;
        }
        // "iTerm.app" is iTerm2's, "WezTerm" wezterm-gui's.
        let named = named.trim_end_matches(".app").to_lowercase();
        all.iter()
            .filter(|w| !named.is_empty() && w.owner.to_lowercase().starts_with(&named))
            .map(|w| w.at)
            .collect()
    }

    struct Window {
        pid: i32,
        owner: String,
        at: Area,
    }

    /// The ordinary windows on screen (layer 0), the front one first.
    fn on_screen() -> Vec<Window> {
        // SAFETY: the list is released once read; what is read of it is
        // checked for null and copied out.
        unsafe {
            let list = CGWindowListCopyWindowInfo(ON_SCREEN, 0);
            if list.is_null() {
                return Vec::new();
            }
            let windows = (0..CFArrayGetCount(list))
                .filter_map(|i| {
                    let window = CFArrayGetValueAtIndex(list, i);
                    if number(window, kCGWindowLayer)? != 0 {
                        return None;
                    }
                    let bounds = CFDictionaryGetValue(window, kCGWindowBounds);
                    let mut rect = CGRect::default();
                    if bounds.is_null()
                        || !CGRectMakeWithDictionaryRepresentation(bounds, &raw mut rect)
                    {
                        return None;
                    }
                    Some(Window {
                        pid: number(window, kCGWindowOwnerPID)?,
                        owner: string(window, kCGWindowOwnerName).unwrap_or_default(),
                        at: rect.into(),
                    })
                })
                .collect();
            CFRelease(list);
            windows
        }
    }

    /// A number of a window's.
    ///
    /// # Safety
    /// `dict` is a CFDictionary whose value for `key` is a CFNumber.
    unsafe fn number(dict: Ref, key: Ref) -> Option<i32> {
        let mut out = 0i32;
        // SAFETY: as the function's; an i32 is written where one is asked.
        unsafe {
            let value = CFDictionaryGetValue(dict, key);
            (!value.is_null() && CFNumberGetValue(value, SINT32, (&raw mut out).cast()))
                .then_some(out)
        }
    }

    /// A string of a window's, of 255 bytes at most.
    ///
    /// # Safety
    /// `dict` is a CFDictionary whose value for `key` is a CFString.
    unsafe fn string(dict: Ref, key: Ref) -> Option<String> {
        let mut out = [0 as c_char; 256];
        // SAFETY: as the function's; at most 256 bytes are written, ended by
        // a zero where it says it wrote them.
        unsafe {
            let value = CFDictionaryGetValue(dict, key);
            if value.is_null() || !CFStringGetCString(value, out.as_mut_ptr(), 256, UTF8) {
                return None;
            }
            let text = std::ffi::CStr::from_ptr(out.as_ptr());
            Some(text.to_string_lossy().into_owned())
        }
    }

    /// This program's parent, its parent's, and so on, the terminal's app
    /// among them.
    fn programs_above() -> Vec<i32> {
        let mut above = Vec::new();
        // SAFETY: getppid only reads.
        let mut pid = unsafe { libc::getppid() };
        while pid > 1 && !above.contains(&pid) {
            above.push(pid);
            pid = parent_of(pid).unwrap_or(0);
        }
        above
    }

    /// A program's parent, asked the short way, which answers for another
    /// user's too (`login`, root's, between the terminal and its shell).
    fn parent_of(pid: i32) -> Option<i32> {
        // SAFETY: a plain struct, filled by the call as far as it says.
        let mut info: libc::proc_bsdshortinfo = unsafe { std::mem::zeroed() };
        let size = size_of::<libc::proc_bsdshortinfo>() as c_int;
        let got = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDT_SHORTBSDINFO,
                0,
                (&raw mut info).cast(),
                size,
            )
        };
        (got == size).then_some(info.pbsi_ppid as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64, y: f64, w: f64, h: f64) -> Area {
        Area { x, y, w, h }
    }

    /// A Retina laptop's screen, and one that isn't at its right.
    fn two() -> [Screen; 2] {
        [
            (at(0.0, 0.0, 1512.0, 982.0), 200),
            (at(1512.0, 0.0, 1920.0, 1080.0), 100),
        ]
    }

    #[test]
    fn screens_of_one_scale_need_no_window() {
        let one = [(at(0.0, 0.0, 2560.0, 1440.0), 200)];
        assert_eq!(scale_of(&one, &[], (800, 600)), Some(200));
        assert_eq!(scale_of(&[], &[], (800, 600)), None);
        assert_eq!(scale_of(&two(), &[], (800, 600)), None, "no window found");
    }

    #[test]
    fn a_window_s_scale_is_that_of_the_screen_it_is_mostly_on() {
        let on = |x| scale_of(&two(), &[at(x, 100.0, 800.0, 600.0)], (0, 0));
        assert_eq!(on(100.0), Some(200));
        assert_eq!(on(1000.0), Some(200), "512 of its 800 points");
        assert_eq!(on(1300.0), Some(100));
        assert_eq!(on(9000.0), None, "on neither");
    }

    #[test]
    fn of_two_windows_of_one_terminal_it_is_the_one_its_cells_fill() {
        let retina = at(100.0, 50.0, 800.0, 600.0);
        let other = at(1600.0, 50.0, 1000.0, 700.0);
        let windows = [other, retina];
        assert_eq!(scale_of(&two(), &windows, (1590, 1130)), Some(200));
        assert_eq!(scale_of(&two(), &windows, (990, 660)), Some(100));
        // One of the terminal's splits fills neither: the one in front.
        assert_eq!(scale_of(&two(), &windows, (700, 300)), Some(100));
        // None is large enough (it was just resized): the one in front.
        assert_eq!(scale_of(&two(), &windows, (3000, 3000)), Some(100));
    }

    /// A window filling each of two 4K screens, one of them at twice the
    /// scale, has the same pixels on both.
    #[test]
    fn of_two_windows_its_cells_fill_it_is_the_one_in_front() {
        let screens = [
            (at(0.0, 0.0, 1920.0, 1080.0), 200),
            (at(1920.0, 0.0, 3840.0, 2160.0), 100),
        ];
        let retina = at(0.0, 25.0, 1920.0, 1055.0);
        let other = at(1920.0, 25.0, 3840.0, 2135.0);
        for (windows, scale) in [([retina, other], 200), ([other, retina], 100)] {
            assert_eq!(scale_of(&screens, &windows, (3836, 2050)), Some(scale));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn this_mac_s_screens_have_a_scale() {
        for (at, scale) in macos::screens() {
            assert!(at.w > 0.0 && (100..=400).contains(&scale), "{at:?} {scale}");
        }
        macos::windows("no such terminal");
    }
}
