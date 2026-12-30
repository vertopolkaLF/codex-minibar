//! Provider instances: independent copies of one provider driver.
//!
//! A [`ProviderKind`] is a *driver* (how limits are read). A
//! [`ProviderInstance`] is one configured copy of it with its own name, paths
//! and credentials, and [`ProviderId`] is the cheap key that identifies it in
//! workers, caches, popup tabs, tray indicators and Stream Deck actions.
//!
//! The first instance of a driver keeps the driver's legacy id (`claude`,
//! `codex`, ...), so persisted references written before instances existed
//! keep pointing at it.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, RwLock},
};

use serde::{Deserialize, Serialize};

use crate::providers::registry::ProviderKind;
use crate::settings::{LimitRefreshInterval, OpenCodeKeys, OpenRouterAccount};

/// Identity of one provider instance, `Copy` so it works as a cheap key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProviderId {
    kind: ProviderKind,
    id: &'static str,
}

impl std::fmt::Debug for ProviderId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.id)
    }
}

impl std::fmt::Display for ProviderId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.id)
    }
}

impl Default for ProviderId {
    fn default() -> Self {
        Self::primary(ProviderKind::default())
    }
}

impl From<ProviderKind> for ProviderId {
    fn from(kind: ProviderKind) -> Self {
        Self::primary(kind)
    }
}

/// Instance ids are few and live for the whole process, so each distinct id
/// is leaked once to keep [`ProviderId`] `Copy`.
fn intern(id: &str) -> &'static str {
    static INTERNED: LazyLock<Mutex<BTreeSet<&'static str>>> =
        LazyLock::new(|| Mutex::new(BTreeSet::new()));
    if let Some(kind) = ProviderKind::from_id(id) {
        return kind.id();
    }
    let mut interned = INTERNED.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(existing) = interned.get(id) {
        return existing;
    }
    let leaked: &'static str = Box::leak(id.to_owned().into_boxed_str());
    interned.insert(leaked);
    leaked
}

impl ProviderId {
    pub fn new(kind: ProviderKind, id: &str) -> Self {
        Self {
            kind,
            id: intern(id),
        }
    }

    /// The instance that inherits the driver's legacy id.
    pub const fn primary(kind: ProviderKind) -> Self {
        Self {
            kind,
            id: kind.id(),
        }
    }

    pub const fn kind(self) -> ProviderKind {
        self.kind
    }

