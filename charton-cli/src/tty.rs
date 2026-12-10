//! How big the terminal is, without a dependency.
//!
//! An inline chart is drawn into the user's shell, so the cell budget has to
//! come from the terminal itself. Two platform calls cover every target the
//! release pipeline ships:
//!
//! - unix: `ioctl(TIOCGWINSZ)` on stdout's descriptor;
//! - windows: `GetConsoleScreenBufferInfo` on the console output handle.
//!
//! Both are the *only* things the `terminal_size` crate did for us, and both
//! fail when stdout is not a terminal — a pipe, a file, a CI log. That is the
//! normal case for this program, so the failure path is not an error: the chart
//! falls back to [`FALLBACK_COLS`]×[`FALLBACK_ROWS`]. `COLUMNS`/`LINES` are
//! deliberately not consulted, because a chart piped into a file must be the
//! same size in every shell that runs it — which is also what keeps the inline
//! tests in `tests/cli.rs` (stdout captured, i.e. a pipe) deterministic.

use charton::terminal::{FALLBACK_COLS, FALLBACK_ROWS};

/// Columns and rows of the terminal charton is drawing into.
pub fn size() -> (usize, usize) {
    os::query().unwrap_or((FALLBACK_COLS, FALLBACK_ROWS))
}

// `TIOCGWINSZ` is a per-kernel ABI number, not a protocol: the four families
// below cover every target charton ships for or is likely to be built for.
// Anything else takes the fallback rather than guessing a request number.
#[cfg(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly",
))]
mod os {
    use std::os::raw::{c_int, c_ulong};

    /// `struct winsize`, The Open Group's terminal size structure.
    #[repr(C)]
    struct WinSize {
        rows: u16,
        cols: u16,
        xpixel: u16,
        ypixel: u16,
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    const TIOCGWINSZ: c_ulong = 0x5413;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    const TIOCGWINSZ: c_ulong = 0x4008_7468;

    unsafe extern "C" {
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    }

    pub(super) fn query() -> Option<(usize, usize)> {
        let mut size = WinSize {
            rows: 0,
            cols: 0,
            xpixel: 0,
            ypixel: 0,
        };
        // SAFETY: `1` is stdout's descriptor, `TIOCGWINSZ` is the request that
        // writes a `WinSize` through the third argument, and the pointer is to a
        // live local. The call writes and never reads through it.
        let result = unsafe { ioctl(1, TIOCGWINSZ, std::ptr::from_mut(&mut size)) };
        if result != 0 {
            return None;
        }
        let (cols, rows) = (usize::from(size.cols), usize::from(size.rows));
        // A terminal that reports nothing is a terminal we cannot use.
        (cols > 0 && rows > 0).then_some((cols, rows))
    }
}

#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly",
    ))
))]
mod os {
    /// A unix whose `TIOCGWINSZ` this build does not know: no answer.
    pub(super) fn query() -> Option<(usize, usize)> {
        None
    }
}

#[cfg(windows)]
mod os {
    use std::os::raw::{c_int, c_ushort, c_void};

    /// `COORD`: a cell position in the console buffer.
    #[repr(C)]
    struct Coord {
        x: i16,
        y: i16,
    }

    /// `SMALL_RECT`: an inclusive cell rectangle.
    #[repr(C)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }

    /// `CONSOLE_SCREEN_BUFFER_INFO`, in the order the SDK declares it.
    #[repr(C)]
    struct ConsoleScreenBufferInfo {
        size: Coord,
        cursor: Coord,
        attributes: c_ushort,
        window: SmallRect,
        maximum_window: Coord,
    }

    /// `STD_OUTPUT_HANDLE`, i.e. `(DWORD)-11`.
    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn GetConsoleScreenBufferInfo(
            handle: *mut c_void,
            info: *mut ConsoleScreenBufferInfo,
        ) -> c_int;
    }

    pub(super) fn query() -> Option<(usize, usize)> {
        // SAFETY: the two calls take and return plain handles and a pointer to a
        // live, zeroed local whose layout is the SDK's.
        unsafe {
            let handle = GetStdHandle(STD_OUTPUT_HANDLE);
            if handle.is_null() || handle as isize == -1 {
                return None;
            }
            let mut info: ConsoleScreenBufferInfo = std::mem::zeroed();
            // Fails for a pipe or a file, which is the answer we want.
            if GetConsoleScreenBufferInfo(handle, &mut info) == 0 {
                return None;
            }
            let cols = (i32::from(info.window.right) - i32::from(info.window.left) + 1) as usize;
            let rows = (i32::from(info.window.bottom) - i32::from(info.window.top) + 1) as usize;
            (cols > 0 && rows > 0).then_some((cols, rows))
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod os {
    /// A platform with neither call: no answer.
    pub(super) fn query() -> Option<(usize, usize)> {
        None
    }
}
