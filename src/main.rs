#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod edit;
mod find;
mod fonts;
mod history;
mod instance;
#[cfg(target_os = "macos")]
mod macmenu;
#[cfg(target_os = "macos")]
mod macopen;
mod markdown;
mod page;
mod pdf;
mod recent;
mod settings;
mod style;
mod table;
mod textfile;

use std::path::PathBuf;

/// The icon shown in the title bar and taskbar (drawn by assets/make_icon.py).
fn window_icon() -> Option<eframe::egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?.into_rgba8();
    Some(eframe::egui::IconData {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut screenshot: Option<PathBuf> = None;
    let mut open: Vec<PathBuf> = Vec::new();
    let mut start = app::Startup::default();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--screenshot" {
            screenshot = args.next().map(PathBuf::from);
        } else if let Some(v) = a.strip_prefix("--screenshot=") {
            screenshot = Some(PathBuf::from(v));
        } else if a == "--dark" {
            start.dark = true;
        } else if a == "--export-pdf" {
            start.export_pdf = args.next().map(PathBuf::from);
        } else if a == "--find" {
            start.find = args.next();
        } else if a == "--view" {
            start.view = args.next();
        } else if !a.starts_with("--") {
            open.push(PathBuf::from(a));
        }
    }
    let instance = if screenshot.is_none() && start.export_pdf.is_none() {
        match instance::Instance::start(&open)? {
            instance::Start::Primary(instance) => Some(instance),
            instance::Start::Forwarded => return Ok(()),
        }
    } else {
        None
    };

    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("Markdown Writer")
        .with_maximized(true)
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([640.0, 420.0])
        .with_drag_and_drop(true);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let mut options = eframe::NativeOptions::default();
    if screenshot.is_some() {
        // Open quietly: don't take focus from whatever the person is doing.
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(eframe::egui::WindowLevel::AlwaysOnBottom);
        }
        options.run_and_return = true;
    }
    #[cfg(target_os = "macos")]
    {
        // The app puts in its own menu bar (see macmenu.rs).
        let quiet = screenshot.is_some();
        options.event_loop_builder = Some(Box::new(move |builder| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_default_menu(false);
            if quiet {
                builder.with_activate_ignoring_other_apps(false);
            }
        }));
    }
    options.viewport = viewport;

    #[cfg(target_os = "macos")]
    macopen::listen();

    eframe::run_native(
        "Markdown Writer",
        options,
        Box::new(move |cc| Ok(Box::new(app::EditorApp::new(cc, open, screenshot, start, instance)))),
    )?;
    Ok(())
}
