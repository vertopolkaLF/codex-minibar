pub mod choice;
pub mod runtime;

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::atomic::{AtomicU8, Ordering},
};

use anyhow::{Context, Result};
use chrono::{DateTime, Local, Timelike};
use serde::{Deserialize, Serialize};

mod migration;
pub mod store;

pub use migration::SETTINGS_VERSION;
pub(crate) use migration::finish_instance_migration;
use migration::{TASKBAR_DEFAULT_VERSION, heal_legacy_tray_widgets, migrate};
pub(crate) mod unknown;

pub use crate::providers::instances::{BadgeColor, InstanceSource, ProviderId, ProviderInstance};
use crate::providers::registry::ProviderKind;
pub use crate::settings::choice::Choice;

/// 255 until `TimeFormat::apply` runs so first paint can still follow Windows.
static TIME_FORMAT: AtomicU8 = AtomicU8::new(u8::MAX);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppTheme {
    #[default]
    Auto,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentColor {
    #[default]
    Windows,
    Blue,
    Purple,
    Pink,
    Red,
    Orange,
    Green,
    Teal,
    /// User-picked color, packed as `0xRRGGBB`.
    Custom(u32),
}

impl AccentColor {
    /// The named accents, in picker order.
    pub const PRESETS: [Self; 8] = [
        Self::Windows,
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Red,
        Self::Orange,
        Self::Green,
        Self::Teal,
    ];

    pub const fn custom(rgb: (u8, u8, u8)) -> Self {
        Self::Custom(((rgb.0 as u32) << 16) | ((rgb.1 as u32) << 8) | rgb.2 as u32)
    }

    pub const fn rgb(self) -> Option<(u8, u8, u8)> {
        match self {
            Self::Windows => None,
            Self::Blue => Some((102, 184, 242)),
            Self::Purple => Some((223, 102, 242)),
            Self::Pink => Some((242, 102, 181)),
            Self::Red => Some((242, 102, 116)),
            Self::Orange => Some((242, 158, 102)),
            Self::Green => Some((110, 204, 126)),
            Self::Teal => Some((86, 192, 204)),
            Self::Custom(packed) => Some(((packed >> 16) as u8, (packed >> 8) as u8, packed as u8)),
        }
    }
}

/// Density presets for the popup footer: the roomier `Comfortable` default
/// or the tighter `Compact`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BottomBarSize {
    #[default]
    Comfortable,
    Compact,
}

impl Choice for BottomBarSize {
    const ALL: &'static [Self] = &[Self::Comfortable, Self::Compact];
}

impl BottomBarSize {
    pub const fn footer_height_dip(self) -> i32 {
        match self {
            Self::Comfortable => 61,
            Self::Compact => 51,
        }
    }

    pub const fn icon_button_size(self) -> f64 {
        match self {
            Self::Comfortable => 36.0,
            Self::Compact => 32.0,
        }
    }

    pub const fn icon_glyph_size(self) -> f64 {
        match self {
            Self::Comfortable => 18.0,
            Self::Compact => 16.0,
        }
    }

    pub const fn all_tab_width(self) -> f64 {
        match self {
            Self::Comfortable => 44.0,
            Self::Compact => 40.0,
        }
    }

    pub const fn tab_padding_left(self) -> f64 {
        match self {
            Self::Comfortable => 14.0,
            Self::Compact => 12.0,
        }
    }

    pub const fn tab_spacing(self) -> f64 {
        2.0
    }

    pub const fn padding_right(self) -> f64 {
        match self {
            Self::Comfortable => 18.0,
            Self::Compact => 14.0,
        }
    }

    pub const fn column_spacing(self) -> f64 {
        match self {
            Self::Comfortable => 8.0,
            Self::Compact => 6.0,
        }
    }

    pub const fn action_spacing(self) -> f64 {
        match self {
            Self::Comfortable => 4.0,
            Self::Compact => 2.0,
        }
    }

    pub const fn padding_top(self) -> f64 {
        match self {
            Self::Comfortable => 12.0,
            Self::Compact => 9.0,
        }
    }

    pub const fn padding_bottom(self) -> f64 {
        self.padding_top()
    }

    pub const fn no_tabs_padding_left(self) -> f64 {
        match self {
            Self::Comfortable => 24.0,
            Self::Compact => 18.0,
        }
    }
}

/// Discrete popup corner-radius choices; 8 DIP (`Small`) is the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PopupCornerRadius {
    Zero,
    Four,
    #[default]
    Small,
    Medium,
    Large,
    ExtraLarge,
}

impl PopupCornerRadius {
    pub const fn from_dip(dip: i32) -> Self {
        match dip {
            0 => Self::Zero,
            4 => Self::Four,
            12 => Self::Medium,
            16 => Self::Large,
            20 => Self::ExtraLarge,
            _ => Self::Small,
        }
    }

    pub const fn dip(self) -> i32 {
        match self {
            Self::Zero => 0,
            Self::Four => 4,
            Self::Small => 8,
            Self::Medium => 12,
            Self::Large => 16,
            Self::ExtraLarge => 20,
        }
    }
}

/// Material used by the popup's full-window background surface.
///
/// Mica is the default, a less aggressively blurred desktop surface; Acrylic
/// keeps the stronger blur (and upgraded installations keep their stored
/// choice), and Solid drops the backdrop for an opaque theme base.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PopupBackgroundMaterial {
    Acrylic,
    #[default]
    Mica,
    Solid,
}

impl Choice for PopupBackgroundMaterial {
    const ALL: &'static [Self] = &[Self::Acrylic, Self::Mica, Self::Solid];
}

/// Range and default of [`Settings::popup_vscode_contrast`], in percent.
pub const POPUP_VSCODE_CONTRAST_MIN: u16 = 50;
pub const POPUP_VSCODE_CONTRAST_MAX: u16 = 200;
pub const POPUP_VSCODE_CONTRAST_DEFAULT: u16 = 100;
/// Range and default of [`Settings::popup_vscode_tint`], in percent.
pub const POPUP_VSCODE_TINT_MIN: u16 = 0;
pub const POPUP_VSCODE_TINT_MAX: u16 = 100;
pub const POPUP_VSCODE_TINT_DEFAULT: u16 = 70;

/// Visual design language of the popup. Settings and onboarding always keep
/// the Fluent look; only the popup switches themes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PopupTheme {
    /// Windows 11 Fluent tokens with the configured accent. Also reads the
    /// retired Apple design.
    #[default]
    #[serde(alias = "apple")]
    Fluent,
    /// Vercel's Geist system: monochrome, hairline borders, Geist type.
    Vercel,
    /// An installed VS Code color theme, named by `popup_vscode_theme`.
    #[serde(rename = "vscode")]
    VsCode,
}

impl PopupTheme {
    /// The built-in designs; VS Code themes are listed from the library.
    pub const ALL: [Self; 2] = [Self::Fluent, Self::Vercel];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeFormat {
    #[serde(rename = "hour_12", alias = "hour12")]
    Hour12,
    #[serde(rename = "hour_24", alias = "hour24")]
    Hour24,
}

impl Default for TimeFormat {
    fn default() -> Self {
        Self::from_windows()
    }
}

impl Choice for TimeFormat {
    const ALL: &'static [Self] = &[Self::Hour12, Self::Hour24];
}

impl TimeFormat {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hour12 => "hour_12",
            Self::Hour24 => "hour_24",
        }
    }

    pub fn apply(self) {
        TIME_FORMAT.store(self.index() as u8, Ordering::Relaxed);
    }

    pub fn current() -> Self {
        Self::ALL
            .get(usize::from(TIME_FORMAT.load(Ordering::Relaxed)))
            .copied()
            .unwrap_or_else(Self::from_windows)
    }

    pub fn from_windows() -> Self {
        #[cfg(windows)]
        {
            if let Some(format) = windows_time_format() {
                return format;
            }
        }
        Self::Hour24
    }

    pub fn format_hm(self, at: DateTime<Local>) -> String {
        match self {
            Self::Hour24 => format!("{:02}:{:02}", at.hour(), at.minute()),
            Self::Hour12 => format!(
                "{}:{:02} {}",
                hour12(at.hour()),
                at.minute(),
                meridiem(at.hour())
            ),
        }
    }

    pub fn format_hms(self, at: DateTime<Local>) -> String {
        match self {
            Self::Hour24 => format!("{:02}:{:02}:{:02}", at.hour(), at.minute(), at.second()),
            Self::Hour12 => format!(
                "{}:{:02}:{:02} {}",
                hour12(at.hour()),
                at.minute(),
                at.second(),
                meridiem(at.hour())
            ),
        }
    }

    pub fn format_hour_label(self, at: DateTime<Local>) -> String {
        match self {
            Self::Hour24 => format!("{:02}:00", at.hour()),
            Self::Hour12 => format!("{} {}", hour12(at.hour()), meridiem(at.hour())),
        }
    }

    pub fn format_stacked_hm(self, at: DateTime<Local>) -> String {
        match self {
            Self::Hour24 => format!("{:02}\n{:02}", at.hour(), at.minute()),
            Self::Hour12 => format!("{}\n{:02}", hour12(at.hour()), at.minute()),
        }
    }
}

fn hour12(hour: u32) -> u32 {
    match hour % 12 {
        0 => 12,
        value => value,
    }
}

fn meridiem(hour: u32) -> &'static str {
    if hour < 12 { "AM" } else { "PM" }
}

#[cfg(windows)]
fn windows_time_format() -> Option<TimeFormat> {
    match read_international_value("iTime").as_deref() {
        Some("0") => return Some(TimeFormat::Hour12),
        Some("1") => return Some(TimeFormat::Hour24),
        _ => {}
    }
    let pattern = read_international_value("sTimeFormat")
        .or_else(|| read_international_value("sShortTime"))?;
    if pattern.contains('t') {
        Some(TimeFormat::Hour12)
    } else if pattern.contains('H') {
        Some(TimeFormat::Hour24)
    } else {
        None
    }
}

#[cfg(windows)]
fn read_international_value(name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;
    let key =
        crate::platform::win32::RegKey::open(HKEY_CURRENT_USER, r"Control Panel\International")?;
    Some(key.string(name)?.to_string_lossy().trim().to_string())
}

/// How often one provider instance reads its quotas. Each instance polls on
/// its own cadence so one provider's rate limit never forces the others to
/// slow down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitRefreshInterval {
    Seconds30,
    Minute1,
    Minutes2,
    Minutes5,
    Minutes10,
    Minutes15,
    Minutes30,
    Hour1,
    Hours2,
    Hours5,
}

impl Choice for LimitRefreshInterval {
    const ALL: &'static [Self] = &[
        Self::Seconds30,
        Self::Minute1,
        Self::Minutes2,
        Self::Minutes5,
        Self::Minutes10,
        Self::Minutes15,
        Self::Minutes30,
        Self::Hour1,
        Self::Hours2,
        Self::Hours5,
    ];
}

impl LimitRefreshInterval {
    pub fn default_for(driver: ProviderKind) -> Self {
        let seconds = crate::providers::registry::descriptor(driver).default_refresh_seconds;
        Self::ALL
            .iter()
            .copied()
            .find(|interval| interval.seconds() == seconds)
            .unwrap_or(Self::Minute1)
    }

    pub const fn seconds(self) -> u64 {
        match self {
            Self::Seconds30 => 30,
            Self::Minute1 => 60,
            Self::Minutes2 => 2 * 60,
            Self::Minutes5 => 5 * 60,
            Self::Minutes10 => 10 * 60,
            Self::Minutes15 => 15 * 60,
            Self::Minutes30 => 30 * 60,
            Self::Hour1 => 60 * 60,
            Self::Hours2 => 2 * 60 * 60,
            Self::Hours5 => 5 * 60 * 60,
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Seconds30 => "msg-30-seconds",
            Self::Minute1 => "msg-1-minute",
            Self::Minutes2 => "msg-2-minutes",
            Self::Minutes5 => "msg-5-minutes",
            Self::Minutes10 => "msg-10-minutes",
            Self::Minutes15 => "msg-15-minutes",
            Self::Minutes30 => "msg-30-minutes",
            Self::Hour1 => "msg-1-hour",
            Self::Hours2 => "msg-2-hours",
            Self::Hours5 => "msg-5-hours",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageRefreshInterval {
    Minute1,
    Minutes5,
    Minutes10,
    #[default]
    Minutes15,
    Minutes30,
    Minutes45,
    Minutes60,
}

/// How often the app checks the public Codex forced-reset feed.
///
/// The feed is deliberately slower than provider quota polling: it is backed
/// by a GitHub file that changes only when Tibo announces a reset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResetAnnouncementRefreshInterval {
    Minutes15,
    Minutes30,
    #[default]
    Hour1,
    Hours3,
    Hours6,
    Hours12,
    Daily,
}

impl ResetAnnouncementRefreshInterval {
    pub const fn seconds(self) -> u64 {
        match self {
            Self::Minutes15 => 15 * 60,
            Self::Minutes30 => 30 * 60,
            Self::Hour1 => 60 * 60,
            Self::Hours3 => 3 * 60 * 60,
            Self::Hours6 => 6 * 60 * 60,
            Self::Hours12 => 12 * 60 * 60,
            Self::Daily => 24 * 60 * 60,
        }
    }
}

impl Choice for ResetAnnouncementRefreshInterval {
    const ALL: &'static [Self] = &[
        Self::Minutes15,
        Self::Minutes30,
        Self::Hour1,
        Self::Hours3,
        Self::Hours6,
        Self::Hours12,
        Self::Daily,
    ];
}

/// How long before a banked reset credit expires Minibar spends it on the
/// user's behalf when automatic resets are on for an instance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoResetLead {
    Minutes5,
    #[default]
    Minutes30,
    Hour1,
    Hours3,
    Hours6,
    Hours12,
    Hours24,
}

impl Choice for AutoResetLead {
    const ALL: &'static [Self] = &[
        Self::Minutes5,
        Self::Minutes30,
        Self::Hour1,
        Self::Hours3,
        Self::Hours6,
        Self::Hours12,
        Self::Hours24,
    ];
}

impl AutoResetLead {
    pub const fn minutes(self) -> i64 {
        match self {
            Self::Minutes5 => 5,
            Self::Minutes30 => 30,
            Self::Hour1 => 60,
            Self::Hours3 => 3 * 60,
            Self::Hours6 => 6 * 60,
            Self::Hours12 => 12 * 60,
            Self::Hours24 => 24 * 60,
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Minutes5 => "msg-5-minutes",
            Self::Minutes30 => "msg-30-minutes",
            Self::Hour1 => "msg-1-hour",
            Self::Hours3 => "msg-3-hours",
            Self::Hours6 => "msg-6-hours",
            Self::Hours12 => "msg-12-hours",
            Self::Hours24 => "msg-24-hours",
        }
    }
}

impl UsageRefreshInterval {
    pub const fn seconds(self) -> u64 {
        match self {
            Self::Minute1 => 60,
            Self::Minutes5 => 5 * 60,
            Self::Minutes10 => 10 * 60,
            Self::Minutes15 => 15 * 60,
            Self::Minutes30 => 30 * 60,
            Self::Minutes45 => 45 * 60,
            Self::Minutes60 => 60 * 60,
        }
    }
}

impl Choice for UsageRefreshInterval {
    const ALL: &'static [Self] = &[
        Self::Minute1,
        Self::Minutes5,
        Self::Minutes10,
        Self::Minutes15,
        Self::Minutes30,
        Self::Minutes45,
        Self::Minutes60,
    ];
}

/// When the app backs off to leave CPU, GPU and network to a game.
///
/// While active, provider polls and usage scans run less often, the process
/// runs at a lower priority with EcoQoS, and notifications are held back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameMode {
    Off,
    /// While a game runs: from the moment it is in the foreground until it
    /// exits.
    #[default]
    Automatic,
    Always,
}

impl Choice for GameMode {
    const ALL: &'static [Self] = &[Self::Off, Self::Automatic, Self::Always];
}

impl GameMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => crate::i18n::tr("game-mode-off"),
            Self::Automatic => crate::i18n::tr("game-mode-automatic"),
            Self::Always => crate::i18n::tr("game-mode-always"),
        }
    }
}

/// How provider instances map onto popup tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PopupTabMode {
    /// One tab per instance.
    Separate,
    /// One tab per driver with an account switcher and overview.
    #[default]
    GroupedSwitcher,
    /// One tab per driver with every account stacked.
    GroupedStacked,
}

impl Choice for PopupTabMode {
    const ALL: &'static [Self] = &[Self::Separate, Self::GroupedSwitcher, Self::GroupedStacked];
}

impl PopupTabMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Separate => crate::i18n::tr("separate-tabs"),
            Self::GroupedSwitcher => crate::i18n::tr("grouped-switcher"),
            Self::GroupedStacked => crate::i18n::tr("grouped-all-accounts"),
        }
    }

    pub const fn is_grouped(self) -> bool {
        !matches!(self, Self::Separate)
    }
}

/// OpenCode Go API keys tracked together in one provider instance. Go Teams
/// members have independent limits, so a single instance can query several
/// keys at once. The key material itself lives in the protected secret store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenCodeKeys {
    /// Stable key identities in display order.
    pub key_ids: Vec<String>,
    /// Optional local display names, keyed by the stable identity.
    pub key_names: std::collections::BTreeMap<String, String>,
}

impl Default for OpenCodeKeys {
    fn default() -> Self {
        Self::legacy()
    }
}

impl OpenCodeKeys {
    /// The single key that predates multi-key tracking. Its secret keeps the
    /// original name, so existing installations need no migration.
    pub const LEGACY_KEY_ID: &'static str = "primary";

    /// An account whose only key is the pre-multi-key credential.
    pub fn legacy() -> Self {
        Self {
            key_ids: vec![Self::LEGACY_KEY_ID.into()],
            key_names: Default::default(),
        }
    }

    pub fn new_key_id() -> String {
        new_id("opencode-key")
    }

    /// The user-visible name for a key, when one was chosen.
    pub fn name_of(&self, id: &str) -> Option<&str> {
        self.key_names
            .get(id)
            .map(String::as_str)
            .filter(|name| !name.trim().is_empty())
    }

