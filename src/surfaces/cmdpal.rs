//! PowerToys Command Palette extension support.
//!
//! The extension (`cmdpal/`) is a thin client like the Stream Deck plugin: it
//! reads ready-to-show text from the local widget bridge and asks Minibar to
//! open the popup or refresh. This module resolves Dock bands and provider
//! summaries for it, writes the provider marks it shows, and installs the
//! unsigned MSIX package.

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use chrono::{DateTime, Local, NaiveDate, Utc};
use serde::Serialize;

use crate::{
    providers::{instances::ProviderId, registry::ProviderKind},
    quota::limits::{ProviderLimits, RateLimits},
    settings::{Settings, TaskbarResetDisplay, TaskbarWidget, TimeFormat},
    surfaces::taskbar::model::{self, Appearance, Row, WidgetView},
};

/// Identity name in `cmdpal/CodexMinibar.CommandPalette/Package.appxmanifest`.
pub const PACKAGE_NAME: &str = "CodexMinibar.CommandPalette";
/// `PACKAGE_NAME` plus the publisher hash of the unsigned identity.
pub const PACKAGE_FAMILY: &str = "CodexMinibar.CommandPalette_3pr41ftjnk01m";
const PACKAGE_DOWNLOAD_BASE: &str =
    "https://raw.githubusercontent.com/vertopolkaLF/codex-minibar/main/data";
/// Installs this package instead of the published one (development).
const PACKAGE_OVERRIDE_ENV: &str = "CODEX_MINIBAR_CMDPAL_MSIX";
const ICON_PIXELS: u32 = 64;
const SEPARATOR: &str = " \u{00b7} ";
/// Upper bound on entries read in a per-request icon directory scan; larger
/// directories fall back to targeted `Path::exists()` checks.
const MAX_ICON_DIR_SCAN: usize = 256;
static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Settings the extension reads, published by the bridge thread.
struct Published {
    widgets: Vec<TaskbarWidget>,
    colored_icons: bool,
    indicators: Vec<crate::settings::TrayIndicator>,
}

static PUBLISHED: Mutex<Option<Published>> = Mutex::new(None);

/// Publishes the latest settings; the next bridge request reads them.
pub fn publish_settings(settings: &Settings) {
    if let Ok(mut published) = PUBLISHED.lock() {
        *published = Some(Published {
            widgets: settings.command_palette.widgets.clone(),
            colored_icons: settings.use_colored_provider_icons,
            indicators: settings
                .tray_widgets
                .iter()
                .flat_map(|widget| widget.indicators.iter().cloned())
                .collect(),
        });
    }
}

/// A provider mark for each theme, as PNG paths the palette can load.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct IconPair {
    pub light: String,
    pub dark: String,
}

/// One Dock band: a Glance widget written as the Dock's two text lines.
#[derive(Debug, Serialize)]
pub struct Band {
    pub id: String,
    /// The instance a click opens.
    pub provider: Option<String>,
    /// How the band is listed in the Dock settings.
    pub name: String,
    pub title: String,
    pub subtitle: String,
    pub icon: Option<IconPair>,
}

/// One quota of a provider, for the palette's lists.
#[derive(Debug, Serialize)]
pub struct Quota {
    pub label: String,
    pub short_label: String,
    /// `46%`, remaining or used as the user chose for the tray.
    pub value: String,
    /// `46% left` / `46% used`.
    pub value_text: String,
    pub progress: Option<f32>,
    pub reset_in: Option<String>,
    pub reset_at: Option<String>,
}

/// Everything the palette shows about one enabled instance.
#[derive(Debug, Serialize)]
pub struct ProviderSummary {
    pub id: String,
    pub kind: String,
    pub name: String,
    /// Words the palette also matches: the driver and instance names.
    pub keywords: Vec<String>,
    pub plan: Option<String>,
    /// The tray's default quotas on one line: `5h 46% · 7d 25%`.
    pub headline: String,
    pub quotas: Vec<Quota>,
    pub today: Option<String>,
    pub icon: Option<IconPair>,
}

#[derive(Debug, Serialize)]
pub struct Payload {
    pub bands: Vec<Band>,
    pub providers: Vec<ProviderSummary>,
}

/// Match each default quota to the first tray indicator for that account.
fn summary_widget(
    provider: ProviderId,
    indicators: &[crate::settings::TrayIndicator],
) -> TaskbarWidget {
    let mut widget = TaskbarWidget {
        reset: TaskbarResetDisplay::Countdown,
        ..TaskbarWidget::for_provider(provider)
    };
    for indicator in &mut widget.indicators {
        if let Some(configured) = indicators.iter().find(|configured| {
            configured.provider_id == indicator.provider_id
                && configured.metric_id == indicator.metric_id
                && configured.key_id == indicator.key_id
        }) {
            indicator.limit_value = configured.limit_value;
        }
    }
    widget
}