    pub const fn id(self) -> &'static str {
        self.id
    }

    pub fn account_group(self) -> Option<String> {
        labels().get(self.id).and_then(|label| label.group.clone())
    }

    pub fn is_standalone(self) -> bool {
        labels().get(self.id).is_some_and(|label| label.standalone)
    }

    pub fn is_primary(self) -> bool {
        self.id == self.kind.id()
    }

    /// The user-visible instance name. Falls back to the driver name before
    /// settings were published (tests, early startup).
    pub fn display_name(self) -> String {
        labels()
            .get(self.id)
            .map(|label| self.kind.instance_label(&label.name).to_owned())
            .unwrap_or_else(|| self.kind.display_name().to_owned())
    }

    /// The badge drawn on the driver icon. `None` while this instance is the
    /// only enabled instance of its driver.
    pub fn badge(self) -> Option<Badge> {
        labels().get(self.id).and_then(|label| label.badge.clone())
    }

    /// `Claude · Work` when the driver has several enabled instances,
    /// otherwise just the instance name.
    pub fn qualified_name(self) -> String {
        let name = self.display_name();
        if self.badge().is_some() && name != self.kind.display_name() {
            format!("{} \u{00b7} {name}", self.kind.display_name())
        } else {
            name
        }
    }

    /// The display name of one tracked key, as last published. Keys are
    /// settings identities; the secret never reaches labels.
    pub fn key_name(self, key_id: &str) -> Option<String> {
        labels().get(self.id).and_then(|label| {
            label
                .keys
                .iter()
                .find(|(id, _)| id == key_id)
                .map(|(_, name)| name.clone())
        })
    }

    /// Resolves a persisted instance id against the published settings.
    /// Before settings are published, a primary id resolves to its driver and
    /// a generated `<driver>-…` id to that driver.
    pub fn lookup(id: &str) -> Option<Self> {
        labels()
            .get(id)
            .map(|label| Self::new(label.kind, id))
            .or_else(|| ProviderKind::from_id(id).map(Self::primary))
            .or_else(|| {
                ProviderKind::ALL
                    .into_iter()
                    .filter(|kind| {
                        id.strip_prefix(kind.id())
                            .is_some_and(|rest| rest.starts_with('-'))
                    })
                    .max_by_key(|kind| kind.id().len())
                    .map(|kind| Self::new(kind, id))
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Badge {
    pub text: String,
    pub color: BadgeColor,
}

#[derive(Clone, Debug)]
struct InstanceLabel {
    kind: ProviderKind,
    name: String,
    group: Option<String>,
    standalone: bool,
    badge: Option<Badge>,
    /// Tracked OpenCode Go keys, in settings order, with their display names.
    keys: Vec<(String, String)>,
}

static LABELS: LazyLock<RwLock<HashMap<&'static str, InstanceLabel>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

/// Every configured instance in display order with its enabled flag.
static ORDER: LazyLock<RwLock<Vec<(ProviderId, bool)>>> = LazyLock::new(|| RwLock::new(Vec::new()));

/// Configured instances in display order, as last published. Lets surfaces
/// without a settings copy (Stream Deck bridge) enumerate instances.
pub fn published_providers() -> Vec<ProviderId> {
    ORDER
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
        .map(|(provider, _)| *provider)
        .collect()
}

/// Enabled instances in display order, as last published.
pub fn published_enabled_providers() -> Vec<ProviderId> {
    ORDER
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
        .filter(|(_, enabled)| *enabled)
        .map(|(provider, _)| *provider)
        .collect()
}

fn labels() -> std::sync::RwLockReadGuard<'static, HashMap<&'static str, InstanceLabel>> {
    LABELS.read().unwrap_or_else(|error| error.into_inner())
}

/// Whether `instance` is told apart by its badge and driver-qualified name:
/// its driver has more than one enabled instance, so several of them show
/// side by side in the popup, the tray and the other surfaces.
pub fn shares_driver(instance: &ProviderInstance, instances: &[ProviderInstance]) -> bool {
    instances
        .iter()
        .filter(|other| other.enabled && other.driver == instance.driver)
        .count()
        > 1
}

/// Publishes names and badges for every configured instance. Called whenever
/// settings are loaded or changed so all surfaces label instances alike.
pub fn publish(instances: &[ProviderInstance]) {
    let next = instances
        .iter()
        .map(|instance| {
            (
                intern(&instance.id),
                InstanceLabel {
                    kind: instance.driver,
                    name: instance.display_name(),
                    group: instance.group_name().map(str::to_owned),
                    standalone: instance.is_standalone(),
                    badge: shares_driver(instance, instances).then(|| instance.badge()),
                    keys: instance
                        .opencode
                        .as_ref()
                        .map(|keys| {
                            keys.key_ids
                                .iter()
                                .enumerate()
                                .map(|(index, id)| {
                                    let name =
                                        keys.name_of(id).map(str::to_owned).unwrap_or_else(|| {
                                            crate::i18n::format(
                                                "key-39df89",
                                                &[("v0", (index + 1).to_string())],
                                            )
                                        });
                                    (id.clone(), name)
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                },
            )
        })
        .collect();
    *LABELS.write().unwrap_or_else(|error| error.into_inner()) = next;
    *ORDER.write().unwrap_or_else(|error| error.into_inner()) = instances
        .iter()
        .map(|instance| (instance.provider_id(), instance.enabled))
        .collect();
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BadgeColor {
    /// Neutral plate that follows the theme.
    #[default]
    Auto,
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Blue,
    Purple,
    Pink,
    /// User-picked color, packed as `0xRRGGBB`.
    Custom(u32),
}

impl BadgeColor {
    /// The presets offered next to the custom color.
    pub const PRESETS: [Self; 9] = [
        Self::Auto,
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Teal,
        Self::Blue,
        Self::Purple,
        Self::Pink,
    ];

    pub const fn custom(rgb: (u8, u8, u8)) -> Self {
        Self::Custom(((rgb.0 as u32) << 16) | ((rgb.1 as u32) << 8) | rgb.2 as u32)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => crate::i18n::tr("auto"),
            Self::Red => crate::i18n::tr("red"),
            Self::Orange => crate::i18n::tr("orange"),
            Self::Yellow => crate::i18n::tr("yellow"),
            Self::Green => crate::i18n::tr("green"),
            Self::Teal => crate::i18n::tr("teal"),
            Self::Blue => crate::i18n::tr("blue"),
            Self::Purple => crate::i18n::tr("purple"),
            Self::Pink => crate::i18n::tr("pink"),
            Self::Custom(_) => crate::i18n::tr("custom"),
        }
    }

    /// Plate color; `None` uses the theme's neutral plate.
    pub const fn rgb(self) -> Option<(u8, u8, u8)> {
        match self {
            Self::Auto => None,
            Self::Red => Some((0xF0, 0x2D, 0x35)),
            Self::Orange => Some((0xFB, 0x9A, 0x44)),
            Self::Yellow => Some((0xE2, 0xA3, 0x00)),
            Self::Green => Some((0x30, 0xA4, 0x6C)),
            Self::Teal => Some((0x12, 0xA5, 0x94)),
            Self::Blue => Some((0x00, 0x78, 0xD4)),
            Self::Purple => Some((0x8E, 0x4E, 0xC6)),
            Self::Pink => Some((0xD6, 0x40, 0x9F)),
            Self::Custom(packed) => Some(((packed >> 16) as u8, (packed >> 8) as u8, packed as u8)),
        }
    }

    /// Letter color on the plate: white on presets; black on light custom
    /// colors so they stay readable.
    pub fn text_rgb(self) -> Option<(u8, u8, u8)> {
        let (r, g, b) = self.rgb()?;
        let light = matches!(self, Self::Custom(_))
            && 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b) > 170.0;
        Some(if light {
            (0x1C, 0x1C, 0x1C)
        } else {
            (0xFF, 0xFF, 0xFF)
        })
    }
}

/// Where a Claude/Codex instance reads its login from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InstanceSource {
    /// `CLAUDE_CONFIG_DIR` / `CODEX_HOME`. `None` selects the standard folder
    /// for the primary instance and an app-managed folder for the others.
    ConfigFolder {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<PathBuf>,
    },
    /// A pasted Claude credential kept in protected storage (limits only).
    Manual,
}

impl Default for InstanceSource {
    fn default() -> Self {
        Self::ConfigFolder { path: None }
    }
}

/// One configured provider. Field order is the order written to settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderInstance {
    /// T3 Code instance currently backed by this login. Local IDs stay stable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t3_id: Option<String>,
    /// External accent for Auto. Keep the user's color choice independent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t3_accent: Option<u32>,
    pub id: String,
    pub driver: ProviderKind,
    pub name: String,
    /// Names are scoped to a driver. Empty puts this account in the driver's
    /// default shared group unless `standalone` is set.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub account_group: String,
    /// Keeps this account separate from the driver's default shared group.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub standalone: bool,
    pub enabled: bool,
    /// Empty derives the badge from the name.
    pub badge: String,
    pub badge_color: BadgeColor,
    pub show_on_home: bool,
    /// Shows this account as its own block on Home even while it belongs to a
    /// multi-account group whose combined overview is also available.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub show_individually_on_home: bool,
    pub auto_activation: bool,
    /// Secondary 5-hour pool auto-activation (Antigravity's Claude + GPT pool).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_activation_secondary: bool,
    /// Spend a banked reset credit shortly before it expires so it is not
    /// lost. The lead time is the global `Settings::auto_reset_lead`.
    pub auto_reset: bool,
    pub usage_stats: bool,
    /// Counts toward the machine-wide Usage tab and Home total spend. Off
    /// keeps collecting for this instance's own page.
    pub in_usage_overview: bool,
    /// How often quotas are read. `None` follows the driver's default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_interval: Option<LimitRefreshInterval>,
    /// Explicit CLI or app location. Empty keeps automatic discovery.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary_path: Option<PathBuf>,
    /// Independent desktop location for providers with both an app and CLI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_path: Option<PathBuf>,
    pub source: InstanceSource,
    /// Kiro reads three independent installations.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kiro_crew_path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kiro_cli_path: Option<PathBuf>,
    /// OpenRouter key identities; the key material lives in protected storage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub openrouter: Option<OpenRouterAccount>,
    /// OpenCode Go key identities; the key material lives in protected storage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opencode: Option<OpenCodeKeys>,
    /// Model queried when reading Groq rate-limit headers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groq_model: Option<String>,
    /// Advanced when this instance's credential changes so queued results from
    /// the replaced worker are rejected.
    pub credentials_revision: u64,
}

/// See [`ProviderInstance::source_key`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceKey {
    driver: ProviderKind,
    binary_path: Option<PathBuf>,
    app_path: Option<PathBuf>,
    source: InstanceSource,
    config_folder: Option<PathBuf>,
    kiro_crew_path: Option<PathBuf>,
    kiro_cli_path: Option<PathBuf>,
}

impl Default for ProviderInstance {
    fn default() -> Self {
        Self::primary(ProviderKind::default())
    }
}

/// Grouping state of one provider account within its driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountGroupKind<'a> {
    /// Included in the driver's default shared group (automatic Overview at 2+ accounts).
    Shared,
    /// Kept separate as a standalone tab and excluded from the default shared group.
    Standalone,
    /// Member of an explicit named group scoped to the driver.
    Named(&'a str),
}

impl ProviderInstance {
    pub fn group_kind(&self) -> AccountGroupKind<'_> {
        let name = self.account_group.trim();
        if !name.is_empty() {
            AccountGroupKind::Named(name)
        } else if self.standalone {
            AccountGroupKind::Standalone
        } else {
            AccountGroupKind::Shared
        }
    }

    pub fn group_name(&self) -> Option<&str> {
        match self.group_kind() {
            AccountGroupKind::Named(name) => Some(name),
            AccountGroupKind::Shared | AccountGroupKind::Standalone => None,
        }
    }

    pub fn is_standalone(&self) -> bool {
        matches!(self.group_kind(), AccountGroupKind::Standalone)
    }

    pub fn same_group(&self, other: &Self) -> bool {
        self.driver == other.driver
            && match (self.group_kind(), other.group_kind()) {
                (AccountGroupKind::Shared, AccountGroupKind::Shared) => true,
                (AccountGroupKind::Named(a), AccountGroupKind::Named(b)) => a == b,
                _ => false,
            }
    }

    pub fn primary(driver: ProviderKind) -> Self {
        Self {
            t3_id: None,
            t3_accent: None,
            id: driver.id().into(),
            driver,
            name: driver.display_name().into(),
            account_group: String::new(),
            standalone: false,
            enabled: false,
            badge: String::new(),
            badge_color: BadgeColor::Auto,
            show_on_home: true,
            show_individually_on_home: false,
            auto_activation: false,
            auto_activation_secondary: false,
            auto_reset: false,
            usage_stats: true,
            in_usage_overview: true,
            refresh_interval: None,
            binary_path: None,
            app_path: None,
            source: InstanceSource::default(),
            kiro_crew_path: None,
            kiro_cli_path: None,
            openrouter: (driver == ProviderKind::OpenRouter).then(|| OpenRouterAccount {
                name: driver.display_name().into(),
                ..OpenRouterAccount::legacy()
            }),
            opencode: (driver == ProviderKind::OpenCodeGo).then(OpenCodeKeys::legacy),
            groq_model: None,
            credentials_revision: 0,
        }
    }

    /// A new, enabled instance with a fresh id.
    pub fn new(driver: ProviderKind, name: impl Into<String>) -> Self {
        let id = new_instance_id(driver);
        let name = name.into();
        Self {
            openrouter: (driver == ProviderKind::OpenRouter)
                .then(|| OpenRouterAccount::with_id(id.clone(), name.clone())),
            id,
            name,
            enabled: true,
            ..Self::primary(driver)
        }
    }

    pub fn provider_id(&self) -> ProviderId {
        ProviderId::new(self.driver, &self.id)
    }

    pub fn refresh_interval(&self) -> LimitRefreshInterval {
        self.refresh_interval
            .unwrap_or(LimitRefreshInterval::default_for(self.driver))
    }

    pub fn is_primary(&self) -> bool {
        self.id == self.driver.id()
    }

    pub fn display_name(&self) -> String {
        self.driver.instance_label(self.name.trim()).to_owned()
    }

    pub fn badge(&self) -> Badge {
        Badge {
            text: badge_text(&self.badge, &self.display_name()),
            color: match (self.badge_color, self.t3_accent) {
                (BadgeColor::Auto, Some(rgb)) => BadgeColor::Custom(rgb),
                (color, _) => color,
            },
        }
    }

    /// The folder used by the CLI for this instance's configuration.
    /// `None` means the CLI's own default location.
    pub fn config_folder(&self) -> Option<PathBuf> {
        match &self.source {
            InstanceSource::ConfigFolder { path: Some(path) } => Some(path.clone()),
            InstanceSource::ConfigFolder { path: None } if !self.is_primary() => {
                managed_folder(&self.id).ok()
            }
            _ => None,
        }
    }

    pub fn uses_manual_credential(&self) -> bool {
        self.source == InstanceSource::Manual
    }

    /// The OpenCode Go keys this instance queries, in settings order. Empty
    /// until settings normalized an instance from before multi-key support.
    pub fn opencode_keys(&self) -> &[String] {
        self.opencode
            .as_ref()
            .map_or(&[][..], |keys| keys.key_ids.as_slice())
    }

    /// Current settings override names retained by a running reader, including
    /// names the user cleared since that reader started.
    pub(crate) fn apply_local_names(&self, limits: &mut crate::quota::limits::RateLimits) -> bool {
        match self.driver {
            ProviderKind::OpenRouter => {
                crate::providers::openrouter::apply_account_names(limits, self)
            }
            ProviderKind::OpenCodeGo => crate::providers::opencode::apply_key_names(limits, self),
            _ => false,
        }
    }

    /// Whether the credential Usage Stats are read with is configured.
    pub fn has_usage_stats_credential(&self) -> bool {
        crate::providers::registry::descriptor(self.driver).usage_stats
            != crate::providers::registry::UsageStats::ManagementKey
            || crate::providers::openrouter::has_management_key(self.openrouter.as_slice())
    }

    /// Whether this instance's usage statistics are collected, independent
    /// of the global Usage switch.
    pub fn collects_usage_stats(&self) -> bool {
        self.usage_stats && Capabilities::of(self).usage_stats && self.has_usage_stats_credential()
    }

    /// Where this instance reads from, apart from saved secrets: everything
    /// install detection looks at. The one list of driver-specific location
    /// fields besides the struct itself.
    pub fn source_key(&self) -> SourceKey {
        SourceKey {
            driver: self.driver,
            binary_path: self.binary_path.clone(),
            app_path: self.app_path.clone(),
            source: self.source.clone(),
            config_folder: self.config_folder(),
            kiro_crew_path: self.kiro_crew_path.clone(),
            kiro_cli_path: self.kiro_cli_path.clone(),
        }
    }

    /// Fields that require replacing the running worker when they change.
    /// Names, badges and Home visibility are presentation-only.
    pub fn runtime_key(&self) -> impl PartialEq + use<> {
        (
            self.enabled,
            self.source_key(),
            self.openrouter
                .as_ref()
                .map(|account| account.api_key_ids.clone()),
            self.opencode.as_ref().map(|keys| keys.key_ids.clone()),
            self.groq_model.clone(),
            self.credentials_revision,
        )
    }

    pub fn normalize(&mut self) -> bool {
        let mut changed = false;
        if self.id.trim().is_empty() {
            self.id = new_instance_id(self.driver);
            changed = true;
        }
        let name = self.name.trim().to_owned();
        if name.is_empty() {
            self.name = self.driver.display_name().into();
            changed = true;
        } else if name != self.name {
            self.name = name;
            changed = true;
        }
        let badge = sanitize_badge(&self.badge);
        if badge != self.badge {
            self.badge = badge;
            changed = true;
        }
        if self.driver == ProviderKind::OpenRouter {
            changed |= self.openrouter.is_none();
            let account = self.openrouter.get_or_insert_with(|| {
                OpenRouterAccount::with_id(self.id.clone(), crate::i18n::tr("openrouter"))
            });
            changed |= account.normalize();
            if account.name != self.name {
                account.name = self.name.clone();
                changed = true;
            }
        } else if self.openrouter.take().is_some() {
            changed = true;
        }
        if self.driver == ProviderKind::OpenCodeGo {
            changed |= self.opencode.is_none();
            let keys = self.opencode.get_or_insert_with(OpenCodeKeys::legacy);
            changed |= keys.normalize();
        } else if self.opencode.take().is_some() {
            changed = true;
        }
        if self.driver != ProviderKind::Claude && self.source == InstanceSource::Manual {
            self.source = InstanceSource::default();
            changed = true;
        }
        if !crate::providers::registry::descriptor(self.driver).supports_activation
            && self.auto_activation
        {
            self.auto_activation = false;
            changed = true;
        }
        if !crate::providers::registry::descriptor(self.driver).supports_secondary_activation
            && self.auto_activation_secondary
        {
            self.auto_activation_secondary = false;
            changed = true;
        }
        if !Capabilities::of(self).auto_reset && self.auto_reset {
            self.auto_reset = false;
            changed = true;
        }
        changed
    }
}

/// A location an instance can be pointed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PathField {
    /// CLI/app location (Kiro: IDE).
    Binary,
    App,
    KiroCrew,
    KiroCli,
    /// The provider's configuration or profile directory.
    ConfigFolder,
}

impl PathField {
    pub fn key(self) -> &'static str {
        match self {
            Self::Binary => "binary",
            Self::App => "app",
            Self::KiroCrew => "kiro-crew",
            Self::KiroCli => "kiro-cli",
            Self::ConfigFolder => "config-folder",
        }
    }

    pub fn read(self, instance: &ProviderInstance) -> Option<&Path> {
        match self {
            Self::Binary => instance.binary_path.as_deref(),
            Self::App => instance.app_path.as_deref(),
            Self::KiroCrew => instance.kiro_crew_path.as_deref(),
            Self::KiroCli => instance.kiro_cli_path.as_deref(),
            Self::ConfigFolder => match &instance.source {
                InstanceSource::ConfigFolder { path } => path.as_deref(),
                InstanceSource::Manual => None,
            },
        }
    }

    pub fn write(self, instance: &mut ProviderInstance, folder: Option<PathBuf>) {
        let before = self.read(instance).map(Path::to_path_buf);
        match self {
            Self::Binary => instance.binary_path = folder,
            Self::App => instance.app_path = folder,
            Self::KiroCrew => instance.kiro_crew_path = folder,
            Self::KiroCli => instance.kiro_cli_path = folder,
            Self::ConfigFolder => {
                instance.source = InstanceSource::ConfigFolder { path: folder };
            }
        }
        if self.read(instance) != before.as_deref() {
            // Another folder or binary can mean another account. The new
            // revision makes the popup reject output the replaced worker
            // already queued.
            instance.credentials_revision = instance.credentials_revision.wrapping_add(1);
        }
    }
}