    /// Drops empty and duplicate identities, keeps the chosen names aligned,
    /// and guarantees one key so the instance always has something to query.
    pub fn normalize(&mut self) -> bool {
        let mut changed = false;
        let mut ids = Vec::with_capacity(self.key_ids.len());
        for id in std::mem::take(&mut self.key_ids) {
            let id = id.trim().to_owned();
            if id.is_empty() || ids.contains(&id) {
                changed = true;
                continue;
            }
            ids.push(id);
        }
        if ids.is_empty() {
            ids.push(Self::LEGACY_KEY_ID.into());
            changed = true;
        }
        self.key_ids = ids;
        let before = self.key_names.clone();
        self.key_names.retain(|id, name| {
            *name = name.trim().to_owned();
            self.key_ids.contains(id) && !name.is_empty()
        });
        changed |= before != self.key_names;
        changed
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenRouterAccount {
    /// Stable non-secret identity used to derive protected secret names.
    pub id: String,
    pub name: String,
    /// Stable identities for the account's API keys. The key material itself
    /// lives in the protected provider secret store.
    pub api_key_ids: Vec<String>,
    /// Optional local display names, keyed by the stable API-key identity.
    pub api_key_names: std::collections::BTreeMap<String, String>,
}

impl Default for OpenRouterAccount {
    fn default() -> Self {
        Self::new("OpenRouter account")
    }
}

impl OpenRouterAccount {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: new_id("openrouter-account"),
            name: name.into(),
            api_key_ids: vec![new_id("openrouter-api")],
            api_key_names: Default::default(),
        }
    }

    /// An account whose secrets are named after a provider instance.
    pub fn with_id(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            ..Self::new(name)
        }
    }

    /// The compatibility account for the pre-multi-account single-key setup.
    pub fn legacy() -> Self {
        Self {
            id: "legacy".into(),
            name: "OpenRouter account".into(),
            api_key_ids: vec!["legacy".into()],
            api_key_names: Default::default(),
        }
    }

    pub fn new_api_key_id() -> String {
        new_id("openrouter-api")
    }

    pub fn normalize(&mut self) -> bool {
        let mut changed = false;
        if self.id.trim().is_empty() {
            self.id = new_id("openrouter-account");
            changed = true;
        }
        if self.name.trim().is_empty() {
            self.name = "OpenRouter account".into();
            changed = true;
        }
        let mut ids = Vec::with_capacity(self.api_key_ids.len());
        for id in std::mem::take(&mut self.api_key_ids) {
            let id = id.trim().to_owned();
            if id.is_empty() || ids.contains(&id) {
                changed = true;
                continue;
            }
            ids.push(id);
        }
        self.api_key_ids = ids;
        let before = self.api_key_names.clone();
        self.api_key_names.retain(|id, name| {
            *name = name.trim().to_owned();
            self.api_key_ids.contains(id) && !name.is_empty()
        });
        changed |= before != self.api_key_names;
        changed
    }
}

fn new_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{timestamp:x}-{sequence:x}")
}

/// Which five-hour session pool an activation operation targets.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivationPool {
    #[default]
    Primary,
    Secondary,
}

/// Which five-hour pool(s) a scheduled activation rule starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivationTarget {
    #[default]
    Primary,
    Secondary,
    Both,
}

impl Choice for ActivationTarget {
    const ALL: &'static [Self] = &[Self::Primary, Self::Secondary, Self::Both];
}

impl ActivationTarget {
    pub const fn is_primary(&self) -> bool {
        matches!(self, Self::Primary)
    }

    pub const fn includes(self, pool: ActivationPool) -> bool {
        matches!(
            (self, pool),
            (Self::Primary, ActivationPool::Primary)
                | (Self::Secondary, ActivationPool::Secondary)
                | (Self::Both, _)
        )
    }
}

/// A weekly local-time rule for starting a provider's 5-hour limit window.
/// Weekdays use Chrono's Monday = 0 convention and `time_minutes` is the
/// number of minutes after local midnight. `weekday` is retained solely to
/// migrate the original one-day schedule shape without dropping a user's rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScheduledActivation {
    pub id: String,
    pub provider_id: String,
    #[serde(default)]
    pub weekday: u8,
    #[serde(default)]
    pub weekdays: Vec<u8>,
    pub time_minutes: u16,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "ActivationTarget::is_primary")]
    pub target: ActivationTarget,
}

impl Default for ScheduledActivation {
    fn default() -> Self {
        Self {
            id: new_scheduled_activation_id(),
            provider_id: ProviderKind::Codex.id().into(),
            weekday: 0,
            weekdays: vec![0],
            time_minutes: 9 * 60,
            enabled: true,
            target: ActivationTarget::Primary,
        }
    }
}

impl ScheduledActivation {
    pub fn new(provider: ProviderId) -> Self {
        Self {
            provider_id: provider.id().into(),
            ..Self::default()
        }
    }

    /// The instance this rule binds to, resolved against published settings.
    pub fn provider(&self) -> Option<ProviderId> {
        ProviderId::lookup(&self.provider_id)
    }

    pub fn targets(&self, provider: ProviderId) -> bool {
        self.provider_id == provider.id()
    }

    pub fn occurs_on(&self, weekday: u8) -> bool {
        self.weekdays.contains(&weekday)
    }

    pub fn normalize(&mut self) -> bool {
        let weekday = self.weekday.min(6);
        let time_minutes = self.time_minutes.min(23 * 60 + 59);
        let mut weekdays = self
            .weekdays
            .iter()
            .copied()
            .filter(|day| *day <= 6)
            .collect::<Vec<_>>();
        weekdays.sort_unstable();
        weekdays.dedup();
        if weekdays.is_empty() {
            weekdays.push(weekday);
        }
        let mut changed = weekday != self.weekday
            || time_minutes != self.time_minutes
            || weekdays != self.weekdays;
        self.weekday = weekday;
        self.weekdays = weekdays;
        self.time_minutes = time_minutes;
        if self.id.trim().is_empty() {
            self.id = new_scheduled_activation_id();
            changed = true;
        }
        changed
    }
}

/// A weekly local-time period during which automatic activation is skipped for
/// one provider. Explicit scheduled activations remain independent of pauses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoActivationPause {
    pub id: String,
    pub provider_id: String,
    pub weekdays: Vec<u8>,
    pub start_time_minutes: u16,
    pub end_time_minutes: u16,
    pub enabled: bool,
}

impl Default for AutoActivationPause {
    fn default() -> Self {
        Self {
            id: new_auto_activation_pause_id(),
            provider_id: ProviderKind::Codex.id().into(),
            // Weekend pauses are the useful default for a newly added rule.
            weekdays: vec![5, 6],
            start_time_minutes: 0,
            end_time_minutes: 23 * 60 + 59,
            enabled: true,
        }
    }
}

impl AutoActivationPause {
    pub fn new(provider: ProviderId) -> Self {
        Self {
            provider_id: provider.id().into(),
            ..Self::default()
        }
    }

    /// The instance this pause binds to, resolved against published settings.
    pub fn provider(&self) -> Option<ProviderId> {
        ProviderId::lookup(&self.provider_id)
    }

    pub fn targets(&self, provider: ProviderId) -> bool {
        self.provider_id == provider.id()
    }

    pub fn occurs_on(&self, weekday: u8) -> bool {
        self.weekdays.contains(&weekday)
    }

    pub fn normalize(&mut self) -> bool {
        let start_time_minutes = self.start_time_minutes.min(23 * 60 + 59);
        let end_time_minutes = self.end_time_minutes.min(23 * 60 + 59);
        let mut weekdays = self
            .weekdays
            .iter()
            .copied()
            .filter(|day| *day <= 6)
            .collect::<Vec<_>>();
        weekdays.sort_unstable();
        weekdays.dedup();
        if weekdays.is_empty() {
            weekdays.push(0);
        }
        let mut changed = start_time_minutes != self.start_time_minutes
            || end_time_minutes != self.end_time_minutes
            || weekdays != self.weekdays;
        self.start_time_minutes = start_time_minutes;
        self.end_time_minutes = end_time_minutes;
        self.weekdays = weekdays;
        if self.id.trim().is_empty() {
            self.id = new_auto_activation_pause_id();
            changed = true;
        }
        changed
    }
}

fn new_auto_activation_pause_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("auto-pause-{timestamp:x}-{sequence:x}")
}

fn new_scheduled_activation_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("schedule-{timestamp:x}-{sequence:x}")
}

/// Per-surface visibility for one popup card/brick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct PopupSurfaceVisibility {
    pub all_tab: bool,
    pub provider_tab: bool,
}

impl PopupSurfaceVisibility {
    pub const fn both(on: bool) -> Self {
        Self {
            all_tab: on,
            provider_tab: on,
        }
    }

    pub const fn split(all_tab: bool, provider_tab: bool) -> Self {
        Self {
            all_tab,
            provider_tab,
        }
    }
}

/// Independent Home-tab vs provider-tab visibility for popup cards.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct PopupVisibility {
    /// Driver-wide defaults, keyed by brick id. An instance without its own
    /// entry for a brick inherits it from here.
    pub bricks: BTreeMap<String, PopupSurfaceVisibility>,
    /// Per-instance choices, keyed by instance id and then brick id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub instances: BTreeMap<String, BTreeMap<String, PopupSurfaceVisibility>>,
    /// Per-group choices, keyed by `HomeWidgetId::group(driver, group_name).id()`
    /// and then brick id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<String, BTreeMap<String, PopupSurfaceVisibility>>,
}

impl PopupVisibility {
    pub fn default_brick_visibility(brick_id: &str) -> PopupSurfaceVisibility {
        let hidden = crate::providers::registry::provider_for_metric(brick_id)
            .and_then(|provider| crate::providers::registry::metric(provider, brick_id))
            .is_some_and(|metric| !metric.visible_by_default);
        if hidden {
            PopupSurfaceVisibility::both(false)
        } else if brick_id.ends_with(".usage") || brick_id.ends_with(".quota-history") {
            PopupSurfaceVisibility::split(false, true)
        } else {
            PopupSurfaceVisibility::both(true)
        }
    }

    pub fn build_defaults() -> Self {
        let mut bricks = BTreeMap::new();
        for provider in ProviderKind::ALL {
            for brick_id in crate::providers::registry::catalog_brick_ids(provider) {
                bricks.insert(brick_id.clone(), Self::default_brick_visibility(&brick_id));
            }
        }
        Self {
            bricks,
            instances: BTreeMap::new(),
            groups: BTreeMap::new(),
        }
    }

    pub fn visibility_for(&self, brick_id: &str) -> PopupSurfaceVisibility {
        self.bricks
            .get(brick_id)
            .copied()
            .unwrap_or_else(|| Self::default_brick_visibility(brick_id))
    }

    /// Visibility of a brick for one instance, falling back to the driver default.
    pub fn instance_visibility_for(
        &self,
        instance_id: &str,
        brick_id: &str,
    ) -> PopupSurfaceVisibility {
        self.instances
            .get(instance_id)
            .and_then(|bricks| bricks.get(brick_id))
            .copied()
            .unwrap_or_else(|| self.visibility_for(brick_id))
    }

    pub fn set_instance_brick(
        &mut self,
        instance_id: impl Into<String>,
        brick_id: impl Into<String>,
        all_tab: bool,
        provider_tab: bool,
    ) {
        self.instances
            .entry(instance_id.into())
            .or_default()
            .insert(
                brick_id.into(),
                PopupSurfaceVisibility {
                    all_tab,
                    provider_tab,
                },
            );
    }

    pub fn group_catalog_brick_ids(provider: ProviderKind) -> Vec<String> {
        let descriptor = crate::providers::registry::descriptor(provider);
        let mut ids = descriptor
            .metrics
            .iter()
            .map(|metric| metric.id.to_string())
            .collect::<Vec<_>>();
        if crate::quota::history::supported(provider) {
            ids.push(crate::providers::registry::history_brick_id(provider));
        }
        if descriptor.usage_stats.is_supported() {
            ids.push(crate::providers::registry::usage_brick_id(provider));
        }
        ids
    }

    /// Visibility of a brick for one shared/named group, falling back to the driver default.
    pub fn group_visibility_for(&self, group_key: &str, brick_id: &str) -> PopupSurfaceVisibility {
        self.groups
            .get(group_key)
            .and_then(|bricks| bricks.get(brick_id))
            .copied()
            .unwrap_or_else(|| self.visibility_for(brick_id))
    }

    pub fn set_group_brick(
        &mut self,
        group_key: impl Into<String>,
        brick_id: impl Into<String>,
        all_tab: bool,
        provider_tab: bool,
    ) {
        self.groups.entry(group_key.into()).or_default().insert(
            brick_id.into(),
            PopupSurfaceVisibility {
                all_tab,
                provider_tab,
            },
        );
    }

    pub fn is_visible_for_group(
        &self,
        group_key: &str,
        brick_id: &str,
        surface: PopupSurface,
        show_provider_tabs: bool,
    ) -> bool {
        Self::surface_visible(
            self.group_visibility_for(group_key, brick_id),
            surface,
            show_provider_tabs,
        )
    }

    /// Whether any of a group's cards is shown on Home at all.
    pub fn group_visible_on_home(
        &self,
        group_key: &str,
        provider: ProviderKind,
        include_usage: bool,
    ) -> bool {
        let usage_id = crate::providers::registry::usage_brick_id(provider);
        let additional_prefix = format!(
            "{}.additional.",
            crate::providers::registry::descriptor(provider).id
        );
        Self::group_catalog_brick_ids(provider)
            .iter()
            .map(String::as_str)
            .chain(
                self.bricks
                    .keys()
                    .chain(
                        self.groups
                            .get(group_key)
                            .into_iter()
                            .flat_map(|m| m.keys()),
                    )
                    .map(String::as_str)
                    .filter(|id| id.starts_with(&additional_prefix)),
            )
            .filter(|brick_id| include_usage || *brick_id != usage_id)
            .any(|brick_id| self.group_visibility_for(group_key, brick_id).all_tab)
    }

    pub fn is_visible(
        &self,
        brick_id: &str,
        surface: PopupSurface,
        show_provider_tabs: bool,
    ) -> bool {
        Self::surface_visible(self.visibility_for(brick_id), surface, show_provider_tabs)
    }

    pub fn is_visible_for_instance(
        &self,
        instance_id: &str,
        brick_id: &str,
        surface: PopupSurface,
        show_provider_tabs: bool,
    ) -> bool {
        Self::surface_visible(
            self.instance_visibility_for(instance_id, brick_id),
            surface,
            show_provider_tabs,
        )
    }

    fn surface_visible(
        visibility: PopupSurfaceVisibility,
        surface: PopupSurface,
        show_provider_tabs: bool,
    ) -> bool {
        if show_provider_tabs {
            match surface {
                PopupSurface::HomeTab => visibility.all_tab,
                PopupSurface::ProviderTab => visibility.provider_tab,
            }
        } else {
            visibility.all_tab || visibility.provider_tab
        }
    }

    pub fn absorb_discovered_bricks(
        &mut self,
        limits: &crate::quota::limits::ProviderLimits,
    ) -> bool {
        let mut changed = false;
        for (provider, snapshot) in limits.iter() {
            for (brick_id, _) in crate::providers::registry::discovered_additional_brick_labels(
                provider.kind(),
                snapshot,
            ) {
                if self.bricks.contains_key(&brick_id) {
                    continue;
                }
                self.set_brick(brick_id, true, true);
                changed = true;
            }
        }
        changed
    }

    /// Whether any of a driver's cards is shown on Home at all.
    pub fn driver_visible_on_home(&self, provider: ProviderKind) -> bool {
        let prefix = format!("{}.", crate::providers::registry::descriptor(provider).id);
        crate::providers::registry::catalog_brick_ids(provider)
            .iter()
            .chain(self.bricks.keys().filter(|id| id.starts_with(&prefix)))
            .any(|brick_id| self.visibility_for(brick_id).all_tab)
    }

    /// Whether any of an instance's cards is shown on Home at all.
    pub fn instance_visible_on_home(&self, instance_id: &str, provider: ProviderKind) -> bool {
        let prefix = format!("{}.", crate::providers::registry::descriptor(provider).id);
        crate::providers::registry::catalog_brick_ids(provider)
            .iter()
            .chain(self.bricks.keys().filter(|id| id.starts_with(&prefix)))
            .any(|brick_id| self.instance_visibility_for(instance_id, brick_id).all_tab)
    }

    /// Drops the choices of instances that no longer exist.
    pub fn retain_instances(&mut self, instance_ids: &[&str]) -> bool {
        let before = self.instances.len();
        self.instances
            .retain(|id, bricks| instance_ids.contains(&id.as_str()) && !bricks.is_empty());
        self.instances.len() != before
    }

    pub fn set_brick(&mut self, brick_id: impl Into<String>, all_tab: bool, provider_tab: bool) {
        self.bricks.insert(
            brick_id.into(),
            PopupSurfaceVisibility {
                all_tab,
                provider_tab,
            },
        );
    }

