#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

const DATA_DIR: &str = "GlassDrift OSS";

mod accent;
mod agenda;
mod ai_usage;
mod apps;
mod audio_visualizer;
mod calculator;
mod clipboard;
mod credentials;
mod destinations;
mod dock;
mod file_search;
mod glass;
mod icons;
mod launcher;
mod local_metrics;
mod media;
mod media_panel;
mod menu;
mod net;
mod panel;
mod perf;
mod pixabay;
mod preview;
mod quick_panel;
mod resource_data;
mod resource_monitor;
mod settings;
mod social;
mod status;
mod studio;
mod system_control;
mod taskbar;
mod theme;
mod tooltips;
mod tray;
mod ui;
mod ui_tools;
mod wallpaper;
mod wallpaper_browser;
mod web_search;
mod widget_data;
mod widget_icons;
mod widget_tiles;
mod widgets;
mod window_search;

use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
use windows::core::{PCWSTR, w};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn main() {
    perf::init();
    if let Err(error) = ui::run() {
        let message = wide(&format!("GlassDrift could not start.\n\n{error}"));
        // The UTF-16 message remains live for the duration of the modal call.
        unsafe {
            MessageBoxW(
                None,
                PCWSTR(message.as_ptr()),
                w!("GlassDrift"),
                MB_ICONERROR,
            )
        };
        std::process::exit(1);
    }
}
