//! Small persistent application preferences, stored beside recent documents and the instance lock.

use crate::fonts::Face;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PageMargins {
    Reduced,
    Normal,
    Large,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settings {
    pub dark: bool,
    pub min_table_font: u8,
    pub max_table_lines_enabled: bool,
    pub max_table_lines: u8,
    pub min_table_font_enabled: bool,
    pub page_margins: PageMargins,
    pub face: Face,
    pub text_size: u8,
    /// Page zoom, in per cent.
    pub zoom: u16,
    pub outline: bool,
    pub line_numbers: bool,
    /// Write edited files without being asked to.
    pub autosave: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: false,
            min_table_font: 11,
            max_table_lines_enabled: false,
            max_table_lines: 3,
            min_table_font_enabled: false,
            page_margins: PageMargins::Reduced,
            face: Face::Sans,
            text_size: 17,
            // Leave a visible workspace gutter around the page at first launch.
            zoom: 95,
            outline: true,
            line_numbers: true,
            autosave: false,
        }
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

fn parse(contents: &str) -> Settings {
    let mut settings = Settings::default();
    for line in contents.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "dark" => settings.dark = value.trim() == "true",
            "min_table_font" => {
                if let Ok(n) = value.trim().parse::<u8>() {
                    settings.min_table_font = n.clamp(6, 14);
                }
            }
            "max_table_lines_enabled" => settings.max_table_lines_enabled = value.trim() == "true",
            "max_table_lines" => {
                if let Ok(n) = value.trim().parse::<u8>() {
                    settings.max_table_lines = n.clamp(1, 12);
                }
            }
            "min_table_font_enabled" => settings.min_table_font_enabled = value.trim() == "true",
            "page_margins" => {
                settings.page_margins = match value.trim() {
                    "normal" => PageMargins::Normal,
                    "large" => PageMargins::Large,
                    _ => PageMargins::Reduced,
                }
            }
            "font" => settings.face = if value.trim() == "serif" { Face::Serif } else { Face::Sans },
            "text_size" => {
                if let Ok(n) = value.trim().parse::<u8>() {
                    settings.text_size = n.clamp(12, 26);
                }
            }
            "zoom" => {
                if let Ok(n) = value.trim().parse::<u16>() {
                    settings.zoom = n.clamp(50, 200);
                }
            }
            "outline" => settings.outline = value.trim() != "false",
            "line_numbers" => settings.line_numbers = value.trim() != "false",
            "autosave" => settings.autosave = value.trim() == "true",
            _ => {}
        }
    }
    settings
}

fn load_from(path: &std::path::Path) -> Settings {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return Settings::default();
    };
    parse(&contents)
}

fn save_to(path: &std::path::Path, settings: &Settings) {
    if let Some(dir) = path.parent() {
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
    }
    let contents = format!(
        "dark={}\nmax_table_lines_enabled={}\nmax_table_lines={}\nmin_table_font_enabled={}\nmin_table_font={}\npage_margins={}\nfont={}\ntext_size={}\nzoom={}\noutline={}\nline_numbers={}\nautosave={}\n",
        settings.dark,
        settings.max_table_lines_enabled,
        settings.max_table_lines.clamp(1, 12),
        settings.min_table_font_enabled,
        settings.min_table_font.clamp(6, 14),
        match settings.page_margins { PageMargins::Reduced => "reduced", PageMargins::Normal => "normal", PageMargins::Large => "large" },
        match settings.face { Face::Sans => "sans", Face::Serif => "serif" },
        settings.text_size,
        settings.zoom,
        settings.outline,
        settings.line_numbers,
        settings.autosave,
    );
    let _ = std::fs::write(path, contents);
}

pub fn load() -> Settings {
    let Some(path) = settings_path() else {
        return Settings::default();
    };
    load_from(&path)
}

pub fn save(settings: &Settings) {
    let Some(path) = settings_path() else { return };
    save_to(&path, settings);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_theme_and_independent_table_preferences() {
        let value = parse("dark=true\nmax_table_lines_enabled=true\nmax_table_lines=5\nmin_table_font_enabled=true\nmin_table_font=10\n");
        assert_eq!(
            value,
            Settings {
                dark: true,
                max_table_lines_enabled: true,
                max_table_lines: 5,
                min_table_font_enabled: true,
                min_table_font: 10,
                ..Settings::default()
            }
        );
    }

    #[test]
    fn clamps_values_and_defaults_missing_preferences() {
        let value = parse("max_table_lines=99\nmin_table_font=99\n");
        assert_eq!(value.max_table_lines, 12);
        assert_eq!(value.min_table_font, 14);
        assert!(!value.max_table_lines_enabled);
        assert!(!value.min_table_font_enabled);
        let value = parse("max_table_lines=0\nmin_table_font=2\n");
        assert_eq!(value.max_table_lines, 1);
        assert_eq!(value.min_table_font, 6);
    }

    #[test]
    fn old_settings_files_remain_readable() {
        let value = parse("dark=true\ntable_layout=overflow\nmin_table_font=9\n");
        assert_eq!(value.dark, true);
        assert_eq!(value.min_table_font, 9);
        assert_eq!(value.max_table_lines, 3);
        assert!(!value.autosave);
    }

    #[test]
    fn saves_and_reloads_preferences_from_disk() {
        let dir = std::env::temp_dir().join(format!(
            "markdown-writer-settings-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = dir.join("settings.txt");
        let value = Settings {
            dark: true,
            max_table_lines_enabled: false,
            max_table_lines: 4,
            min_table_font_enabled: false,
            min_table_font: 12,
            face: Face::Serif,
            text_size: 21,
            zoom: 120,
            outline: false,
            line_numbers: false,
            autosave: true,
            ..Settings::default()
        };
        save_to(&path, &value);
        assert_eq!(load_from(&path), value);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ignores_malformed_settings_lines() {
        let value = parse(
            "garbage\ndark=maybe\nmax_table_lines=not-a-number\nmin_table_font=not-a-number\n",
        );
        assert_eq!(value, Settings::default());
    }
}
