//! Локализация: английские строки — базовые (прямо в коде), остальные языки — файлы.

use std::collections::HashMap;

use crate::config::Lang;

/// Загружает `lang/<код>.json`, кэширует.
fn load_lang(code: &str) -> HashMap<String, String> {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Some(base) = std::env::var_os("APPDATA") {
        dirs.push(std::path::PathBuf::from(base).join("BumDock").join("lang"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.join("lang"));
        }
    }
    dirs.push(std::path::PathBuf::from("lang"));
    for dir in dirs {
        let path = dir.join(format!("{code}.json"));
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        #[derive(serde::Deserialize)]
        struct File {
            #[serde(default)]
            strings: HashMap<String, String>,
        }
        if let Ok(file) = serde_json::from_str::<File>(&text) {
            return file.strings;
        }
    }
    HashMap::new()
}

fn external(code: &str, key: &str) -> Option<String> {
    let map = load_lang(code);
    map.get(key).cloned()
}

/// Список языков: встроенный английский + файлы.
pub fn languages() -> Vec<(String, Lang)> {
    let mut out: Vec<(String, Lang)> = vec![("English".to_string(), Lang::En)];
    let mut others: Vec<(String, Lang)> = vec![("Русский".to_string(), Lang::Ru)];
    let mut seen: Vec<String> = vec!["en".into(), "ru".into()];
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Some(base) = std::env::var_os("APPDATA") {
        dirs.push(std::path::PathBuf::from(base).join("BumDock").join("lang"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.join("lang"));
        }
    }
    dirs.push(std::path::PathBuf::from("lang"));
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Some(code) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            if seen.iter().any(|c| c.eq_ignore_ascii_case(code)) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            #[derive(serde::Deserialize)]
            struct File { #[serde(default)] name: String }
            let Ok(file) = serde_json::from_str::<File>(&text) else { continue };
            if file.name.trim().is_empty() {
                continue;
            }
            seen.push(code.to_string());
            others.push((file.name, Lang::Other(code.to_string())));
        }
    }
    // встроенные — первыми, остальные по алфавиту названий
    others.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    out.extend(others);
    out
}

/// Встроенный русский: английская строка -> русский перевод.
fn builtin_ru(key: &str) -> Option<&'static str> {
    Some(match key {
        "Position" => "Позиция",
        "Panel" => "Панель",
        "Icons" => "Иконки ",
        "General" => "Общие",
        "Monitor" => "Монитор",
        "Screen edge" => "Край экрана",
        "Alignment" => "Выравнивание",
        "Shift" => "Смещение",
        "Layer" => "Слой",
        "Open apps" => "Открытые приложения",
        "App launch" => "Запуск приложений",
        "Single session" => "Одна сессия",
        "Multiple sessions" => "Несколько сессий",
        "Show" => "Показывать",
        "Hide" => "Не показывать",
        "Activity indicator" => "Индикатор активности",
        "Launch" => "Запуск",
        "Single app session" => "Одна сессия приложения",
        "Multiple app sessions" => "Несколько сессий приложения",
        "Bottom" => "Низ",
        "Top" => "Верх",
        "Edge offset" => "Отступ от края",
        "Panel color" => "Цвет панели",
        "Background opacity" => "Прозрачность фона",
        "Corner radius" => "Скругление углов",
        "Padding (width)" => "Отступы по ширине",
        "Padding (height)" => "Отступы по высоте",
        "Size" => "Размер",
        "Spacing" => "Отступы",
        "Magnification" => "Увеличение",
        "Reaction speed" => "Скорость реакции",
        "Thickness" => "Толщина",
        "Opacity" => "Прозрачность",
        "Color" => "Цвет",
        "Interface theme" => "Тема интерфейса",
        "Language" => "Язык",
        "Autostart" => "Автозапуск",
        "Effect" => "Эффект",
        "Gray" => "Серый",
        "Separator" => "Разделитель",
        "Left" => "Слева",
        "Right" => "Справа",
        "Start" => "Начало",
        "Center" => "Центр",
        "End" => "Конец",
        "On desktop" => "На рабочем столе",
        "Always on top" => "Поверх всех окон",
        "Graphite" => "Графит",
        "Dark" => "Тёмная",
        "Light" => "Светлая",
        "System" => "Как в системе",
        "Russian" => "Русский",
        "Yes" => "Да",
        "No" => "Нет",
        "Cancel" => "Отмена",
        "Create" => "Создать",
        "Browse…" => "Обзор…",
        "Change" => "Изменить",
        "Save" => "Сохранить",
        "Type" => "Тип",
        "Address" => "Адрес",
        "Icon" => "Иконка",
        "Application" => "Программа",
        "Folder" => "Папка",
        "Shortcut" => "Ссылка",
        "Empty bin" => "Пустая корзина",
        "Full bin" => "Полная корзина",
        "Choose a folder" => "Выберите папку",
        "Choose an item" => "Выберите элемент",
        "Choose an icon" => "Выберите иконку",
        "White" => "Белый",
        "Black" => "Чёрный",
        "Off" => "Выкл.",
        "Settings" => "Настройка",
        "Dock settings…" => "Настройки дока…",
        "Add separator" => "Добавить разделитель",
        "Add" => "Добавить",
        "Edit" => "Редактировать",
        "New item…" => "Новый элемент…",
        "Trash" => "Корзина",
        "Add trash" => "Добавить корзину",
        "Quit" => "Выход",
        "Change icon…" => "Сменить иконку…",
        "Remove" => "Удалить",
        "Empty trash" => "Очистить корзину",
        "Empty trash icon…" => "Иконка пустой корзины…",
        "Full trash icon…" => "Иконка полной корзины…",
        "Lock" => "Заблокировать",
        "Unlock" => "Разблокировать",
        "Pin" => "Закрепить",
        _ => return None,
    })
}

/// Перевод строки. Английский — базовый (ключ уже английский).
pub fn t(lang: &Lang, key: &str) -> String {
    match lang {
        Lang::En => key.to_string(),
        Lang::Ru => builtin_ru(key).map(|s| s.to_string()).unwrap_or_else(|| key.to_string()),
        Lang::Other(_) => external(lang.code(), key).unwrap_or_else(|| key.to_string()),
    }
}