fn new_instance_id(driver: ProviderKind) -> String {
    crate::settings::new_id(driver.id())
}

/// Up to three visible characters; whitespace is never part of a badge.
pub fn sanitize_badge(raw: &str) -> String {
    raw.chars()
        .filter(|ch| !ch.is_whitespace() && !ch.is_control())
        .flat_map(char::to_uppercase)
        .take(3)
        .collect()
}

/// `Work` → `WO`, `Big Corp` → `BC`; an explicit badge always wins.
pub fn badge_text(explicit: &str, name: &str) -> String {
    let explicit = sanitize_badge(explicit);
    if !explicit.is_empty() {
        return explicit;
    }
    let words = name
        .split(|ch: char| ch.is_whitespace() || ch == '-' || ch == '_')
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .collect::<Vec<_>>();
    let text = if words.len() >= 2 {
        words
            .iter()
            .take(2)
            .filter_map(|word| word.chars().find(|ch| ch.is_alphanumeric()))
            .collect::<String>()
    } else {
        name.chars()
            .filter(|ch| ch.is_alphanumeric())
            .take(2)
            .collect()
    };
    text.chars().flat_map(char::to_uppercase).take(2).collect()
}

/// App-managed configuration folder for an instance without an explicit path.
pub fn managed_folder(id: &str) -> anyhow::Result<PathBuf> {
    Ok(crate::platform::paths::managed_instances()?.join(sanitize_id(id)))
}

