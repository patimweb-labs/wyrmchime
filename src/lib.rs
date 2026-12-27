#[cfg(feature = "desktop")]
pub mod audio;
pub mod backup;
pub mod dice;
mod gate;
#[cfg(feature = "desktop")]
pub mod keys;
pub mod net;
#[cfg(feature = "desktop")]
pub mod screen;
pub mod server;
#[cfg(feature = "transcript")]
pub mod transcript;
#[cfg(feature = "desktop")]
pub mod update;
#[cfg(feature = "desktop")]
pub mod video;
pub mod web;

/// Settings, device key and own backgrounds of this user.
#[cfg(feature = "desktop")]
pub fn profile_dir() -> std::path::PathBuf {
    if let Some(dir) = std::env::var_os("WYRMCHIME_PROFILE") {
        return dir.into();
    }
    let home = if cfg!(windows) { "APPDATA" } else { "HOME" };
    std::path::PathBuf::from(std::env::var_os(home).unwrap_or_else(|| ".".into()))
        .join(".wyrmchime")
}
