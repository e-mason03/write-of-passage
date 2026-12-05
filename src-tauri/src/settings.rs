use crate::error::{AppError, AppResult, ErrorCode};
pub use crate::goals::event::CountMode;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub const SCHEMA_VERSION: u32 = 1;
pub const FILE_NAME: &str = "settings.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum VariantChoice {
    Dark,
    Light,
    #[default]
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum FontId {
    #[default]
    Literata,
    SourceSerif4,
    Inter,
    JetbrainsMono,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeSettings {
    pub palette: u8,
    pub variant: VariantChoice,
}

impl Default for ThemeSettings {
    fn default() -> Self {
        Self {
            palette: 1,
            variant: VariantChoice::System,
        }
    }
}

/// A heading preset's font: one of the bundled fonts, or the document's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PresetFont {
    #[default]
    Inherit,
    Literata,
    SourceSerif4,
    Inter,
    JetbrainsMono,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum HeadingCase {
    #[default]
    Normal,
    Uppercase,
    SmallCaps,
}

/// The style of one heading level (Phase 2 spec §3).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeaderPreset {
    pub font: PresetFont,
    pub size_em: f64,
    pub weight: u16,
    pub italic: bool,
    pub case: HeadingCase,
    pub space_before_em: f64,
    pub space_after_em: f64,
    pub numbered: bool,
}

impl Default for HeaderPreset {
    fn default() -> Self {
        Self {
            font: PresetFont::Inherit,
            size_em: 1.0,
            weight: 600,
            italic: false,
            case: HeadingCase::Normal,
            space_before_em: 1.0,
            space_after_em: 0.4,
            numbered: false,
        }
    }
}

impl HeaderPreset {
    pub fn is_valid(&self) -> bool {
        [400, 600, 700].contains(&self.weight)
            && (0.75..=4.0).contains(&self.size_em)
            && (0.0..=4.0).contains(&self.space_before_em)
            && (0.0..=4.0).contains(&self.space_after_em)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeaderPresets {
    pub h1: HeaderPreset,
    pub h2: HeaderPreset,
    pub h3: HeaderPreset,
}

impl Default for HeaderPresets {
    fn default() -> Self {
        let base = HeaderPreset::default();
        Self {
            h1: HeaderPreset {
                size_em: 2.0,
                weight: 700,
                space_before_em: 1.2,
                ..base
            },
            h2: HeaderPreset {
                size_em: 1.5,
                ..base
            },
            h3: HeaderPreset {
                size_em: 1.2,
                italic: true,
                space_before_em: 0.9,
                space_after_em: 0.3,
                ..base
            },
        }
    }
}

impl HeaderPresets {
    pub fn is_valid(&self) -> bool {
        self.h1.is_valid() && self.h2.is_valid() && self.h3.is_valid()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    pub default_font: FontId,
    pub default_size: u8,
    pub zoom: f64,
    /// Pages = words ÷ this (Phase 2 §2.5; Phase 4 page goals use it too).
    pub words_per_page: u32,
    pub autolink: bool,
    pub smart_quotes: bool,
    /// In focus mode, dim every paragraph but the current one.
    pub focus_dim: bool,
    /// Keep the current line centred vertically.
    pub typewriter: bool,
    pub header_presets: HeaderPresets,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            default_font: FontId::Literata,
            default_size: 18,
            zoom: 1.0,
            words_per_page: 250,
            autolink: true,
            smart_quotes: true,
            focus_dim: true,
            typewriter: false,
            header_presets: HeaderPresets::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TreeSort {
    #[default]
    Manual,
    Name,
    Modified,
}

/// The Projects tree's view state for one library (Phase 2 §4.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TreeState {
    pub expanded: Vec<String>,
    pub sort: TreeSort,
}

/// What the status bar counts for a selected project or folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FolderCount {
    #[default]
    Sum,
    Largest,
    Smallest,
    /// The document chosen for each folder (`count_doc` in its file).
    Chosen,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ViewSettings {
    pub show_word_counts: bool,
    pub folder_count: FolderCount,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutSettings {
    pub left_width: u32,
    pub right_width: u32,
    pub left_collapsed: bool,
    pub right_collapsed: bool,
}

impl Default for LayoutSettings {
    fn default() -> Self {
        Self {
            left_width: 260,
            right_width: 300,
            left_collapsed: false,
            right_collapsed: false,
        }
    }
}

/// Scheduled library backups (Phase 3 spec §3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupSettings {
    pub enabled: bool,
    /// Must be outside the library; `None` until the user picks one.
    pub location: Option<PathBuf>,
    pub hourly: bool,
    /// Local time, `HH:MM`.
    pub daily_at: String,
    pub encrypt: bool,
    /// The age public key (`age1…`) once encryption is on (spec §8).
    pub recipient: Option<String>,
    pub systemd_timer: bool,
    /// The one-time "set up backups" reminder has been shown (spec §3.1).
    pub nagged: bool,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            location: None,
            hourly: true,
            daily_at: "03:00".into(),
            encrypt: false,
            recipient: None,
            systemd_timer: false,
            nagged: false,
        }
    }
}

impl BackupSettings {
    /// `daily_at` as hours and minutes.
    pub fn daily_time(&self) -> Option<chrono::NaiveTime> {
        chrono::NaiveTime::parse_from_str(&self.daily_at, "%H:%M").ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReminderSettings {
    pub enabled: bool,
    /// Local time, `HH:MM`.
    pub time: String,
}

impl Default for ReminderSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            time: "20:00".into(),
        }
    }
}