    /// Ensures every known brick exists and drops stale ids.
    pub fn normalize(&mut self) -> bool {
        let mut changed = false;
        for provider in ProviderKind::ALL {
            for brick_id in crate::providers::registry::catalog_brick_ids(provider) {
                if !self.bricks.contains_key(&brick_id) {
                    self.bricks
                        .insert(brick_id.clone(), Self::default_brick_visibility(&brick_id));
                    changed = true;
                }
            }
        }
        let known: std::collections::HashSet<String> = ProviderKind::ALL
            .into_iter()
            .flat_map(crate::providers::registry::catalog_brick_ids)
            .collect();
        let stale: Vec<String> = self
            .bricks
            .keys()
            .filter(|id| {
                !known.contains(id.as_str())
                    && !ProviderKind::ALL.iter().any(|provider| {
                        id.starts_with(&format!(
                            "{}.",
                            crate::providers::registry::descriptor(*provider).id
                        ))
                    })
            })
            .cloned()
            .collect();
        for id in stale {
            self.bricks.remove(&id);
            changed = true;
        }
        let before_groups = self.groups.len();
        self.groups.retain(|key, bricks| {
            !bricks.is_empty() && HomeWidgetId(key.clone()).parse_group().is_some()
        });
        changed |= self.groups.len() != before_groups;
        changed
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum PopupSurface {
    HomeTab,
    ProviderTab,
}

/// A separately reorderable Home block: Usage Stats or one provider instance.
#[derive(Clone, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HomeWidgetId(pub String);

impl HomeWidgetId {
    pub const TOTAL_SPEND: &'static str = "total_spend";

    pub fn total_spend() -> Self {
        Self(Self::TOTAL_SPEND.into())
    }

    pub fn provider(provider: ProviderId) -> Self {
        Self(provider.id().into())
    }

    pub fn group(driver: ProviderKind, group_name: Option<&str>) -> Self {
        match group_name.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => Self(format!("group:{}:{name}", driver.id())),
            None => Self(format!("group:{}", driver.id())),
        }
    }

    pub fn parse_group(&self) -> Option<(ProviderKind, Option<&str>)> {
        let rest = self.0.strip_prefix("group:")?;
        let (driver_id, name) = match rest.split_once(':') {
            Some((driver_id, name)) if !name.is_empty() => (driver_id, Some(name)),
            Some((driver_id, _)) => (driver_id, None),
            None => (rest, None),
        };
        let driver = ProviderKind::ALL
            .into_iter()
            .find(|kind| kind.id() == driver_id)?;
        Some((driver, name))
    }

    pub fn is_total_spend(&self) -> bool {
        self.0 == Self::TOTAL_SPEND
    }

    pub fn id(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraySource {
    Combined,
    Primary,
    Secondary,
    PrimaryReset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayPresentation {
    StackedNumbers,
    StackedBars,
    NestedRings,
    Number,
    Bar,
    Ring,
    ResetTime,
    ResetCountdown,
}

/// The picker offers the stacked designs; the single-indicator variants are
/// the same designs.
impl Choice for TrayPresentation {
    const ALL: &'static [Self] = &[
        Self::StackedNumbers,
        Self::StackedBars,
        Self::NestedRings,
        Self::ResetTime,
        Self::ResetCountdown,
    ];

    fn index(self) -> usize {
        let canonical = self.canonical_percentage();
        Self::ALL
            .iter()
            .position(|choice| *choice == canonical)
            .unwrap_or_default()
    }
}

impl TrayPresentation {
    pub const fn is_percentage(self) -> bool {
        matches!(
            self,
            Self::StackedNumbers
                | Self::StackedBars
                | Self::NestedRings
                | Self::Number
                | Self::Bar
                | Self::Ring
        )
    }

    pub const fn canonical_percentage(self) -> Self {
        match self {
            Self::StackedNumbers | Self::Number => Self::StackedNumbers,
            Self::StackedBars | Self::Bar => Self::StackedBars,
            Self::NestedRings | Self::Ring => Self::NestedRings,
            other => other,
        }
    }

    pub const fn is_reset_clock(self) -> bool {
        matches!(self, Self::ResetTime | Self::ResetCountdown)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TotalSpendPresentation {
    #[default]
    #[serde(alias = "list")]
    Donut,
    #[serde(alias = "grouped")]
    ProgressBar,
}

impl Choice for TotalSpendPresentation {
    const ALL: &'static [Self] = &[Self::Donut, Self::ProgressBar];
}

/// How a Home provider widget lays out its quota windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeCardLayout {
    /// The ordinary compact quota cards with the progress filling the card.
    #[default]
    Cards,
    /// One line per window with a thin bar along the card's bottom edge.
    Lines,
    /// Ring gauges, two per row.
    Rings,
    /// Compact tiles, two per row, with the progress filling the background.
    Tiles,
    /// Cards with a header, a thin bar and a footer.
    Classic,
}

impl Choice for HomeCardLayout {
    const ALL: &'static [Self] = &[
        Self::Cards,
        Self::Lines,
        Self::Rings,
        Self::Tiles,
        Self::Classic,
    ];
}

/// Time range for the Usage Stats card on the popup Home tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TotalSpendPeriod {
    Today,
    Yesterday,
    #[default]
    ThirtyDays,
}

impl TotalSpendPeriod {
    pub fn label(self) -> &'static str {
        match self {
            Self::Today => crate::i18n::tr("today"),
            Self::Yesterday => crate::i18n::tr("yesterday"),
            Self::ThirtyDays => crate::i18n::tr("range-30d"),
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Yesterday => "yesterday",
            Self::ThirtyDays => "30-days",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitValue {
    #[default]
    Remaining,
    Used,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayWidgetKind {
    #[default]
    Limits,
    AppIcon,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayColorMode {
    #[default]
    Status,
    Fixed,
    Provider,
    Accent,
    Monochrome,
}

impl Choice for TrayColorMode {
    const ALL: &'static [Self] = &[
        Self::Status,
        Self::Fixed,
        Self::Provider,
        Self::Accent,
        Self::Monochrome,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayFixedColor {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Default for TrayFixedColor {
    fn default() -> Self {
        Self {
            red: 0,
            green: 120,
            blue: 212,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayIndicator {
    /// Provider instance id.
    #[serde(rename = "provider")]
    pub provider_id: String,
    /// One tracked OpenCode Go key, when this indicator reads a single key
    /// instead of the instance's aggregate lanes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_id: Option<String>,
    /// Account group targeted by this indicator (`""` = the driver's default
    /// shared group, non-empty = a named group). When set, this indicator
    /// aggregates the group's enabled accounts instead of one instance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_group: Option<(ProviderKind, String)>,
    pub metric_id: String,
    #[serde(default)]
    pub limit_value: LimitValue,
    #[serde(default)]
    pub color_mode: TrayColorMode,
    #[serde(default)]
    pub fixed_color: TrayFixedColor,
}

impl TrayIndicator {
    pub fn new(provider: ProviderId, metric_id: impl Into<String>) -> Self {
        Self {
            provider_id: provider.id().into(),
            key_id: None,
            account_group: None,
            metric_id: metric_id.into(),
            limit_value: LimitValue::Remaining,
            color_mode: TrayColorMode::Status,
            fixed_color: TrayFixedColor::default(),
        }
    }

    /// An indicator bound to one tracked key of an OpenCode Go instance.
    pub fn for_key(
        provider: ProviderId,
        key_id: impl Into<String>,
        metric_id: impl Into<String>,
    ) -> Self {
        Self {
            key_id: Some(key_id.into()),
            ..Self::new(provider, metric_id)
        }
    }

    /// An indicator bound to an account group of a driver (`""` = Shared default).
    pub fn for_group(
        driver: ProviderKind,
        group: impl Into<String>,
        metric_id: impl Into<String>,
    ) -> Self {
        Self {
            provider_id: driver.id().into(),
            key_id: None,
            account_group: Some((driver, group.into())),
            metric_id: metric_id.into(),
            limit_value: LimitValue::Remaining,
            color_mode: TrayColorMode::Status,
            fixed_color: TrayFixedColor::default(),
        }
    }

    /// The instance this indicator reads, resolved against the published
    /// settings.
    pub fn provider(&self) -> Option<ProviderId> {
        ProviderId::lookup(&self.provider_id)
    }

    /// Driver of this indicator's group or instance.
    pub fn provider_kind(&self) -> Option<ProviderKind> {
        self.account_group
            .as_ref()
            .map(|(driver, _)| *driver)
            .or_else(|| self.provider().map(ProviderId::kind))
    }

    /// Account group targeted by this indicator (`""` = default shared group).
    pub fn group(&self) -> Option<(ProviderKind, &str)> {
        self.account_group
            .as_ref()
            .map(|(driver, name)| (*driver, name.as_str()))
    }

    /// Whether a published account belongs to this indicator's group.
    pub fn includes_account(&self, provider: ProviderId) -> bool {
        let Some((driver, name)) = self.group() else {
            return false;
        };
        provider.kind() == driver
            && if name.is_empty() {
                !provider.is_standalone() && provider.account_group().is_none()
            } else {
                provider.account_group().as_deref() == Some(name)
            }
    }

    /// Whether a configured instance belongs to this indicator's group.
    pub fn includes_instance(&self, instance: &ProviderInstance) -> bool {
        let Some((driver, name)) = self.group() else {
            return false;
        };
        instance.driver == driver
            && if name.is_empty() {
                !instance.is_standalone() && instance.group_name().is_none()
            } else {
                instance.group_name() == Some(name)
            }
    }

    /// Whether at least one enabled instance satisfies this indicator.
    pub fn is_visible_for(&self, instances: &[ProviderInstance]) -> bool {
        if self.account_group.is_some() {
            instances
                .iter()
                .any(|instance| instance.enabled && self.includes_instance(instance))
        } else {
            instances
                .iter()
                .any(|instance| instance.enabled && instance.id == self.provider_id)
        }
    }
}

fn new_tray_widget_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("tray-{timestamp:x}-{sequence:x}")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayWidget {
    #[serde(default = "new_tray_widget_id")]
    pub id: String,
    #[serde(default)]
    pub kind: TrayWidgetKind,
    #[serde(default)]
    pub indicators: Vec<TrayIndicator>,
    #[serde(default = "default_tray_presentation")]
    pub presentation: TrayPresentation,
}

fn default_tray_presentation() -> TrayPresentation {
    TrayPresentation::StackedNumbers
}

impl TrayWidget {
    pub fn default_user_widget() -> Self {
        Self::for_provider(ProviderId::primary(ProviderKind::Codex))
    }

    pub fn for_provider(provider: ProviderId) -> Self {
        let descriptor = crate::providers::registry::descriptor(provider.kind());
        if descriptor.default_tray_metrics.is_empty() {
            return Self::app_icon();
        }
        Self {
            id: new_tray_widget_id(),
            kind: TrayWidgetKind::Limits,
            indicators: descriptor
                .default_tray_metrics
                .iter()
                .take(3)
                .map(|metric| TrayIndicator::new(provider, *metric))
                .collect(),
            presentation: TrayPresentation::StackedNumbers,
        }
    }

    pub fn custom_for_provider(provider: ProviderId) -> Self {
        let descriptor = crate::providers::registry::descriptor(provider.kind());
        if descriptor.default_tray_metrics.is_empty() {
            return Self::app_icon();
        }
        let metric = descriptor
            .default_tray_metrics
            .first()
            .copied()
            .or_else(|| descriptor.metrics.first().map(|metric| metric.id))
            .unwrap_or("unknown");
        Self {
            id: new_tray_widget_id(),
            kind: TrayWidgetKind::Limits,
            indicators: vec![TrayIndicator::new(provider, metric)],
            presentation: TrayPresentation::StackedNumbers,
        }
    }

    pub fn app_icon() -> Self {
        Self {
            id: new_tray_widget_id(),
            kind: TrayWidgetKind::AppIcon,
            indicators: Vec::new(),
            presentation: TrayPresentation::StackedNumbers,
        }
    }

    pub fn duplicate_with_new_id(&self) -> Self {
        let mut copy = self.clone();
        copy.id = new_tray_widget_id();
        copy
    }

    pub fn is_app_icon(&self) -> bool {
        self.kind == TrayWidgetKind::AppIcon
    }

    pub fn is_visible_for(&self, instances: &[ProviderInstance]) -> bool {
        self.is_app_icon()
            || self.indicators.iter().any(|indicator| {
                instances
                    .iter()
                    .any(|instance| instance.enabled && instance.id == indicator.provider_id)
            })
    }

    pub fn normalize(&mut self) -> bool {
        let mut changed = false;
        if self.id.is_empty() {
            self.id = new_tray_widget_id();
            changed = true;
        }
        if self.kind == TrayWidgetKind::AppIcon {
            if !self.indicators.is_empty() {
                self.indicators.clear();
                changed = true;
            }
            return changed;
        }
        if self.indicators.len() > 3 {
            self.indicators.truncate(3);
            changed = true;
        }
        if self.presentation.is_reset_clock() && self.indicators.len() > 1 {
            self.indicators.truncate(1);
            changed = true;
        }
        changed
    }
}

/// Visual design of one taskbar widget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskbarWidgetStyle {
    /// Provider mark beside two lines of text, like the Windows weather
    /// button. Also reads the retired text-only `compact` design, which is
    /// a Glance without the mark.
    #[default]
    #[serde(alias = "compact")]
    Glance,
    /// A progress ring per indicator with its value beside it.
    Rings,
    /// Thin progress bars stacked beside the provider mark.
    Bars,
    /// Concentric rings, one per indicator, with optional values beside.
    Nested,
    /// A ring per indicator with its value inside.
    Dials,
    /// Vertical level columns, like a battery gauge.
    Meters,
}

/// Picker order: text designs first, then by graphic.
impl Choice for TaskbarWidgetStyle {
    const ALL: &'static [Self] = &[
        Self::Glance,
        Self::Rings,
        Self::Nested,
        Self::Dials,
        Self::Bars,
        Self::Meters,
    ];
}

impl TaskbarWidgetStyle {
    /// How many indicators fit the taskbar height in this design.
    pub const fn max_indicators(self) -> usize {
        match self {
            Self::Glance => 2,
            Self::Rings | Self::Bars | Self::Nested | Self::Dials | Self::Meters => 3,
        }
    }

    /// Draws progress graphics, which can carry a pace marker.
    pub const fn has_graphic(self) -> bool {
        !matches!(self, Self::Glance)
    }

    /// Writes indicator names next to values.
    pub const fn has_labels(self) -> bool {
        !matches!(self, Self::Dials)
    }

    /// Writes reset times; dials have no room for them.
    pub const fn has_reset(self) -> bool {
        self.has_labels()
    }
}

/// How a taskbar widget tells when its quotas reset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskbarResetDisplay {
    /// Not shown on the widget; the hover card still has it.
    Off,
    /// Time left: `2h 13m`.
    #[default]
    Countdown,
    /// Wall-clock time: `18:40`, with the weekday once it is not today.
    Clock,
}

impl Choice for TaskbarResetDisplay {
    const ALL: &'static [Self] = &[Self::Off, Self::Countdown, Self::Clock];
}

/// The popup page a taskbar widget click opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskbarClick {
    /// Home when it shows the widget's instance, otherwise its tab.
    #[default]
    Nearest,
    /// The instance's tab.
    Tab,
    /// Home.
    Home,
}

impl Choice for TaskbarClick {
    const ALL: &'static [Self] = &[Self::Nearest, Self::Tab, Self::Home];
}

/// Where the widget strip sits on the taskbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskbarAlignment {
    /// Immediately left of the notification area.
    #[default]
    Tray,
    /// At the taskbar's leading edge, where the Windows widgets button lives.
    Start,
}

fn new_taskbar_widget_id() -> String {
    new_tray_widget_id().replacen("tray-", "taskbar-", 1)
}

fn default_true() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskbarWidget {
    #[serde(default = "new_taskbar_widget_id")]
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub style: TaskbarWidgetStyle,
    #[serde(default)]
    pub indicators: Vec<TrayIndicator>,
    /// Draws the provider mark of the first indicator.
    #[serde(default = "default_true")]
    pub show_icon: bool,
    /// Writes short indicator names (`5h`, `7d`) beside values.
    #[serde(default = "default_true")]
    pub show_labels: bool,
    /// Writes the quota percentages.
    #[serde(default = "default_true")]
    pub show_values: bool,
    /// Writes how many accounts in a combined or grouped quota still have
    /// quota left (`2/3`).
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub show_account_count: bool,
    /// Writes when each quota resets.
    #[serde(default)]
    pub reset: TaskbarResetDisplay,
    /// Marks where an even burn would be on rings, bars and meters.
    #[serde(default = "default_true")]
    pub show_pace: bool,
    /// Shows the signed deviation from an even burn beside the quota.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub show_pace_percentage: bool,
    /// Draw a status-colored separator before the signed pace percentage.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub color_pace: bool,
    /// Use a plus sign for reserve instead of deficit. Only affects the text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pace_reserve_positive: bool,
    /// Combines every enabled account of the first indicator's provider:
    /// each quota shows the average left and how many accounts have some.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all_accounts: bool,
    /// Explicit group source, scoped to the driver even if indicators change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_group: Option<(ProviderKind, String)>,
}

impl TaskbarWidget {
    /// The provider preset: its first default tray metrics as a Glance.
    pub fn for_provider(provider: ProviderId) -> Self {
        let descriptor = crate::providers::registry::descriptor(provider.kind());
        let style = TaskbarWidgetStyle::Glance;
        Self {
            id: new_taskbar_widget_id(),
            enabled: true,
            style,
            indicators: descriptor
                .default_tray_metrics
                .iter()
                .take(style.max_indicators())
                .map(|metric| TrayIndicator::new(provider, *metric))
                .collect(),
            show_icon: true,
            show_labels: true,
            show_values: true,
            show_account_count: true,
            reset: TaskbarResetDisplay::Countdown,
            show_pace: true,
            show_pace_percentage: false,
            color_pace: true,
            pace_reserve_positive: false,
            all_accounts: false,
            account_group: None,
        }
    }

    pub fn duplicate_with_new_id(&self) -> Self {
        let mut copy = self.clone();
        copy.id = new_taskbar_widget_id();
        copy
    }

    /// Whether every indicator reads the same provider, so the widget can
    /// combine that provider's accounts.
    pub fn single_provider(&self) -> bool {
        let mut kinds = self
            .indicators
            .iter()
            .filter_map(TrayIndicator::provider_kind);
        kinds
            .next()
            .is_some_and(|first| kinds.all(|kind| kind == first))
    }

    /// Whether the widget combines accounts of its provider (default shared
    /// group, named group, or legacy all-accounts mode).
    pub fn combines_accounts(&self) -> bool {
        (self.all_accounts || self.uses_group()) && self.single_provider()
    }

    /// Whether the widget targets the driver's default shared group (excluding
    /// standalone and named-group accounts).
    pub fn uses_default_group(&self) -> bool {
        self.account_group.as_ref().is_some_and(|(driver, name)| {
            name.is_empty()
                && self.provider().is_some_and(|p| p.kind() == *driver)
                && self.single_provider()
        })
    }

    /// Whether the widget targets either the default shared group or a named group.
    pub fn uses_group(&self) -> bool {
        self.group_name().is_some() || self.uses_default_group()
    }

    pub fn group_name(&self) -> Option<&str> {
        let (driver, name) = self.account_group.as_ref()?;
        (!name.is_empty() && *driver == self.provider()?.kind() && self.single_provider())
            .then_some(name.as_str())
    }

    pub fn includes_account(&self, provider: ProviderId) -> bool {
        if !self
            .provider()
            .is_some_and(|first| first.kind() == provider.kind())
        {
            return false;
        }
        if self.uses_default_group() {
            !provider.is_standalone() && provider.account_group().is_none()
        } else if let Some(name) = self.group_name() {
            provider.account_group().as_deref() == Some(name)
        } else {
            true
        }
    }

    /// Dials have no space beside the value and combined accounts reset separately.
    pub(crate) fn supports_pace_percentage(&self) -> bool {
        self.style != TaskbarWidgetStyle::Dials
            && !self.combines_accounts()
            && self
                .indicators
                .iter()
                .take(self.style.max_indicators())
                .filter(|indicator| indicator.account_group.is_none())
                .filter_map(TrayIndicator::provider)
                .any(|provider| provider.kind() != ProviderKind::OpenCodeGo)
    }

    /// Whether this widget can show how many accounts in a combined or grouped
    /// quota still have quota left (`2/3`). Dials have no room for it.
    pub(crate) fn supports_account_count(&self) -> bool {
        self.style.has_reset()
            && (self.combines_accounts()
                || self
                    .indicators
                    .iter()
                    .take(self.style.max_indicators())
                    .any(|indicator| indicator.account_group.is_some()))
    }

    /// The instance a click opens: the first indicator's.
    pub fn provider(&self) -> Option<ProviderId> {
        self.indicators.iter().find_map(TrayIndicator::provider)
    }

    pub fn is_visible_for(&self, instances: &[ProviderInstance]) -> bool {
        if !self.enabled {
            return false;
        }
        if self.combines_accounts() {
            let kind = self.provider().map(ProviderId::kind);
            return instances.iter().any(|instance| {
                instance.enabled
                    && Some(instance.driver) == kind
                    && if self.uses_default_group() {
                        !instance.is_standalone() && instance.group_name().is_none()
                    } else if let Some(name) = self.group_name() {
                        instance.group_name() == Some(name)
                    } else {
                        true
                    }
            });
        }
        self.indicators
            .iter()
            .any(|indicator| indicator.is_visible_for(instances))
    }

    pub fn normalize(&mut self) -> bool {
        let mut changed = false;
        if self.id.is_empty() {
            self.id = new_taskbar_widget_id();
            changed = true;
        }
        let max = self.style.max_indicators();
        if self.indicators.len() > max {
            self.indicators.truncate(max);
            changed = true;
        }
        changed
    }
}

/// Bands the PowerToys Command Palette extension offers to its Dock.
///
/// Widgets reuse the taskbar widget model, but the Dock draws them itself as
/// an icon with a title and subtitle, so every widget is a text Glance.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommandPaletteSettings {
    pub widgets: Vec<TaskbarWidget>,
}

impl CommandPaletteSettings {
    pub fn normalize(&mut self) -> bool {
        let mut changed = false;
        let mut ids = std::collections::HashSet::new();
        for widget in &mut self.widgets {
            if widget.style != TaskbarWidgetStyle::Glance {
                widget.style = TaskbarWidgetStyle::Glance;
                changed = true;
            }
            changed |= widget.normalize();
            if !ids.insert(widget.id.clone()) {
                widget.id = new_dock_widget_id();
                ids.insert(widget.id.clone());
                changed = true;
            }
        }
        changed
    }
}

fn new_dock_widget_id() -> String {
    new_tray_widget_id().replacen("tray-", "dock-", 1)
}

impl TaskbarWidget {
    /// The provider preset for a Dock band.
    pub fn dock_for_provider(provider: ProviderId) -> Self {
        Self {
            id: new_dock_widget_id(),
            ..Self::for_provider(provider)
        }
    }

    pub fn dock_duplicate_with_new_id(&self) -> Self {
        let mut copy = self.clone();
        copy.id = new_dock_widget_id();
        copy
    }
}

/// Live widgets drawn inside the Windows taskbar.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskbarSettings {
    /// Per-instance overrides for the hover flyout only.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub hover_cards: BTreeMap<String, BTreeMap<String, bool>>,
    pub enabled: bool,
    pub alignment: TaskbarAlignment,
    /// Shows one widget at a time; the scroll wheel over it switches.
    pub cycle: bool,
    /// The popup page a click opens.
    pub click: TaskbarClick,
    pub widgets: Vec<TaskbarWidget>,
}

impl TaskbarSettings {
    pub fn shows_card(&self, provider: ProviderId, brick: &str) -> bool {
        use crate::providers::registry;
        self.hover_cards
            .get(provider.id())
            .and_then(|cards| cards.get(brick))
            .copied()
            .unwrap_or_else(|| {
                registry::metric(provider.kind(), brick).is_some()
                    || brick.contains(".additional.")
                    || brick == registry::usage_brick_id(provider.kind())
            })
    }

    pub fn normalize(&mut self) -> bool {
        let mut changed = false;
        let mut ids = std::collections::HashSet::new();
        for widget in &mut self.widgets {
            changed |= widget.normalize();
            if !ids.insert(widget.id.clone()) {
                widget.id = new_taskbar_widget_id();
                ids.insert(widget.id.clone());
                changed = true;
            }
        }
        changed
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationSettings {
    pub activation_success: bool,
    pub activation_failure: bool,
    pub codex_unavailable: bool,
    pub approaching_reset: bool,
    /// Notify when the provider API reports that a rate-limit window reset
    /// (`resets_at` changes). This is never driven by the public reset feed.
    pub limits_changed: bool,
    /// Notify when remaining session usage drops to [`Self::low_usage_threshold_percent`].
    pub low_usage_enabled: bool,
    /// Remaining session-percent threshold for low-usage notifications (1–99).
    pub low_usage_threshold_percent: u8,
    /// Notify when remaining weekly usage drops to
    /// [`Self::weekly_low_usage_threshold_percent`].
    pub weekly_low_usage_enabled: bool,
    /// Remaining weekly-percent threshold for low-usage notifications (1–99).
    pub weekly_low_usage_threshold_percent: u8,
    /// Toast when a newer application release is discovered.
    pub update_available: bool,
    /// Read the public GitHub feed containing announced Codex forced resets.
    pub forced_reset_feed_enabled: bool,
    /// Notify when new forced-reset information arrives. This is
    /// not the API-driven notification that confirms an actual reset.
    pub forced_reset_notifications: bool,
    /// Poll the public status pages of enabled providers for incidents.
    pub provider_status_enabled: bool,
    /// Notify when a status page reports a new incident.
    pub provider_status_notifications: bool,
    /// Play the kind's sound with each notification.
    pub sound: bool,
    /// Hold back unsolicited notifications while Windows Do Not Disturb
    /// (Focus Assist on Windows 10) is on.
    pub follow_do_not_disturb: bool,
    /// Notify when game mode turns on or off.
    pub game_mode_changes: bool,
    /// Warn shortly before an automatic reset spends a banked reset credit.
    pub auto_reset_upcoming: bool,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            activation_success: true,
            activation_failure: false,
            codex_unavailable: false,
            approaching_reset: false,
            limits_changed: true,
            low_usage_enabled: true,
            low_usage_threshold_percent: 20,
            weekly_low_usage_enabled: true,
            weekly_low_usage_threshold_percent: 20,
            update_available: true,
            forced_reset_feed_enabled: true,
            forced_reset_notifications: true,
            provider_status_enabled: true,
            provider_status_notifications: true,
            sound: true,
            follow_do_not_disturb: true,
            game_mode_changes: false,
            auto_reset_upcoming: true,
        }
    }
}

/// Where the popup opens. `Auto` follows the tray and taskbar, which only
/// Windows can locate; the others are fixed spots of the work area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PopupPlacement {
    #[default]
    Auto,
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl PopupPlacement {
    const ALL: [Self; 7] = [
        Self::Auto,
        Self::TopLeft,
        Self::TopCenter,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomCenter,
        Self::BottomRight,
    ];

    /// The choices Settings offers on this platform.
    pub fn choices() -> &'static [Self] {
        if cfg!(windows) {
            &Self::ALL
        } else {
            &Self::ALL[1..]
        }
    }

    /// `Auto` means nothing on Linux, where a settings file can still carry it.
    pub fn resolved(self) -> Self {
        if self == Self::Auto && !cfg!(windows) {
            Self::TopRight
        } else {
            self
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => crate::i18n::tr("popup-placement-auto"),
            Self::TopLeft => crate::i18n::tr("popup-placement-top-left"),
            Self::TopCenter => crate::i18n::tr("popup-placement-top-center"),
            Self::TopRight => crate::i18n::tr("popup-placement-top-right"),
            Self::BottomLeft => crate::i18n::tr("popup-placement-bottom-left"),
            Self::BottomCenter => crate::i18n::tr("popup-placement-bottom-center"),
            Self::BottomRight => crate::i18n::tr("popup-placement-bottom-right"),
        }
    }

    pub fn is_left(self) -> bool {
        matches!(self, Self::TopLeft | Self::BottomLeft)
    }

    pub fn is_center(self) -> bool {
        matches!(self, Self::TopCenter | Self::BottomCenter)
    }

    pub fn is_top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopCenter | Self::TopRight)
    }

    /// Top-left of a `size` box in this spot of the work area
    /// (`left, top, right, bottom`), `margin` away from its edges. `Auto` has
    /// no spot of its own and lands in the top-right corner.
    pub fn origin(self, work: (i32, i32, i32, i32), margin: i32, size: (i32, i32)) -> (i32, i32) {
        let (left, top, right, bottom) = work;
        let max_x = (right - margin - size.0).max(left);
        let max_y = (bottom - margin - size.1).max(top);
        let x = if self.is_left() {
            (left + margin).min(max_x)
        } else if self.is_center() {
            (left + (right - left - size.0) / 2).max(left)
        } else {
            max_x
        };
        let y = if self.is_top() || self == Self::Auto {
            (top + margin).min(max_y)
        } else {
            max_y
        };
        (x, y)
    }
}

/// Floating panel origin in screen pixels. Monitor/DIP metadata is retained
/// for settings compatibility; restoring never adjusts the screen coordinates.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PopupPosition {
    pub monitor: String,
    pub x_dip: i32,
    pub y_dip: i32,
    pub screen_x: i32,
    pub screen_y: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    /// False only while a brand-new installation is still in the first-launch
    /// flow. Keeping this persisted makes onboarding resilient to a close or
    /// reboot between its two pages.
    pub onboarding_completed: bool,
    pub theme: AppTheme,
    pub language: crate::i18n::Language,
    pub accent_color: AccentColor,
    /// Installed font family for every window. None follows the Windows UI
    /// font (Segoe UI Variable, or Segoe UI on older systems).
    pub font_family: Option<String>,
    /// Families picked most recently, newest first, offered at the top of
    /// the font picker.
    pub recent_font_families: Vec<String>,
    /// App-level accessibility override. The Windows animation preference is
    /// still honored when this remains enabled.
    pub animations_enabled: bool,
    /// Popup footer density.
    pub bottom_bar_size: BottomBarSize,
    /// Popup outer corner radius.
    pub popup_corner_radius: PopupCornerRadius,
    /// Material used by the popup's full-window background.
    pub popup_background_material: PopupBackgroundMaterial,
    /// Design language of the popup only.
    pub popup_theme: PopupTheme,
    /// Installed VS Code theme id used while `popup_theme` is `VsCode`. A
    /// theme that is no longer installed falls back to Fluent.
    pub popup_vscode_theme: Option<String>,
    /// Text and outline contrast of VS Code popup themes in percent; 100
    /// keeps the theme's own colors.
    pub popup_vscode_contrast: u16,
    /// Opacity in percent of a VS Code theme's background over the Mica or
    /// Acrylic backdrop.
    pub popup_vscode_tint: u16,
    /// Outlines around popup cards and controls.
    pub popup_borders: bool,
    /// Hairline around the popup window itself, independent of the borders.
    pub popup_window_border: bool,
    /// 12-hour or 24-hour clocks. Missing values follow the Windows locale.
    pub time_format: TimeFormat,
    /// Provider instances in the user's order for the Settings sidebar and
    /// popup tabs. Each one is an independent provider.
    pub instances: Vec<ProviderInstance>,
    /// Separate tabs per instance, or one tab per driver.
    pub popup_tab_mode: PopupTabMode,
    /// Driver id -> instance id selected in a grouped tab's switcher.
    pub grouped_tab_selection: BTreeMap<String, String>,
    /// Wider Home and Usage pages; individual provider pages stay compact.
    pub popup_two_columns: bool,
    /// Independent Home positions; missing entries follow instance order.
    pub popup_home_order: Vec<HomeWidgetId>,
    /// Per-group Home visibility overrides keyed by `HomeWidgetId::group(...)`.
    /// Defaults to `true` when absent.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub group_show_on_home: BTreeMap<String, bool>,
    /// Per-group Usage display overrides keyed by `HomeWidgetId::group(...)`.
    /// When `true`, accounts in the group are summed into one entry in the Home
    /// Usage widget and on the Usage tab. Defaults to `false`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub group_combine_in_usage: BTreeMap<String, bool>,
    /// Home widgets in the right column. None balances visible widgets
    /// automatically until the first user move.
    pub popup_home_right_column: Option<Vec<HomeWidgetId>>,
    /// Home widget id -> quota layout. Missing entries use ordinary cards.
    pub popup_home_card_layouts: BTreeMap<String, HomeCardLayout>,
    /// Brand-colored provider glyphs in the popup. Settings expose the inverse
    /// as "Use monochrome icons".
    pub use_colored_provider_icons: bool,
    pub replace_chatgpt_logo_with_codex: bool,
    /// Display the former Cursor name for Grok Build. The driver ID stays cursor.
    pub use_cursor_name: bool,
    /// Draw Claude's Fable-only weekly window as a segment of the weekly bar
    /// instead of as its own card.
    pub merge_claude_fable_into_weekly: bool,
    /// Weekly activations, each bound to exactly one provider instance.
    pub scheduled_activations: Vec<ScheduledActivation>,
    /// Weekly local-time periods that suppress automatic activation per provider.
    pub auto_activation_pauses: Vec<AutoActivationPause>,
    /// How long before expiry automatic resets spend a banked reset credit.
    pub auto_reset_lead: AutoResetLead,
    /// Enables the Usage tab, Usage Stats home card, and background usage collection.
    pub usage_stats_enabled: bool,
    /// Live session monitoring and the provider activity indicators.
    pub active_threads_enabled: bool,
    /// The bottom bar shortcut is independent of opening the page from an indicator.
    pub show_active_threads_tab: bool,
    /// Only show the shortcut while at least one tracked thread is active.
    pub hide_empty_threads_tab: bool,
    /// ISO currency used only when displaying usage costs.
    pub usage_currency: String,
    /// Marks usage costs instead of `$` or the code; empty uses the default.
    /// Cleared whenever `usage_currency` changes.
    pub usage_currency_symbol: String,
    /// The symbol follows the amount (`3,223.03₽`) instead of leading it.
    pub usage_currency_symbol_after: bool,
    pub usage_refresh_interval: UsageRefreshInterval,
    pub reset_announcement_refresh_interval: ResetAnnouncementRefreshInterval,
    pub start_at_login: bool,
    pub show_used_percentage: bool,
    #[serde(default = "default_show_usage_values")]
    pub show_usage_values: bool,
    pub show_usage_pace: bool,
    /// Per-card visibility for popup Home and provider tabs.
    pub popup_visibility: PopupVisibility,
    /// Shows the Usage Stats widget on the popup's Home tab.
    pub show_total_spend_on_all_tab: bool,
    /// Chooses between the donut and cost-card Usage Stats layouts.
    pub total_spend_presentation: TotalSpendPresentation,
    /// Last selected Usage Stats time range on the Home tab.
    pub total_spend_period: TotalSpendPeriod,
    pub show_account_name: bool,
    /// Shows the Edit Home button in the popup's compact action bar.
    pub show_edit_home_button: bool,
    /// Compact action bar in tray popup mode; floating panels always show it.
    pub show_popup_action_bar: bool,
    /// Shared pin/Always on top setting: stay above other apps and remain open.
    pub popup_pinned: bool,
    /// Detached panel with a draggable header and top-anchored content.
    pub popup_floating: bool,
    /// User-selected popup height in DIPs, shared by tray and floating modes.
    pub popup_height_dip: Option<u32>,
    pub popup_position: Option<PopupPosition>,
    /// Where the popup opens. A dragged floating panel stays at `popup_position`
    /// until this is changed or the position is reset.
    pub popup_placement: PopupPlacement,
    /// System-wide shortcut that shows or hides the popup. None leaves every
    /// key combination to other applications.
    pub popup_hotkey: Option<crate::app::hotkey::Hotkey>,
    pub tray_widgets: Vec<TrayWidget>,
    /// Widgets drawn inside the Windows taskbar.
    pub taskbar: TaskbarSettings,
    /// Dock bands of the PowerToys Command Palette extension.
    pub command_palette: CommandPaletteSettings,
    pub notifications: NotificationSettings,
    pub history_retention_days: u16,
    pub check_for_updates: bool,
    /// Draws every window on the CPU (WARP) instead of the GPU.
    pub software_rendering: bool,
    /// When background work backs off to leave resources to games.
    pub game_mode: GameMode,
    /// Executables Automatic game mode treats as games even when Windows
    /// does not know them.
    pub game_mode_games: Vec<String>,
    /// Executables Automatic game mode never treats as games.
    pub game_mode_ignored: Vec<String>,
    /// Entries a newer build wrote that this build cannot decode. They are
    /// skipped while running and written back on save.
    #[serde(skip)]
    pub(crate) unknown_entries: unknown::UnknownEntries,
}