pub(super) fn sanitize_id(id: &str) -> String {
    id.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

/// Canonical comparison key for config folders, so two instances of one
/// driver never read the same login (which would double-count usage).
pub fn folder_identity(path: Option<&Path>, driver: ProviderKind) -> Option<String> {
    let path = match path {
        Some(path) => path.to_path_buf(),
        None => default_folder(driver)?,
    };
    let resolved = crate::providers::support::path_identity(&path);
    #[cfg(windows)]
    {
        Some(
            resolved
                .to_string_lossy()
                .trim_end_matches(['\\', '/'])
                .to_owned(),
        )
    }
    #[cfg(not(windows))]
    {
        use base64::Engine;
        Some(
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(resolved.as_os_str().as_encoded_bytes()),
        )
    }
}

/// The CLI's own default config folder.
pub fn default_folder(driver: ProviderKind) -> Option<PathBuf> {
    if driver == ProviderKind::Codex
        && let Some(home) = std::env::var_os("CODEX_HOME").filter(|home| !home.is_empty())
    {
        return Some(home.into());
    }
    let home = directories::BaseDirs::new()?.home_dir().to_path_buf();
    match driver {
        ProviderKind::Claude => Some(home.join(".claude")),
        ProviderKind::Codex => Some(home.join(".codex")),
        _ => None,
    }
}

/// Instances of one driver that resolve to the same config folder. Keyed by
/// the later (conflicting) instance id, valued with the earlier one's name.
pub fn folder_conflicts(instances: &[ProviderInstance]) -> BTreeMap<String, String> {
    let mut seen = HashMap::<(ProviderKind, String), String>::new();
    let mut conflicts = BTreeMap::new();
    for instance in instances {
        if !crate::providers::registry::descriptor(instance.driver).config_folder
            || instance.uses_manual_credential()
        {
            continue;
        }
        let Some(identity) = folder_identity(instance.config_folder().as_deref(), instance.driver)
        else {
            continue;
        };
        match seen.get(&(instance.driver, identity.clone())) {
            Some(first) => {
                conflicts.insert(instance.id.clone(), first.clone());
            }
            None => {
                seen.insert((instance.driver, identity), instance.display_name());
            }
        }
    }
    conflicts
}

/// Feature availability for one instance. Settings show unavailable features
/// disabled with [`Capabilities::reason`] instead of hiding them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub limits: bool,
    pub usage_stats: bool,
    pub auto_activation: bool,
    pub auto_activation_secondary: bool,
    pub auto_reset: bool,
    pub sign_in: bool,
    pub config_folder: bool,
    pub multiple_instances: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    UsageStats,
    AutoActivation,
    AutoActivationSecondary,
    AutoReset,
    SignIn,
    ConfigFolder,
}

