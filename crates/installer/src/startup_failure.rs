//! A start that fails before the window is up, said where the player sees it (a player's
//! report from Windows 11, 2026-12-02: a console flashed, the launcher closed, and nothing was
//! left - no window, no log, not even its folder).
//!
//! Every panic goes to the log with its backtrace, on any thread. One on the thread that draws,
//! or an error that keeps the window from opening, is also shown: on Windows in a message box,
//! since the program has no console there; on Linux on stderr, where the terminal or the
//! desktop's journal has it.

/// Log every panic - its message, where, and the backtrace - before the default report, and
/// show one on the main thread: that one ends the program.
pub fn catch_panics() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed");
        crate::log_detail(&format!("panic on thread {name}: {info}\n{backtrace}"));
        if name == "main" {
            say(&format!("Vox Populi Launcher stopped: {info}"));
        }
        default(info);
    }));
}

/// Show `problem`, and where the log with the detail is, then return.
pub fn say(problem: &str) {
    let log = crate::log_file().map_or_else(String::new, |path| {
        format!("\n\nThe details are in {}", path.display())
    });
    let text = format!("{problem}{log}");
    crate::log_detail(problem);
    show(&text);
}

#[cfg(windows)]
fn show(text: &str) {
    platform::message_box("Vox Populi Launcher", text);
}

#[cfg(not(windows))]
fn show(text: &str) {
    eprintln!("{text}");
}

/// The platform adapter (rule 4): Windows' own message box, the one window that needs no GPU.
#[cfg(windows)]
mod platform {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    #[expect(
        unsafe_code,
        reason = "rule 18: the platform adapter for Windows' message box, a C function"
    )]
    pub(super) fn message_box(caption: &str, text: &str) {
        let (caption, text) = (wide(caption), wide(text));
        // SAFETY: both pointers are to NUL-terminated UTF-16 buffers that outlive the call; a
        // null owner window is allowed and makes the box stand alone.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                caption.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}