impl ReminderSettings {
    pub fn at(&self) -> Option<chrono::NaiveTime> {
        chrono::NaiveTime::parse_from_str(&self.time, "%H:%M").ok()
    }
}

/// Goals (Phase 4 spec §3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GoalSettings {
    /// Any weekday, in lower case.
    pub week_start: String,
    pub default_count_mode: CountMode,
    pub count_external_edits: bool,
    /// Whether a successful publish as a draft counts (Phase 5 §8).
    pub count_drafts: bool,
    pub reminder: ReminderSettings,
    /// Words added in a day for it to count toward the writing streak.
    pub daily_streak_threshold: u32,
    /// Show the writing streak and each goal's streak.
    pub show_streaks: bool,
    /// Pop up a message when a goal is reached.
    pub celebrate: bool,
}

impl Default for GoalSettings {
    fn default() -> Self {
        Self {
            week_start: "monday".into(),
            default_count_mode: CountMode::Net,
            count_external_edits: true,
            count_drafts: false,
            reminder: ReminderSettings::default(),
            daily_streak_threshold: 1,
            show_streaks: true,
            celebrate: true,
        }
    }
}

impl GoalSettings {
    fn week_start_valid(&self) -> Option<chrono::Weekday> {
        const DAYS: [&str; 7] = [
            "monday",
            "tuesday",
            "wednesday",
            "thursday",
            "friday",
            "saturday",
            "sunday",
        ];
        DAYS.contains(&self.week_start.as_str())
            .then(|| self.week_start.parse().ok())
            .flatten()
    }

    pub fn week_start(&self) -> chrono::Weekday {
        self.week_start_valid().unwrap_or(chrono::Weekday::Mon)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub schema_version: u32,
    pub device_id: Uuid,
    pub library_path: Option<PathBuf>,
    pub theme: ThemeSettings,
    pub editor: EditorSettings,
    pub recent_documents: Vec<String>,
    pub layout: LayoutSettings,
    /// By library id.
    pub tree_state: std::collections::BTreeMap<String, TreeState>,
    pub view: ViewSettings,
    pub backup: BackupSettings,
    pub goals: GoalSettings,
    /// Top-level keys this version doesn't know, kept so newer versions don't lose them.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            device_id: Uuid::new_v4(),
            library_path: None,
            theme: ThemeSettings::default(),
            editor: EditorSettings::default(),
            recent_documents: Vec::new(),
            layout: LayoutSettings::default(),
            tree_state: Default::default(),
            view: ViewSettings::default(),
            backup: BackupSettings::default(),
            goals: GoalSettings::default(),
            extra: Map::new(),
        }
    }
}

/// Something the UI should tell the user about after loading.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum SettingsWarning {
    Corrupt { backup: PathBuf },
    InvalidValues { keys: Vec<String> },
    NewerSchema { version: u32 },
}

pub struct SettingsStore {
    path: PathBuf,
    settings: Settings,
}

/// `$XDG_CONFIG_HOME/write-of-passage/settings.json`.
pub fn default_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("write-of-passage").join(FILE_NAME))
}

