use eframe::egui;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

static CHINESE: AtomicBool = AtomicBool::new(false);

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    English,
    Chinese,
}
#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    Light,
    Dark,
    #[default]
    Auto,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub language: Language,
    pub theme: Theme,
    pub auto_update: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: Language::default(),
            theme: Theme::default(),
            auto_update: true,
        }
    }
}

impl Preferences {
    pub fn load() -> Self {
        let Ok(dir) = codex_cli_proxy::data_dir() else {
            return Self::default();
        };
        std::fs::read(dir.join("desktop-preferences.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let dir = codex_cli_proxy::data_dir()?;
        let mut file = tempfile::NamedTempFile::new_in(&dir)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        file.persist(dir.join("desktop-preferences.json"))?;
        Ok(())
    }

    pub fn apply(&self, ctx: &egui::Context) {
        CHINESE.store(self.language == Language::Chinese, Ordering::Relaxed);
        ctx.set_theme(match self.theme {
            Theme::Light => egui::ThemePreference::Light,
            Theme::Dark => egui::ThemePreference::Dark,
            Theme::Auto => egui::ThemePreference::System,
        });
    }
}

pub fn chinese() -> bool {
    CHINESE.load(Ordering::Relaxed)
}
pub fn tr(english: &'static str, chinese_text: &'static str) -> &'static str {
    if chinese() { chinese_text } else { english }
}

pub fn install_fonts(ctx: &egui::Context) {
    let paths = [
        "C:/Windows/Fonts/msyh.ttc",
        "/System/Library/Fonts/PingFang.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansSC-Regular.ttf",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    ];
    if let Some(data) = paths.iter().find_map(|path| std::fs::read(path).ok()) {
        let mut fonts = egui::FontDefinitions::default();
        fonts
            .font_data
            .insert("cjk".into(), egui::FontData::from_owned(data).into());
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push("cjk".into());
        }
        ctx.set_fonts(fonts);
    }
}