struct PublishedSnapshot {
    widgets: Vec<TaskbarWidget>,
    colored_icons: bool,
    indicators: Vec<crate::settings::TrayIndicator>,
}

fn read_published(include_widgets: bool) -> PublishedSnapshot {
    PUBLISHED
        .lock()
        .ok()
        .and_then(|published| {
            published.as_ref().map(|published| PublishedSnapshot {
                widgets: if include_widgets {
                    published.widgets.clone()
                } else {
                    Vec::new()
                },
                colored_icons: published.colored_icons,
                indicators: published.indicators.clone(),
            })
        })
        .unwrap_or(PublishedSnapshot {
            widgets: Vec::new(),
            colored_icons: true,
            indicators: Vec::new(),
        })
}

fn icon_for_kind(kind: ProviderKind, colored_icons: bool, light: bool) -> model::Icon {
    let descriptor = crate::providers::registry::descriptor(kind);
    let tint = if colored_icons {
        let (red, green, blue) = descriptor.icon_rgb.pick(!light);
        [red, green, blue]
    } else if light {
        [0, 0, 0]
    } else {
        [255, 255, 255]
    };
    model::Icon {
        name: descriptor.icon,
        badge: None,
        tint,
    }
}

fn band_icon_pair(
    dark: &WidgetView,
    colored_icons: bool,
    icons: &mut IconStore,
) -> Option<IconPair> {
    let dark_icon = dark.icon.as_ref()?;
    let kind = dark
        .provider
        .or_else(|| dark.rows.first().map(|row| row.provider))?
        .kind();
    let light_icon = icon_for_kind(kind, colored_icons, true);
    debug_assert_eq!(light_icon.name, dark_icon.name);
    Some(IconPair {
        light: icons.icon_file(&light_icon)?,
        dark: icons.icon_file(dark_icon)?,
    })
}

fn provider_icon_pair(
    kind: ProviderKind,
    colored_icons: bool,
    icons: &mut IconStore,
) -> Option<IconPair> {
    let light_icon = icon_for_kind(kind, colored_icons, true);
    let dark_icon = icon_for_kind(kind, colored_icons, false);
    Some(IconPair {
        light: icons.icon_file(&light_icon)?,
        dark: icons.icon_file(&dark_icon)?,
    })
}

fn build_bands(
    widgets: &[TaskbarWidget],
    enabled: &[ProviderId],
    limits: &ProviderLimits,
    colored_icons: bool,
    accent: model::Rgb,
    icons: &mut IconStore,
) -> Vec<Band> {
    let dark_appearance = Appearance {
        light: false,
        colored_icons,
        accent,
    };
    widgets
        .iter()
        .filter(|widget| model::is_visible(widget, enabled))
        .filter_map(|widget| {
            let dark = model::resolve(widget, limits, dark_appearance);
            let (title, subtitle) = band_lines(widget, &dark, limits);
            if title.is_empty() && subtitle.is_empty() {
                return None;
            }
            Some(Band {
                id: widget.id.clone(),
                provider: dark.provider.map(|provider| provider.id().to_owned()),
                name: band_name(widget),
                title,
                subtitle,
                icon: band_icon_pair(&dark, colored_icons, icons),
            })
        })
        .collect()
}

fn build_providers(
    limits: &ProviderLimits,
    enabled: Vec<ProviderId>,
    colored_icons: bool,
    indicators: &[crate::settings::TrayIndicator],
    accent: model::Rgb,
    icons: &mut IconStore,
) -> Vec<(ProviderId, ProviderSummary)> {
    let dark_appearance = Appearance {
        light: false,
        colored_icons,
        accent,
    };
    let now = Utc::now();
    let today = now.with_timezone(&Local).date_naive();
    let mut time_format = None;
    enabled
        .into_iter()
        .filter(|provider| {
            !crate::providers::registry::descriptor(provider.kind())
                .default_tray_metrics
                .is_empty()
        })
        .filter_map(|provider| {
            let kind = provider.kind();
            let icon = provider_icon_pair(kind, colored_icons, icons);
            if crate::providers::registry::descriptor(kind).balance_only {
                return Some((
                    provider,
                    balance_summary(provider, limits.get(provider), icon),
                ));
            }
            let widget = summary_widget(provider, indicators);
            let dark = model::resolve(&widget, limits, dark_appearance);
            let time_format = *time_format.get_or_insert_with(TimeFormat::current);
            summary(provider, &dark, icon, now, today, time_format)
                .map(|summary| (provider, summary))
        })
        .collect()
}