impl Capabilities {
    pub fn of(instance: &ProviderInstance) -> Self {
        let descriptor = crate::providers::registry::descriptor(instance.driver);
        let manual = instance.uses_manual_credential();
        let folder_driver = descriptor.config_folder && !manual;
        // OpenCode's local history is one database for this PC; only the
        // primary instance reads it so it is never counted twice.
        let shared_local_history = matches!(
            instance.driver,
            ProviderKind::OpenCodeZen | ProviderKind::OpenCodeGo | ProviderKind::WorkBuddy
        ) && !instance.is_primary();
        Self {
            limits: true,
            usage_stats: descriptor.usage_stats.is_supported() && !manual && !shared_local_history,
            auto_activation: descriptor.supports_activation && !manual,
            auto_activation_secondary: descriptor.supports_secondary_activation && !manual,
            auto_reset: descriptor.banked_resets
                != crate::providers::registry::BankedResets::Unsupported
                && !manual,
            sign_in: folder_driver && instance.driver != ProviderKind::Antigravity,
            config_folder: folder_driver,
            multiple_instances: descriptor.supports_multiple_instances,
        }
    }

    pub fn limits_only(self) -> bool {
        !self.usage_stats
            && !self.auto_activation
            && !self.auto_activation_secondary
            && !self.sign_in
    }

