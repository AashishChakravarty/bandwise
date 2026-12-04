//! Desktop entry point for Bandwise.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    bandwise_lib::run()
}
