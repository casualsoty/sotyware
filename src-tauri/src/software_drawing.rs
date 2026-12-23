//! Linux: the windows' pages are drawn by the processor, without the
//! browser engine's accelerated compositing (ADR-085).
//!
//! For compositing on the graphics card WebKitGTK loads the whole OpenGL
//! stack into its page process and keeps every layer in buffers, which an
//! integrated graphics card takes from the computer's memory: more than half
//! of all sotyware used. Its pages are small and mostly still; drawn by the
//! processor they stay at 60 frames a second.
//!
//! Through WebKitGTK's environment variable, not its
//! `hardware-acceleration-policy` setting: Tauri hands out a window's webview
//! only once its page is loading, and WebKitGTK's page process crashes when
//! the setting changes between then and the first drawing (seen with 2.52.6
//! on Wayland: a blank dashboard).

/// Read by WebKitGTK when the first webview is created.
const VARIABLE: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";

/// Turns accelerated compositing off for every webview of this process,
/// unless the user has set the variable (`0` keeps the graphics card).
///
/// # Safety
///
/// Changes the environment: no other thread may run yet.
pub unsafe fn choose() {
    if std::env::var_os(VARIABLE).is_none() {
        // SAFETY: the caller's promise.
        unsafe { std::env::set_var(VARIABLE, "1") };
    }
}
