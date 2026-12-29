use crate::apps::App;
use crate::widgets::{Visualizer, Widget, WidgetSize};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::core::PCWSTR;

pub const MAX_PINS: usize = 20;
pub const DOCK_SIZE_RANGE: std::ops::RangeInclusive<u8> = 75..=160;
const VERSION: u32 = 2;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub enum GlassFinish {
    #[default]
    Liquid,
    Frosted,
    Solid,
}

#[derive(Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub appearance: Appearance,
    pub glass_finish: GlassFinish,
    /// Empty follows the wallpaper, `windows` the system accent, else `#rrggbb`.
    pub accent: String,
    pub pins: Vec<App>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub widget_sizes: BTreeMap<String, WidgetSize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ai_limits_providers: Vec<crate::ai_usage::AiProvider>,
    pub media_visualizer: Visualizer,
    pub media_visualizer_appearance: crate::widgets::VisualizerAppearance,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub social_accounts: BTreeMap<crate::social::Provider, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub social_manual_counts: BTreeMap<crate::social::Provider, u64>,
    #[serde(skip_serializing_if = "crate::local_metrics::ScreenTime::is_empty")]
    pub screen_time: crate::local_metrics::ScreenTime,
    pub hidden_apps: Vec<App>,
    pub recent: Vec<String>,
    pub recent_apps: Vec<App>,
    pub recent_documents: Vec<App>,
    pub destinations: Vec<App>,
    pub show_recent_apps: bool,
    pub clipboard_history: bool,
    pub auto_hide_fullscreen: bool,
    pub auto_hide_overlap: bool,
    /// Put the Windows taskbar away while the dock is showing.
    pub hide_taskbar: bool,
    pub sample_backdrop: bool,
    pub reduced_motion: bool,
    pub high_contrast: bool,
    pub opacity: u8,
    pub tint: u8,
    pub icon_size: u8,
    pub dock_size: u8,
    pub dock_display: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dock_width: Option<f32>,
    pub weather_city: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stock_symbols: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crypto_symbols: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "crate::widget_data::productivity::TodoList::is_empty"
    )]
    pub todos: crate::widget_data::productivity::TodoList,
    #[serde(
        default,
        skip_serializing_if = "crate::widget_data::productivity::NotesState::is_empty"
    )]
    pub notes: crate::widget_data::productivity::NotesState,
    pub calendar_events: Vec<crate::agenda::Entry>,
    pub calendar_feeds: Vec<crate::agenda::Feed>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub world_clocks: Vec<WorldClock>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub search_shortcuts: BTreeMap<String, String>,
    #[serde(default)]
    pub todo_hotkey: HotkeyMode,
    #[serde(default)]
    pub notes_hotkey: HotkeyMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned_clips: Vec<String>,
    pub shortcut: Shortcut,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quick_access_position: Option<[i32; 2]>,
}

/// Keybinding mode for the global To-do (`T`) and Notes (`N`) shortcuts.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub enum HotkeyMode {
    #[default]
    CtrlAlt,
    CtrlShift,
    Disabled,
}

impl HotkeyMode {
    pub fn next(self) -> Self {
        match self {
            Self::CtrlAlt => Self::CtrlShift,
            Self::CtrlShift => Self::Disabled,
            Self::Disabled => Self::CtrlAlt,
        }
    }

    pub fn label(self, key: char) -> String {
        match self {
            Self::CtrlAlt => format!("Ctrl+Alt+{key}"),
            Self::CtrlShift => format!("Ctrl+Shift+{key}"),
            Self::Disabled => "Off".into(),
        }
    }
}

