use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Canonical multi-theme palette shared across Sentinel Studio (GPUI),
/// Sentinel Twin API (`/api/v1/twin/themes`), and Three.js Web Preview.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemePalette {
    pub id: &'static str,
    pub name: &'static str,
    pub bg0_h: u32,
    pub bg0: u32,
    pub bg1: u32,
    pub bg2: u32,
    pub fg0: u32,
    pub fg1: u32,
    pub muted: u32,
    pub accent: u32,
    pub yellow: u32,
    pub green: u32,
    pub aqua: u32,
    pub blue: u32,
    pub purple: u32,
    pub red: u32,
}

impl ThemePalette {
    pub fn domain_hex(&self, domain: &str) -> u32 {
        match domain {
            "electrical" => self.yellow,
            "plumbing" => self.blue,
            "hvac" => self.aqua,
            "networking" => self.purple,
            "security" => self.red,
            "seasonal" => self.accent,
            "furniture" => self.fg1,
            "environmental" | "site" => self.green,
            _ => self.accent,
        }
    }

    pub fn to_css_json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "name": self.name,
            "bg0_h": hex_str(self.bg0_h),
            "bg0": hex_str(self.bg0),
            "bg1": hex_str(self.bg1),
            "bg2": hex_str(self.bg2),
            "fg0": hex_str(self.fg0),
            "fg1": hex_str(self.fg1),
            "muted": hex_str(self.muted),
            "accent": hex_str(self.accent),
            "yellow": hex_str(self.yellow),
            "green": hex_str(self.green),
            "aqua": hex_str(self.aqua),
            "blue": hex_str(self.blue),
            "purple": hex_str(self.purple),
            "red": hex_str(self.red),
        })
    }
}

fn hex_str(v: u32) -> String {
    format!("#{v:06x}")
}

pub static THEMES: &[ThemePalette] = &[
    ThemePalette {
        id: "miller-slate",
        name: "Miller Slate",
        bg0_h: 0x121417,
        bg0: 0x181b1f,
        bg1: 0x20242a,
        bg2: 0x2c323b,
        fg0: 0xf1eee7,
        fg1: 0xd8d5ce,
        muted: 0x88929e,
        accent: 0xd4884e,
        yellow: 0xd9b36c,
        green: 0x7fa87c,
        aqua: 0x7aa0b4,
        blue: 0x7599bd,
        purple: 0xa48eb8,
        red: 0xd46a5e,
    },
    ThemePalette {
        id: "gruvbox-dark",
        name: "Gruvbox Dark",
        bg0_h: 0x1d2021,
        bg0: 0x282828,
        bg1: 0x3c3836,
        bg2: 0x504945,
        fg0: 0xfbf1c7,
        fg1: 0xebdbb2,
        muted: 0xa89984,
        accent: 0xfe8019,
        yellow: 0xfabd2f,
        green: 0xb8bb26,
        aqua: 0x8ec07c,
        blue: 0x83a598,
        purple: 0xd3869b,
        red: 0xfb4934,
    },
    ThemePalette {
        id: "sentinel-obsidian",
        name: "Sentinel Obsidian",
        bg0_h: 0x090d14,
        bg0: 0x121925,
        bg1: 0x1a2333,
        bg2: 0x2a374d,
        fg0: 0xf8fafc,
        fg1: 0xe2e8f0,
        muted: 0x94a3b8,
        accent: 0x00d4ff,
        yellow: 0xf59e0b,
        green: 0x10b981,
        aqua: 0x38bdf8,
        blue: 0x60a5fa,
        purple: 0x818cf8,
        red: 0xf4595e,
    },
    ThemePalette {
        id: "catppuccin-mocha",
        name: "Catppuccin Mocha",
        bg0_h: 0x11111b,
        bg0: 0x1e1e2e,
        bg1: 0x313244,
        bg2: 0x45475a,
        fg0: 0xf5e0dc,
        fg1: 0xcdd6f4,
        muted: 0xa6adc8,
        accent: 0xfab387,
        yellow: 0xf9e2af,
        green: 0xa6e3a1,
        aqua: 0x94e2d5,
        blue: 0x89b4fa,
        purple: 0xcba6f7,
        red: 0xf38ba8,
    },
    ThemePalette {
        id: "tokyo-night",
        name: "Tokyo Night",
        bg0_h: 0x16161e,
        bg0: 0x1a1b26,
        bg1: 0x24283b,
        bg2: 0x414868,
        fg0: 0xdce4ff,
        fg1: 0xc0caf5,
        muted: 0x7982a9,
        accent: 0xff9e64,
        yellow: 0xe0af68,
        green: 0x9ece6a,
        aqua: 0x73daca,
        blue: 0x7aa2f7,
        purple: 0xbb9af7,
        red: 0xf7768e,
    },
    ThemePalette {
        id: "nord",
        name: "Nord",
        bg0_h: 0x242933,
        bg0: 0x2e3440,
        bg1: 0x3b4252,
        bg2: 0x4c566a,
        fg0: 0xeceff4,
        fg1: 0xe5e9f0,
        muted: 0x9aa5b8,
        accent: 0xd08770,
        yellow: 0xebcb8b,
        green: 0xa3be8c,
        aqua: 0x8fbcbb,
        blue: 0x88c0d0,
        purple: 0xb48ead,
        red: 0xbf616a,
    },
    ThemePalette {
        id: "rose-pine",
        name: "Rosé Pine",
        bg0_h: 0x191724,
        bg0: 0x1f1d2e,
        bg1: 0x26233a,
        bg2: 0x403d52,
        fg0: 0xf2e9e1,
        fg1: 0xe0def4,
        muted: 0x908caa,
        accent: 0xea9a97,
        yellow: 0xf6c177,
        green: 0x9ccfd8,
        aqua: 0x56949f,
        blue: 0x3e8fb0,
        purple: 0xc4a7e7,
        red: 0xeb6f92,
    },
];

pub fn default_theme() -> &'static ThemePalette {
    &THEMES[0]
}

pub fn theme_by_id(id: &str) -> &'static ThemePalette {
    THEMES
        .iter()
        .find(|t| t.id == id)
        .unwrap_or_else(default_theme)
}

pub fn next_theme(current_id: &str) -> &'static ThemePalette {
    let idx = THEMES
        .iter()
        .position(|t| t.id == current_id)
        .unwrap_or(0);
    &THEMES[(idx + 1) % THEMES.len()]
}

#[derive(Serialize, Deserialize)]
struct PersistedTheme {
    theme_id: String,
}

fn theme_config_path() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join(".config")
            .join("sentinel-twin")
            .join("theme.json")
    })
}

pub fn load_persisted_theme() -> &'static ThemePalette {
    let Some(path) = theme_config_path() else {
        return default_theme();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return default_theme();
    };
    let Ok(cfg) = serde_json::from_str::<PersistedTheme>(&text) else {
        return default_theme();
    };
    theme_by_id(&cfg.theme_id)
}

pub fn save_persisted_theme(theme_id: &str) {
    let Some(path) = theme_config_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let payload = PersistedTheme {
        theme_id: theme_id.to_string(),
    };
    if let Ok(text) = serde_json::to_string_pretty(&payload) {
        let _ = std::fs::write(path, text);
    }
}