    pub fn has(self, capability: Capability) -> bool {
        match capability {
            Capability::UsageStats => self.usage_stats,
            Capability::AutoActivation => self.auto_activation,
            Capability::AutoActivationSecondary => self.auto_activation_secondary,
            Capability::AutoReset => self.auto_reset,
            Capability::SignIn => self.sign_in,
            Capability::ConfigFolder => self.config_folder,
        }
    }

    /// Why a feature is unavailable, or `None` when it is available.
    pub fn reason(instance: &ProviderInstance, capability: Capability) -> Option<&'static str> {
        if Self::of(instance).has(capability) {
            return None;
        }
        if instance.uses_manual_credential() {
            return Some(crate::i18n::tr(
                "not-available-for-manual-credentials-switch-source-to-config-fold",
            ));
        }
        Some(match capability {
            Capability::UsageStats
                if matches!(
                    instance.driver,
                    ProviderKind::OpenCodeZen | ProviderKind::OpenCodeGo
                ) =>
            {
                crate::i18n::tr("opencode-s-local-history-is-tracked-by-the-first-opencode-instanc")
            }
            Capability::UsageStats => crate::i18n::tr("this-provider-has-no-local-usage-history"),
            Capability::AutoActivation | Capability::AutoActivationSecondary => {
                crate::i18n::tr("this-provider-has-no-session-window-to-start")
            }
            Capability::AutoReset => crate::i18n::tr("this-provider-has-no-banked-resets"),
            Capability::SignIn | Capability::ConfigFolder => {
                crate::i18n::tr("this-provider-does-not-use-a-config-folder")
            }
        })
    }
}

