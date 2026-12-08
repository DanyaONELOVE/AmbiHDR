//! AmbiHDR — модуль конфигурации.
//!
//! Содержит все типы и функции для загрузки, сохранения и миграции `config.json`.

use serde::de::{Deserializer, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const CONFIG_VERSION: u32 = 2;

// ── Глобальные настройки ────────────────────────────────────────────────

/// Все глобальные настройки приложения.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GlobalConfig {
    pub config_version: u32,
    pub lang: Option<String>,
    pub hotkeys_enabled: bool,

    // Connection
    pub port: String,
    pub baud: u32,
    pub fps: u32,

    // LED strip geometry
    pub leds_x_top: u32,
    pub leds_x_bot: u32,
    pub leds_y: u32,

    // Strip direction & start corner
    pub start_corner: String,
    pub clockwise: bool,

    // Color & RGBW
    pub color_order: String,
    pub rgbw_mode: bool,
    pub rgbw_4byte: bool,

    // RGB white balance
    pub rgb_bal_r: f64,
    pub rgb_bal_g: f64,
    pub rgb_bal_b: f64,

    // Gaps (normalized 0..1 or pixel-relative)
    pub gap_x: f64,
    pub gap_bot_center: f64,
    pub gap_y_top: f64,
    pub gap_y_bot: f64,

    // Capture depth
    pub depth_x: f64,
    pub depth_y: f64,
}

impl Default for GlobalConfig {
    fn default() -> Self {
        Self {
            config_version: CONFIG_VERSION,
            lang: None,
            hotkeys_enabled: true,
            port: "COM9".into(),
            baud: 500_000,
            fps: 55,
            leds_x_top: 61,
            leds_x_bot: 61,
            leds_y: 33,
            start_corner: "TR".into(),
            clockwise: false,
            color_order: "RGB".into(),
            rgbw_mode: true,
            rgbw_4byte: true,
            rgb_bal_r: 1.0,
            rgb_bal_g: 1.0,
            rgb_bal_b: 1.0,
            gap_x: 1.1,
            gap_bot_center: 0.0,
            gap_y_top: 1.5,
            gap_y_bot: 0.9,
            depth_x: 0.10,
            depth_y: 0.14,
        }
    }
}

// ── Профили обработки цвета ─────────────────────────────────────────────

/// Один профиль обработки цвета / геометрии.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileConfig {
    pub dominant: bool,
    pub black_level: f64,
    pub hdr: f64,
    pub aces: bool,
    pub sat: f64,
    pub white_gain: f64,
    pub gamma: f64,
    pub smooth: f64,
    pub crop: bool,
    pub hide_capture: bool,
}

impl Default for ProfileConfig {
    fn default() -> Self {
        Self {
            dominant: false,
            black_level: 0.008,
            hdr: 1.0,
            aces: false,
            sat: 1.25,
            white_gain: 1.0,
            gamma: 2.2,
            smooth: 0.35,
            crop: true,
            hide_capture: true,
        }
    }
}

// ── Полная конфигурация приложения ──────────────────────────────────────

/// Полная конфигурация приложения.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub global: GlobalConfig,
    #[serde(default = "default_profiles")]
    pub profiles: Vec<(String, ProfileConfig)>,
    pub active_profile: String,
    #[serde(default = "default_lang")]
    pub lang: String,
}

fn default_profiles() -> Vec<(String, ProfileConfig)> {
    build_default_profiles("en")
}

fn default_lang() -> String {
    "en".into()
}

// ── Вспомогательные структуры для быстрого JSON-парсинга с сохранением порядка ──

fn deserialize_ordered_profiles<'de, D>(
    deserializer: D,
) -> Result<Vec<(String, ProfileConfig)>, D::Error>
where
    D: Deserializer<'de>,
{
    struct OrderedProfilesVisitor;

    impl<'de> Visitor<'de> for OrderedProfilesVisitor {
        type Value = Vec<(String, ProfileConfig)>;

        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            formatter.write_str("a map of profiles")
        }

        fn visit_map<M>(self, mut access: M) -> Result<Self::Value, M::Error>
        where
            M: MapAccess<'de>,
        {
            let mut vec = Vec::with_capacity(access.size_hint().unwrap_or(4));
            while let Some((k, v)) = access.next_entry::<String, ProfileConfig>()? {
                if !k.trim().is_empty() {
                    if let Some(existing) = vec.iter_mut().find(|(name, _)| name == &k) {
                        existing.1 = v;
                    } else {
                        vec.push((k, v));
                    }
                }
            }
            Ok(vec)
        }
    }

    deserializer.deserialize_map(OrderedProfilesVisitor)
}