fn default_show_usage_values() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        let mut settings = Self {
            version: SETTINGS_VERSION,
            onboarding_completed: false,
            theme: AppTheme::Auto,
            language: crate::i18n::Language::Auto,
            accent_color: AccentColor::Windows,
            font_family: None,
            recent_font_families: Vec::new(),
            animations_enabled: true,
            bottom_bar_size: BottomBarSize::default(),
            popup_corner_radius: PopupCornerRadius::default(),
            popup_background_material: PopupBackgroundMaterial::default(),
            popup_theme: PopupTheme::default(),
            popup_vscode_theme: None,
            popup_vscode_contrast: POPUP_VSCODE_CONTRAST_DEFAULT,
            popup_vscode_tint: POPUP_VSCODE_TINT_DEFAULT,
            popup_borders: true,
            popup_window_border: true,
            time_format: TimeFormat::from_windows(),
            instances: ProviderKind::ALL
                .into_iter()
                .map(ProviderInstance::primary)
                .collect(),
            popup_tab_mode: PopupTabMode::default(),
            grouped_tab_selection: BTreeMap::new(),
            popup_two_columns: false,
            popup_home_order: Vec::new(),
            group_show_on_home: BTreeMap::new(),
            group_combine_in_usage: BTreeMap::new(),
            popup_home_right_column: None,
            popup_home_card_layouts: BTreeMap::new(),
            use_colored_provider_icons: true,
            replace_chatgpt_logo_with_codex: false,
            use_cursor_name: false,
            merge_claude_fable_into_weekly: false,
            scheduled_activations: Vec::new(),
            auto_activation_pauses: Vec::new(),
            auto_reset_lead: AutoResetLead::default(),
            usage_stats_enabled: true,
            active_threads_enabled: true,
            show_active_threads_tab: true,
            hide_empty_threads_tab: false,
            usage_currency: "USD".into(),
            usage_currency_symbol: String::new(),
            usage_currency_symbol_after: false,
            usage_refresh_interval: UsageRefreshInterval::default(),
            reset_announcement_refresh_interval: ResetAnnouncementRefreshInterval::default(),
            start_at_login: true,
            show_used_percentage: false,
            show_usage_values: true,
            show_usage_pace: true,
            popup_visibility: PopupVisibility::build_defaults(),
            show_total_spend_on_all_tab: true,
            total_spend_presentation: TotalSpendPresentation::default(),
            total_spend_period: TotalSpendPeriod::default(),
            show_account_name: false,
            show_edit_home_button: true,
            show_popup_action_bar: true,
            popup_pinned: !cfg!(windows),
            // Linux has no tray position to open beside.
            popup_floating: !cfg!(windows),
            popup_height_dip: None,
            popup_position: None,
            popup_placement: if cfg!(windows) {
                PopupPlacement::Auto
            } else {
                PopupPlacement::TopRight
            },
            popup_hotkey: None,
            // An empty list intentionally means "show the ordinary app icon".
            tray_widgets: Vec::new(),
            taskbar: TaskbarSettings::default(),
            command_palette: CommandPaletteSettings::default(),
            notifications: NotificationSettings::default(),
            history_retention_days: 30,
            check_for_updates: true,
            software_rendering: false,
            game_mode: GameMode::default(),
            game_mode_games: Vec::new(),
            game_mode_ignored: Vec::new(),
            unknown_entries: unknown::UnknownEntries::default(),
        };
        settings.enable_taskbar_by_default();
        settings
    }
}