impl SettingsStore {
    /// Loads settings, creating the file on first run. Never fails because of a bad file.
    pub fn load_or_init(path: PathBuf) -> AppResult<(Self, Vec<SettingsWarning>)> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut warnings = Vec::new();
        let original = match std::fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };

        let settings = match original.as_deref().map(parse) {
            None => Settings::default(),
            Some(Ok((mut settings, newer))) => {
                if let Some(version) = newer {
                    warnings.push(SettingsWarning::NewerSchema { version });
                }
                let keys = reset_invalid(&mut settings);
                if !keys.is_empty() {
                    warnings.push(SettingsWarning::InvalidValues { keys });
                }
                settings
            }
            Some(Err(())) => {
                let backup = broken_path(&path);
                std::fs::rename(&path, &backup)?;
                tracing::warn!(backup = %backup.display(), "settings file couldn't be parsed");
                warnings.push(SettingsWarning::Corrupt { backup });
                Settings::default()
            }
        };

        let store = Self { path, settings };
        let unchanged = original
            .as_deref()
            .and_then(|b| serde_json::from_slice::<Value>(b).ok())
            .is_some_and(|v| v == to_value(&store.settings));
        if !unchanged {
            store.save(&store.settings)?;
        }
        Ok((store, warnings))
    }

    pub fn get(&self) -> &Settings {
        &self.settings
    }

    /// Applies a partial patch (JSON merge patch), validates it, and saves it.
    pub fn update(&mut self, patch: Value) -> AppResult<Settings> {
        let Value::Object(fields) = &patch else {
            return Err(invalid("A settings patch must be an object."));
        };
        for key in ["device_id", "schema_version"] {
            if fields.contains_key(key) {
                return Err(invalid(format!("`{key}` can't be changed.")));
            }
        }
        let mut merged = to_value(&self.settings);
        merge_patch(&mut merged, &patch);
        let next: Settings = serde_json::from_value(merged)
            .map_err(|e| invalid(format!("Invalid settings value: {e}")))?;
        let bad = invalid_keys(&next);
        if !bad.is_empty() {
            return Err(
                invalid(format!("Invalid settings value: {}", bad.join(", ")))
                    .with_detail(serde_json::json!({ "keys": bad })),
            );
        }
        self.save(&next)?;
        self.settings = next;
        Ok(self.settings.clone())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn save(&self, settings: &Settings) -> AppResult<()> {
        let mut bytes = serde_json::to_vec_pretty(settings).expect("settings always serialize");
        bytes.push(b'\n');
        crate::storage::safe_write(&self.path, &bytes)?;
        Ok(())
    }
}

/// Reads settings without writing anything, for headless backups (spec §6).
/// A missing or broken file gives the defaults.
pub fn read_only(path: &Path) -> Settings {
    std::fs::read(path)
        .ok()
        .and_then(|b| parse(&b).ok())
        .map(|(mut s, _)| {
            reset_invalid(&mut s);
            s
        })
        .unwrap_or_default()
}

fn invalid(message: impl Into<String>) -> AppError {
    AppError::new(ErrorCode::SettingsInvalid, message)
}

fn to_value(settings: &Settings) -> Value {
    serde_json::to_value(settings).expect("settings always serialize")
}

/// Parses and migrates a settings file. Returns the newer schema version, if any.
fn parse(bytes: &[u8]) -> Result<(Settings, Option<u32>), ()> {
    let mut value: Value = serde_json::from_slice(bytes).map_err(|_| ())?;
    let Value::Object(map) = &mut value else {
        return Err(());
    };
    let version = match map.get("schema_version") {
        None => SCHEMA_VERSION,
        Some(v) => v.as_u64().and_then(|v| u32::try_from(v).ok()).ok_or(())?,
    };
    let newer = (version > SCHEMA_VERSION).then_some(version);
    if version < SCHEMA_VERSION {
        migrate(map, version);
    }
    serde_json::from_value(value)
        .map(|s| (s, newer))
        .map_err(|_| ())
}

/// Upgrades an older settings file in place. Each schema bump adds a step here.
fn migrate(map: &mut Map<String, Value>, from: u32) {
    // 0 → 1: no structural changes; files without a version were already v1-shaped.
    let _ = from;
    map.insert("schema_version".into(), Value::from(SCHEMA_VERSION));
}

const FONT_SIZES: [u8; 5] = [14, 16, 18, 20, 24];
const PANEL_WIDTHS: std::ops::RangeInclusive<u32> = 160..=640;