fn serialize_ordered_profiles<S>(
    profiles: &[(String, ProfileConfig)],
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let mut map = serializer.serialize_map(Some(profiles.len()))?;
    for (k, v) in profiles {
        map.serialize_entry(k, v)?;
    }
    map.end()
}

#[derive(Deserialize)]
struct DiskConfigV2 {
    global: GlobalConfig,
    #[serde(default, deserialize_with = "deserialize_ordered_profiles")]
    profiles: Vec<(String, ProfileConfig)>,
    #[serde(default)]
    active_profile: Option<String>,
    #[serde(default)]
    lang: Option<String>,
}

#[derive(Serialize)]
struct DiskConfigSave<'a> {
    global: &'a GlobalConfig,
    #[serde(serialize_with = "serialize_ordered_profiles")]
    profiles: &'a [(String, ProfileConfig)],
    active_profile: &'a str,
}

// ── Миграции старой конфигурации ────────────────────────────────────────

fn migrate_global(old: &mut serde_json::Value) {
    if let Some(obj) = old.as_object_mut() {
        if let Some(val) = obj.remove("leds_x") {
            obj.insert("leds_x_top".into(), val.clone());
            obj.insert("leds_x_bot".into(), val);
        }
        if !obj.contains_key("rgbw_4byte") {
            let val = obj
                .get("rgbw_mode")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            obj.insert("rgbw_4byte".into(), serde_json::Value::Bool(val));
        }
    }
}

fn validate_global(g: &mut GlobalConfig) {
    const VALID_ORDERS: [&str; 6] = ["RGB", "GRB", "BRG", "RBG", "GBR", "BGR"];
    if !VALID_ORDERS.contains(&g.color_order.as_str()) {
        g.color_order = "RGB".into();
    }
    const VALID_CORNERS: [&str; 4] = ["TR", "TL", "BL", "BR"];
    if !VALID_CORNERS.contains(&g.start_corner.as_str()) {
        g.start_corner = "TR".into();
    }
    g.leds_x_top = g.leds_x_top.max(1);
    g.leds_y = g.leds_y.max(1);
    g.rgbw_4byte = g.rgbw_mode;
}

// ── Определение языка системы ───────────────────────────────────────────

fn detect_system_language() -> String {
    #[cfg(windows)]
    {
        extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        unsafe {
            let lang_id = GetUserDefaultUILanguage();
            match lang_id & 0x3FF {
                0x19 | 0x22 | 0x23 | 0x3F => return "ru".into(),
                _ => {}
            }
        }
    }
    std::env::var("LANG")
        .ok()
        .and_then(|v| {
            let v = v.to_lowercase();
            if ["ru", "uk", "be", "kk"].iter().any(|s| v.starts_with(s)) {
                Some("ru".into())
            } else {
                None
            }
        })
        .unwrap_or_else(|| "en".into())
}

// ── Путь к файлу конфигурации ───────────────────────────────────────────

pub fn config_file_path() -> PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
        exe.parent()
            .map(|p| p.join("config.json"))
            .unwrap_or_else(|| PathBuf::from("config.json"))
    })
    .clone()
}

fn config_path_ref() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| config_file_path())
}

// ── Построение профилей по умолчанию ────────────────────────────────────

fn build_default_profiles(lang: &str) -> Vec<(String, ProfileConfig)> {
    let is_ru = matches!(lang, "ru" | "uk" | "be" | "kk")
        || lang.starts_with("ru")
        || lang.starts_with("uk")
        || lang.starts_with("be");
    if is_ru {
        vec![
            ("Универсальный".into(), ProfileConfig::default()),
            (
                "Кино 21:9".into(),
                ProfileConfig {
                    black_level: 0.012,
                    hdr: 1.1,
                    aces: true,
                    gamma: 2.4,
                    smooth: 0.45,
                    ..Default::default()
                },
            ),
            (
                "Игры".into(),
                ProfileConfig {
                    black_level: 0.005,
                    sat: 1.30,
                    gamma: 2.1,
                    smooth: 0.25,
                    crop: false,
                    ..Default::default()
                },
            ),
            (
                "Ночь (мягкий)".into(),
                ProfileConfig {
                    black_level: 0.012,
                    hdr: 0.8,
                    aces: true,
                    sat: 1.15,
                    gamma: 2.5,
                    smooth: 0.50,
                    ..Default::default()
                },
            ),
        ]
    } else {
        vec![
            ("Universal".into(), ProfileConfig::default()),
            (
                "Cinema 21:9".into(),
                ProfileConfig {
                    black_level: 0.012,
                    hdr: 1.1,
                    aces: true,
                    gamma: 2.4,
                    smooth: 0.45,
                    ..Default::default()
                },
            ),
            (
                "Games".into(),
                ProfileConfig {
                    black_level: 0.005,
                    sat: 1.30,
                    gamma: 2.1,
                    smooth: 0.25,
                    crop: false,
                    ..Default::default()
                },
            ),
            (
                "Night (Soft)".into(),
                ProfileConfig {
                    black_level: 0.012,
                    hdr: 0.8,
                    aces: true,
                    sat: 1.15,
                    gamma: 2.5,
                    smooth: 0.50,
                    ..Default::default()
                },
            ),
        ]
    }
}

