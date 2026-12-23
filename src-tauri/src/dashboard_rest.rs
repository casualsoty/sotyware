//! The dashboard rests while nobody can see it: hidden in the tray or
//! minimized (ADR-083).
//!
//! WebKit (Linux, macOS) notices by itself that its window is out of sight
//! and stops drawing and animating. WebView2 does not: it draws as before
//! until its controller is told, which neither tao nor wry does when a
//! window is hidden or minimized. So on Windows [`follow`] tells it, and
//! asks it to give back the memory it can spare. The page's scripts still
//! run, with the timers slowed down as in a background tab; the work itself
//! is in Rust and does not notice.
//!
//! The state is read from the window on the event loop every time, never
//! handed over by whoever changed it: a shown dashboard whose webview was
//! left hidden would be blank, and this way the last call always sees the
//! window as it is.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Manager, Runtime};

use crate::DASHBOARD_LABEL;
use crate::performance::Performance;

/// Whether the dashboard can be seen, as last acted upon; managed state.
#[derive(Default)]
pub struct InSight(AtomicBool);

/// Lets the webview rest or wakes it, if the dashboard went out of sight or
/// came back since the last call.
pub fn follow<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.clone();
    let queued = app.run_on_main_thread(move || {
        let (Some(window), Some(seen)) = (
            handle.get_webview_window(DASHBOARD_LABEL),
            handle.try_state::<InSight>(),
        ) else {
            return;
        };
        // In doubt it is seen: a webview awake for nothing is harmless.
        let visible =
            window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false);
        if seen.0.swap(visible, Ordering::SeqCst) == visible {
            return;
        }
        #[cfg(windows)]
        webview2::set_awake(&window, visible);
        if let Some(performance) = handle.try_state::<Arc<Performance>>() {
            let performance = Arc::clone(&performance);
            tauri::async_runtime::spawn_blocking(move || performance.visibility_changed(visible));
        }
    });
    if let Err(e) = queued {
        eprintln!("sotyware: cannot check whether the dashboard is visible: {e}");
    }
}

/// [`follow`], after the event loop has finished what it is doing: for
/// events sent while the window is still changing.
pub fn follow_soon<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move { follow(&app) });
}

#[cfg(windows)]
mod webview2 {
    use tauri::{Runtime, WebviewWindow};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        ICoreWebView2_19,
    };
    use windows::core::Interface;

    pub fn set_awake<R: Runtime>(window: &WebviewWindow<R>, awake: bool) {
        // The webview inside the window, not the window: sets the
        // controller's `IsVisible`.
        let webview = window.as_ref();
        let told = if awake {
            webview.show()
        } else {
            webview.hide()
        };
        if let Err(e) = told {
            eprintln!("sotyware: cannot tell the webview whether it is visible: {e}");
        }
        // The window got the focus while its webview was still hidden and
        // could not pass it on: without this the keyboard would not reach
        // the page.
        if awake
            && window.is_focused().unwrap_or(false)
            && let Err(e) = webview.set_focus()
        {
            eprintln!("sotyware: cannot focus the webview: {e}");
        }
        let level = if awake {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
        } else {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
        };
        let asked = window.with_webview(move |webview| {
            // SAFETY: COM calls on the thread that owns the webview, where
            // Tauri runs this closure.
            let set = unsafe {
                webview
                    .controller()
                    .CoreWebView2()
                    .and_then(|w| w.cast::<ICoreWebView2_19>())
                    .and_then(|w| w.SetMemoryUsageTargetLevel(level))
            };
            // A WebView2 runtime older than 2023 cannot: it keeps its memory.
            if let Err(e) = set {
                eprintln!("sotyware: cannot set the webview's memory target: {e}");
            }
        });
        if let Err(e) = asked {
            eprintln!("sotyware: cannot reach the webview: {e}");
        }
    }
}
