#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg_attr(not(windows), allow(dead_code))]
mod devices;
#[cfg_attr(not(windows), allow(dead_code))]
mod history;
#[cfg_attr(not(windows), allow(dead_code))]
mod protocol;
#[cfg(windows)]
mod drivers;
#[cfg(windows)]
mod hid;
#[cfg(windows)]
mod graph;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod strip;
#[cfg(windows)]
mod app;

#[cfg(windows)]
fn main() {
    app::run();
}
#[cfg(not(windows))]
fn main() {}