/// Custom entry for the World Clocks widget (up to 3 slots).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct WorldClock {
    /// Short label shown under the clock face (e.g. `NYC`, `SFO`, `KTM`).
    pub label: String,
    /// Windows dynamic time zone key name (e.g. `Eastern Standard Time`).
    pub timezone: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub enum Shortcut {
    #[default]
    CtrlAltSpace,
    CtrlShiftSpace,
    CtrlAltK,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: VERSION,
            appearance: Appearance::System,
            glass_finish: GlassFinish::Liquid,
            accent: String::new(),
            pins: crate::apps::default_pins(),
            widget_sizes: BTreeMap::new(),
            ai_limits_providers: Vec::new(),
            media_visualizer: Visualizer::default(),
            media_visualizer_appearance: Default::default(),
            social_accounts: BTreeMap::new(),
            social_manual_counts: BTreeMap::new(),
            screen_time: Default::default(),
            hidden_apps: Vec::new(),
            recent: Vec::new(),
            recent_apps: Vec::new(),
            recent_documents: Vec::new(),
            destinations: Vec::new(),
            show_recent_apps: true,
            clipboard_history: true,
            auto_hide_fullscreen: true,
            auto_hide_overlap: false,
            hide_taskbar: true,
            sample_backdrop: true,
            reduced_motion: false,
            high_contrast: false,
            opacity: 84,
            tint: 65,
            icon_size: 29,
            dock_size: 100,
            dock_display: "primary".into(),
            dock_width: None,
            weather_city: String::new(),
            stock_symbols: Vec::new(),
            crypto_symbols: Vec::new(),
            todos: Default::default(),
            notes: Default::default(),
            calendar_events: Vec::new(),
            calendar_feeds: Vec::new(),
            world_clocks: Vec::new(),
            search_shortcuts: BTreeMap::new(),
            todo_hotkey: HotkeyMode::default(),
            notes_hotkey: HotkeyMode::default(),
            pinned_clips: Vec::new(),
            shortcut: Shortcut::default(),
            quick_access_position: None,
        }
    }
}

