#![cfg_attr(windows, windows_subsystem = "windows")]
mod audio;
mod dsp;
mod gui;
fn main() {
    wxdragon::main(|_| gui::run()).unwrap()
}