fn invalid_keys(s: &Settings) -> Vec<String> {
    let checks = [
        ("theme.palette", (1..=9).contains(&s.theme.palette)),
        (
            "editor.default_size",
            FONT_SIZES.contains(&s.editor.default_size),
        ),
        ("editor.zoom", (0.5..=3.0).contains(&s.editor.zoom)),
        (
            "editor.words_per_page",
            (50..=2000).contains(&s.editor.words_per_page),
        ),
        ("editor.header_presets", s.editor.header_presets.is_valid()),
        (
            "layout.left_width",
            PANEL_WIDTHS.contains(&s.layout.left_width),
        ),
        (
            "layout.right_width",
            PANEL_WIDTHS.contains(&s.layout.right_width),
        ),
        ("backup.daily_at", s.backup.daily_time().is_some()),
        (
            "backup.recipient",
            s.backup
                .recipient
                .as_deref()
                .is_none_or(|r| r.starts_with("age1")),
        ),
        ("goals.week_start", s.goals.week_start_valid().is_some()),
        ("goals.reminder.time", s.goals.reminder.at().is_some()),
        (
            "goals.daily_streak_threshold",
            (1..=100_000).contains(&s.goals.daily_streak_threshold),
        ),
    ];
    checks
        .iter()
        .filter(|(_, ok)| !ok)
        .map(|(k, _)| k.to_string())
        .collect()
}

fn reset_invalid(s: &mut Settings) -> Vec<String> {
    let keys = invalid_keys(s);
    let (theme, editor, layout) = (
        ThemeSettings::default(),
        EditorSettings::default(),
        LayoutSettings::default(),
    );
    for key in &keys {
        match key.as_str() {
            "theme.palette" => s.theme.palette = theme.palette,
            "editor.default_size" => s.editor.default_size = editor.default_size,
            "editor.zoom" => s.editor.zoom = editor.zoom,
            "editor.words_per_page" => s.editor.words_per_page = editor.words_per_page,
            "editor.header_presets" => s.editor.header_presets = editor.header_presets,
            "layout.left_width" => s.layout.left_width = layout.left_width,
            "layout.right_width" => s.layout.right_width = layout.right_width,
            "backup.daily_at" => s.backup.daily_at = BackupSettings::default().daily_at,
            "backup.recipient" => s.backup.recipient = None,
            "goals.week_start" => s.goals.week_start = GoalSettings::default().week_start,
            "goals.reminder.time" => s.goals.reminder.time = ReminderSettings::default().time,
            "goals.daily_streak_threshold" => {
                s.goals.daily_streak_threshold = GoalSettings::default().daily_streak_threshold
            }
            _ => unreachable!("every checked key has a reset"),
        }
    }
    keys
}

/// RFC 7386 JSON merge patch.
fn merge_patch(target: &mut Value, patch: &Value) {
    let Value::Object(patch) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    let target = target.as_object_mut().expect("just made an object");
    for (key, value) in patch {
        if value.is_null() {
            target.remove(key);
        } else {
            merge_patch(target.entry(key.clone()).or_insert(Value::Null), value);
        }
    }
}

