//! Настройки прототипа: позиция у края, внешний вид, геометрия, список иконок.

use std::io::Write as _;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Элемент-разделитель в списке иконок.
pub const SEPARATOR: &str = "--:separator";
/// Элемент «корзина».
pub const TRASH: &str = "shell:trash";
/// Ключи своих иконок корзины: пустая и полная.
pub const TRASH_EMPTY: &str = "shell:trash#empty";
pub const TRASH_FULL: &str = "shell:trash#full";

/// Пресеты цвета разделителя для настроек.
/// Пресеты цвета разделителя для настроек.
pub const SEP_COLORS: [(u32, &str); 3] = [
    (0xFFFFFF, "White"),
    (0xB4B4C8, "Gray"),
    (0x1A1A20, "Black"),
];

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Bottom,
    Top,
    Left,
    Right,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Start,
    Center,
    End,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    Top,
    Normal,
    Bottom,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Dark,
    Light,
    Slate,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum UiTheme {
    Dark,
    Light,
    System,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Indicator {
    None,
    White,
    Black,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LaunchMode {
    Single,
    Multi,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lang {
    Ru,
    En,
    /// Любой внешний язык: код из файла lang/<код>.json.
    Other(String),
}

impl Lang {
    pub fn code(&self) -> &str {
        match self {
            Lang::Ru => "ru",
            Lang::En => "en",
            Lang::Other(code) => code,
        }
    }

    pub fn from_code(code: &str) -> Self {
        match code {
            "ru" => Lang::Ru,
            "en" => Lang::En,
            other => Lang::Other(other.to_string()),
        }
    }
}

impl Serialize for Lang {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.code())
    }
}

impl<'de> Deserialize<'de> for Lang {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let code = String::deserialize(d)?;
        Ok(Lang::from_code(&code))
    }
}

impl Theme {
    /// Цвет фона панели (альфа хранится отдельно, в `opacity`).
    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            Theme::Dark => (30, 30, 36),
            Theme::Light => (243, 243, 248),
            Theme::Slate => (54, 60, 68),
        }
    }

    /// Цвет тонкой обводки по краю панели.
    pub fn edge(self) -> (u8, u8, u8, u8) {
        match self {
            Theme::Dark | Theme::Slate => (255, 255, 255, 32),
            Theme::Light => (0, 0, 0, 26),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
// недостающие в старом файле поля берём из значений по умолчанию
#[serde(default)]
pub struct Config {
    // --- позиция (как в RocketDock: край, центрирование, отступ) ---
    pub edge: Edge,
    pub align: Align,
    /// Смещение вдоль края относительно выравнивания, px (может быть отрицательным).
    pub align_shift: i32,
    pub offset: i32,
    pub layer: Layer,

    // --- внешний вид ---
    pub theme: Theme,
    /// Альфа фона: 40 — почти прозрачно, 255 — плотно.
    pub opacity: u8,
    /// Скругление углов, в процентах от толщины панели (0..50).
    pub radius: u8,

    // --- геометрия ---
    pub icon_size: u32,
    /// Скорость, с которой иконки увеличиваются/уменьшаются, 0..100.
    pub react: u32,
    /// Во сколько раз иконка увеличивается под курсором.
    pub magnify: f32,
    /// На сколько иконок в стороны действует увеличение.
    pub spread: f32,
    /// Промежуток между иконками, в процентах от их размера.
    pub spacing: f32,
    /// Отступ панели вдоль края (по горизонтали для нижнего/верхнего дока), px.
    pub pad_x: u32,
    /// Отступ панели поперёк края (по вертикали), px.
    pub pad_y: u32,
    /// Индекс монитора, на котором показывать док.
    pub monitor: u32,

    // --- разделитель ---
    /// Толщина линии разделителя, px.
    pub sep_thick: u32,
    /// Прозрачность линии, 0..100.
    pub sep_alpha: u8,
    /// Цвет линии, 0xRRGGBB.
    pub sep_color: u32,
    /// Отступ от разделителя до соседних иконок, px с каждой стороны.
    pub sep_pad: i32,

    // --- общие настройки интерфейса ---
    /// Тема меню и окна настроек.
    pub ui_theme: UiTheme,
    /// Язык интерфейса.
    pub lang: Lang,
    /// Иконки заблокированы: нельзя сменить иконку, удалить и перетащить.
    pub locked: bool,

    /// Показывать в панели иконки открытых приложений (после разделителя).
    pub show_open_apps: bool,
    /// Индикатор запущенного приложения: нет / белый / чёрный.
    pub indicator: Indicator,
    /// Запуск приложения: одна сессия или несколько.
    pub launch: LaunchMode,

    pub items: Vec<String>,
    /// Свои иконки: id элемента → путь к PNG/ICO/BMP.
    #[serde(default)]
    pub custom_icons: HashMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            edge: Edge::Bottom,
            align: Align::Center,
            align_shift: 0,
            offset: 112,
            layer: Layer::Bottom,
            theme: Theme::Dark,
            opacity: 74,
            radius: 14,
            icon_size: 80,
            react: 100,
            magnify: 1.8,
            spread: 2.2,
            spacing: 0.2,
            pad_x: 23,
            pad_y: 15,
            monitor: 0,
            sep_thick: 1,
            sep_alpha: 20,
            sep_color: 0xFFFFFF,
            sep_pad: -3,
            ui_theme: UiTheme::Dark,
            lang: Lang::En,
            locked: false,
            show_open_apps: true,
            indicator: Indicator::White,
            launch: LaunchMode::Single,
            items: seed_items(),
            custom_icons: HashMap::new(),
        }
    }
}