impl Settings {
    pub fn path() -> io::Result<PathBuf> {
        let local_data = std::env::var_os("LOCALAPPDATA")
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                io::Error::other("Windows did not provide a local app data directory.")
            })?;
        Ok(PathBuf::from(local_data)
            .join(crate::DATA_DIR)
            .join("settings.json"))
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        let contents = match fs::read(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let mut settings: Self = match serde_json::from_slice(&contents) {
            Ok(settings) => settings,
            Err(_) => {
                // The next save replaces this file, so keep what could not be read.
                let _ = fs::copy(path, path.with_extension("json.corrupt"));
                return Ok(Self::default());
            }
        };
        if settings.version == 1 {
            let quick_toggles = crate::widgets::Widget::QuickToggles;
            if settings.pins.len() < MAX_PINS
                && !settings
                    .pins
                    .iter()
                    .any(|pin| Widget::of(pin) == Some(quick_toggles))
            {
                settings.pins.push(quick_toggles.item());
            }
            settings.version = VERSION;
        } else if settings.version != VERSION {
            return Err(io::Error::other(format!(
                "{} uses settings version {}, which this build cannot read.",
                path.display(),
                settings.version
            )));
        }
        settings.pins.truncate(MAX_PINS);
        settings.recent.truncate(20);
        settings.recent_apps.truncate(20);
        settings.recent_documents.truncate(20);
        settings.destinations.truncate(40);
        settings.todos.items.truncate(100);
        settings.notes.entries.truncate(20);
        settings.world_clocks.truncate(3);
        settings
            .pinned_clips
            .truncate(crate::clipboard::MAX_PINNED_CLIPS);
        settings.opacity = settings.opacity.clamp(65, 100);
        settings.tint = settings.tint.min(100);
        settings.icon_size = settings.icon_size.clamp(23, 34);
        settings.dock_size = settings
            .dock_size
            .clamp(*DOCK_SIZE_RANGE.start(), *DOCK_SIZE_RANGE.end());
        settings.dock_width = settings.dock_width.map(|width| width.clamp(1.0, 100.0));
        settings.pins.retain(|pin| !matches!(&pin.target, crate::apps::Target::Action(id) if id == "glassdrift:widget:clock"));
        Ok(settings)
    }

    /// Exports preferences (never DPAPI credentials) to a JSON file atomically.
    pub fn export_to(&self, path: &Path) -> io::Result<()> {
        self.save(path)
    }

    /// Strictly reads, validates, and migrates a settings JSON file for import.
    /// Unlike `load()`, malformed files return an error instead of falling back to defaults.
    pub fn import_from(path: &Path) -> io::Result<Self> {
        let contents = fs::read(path)?;
        let _: Self = serde_json::from_slice(&contents)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        Self::load(path)
    }

    pub fn remember(&mut self, app: &App) {
        let key = app.key();
        self.recent.retain(|previous| *previous != key);
        self.recent.insert(0, key);
        self.recent.truncate(20);
    }

    pub fn is_hidden(&self, app: &App) -> bool {
        self.hidden_apps
            .iter()
            .any(|item| item.same_destination(app))
    }

    pub fn widget_size(&self, widget: Widget) -> WidgetSize {
        self.widget_sizes
            .get(widget.uri())
            .copied()
            .unwrap_or_else(|| widget.default_size())
    }

    pub fn set_widget_size(&mut self, widget: Widget, size: WidgetSize) {
        if size == widget.default_size() {
            self.widget_sizes.remove(widget.uri());
        } else {
            self.widget_sizes.insert(widget.uri().into(), size);
        }
    }

    pub fn ai_limits_providers(&self) -> Vec<crate::ai_usage::AiProvider> {
        crate::ai_usage::normalize_providers(&self.ai_limits_providers)
    }

    pub fn toggle_ai_limits_provider(&mut self, provider: crate::ai_usage::AiProvider) -> bool {
        let mut active = self.ai_limits_providers();
        if let Some(pos) = active.iter().position(|&item| item == provider) {
            if active.len() <= 1 {
                return false;
            }
            active.remove(pos);
        } else {
            active.push(provider);
            active.sort();
        }
        self.ai_limits_providers = if active == crate::ai_usage::AiProvider::DEFAULT {
            Vec::new()
        } else {
            active
        };
        true
    }

    pub fn dock_slot_width(&self, app: &App) -> f32 {
        Widget::of(app).map_or(crate::dock::APP_SLOT_WIDTH, |widget| {
            self.widget_size(widget).slot_width()
        })
    }

    pub fn show_app(&mut self, app: &App) {
        self.hidden_apps.retain(|item| !item.same_destination(app));
    }

    pub fn remove_from_dock(&mut self, app: &App) {
        self.pins.retain(|pin| !pin.same_destination(app));
        if crate::widgets::Widget::of(app).is_none() && !self.is_hidden(app) {
            self.hidden_apps.push(app.clone());
        }
    }

    pub fn remember_app(&mut self, app: &App) {
        remember_item(&mut self.recent_apps, app);
    }

    pub fn remember_document(&mut self, app: &App) {
        remember_item(&mut self.recent_documents, app);
    }

    pub fn save(&self, destination: &Path) -> io::Result<()> {
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = destination.with_extension(format!("{}.tmp", std::process::id()));
        let result = (|| {
            let mut file = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(&temporary)?;
            serde_json::to_writer_pretty(&mut file, self)?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            drop(file);
            let source: Vec<_> = temporary.as_os_str().encode_wide().chain(Some(0)).collect();
            let target: Vec<_> = destination
                .as_os_str()
                .encode_wide()
                .chain(Some(0))
                .collect();
            // Both paths live through the call and are siblings on the same volume.
            unsafe {
                MoveFileExW(
                    PCWSTR(source.as_ptr()),
                    PCWSTR(target.as_ptr()),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )
            }
            .map_err(io::Error::other)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }
}

fn remember_item(items: &mut Vec<App>, app: &App) {
    items.retain(|previous| !previous.same_destination(app));
    items.insert(0, app.clone());
    items.truncate(20);
}

impl Shortcut {
    pub fn label(self) -> &'static str {
        match self {
            Self::CtrlAltSpace => "Ctrl+Alt+Space",
            Self::CtrlShiftSpace => "Ctrl+Shift+Space",
            Self::CtrlAltK => "Ctrl+Alt+K",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::Widget;

    #[test]
    fn removing_apps_suppresses_pinned_and_automatic_entries_after_reload() {
        let mut settings = Settings::default();
        let pinned = settings.pins[0].clone();
        let automatic = App::parse_path(r"C:\Windows\System32\charmap.exe").unwrap();
        settings.remove_from_dock(&pinned);
        settings.remove_from_dock(&automatic);
        let saved = serde_json::to_vec(&settings).unwrap();
        let mut reloaded: Settings = serde_json::from_slice(&saved).unwrap();
        assert!(
            !reloaded
                .pins
                .iter()
                .any(|pin| pin.same_destination(&pinned))
        );
        assert!(reloaded.is_hidden(&pinned));
        assert!(reloaded.is_hidden(&automatic));
        reloaded.show_app(&automatic);
        assert!(!reloaded.is_hidden(&automatic));
    }

    #[test]
    fn removing_a_widget_leaves_it_available_in_the_library() {
        let mut settings = Settings::default();
        let widget = Widget::Clock.item();
        settings.pins.push(widget.clone());
        settings.remove_from_dock(&widget);
        assert!(
            !settings
                .pins
                .iter()
                .any(|pin| Widget::of(pin) == Some(Widget::Clock))
        );
        assert!(!settings.is_hidden(&widget));
    }

    fn temp_settings_path(name: &str) -> (PathBuf, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("glassdrift-settings-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        (dir, path)
    }

    #[test]
    fn missing_file_returns_defaults() {
        let (dir, path) = temp_settings_path("missing");
        let loaded = Settings::load(&path).unwrap();
        let defaults = Settings::default();
        assert_eq!(loaded.version, defaults.version);
        assert_eq!(loaded.opacity, defaults.opacity);
        assert_eq!(loaded.tint, defaults.tint);
        assert_eq!(loaded.icon_size, defaults.icon_size);
        assert_eq!(loaded.dock_size, defaults.dock_size);
        assert_eq!(loaded.shortcut, defaults.shortcut);
        assert_eq!(loaded.pins.len(), defaults.pins.len());
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_or_truncated_file_returns_defaults_and_preserves_file() {
        let (dir, path) = temp_settings_path("corrupt");
        fs::create_dir_all(&dir).unwrap();
        let defaults = Settings::default();

        for bad in [
            b"{not valid json".as_slice(),
            br#"{"version": 1, "opacity":"#,
        ] {
            fs::write(&path, bad).unwrap();
            let loaded = Settings::load(&path).unwrap();
            assert_eq!(loaded.opacity, defaults.opacity);
            assert_eq!(loaded.tint, defaults.tint);
            assert_eq!(loaded.icon_size, defaults.icon_size);
            assert_eq!(fs::read(&path).unwrap(), bad);
            assert_eq!(fs::read(path.with_extension("json.corrupt")).unwrap(), bad);
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_fields_are_ignored_on_load() {
        let (dir, path) = temp_settings_path("unknown");
        fs::create_dir_all(&dir).unwrap();
        let raw = r#"{
            "version": 1,
            "opacity": 91,
            "tint": 42,
            "icon_size": 28,
            "future_toggle": true,
            "extra_nested": { "a": [1, 2, 3] }
        }"#;
        fs::write(&path, raw).unwrap();

        let loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded.opacity, 91);
        assert_eq!(loaded.tint, 42);
        assert_eq!(loaded.icon_size, 28);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v1_settings_gain_quick_toggles_once_without_replacing_pins() {
        let (dir, path) = temp_settings_path("quick-toggles-migration");
        fs::create_dir_all(&dir).unwrap();
        let mut settings = Settings::default();
        settings.pins.truncate(4);
        settings.version = 1;
        settings.save(&path).unwrap();

        let loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded.version, VERSION);
        assert_eq!(loaded.pins.len(), 5);
        assert_eq!(
            Widget::of(loaded.pins.last().unwrap()),
            Some(Widget::QuickToggles)
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saved_settings_round_trip_unchanged() {
        let (dir, path) = temp_settings_path("roundtrip");
        let mut settings = Settings {
            opacity: 77,
            tint: 35,
            icon_size: 32,
            dock_size: 115,
            dock_display: "all".into(),
            dock_width: Some(62.5),
            show_recent_apps: false,
            auto_hide_fullscreen: false,
            auto_hide_overlap: true,
            sample_backdrop: false,
            reduced_motion: true,
            high_contrast: true,
            weather_city: "Kathmandu".into(),
            stock_symbols: vec!["AAPL".into(), "MSFT".into()],
            crypto_symbols: vec!["bitcoin".into(), "ethereum".into()],
            shortcut: Shortcut::CtrlAltK,
            quick_access_position: Some([240, 180]),
            ..Default::default()
        };
        settings.pins.push(Widget::Stopwatch.item());
        settings.set_widget_size(Widget::Stopwatch, WidgetSize::Wide);
        settings
            .social_accounts
            .insert(crate::social::Provider::GitHub, "octocat".into());
        settings
            .social_manual_counts
            .insert(crate::social::Provider::X, 420);

        settings.save(&path).unwrap();
        let reloaded = Settings::load(&path).unwrap();

        assert_eq!(reloaded.version, settings.version);
        assert_eq!(reloaded.opacity, settings.opacity);
        assert_eq!(reloaded.tint, settings.tint);
        assert_eq!(reloaded.icon_size, settings.icon_size);
        assert_eq!(reloaded.dock_size, settings.dock_size);
        assert_eq!(reloaded.dock_display, settings.dock_display);
        assert_eq!(reloaded.dock_width, settings.dock_width);
        assert_eq!(reloaded.show_recent_apps, settings.show_recent_apps);
        assert_eq!(reloaded.auto_hide_fullscreen, settings.auto_hide_fullscreen);
        assert_eq!(reloaded.auto_hide_overlap, settings.auto_hide_overlap);
        assert_eq!(reloaded.sample_backdrop, settings.sample_backdrop);
        assert_eq!(reloaded.reduced_motion, settings.reduced_motion);
        assert_eq!(reloaded.high_contrast, settings.high_contrast);
        assert_eq!(reloaded.weather_city, settings.weather_city);
        assert_eq!(reloaded.stock_symbols, settings.stock_symbols);
        assert_eq!(reloaded.crypto_symbols, settings.crypto_symbols);
        assert_eq!(reloaded.shortcut, settings.shortcut);
        assert_eq!(
            reloaded.quick_access_position,
            settings.quick_access_position
        );
        assert_eq!(reloaded.pins.len(), settings.pins.len());
        assert!(reloaded.widget_size(Widget::Stopwatch) == WidgetSize::Wide);
        assert!(reloaded.social_accounts == settings.social_accounts);
        assert!(reloaded.social_manual_counts == settings.social_manual_counts);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn out_of_range_numbers_are_clamped_on_load() {
        let (dir, path) = temp_settings_path("clamping");
        fs::create_dir_all(&dir).unwrap();

        let low = r#"{
            "version": 1,
            "opacity": 10,
            "tint": 0,
            "icon_size": 5,
            "dock_size": 20,
            "dock_width": -5.0
        }"#;
        fs::write(&path, low).unwrap();
        let loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded.opacity, 65);
        assert_eq!(loaded.tint, 0);
        assert_eq!(loaded.icon_size, 23);
        assert_eq!(loaded.dock_size, 75);
        assert_eq!(loaded.dock_width, Some(1.0));

        let high = r#"{
            "version": 1,
            "opacity": 250,
            "tint": 220,
            "icon_size": 99,
            "dock_size": 240,
            "dock_width": 250.0
        }"#;
        fs::write(&path, high).unwrap();
        let loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded.opacity, 100);
        assert_eq!(loaded.tint, 100);
        assert_eq!(loaded.icon_size, 34);
        assert_eq!(loaded.dock_size, 160);
        assert_eq!(loaded.dock_width, Some(100.0));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ai_limits_providers_toggle_and_round_trip() {
        use crate::ai_usage::AiProvider;

        let mut settings = Settings::default();
        assert_eq!(settings.ai_limits_providers(), AiProvider::DEFAULT.to_vec());

        let json_default = serde_json::to_string(&settings).unwrap();
        assert!(!json_default.contains("ai_limits_providers"));

        assert!(settings.toggle_ai_limits_provider(AiProvider::Codex));
        assert_eq!(
            settings.ai_limits_providers(),
            vec![AiProvider::Claude, AiProvider::Gemini]
        );

        let (dir, path) = temp_settings_path("ai-providers");
        settings.save(&path).unwrap();
        let reloaded = Settings::load(&path).unwrap();
        assert_eq!(
            reloaded.ai_limits_providers(),
            vec![AiProvider::Claude, AiProvider::Gemini]
        );
        let _ = fs::remove_dir_all(&dir);

        assert!(settings.toggle_ai_limits_provider(AiProvider::Claude));
        assert_eq!(settings.ai_limits_providers(), vec![AiProvider::Gemini]);
        assert!(!settings.toggle_ai_limits_provider(AiProvider::Gemini));
        assert_eq!(settings.ai_limits_providers(), vec![AiProvider::Gemini]);

        assert!(settings.toggle_ai_limits_provider(AiProvider::Codex));
        assert!(settings.toggle_ai_limits_provider(AiProvider::Claude));
        assert_eq!(settings.ai_limits_providers(), AiProvider::DEFAULT.to_vec());
        assert!(settings.ai_limits_providers.is_empty());
    }

    #[test]
    fn export_import_validates_and_preserves_power_user_fields() {
        let (dir, path) = temp_settings_path("export-import");
        let mut settings = Settings {
            todo_hotkey: HotkeyMode::CtrlShift,
            notes_hotkey: HotkeyMode::Disabled,
            pinned_clips: vec!["pinned one".into(), "pinned two".into()],
            ..Default::default()
        };
        settings
            .search_shortcuts
            .insert("ddg".into(), "https://duckduckgo.com/?q={query}".into());
        settings.world_clocks.push(WorldClock {
            label: "NYC".into(),
            timezone: "Eastern Standard Time".into(),
        });

        settings.export_to(&path).unwrap();
        let imported = Settings::import_from(&path).unwrap();
        assert_eq!(imported.todo_hotkey, HotkeyMode::CtrlShift);
        assert_eq!(imported.notes_hotkey, HotkeyMode::Disabled);
        assert_eq!(imported.pinned_clips, settings.pinned_clips);
        assert_eq!(imported.search_shortcuts, settings.search_shortcuts);
        assert_eq!(imported.world_clocks, settings.world_clocks);

        let bad_path = dir.join("invalid.json");
        fs::write(&bad_path, b"{not json").unwrap();
        assert!(Settings::import_from(&bad_path).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