/// Bands and summaries for the current limits and published settings.
pub fn payload(limits: &ProviderLimits) -> Payload {
    let published = read_published(true);
    let accent = crate::ui::theme::current_accent_rgb();
    let enabled = crate::providers::instances::published_enabled_providers();
    let mut icons = IconStore::new();
    let bands = build_bands(
        &published.widgets,
        &enabled,
        limits,
        published.colored_icons,
        accent,
        &mut icons,
    );
    let providers = build_providers(
        limits,
        enabled,
        published.colored_icons,
        &published.indicators,
        accent,
        &mut icons,
    )
    .into_iter()
    .map(|(_, summary)| summary)
    .collect();
    Payload { bands, providers }
}

/// Provider summaries only, without resolving Dock bands. Used by `status::report`.
pub(crate) fn provider_summaries(limits: &ProviderLimits) -> Vec<(ProviderId, ProviderSummary)> {
    let published = read_published(false);
    let accent = crate::ui::theme::current_accent_rgb();
    let enabled = crate::providers::instances::published_enabled_providers();
    let mut icons = IconStore::new();
    build_providers(
        limits,
        enabled,
        published.colored_icons,
        &published.indicators,
        accent,
        &mut icons,
    )
}

/// `Minibar · Claude` / `Minibar · Codex, Cursor`.
pub(crate) fn band_name(widget: &TaskbarWidget) -> String {
    let mut names: Vec<String> = Vec::new();
    for indicator in &widget.indicators {
        let name = if let Some((driver, group_name)) = indicator.group() {
            model::group_title(driver, group_name)
        } else if let Some(provider) = indicator.provider() {
            provider.qualified_name()
        } else {
            continue;
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    if names.is_empty() {
        "Minibar".to_owned()
    } else {
        format!("Minibar{SEPARATOR}{}", names.join(", "))
    }
}

/// The Dock's title and subtitle for a band. A band of only balance-only
/// instances shows their balance.
pub(crate) fn band_lines(
    widget: &TaskbarWidget,
    view: &WidgetView,
    limits: &ProviderLimits,
) -> (String, String) {
    let mut providers = widget
        .indicators
        .iter()
        .filter_map(crate::settings::TrayIndicator::provider)
        .peekable();
    if providers.peek().is_none()
        || !providers
            .clone()
            .all(|provider| crate::providers::registry::descriptor(provider.kind()).balance_only)
    {
        return band_text(view);
    }
    let mut balances = Vec::new();
    for provider in providers {
        if !balances.iter().any(|(seen, _)| *seen == provider) {
            balances.push((provider, openrouter_balance(limits.get(provider))));
        }
    }
    let total = balances
        .iter()
        .map(|(_, balance)| *balance)
        .try_fold(0_u64, |total, balance| Some(total.saturating_add(balance?)));
    (
        total.map_or_else(|| "\u{2014}".to_owned(), format_balance),
        crate::i18n::tr("available-balance").to_owned(),
    )
}

/// The account balance of an OpenRouter instance, in micro-dollars.
fn openrouter_balance(limits: &RateLimits) -> Option<u64> {
    limits
        .spending
        .as_ref()
        .and_then(|spending| spending.balance_microusd)
        .or_else(|| {
            limits
                .openrouter_accounts
                .iter()
                .filter_map(|account| account.balance_microusd)
                .reduce(u64::saturating_add)
        })
}

fn format_balance(microusd: u64) -> String {
    crate::format::format_micro_usd(microusd)
}

/// The Dock's title and subtitle for a Glance, line for line as the taskbar
/// draws it: one quota as a headline over `label · reset`, several as one
/// line each.
pub(crate) fn band_text(view: &WidgetView) -> (String, String) {
    match view.rows.as_slice() {
        [] => (String::new(), String::new()),
        [row] => headline(view, row),
        [first, second, ..] => (row_line(view, first), row_line(view, second)),
    }
}

fn row_line(view: &WidgetView, row: &Row) -> String {
    let mut parts = Vec::with_capacity(3);
    if view.show_labels {
        parts.push(row.label.clone());
    }
    if view.show_values || (parts.is_empty() && row.reset.is_none()) {
        parts.push(row.value.clone());
    }
    parts.extend(row.reset.clone());
    parts.join(" ")
}

fn headline(view: &WidgetView, row: &Row) -> (String, String) {
    let label = view.show_labels.then(|| row.label.clone());
    let mut caption = Vec::new();
    let title = if view.show_values {
        caption.extend(label);
        caption.extend(row.reset.clone());
        row.value.clone()
    } else if let Some(reset) = &row.reset {
        caption.extend(label);
        reset.clone()
    } else if let Some(label) = label {
        label
    } else {
        row.value.clone()
    };
    (title, caption.join(SEPARATOR))
}

fn format_reset_clock(reset: DateTime<Utc>, today: NaiveDate, time_format: TimeFormat) -> String {
    let local = reset.with_timezone(&Local);
    let time = time_format.format_hm(local);
    if local.date_naive() == today {
        time
    } else {
        format!("{} {time}", local.format("%a"))
    }
}

fn summary(
    provider: ProviderId,
    view: &WidgetView,
    icon: Option<IconPair>,
    now: DateTime<Utc>,
    today: NaiveDate,
    time_format: TimeFormat,
) -> Option<ProviderSummary> {
    let section = view
        .card
        .iter()
        .find(|section| section.provider == provider)?;
    let quotas = section
        .rows
        .iter()
        .map(|row| {
            let reset = row.resets_at.filter(|at| *at > now);
            Quota {
                label: row.full_label.clone(),
                short_label: row.label.clone(),
                value: row.value.clone(),
                value_text: if row.progress.is_none() {
                    crate::i18n::tr("taskbar-card-no-data").to_owned()
                } else {
                    crate::i18n::format(
                        match row.limit_value {
                            crate::settings::LimitValue::Used => "taskbar-card-used",
                            crate::settings::LimitValue::Remaining => "taskbar-card-left",
                        },
                        &[("value", row.value.clone())],
                    )
                },
                progress: row.progress,
                reset_in: reset.map(|at| crate::format::countdown(at, now)),
                reset_at: reset.map(|at| format_reset_clock(at, today, time_format)),
            }
        })
        .collect();
    let headline = view
        .rows
        .iter()
        .map(|row| format!("{} {}", row.label, row.value))
        .collect::<Vec<_>>()
        .join(SEPARATOR);
    Some(ProviderSummary {
        id: provider.id().to_owned(),
        kind: provider.kind().id().to_owned(),
        name: provider.qualified_name(),
        keywords: keywords(provider),
        plan: section.plan.clone(),
        headline,
        quotas,
        today: section.today.clone(),
        icon,
    })
}

/// OpenRouter's summary is its account balance alone.
fn balance_summary(
    provider: ProviderId,
    limits: &RateLimits,
    icon: Option<IconPair>,
) -> ProviderSummary {
    let label = crate::i18n::tr("available-balance").to_owned();
    let value = openrouter_balance(limits).map_or_else(|| "\u{2014}".to_owned(), format_balance);
    ProviderSummary {
        id: provider.id().to_owned(),
        kind: provider.kind().id().to_owned(),
        name: provider.qualified_name(),
        keywords: keywords(provider),
        plan: None,
        headline: format!("{label} {value}"),
        quotas: vec![Quota {
            short_label: label.clone(),
            label,
            value_text: value.clone(),
            value,
            progress: None,
            reset_in: None,
            reset_at: None,
        }],
        today: None,
        icon,
    }
}

fn keywords(provider: ProviderId) -> Vec<String> {
    let kind = provider.kind();
    let mut keywords = vec![
        kind.display_name().to_owned(),
        kind.id().to_owned(),
        provider.display_name(),
    ];
    keywords.dedup();
    keywords
}

/// Per-request icon file resolver: resolves the icon folder and scans small
/// directories once per request, deduplicates repeated `(name, tint)` lookups
/// within that request, and keeps no state across requests.
struct IconStore {
    directory: Option<PathBuf>,
    existing_files: Option<HashSet<OsString>>,
    resolved: Vec<((&'static str, model::Rgb), Option<String>)>,
    initialized: bool,
    override_dir: Option<Option<PathBuf>>,
}

impl IconStore {
    fn new() -> Self {
        Self {
            directory: None,
            existing_files: None,
            resolved: Vec::new(),
            initialized: false,
            override_dir: None,
        }
    }

    #[cfg(test)]
    fn with_directory(directory: Option<PathBuf>) -> Self {
        Self {
            directory: None,
            existing_files: None,
            resolved: Vec::new(),
            initialized: false,
            override_dir: Some(directory),
        }
    }

    fn ensure_initialized(&mut self) {
        if self.initialized {
            return;
        }
        self.initialized = true;
        self.directory = match self.override_dir.take() {
            Some(directory) => directory,
            None => crate::platform::paths::command_palette_icons().ok(),
        };
        if let Some(directory) = self.directory.as_deref() {
            self.existing_files = scan_icon_dir(directory);
        }
    }

    /// A tinted PNG of the mark, written once per name and tint.
    fn icon_file(&mut self, icon: &model::Icon) -> Option<String> {
        let key = (icon.name, icon.tint);
        if let Some((_, cached)) = self.resolved.iter().find(|(seen, _)| *seen == key) {
            return cached.clone();
        }
        self.ensure_initialized();
        let result = self.resolve_icon_file(icon);
        self.resolved.push((key, result.clone()));
        result
    }

    fn resolve_icon_file(&mut self, icon: &model::Icon) -> Option<String> {
        let directory = self.directory.as_deref()?;
        let [red, green, blue] = icon.tint;
        let file_name = format!("{}-{red:02x}{green:02x}{blue:02x}.png", icon.name);
        let path = directory.join(&file_name);
        let known_existing = self
            .existing_files
            .as_ref()
            .is_some_and(|files| files.contains(OsStr::new(&file_name)));
        if !known_existing && !path.exists() {
            let png = rasterize_icon(icon.name, ICON_PIXELS, icon.tint)?;
            fs::create_dir_all(directory).ok()?;
            // Write beside, then move, so the palette never reads half a file.
            let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
            let partial = path.with_extension(format!("{}.{seq}.tmp", std::process::id()));
            fs::write(&partial, png).ok()?;
            if fs::rename(&partial, &path).is_err() {
                let _ = fs::remove_file(&partial);
            }
            if let Some(files) = self.existing_files.as_mut() {
                files.insert(OsString::from(&file_name));
            }
        }
        Some(path.to_string_lossy().into_owned())
    }
}

/// Lists regular `.png` files in `directory` up to [`MAX_ICON_DIR_SCAN`]
/// entries. Returns `None` on any error or when the cap is exceeded so callers
/// fall back to per-icon `Path::exists()` checks.
fn scan_icon_dir(directory: &Path) -> Option<HashSet<OsString>> {
    let entries = fs::read_dir(directory).ok()?;
    let mut files = HashSet::new();
    let mut count = 0usize;
    for entry in entries {
        count += 1;
        if count > MAX_ICON_DIR_SCAN {
            return None;
        }
        let Ok(entry) = entry else {
            return None;
        };
        if entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let name = entry.file_name();
            if Path::new(&name).extension() == Some(OsStr::new("png")) {
                files.insert(name);
            }
        }
    }
    Some(files)
}

/// Straight-alpha RGBA PNG of a monochrome mark in `tint`.
fn rasterize_icon(name: &str, pixels: u32, tint: model::Rgb) -> Option<Vec<u8>> {
    let rgba = crate::ui::icons::rasterize_alpha(name, pixels)?
        .into_iter()
        .flat_map(|alpha| [tint[0], tint[1], tint[2], alpha])
        .collect::<Vec<_>>();
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, pixels, pixels);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&rgba).ok()?;
    }
    Some(png)
}