fn broken_path(path: &Path) -> PathBuf {
    let stamp = chrono::Local::now().format("%Y%m%dT%H%M%S%.3f");
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name}.broken-{stamp}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn setup() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("write-of-passage").join(FILE_NAME);
        (dir, path)
    }

    fn write(path: &Path, contents: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn on_disk(path: &Path) -> Value {
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn first_run_creates_the_file_with_a_device_id() {
        let (_dir, path) = setup();
        let (store, warnings) = SettingsStore::load_or_init(path.clone()).unwrap();
        assert!(warnings.is_empty());
        let disk = on_disk(&path);
        assert_eq!(disk["device_id"], json!(store.get().device_id));
        assert_eq!(disk["schema_version"], json!(SCHEMA_VERSION));
        assert_eq!(disk["theme"], json!({ "palette": 1, "variant": "system" }));
    }

    #[test]
    fn the_device_id_never_changes() {
        let (_dir, path) = setup();
        let first = SettingsStore::load_or_init(path.clone())
            .unwrap()
            .0
            .get()
            .device_id;
        let second = SettingsStore::load_or_init(path).unwrap().0.get().device_id;
        assert_eq!(first, second);
    }

    #[test]
    fn missing_keys_fall_back_to_defaults() {
        let (_dir, path) = setup();
        let id = Uuid::new_v4();
        write(
            &path,
            &json!({ "device_id": id, "theme": { "palette": 4 } }).to_string(),
        );
        let (store, warnings) = SettingsStore::load_or_init(path).unwrap();
        let s = store.get();
        assert!(warnings.is_empty());
        assert_eq!(s.device_id, id);
        assert_eq!(s.theme.palette, 4);
        assert_eq!(s.theme.variant, VariantChoice::System);
        assert_eq!(s.editor, EditorSettings::default());
    }

    #[test]
    fn a_file_that_cant_be_parsed_is_set_aside() {
        let (_dir, path) = setup();
        write(&path, "{ not json");
        let (store, warnings) = SettingsStore::load_or_init(path.clone()).unwrap();
        let [SettingsWarning::Corrupt { backup }] = warnings.as_slice() else {
            panic!("expected a corrupt warning, got {warnings:?}");
        };
        assert_eq!(fs::read_to_string(backup).unwrap(), "{ not json");
        let name = backup.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with("settings.json.broken-"), "{name}");
        assert_eq!(store.get().theme, ThemeSettings::default());
        assert_eq!(on_disk(&path)["device_id"], json!(store.get().device_id));
    }

    #[test]
    fn a_value_of_the_wrong_type_counts_as_unparseable() {
        let (_dir, path) = setup();
        write(&path, r#"{ "theme": "dark" }"#);
        let (_store, warnings) = SettingsStore::load_or_init(path).unwrap();
        assert!(matches!(
            warnings.as_slice(),
            [SettingsWarning::Corrupt { .. }]
        ));
    }

    #[test]
    fn invalid_values_are_reset_and_reported() {
        let (_dir, path) = setup();
        write(
            &path,
            r#"{ "theme": { "palette": 12, "variant": "dark" }, "editor": { "default_size": 17 } }"#,
        );
        let (store, warnings) = SettingsStore::load_or_init(path).unwrap();
        assert_eq!(
            warnings,
            vec![SettingsWarning::InvalidValues {
                keys: vec!["theme.palette".into(), "editor.default_size".into()]
            }]
        );
        assert_eq!(store.get().theme.palette, 1);
        assert_eq!(store.get().theme.variant, VariantChoice::Dark);
        assert_eq!(store.get().editor.default_size, 18);
    }

    #[test]
    fn update_merges_a_nested_patch_and_saves_it() {
        let (_dir, path) = setup();
        let (mut store, _) = SettingsStore::load_or_init(path.clone()).unwrap();
        store
            .update(json!({ "theme": { "variant": "light" } }))
            .unwrap();
        let s = store.update(json!({ "theme": { "palette": 3 } })).unwrap();
        assert_eq!(
            s.theme,
            ThemeSettings {
                palette: 3,
                variant: VariantChoice::Light
            }
        );
        assert_eq!(
            on_disk(&path)["theme"],
            json!({ "palette": 3, "variant": "light" })
        );
    }

    #[test]
    fn update_rejects_invalid_values_without_changing_anything() {
        let (_dir, path) = setup();
        let (mut store, _) = SettingsStore::load_or_init(path.clone()).unwrap();
        let before = on_disk(&path);
        for patch in [
            json!({ "theme": { "palette": 10 } }),
            json!({ "theme": { "variant": "sepia" } }),
            json!({ "editor": { "zoom": 9.0 } }),
            json!({ "layout": { "left_width": 20 } }),
        ] {
            let err = store.update(patch.clone()).unwrap_err();
            assert_eq!(err.code, ErrorCode::SettingsInvalid, "{patch}");
        }
        assert_eq!(on_disk(&path), before);
        assert_eq!(store.get().theme.palette, 1);
    }

    #[test]
    fn update_cant_change_the_device_id_or_schema_version() {
        let (_dir, path) = setup();
        let (mut store, _) = SettingsStore::load_or_init(path).unwrap();
        for patch in [
            json!({ "device_id": Uuid::new_v4() }),
            json!({ "schema_version": 7 }),
        ] {
            assert_eq!(
                store.update(patch).unwrap_err().code,
                ErrorCode::SettingsInvalid
            );
        }
    }

    #[test]
    fn unknown_keys_survive_a_save() {
        let (_dir, path) = setup();
        write(&path, r#"{ "publishing": { "targets": [] } }"#);
        let (mut store, _) = SettingsStore::load_or_init(path.clone()).unwrap();
        store.update(json!({ "theme": { "palette": 2 } })).unwrap();
        assert_eq!(on_disk(&path)["publishing"], json!({ "targets": [] }));
    }

    #[test]
    fn a_newer_schema_is_reported_and_never_lowered() {
        let (_dir, path) = setup();
        write(&path, r#"{ "schema_version": 5 }"#);
        let (mut store, warnings) = SettingsStore::load_or_init(path.clone()).unwrap();
        assert_eq!(warnings, vec![SettingsWarning::NewerSchema { version: 5 }]);
        store.update(json!({ "theme": { "palette": 2 } })).unwrap();
        assert_eq!(on_disk(&path)["schema_version"], json!(5));
    }

    #[test]
    fn phase_2_defaults() {
        let s = Settings::default();
        assert_eq!(s.editor.words_per_page, 250);
        assert!(s.editor.autolink && s.editor.smart_quotes && s.editor.focus_dim);
        assert!(!s.editor.typewriter);
        assert!(!s.view.show_word_counts);
        assert_eq!(s.view.folder_count, FolderCount::Sum);
        let h = &s.editor.header_presets;
        assert_eq!((h.h1.size_em, h.h1.weight, h.h1.italic), (2.0, 700, false));
        assert_eq!((h.h2.size_em, h.h2.weight, h.h2.italic), (1.5, 600, false));
        assert_eq!((h.h3.size_em, h.h3.weight, h.h3.italic), (1.2, 600, true));
        assert!(!h.h1.numbered && !h.h2.numbered && !h.h3.numbered);
        assert_eq!(h.h1.font, PresetFont::Inherit);
        assert_eq!(serde_json::to_value(h.h1).unwrap()["case"], json!("normal"));
    }

    #[test]
    fn tree_state_is_kept_per_library() {
        let (_dir, path) = setup();
        let (mut store, _) = SettingsStore::load_or_init(path.clone()).unwrap();
        store
            .update(json!({ "tree_state": { "lib-a": { "expanded": ["x"], "sort": "name" } } }))
            .unwrap();
        let s = store
            .update(json!({ "tree_state": { "lib-b": { "sort": "modified" } } }))
            .unwrap();
        assert_eq!(s.tree_state["lib-a"].expanded, vec!["x".to_string()]);
        assert_eq!(s.tree_state["lib-a"].sort, TreeSort::Name);
        assert_eq!(s.tree_state["lib-b"].sort, TreeSort::Modified);
        assert!(s.tree_state["lib-b"].expanded.is_empty());
        assert_eq!(on_disk(&path)["tree_state"]["lib-a"]["sort"], json!("name"));
    }

    #[test]
    fn invalid_editor_values_are_rejected() {
        let (_dir, path) = setup();
        let (mut store, _) = SettingsStore::load_or_init(path).unwrap();
        for patch in [
            json!({ "editor": { "words_per_page": 0 } }),
            json!({ "editor": { "header_presets": { "h1": { "weight": 500 } } } }),
            json!({ "editor": { "header_presets": { "h2": { "size_em": 40.0 } } } }),
            json!({ "editor": { "header_presets": { "h3": { "case": "wavy" } } } }),
            json!({ "tree_state": { "lib": { "sort": "random" } } }),
            json!({ "view": { "folder_count": "median" } }),
        ] {
            assert_eq!(
                store.update(patch.clone()).unwrap_err().code,
                ErrorCode::SettingsInvalid,
                "{patch}"
            );
        }
        let s = store
            .update(json!({ "editor": { "header_presets": { "h1": { "numbered": true, "font": "inter" } } } }))
            .unwrap();
        assert!(s.editor.header_presets.h1.numbered);
        assert_eq!(s.editor.header_presets.h1.font, PresetFont::Inter);
        assert_eq!(s.editor.header_presets.h1.size_em, 2.0);
    }

    #[test]
    fn header_presets_validate_on_their_own() {
        let mut p = HeaderPresets::default();
        assert!(p.is_valid());
        p.h2.space_after_em = -1.0;
        assert!(!p.is_valid());
    }

    #[test]
    fn an_older_schema_is_migrated() {
        let (_dir, path) = setup();
        write(&path, r#"{ "schema_version": 0 }"#);
        SettingsStore::load_or_init(path.clone()).unwrap();
        assert_eq!(on_disk(&path)["schema_version"], json!(SCHEMA_VERSION));
    }

    #[test]
    fn backup_settings_default_and_validate() {
        let (_dir, path) = setup();
        let (mut store, _) = SettingsStore::load_or_init(path.clone()).unwrap();
        let b = &store.get().backup;
        assert!(b.enabled && b.hourly && !b.encrypt && b.location.is_none());
        assert_eq!(b.daily_at, "03:00");
        for patch in [
            json!({ "backup": { "daily_at": "25:00" } }),
            json!({ "backup": { "daily_at": "3pm" } }),
            json!({ "backup": { "recipient": "not-a-key" } }),
        ] {
            assert_eq!(
                store.update(patch.clone()).unwrap_err().code,
                ErrorCode::SettingsInvalid,
                "{patch}"
            );
        }
        let s = store
            .update(json!({ "backup": { "location": "/media/b", "daily_at": "22:30" } }))
            .unwrap();
        assert_eq!(s.backup.location, Some(PathBuf::from("/media/b")));
        let s = store
            .update(json!({ "backup": { "location": null } }))
            .unwrap();
        assert_eq!(s.backup.location, None);
    }

    #[test]
    fn goal_settings_default_and_validate() {
        let (_dir, path) = setup();
        let (mut store, _) = SettingsStore::load_or_init(path.clone()).unwrap();
        let g = &store.get().goals;
        assert_eq!(g.week_start, "monday");
        assert_eq!(g.default_count_mode, CountMode::Net);
        assert!(g.count_external_edits && !g.count_drafts);
        assert_eq!(
            g.reminder,
            ReminderSettings {
                enabled: false,
                time: "20:00".into()
            }
        );
        assert_eq!(g.daily_streak_threshold, 1);
        for patch in [
            json!({ "goals": { "week_start": "funday" } }),
            json!({ "goals": { "reminder": { "time": "8pm" } } }),
            json!({ "goals": { "daily_streak_threshold": 0 } }),
        ] {
            assert_eq!(
                store.update(patch.clone()).unwrap_err().code,
                ErrorCode::SettingsInvalid,
                "{patch}"
            );
        }
        let s = store
            .update(json!({ "goals": { "week_start": "sunday", "reminder": { "enabled": true } } }))
            .unwrap();
        assert_eq!(s.goals.week_start(), chrono::Weekday::Sun);
        assert_eq!(s.goals.reminder.time, "20:00");
        write(
            &path,
            r#"{ "goals": { "week_start": "x", "reminder": { "time": "99:99" } } }"#,
        );
        let (store, warnings) = SettingsStore::load_or_init(path).unwrap();
        assert_eq!(store.get().goals, GoalSettings::default());
        assert_eq!(
            warnings,
            vec![SettingsWarning::InvalidValues {
                keys: vec!["goals.week_start".into(), "goals.reminder.time".into()]
            }]
        );
    }

    #[test]
    fn streaks_and_goal_popup_default_on_and_can_be_turned_off() {
        let (_dir, path) = setup();
        write(&path, r#"{ "goals": { "week_start": "sunday" } }"#);
        let (mut store, warnings) = SettingsStore::load_or_init(path).unwrap();
        assert!(warnings.is_empty());
        assert!(store.get().goals.show_streaks && store.get().goals.celebrate);
        let s = store
            .update(json!({ "goals": { "show_streaks": false, "celebrate": false } }))
            .unwrap();
        assert!(!s.goals.show_streaks && !s.goals.celebrate);
        assert_eq!(s.goals.week_start, "sunday");
    }

    #[test]
    fn read_only_never_writes() {
        let (_dir, path) = setup();
        write(
            &path,
            r#"{ "backup": { "location": "/x", "daily_at": "bad" } }"#,
        );
        let before = fs::read(&path).unwrap();
        let s = read_only(&path);
        assert_eq!(s.backup.location, Some(PathBuf::from("/x")));
        assert_eq!(s.backup.daily_at, "03:00");
        assert_eq!(fs::read(&path).unwrap(), before);
        let missing = read_only(&path.with_file_name("missing.json"));
        assert_eq!(missing.backup, BackupSettings::default());
        assert!(!path.with_file_name("missing.json").exists());
    }
}
