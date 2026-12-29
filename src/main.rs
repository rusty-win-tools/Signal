#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod desktop;
mod monitor;

fn main() {
    pulse_ui::run("Signal", app::Signal::new);
}