// ----- installer -------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallPhase {
    Idle,
    Downloading,
    /// Waiting for the elevated installer (UAC).
    Installing,
    Installed,
    Removing,
    Removed,
    Failed(String),
}

/// Whether the extension package is registered for this user.
#[cfg(windows)]
pub fn is_installed() -> bool {
    use windows_sys::Win32::Storage::Packaging::Appx::GetPackagesByPackageFamily;
    let family = crate::platform::win32::wide(PACKAGE_FAMILY);
    let mut count = 0u32;
    let mut buffer_length = 0u32;
    // SAFETY: null buffers ask only for the counts.
    let status = unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            std::ptr::null_mut(),
            &mut buffer_length,
            std::ptr::null_mut(),
        )
    };
    // ERROR_INSUFFICIENT_BUFFER with a count means at least one package.
    (status == 0 || status == 122) && count > 0
}

#[cfg(not(windows))]
pub fn is_installed() -> bool {
    false
}

fn package_url() -> String {
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        _ => "x64",
    };
    format!("{PACKAGE_DOWNLOAD_BASE}/{PACKAGE_NAME}_{arch}.msix")
}

fn download_package() -> anyhow::Result<PathBuf> {
    if let Some(path) = std::env::var_os(PACKAGE_OVERRIDE_ENV).map(PathBuf::from) {
        anyhow::ensure!(path.is_file(), "{} does not exist", path.display());
        return Ok(path);
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let directory = std::env::temp_dir().join("Codex Minibar");
    fs::create_dir_all(&directory)?;
    let path = directory.join(format!("{PACKAGE_NAME}-{stamp}.msix"));
    crate::platform::net::download(&package_url(), &path)?;
    Ok(path)
}

/// Downloads the package and registers it through an elevated PowerShell:
/// unsigned packages with executable content install for all users.
pub fn install_async(on_phase: impl Fn(InstallPhase) + Send + 'static) {
    on_phase(InstallPhase::Downloading);
    thread::spawn(move || {
        let result = download_package().and_then(|path| {
            on_phase(InstallPhase::Installing);
            let script = format!(
                "Add-AppxPackage -Path '{}' -AllowUnsigned -ForceApplicationShutdown \
                 -ForceUpdateFromAnyVersion",
                path.to_string_lossy().replace('\'', "''")
            );
            run_elevated_powershell(&script)
        });
        on_phase(match result {
            Ok(()) if is_installed() => InstallPhase::Installed,
            Ok(()) => InstallPhase::Failed("the package was not registered".into()),
            Err(error) => {
                crate::platform::logger::info(format!(
                    "Command Palette extension install failed: {error:#}"
                ));
                InstallPhase::Failed(error.to_string())
            }
        });
    });
}

/// Unregisters the package for every user, as it was installed.
pub fn uninstall_async(on_phase: impl Fn(InstallPhase) + Send + 'static) {
    on_phase(InstallPhase::Removing);
    thread::spawn(move || {
        let script = format!(
            "Get-AppxPackage -AllUsers -Name '{PACKAGE_NAME}' | Remove-AppxPackage -AllUsers"
        );
        on_phase(match run_elevated_powershell(&script) {
            Ok(()) if !is_installed() => InstallPhase::Removed,
            Ok(()) => InstallPhase::Failed("the package is still registered".into()),
            Err(error) => InstallPhase::Failed(error.to_string()),
        });
    });
}

#[cfg(windows)]
fn run_elevated_powershell(script: &str) -> anyhow::Result<()> {
    use crate::platform::win32::wide;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, WAIT_OBJECT_0},
        System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
        UI::{
            Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_HIDE,
        },
    };
    // A failing cmdlet must set the exit code the caller reads.
    let wrapped = format!("$ErrorActionPreference = 'Stop'; try {{ {script} }} catch {{ exit 1 }}");
    let encoded = {
        use base64::Engine;
        let utf16le = wrapped
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<u8>>();
        base64::engine::general_purpose::STANDARD.encode(utf16le)
    };
    let verb = wide("runas");
    let file = wide("powershell.exe");
    let parameters = wide(format!(
        "-NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {encoded}"
    ));
    // SAFETY: zeroed is a valid empty SHELLEXECUTEINFOW; every pointer set
    // below outlives the call.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = parameters.as_ptr();
    info.nShow = SW_HIDE;
    // SAFETY: `info` is fully initialized above.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        // ERROR_CANCELLED when the user declines the UAC prompt.
        return Err(std::io::Error::last_os_error().into());
    }
    anyhow::ensure!(!info.hProcess.is_null(), "the installer did not start");
    let mut code = 1u32;
    // SAFETY: the handle is owned here and closed once.
    unsafe {
        if WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0 {
            GetExitCodeProcess(info.hProcess, &mut code);
        }
        CloseHandle(info.hProcess);
    }
    anyhow::ensure!(code == 0, "PowerShell exited with code {code}");
    Ok(())
}