impl Settings {
    /// Shows the taskbar widgets, seeding one for the first enabled provider
    /// when there is none, so the feature is discoverable out of the box.
    fn enable_taskbar_by_default(&mut self) -> bool {
        let mut changed = !self.taskbar.enabled;
        self.taskbar.enabled = true;
        if self.taskbar.widgets.is_empty()
            && let Some(instance) = self.instances.iter().find(|instance| {
                instance.enabled
                    && !crate::providers::registry::descriptor(instance.driver)
                        .default_tray_metrics
                        .is_empty()
            })
        {
            self.taskbar
                .widgets
                .push(TaskbarWidget::for_provider(instance.provider_id()));
            changed = true;
        }
        changed
    }

    pub fn load_or_create(path: &Path) -> Result<Self> {
        Self::load_or_create_with(path, |_| false)
    }

    /// [`Self::load_or_create`] for startup. When the file predates provider
    /// instances, `finish_instance_migration` runs the side-effecting half of
    /// that migration once and reports whether it changed the settings.
    pub fn load_or_create_with(
        path: &Path,
        finish_instance_migration: impl FnOnce(&mut Self) -> bool,
    ) -> Result<Self> {
        if !path.exists() {
            let settings = Self::default();
            settings.save(path)?;
            return Ok(settings);
        }
        let raw = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        // A settings file must never prevent the application from starting.
        // Prefer repairing or dropping broken sections over refusing to boot.
        let original_version = raw_version(&raw);
        if original_version < migration::INSTANCES_VERSION {
            // Instances rewrite provider settings wholesale and older builds
            // cannot read the result. Keep the original next to it.
            if let Err(error) = backup_before_migration(path, original_version) {
                crate::platform::logger::info(format!("failed to back up settings: {error:#}"));
            }
        }
        let (mut settings, dirty) = match Self::decode_raw(&raw) {
            Ok((settings, dirty)) => (settings, dirty),
            Err(error) => {
                crate::platform::logger::info(format!(
                    "settings at {} could not be decoded ({error:#}); recreating usable defaults",
                    path.display()
                ));
                if let Err(error) = backup_corrupt_settings(path) {
                    crate::platform::logger::info(format!(
                        "failed to back up corrupt settings: {error:#}"
                    ));
                }
                let mut settings = Self::salvage_raw(&raw).unwrap_or_else(Self::default);
                settings.version = SETTINGS_VERSION;
                // An existing install with a broken file should not be forced
                // back through first-run onboarding.
                settings.onboarding_completed = true;
                settings.repair_inplace();
                settings.normalize_all();
                if let Err(error) = settings.save(path) {
                    crate::platform::logger::info(format!(
                        "failed to save recovered settings: {error:#}"
                    ));
                }
                return Ok(settings);
            }
        };
        let moved_credentials = original_version < migration::INSTANCES_VERSION
            && finish_instance_migration(&mut settings);
        // Existing installs get the taskbar widget once, so they learn of it.
        let taskbar_introduced =
            original_version < TASKBAR_DEFAULT_VERSION && settings.enable_taskbar_by_default();
        let repaired = settings.repair_inplace();
        let normalized = settings.normalize_all();
        if dirty || moved_credentials || taskbar_introduced || repaired || normalized {
            settings.save(path)?;
        }
        Ok(settings)
    }

    /// Read-only decode of a settings file: the live one for a window that
    /// opens, or a user-chosen one for Import.
    ///
    /// Migrates, repairs and normalizes entirely in memory. It never writes,
    /// backs up, or otherwise touches `path`, and an undecodable file is an
    /// error instead of being replaced by salvaged defaults.
    ///
    /// The instance migration's credential moves are deliberately NOT run:
    /// they act on this machine's secret store and managed folders, not on
    /// the file being read. The live install already ran them at startup.
    pub fn read(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        let (mut settings, _dirty) = Self::decode_raw(&raw)
            .with_context(|| format!("{} is not a valid settings file", path.display()))?;
        settings.repair_inplace();
        settings.normalize_all();
        Ok(settings)
    }

    fn decode_raw(raw: &str) -> Result<(Self, bool)> {
        let mut document: toml::Value = toml::from_str(raw).context("parse settings TOML")?;
        let original_version = document
            .get("version")
            .and_then(toml::Value::as_integer)
            .unwrap_or(0);
        let original_version = u32::try_from(original_version).unwrap_or(u32::MAX);
        let mut dirty = false;
        if original_version < SETTINGS_VERSION {
            migrate(&mut document, original_version)?;
            dirty = true;
        }
        // Heal legacy tray widget shapes even when `version` already claims to
        // be current — a stamped version must never leave us unable to decode.
        // This runs after migration so version 1's `metric` is read first.
        dirty |= heal_legacy_tray_widgets(&mut document);
        match document.clone().try_into::<Self>() {
            Ok(settings) => Ok((settings, dirty)),
            Err(error) => {
                // A newer build may have written values this one cannot read,
                // such as an instance of an unknown provider. Skip only those.
                let mut pruned = document.clone();
                let unknown = unknown::prune(&mut pruned);
                if !unknown.is_empty()
                    && let Ok(mut settings) = pruned.try_into::<Self>()
                {
                    crate::platform::logger::info(format!(
                        "settings entries this build cannot read were skipped and will be kept ({error}): {}",
                        unknown.describe().join(", ")
                    ));
                    settings.unknown_entries = unknown;
                    return Ok((settings, dirty));
                }
                // A bad newly-introduced scalar must not take providers, tray
                // widgets, or schedules down with it.
                let stripped_time_format = document
                    .as_table_mut()
                    .is_some_and(|root| root.remove("time_format").is_some());
                if stripped_time_format && let Ok(settings) = document.clone().try_into::<Self>() {
                    crate::platform::logger::info(format!(
                        "settings time_format was invalid ({error}); using the Windows clock"
                    ));
                    return Ok((settings, true));
                }
                if let Some(root) = document.as_table_mut() {
                    root.insert("tray_widgets".into(), toml::Value::Array(Vec::new()));
                    root.insert(
                        "scheduled_activations".into(),
                        toml::Value::Array(Vec::new()),
                    );
                    root.insert(
                        "auto_activation_pauses".into(),
                        toml::Value::Array(Vec::new()),
                    );
                }
                match document.try_into::<Self>() {
                    Ok(settings) => {
                        crate::platform::logger::info(format!(
                            "settings tray_widgets were invalid ({error}); resetting that section"
                        ));
                        Ok((settings, true))
                    }
                    Err(retry_error) => Err(retry_error).context("decode migrated settings"),
                }
            }
        }
    }

    /// Best-effort recovery: keep scalar settings, discard sections that refuse
    /// to decode. Returns `None` only when the file is not usable TOML at all.
    fn salvage_raw(raw: &str) -> Option<Self> {
        let mut document: toml::Value = toml::from_str(raw).ok()?;
        let root = document.as_table_mut()?;
        root.insert("tray_widgets".into(), toml::Value::Array(Vec::new()));
        root.insert(
            "scheduled_activations".into(),
            toml::Value::Array(Vec::new()),
        );
        root.insert(
            "auto_activation_pauses".into(),
            toml::Value::Array(Vec::new()),
        );
        root.insert(
            "notifications".into(),
            toml::Value::Table(toml::map::Map::new()),
        );
        root.remove("instances");
        root.remove("popup_home_order");
        root.remove("popup_home_right_column");
        root.insert(
            "version".into(),
            toml::Value::Integer(i64::from(SETTINGS_VERSION)),
        );
        heal_legacy_tray_widgets(&mut document);
        document.try_into::<Self>().ok()
    }

    /// Clamps out-of-range values instead of rejecting the whole file.
    fn repair_inplace(&mut self) -> bool {
        let mut changed = false;
        let retention = self
            .history_retention_days
            .clamp(1, crate::platform::local_time::RETENTION_DAYS);
        if retention != self.history_retention_days {
            self.history_retention_days = retention;
            changed = true;
        }
        let contrast = self
            .popup_vscode_contrast
            .clamp(POPUP_VSCODE_CONTRAST_MIN, POPUP_VSCODE_CONTRAST_MAX);
        if contrast != self.popup_vscode_contrast {
            self.popup_vscode_contrast = contrast;
            changed = true;
        }
        let tint = self
            .popup_vscode_tint
            .clamp(POPUP_VSCODE_TINT_MIN, POPUP_VSCODE_TINT_MAX);
        if tint != self.popup_vscode_tint {
            self.popup_vscode_tint = tint;
            changed = true;
        }
        let low = self.notifications.low_usage_threshold_percent.clamp(1, 99);
        if low != self.notifications.low_usage_threshold_percent {
            self.notifications.low_usage_threshold_percent = low;
            changed = true;
        }
        let weekly = self
            .notifications
            .weekly_low_usage_threshold_percent
            .clamp(1, 99);
        if weekly != self.notifications.weekly_low_usage_threshold_percent {
            self.notifications.weekly_low_usage_threshold_percent = weekly;
            changed = true;
        }
        let mut schedule_ids = std::collections::HashSet::new();
        for schedule in &mut self.scheduled_activations {
            changed |= schedule.normalize();
            let supports_secondary = self
                .instances
                .iter()
                .find(|instance| instance.id == schedule.provider_id)
                .map(|instance| instance.driver)
                .or_else(|| ProviderId::lookup(&schedule.provider_id).map(ProviderId::kind))
                .is_some_and(|kind| {
                    crate::providers::registry::descriptor(kind).supports_secondary_activation
                });
            if !supports_secondary && !schedule.target.is_primary() {
                schedule.target = ActivationTarget::Primary;
                changed = true;
            }
            if !schedule_ids.insert(schedule.id.clone()) {
                schedule.id = new_scheduled_activation_id();
                schedule_ids.insert(schedule.id.clone());
                changed = true;
            }
        }
        let mut auto_activation_pause_ids = std::collections::HashSet::new();
        for pause in &mut self.auto_activation_pauses {
            changed |= pause.normalize();
            if !auto_activation_pause_ids.insert(pause.id.clone()) {
                pause.id = new_auto_activation_pause_id();
                auto_activation_pause_ids.insert(pause.id.clone());
                changed = true;
            }
        }
        if self.version < SETTINGS_VERSION {
            self.version = SETTINGS_VERSION;
            changed = true;
        }
        changed
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        anyhow::ensure!(
            self.version >= SETTINGS_VERSION,
            "refusing to save obsolete settings version {}",
            self.version
        );
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        }
        let parent = path
            .parent()
            .context("settings path has no parent directory")?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)
            .with_context(|| format!("create temporary settings in {}", parent.display()))?;
        use std::io::Write;
        let encoded = if self.unknown_entries.is_empty() {
            toml::to_string_pretty(self)?
        } else {
            let mut document = toml::Value::try_from(self)?;
            self.unknown_entries.restore_into(&mut document);
            toml::to_string_pretty(&document)?
        };
        temporary
            .write_all(encoded.as_bytes())
            .context("write temporary settings")?;
        temporary
            .as_file()
            .sync_all()
            .context("flush temporary settings")?;
        // Antivirus scanners and the search indexer briefly open a file that
        // was just written or read without FILE_SHARE_DELETE; replacing it
        // then fails with access denied until they let go.
        for attempt in 1.. {
            match temporary.persist(path) {
                Ok(_) => break,
                Err(error)
                    if error.error.kind() == std::io::ErrorKind::PermissionDenied
                        && attempt < 10 =>
                {
                    temporary = error.file;
                    std::thread::sleep(std::time::Duration::from_millis(20 * attempt));
                }
                Err(error) => {
                    return Err(error.error).with_context(|| format!("commit {}", path.display()));
                }
            }
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            (1..=crate::platform::local_time::RETENTION_DAYS)
                .contains(&self.history_retention_days),
            crate::i18n::tr("history-retention-must-be-between-1-and-365-days")
        );
        anyhow::ensure!(
            (1..=99).contains(&self.notifications.low_usage_threshold_percent),
            crate::i18n::tr("session-low-usage-threshold-must-be-between-1-and-99-percent")
        );
        anyhow::ensure!(
            (1..=99).contains(&self.notifications.weekly_low_usage_threshold_percent),
            crate::i18n::tr("weekly-low-usage-threshold-must-be-between-1-and-99-percent")
        );
        Ok(())
    }

    /// Keeps instance ids unique and every instance internally consistent,
    /// and drops references to instances that no longer exist.
    pub fn normalize_instances(&mut self) -> bool {
        let mut changed = false;
        let mut ids = std::collections::HashSet::new();
        for instance in &mut self.instances {
            changed |= instance.normalize();
            if !ids.insert(instance.id.clone()) {
                // A duplicated id would merge two providers' data.
                instance.id.clear();
                instance.normalize();
                ids.insert(instance.id.clone());
                changed = true;
            }
        }
        let known = |instances: &[ProviderInstance], widget: &HomeWidgetId| {
            widget.is_total_spend()
                || widget.parse_group().is_some_and(|(driver, group_name)| {
                    instances.iter().any(|i| {
                        i.driver == driver && !i.is_standalone() && i.group_name() == group_name
                    })
                })
                || instances.iter().any(|i| i.id == widget.id())
        };
        let mut seen = std::collections::HashSet::new();
        let order_len = self.popup_home_order.len();
        let instances = &self.instances;
        self.popup_home_order
            .retain(|widget| known(instances, widget) && seen.insert(widget.clone()));
        changed |= self.popup_home_order.len() != order_len;
        if let Some(right) = &mut self.popup_home_right_column {
            let len = right.len();
            right.retain(|widget| known(instances, widget));
            changed |= right.len() != len;
        }
        let layouts = self.popup_home_card_layouts.len();
        self.popup_home_card_layouts
            .retain(|id, _| instances.iter().any(|instance| instance.id == *id));
        changed |= self.popup_home_card_layouts.len() != layouts;
        let selections = self.grouped_tab_selection.len();
        self.grouped_tab_selection.retain(|driver, id| {
            instances
                .iter()
                .any(|instance| instance.id == *id && instance.driver.id() == driver)
        });
        changed |= self.grouped_tab_selection.len() != selections;
        changed
    }

    fn normalize_popup_visibility(&mut self) -> bool {
        let ids: Vec<&str> = self.instances.iter().map(|i| i.id.as_str()).collect();
        let retained = self.popup_visibility.retain_instances(&ids);
        let before = self.taskbar.hover_cards.len();
        self.taskbar
            .hover_cards
            .retain(|id, _| ids.contains(&id.as_str()));
        self.popup_visibility.normalize() | retained | (before != self.taskbar.hover_cards.len())
    }

    /// Restores every cross-reference invariant after an edit: unique ids,
    /// no references to removed instances, valid widget lists. Returns
    /// whether anything changed.
    pub fn normalize_all(&mut self) -> bool {
        self.normalize_instances()
            | self.normalize_tray_widgets()
            | self.taskbar.normalize()
            | self.command_palette.normalize()
            | self.normalize_popup_visibility()
    }

    /// Every configured instance, enabled or not, in display order.
    pub fn provider_ids(&self) -> Vec<ProviderId> {
        self.instances
            .iter()
            .map(ProviderInstance::provider_id)
            .collect()
    }

    /// Enabled instances in the user's preferred display order.
    pub fn enabled_providers(&self) -> Vec<ProviderId> {
        self.instances
            .iter()
            .filter(|instance| instance.enabled)
            .map(ProviderInstance::provider_id)
            .collect()
    }

    /// Whether the combined overview of `(driver, group_name)` is shown on Home.
    /// Defaults to `true` when not explicitly overridden.
    pub fn shows_group_on_home(&self, driver: ProviderKind, group_name: Option<&str>) -> bool {
        let key = HomeWidgetId::group(driver, group_name);
        self.group_show_on_home
            .get(key.id())
            .copied()
            .unwrap_or(true)
    }

    /// Sets whether the combined overview of `(driver, group_name)` is shown on Home.
    pub fn set_group_show_on_home(
        &mut self,
        driver: ProviderKind,
        group_name: Option<&str>,
        show: bool,
    ) {
        let key = HomeWidgetId::group(driver, group_name);
        if show {
            self.group_show_on_home.remove(key.id());
        } else {
            self.group_show_on_home.insert(key.0, false);
        }
    }

    /// Whether accounts in `(driver, group_name)` should be summed into one entry
    /// in the Home Usage widget and on the Usage tab. Defaults to `false`.
    pub fn combines_group_in_usage(&self, driver: ProviderKind, group_name: Option<&str>) -> bool {
        let key = HomeWidgetId::group(driver, group_name);
        self.group_combine_in_usage
            .get(key.id())
            .copied()
            .unwrap_or(false)
    }

    /// Sets whether accounts in `(driver, group_name)` are summed into one entry
    /// in the Home Usage widget and on the Usage tab.
    pub fn set_group_combine_in_usage(
        &mut self,
        driver: ProviderKind,
        group_name: Option<&str>,
        combine: bool,
    ) {
        let key = HomeWidgetId::group(driver, group_name);
        if combine {
            self.group_combine_in_usage.insert(key.0, true);
        } else {
            self.group_combine_in_usage.remove(key.id());
        }
    }

    pub fn instance(&self, provider: ProviderId) -> Option<&ProviderInstance> {
        self.instance_by_id(provider.id())
    }

    pub fn instance_mut(&mut self, provider: ProviderId) -> Option<&mut ProviderInstance> {
        self.instances
            .iter_mut()
            .find(|instance| instance.id == provider.id())
    }

    pub fn instance_by_id(&self, id: &str) -> Option<&ProviderInstance> {
        self.instances.iter().find(|instance| instance.id == id)
    }

    /// Resolves a persisted instance id (tray, Stream Deck, schedules).
    pub fn resolve_provider(&self, id: &str) -> Option<ProviderId> {
        self.instance_by_id(id).map(ProviderInstance::provider_id)
    }

    pub fn is_enabled(&self, provider: ProviderId) -> bool {
        self.instance(provider)
            .is_some_and(|instance| instance.enabled)
    }

    pub fn set_enabled(&mut self, provider: ProviderId, enabled: bool) {
        if let Some(instance) = self.instance_mut(provider) {
            instance.enabled = enabled;
        }
    }

    pub fn usage_stats_provider_enabled(&self, provider: ProviderId) -> bool {
        self.instance(provider)
            .is_some_and(|instance| instance.usage_stats)
    }

    pub(crate) fn usage_stats_collection_enabled(&self, provider: ProviderId) -> bool {
        self.usage_stats_enabled
            && self
                .instance(provider)
                .is_some_and(ProviderInstance::collects_usage_stats)
    }

    /// Instances whose usage statistics are collected, independent of the
    /// global Usage switch.
    pub fn usage_stats_providers(&self) -> Vec<ProviderId> {
        self.instances
            .iter()
            .filter(|instance| instance.collects_usage_stats())
            .map(ProviderInstance::provider_id)
            .collect()
    }

    /// Enable on the first key, preserve manual opt-out while a key remains,
    /// and disable when the last management key is removed.
    pub(crate) fn sync_openrouter_usage_availability(
        &mut self,
        provider: ProviderId,
        before: bool,
        after: bool,
    ) {
        if !after || !before {
            self.set_usage_stats_provider_enabled(provider, after);
        }
    }

    pub fn set_usage_overview_included(&mut self, provider: ProviderId, included: bool) {
        if let Some(instance) = self.instance_mut(provider) {
            instance.in_usage_overview = included;
        }
    }

    pub fn set_usage_stats_provider_enabled(&mut self, provider: ProviderId, enabled: bool) {
        if let Some(instance) = self.instance_mut(provider) {
            instance.usage_stats = enabled;
        }
    }

    /// A new instance of `driver`. It takes the driver's legacy id while that
    /// is free, so a re-added provider finds its previous history again.
    pub fn new_instance(&self, driver: ProviderKind, name: impl Into<String>) -> ProviderInstance {
        let mut instance = ProviderInstance::new(driver, name);
        if self.instance_by_id(driver.id()).is_none() {
            instance.id = driver.id().into();
            if let Some(account) = &mut instance.openrouter {
                *account = OpenRouterAccount {
                    name: account.name.clone(),
                    ..OpenRouterAccount::legacy()
                };
            }
        }
        instance
    }

    /// Adds an instance after the last instance of the same driver.
    pub fn add_instance(&mut self, instance: ProviderInstance) -> ProviderId {
        let provider = instance.provider_id();
        let index = self
            .instances
            .iter()
            .rposition(|existing| existing.driver == instance.driver)
            .map_or(self.instances.len(), |index| index + 1);
        self.instances.insert(index, instance);
        provider
    }

    /// Removes an instance and every reference to it.
    pub fn remove_instance(&mut self, provider: ProviderId) -> Option<ProviderInstance> {
        let index = self
            .instances
            .iter()
            .position(|instance| instance.id == provider.id())?;
        if self.instances[index].t3_id.is_some() {
            return None;
        }
        let removed = self.instances.remove(index);
        let id = removed.id.as_str();
        self.popup_home_order.retain(|widget| widget.id() != id);
        self.popup_home_card_layouts.remove(id);
        self.popup_visibility.instances.remove(id);
        if let Some(right) = &mut self.popup_home_right_column {
            right.retain(|widget| widget.id() != id);
        }
        self.grouped_tab_selection
            .retain(|_, selected| selected != id);
        self.scheduled_activations
            .retain(|rule| rule.provider_id != id);
        self.auto_activation_pauses
            .retain(|pause| pause.provider_id != id);
        for widget in &mut self.tray_widgets {
            widget
                .indicators
                .retain(|indicator| indicator.provider_id != id);
        }
        self.tray_widgets
            .retain(|widget| widget.is_app_icon() || !widget.indicators.is_empty());
        Some(removed)
    }

    /// Reorder only the supplied instances, preserving the others' slots.
    /// Used by both the sidebar and popup tab strip.
    pub fn reorder_providers(
        &mut self,
        active: ProviderId,
        target: ProviderId,
        visible: &[ProviderId],
    ) -> bool {
        let before: Vec<_> = self
            .provider_ids()
            .into_iter()
            .filter(|provider| visible.contains(provider))
            .collect();
        let Some(from) = before.iter().position(|provider| *provider == active) else {
            return false;
        };
        let Some(to) = before.iter().position(|provider| *provider == target) else {
            return false;
        };
        if from == to {
            return false;
        }
        let mut after = before.clone();
        let provider = after.remove(from);
        after.insert(to, provider);
        let mut reordered = after.into_iter();
        let order = self
            .provider_ids()
            .into_iter()
            .map(|provider| {
                if before.contains(&provider) {
                    reordered.next().expect("reordered slot")
                } else {
                    provider
                }
            })
            .collect::<Vec<_>>();
        let mut remaining = std::mem::take(&mut self.instances);
        for provider in order {
            if let Some(index) = remaining
                .iter()
                .position(|instance| instance.id == provider.id())
            {
                self.instances.push(remaining.remove(index));
            }
        }
        self.instances.append(&mut remaining);
        true
    }

    /// Rearranges instances to follow `ids`. Ids that are not configured are
    /// ignored and instances missing from `ids` keep their relative order at
    /// the end.
    pub fn apply_instance_order(&mut self, ids: &[String]) -> bool {
        let before = self
            .instances
            .iter()
            .map(|i| i.id.clone())
            .collect::<Vec<_>>();
        let mut remaining = std::mem::take(&mut self.instances);
        for id in ids {
            if let Some(index) = remaining.iter().position(|instance| &instance.id == id) {
                self.instances.push(remaining.remove(index));
            }
        }
        self.instances.append(&mut remaining);
        before
            != self
                .instances
                .iter()
                .map(|i| i.id.clone())
                .collect::<Vec<_>>()
    }

    /// Keeps persisted widget identities and cardinality valid without
    /// rewriting disabled or temporarily unavailable provider references.
    pub fn normalize_tray_widgets(&mut self) -> bool {
        let mut changed = false;
        let mut ids = std::collections::HashSet::new();
        for widget in &mut self.tray_widgets {
            changed |= widget.normalize();
            if !ids.insert(widget.id.clone()) {
                widget.id = new_tray_widget_id();
                ids.insert(widget.id.clone());
                changed = true;
            }
        }
        changed
    }
}