fn seed_items() -> Vec<String> {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
    let mut out = Vec::new();
    let candidates: [&str; 8] = [
        "explorer.exe",
        "notepad.exe",
        "cmd.exe",
        "mspaint.exe",
        "calc.exe",
        "control.exe",
        "System32\\WindowsPowerShell\\v1.0\\powershell.exe",
        "System32\\Taskmgr.exe",
    ];
    for c in candidates {
        // проводник лежит в C:\Windows, остальные системные утилиты — в System32
        let mut found: Option<String> = None;
        if c == "explorer.exe" {
            for cand in [format!("{windir}\\explorer.exe"), format!("{windir}\\System32\\explorer.exe")] {
                if Path::new(&cand).exists() {
                    found = Some(cand);
                    break;
                }
            }
        } else {
            let p = if c.starts_with("System32\\") {
                format!("{windir}\\{c}")
            } else {
                format!("{windir}\\System32\\{c}")
            };
            if Path::new(&p).exists() {
                found = Some(p);
            }
        }
        if let Some(p) = found {
            out.push(p);
        }
    }
    // корзина и разделитель в стартовом наборе обязательны
    out.push(SEPARATOR.to_string());
    out.push(TRASH.to_string());
    out
}

/// Папка данных дока: настройки, свои иконки, языки.
pub fn data_dir() -> PathBuf {
    // портативный режим: данные рядом с exe, если папка доступна для записи
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let probe = dir.join(".write_test");
            if std::fs::write(&probe, b"").is_ok() {
                let _ = std::fs::remove_file(&probe);
                return dir.to_path_buf();
            }
        }
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("BumDock")
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

impl Config {
    pub fn load() -> Self {
        let path = config_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Self>(&text) {
                Ok(mut cfg) => {
                    // записи об иконках, которых больше нет на диске, не храним
                    let dir = data_dir();
                    cfg.custom_icons.retain(|_, v| {
                        let p = std::path::Path::new(v);
                        let full = if p.is_absolute() {
                            p.to_path_buf()
                        } else {
                            dir.join(p)
                        };
                        full.is_file()
                    });
                    cfg
                }
                Err(e) => {
                    eprintln!(
                        "bumdock: не разобрал {}: {e}; беру значения по умолчанию",
                        path.display()
                    );
                    // не теряем пользовательский файл: откладываем его в сторону,
                    // дальше работаем на значениях по умолчанию
                    // файл не трогаем: работаем на значениях по умолчанию
                    Self::default()
                }
            },
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let path = config_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let Ok(text) = serde_json::to_string_pretty(self) else {
            eprintln!("bumdock: не сериализовал настройки");
            return;
        };
        // атомарная запись: временный файл, сброс на диск, переименование
        let temporary = path.with_extension("json.tmp");
        let write = std::fs::File::create(&temporary)
            .and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all()));
        if let Err(e) = write {
            eprintln!("bumdock: не записал {}: {e}", temporary.display());
            return;
        }
        for attempt in 0..10 {
            match std::fs::rename(&temporary, &path) {
                Ok(()) => return,
                Err(e) if attempt < 9 => {
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    let _ = e;
                }
                Err(e) => {
                    eprintln!("bumdock: не переименовал {}: {e}", path.display());
                    let _ = std::fs::remove_file(&temporary);
                    return;
                }
            }
        }
    }
}