#[cfg(not(windows))]
fn run_elevated_powershell(_script: &str) -> anyhow::Result<()> {
    anyhow::bail!("the Command Palette is only available on Windows")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{LimitValue, TaskbarWidgetStyle};
    use crate::surfaces::taskbar::model::Icon;

    fn row(label: &str, value: &str, reset: Option<&str>) -> Row {
        Row {
            provider: ProviderId::primary(crate::providers::registry::ProviderKind::Codex),
            label: label.into(),
            full_label: label.into(),
            value: value.into(),
            progress: Some(0.5),
            pace: None,
            color: [0, 0, 0],
            tinted: false,
            resets_at: None,
            icon: Icon {
                name: "codex",
                badge: None,
                tint: [0, 0, 0],
            },
            limit_value: LimitValue::Remaining,
            reset: reset.map(str::to_owned),
            accounts: None,
            notes: Vec::new(),
            segments: Vec::new(),
            group: None,
        }
    }

    fn view(rows: Vec<Row>, labels: bool, values: bool) -> WidgetView {
        WidgetView {
            named_group: false,
            id: "dock".into(),
            style: TaskbarWidgetStyle::Glance,
            icon: None,
            provider: None,
            rows,
            show_labels: labels,
            show_values: values,
            show_account_count: true,
            show_pace: false,
            show_pace_percentage: false,
            color_pace: true,
            pace_reserve_positive: false,
            card: Vec::new(),
        }
    }

    #[test]
    fn summaries_follow_live_per_quota_preferences() {
        let provider = ProviderId::lookup("codex").unwrap();
        let defaults = summary_widget(provider, &[]);
        let mut configured = defaults.indicators[0].clone();
        configured.limit_value = LimitValue::Used;
        let used = summary_widget(provider, &[configured.clone()]);
        assert_eq!(used.indicators[0].limit_value, LimitValue::Used);
        assert_eq!(used.indicators[1].limit_value, LimitValue::Remaining);
        configured.provider_id = "claude".into();
        assert_eq!(
            summary_widget(provider, &[configured]).indicators[0].limit_value,
            LimitValue::Remaining
        );
        assert_eq!(
            summary_widget(provider, &[]).indicators[0].limit_value,
            LimitValue::Remaining
        );
    }

    #[test]
    fn one_quota_reads_as_a_headline_over_its_caption() {
        let one = vec![row("5h", "46%", Some("18m"))];
        assert_eq!(
            band_text(&view(one.clone(), true, true)),
            ("46%".into(), "5h \u{00b7} 18m".into())
        );
        assert_eq!(
            band_text(&view(one.clone(), true, false)),
            ("18m".into(), "5h".into())
        );
        assert_eq!(
            band_text(&view(vec![row("5h", "46%", None)], false, false)),
            ("46%".into(), String::new())
        );
    }

    #[test]
    fn two_quotas_take_a_line_each() {
        let rows = vec![row("5h", "46%", Some("18m")), row("7d", "25%", None)];
        assert_eq!(
            band_text(&view(rows.clone(), true, true)),
            ("5h 46% 18m".into(), "7d 25%".into())
        );
        assert_eq!(
            band_text(&view(rows, false, false)),
            ("18m".into(), "25%".into())
        );
    }

    #[test]
    fn derived_icons_match_model_resolve_for_every_provider_and_theme() {
        let limits = ProviderLimits::default();
        for kind in ProviderKind::ALL {
            let provider = ProviderId::primary(kind);
            let widget = TaskbarWidget::for_provider(provider);
            for colored_icons in [true, false] {
                let light_view = model::resolve(
                    &widget,
                    &limits,
                    Appearance {
                        light: true,
                        colored_icons,
                        accent: [12, 34, 56],
                    },
                );
                let dark_view = model::resolve(
                    &widget,
                    &limits,
                    Appearance {
                        light: false,
                        colored_icons,
                        accent: [12, 34, 56],
                    },
                );
                if crate::providers::registry::descriptor(kind)
                    .default_tray_metrics
                    .is_empty()
                {
                    assert_eq!(light_view.icon, None);
                    assert_eq!(dark_view.icon, None);
                    continue;
                }
                let expected_light = light_view.icon.as_ref().expect("light icon");
                let expected_dark = dark_view.icon.as_ref().expect("dark icon");
                let derived_light = icon_for_kind(kind, colored_icons, true);
                let derived_dark = icon_for_kind(kind, colored_icons, false);
                assert_eq!(derived_light.name, expected_light.name);
                assert_eq!(derived_light.tint, expected_light.tint);
                assert_eq!(derived_dark.name, expected_dark.name);
                assert_eq!(derived_dark.tint, expected_dark.tint);
            }
        }
    }

    #[test]
    fn band_icon_pair_respects_show_icon_and_group_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let limits = ProviderLimits::default();
        let provider = ProviderId::primary(ProviderKind::Codex);
        let mut hidden = TaskbarWidget::dock_for_provider(provider);
        hidden.show_icon = false;
        let dark = model::resolve(
            &hidden,
            &limits,
            Appearance {
                light: false,
                colored_icons: true,
                accent: [0, 120, 212],
            },
        );
        let mut store = IconStore::with_directory(Some(dir.path().to_path_buf()));
        assert_eq!(band_icon_pair(&dark, true, &mut store), None);

        // Even when a group has no live members (`dark.provider == None`),
        // `band_icon_pair` still resolves the light tint from `dark.rows[0]`.
        let mut grouped = view(vec![row("5h", "46%", None)], true, true);
        grouped.icon = Some(icon_for_kind(ProviderKind::Codex, false, false));
        let pair = band_icon_pair(&grouped, false, &mut store).unwrap();
        assert!(pair.light.ends_with("codex-000000.png"));
        assert!(pair.dark.ends_with("codex-ffffff.png"));
        assert!(Path::new(&pair.light).is_file());
        assert!(Path::new(&pair.dark).is_file());
    }

    #[test]
    fn icon_store_restores_deleted_png_on_next_request_and_follows_tints() {
        let dir = tempfile::tempdir().unwrap();
        let icon_light = icon_for_kind(ProviderKind::Codex, false, true);
        let icon_colored = icon_for_kind(ProviderKind::Claude, true, true);

        let mut req1 = IconStore::with_directory(Some(dir.path().to_path_buf()));
        let first_path = req1.icon_file(&icon_light).unwrap();
        assert!(Path::new(&first_path).is_file());
        // Duplicate lookup in the same request returns the exact same path.
        assert_eq!(
            req1.icon_file(&icon_light).as_deref(),
            Some(first_path.as_str())
        );

        // Delete the PNG between requests: the next request must recreate it.
        fs::remove_file(&first_path).unwrap();
        assert!(!Path::new(&first_path).exists());

        let mut req2 = IconStore::with_directory(Some(dir.path().to_path_buf()));
        let restored_path = req2.icon_file(&icon_light).unwrap();
        assert_eq!(restored_path, first_path);
        assert!(Path::new(&restored_path).is_file());

        // Switching tint writes a distinct PNG immediately.
        let colored_path = req2.icon_file(&icon_colored).unwrap();
        assert_ne!(colored_path, restored_path);
        assert!(Path::new(&colored_path).is_file());
    }

    #[test]
    fn icon_store_handles_missing_oversized_and_unavailable_directories() {
        // Missing directory is created on demand.
        let parent = tempfile::tempdir().unwrap();
        let nested = parent.path().join("custom").join("icons");
        let icon = icon_for_kind(ProviderKind::Codex, true, false);
        let mut store = IconStore::with_directory(Some(nested.clone()));
        let created = store.icon_file(&icon).unwrap();
        assert!(Path::new(&created).is_file());

        // Oversized directory exceeds MAX_ICON_DIR_SCAN and falls back safely.
        let big = tempfile::tempdir().unwrap();
        for index in 0..=MAX_ICON_DIR_SCAN {
            fs::write(big.path().join(format!("filler-{index}.txt")), b"x").unwrap();
        }
        assert!(scan_icon_dir(big.path()).is_none());
        let mut fallback_store = IconStore::with_directory(Some(big.path().to_path_buf()));
        let path = fallback_store.icon_file(&icon).unwrap();
        assert!(Path::new(&path).is_file());

        // Unavailable directory returns None cleanly.
        let mut none_store = IconStore::with_directory(None);
        assert_eq!(none_store.icon_file(&icon), None);

        // Unknown icon name returns None cleanly.
        let mut unknown_store = IconStore::with_directory(Some(nested));
        let bogus = model::Icon {
            name: "nonexistent-provider-mark",
            badge: None,
            tint: [1, 2, 3],
        };
        assert_eq!(unknown_store.icon_file(&bogus), None);
    }

    #[test]
    fn icon_store_handles_parallel_requests_creating_missing_pngs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let dir = path.clone();
                thread::spawn(move || {
                    let mut store = IconStore::with_directory(Some(dir));
                    let light = icon_for_kind(ProviderKind::Codex, false, true);
                    let dark = icon_for_kind(ProviderKind::Codex, false, false);
                    let p1 = store.icon_file(&light).unwrap();
                    let p2 = store.icon_file(&dark).unwrap();
                    (p1, p2)
                })
            })
            .collect();
        let mut expected: Option<(String, String)> = None;
        for handle in handles {
            let pair = handle.join().unwrap();
            assert!(Path::new(&pair.0).is_file());
            assert!(Path::new(&pair.1).is_file());
            if let Some(prev) = &expected {
                assert_eq!(&pair, prev);
            } else {
                expected = Some(pair);
            }
        }
        // No leftover temp files.
        let leftovers: Vec<_> = fs::read_dir(&path)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().extension() == Some(OsStr::new("tmp")))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn format_reset_clock_matches_shared_formatter() {
        let now = Utc::now();
        let today = now.with_timezone(&Local).date_naive();
        let time_format = TimeFormat::current();
        for offset_hours in [1_i64, 48] {
            let target = now + chrono::Duration::hours(offset_hours);
            assert_eq!(
                format_reset_clock(target, today, time_format),
                crate::format::reset_clock(target)
            );
        }
    }
}
