//! Small persistent application preferences, stored beside the recent-file list.

use crate::style::TableLayout;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settings {
    pub dark: bool,
    pub table_layout: TableLayout,
    pub min_table_font: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self { dark: false, table_layout: TableLayout::Fit, min_table_font: 8 }
    }
}

fn settings_path() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("MDW_CONFIG_DIR") {
        return Some(PathBuf::from(dir).join("settings.txt"));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let dir = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Markdown Writer"))
    } else if cfg!(target_os = "macos") {
        home.map(|h| h.join("Library/Application Support/Markdown Writer"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home.map(|h| h.join(".config")))
            .map(|c| c.join("markdown-writer"))
    }?;
    Some(dir.join("settings.txt"))
}

pub fn load() -> Settings {
    let mut settings = Settings::default();
    let Some(path) = settings_path() else { return settings };
    let Ok(contents) = std::fs::read_to_string(path) else { return settings };
    for line in contents.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        match key.trim() {
            "dark" => settings.dark = value.trim() == "true",
            "table_layout" => settings.table_layout = match value.trim() {
                "overflow" => TableLayout::Overflow,
                "min_font" => TableLayout::MinFont,
                _ => TableLayout::Fit,
            },
            "min_table_font" => {
                if let Ok(n) = value.trim().parse::<u8>() {
                    settings.min_table_font = n.clamp(6, 14);
                }
            }
            _ => {}
        }
    }
    settings
}

pub fn save(settings: &Settings) {
    let Some(path) = settings_path() else { return };
    if let Some(dir) = path.parent() {
        if std::fs::create_dir_all(dir).is_err() { return; }
    }
    let layout = match settings.table_layout {
        TableLayout::Fit => "fit",
        TableLayout::Overflow => "overflow",
        TableLayout::MinFont => "min_font",
    };
    let contents = format!(
        "dark={}\ntable_layout={}\nmin_table_font={}\n",
        settings.dark, layout, settings.min_table_font.clamp(6, 14)
    );
    let _ = std::fs::write(path, contents);
}
