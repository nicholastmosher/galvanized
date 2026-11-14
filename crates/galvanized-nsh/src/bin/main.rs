//! Runs the Rust application directly on the machine's native backend.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> impl std::process::Termination {
    env_logger::init();

    let app_registry = galvanized_nsh::registry();
    platform::set_ui_sets(vec![nsh_base::registry(), app_registry]);

    let app_id = "com.example.galvanizednsh";
    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<galvanized_nsh::App>().app_id(app_id)),
        platform::AppOptions {
            title: "GalvaniZed — Doc Binding Demo".to_owned(),
            app_id: app_id.to_owned(),
            size: (480, 640),
            ..Default::default()
        },
    )
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!(
    "Run this binary on macOS, Windows or Linux; use the TSX entry with nsh run for iOS and Android."
);