/// Enabled-instance masks for combination tests: every subset of the first
/// 12 instances, and for all of them each one alone, every pair, all but one
/// or two, all and none. Testing every subset of every instance doubles the
/// run time with each provider added.
#[cfg(test)]
pub(crate) fn test_masks(count: usize) -> Vec<u32> {
    test_masks_with(count, 12)
}

/// [`test_masks`] with every subset of only the first `exhaustive` slots, for
/// tests that do more work per mask.
#[cfg(test)]
pub(crate) fn test_masks_with(count: usize, exhaustive: usize) -> Vec<u32> {
    assert!(count < 32);
    let all = (1_u32 << count) - 1;
    let mut masks = std::collections::BTreeSet::new();
    masks.extend(0..(1_u32 << count.min(exhaustive)));
    for first in 0..count {
        for second in first..count {
            let pair = (1 << first) | (1 << second);
            masks.insert(pair);
            masks.insert(all & !pair);
        }
    }
    masks.insert(all);
    masks.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_masks_cover_singles_pairs_all_and_none() {
        let masks = test_masks(20);
        let all = (1_u32 << 20) - 1;
        for must in [0, all, 1 << 19, (1 << 3) | (1 << 18), all & !(1 << 17)] {
            assert!(masks.contains(&must), "{must:b}");
        }
        assert!(masks.len() < 5_000);
        assert_eq!(test_masks(5).len(), 32);
    }

    #[test]
    fn badges_use_initials_or_first_letters_and_honor_overrides() {
        assert_eq!(badge_text("", "Work"), "WO");
        assert_eq!(badge_text("", "Personal"), "PE");
        assert_eq!(badge_text("", "Big Corp"), "BC");
        assert_eq!(badge_text("", "x"), "X");
        assert_eq!(badge_text(" w 1 ", "Work"), "W1");
        assert_eq!(badge_text("abcd", "Work"), "ABC");
        assert_eq!(sanitize_badge("aßß"), "ASS");
        assert_eq!(badge_text("", "ßß"), "SS");
    }

    #[cfg(not(windows))]
    #[test]
    fn case_distinct_login_folders_are_independent() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("Work");
        let b = dir.path().join("work");
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        assert_ne!(
            folder_identity(Some(&a), ProviderKind::Codex),
            folder_identity(Some(&b), ProviderKind::Codex)
        );
    }

    #[test]
    fn restoring_missing_provider_sections_marks_settings_changed() {
        for driver in [ProviderKind::OpenRouter, ProviderKind::OpenCodeGo] {
            let mut instance = ProviderInstance::primary(driver);
            instance.openrouter = None;
            instance.opencode = None;
            assert!(instance.normalize());
            assert!(!instance.normalize());
        }
    }

    #[test]
    fn opencode_go_instances_track_one_legacy_key_and_zen_does_not() {
        let go = ProviderInstance::primary(ProviderKind::OpenCodeGo);
        assert_eq!(go.opencode_keys(), [OpenCodeKeys::LEGACY_KEY_ID]);
        let zen = ProviderInstance::primary(ProviderKind::OpenCodeZen);
        assert!(zen.opencode.is_none());
        assert_eq!(zen.opencode_keys().len(), 0);
    }

    #[test]
    fn live_names_override_every_go_poll_after_rename_and_clear() {
        let mut instance = ProviderInstance::primary(ProviderKind::OpenCodeGo);
        let worker_sample = crate::quota::limits::RateLimits {
            opencode_go_keys: vec![crate::quota::limits::OpenCodeGoKeySnapshot {
                id: OpenCodeKeys::LEGACY_KEY_ID.into(),
                local_name: Some("Worker's old name".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let runtime_key = instance.runtime_key();
        for name in [Some("Renamed"), None] {
            let keys = instance.opencode.as_mut().unwrap();
            keys.key_names.clear();
            if let Some(name) = name {
                keys.key_names
                    .insert(OpenCodeKeys::LEGACY_KEY_ID.into(), name.into());
            }
            // Presentation changes leave the old reader running.
            assert!(runtime_key == instance.runtime_key());
            let mut incoming = worker_sample.clone();
            assert!(instance.apply_local_names(&mut incoming));
            assert_eq!(incoming.opencode_go_keys[0].local_name.as_deref(), name);
        }
    }

    #[test]
    fn normalizing_restores_the_legacy_slot_and_drops_unknown_names() {
        let mut instance = ProviderInstance::primary(ProviderKind::OpenCodeGo);
        instance.opencode = Some(OpenCodeKeys {
            key_ids: vec!["work".into(), "work".into(), " ".into()],
            key_names: std::collections::BTreeMap::from([
                ("work".into(), " Work ".into()),
                ("ghost".into(), "Ghost".into()),
            ]),
        });
        assert!(instance.normalize());
        let keys = instance.opencode.as_ref().unwrap();
        assert_eq!(keys.key_ids, ["work"]);
        assert_eq!(keys.name_of("work"), Some("Work"));
        assert_eq!(keys.name_of("ghost"), None);
    }

    #[test]
    fn primary_ids_are_the_legacy_provider_ids() {
        for kind in ProviderKind::ALL {
            let id = ProviderId::primary(kind);
            assert_eq!(id.id(), kind.id());
            assert!(id.is_primary());
            assert_eq!(ProviderId::new(kind, kind.id()), id);
        }
        let other = ProviderId::new(ProviderKind::Claude, "claude-work");
        assert!(!other.is_primary());
        assert_eq!(other, ProviderId::new(ProviderKind::Claude, "claude-work"));
        assert_ne!(other, ProviderId::primary(ProviderKind::Claude));
    }

    #[test]
    fn manual_credentials_only_read_limits() {
        let mut instance = ProviderInstance::new(ProviderKind::Claude, "Web");
        assert!(!Capabilities::of(&instance).limits_only());
        instance.source = InstanceSource::Manual;
        let capabilities = Capabilities::of(&instance);
        assert!(capabilities.limits_only());
        assert!(Capabilities::reason(&instance, Capability::AutoActivation).is_some());
        assert_eq!(instance.config_folder(), None);
    }

    #[test]
    fn secondary_instances_get_isolated_managed_folders() {
        let primary = ProviderInstance::primary(ProviderKind::Codex);
        assert_eq!(primary.config_folder(), None);
        let work = ProviderInstance::new(ProviderKind::Codex, "Work");
        let folder = work.config_folder().unwrap();
        assert!(folder.ends_with(sanitize_id(&work.id)));
        let conflicts = folder_conflicts(&[primary.clone(), work.clone()]);
        assert!(conflicts.is_empty());
        let mut twin = ProviderInstance::new(ProviderKind::Codex, "Twin");
        twin.source = InstanceSource::ConfigFolder {
            path: Some(folder.clone()),
        };
        let conflicts = folder_conflicts(&[primary, work, twin.clone()]);
        assert_eq!(conflicts.get(&twin.id).map(String::as_str), Some("Work"));
    }

    #[test]
    fn unpublished_generated_ids_resolve_to_their_driver() {
        let go = ProviderId::lookup("opencode-go-1a2b-3").unwrap();
        assert_eq!(go.kind(), ProviderKind::OpenCodeGo);
        assert_eq!(go.id(), "opencode-go-1a2b-3");
        let zen = ProviderId::lookup("opencode-9f-1").unwrap();
        assert_eq!(zen.kind(), ProviderKind::OpenCodeZen);
        assert_eq!(
            ProviderId::lookup("claude"),
            Some(ProviderId::primary(ProviderKind::Claude))
        );
        assert_eq!(ProviderId::lookup("future-provider"), None);
    }

    #[test]
    fn badges_are_published_only_for_shared_drivers() {
        let mut work = ProviderInstance::new(ProviderKind::Kiro, "Work");
        work.id = "kiro-badge-fixture".into();
        let solo = work.provider_id();
        publish(std::slice::from_ref(&work));
        assert_eq!(solo.display_name(), "Work");
        assert!(solo.badge().is_none());
        let mut primary = ProviderInstance::primary(ProviderKind::Kiro);
        primary.enabled = true;
        publish(&[primary, work]);
        assert_eq!(solo.badge().unwrap().text, "WO");
        assert_eq!(solo.qualified_name(), "Kiro \u{00b7} Work");
    }

    #[test]
    fn antigravity_auto_activation_pools_default_off_and_non_agy_secondary_normalizes_off() {
        let primary = ProviderInstance::primary(ProviderKind::Antigravity);
        assert!(!primary.auto_activation);
        assert!(!primary.auto_activation_secondary);
        let extra = ProviderInstance::new(ProviderKind::Antigravity, "Work");
        assert!(!extra.auto_activation);
        assert!(!extra.auto_activation_secondary);

        let caps = Capabilities::of(&primary);
        assert!(caps.auto_activation);
        assert!(caps.auto_activation_secondary);

        let mut codex = ProviderInstance::primary(ProviderKind::Codex);
        codex.auto_activation_secondary = true;
        assert!(codex.normalize());
        assert!(!codex.auto_activation_secondary);
    }
}