/// The `version` a raw settings file claims, or 0 when it has none.
fn raw_version(raw: &str) -> u32 {
    toml::from_str::<toml::Value>(raw)
        .ok()
        .and_then(|document| document.get("version")?.as_integer())
        .and_then(|version| u32::try_from(version).ok())
        .unwrap_or(0)
}

/// Keeps a copy of settings written by an older version before a migration
/// that those versions cannot read back.
fn backup_before_migration(path: &Path, version: u32) -> Result<()> {
    let backup = path.with_extension(format!("toml.bak-v{version}"));
    if backup.exists() {
        return Ok(());
    }
    fs::copy(path, &backup).with_context(|| format!("back up settings to {}", backup.display()))?;
    Ok(())
}

fn backup_corrupt_settings(path: &Path) -> Result<()> {
    let backup = path.with_extension("toml.corrupt");
    fs::copy(path, &backup)
        .with_context(|| format!("backup corrupt settings to {}", backup.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_placement_spots_stay_inside_the_work_area() {
        use PopupPlacement::*;
        let work = (0, 40, 1920, 1040);
        for (placement, expected) in [
            (TopLeft, (20, 60)),
            (TopCenter, (770, 60)),
            (TopRight, (1520, 60)),
            (BottomLeft, (20, 420)),
            (BottomCenter, (770, 420)),
            (BottomRight, (1520, 420)),
            (Auto, (1520, 60)),
        ] {
            assert_eq!(placement.origin(work, 20, (380, 600)), expected);
        }
        // Taller and wider than the work area: pinned to its top-left.
        for placement in PopupPlacement::ALL {
            assert_eq!(placement.origin(work, 20, (3000, 2000)), (0, 40));
        }
    }

    #[test]
    fn popup_placement_auto_is_windows_only_and_roundtrips() {
        assert_eq!(
            PopupPlacement::choices().contains(&PopupPlacement::Auto),
            cfg!(windows)
        );
        assert_eq!(
            PopupPlacement::Auto.resolved() == PopupPlacement::Auto,
            cfg!(windows)
        );
        assert_eq!(
            PopupPlacement::BottomLeft.resolved(),
            PopupPlacement::BottomLeft
        );
        let defaults = Settings::default();
        assert_eq!(defaults.popup_floating, !cfg!(windows));
        assert!(PopupPlacement::choices().contains(&defaults.popup_placement));
        let settings = Settings {
            popup_placement: PopupPlacement::BottomCenter,
            ..Settings::default()
        };
        let restored: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(restored.popup_placement, PopupPlacement::BottomCenter);
    }

    fn id(kind: ProviderKind) -> ProviderId {
        ProviderId::primary(kind)
    }

    #[test]
    fn import_never_touches_the_source_file() {
        let dir = std::env::temp_dir().join(format!("minibar-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("old.toml");
        std::fs::write(&old, "version = 1\nhistory_retention_days = 9999\n").unwrap();
        let bad = dir.join("bad.toml");
        std::fs::write(&bad, "this is = = not toml").unwrap();
        let old_bytes = std::fs::read(&old).unwrap();
        let bad_bytes = std::fs::read(&bad).unwrap();

        let imported = Settings::read(&old).unwrap();
        assert!((1..=365).contains(&imported.history_retention_days));
        assert!(Settings::read(&bad).is_err());

        assert_eq!(std::fs::read(&old).unwrap(), old_bytes);
        assert_eq!(std::fs::read(&bad).unwrap(), bad_bytes);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "no backups");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn openrouter_usage_tracks_management_key_availability_without_overriding_opt_out() {
        let mut settings = Settings::default();
        let openrouter = id(ProviderKind::OpenRouter);
        settings.sync_openrouter_usage_availability(openrouter, false, false);
        assert!(!settings.usage_stats_provider_enabled(openrouter));
        assert!(settings.usage_stats_provider_enabled(id(ProviderKind::Codex)));

        settings.sync_openrouter_usage_availability(openrouter, false, true);
        assert!(settings.usage_stats_provider_enabled(openrouter));
        settings.set_usage_stats_provider_enabled(openrouter, false);
        // Refresh, replacement, or removal of one of several management keys
        // must preserve a manual opt-out while another key is still present.
        settings.sync_openrouter_usage_availability(openrouter, true, true);
        assert!(!settings.usage_stats_provider_enabled(openrouter));
        settings.set_usage_stats_provider_enabled(openrouter, true);
        settings.sync_openrouter_usage_availability(openrouter, true, false);
        assert!(!settings.usage_stats_provider_enabled(openrouter));
        settings.sync_openrouter_usage_availability(openrouter, false, true);
        assert!(settings.usage_stats_provider_enabled(openrouter));

        // Adding a key must not switch the global master toggle back on.
        settings.usage_stats_enabled = false;
        settings.sync_openrouter_usage_availability(openrouter, false, true);
        assert!(!settings.usage_stats_enabled);
    }

    #[test]
    fn openrouter_usage_is_unavailable_without_management_credentials_on_startup() {
        let settings = Settings::default();
        let openrouter = id(ProviderKind::OpenRouter);
        let account = settings
            .instance(openrouter)
            .unwrap()
            .openrouter
            .clone()
            .unwrap();
        assert!(!crate::providers::openrouter::has_management_key(
            std::slice::from_ref(&account)
        ));
        assert!(!settings.usage_stats_collection_enabled(openrouter));
        assert!(!settings.usage_stats_providers().contains(&openrouter));
        assert!(settings.usage_stats_collection_enabled(id(ProviderKind::Codex)));
        assert!(settings.usage_stats_collection_enabled(id(ProviderKind::Claude)));
    }

    #[test]
    fn migrates_v31_settings_with_popup_appearance_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(&path, "version = 31\n").unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();

        assert_eq!(loaded.version, SETTINGS_VERSION);
        assert_eq!(loaded.bottom_bar_size, BottomBarSize::Comfortable);
        assert_eq!(loaded.popup_corner_radius, PopupCornerRadius::Small);
        assert_eq!(
            loaded.popup_background_material,
            PopupBackgroundMaterial::Acrylic
        );
        assert_eq!(
            loaded.usage_refresh_interval,
            UsageRefreshInterval::Minutes15
        );
        assert!(loaded.usage_stats_enabled);
        let rewritten = fs::read_to_string(path).unwrap();
        assert!(rewritten.contains("bottom_bar_size = \"comfortable\""));
        assert!(rewritten.contains("popup_corner_radius = \"small\""));
        assert!(rewritten.contains("popup_background_material = \"acrylic\""));
        assert!(rewritten.contains("usage_refresh_interval = \"minutes15\""));
        assert!(rewritten.contains("usage_stats_enabled = true"));
    }

    #[test]
    fn active_thread_preferences_preserve_existing_defaults_and_persist_independently() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, format!("version = {SETTINGS_VERSION}\n")).unwrap();
        let mut settings = Settings::load_or_create(&path).unwrap();
        assert!(settings.active_threads_enabled && settings.show_active_threads_tab);
        assert!(!settings.hide_empty_threads_tab);
        for (enabled, tab, hide_empty) in [
            (true, true, true),
            (true, false, true),
            (false, false, false),
            (false, true, true),
            (true, true, false),
        ] {
            settings.active_threads_enabled = enabled;
            settings.show_active_threads_tab = tab;
            settings.hide_empty_threads_tab = hide_empty;
            settings.save(&path).unwrap();
            settings = Settings::read(&path).unwrap();
            assert_eq!(
                (
                    settings.active_threads_enabled,
                    settings.show_active_threads_tab,
                    settings.hide_empty_threads_tab,
                ),
                (enabled, tab, hide_empty)
            );
        }
    }

    #[test]
    fn existing_configs_default_to_grok_build_and_can_restore_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, format!("version = {SETTINGS_VERSION}\n")).unwrap();
        let mut settings = Settings::load_or_create(&path).unwrap();
        assert!(!settings.use_cursor_name);
        settings.use_cursor_name = true;
        settings.save(&path).unwrap();
        assert!(Settings::read(&path).unwrap().use_cursor_name);
    }

    #[test]
    fn retired_apple_popup_theme_loads_as_fluent_with_borders() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(
            &path,
            format!("version = {SETTINGS_VERSION}\npopup_theme = \"apple\"\n"),
        )
        .unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();

        assert_eq!(loaded.popup_theme, PopupTheme::Fluent);
        assert!(loaded.popup_borders);
    }

    #[test]
    fn usage_stats_provider_selection_defaults_enabled_and_round_trips() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        let openrouter = id(ProviderKind::OpenRouter);
        let mut settings = Settings::default();
        settings.set_usage_stats_provider_enabled(openrouter, false);
        assert!(!settings.usage_stats_provider_enabled(openrouter));
        assert!(settings.usage_stats_provider_enabled(id(ProviderKind::Codex)));
        settings.save(&path).unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();
        assert!(!loaded.usage_stats_provider_enabled(openrouter));
        assert!(loaded.usage_stats_provider_enabled(id(ProviderKind::Claude)));

        let mut reenabled = loaded;
        reenabled.set_usage_stats_provider_enabled(openrouter, true);
        assert!(reenabled.usage_stats_provider_enabled(openrouter));
        assert!(reenabled.instance(openrouter).unwrap().usage_stats);
    }

    #[test]
    fn migrates_legacy_usage_cards_to_the_classic_home_layout() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(
            &path,
            "version = 38\ncompact_usage_cards = false\n\n[popup_home_card_layouts]\ncodex = \"rings\"\n",
        )
        .unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();

        assert_eq!(loaded.version, SETTINGS_VERSION);
        let layout = |kind: ProviderKind| loaded.popup_home_card_layouts.get(kind.id()).copied();
        // A layout chosen before keeps winning over the old switch.
        assert_eq!(layout(ProviderKind::Codex), Some(HomeCardLayout::Rings));
        assert_eq!(layout(ProviderKind::Claude), Some(HomeCardLayout::Classic));
        assert!(
            !fs::read_to_string(path)
                .unwrap()
                .contains("compact_usage_cards")
        );

        let compact = directory.path().join("compact.toml");
        fs::write(&compact, "version = 39\ncompact_usage_cards = true\n").unwrap();
        let loaded = Settings::load_or_create(&compact).unwrap();
        assert!(loaded.popup_home_card_layouts.is_empty());
    }

    #[test]
    fn migrates_v35_settings_with_usage_and_forced_reset_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(&path, "version = 35\n").unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();

        assert_eq!(loaded.version, SETTINGS_VERSION);
        assert!(loaded.usage_stats_provider_enabled(id(ProviderKind::OpenRouter)));
        let raw = fs::read_to_string(path).unwrap();
        // The exclusion list became a per-instance switch.
        assert!(!raw.contains("usage_stats_excluded_providers"));
        assert!(raw.contains("usage_stats = true"));
        assert_eq!(
            loaded.reset_announcement_refresh_interval,
            ResetAnnouncementRefreshInterval::Hour1
        );
        assert!(loaded.notifications.forced_reset_feed_enabled);
        assert!(loaded.notifications.forced_reset_notifications);
    }

    #[test]
    fn migrates_v28_popup_visibility_from_legacy_toggles() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(
            &path,
            r"
version = 28
show_banked_resets = false
show_usage_stats = false
",
        )
        .unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();
        assert_eq!(loaded.version, SETTINGS_VERSION);
        assert!(
            !loaded
                .popup_visibility
                .is_visible("codex.resets", PopupSurface::HomeTab, true)
        );
        assert!(!loaded.popup_visibility.is_visible(
            "codex.usage",
            PopupSurface::ProviderTab,
            true
        ));
        assert!(!loaded.popup_visibility.is_visible(
            "cursor.allModels",
            PopupSurface::HomeTab,
            true
        ));
        assert!(!loaded.popup_visibility.is_visible(
            "cursor.allModels",
            PopupSurface::ProviderTab,
            true
        ));
    }

    #[test]
    fn driver_home_visibility_follows_its_bricks() {
        let mut visibility = PopupVisibility::build_defaults();
        assert!(visibility.is_visible("codex.session", PopupSurface::HomeTab, true));
        assert!(visibility.driver_visible_on_home(ProviderKind::Codex));
        for brick in crate::providers::registry::catalog_brick_ids(ProviderKind::Codex) {
            let tab = visibility.visibility_for(&brick).provider_tab;
            visibility.set_brick(brick, false, tab);
        }
        assert!(!visibility.driver_visible_on_home(ProviderKind::Codex));
        assert!(visibility.is_visible("codex.session", PopupSurface::ProviderTab, true));
        assert!(visibility.driver_visible_on_home(ProviderKind::Claude));
    }

    #[test]
    fn popup_cards_are_chosen_per_instance() {
        let mut visibility = PopupVisibility::build_defaults();
        visibility.set_instance_brick("claude", "claude.session", false, true);
        assert!(!visibility.is_visible_for_instance(
            "claude",
            "claude.session",
            PopupSurface::HomeTab,
            true
        ));
        // A sibling instance keeps the driver default.
        assert!(visibility.is_visible_for_instance(
            "claude-work",
            "claude.session",
            PopupSurface::HomeTab,
            true
        ));
        assert!(visibility.is_visible("claude.session", PopupSurface::HomeTab, true));

        assert!(visibility.retain_instances(&["claude-work"]));
        assert!(visibility.instances.is_empty());
    }

    #[test]
    fn popup_cards_for_groups_are_independent_of_instances_and_round_trip() {
        let mut visibility = PopupVisibility::build_defaults();
        let group_key = HomeWidgetId::group(ProviderKind::Antigravity, None);
        assert!(visibility.group_visible_on_home(group_key.id(), ProviderKind::Antigravity, true));
        assert!(visibility.is_visible_for_group(
            group_key.id(),
            "antigravity.thirdParty",
            PopupSurface::HomeTab,
            true,
        ));

        // Instance overrides must not alter group visibility and vice versa.
        visibility.set_instance_brick("antigravity", "antigravity.gemini", false, true);
        assert!(visibility.is_visible_for_group(
            group_key.id(),
            "antigravity.gemini",
            PopupSurface::HomeTab,
            true,
        ));

        visibility.set_group_brick(group_key.id(), "antigravity.thirdParty", false, true);
        assert!(!visibility.is_visible_for_group(
            group_key.id(),
            "antigravity.thirdParty",
            PopupSurface::HomeTab,
            true,
        ));
        assert!(visibility.is_visible_for_instance(
            "antigravity",
            "antigravity.thirdParty",
            PopupSurface::HomeTab,
            true,
        ));

        // Usage only keeps group_visible_on_home alive when include_usage is true.
        for brick_id in PopupVisibility::group_catalog_brick_ids(ProviderKind::Antigravity) {
            let show =
                brick_id == crate::providers::registry::usage_brick_id(ProviderKind::Antigravity);
            visibility.set_group_brick(group_key.id(), brick_id, show, true);
        }
        assert!(visibility.group_visible_on_home(group_key.id(), ProviderKind::Antigravity, true));
        assert!(!visibility.group_visible_on_home(
            group_key.id(),
            ProviderKind::Antigravity,
            false
        ));

        // Additional runtime bricks in group scope keep the group visible on Home.
        let additional = crate::providers::registry::additional_limit_brick_id(
            ProviderKind::Antigravity,
            "runtime_lane",
        );
        visibility.set_group_brick(group_key.id(), &additional, true, true);
        assert!(visibility.group_visible_on_home(group_key.id(), ProviderKind::Antigravity, false));

        // Normalization keeps valid non-empty group keys and strips invalid/empty ones.
        visibility
            .groups
            .insert("group:antigravity:Empty".into(), BTreeMap::new());
        visibility.groups.insert(
            "not-a-group".into(),
            BTreeMap::from([(
                "antigravity.gemini".into(),
                PopupSurfaceVisibility::both(true),
            )]),
        );
        assert!(visibility.normalize());
        assert!(visibility.groups.contains_key(group_key.id()));
        assert!(!visibility.groups.contains_key("group:antigravity:Empty"));
        assert!(!visibility.groups.contains_key("not-a-group"));

        // Serialization omits empty groups, round-trips non-empty groups, and handles legacy TOML.
        let mut settings = Settings::default();
        let empty_toml = toml::to_string(&settings).unwrap();
        assert!(!empty_toml.contains("[popup_visibility.groups"));

        settings.popup_visibility = visibility.clone();
        let encoded = toml::to_string(&settings).unwrap();
        let decoded: Settings = toml::from_str(&encoded).unwrap();
        assert_eq!(decoded.popup_visibility.groups, visibility.groups);

        let legacy: PopupVisibility = toml::from_str("").unwrap();
        assert!(legacy.groups.is_empty());
    }

    #[test]
    fn group_combine_in_usage_defaults_false_and_round_trips() {
        let mut settings = Settings::default();
        assert!(!settings.combines_group_in_usage(ProviderKind::Antigravity, None));
        assert!(!settings.combines_group_in_usage(ProviderKind::Antigravity, Some("Work")));

        let default_toml = toml::to_string(&settings).unwrap();
        assert!(!default_toml.contains("group_combine_in_usage"));

        settings.set_group_combine_in_usage(ProviderKind::Antigravity, None, true);
        assert!(settings.combines_group_in_usage(ProviderKind::Antigravity, None));
        assert!(!settings.combines_group_in_usage(ProviderKind::Antigravity, Some("Work")));

        let encoded = toml::to_string(&settings).unwrap();
        assert!(encoded.contains("group_combine_in_usage"));
        let decoded: Settings = toml::from_str(&encoded).unwrap();
        assert!(decoded.combines_group_in_usage(ProviderKind::Antigravity, None));

        settings.set_group_combine_in_usage(ProviderKind::Antigravity, None, false);
        assert!(!settings.combines_group_in_usage(ProviderKind::Antigravity, None));
        assert!(settings.group_combine_in_usage.is_empty());

        let legacy: Settings = toml::from_str("version = 39\n").unwrap();
        assert!(!legacy.combines_group_in_usage(ProviderKind::Antigravity, None));
    }

    #[test]
    fn absorbs_runtime_additional_limits_into_popup_visibility() {
        let mut settings = Settings::default();
        let brick_id = crate::providers::registry::additional_limit_brick_id(
            ProviderKind::Claude,
            "seven_day_runtime_lane",
        );
        assert!(!settings.popup_visibility.bricks.contains_key(&brick_id));

        let limits = crate::quota::limits::ProviderLimits::from_entries([(
            id(ProviderKind::Claude),
            crate::quota::limits::RateLimits {
                additional_limits: vec![crate::quota::limits::AdditionalLimit {
                    id: "seven_day_runtime_lane".into(),
                    title: "Runtime Lane".into(),
                    window: crate::quota::limits::LimitWindow {
                        used_percent: Some(1),
                        ..Default::default()
                    },
                }],
                ..Default::default()
            },
        )]);
        assert!(settings.popup_visibility.absorb_discovered_bricks(&limits));
        assert!(
            settings
                .popup_visibility
                .is_visible(&brick_id, PopupSurface::HomeTab, true)
        );
        assert!(!settings.popup_visibility.absorb_discovered_bricks(&limits));
    }

    #[test]
    fn zen_cannot_create_a_fake_tray_metric_widget() {
        assert!(TrayWidget::for_provider(id(ProviderKind::OpenCodeZen)).is_app_icon());
        assert!(TrayWidget::custom_for_provider(id(ProviderKind::OpenCodeZen)).is_app_icon());
    }

    #[test]
    fn round_trips_through_disk() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        let expected = Settings {
            bottom_bar_size: BottomBarSize::Compact,
            popup_corner_radius: PopupCornerRadius::Large,
            popup_background_material: PopupBackgroundMaterial::Solid,
            popup_theme: PopupTheme::VsCode,
            popup_vscode_theme: Some("acme.night.night".into()),
            ..Default::default()
        };
        expected.save(&path).unwrap();
        assert_eq!(Settings::load_or_create(&path).unwrap(), expected);
    }

    #[test]
    fn auto_activation_pause_normalizes_days_and_times() {
        let mut pause = AutoActivationPause {
            id: String::new(),
            provider_id: ProviderKind::Claude.id().into(),
            weekdays: vec![6, 8, 5, 5],
            start_time_minutes: u16::MAX,
            end_time_minutes: u16::MAX,
            enabled: true,
        };

        assert!(pause.normalize());
        assert_eq!(pause.weekdays, vec![5, 6]);
        assert_eq!(pause.start_time_minutes, 23 * 60 + 59);
        assert_eq!(pause.end_time_minutes, 23 * 60 + 59);
        assert!(!pause.id.is_empty());
    }

    #[test]
    fn migrates_pre_versioned_settings_and_rewrites_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(
            &path,
            r"
automatic_activation = false
start_at_login = true
history_retention_days = 30
check_for_updates = false
tray_widgets = []
",
        )
        .unwrap();

        let migrated = Settings::load_or_create(&path).unwrap();
        assert_eq!(migrated.version, SETTINGS_VERSION);
        assert!(
            migrated
                .instances
                .iter()
                .all(|instance| !instance.auto_activation)
        );
        assert!(migrated.start_at_login);
        assert!(migrated.show_usage_pace);
        assert!(
            migrated
                .popup_visibility
                .is_visible("codex.resets", PopupSurface::HomeTab, true)
        );
        assert!(migrated.popup_visibility.is_visible(
            "codex.usage",
            PopupSurface::ProviderTab,
            true
        ));
        assert!(migrated.show_total_spend_on_all_tab);
        assert_eq!(
            migrated.total_spend_presentation,
            TotalSpendPresentation::Donut
        );
        assert_eq!(migrated.total_spend_period, TotalSpendPeriod::ThirtyDays);
        assert_eq!(migrated.history_retention_days, 30);
        assert!(
            fs::read_to_string(path)
                .unwrap()
                .contains(&format!("version = {SETTINGS_VERSION}"))
        );
    }

    #[test]
    fn migrates_the_previous_ninety_day_default_to_thirty_days() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(&path, "version = 4\nhistory_retention_days = 90\n").unwrap();

        let migrated = Settings::load_or_create(&path).unwrap();
        assert_eq!(migrated.version, SETTINGS_VERSION);
        assert_eq!(migrated.history_retention_days, 30);
    }

    #[test]
    fn time_format_toml_names_round_trip() {
        for (raw, expected) in [
            ("hour_12", TimeFormat::Hour12),
            ("hour12", TimeFormat::Hour12),
            ("hour_24", TimeFormat::Hour24),
            ("hour24", TimeFormat::Hour24),
        ] {
            let parsed: TimeFormat = toml::Value::String(raw.into()).try_into().unwrap();
            assert_eq!(parsed, expected);
        }
        // toml 0.9 refuses to emit a bare value as a document; round-trip the
        // rename through Value instead of toml::to_string(&enum).
        let encoded = toml::Value::try_from(TimeFormat::Hour24).unwrap();
        assert_eq!(encoded.as_str(), Some("hour_24"));
    }

    #[test]
    fn time_format_clocks_match_12_and_24_hour() {
        use chrono::TimeZone;
        let at = chrono::NaiveDate::from_ymd_opt(2026, 8, 30)
            .and_then(|date| date.and_hms_opt(15, 4, 7))
            .and_then(|naive| Local.from_local_datetime(&naive).single())
            .expect("stable local afternoon");
        assert_eq!(TimeFormat::Hour24.format_hm(at), "15:04");
        assert_eq!(TimeFormat::Hour12.format_hm(at), "3:04 PM");
        assert_eq!(TimeFormat::Hour24.format_hms(at), "15:04:07");
        assert_eq!(TimeFormat::Hour12.format_hms(at), "3:04:07 PM");
        assert_eq!(TimeFormat::Hour24.format_hour_label(at), "15:00");
        assert_eq!(TimeFormat::Hour12.format_hour_label(at), "3 PM");
        assert_eq!(TimeFormat::Hour24.format_stacked_hm(at), "15\n04");
        assert_eq!(TimeFormat::Hour12.format_stacked_hm(at), "3\n04");
    }

    #[test]
    fn migrates_missing_time_format_from_windows() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(
            &path,
            r#"
version = 29
[providers]
enabled = ["codex", "claude"]
"#,
        )
        .unwrap();

        let migrated = Settings::load_or_create(&path).unwrap();
        assert_eq!(migrated.time_format, TimeFormat::from_windows());
        assert!(migrated.is_enabled(id(ProviderKind::Codex)));
        assert!(migrated.is_enabled(id(ProviderKind::Claude)));
        let raw = fs::read_to_string(path).unwrap();
        assert!(raw.contains("time_format"));
        assert!(raw.contains(migrated.time_format.as_str()));
    }

    #[test]
    fn migrates_combined_usage_toggle_to_total_spend_toggle() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(
            &path,
            "version = 14\nshow_combined_usage_on_all_tab = false\n",
        )
        .unwrap();

        let migrated = Settings::load_or_create(&path).unwrap();
        assert!(!migrated.show_total_spend_on_all_tab);
        let rewritten = fs::read_to_string(path).unwrap();
        assert!(rewritten.contains("show_total_spend_on_all_tab = false"));
        assert!(!rewritten.contains("show_combined_usage_on_all_tab"));
    }

    #[test]
    fn migrates_single_claude_selection_to_the_provider_toggle_list() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(&path, "version = 7\nprovider = 'claude'\n").unwrap();

        let migrated = Settings::load_or_create(&path).unwrap();
        assert!(!migrated.is_enabled(id(ProviderKind::Codex)));
        assert!(migrated.is_enabled(id(ProviderKind::Claude)));
        assert!(
            fs::read_to_string(path)
                .unwrap()
                .contains(&format!("version = {SETTINGS_VERSION}"))
        );
    }

    #[test]
    fn accepts_newer_settings_versions_and_ignores_unknown_options() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(
            &path,
            "version = 999\nfuture_option = true\nhistory_retention_days = 30\n",
        )
        .unwrap();
        let settings = Settings::load_or_create(&path).unwrap();
        assert_eq!(settings.version, 999);
        assert_eq!(settings.history_retention_days, 30);
    }

    #[test]
    fn validates_retention_range() {
        let settings = Settings {
            history_retention_days: 0,
            ..Settings::default()
        };
        assert!(settings.validate().is_err());
    }

    #[test]
    fn migrates_v27_settings_to_one_openrouter_instance() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(&path, "version = 27\n").unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();

        assert_eq!(loaded.version, SETTINGS_VERSION);
        let openrouter = loaded
            .instances
            .iter()
            .filter(|instance| instance.driver == ProviderKind::OpenRouter)
            .collect::<Vec<_>>();
        assert_eq!(openrouter.len(), 1);
        assert!(openrouter[0].is_primary());
        assert!(openrouter[0].openrouter.is_some());
        assert!(
            !fs::read_to_string(path)
                .unwrap()
                .contains("openrouter_accounts")
        );
    }

    #[test]
    fn round_trips_openrouter_instance_metadata_and_key_ids() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        let mut settings = Settings::default();
        let mut work = settings.new_instance(ProviderKind::OpenRouter, "Work account");
        work.openrouter.as_mut().unwrap().api_key_ids = vec!["key-a".into(), "key-b".into()];
        work.openrouter
            .as_mut()
            .unwrap()
            .api_key_names
            .insert("key-a".into(), "Laptop".into());
        let provider = settings.add_instance(work.clone());
        settings.save(&path).unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();

        let saved = loaded.instance(provider).unwrap();
        assert_eq!(saved.openrouter, work.openrouter);
        assert_eq!(saved.name, "Work account");
    }

    #[test]
    fn popup_layout_fields_default_per_platform_and_round_trip() {
        let mut settings: Settings = toml::from_str("onboarding_completed = true").unwrap();
        assert_eq!(settings.popup_floating, !cfg!(windows));
        assert!(settings.popup_position.is_none());
        assert_eq!(settings.popup_height_dip, None);
        assert!(settings.show_popup_action_bar);
        assert!(!settings.popup_two_columns);
        settings.popup_height_dip = Some(900);
        settings.popup_floating = true;
        settings.popup_pinned = true;
        settings.popup_position = Some(PopupPosition {
            monitor: r"\\.\DISPLAY2".into(),
            x_dip: 140,
            y_dip: 220,
            screen_x: -1800,
            screen_y: 330,
        });
        settings.show_popup_action_bar = false;
        settings.popup_two_columns = true;
        let right = vec![
            HomeWidgetId::total_spend(),
            HomeWidgetId::provider(id(ProviderKind::Claude)),
        ];
        settings.popup_home_right_column = Some(right.clone());
        for instance in &mut settings.instances {
            instance.enabled = false;
        }
        let restored: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(restored, settings);
        // Hidden instances keep their column.
        assert_eq!(restored.popup_home_right_column, Some(right));
    }

    #[test]
    fn popup_pin_is_the_single_source_for_legacy_always_on_top_settings() {
        for pinned in [false, true] {
            for legacy_topmost in [false, true] {
                let settings: Settings = toml::from_str(&format!(
                    "popup_pinned = {pinned}\npopup_always_on_top = {legacy_topmost}"
                ))
                .unwrap();
                assert_eq!(settings.popup_pinned, pinned);
                let saved = toml::to_string(&settings).unwrap();
                assert!(!saved.contains("popup_always_on_top"));
                let restored: Settings = toml::from_str(&saved).unwrap();
                assert_eq!(restored.popup_pinned, pinned);
            }
        }
    }

    #[test]
    fn instances_reorder_within_the_shared_order() {
        let mut settings = Settings::default();
        let (codex, cursor) = (id(ProviderKind::Codex), id(ProviderKind::Cursor));
        settings.set_enabled(codex, true);
        settings.set_enabled(cursor, true);
        assert_eq!(settings.enabled_providers(), vec![codex, cursor]);
        assert!(settings.reorder_providers(cursor, codex, &[codex, cursor]));
        assert_eq!(settings.enabled_providers(), vec![cursor, codex]);
        assert!(settings.reorder_providers(cursor, codex, &[codex, cursor]));
        assert_eq!(settings.enabled_providers(), vec![codex, cursor]);
        let ids = settings
            .instances
            .iter()
            .rev()
            .map(|instance| instance.id.clone())
            .collect::<Vec<_>>();
        assert!(settings.apply_instance_order(&ids));
        assert_eq!(settings.instances.last().unwrap().id, "codex");
        assert!(!settings.apply_instance_order(&ids));
    }

    #[test]
    fn provider_drag_preserves_hidden_slots_for_every_membership_and_pair() {
        let defaults = Settings::default();
        let original = defaults.provider_ids();
        // Every from/to pair runs per mask, so fewer memberships than the
        // other combination tests: each alone, pairs, all, none and every
        // subset of the first eight.
        for mask in crate::providers::instances::test_masks_with(original.len(), 8) {
            let visible: Vec<_> = original
                .iter()
                .enumerate()
                .filter(|(index, _)| mask & (1 << index) != 0)
                .map(|(_, provider)| *provider)
                .collect();
            for from in &original {
                for to in &original {
                    let mut settings = defaults.clone();
                    let changed = settings.reorder_providers(*from, *to, &visible);
                    let expected_change =
                        from != to && visible.contains(from) && visible.contains(to);
                    assert_eq!(changed, expected_change);
                    let mut expected_visible = visible.clone();
                    if expected_change {
                        let from_index = expected_visible.iter().position(|p| p == from).unwrap();
                        let to_index = expected_visible.iter().position(|p| p == to).unwrap();
                        let provider = expected_visible.remove(from_index);
                        expected_visible.insert(to_index, provider);
                    }
                    let order = settings.provider_ids();
                    assert_eq!(
                        order
                            .iter()
                            .copied()
                            .filter(|provider| visible.contains(provider))
                            .collect::<Vec<_>>(),
                        expected_visible
                    );
                    for (index, provider) in original.iter().enumerate() {
                        if !visible.contains(provider) {
                            assert_eq!(&order[index], provider);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn provider_drag_order_round_trips_without_resetting_visibility() {
        let mut settings = Settings::default();
        settings
            .popup_visibility
            .set_brick("codex.session", false, true);
        settings
            .instance_mut(id(ProviderKind::Claude))
            .unwrap()
            .show_on_home = false;
        let visibility = settings.popup_visibility.clone();
        let all = settings.provider_ids();
        assert!(settings.reorder_providers(id(ProviderKind::Grok), id(ProviderKind::Codex), &all));
        let encoded = toml::to_string(&settings).unwrap();
        let decoded: Settings = toml::from_str(&encoded).unwrap();
        assert_eq!(decoded.provider_ids(), settings.provider_ids());
        assert_eq!(decoded.popup_visibility, visibility);
        assert!(
            !decoded
                .instance(id(ProviderKind::Claude))
                .unwrap()
                .show_on_home
        );
    }

    #[test]
    fn loading_preserves_a_widget_for_a_disabled_provider() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        let mut stale = Settings {
            tray_widgets: vec![TrayWidget::default_user_widget()],
            ..Settings::default()
        };
        stale.set_enabled(id(ProviderKind::Claude), true);
        stale.save(&path).unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();

        assert_eq!(
            loaded.tray_widgets[0].indicators[0].provider(),
            Some(id(ProviderKind::Codex))
        );
        assert!(
            fs::read_to_string(path)
                .unwrap()
                .contains("provider = \"codex\"")
        );
    }

    #[test]
    fn unknown_provider_and_metric_ids_round_trip_without_data_loss() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        let mut settings = Settings {
            version: SETTINGS_VERSION,
            ..Default::default()
        };
        let mut widget = TrayWidget::custom_for_provider(id(ProviderKind::Codex));
        widget.indicators[0].provider_id = "future-provider".into();
        widget.indicators[0].metric_id = "future-provider.daily".into();
        settings.tray_widgets.push(widget);
        settings.save(&path).unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();

        assert_eq!(
            loaded.tray_widgets[0].indicators[0].provider_id,
            "future-provider"
        );
        assert_eq!(
            loaded.tray_widgets[0].indicators[0].metric_id,
            "future-provider.daily"
        );
    }

    #[test]
    fn migrates_v19_tray_widgets_to_ordered_indicators() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(
            &path,
            r#"version = 19
popup_order = ["total_spend", "claude", "codex", "cursor"]
tray_widgets = [{ provider = "claude", source = "combined", presentation = "stacked_numbers", limit_value = "used" }]

[providers]
codex_enabled = false
claude_enabled = true
cursor_enabled = false
"#,
        )
        .unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();

        assert_eq!(loaded.enabled_providers(), vec![id(ProviderKind::Claude)]);
        assert_eq!(loaded.tray_widgets.len(), 1);
        assert_eq!(loaded.tray_widgets[0].id, "legacy-tray-0");
        assert_eq!(loaded.tray_widgets[0].indicators.len(), 2);
        assert_eq!(
            loaded.tray_widgets[0].indicators[0].metric_id,
            "claude.session"
        );
        assert_eq!(
            loaded.tray_widgets[0].indicators[1].metric_id,
            "claude.weekly"
        );
        assert_eq!(
            loaded.tray_widgets[0].indicators[0].limit_value,
            LimitValue::Used
        );
    }

    #[test]
    fn migrates_v20_widget_color_onto_each_indicator() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(
            &path,
            r#"version = 20
tray_widgets = [
  { id = "tray-1", kind = "limits", presentation = "stacked_numbers", color_mode = "provider",
    indicators = [
      { provider = "codex", metric_id = "codex.session", limit_value = "remaining" },
      { provider = "claude", metric_id = "claude.session", limit_value = "used" }
    ] }
]
"#,
        )
        .unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();

        assert_eq!(loaded.version, SETTINGS_VERSION);
        assert_eq!(loaded.tray_widgets.len(), 1);
        assert_eq!(
            loaded.tray_widgets[0].indicators[0].color_mode,
            TrayColorMode::Provider
        );
        assert_eq!(
            loaded.tray_widgets[0].indicators[1].color_mode,
            TrayColorMode::Provider
        );
    }

    #[test]
    fn loads_current_version_with_legacy_tray_widgets_missing_source() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(
            &path,
            r#"version = 21
start_at_login = false
tray_widgets = [{ provider = "claude", presentation = "stacked_numbers", limit_value = "used" }]

[providers]
enabled = ["claude"]
"#,
        )
        .unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();
        assert!(!loaded.start_at_login);
        assert_eq!(loaded.tray_widgets.len(), 1);
        assert_eq!(
            loaded.tray_widgets[0].indicators[0].metric_id,
            "claude.session"
        );
        assert_eq!(
            loaded.tray_widgets[0].indicators[0].limit_value,
            LimitValue::Used
        );
    }

    #[test]
    fn version_one_tray_widget_keeps_its_single_metric() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(
            &path,
            "version = 1
tray_widgets = [{ metric = \"primary_remaining\" }]
",
        )
        .unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();
        let metrics: Vec<_> = loaded.tray_widgets[0]
            .indicators
            .iter()
            .map(|indicator| indicator.metric_id.as_str())
            .collect();
        assert_eq!(metrics, ["codex.session"]);
    }

    #[test]
    fn resets_invalid_tray_widgets_without_failing_startup() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(
            &path,
            r#"version = 21
start_at_login = false
tray_widgets = ["completely-wrong"]

[providers]
enabled = ["codex"]
"#,
        )
        .unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();
        assert!(!loaded.start_at_login);
        assert!(loaded.tray_widgets.is_empty());
        assert!(loaded.is_enabled(id(ProviderKind::Codex)));
    }

    fn settings_from_a_newer_build() -> String {
        format!(
            r#"version = {SETTINGS_VERSION}
onboarding_completed = true
start_at_login = false
game_mode = "a-mode-from-the-future"

[[instances]]
id = "codex"
driver = "codex"
name = "Codex"
enabled = true
badge = "W"

[[instances]]
id = "future-provider"
driver = "future_provider"
name = "Future"
enabled = true

[instances.source]
kind = "config_folder"

[[instances]]
id = "claude"
driver = "claude"
name = "Claude"
enabled = true
"#
        )
    }

    #[test]
    fn skips_entries_from_a_newer_build_instead_of_resetting() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(&path, settings_from_a_newer_build()).unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();
        let instances = loaded
            .instances
            .iter()
            .map(|instance| (instance.id.as_str(), instance.badge.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(instances, [("codex", "W"), ("claude", "")]);
        assert!(!loaded.start_at_login);
        assert_eq!(loaded.game_mode, GameMode::default());
        assert!(!path.with_extension("toml.corrupt").exists());
        assert_eq!(
            loaded.unknown_entries.describe(),
            ["game_mode", "instances[]"]
        );
    }

    #[test]
    fn saving_keeps_entries_from_a_newer_build() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(&path, settings_from_a_newer_build()).unwrap();

        let mut loaded = Settings::load_or_create(&path).unwrap();
        loaded.start_at_login = true;
        loaded.game_mode = GameMode::Always;
        loaded.save(&path).unwrap();

        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(r#"driver = "future_provider""#));
        // A value this build writes is the user's current choice.
        assert!(!saved.contains("a-mode-from-the-future"));
        let reloaded = Settings::load_or_create(&path).unwrap();
        assert!(reloaded.start_at_login);
        assert_eq!(reloaded.game_mode, GameMode::Always);
        assert_eq!(reloaded.instances.len(), 2);
        assert_eq!(reloaded.unknown_entries.describe(), ["instances[]"]);

        let mut future: toml::Value = toml::from_str(&saved).unwrap();
        let instances = future["instances"].as_array().unwrap();
        let restored = instances
            .iter()
            .find(|instance| instance["id"].as_str() == Some("future-provider"))
            .unwrap();
        assert_eq!(restored["source"]["kind"].as_str(), Some("config_folder"));
        // Saving again must not duplicate the preserved instance.
        reloaded.save(&path).unwrap();
        future = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(future["instances"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn recreates_defaults_for_unparseable_settings() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(&path, "this is not { valid toml").unwrap();

        let loaded = Settings::load_or_create(&path).unwrap();
        assert_eq!(loaded.version, SETTINGS_VERSION);
        assert!(loaded.onboarding_completed);
        assert!(path.with_extension("toml.corrupt").exists());
    }

    #[test]
    fn corrupt_recovery_keeps_original_bytes_and_persists_usable_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        let corrupt = "version = [\nthis is not TOML";
        fs::write(&path, corrupt).unwrap();
        let recovered = Settings::load_or_create(&path).unwrap();
        assert_eq!(
            fs::read_to_string(path.with_extension("toml.corrupt")).unwrap(),
            corrupt
        );
        let saved = fs::read_to_string(&path).unwrap();
        let reloaded = Settings::load_or_create(&path).unwrap();
        assert_eq!(
            toml::to_string(&recovered).unwrap(),
            toml::to_string(&reloaded).unwrap()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), saved);
        assert!(reloaded.onboarding_completed);
    }

    #[test]
    fn importing_legacy_or_corrupt_files_never_rewrites_or_creates_backups() {
        for (raw, valid) in [
            (
                "automatic_activation = false\nstart_at_login = true\ntray_widgets = []\n",
                true,
            ),
            ("version = [broken", false),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("import.toml");
            fs::write(&path, raw).unwrap();
            let result = Settings::read(&path);
            assert_eq!(result.is_ok(), valid);
            if let Ok(settings) = result {
                assert_eq!(settings.version, SETTINGS_VERSION);
                assert!(settings.start_at_login);
                assert!(
                    settings
                        .instances
                        .iter()
                        .all(|instance| !instance.auto_activation)
                );
            }
            assert_eq!(fs::read_to_string(&path).unwrap(), raw);
            assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn future_unknown_scalars_do_not_reset_known_preferences_on_roundtrip() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(&path, format!(
            "version = {}\nstart_at_login = true\ncheck_for_updates = false\nfuture_option = 'new-value'\n",
            SETTINGS_VERSION + 1
        )).unwrap();
        let settings = Settings::load_or_create(&path).unwrap();
        assert!(settings.start_at_login);
        assert!(!settings.check_for_updates);
        settings.save(&path).unwrap();
        let reloaded = Settings::load_or_create(&path).unwrap();
        assert!(reloaded.start_at_login);
        assert!(!reloaded.check_for_updates);
    }

    #[test]
    fn tray_indicators_keep_a_key_scope() {
        let indicator = TrayIndicator::for_key(
            ProviderId::primary(ProviderKind::OpenCodeGo),
            "key-a",
            "opencode-go.weekly",
        );
        let encoded = toml::to_string(&indicator).unwrap();
        assert!(encoded.contains("key_id = \"key-a\""));
        let loaded: TrayIndicator = toml::from_str(&encoded).unwrap();
        assert_eq!(loaded, indicator);

        // Instance-wide indicators stay key-less and keep their old shape.
        let plain = TrayIndicator::new(ProviderId::primary(ProviderKind::Codex), "codex.session");
        let plain_encoded = toml::to_string(&plain).unwrap();
        assert!(!plain_encoded.contains("key_id"));
        assert!(!plain_encoded.contains("account_group"));
    }

    #[test]
    fn tray_indicators_keep_an_account_group_scope() {
        let shared = TrayIndicator::for_group(ProviderKind::Antigravity, "", "antigravity.gemini");
        let encoded = toml::to_string(&shared).unwrap();
        assert!(encoded.contains("account_group"));
        let loaded: TrayIndicator = toml::from_str(&encoded).unwrap();
        assert_eq!(loaded, shared);
        assert_eq!(loaded.group(), Some((ProviderKind::Antigravity, "")));
        assert_eq!(loaded.provider_kind(), Some(ProviderKind::Antigravity));

        let named =
            TrayIndicator::for_group(ProviderKind::Antigravity, "Team", "antigravity.thirdParty");
        let loaded_named: TrayIndicator =
            toml::from_str(&toml::to_string(&named).unwrap()).unwrap();
        assert_eq!(loaded_named, named);
        assert_eq!(
            loaded_named.group(),
            Some((ProviderKind::Antigravity, "Team"))
        );

        let mut maria = ProviderInstance::new(ProviderKind::Antigravity, "Maria");
        maria.id = "antigravity-maria".into();
        maria.enabled = true;
        let mut stacy = ProviderInstance::new(ProviderKind::Antigravity, "Stacy");
        stacy.id = "antigravity-stacy".into();
        stacy.enabled = false;
        stacy.account_group = "Team".into();
        let mut solo = ProviderInstance::new(ProviderKind::Antigravity, "Solo");
        solo.id = "antigravity-solo".into();
        solo.enabled = true;
        solo.standalone = true;
        let mut codex = ProviderInstance::primary(ProviderKind::Codex);

        let shared_only = TaskbarWidget {
            indicators: vec![shared.clone()],
            ..TaskbarWidget::for_provider(ProviderId::primary(ProviderKind::Antigravity))
        };
        assert!(shared_only.is_visible_for(&[maria.clone(), stacy.clone()]));
        assert!(!shared_only.is_visible_for(&[solo.clone(), stacy.clone()]));
        assert!(!shared_only.supports_pace_percentage());

        let named_only = TaskbarWidget {
            indicators: vec![named],
            ..TaskbarWidget::for_provider(ProviderId::primary(ProviderKind::Antigravity))
        };
        assert!(!named_only.is_visible_for(&[maria.clone(), stacy.clone()]));
        stacy.enabled = true;
        assert!(named_only.is_visible_for(&[maria.clone(), stacy.clone()]));

        let mixed = TaskbarWidget {
            indicators: vec![
                TrayIndicator::new(ProviderId::primary(ProviderKind::Codex), "codex.session"),
                shared,
            ],
            ..TaskbarWidget::for_provider(ProviderId::primary(ProviderKind::Codex))
        };
        assert!(mixed.supports_pace_percentage());
        assert!(mixed.is_visible_for(&[maria]));
        assert!(!mixed.is_visible_for(&[solo]));
        assert!(!mixed.is_visible_for(&[codex.clone()]));
        codex.enabled = true;
        assert!(mixed.is_visible_for(&[codex]));
    }

    #[test]
    fn show_account_count_defaults_true_and_supports_grouped_styles() {
        let agy = ProviderId::primary(ProviderKind::Antigravity);
        let codex = ProviderId::primary(ProviderKind::Codex);

        let plain = TaskbarWidget::for_provider(agy);
        assert!(plain.show_account_count);
        assert!(!plain.supports_account_count());
        let encoded_default = toml::to_string(&plain).unwrap();
        assert!(!encoded_default.contains("show_account_count"));

        let legacy: TaskbarWidget = toml::from_str(&encoded_default).unwrap();
        assert!(legacy.show_account_count);

        let mut all_accounts = plain.clone();
        all_accounts.all_accounts = true;
        assert!(all_accounts.supports_account_count());

        let mut shared_group = plain.clone();
        shared_group.account_group = Some((ProviderKind::Antigravity, String::new()));
        assert!(shared_group.supports_account_count());

        let mut named_group = plain.clone();
        named_group.account_group = Some((ProviderKind::Antigravity, "Work".into()));
        assert!(named_group.supports_account_count());

        let mut dials = shared_group.clone();
        dials.style = TaskbarWidgetStyle::Dials;
        assert!(!dials.supports_account_count());

        let mixed = TaskbarWidget {
            indicators: vec![
                TrayIndicator::new(codex, "codex.session"),
                TrayIndicator::for_group(ProviderKind::Antigravity, "", "antigravity.gemini"),
            ],
            ..TaskbarWidget::for_provider(codex)
        };
        assert!(mixed.supports_account_count());

        let mut disabled = shared_group;
        disabled.show_account_count = false;
        let saved = toml::to_string(&disabled).unwrap();
        assert!(saved.contains("show_account_count = false"));
        let restored: TaskbarWidget = toml::from_str(&saved).unwrap();
        assert!(!restored.show_account_count);
    }

    #[test]
    fn scheduled_activation_target_defaults_and_normalizes_by_provider_capability() {
        let legacy: ScheduledActivation = toml::from_str(
            r#"
id = "old-rule"
provider_id = "antigravity"
weekdays = [1]
time_minutes = 540
enabled = true
"#,
        )
        .unwrap();
        assert_eq!(legacy.target, ActivationTarget::Primary);
        assert!(!toml::to_string(&legacy).unwrap().contains("target"));

        let mut settings = Settings::default();
        let mut agy_schedule =
            ScheduledActivation::new(ProviderId::primary(ProviderKind::Antigravity));
        agy_schedule.target = ActivationTarget::Both;
        let mut codex_schedule = ScheduledActivation::new(ProviderId::primary(ProviderKind::Codex));
        codex_schedule.target = ActivationTarget::Secondary;
        settings.scheduled_activations = vec![agy_schedule, codex_schedule];
        assert!(settings.repair_inplace());
        assert_eq!(
            settings.scheduled_activations[0].target,
            ActivationTarget::Both
        );
        assert_eq!(
            settings.scheduled_activations[1].target,
            ActivationTarget::Primary
        );
        assert!(
            settings
                .instances
                .iter()
                .filter(|instance| instance.driver == ProviderKind::Antigravity)
                .all(|instance| !instance.auto_activation && !instance.auto_activation_secondary)
        );
    }
}
