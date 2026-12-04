//! Runs the Rust application directly on the machine's native backend.
//!
//! Development flags (before the platform spawns the app's tasks):
//!
//! - `--data-dir <path>` — run this instance against `path`
//!   (`galvanized_store::set_data_dir_override`);
//! - `--peer <label>` — shorthand for `--data-dir
//!   <standard>/peer-<label>`, so several development peers can run side
//!   by side on one device (each gets its own redb file, vault registry
//!   and SUK store).
//!
//! The same overrides are also readable as env variables
//! (`GALVANIZED_DATA_DIR`, `GALVANIZED_PEER`) — see
//! `galvanized_store::data_dir` — which covers launches that do not go
//! through this binary (the `nsh run` TSX entry).

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

/// Apply `--data-dir`/`--peer` (flags carry `None` for missing values so
/// usage errors exit before the app boots).
fn apply_data_dir_flags() {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let (flag, value) = match arg.as_str() {
            "--data-dir" | "--peer" => {
                let Some(value) = args.next() else {
                    eprintln!(
                        "{arg} needs a value\nusage: {} [--data-dir <path> | --peer <label>]",
                        std::env::args().next().unwrap_or_default()
                    );
                    std::process::exit(2);
                };
                (arg, value)
            }
            other => {
                eprintln!(
                    "unknown flag {other}\nusage: {} [--data-dir <path> | --peer <label>]",
                    std::env::args().next().unwrap_or_default()
                );
                std::process::exit(2);
            }
        };
        let dir = if flag == "--peer" {
            galvanized_store::peer_data_dir(&value)
        } else {
            std::path::PathBuf::from(value)
        };
        galvanized_store::set_data_dir_override(Some(dir));
    }
}

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> impl std::process::Termination {
    env_logger::init();
    apply_data_dir_flags();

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
