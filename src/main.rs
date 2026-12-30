//! DisplayRig runs one Windows process. The tray and global shortcuts send
//! commands to the GPUI event loop in `app::runtime`.
//!
//! For a profile switch, start in `app::profile_switch`. The saved layout
//! lives in `profiles`, while `displays::configuration` applies it to Windows.
//! Brightness requests go through `app::brightness` and the monitor controls
//! in `displays`. Only controls shared by views belong in `app::components`.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
rust_i18n::i18n!("locales", fallback = "en");
#[cfg(windows)]
#[macro_use]
mod i18n;
#[cfg(windows)]
mod analytics;
#[cfg(windows)]
mod app;
#[cfg(windows)]
mod displays;
#[cfg(windows)]
mod logs;
#[cfg(windows)]
mod package;
#[cfg(windows)]
mod profiles;
#[cfg(windows)]
mod shortcuts;
#[cfg(windows)]
mod startup;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod updates;

#[cfg(windows)]
fn acquire_instance() -> anyhow::Result<Option<std::os::windows::io::OwnedHandle>> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::core::w;

    // SAFETY: The name is NUL terminated and the mutex uses default security.
    let instance = unsafe { CreateMutexW(None, false, w!("Local\\DisplayRig-0b309a31"))? };
    // SAFETY: Read the calling thread's last-error value before any other Win32 call.
    let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    // SAFETY: CreateMutexW returned an open handle whose ownership transfers here.
    let instance = unsafe { OwnedHandle::from_raw_handle(instance.0) };
    Ok((!already_running).then_some(instance))
}

#[cfg(windows)]
fn run(first_run: bool, packaged: bool) {
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };

    // SAFETY: This requests physical coordinates before creating any UI windows.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    analytics::init(first_run, packaged);
    logs::info(
        "DisplayRig started",
        [
            ("first_run", first_run.into()),
            ("packaged", packaged.into()),
        ],
    );
    app::run(first_run, packaged);
    analytics::shutdown();
}

#[cfg(windows)]
fn data_dir() -> anyhow::Result<std::path::PathBuf> {
    use anyhow::{Context, ensure};

    let local = std::env::var_os("LOCALAPPDATA").context(tr!("data_missing"))?;
    let local = std::path::PathBuf::from(local);
    ensure!(local.is_absolute(), tr!("data_path"));
    Ok(local.join("DisplayRig"))
}

#[cfg(windows)]
fn main() {
    #[cfg(debug_assertions)]
    if std::env::args().any(|arg| arg == "--fluent-smoke") {
        app::fluent_smoke();
        return;
    }
    #[cfg(debug_assertions)]
    if std::env::args().any(|arg| {
        matches!(
            arg.as_str(),
            "--tray-brightness-frame-bench" | "--popover-frame-bench"
        )
    }) {
        app::tray_brightness_benchmark();
        return;
    }
    #[cfg(debug_assertions)]
    if let Some(theme) = std::env::args().find_map(|arg| {
        if arg == "--welcome-preview" {
            return Some(String::new());
        }
        arg.strip_prefix("--welcome-preview=").map(str::to_owned)
    }) {
        let onboarding = !std::env::args().any(|arg| arg == "--consent-only");
        analytics::preview(onboarding);
        app::preview_welcome(&theme, onboarding);
        return;
    }
    #[cfg(debug_assertions)]
    if let Some(scene) =
        std::env::args().find_map(|arg| arg.strip_prefix("--store-scene=").map(str::to_owned))
    {
        analytics::preview(false);
        app::preview_store_scene(&scene);
        return;
    }
    #[cfg(debug_assertions)]
    if std::env::args().any(|arg| arg == "--settings-preview") {
        analytics::preview(false);
        app::preview_settings();
        return;
    }
    #[cfg(debug_assertions)]
    if let Some(monitors) = std::env::args().find_map(|arg| {
        if arg == "--brightness-hud-preview" {
            return Some(None);
        }
        arg.strip_prefix("--brightness-hud-preview=")
            .and_then(|value| value.parse::<usize>().ok())
            .map(Some)
    }) {
        app::preview_brightness_hud(monitors);
        return;
    }
    #[cfg(debug_assertions)]
    if std::env::args().any(|arg| {
        matches!(
            arg.as_str(),
            "--tray-brightness-preview" | "--popover-preview"
        )
    }) {
        app::preview_tray_brightness();
        return;
    }
    let instance = acquire_instance();
    if package::is_packaged() {
        match instance {
            Ok(Some(_instance)) => run(false, true),
            Ok(None) => {}
            Err(error) => tray::show_error(&tr!("run_error", error = format!("{error:#}"))),
        }
        return;
    }
    #[cfg(debug_assertions)]
    let simulated_first_run = std::env::args().any(|arg| arg == "--first-run");
    #[cfg(not(debug_assertions))]
    let simulated_first_run = false;
    let mut first_run = simulated_first_run;
    velopack::VelopackApp::build()
        .set_auto_apply_on_startup(matches!(&instance, Ok(Some(_))))
        .on_first_run(|_| first_run = true)
        .on_before_uninstall_fast_callback(|_| {
            let _ = startup::set_unpacked_enabled(false);
        })
        .run();

    match instance {
        Ok(Some(_instance)) => {
            #[cfg(debug_assertions)]
            if simulated_first_run {
                analytics::preview(true);
            }
            run(first_run, false);
        }
        Ok(None) => {}
        Err(error) => tray::show_error(&tr!("run_error", error = format!("{error:#}"))),
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("DisplayRig requires Windows.");
    std::process::ExitCode::FAILURE
}