fn parse_config_str(raw: &str) -> Option<AppConfig> {
    let sys_lang = detect_system_language();

    // Быстрый путь: прямой парсинг актуального формата v2 без промежуточного Value-дерева
    if let Ok(mut disk) = serde_json::from_str::<DiskConfigV2>(raw) {
        validate_global(&mut disk.global);

        let resolved_lang = disk
            .global
            .lang
            .as_deref()
            .or(disk.lang.as_deref())
            .filter(|&l| l == "ru" || l == "en")
            .map(str::to_owned)
            .unwrap_or(sys_lang);

        disk.global.lang = Some(resolved_lang.clone());

        let mut profiles = disk.profiles;

        if profiles.is_empty() {
            profiles = build_default_profiles(&resolved_lang);
        }

        let active_profile = disk
            .active_profile
            .filter(|act| profiles.iter().any(|(n, _)| n == act))
            .unwrap_or_else(|| profiles[0].0.clone());

        return Some(AppConfig {
            global: disk.global,
            profiles,
            active_profile,
            lang: resolved_lang,
        });
    }

    // Фолбэк: миграция устаревшего плоского формата (v1)
    let mut flat_obj = serde_json::from_str::<serde_json::Value>(raw).ok()?;
    if !flat_obj.is_object() {
        return None;
    }

    migrate_global(&mut flat_obj);

    let mut global = serde_json::from_value::<GlobalConfig>(flat_obj.clone()).unwrap_or_default();
    validate_global(&mut global);

    let resolved_lang = global
        .lang
        .as_deref()
        .filter(|&l| l == "ru" || l == "en")
        .map(str::to_owned)
        .unwrap_or(sys_lang);
    global.lang = Some(resolved_lang.clone());

    let mut profiles = build_default_profiles(&resolved_lang);
    let first_key = profiles[0].0.clone();
    if let Ok(pdata) = serde_json::from_value::<ProfileConfig>(flat_obj) {
        profiles[0] = (first_key.clone(), pdata);
    }

    Some(AppConfig {
        global,
        profiles,
        active_profile: first_key,
        lang: resolved_lang,
    })
}

// ── Загрузка конфигурации ───────────────────────────────────────────────

pub fn try_load_config() -> Option<AppConfig> {
    let path = config_path_ref();
    for attempt in 0..4 {
        if let Ok(raw) = std::fs::read_to_string(path) {
            if let Some(cfg) = parse_config_str(&raw) {
                return Some(cfg);
            }
        } else if !path.exists() {
            return None;
        }
        if attempt < 3 {
            std::thread::sleep(std::time::Duration::from_millis(6));
        }
    }
    None
}

pub fn load_config() -> AppConfig {
    if let Some(cfg) = try_load_config() {
        return cfg;
    }

    let lang = detect_system_language();
    let profiles = build_default_profiles(&lang);
    let active_profile = profiles[0].0.clone();
    let mut global = GlobalConfig::default();
    global.lang = Some(lang.clone());

    AppConfig {
        global,
        profiles,
        active_profile,
        lang,
    }
}

// ── Сохранение конфигурации ─────────────────────────────────────────────

pub fn save_config(cfg: &AppConfig) -> std::io::Result<()> {
    let path = config_path_ref();
    let mut global_to_save = cfg.global.clone();
    if cfg.lang == "ru" || cfg.lang == "en" {
        global_to_save.lang = Some(cfg.lang.clone());
    }
    global_to_save.rgbw_4byte = global_to_save.rgbw_mode;

    let payload = DiskConfigSave {
        global: &global_to_save,
        profiles: &cfg.profiles,
        active_profile: &cfg.active_profile,
    };

    let content = serde_json::to_string_pretty(&payload)?;

    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(".tmp");
    let tmp_file = PathBuf::from(&tmp_os);

    std::fs::write(&tmp_file, &content)?;
    if std::fs::rename(&tmp_file, path).is_err() {
        let _ = std::fs::remove_file(&tmp_file);
        std::fs::write(path, &content)?;
    }
    Ok(())
}