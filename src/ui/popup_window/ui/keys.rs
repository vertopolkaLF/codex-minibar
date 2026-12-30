//! OpenRouter key administration on the OpenRouter tab.
//!
//! Every account lists its keys at the top of its section, in place of the
//! per-key spending cards. Without a management key the list holds the keys
//! this app tracks, each removable from the app. With one it holds every key
//! on the account with its spend, an editor that expands in place, inline
//! delete confirmation, and New key / one-time reveal pages that replace the
//! account's section while open. Network calls run on the background
//! executor; the plaintext of a created key lives only in [`Reveal`] and is
//! wiped when that page closes or the popup hides.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Local, Utc};
use gpui::{
    AnyElement, AppContext as _, ClickEvent, ClipboardItem, Context, Entity, Focusable as _, Hsla,
    InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Transformation, Window, div, prelude::FluentBuilder as _, px, radians,
};
use zeroize::Zeroizing;

use super::{
    components::{self, Severity, caption, nowrap},
    root::{PopupRoot, eid},
};
use crate::ui::gui::{
    color::HslaExt,
    fx,
    input::{InputColors, InputEvent, TextInput},
    kit,
    mark::icon,
};
use crate::{
    providers::openrouter::admin::{self, KeyPatch, LimitReset, ManagedKey, NewKey},
    quota::limits::{LimitWindow, SpendingSummary},
    settings::OpenRouterAccount,
    ui::popup_window::*,
};

/// Keys listed before the "Show all" row.
const COLLAPSED_ROWS: usize = 6;
/// Upper bound of an open editor; only limits the reveal while it animates.
const EDITOR_CAP: f32 = 460.0;
/// Upper bound of one collapsed row while it grows in or collapses away.
const ROW_CAP: f32 = 96.0;
/// Horizontal travel of a page sliding in over the account's cards.
const PAGE_SLIDE: f32 = 28.0;
/// Fluent's critical button fill; readable with white text in both themes.
const CRITICAL_FILL: (u8, u8, u8) = (196, 43, 28);
/// Row ids of tracked keys the management list does not show; management
/// hashes never carry it.
const TRACKED_ROW: &str = "app:";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RowId {
    account: String,
    hash: String,
}

#[derive(Default)]
struct AccountKeys {
    credentials_revision: u64,
    keys: Vec<ManagedKey>,
    loaded: bool,
    loading: bool,
    /// Refetch on the next render (popup reopened, refresh, or a change).
    stale: bool,
    /// The stored list from an earlier run was already looked up.
    cache_checked: bool,
    error: Option<String>,
    generation: u64,
}

/// A key this app tracks, as the quota worker last sampled it.
#[derive(Clone)]
struct TrackedKey {
    /// This app's id for the key, not OpenRouter's hash.
    id: String,
    name: String,
    masked: Option<String>,
    spending: SpendingSummary,
    has_live_usage: bool,
    expires_at: Option<DateTime<Utc>>,
    disabled: bool,
}

/// One row of an account's key list.
enum ListedKey {
    /// A key from the management API; `tracked` is this app's id for it.
    Managed {
        key: ManagedKey,
        tracked: Option<String>,
    },
    /// A tracked key without a management entry: the account has no
    /// management key, its list has not loaded, or the key is gone there.
    Tracked(TrackedKey),
}

impl ListedKey {
    fn hash(&self) -> String {
        match self {
            Self::Managed { key, .. } => key.hash.clone(),
            Self::Tracked(key) => format!("{TRACKED_ROW}{}", key.id),
        }
    }

    fn tracked_id(&self) -> Option<&str> {
        match self {
            Self::Managed { tracked, .. } => tracked.as_deref(),
            Self::Tracked(key) => Some(&key.id),
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Managed { key, .. } => &key.name,
            Self::Tracked(key) => &key.name,
        }
    }
}

/// What a collapsed row shows, whichever source the key came from.
struct KeyRowView {
    expired: bool,
    disabled: bool,
    percent: Option<f32>,
    amount: String,
    summary: String,
    /// Bottom-right note: today's spend, or a tracked key's next reset.
    aside: Option<String>,
    /// The "This app" badge; every tracked-only row is this app's anyway.
    badge: bool,
}

impl KeyRowView {
    fn new(listed: &ListedKey, now: DateTime<Utc>) -> Self {
        match listed {
            ListedKey::Managed { key, tracked } => Self {
                expired: key.expires_at.is_some_and(|at| at <= now),
                disabled: key.disabled,
                percent: used_percent(key.period_usage_microusd(), key.limit_microusd),
                amount: format_micro_usd(key.period_usage_microusd()),
                summary: key_summary(key, now),
                aside: (!key.is_expired(now) && !key.disabled).then(|| {
                    crate::i18n::format(
                        "openrouter-keys-today",
                        &[("amount", format_micro_usd(key.usage_daily_microusd))],
                    )
                }),
                badge: tracked.is_some(),
            },
            ListedKey::Tracked(key) => {
                let expired = key.expires_at.is_some_and(|at| at <= now);
                Self {
                    expired,
                    disabled: key.disabled,
                    percent: key
                        .has_live_usage
                        .then(|| {
                            used_percent(key.spending.used_microusd, key.spending.limit_microusd)
                        })
                        .flatten(),
                    amount: tracked_amount(key),
                    summary: tracked_summary(key, now),
                    aside: key
                        .spending
                        .resets_at
                        .filter(|_| !expired && !key.disabled)
                        .map(|at| {
                            format!(
                                "{} {}",
                                crate::i18n::tr("resets-in"),
                                format_reset_in(Some(at))
                            )
                        }),
                    badge: false,
                }
            }
        }
    }
}

/// Inline "Remove from app" confirmation for one row.
struct Untrack {
    row: RowId,
    busy: bool,
    error: Option<String>,
}

struct Editor {
    row: RowId,
    reset: LimitReset,
    byok: bool,
    saving: bool,
    toggling: bool,
    deleting: bool,
    error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expiry {
    Hour,
    Day,
    Week,
    Month,
    Quarter,
    HalfYear,
    Year,
    Never,
}

impl Expiry {
    /// Same choices, in the same order, as OpenRouter's own key form.
    const ALL: [Self; 8] = [
        Self::Hour,
        Self::Day,
        Self::Week,
        Self::Month,
        Self::Quarter,
        Self::HalfYear,
        Self::Year,
        Self::Never,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Hour => crate::i18n::tr("openrouter-keys-expires-1-hour"),
            Self::Day => crate::i18n::tr("openrouter-keys-expires-1-day"),
            Self::Week => crate::i18n::tr("openrouter-keys-expires-7-days"),
            Self::Month => crate::i18n::tr("openrouter-keys-expires-30-days"),
            Self::Quarter => crate::i18n::tr("openrouter-keys-expires-90-days"),
            Self::HalfYear => crate::i18n::tr("openrouter-keys-expires-180-days"),
            Self::Year => crate::i18n::tr("openrouter-keys-expires-1-year"),
            Self::Never => crate::i18n::tr("openrouter-keys-expires-never"),
        }
    }

    fn at(self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let lifetime = match self {
            Self::Hour => chrono::Duration::hours(1),
            Self::Day => chrono::Duration::days(1),
            Self::Week => chrono::Duration::days(7),
            Self::Month => chrono::Duration::days(30),
            Self::Quarter => chrono::Duration::days(90),
            Self::HalfYear => chrono::Duration::days(180),
            Self::Year => chrono::Duration::days(365),
            Self::Never => return None,
        };
        Some(now + lifetime)
    }
}

struct CreateForm {
    operation: u64,
    provider: ProviderId,
    account: String,
    reset: LimitReset,
    expiry: Expiry,
    byok: bool,
    track: bool,
    saving: bool,
    error: Option<String>,
}

enum TrackState {
    Saving,
    Saved,
    Failed(String),
}

struct Reveal {
    operation: u64,
    provider: ProviderId,
    account: String,
    key: ManagedKey,
    secret: Zeroizing<String>,
    copied: bool,
    tracking: Option<TrackState>,
}

enum KeyPage {
    Create(CreateForm),
    Reveal(Reveal),
}

impl KeyPage {
    fn pinned(&self) -> bool {
        matches!(
            self,
            Self::Reveal(_) | Self::Create(CreateForm { saving: true, .. })
        )
    }

    fn creating(&self, operation: u64) -> bool {
        matches!(self, Self::Create(form) if form.saving && form.operation == operation)
    }

    fn provider(&self) -> ProviderId {
        match self {
            Self::Create(form) => form.provider,
            Self::Reveal(reveal) => reveal.provider,
        }
    }

    fn tag(&self) -> &'static str {
        match self {
            Self::Create(_) => "create",
            Self::Reveal(_) => "reveal",
        }
    }
}

struct Inputs {
    limit: Entity<TextInput>,
    name: Entity<TextInput>,
    new_limit: Entity<TextInput>,
    _subscriptions: Vec<Subscription>,
}

/// Key administration state for every OpenRouter account in the popup.
#[derive(Default)]
pub(crate) struct KeyAdmin {
    next_operation: u64,
    accounts: HashMap<String, AccountKeys>,
    open_row: Option<RowId>,
    editor: Option<Editor>,
    confirm_delete: Option<RowId>,
    page: Option<KeyPage>,
    show_all: HashSet<String>,
    /// Deleted rows collapse before they leave the list.
    removing: HashSet<RowId>,
    untrack: Option<Untrack>,
    /// `(account, key id)` of tracked keys removed from the app; hidden until
    /// the next quota sample drops them.
    untracked: HashSet<(String, String)>,
    inputs: Option<Inputs>,
}

impl KeyAdmin {
    // A replaced directory may still have requests in flight. Never reuse
    // its request id, even after removing and re-adding the same account.
    fn operation(&mut self) -> u64 {
        self.next_operation = self.next_operation.wrapping_add(1);
        self.next_operation
    }

    pub(super) fn sync_credentials(&mut self, settings: &Settings) {
        self.accounts.retain(|id, entry| {
            settings.instances.iter().any(|instance| {
                instance.credentials_revision == entry.credentials_revision
                    && instance
                        .openrouter
                        .as_ref()
                        .is_some_and(|account| account.id == *id)
            })
        });
        if self.open_row.as_ref().is_some_and(|row| {
            !row.hash.starts_with(TRACKED_ROW) && !self.accounts.contains_key(&row.account)
        }) {
            self.open_row = None;
            self.editor = None;
            self.confirm_delete = None;
        }
        self.removing.retain(|row| {
            row.hash.starts_with(TRACKED_ROW) || self.accounts.contains_key(&row.account)
        });
    }

    fn begin_load(&mut self, account: &str, revision: u64) -> Option<(u64, bool)> {
        if self.accounts.get(account).is_some_and(|entry| {
            entry.credentials_revision == revision
                && (entry.loading || ((entry.loaded || entry.error.is_some()) && !entry.stale))
        }) {
            return None;
        }
        let generation = self.operation();
        let entry = self.accounts.entry(account.to_owned()).or_default();
        if entry.credentials_revision != revision {
            *entry = AccountKeys {
                credentials_revision: revision,
                ..Default::default()
            };
        }
        entry.loading = true;
        entry.stale = false;
        entry.generation = generation;
        let check_cache = !entry.loaded && !std::mem::replace(&mut entry.cache_checked, true);
        Some((generation, check_cache))
    }

    fn loading(&mut self, account: &str, generation: u64) -> Option<&mut AccountKeys> {
        self.accounts
            .get_mut(account)
            .filter(|entry| entry.loading && entry.generation == generation)
    }

    fn finish_tracking(&mut self, operation: u64, result: anyhow::Result<()>) {
        if let Some(KeyPage::Reveal(reveal)) = self.page.as_mut()
            && reveal.operation == operation
        {
            reveal.tracking = Some(match result {
                Ok(()) => TrackState::Saved,
                Err(error) => TrackState::Failed(format!("{error:#}")),
            });
        }
    }

    /// Every list is refetched the next time it is shown.
    pub(super) fn mark_stale(&mut self) {
        for account in self.accounts.values_mut() {
            account.stale = true;
        }
    }

    /// The popup hid: forms are abandoned and a revealed key is wiped.
    pub(super) fn on_hidden(&mut self) {
        self.page = None;
        self.open_row = None;
        self.editor = None;
        self.confirm_delete = None;
        self.untrack = None;
        crate::ui::popup::set_reveal_pinned(false);
    }
}

/// Dollar amount typed by the user, in micro-dollars. Empty means no limit.
pub(crate) fn parse_limit(text: &str) -> Result<Option<u64>, ()> {
    if !is_amount_draft(text) {
        return Err(());
    }
    let cleaned = text.replace(',', ".");
    if cleaned.is_empty() {
        return Ok(None);
    }
    let value = cleaned.parse::<f64>().map_err(|_| ())?;
    if !value.is_finite() || !(0.0..=1_000_000_000.0).contains(&value) {
        return Err(());
    }
    Ok(Some(crate::format::money::from_usd(value)))
}

/// Whether `text` can be a dollar amount being typed: digits with at most one
/// decimal separator and two decimals. Anything else never reaches the field.
fn is_amount_draft(text: &str) -> bool {
    let mut parts = text.splitn(2, ['.', ',']);
    let whole = parts.next().unwrap_or_default();
    let cents = parts.next().unwrap_or_default();
    whole.len() <= 10
        && cents.len() <= 2
        && whole
            .chars()
            .chain(cents.chars())
            .all(|c| c.is_ascii_digit())
}

/// Where a row sits in the key list. Clipping in GPUI is rectangular, so tints
/// on the outer rows must round their own corners to stay inside the card.
#[derive(Clone, Copy)]
struct RowEdge {
    first: bool,
    last: bool,
}

/// Full-size tint behind a row's content, rounded to match the card's edge.
fn edge_layer(edge: RowEdge, color: Hsla, card_radius: f32) -> Option<AnyElement> {
    (color.a > 0.001).then(|| {
        let radius = px(card_radius - 1.0);
        div()
            .absolute()
            .inset_0()
            .when(edge.first, |el| el.rounded_tl(radius).rounded_tr(radius))
            .when(edge.last, |el| el.rounded_bl(radius).rounded_br(radius))
            .bg(color)
            .into_any_element()
    })
}

/// Editable text for a stored limit: `25`, `12.5`, or empty for none.
fn limit_text(limit: Option<u64>) -> String {
    limit.map_or_else(String::new, |limit| {
        format!("{:.2}", crate::format::money::to_usd(limit))
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    })
}

// A BYOK/reset-only edit must not quantize an existing sub-cent limit.
fn editor_limit(text: &str, original: Option<u64>) -> Result<Option<u64>, ()> {
    if text == limit_text(original) {
        Ok(original)
    } else {
        parse_limit(text)
    }
}

fn reset_suffix(reset: LimitReset) -> Option<&'static str> {
    match reset {
        LimitReset::Never => None,
        LimitReset::Daily => Some(crate::i18n::tr("openrouter-keys-resets-daily")),
        LimitReset::Weekly => Some(crate::i18n::tr("openrouter-keys-resets-weekly")),
        LimitReset::Monthly => Some(crate::i18n::tr("openrouter-keys-resets-monthly")),
    }
}

/// "$3.40 of $10 · resets monthly", "No limit · expires Oct 31".
fn key_summary(key: &ManagedKey, now: DateTime<Utc>) -> String {
    limit_summary(
        format_micro_usd(key.period_usage_microusd()),
        key.limit_microusd,
        reset_suffix(key.limit_reset),
        key.expires_at,
        now,
    )
}

/// The same summary for a tracked key, from its last quota sample.
fn tracked_summary(key: &TrackedKey, now: DateTime<Utc>) -> String {
    let reset = match key.spending.reset_kind.as_deref() {
        Some("daily") => reset_suffix(LimitReset::Daily),
        Some("weekly") => reset_suffix(LimitReset::Weekly),
        Some("monthly") => reset_suffix(LimitReset::Monthly),
        _ => None,
    };
    limit_summary(
        tracked_amount(key),
        key.spending.limit_microusd,
        reset,
        key.expires_at,
        now,
    )
}

/// Spend of a tracked key; unknown until its usage was fetched.
fn tracked_amount(key: &TrackedKey) -> String {
    if key.has_live_usage {
        format_micro_usd(key.spending.used_microusd)
    } else {
        "?.??".into()
    }
}

fn limit_summary(
    amount: String,
    limit: Option<u64>,
    reset: Option<&'static str>,
    expires_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> String {
    let mut parts = Vec::new();
    match limit {
        Some(limit) => parts.push(crate::i18n::format(
            "openrouter-keys-of-limit",
            &[("amount", amount), ("limit", format_micro_usd(limit))],
        )),
        None => parts.push(crate::i18n::tr("openrouter-keys-no-limit").to_owned()),
    }
    if limit.is_some()
        && let Some(reset) = reset
    {
        parts.push(reset.to_owned());
    }
    if let Some(expires) = expires_at {
        let date = crate::i18n::month_day(expires.with_timezone(&Local));
        parts.push(if expires <= now {
            crate::i18n::format("openrouter-keys-expired-on", &[("date", date)])
        } else {
            crate::i18n::format("openrouter-keys-expires-on", &[("date", date)])
        });
    }
    parts.join(" · ")
}

/// Used share of the limit in percent, if the key has one.
fn used_percent(used: u64, limit: Option<u64>) -> Option<f32> {
    let limit = limit.filter(|limit| *limit > 0)?;
    Some((used as f64 / limit as f64 * 100.0).clamp(0.0, 100.0) as f32)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Accent,
    Standard,
    Subtle,
    Danger,
    Critical,
}

// Masked labels are partial identifiers. Only a one-to-one match is
// strong enough to remove the local secret when deleting a remote key.
fn unique_tracked_id(
    key: &ManagedKey,
    managed: &[ManagedKey],
    tracked: &[TrackedKey],
) -> Option<String> {
    let mut candidates = tracked.iter().filter(|candidate| {
        candidate
            .masked
            .as_deref()
            .is_some_and(|mask| key.matches_mask(mask))
    });
    let candidate = candidates.next()?;
    let mask = candidate.masked.as_deref()?;
    (candidates.next().is_none()
        && managed
            .iter()
            .filter(|other| other.matches_mask(mask))
            .take(2)
            .count()
            == 1)
        .then(|| candidate.id.clone())
}

impl PopupRoot {
    // ----- data ---------------------------------------------------------------

    pub(super) fn openrouter_account(&self, provider: ProviderId) -> Option<OpenRouterAccount> {
        self.ui
            .settings
            .instance(provider)
            .and_then(|instance| instance.openrouter.clone())
    }

    /// The keys this app tracks for the account, from the last quota sample.
    fn tracked_keys(&self, provider: ProviderId, account: &str) -> Vec<TrackedKey> {
        self.limits
            .get(provider)
            .openrouter_accounts
            .iter()
            .filter(|snapshot| snapshot.id == account)
            .flat_map(|snapshot| snapshot.api_keys.iter().enumerate())
            .map(|(index, key)| TrackedKey {
                id: key.id.clone(),
                name: key
                    .local_name
                    .as_deref()
                    .or(key.label.as_deref())
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map_or_else(
                        || crate::i18n::format("key-39df89", &[("v0", (index + 1).to_string())]),
                        str::to_owned,
                    ),
                masked: key
                    .masked_key
                    .as_deref()
                    .map(str::trim)
                    .filter(|mask| !mask.is_empty())
                    .map(str::to_owned),
                spending: key.spending.clone(),
                has_live_usage: key.has_live_usage,
                expires_at: key.expires_at,
                disabled: key.disabled,
            })
            .collect()
    }

    /// The account's list: management keys first, then tracked keys the
    /// management list does not show. Removed rows stay while they collapse.
    fn listed_keys(
        &mut self,
        provider: ProviderId,
        account: &str,
        managed: Option<&[ManagedKey]>,
    ) -> Vec<ListedKey> {
        let tracked = self.tracked_keys(provider, account);
        // A removal is settled once the quota sample no longer has the key.
        self.keys
            .untracked
            .retain(|(owner, id)| owner != account || tracked.iter().any(|key| key.id == *id));
        let tracked = tracked
            .into_iter()
            .filter(|key| {
                !self
                    .keys
                    .untracked
                    .contains(&(account.to_owned(), key.id.clone()))
                    || self.keys.removing.contains(&RowId {
                        account: account.to_owned(),
                        hash: format!("{TRACKED_ROW}{}", key.id),
                    })
            })
            .collect::<Vec<_>>();
        let Some(managed) = managed else {
            return tracked.into_iter().map(ListedKey::Tracked).collect();
        };
        let mut matched = HashSet::new();
        let mut rows = managed
            .iter()
            .map(|key| {
                let tracked = unique_tracked_id(key, managed, &tracked);
                if let Some(id) = &tracked {
                    matched.insert(id.clone());
                }
                ListedKey::Managed {
                    key: key.clone(),
                    tracked,
                }
            })
            .collect::<Vec<_>>();
        // A key without a fingerprint yet cannot be matched; listing it would
        // show it twice until its first sample.
        rows.extend(
            tracked
                .into_iter()
                .filter(|key| key.masked.is_some() && !matched.contains(&key.id))
                .map(ListedKey::Tracked),
        );
        rows
    }

    fn ensure_keys_loaded(&mut self, provider: ProviderId, account: &str, cx: &mut Context<Self>) {
        let revision = self.ui.credentials_revision(provider);
        let Some((generation, check_cache)) = self.keys.begin_load(account, revision) else {
            return;
        };
        let account = account.to_owned();
        cx.spawn(async move |this, cx| {
            // Paint the list stored by an earlier run while the fresh one loads.
            if check_cache {
                let lookup = account.clone();
                let cached = cx
                    .background_executor()
                    .spawn(async move { admin::load_cached_keys(&lookup) })
                    .await;
                match cached {
                    Ok(Some(keys)) => {
                        let _ = this.update(cx, |this, cx| {
                            if let Some(entry) = this.keys.loading(&account, generation)
                                && !entry.loaded
                            {
                                entry.keys = keys;
                                entry.loaded = true;
                                cx.notify();
                            }
                        });
                    }
                    Ok(None) => {}
                    Err(error) => crate::platform::logger::info(format!(
                        "OpenRouter cached key list unavailable: {error:#}"
                    )),
                }
            }
            let lookup = account.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let management_key = admin::load_management_key(&lookup)?;
                    let keys = admin::list_keys(&management_key)?;
                    if let Err(error) = admin::save_cached_keys(&lookup, &management_key, &keys) {
                        crate::platform::logger::info(format!(
                            "OpenRouter key list was not cached: {error:#}"
                        ));
                    }
                    Ok::<_, anyhow::Error>(keys)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(entry) = this.keys.loading(&account, generation) else {
                    return;
                };
                entry.loading = false;
                match result {
                    Ok(keys) => {
                        entry.keys = keys;
                        entry.loaded = true;
                        entry.error = None;
                    }
                    Err(error) => entry.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Runs one management call off the UI thread, then `done` on it.
    fn run_key_admin<T: Send + 'static>(
        &mut self,
        account: String,
        work: impl FnOnce(&str) -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let management_key = admin::load_management_key(&account)?;
                    work(&management_key)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                done(this, result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// A key changed: refetch the list and the account's quota cards.
    fn after_key_change(&mut self, provider: ProviderId, account: &str) {
        if let Some(entry) = self.keys.accounts.get_mut(account) {
            entry.stale = true;
        }
        for (worker, commands) in self.state.worker_commands() {
            if worker == provider {
                let _ = commands.send(crate::providers::worker::WorkerCommand::Refresh);
            }
        }
    }

    fn replace_key(&mut self, account: &str, key: ManagedKey) {
        if let Some(entry) = self.keys.accounts.get_mut(account)
            && let Some(slot) = entry.keys.iter_mut().find(|slot| slot.hash == key.hash)
        {
            *slot = key;
        }
    }

    fn find_key(&self, row: &RowId) -> Option<ManagedKey> {
        self.keys
            .accounts
            .get(&row.account)?
            .keys
            .iter()
            .find(|key| key.hash == row.hash)
            .cloned()
    }

    fn ensure_key_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.keys.inputs.is_some() {
            return;
        }
        let amount_input = |window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut input = TextInput::new(window, cx);
                input.accept = Some(is_amount_draft);
                input
            })
        };
        let limit = amount_input(window, cx);
        let name = cx.new(|cx| TextInput::new(window, cx));
        let new_limit = amount_input(window, cx);
        let subscriptions = vec![
            cx.subscribe(&limit, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Submit => this.save_editor(cx),
                _ => cx.notify(),
            }),
            cx.subscribe(&name, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Submit => this.submit_create(cx),
                _ => cx.notify(),
            }),
            cx.subscribe(&new_limit, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Submit => this.submit_create(cx),
                _ => cx.notify(),
            }),
        ];
        self.keys.inputs = Some(Inputs {
            limit,
            name,
            new_limit,
            _subscriptions: subscriptions,
        });
    }

    fn input_text(
        &self,
        pick: impl Fn(&Inputs) -> &Entity<TextInput>,
        cx: &Context<Self>,
    ) -> String {
        self.keys
            .inputs
            .as_ref()
            .map(|inputs| pick(inputs).read(cx).text())
            .unwrap_or_default()
    }

    // ----- actions ------------------------------------------------------------

    fn toggle_key_row(&mut self, row: RowId, window: &mut Window, cx: &mut Context<Self>) {
        self.keys.confirm_delete = None;
        self.keys.untrack = None;
        if self.keys.open_row.as_ref() == Some(&row) {
            self.keys.open_row = None;
            self.keys.editor = None;
            cx.notify();
            return;
        }
        // A tracked-only row has no editor, just its details and removal.
        let Some(key) = self.find_key(&row) else {
            self.keys.editor = None;
            self.keys.open_row = Some(row);
            cx.notify();
            return;
        };
        self.keys.editor = Some(Editor {
            row: row.clone(),
            reset: key.limit_reset,
            byok: key.include_byok_in_limit,
            saving: false,
            toggling: false,
            deleting: false,
            error: None,
        });
        self.keys.open_row = Some(row);
        if let Some(inputs) = &self.keys.inputs {
            let limit = inputs.limit.clone();
            limit.update(cx, |input, cx| {
                input.set_text(limit_text(key.limit_microusd), cx)
            });
            let focus = limit.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn save_editor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.keys.editor.as_ref() else {
            return;
        };
        if editor.saving || self.keys.confirm_delete.is_some() || self.keys.untrack.is_some() {
            return;
        }
        let row = editor.row.clone();
        let Some(key) = self.find_key(&row) else {
            return;
        };
        let Ok(limit) = editor_limit(
            &self.input_text(|inputs| &inputs.limit, cx),
            key.limit_microusd,
        ) else {
            if let Some(editor) = self.keys.editor.as_mut() {
                editor.error = Some(crate::i18n::tr("openrouter-keys-invalid-amount").into());
            }
            cx.notify();
            return;
        };
        let patch = editor_patch(&key, limit, editor.reset, editor.byok);
        if patch.is_empty() {
            self.keys.open_row = None;
            self.keys.editor = None;
            cx.notify();
            return;
        }
        let Some(provider) = self.key_provider(&row.account) else {
            return;
        };
        if let Some(editor) = self.keys.editor.as_mut() {
            editor.saving = true;
            editor.error = None;
        }
        let hash = row.hash.clone();
        self.run_key_admin(
            row.account.clone(),
            move |management_key| admin::update_key(management_key, &hash, &patch),
            move |this, result, _| match result {
                Ok(updated) => {
                    this.replace_key(&row.account, updated);
                    if this.keys.editor.as_ref().is_some_and(|e| e.row == row) {
                        this.keys.open_row = None;
                        this.keys.editor = None;
                    }
                    this.after_key_change(provider, &row.account);
                }
                Err(error) => {
                    if let Some(editor) = this.keys.editor.as_mut().filter(|e| e.row == row) {
                        editor.saving = false;
                        editor.error = Some(format!("{error:#}"));
                    }
                }
            },
            cx,
        );
        cx.notify();
    }

    /// Enabling or disabling is reversible, so it applies at once.
    fn toggle_key_enabled(&mut self, row: RowId, cx: &mut Context<Self>) {
        let Some(key) = self.find_key(&row) else {
            return;
        };
        let Some(provider) = self.key_provider(&row.account) else {
            return;
        };
        match self.keys.editor.as_mut() {
            Some(editor) if editor.row == row && !editor.toggling => {
                editor.toggling = true;
                editor.error = None;
            }
            _ => return,
        }
        let disabled = !key.disabled;
        let hash = row.hash.clone();
        self.run_key_admin(
            row.account.clone(),
            move |management_key| {
                admin::update_key(
                    management_key,
                    &hash,
                    &KeyPatch {
                        disabled: Some(disabled),
                        ..KeyPatch::default()
                    },
                )
            },
            move |this, result, _| {
                let editor = this.keys.editor.as_mut().filter(|e| e.row == row);
                match result {
                    Ok(updated) => {
                        if let Some(editor) = editor {
                            editor.toggling = false;
                        }
                        this.replace_key(&row.account, updated);
                        this.after_key_change(provider, &row.account);
                    }
                    Err(error) => {
                        if let Some(editor) = editor {
                            editor.toggling = false;
                            editor.error = Some(format!("{error:#}"));
                        }
                    }
                }
            },
            cx,
        );
        cx.notify();
    }

    /// Deletes the key on OpenRouter; a tracked key also leaves this app.
    fn delete_key(&mut self, row: RowId, tracked: Option<String>, cx: &mut Context<Self>) {
        let Some(provider) = self.key_provider(&row.account) else {
            return;
        };
        match self.keys.editor.as_mut() {
            Some(editor) if editor.row == row && !editor.deleting => {
                editor.deleting = true;
                editor.error = None;
            }
            _ => return,
        }
        let revision = self.ui.credentials_revision(provider);
        let hash = row.hash.clone();
        self.run_key_admin(
            row.account.clone(),
            move |management_key| admin::delete_key(management_key, &hash),
            move |this, result, _| match result {
                Ok(()) => {
                    if this.keys.open_row.as_ref() == Some(&row) {
                        this.keys.open_row = None;
                        this.keys.editor = None;
                        this.keys.confirm_delete = None;
                    }
                    this.keys.removing.insert(row.clone());
                    if let Some(key_id) = tracked
                        && this.ui.credentials_revision(provider) == revision
                        && this.key_provider(&row.account) == Some(provider)
                    {
                        this.keys
                            .untracked
                            .insert((row.account.clone(), key_id.clone()));
                        let account = row.account.clone();
                        std::thread::spawn(move || {
                            crate::app::actions::forget_openrouter_api_key(account, key_id)
                        });
                    }
                    this.after_key_change(provider, &row.account);
                }
                Err(error) => {
                    if let Some(editor) = this.keys.editor.as_mut().filter(|e| e.row == row) {
                        editor.deleting = false;
                        editor.error = Some(format!("{error:#}"));
                    }
                }
            },
            cx,
        );
        cx.notify();
    }

    /// Stops tracking a key in this app; it keeps working on OpenRouter.
    fn untrack_key(&mut self, row: RowId, key_id: String, cx: &mut Context<Self>) {
        let Some(provider) = self.key_provider(&row.account) else {
            return;
        };
        match self.keys.untrack.as_mut() {
            Some(untrack) if untrack.row == row && !untrack.busy => {
                untrack.busy = true;
                untrack.error = None;
            }
            _ => return,
        }
        let (account, removed) = (row.account.clone(), key_id.clone());
        cx.spawn(async move |this, cx| {
            let result =
                cx.background_executor()
                    .spawn(async move {
                        crate::app::actions::untrack_openrouter_api_key(account, removed)
                    })
                    .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        if this.keys.untrack.as_ref().is_some_and(|u| u.row == row) {
                            this.keys.untrack = None;
                        }
                        this.keys.untracked.insert((row.account.clone(), key_id));
                        // A tracked-only row leaves the list; a management
                        // row just loses its badge.
                        if row.hash.starts_with(TRACKED_ROW) {
                            if this.keys.open_row.as_ref() == Some(&row) {
                                this.keys.open_row = None;
                                this.keys.editor = None;
                            }
                            this.keys.removing.insert(row.clone());
                        }
                        this.after_key_change(provider, &row.account);
                    }
                    Err(error) => {
                        if let Some(untrack) = this.keys.untrack.as_mut().filter(|u| u.row == row) {
                            untrack.busy = false;
                            untrack.error = Some(format!("{error:#}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The instance whose account owns `account`.
    fn key_provider(&self, account: &str) -> Option<ProviderId> {
        self.ui
            .settings
            .instances
            .iter()
            .find(|instance| {
                instance
                    .openrouter
                    .as_ref()
                    .is_some_and(|candidate| candidate.id == account)
            })
            .map(ProviderInstance::provider_id)
    }

    fn open_create_page(
        &mut self,
        provider: ProviderId,
        account: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.keys.page.as_ref().is_some_and(KeyPage::pinned) {
            return;
        }
        self.keys.open_row = None;
        self.keys.editor = None;
        self.keys.confirm_delete = None;
        self.keys.untrack = None;
        self.fx
            .snap(fx::key(("or-key-page", "create", account.as_str())), 0.0);
        let operation = self.keys.operation();
        self.keys.page = Some(KeyPage::Create(CreateForm {
            operation,
            provider,
            account,
            reset: LimitReset::Monthly,
            expiry: Expiry::Never,
            byok: false,
            track: true,
            saving: false,
            error: None,
        }));
        if let Some(inputs) = &self.keys.inputs {
            let (name, limit) = (inputs.name.clone(), inputs.new_limit.clone());
            name.update(cx, |input, cx| input.set_text("", cx));
            limit.update(cx, |input, cx| input.set_text("", cx));
            let focus = name.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn close_key_page(&mut self, cx: &mut Context<Self>) {
        if matches!(&self.keys.page, Some(KeyPage::Create(form)) if form.saving) {
            return;
        }
        // Dropping the reveal wipes the secret.
        self.keys.page = None;
        crate::ui::popup::set_reveal_pinned(false);
        cx.notify();
    }

    fn submit_create(&mut self, cx: &mut Context<Self>) {
        let name = self.input_text(|inputs| &inputs.name, cx).trim().to_owned();
        let limit = parse_limit(&self.input_text(|inputs| &inputs.new_limit, cx));
        let Some(KeyPage::Create(form)) = self.keys.page.as_mut() else {
            return;
        };
        if form.saving {
            return;
        }
        if name.is_empty() {
            form.error = Some(crate::i18n::tr("openrouter-keys-name-required").into());
            cx.notify();
            return;
        }
        let Ok(limit) = limit else {
            form.error = Some(crate::i18n::tr("openrouter-keys-invalid-amount").into());
            cx.notify();
            return;
        };
        form.saving = true;
        form.error = None;
        let new = NewKey {
            name: name.clone(),
            limit_microusd: limit,
            limit_reset: if limit.is_some() {
                form.reset
            } else {
                LimitReset::Never
            },
            include_byok_in_limit: form.byok,
            expires_at: form.expiry.at(Utc::now()),
        };
        let operation = form.operation;
        let (provider, account, track) = (form.provider, form.account.clone(), form.track);
        let revision = self.ui.credentials_revision(provider);
        crate::ui::popup::set_reveal_pinned(true);
        self.run_key_admin(
            account.clone(),
            move |management_key| admin::create_key(management_key, &new),
            move |this, result, cx| {
                let still_open = this
                    .keys
                    .page
                    .as_ref()
                    .is_some_and(|page| page.creating(operation));
                match result {
                    Ok(created) => {
                        if let Some(entry) = this.keys.accounts.get_mut(&account)
                            && entry.credentials_revision == revision
                            && !entry.keys.iter().any(|key| key.hash == created.key.hash)
                        {
                            entry.keys.insert(0, created.key.clone());
                        }
                        // The new row grows into the list behind the reveal.
                        this.fx.snap(
                            fx::key((
                                "or-key-presence",
                                account.as_str(),
                                created.key.hash.as_str(),
                            )),
                            0.0,
                        );
                        this.after_key_change(provider, &account);
                        // An explicit hide wipes the reveal, but it must
                        // not cancel the user's request to track the key.
                        if track {
                            this.track_created_key(
                                operation,
                                account.clone(),
                                name.clone(),
                                created.secret.clone(),
                                cx,
                            );
                        }
                        if !still_open {
                            return;
                        }
                        this.fx
                            .snap(fx::key(("or-key-page", "reveal", account.as_str())), 0.0);
                        this.keys.page = Some(KeyPage::Reveal(Reveal {
                            operation,
                            provider,
                            account,
                            key: created.key,
                            secret: created.secret,
                            copied: false,
                            tracking: track.then_some(TrackState::Saving),
                        }));
                        crate::ui::popup::set_reveal_pinned(true);
                    }
                    Err(error) => {
                        if still_open && let Some(KeyPage::Create(form)) = this.keys.page.as_mut() {
                            form.saving = false;
                            form.error = Some(format!("{error:#}"));
                        }
                    }
                }
            },
            cx,
        );
        cx.notify();
    }

    /// Saves a created key as one of the account's tracked API keys.
    fn track_created_key(
        &mut self,
        operation: u64,
        account: String,
        name: String,
        secret: Zeroizing<String>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    crate::app::actions::track_openrouter_api_key(
                        account,
                        None,
                        secret.to_string(),
                        name,
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.keys.finish_tracking(operation, result);
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_revealed_key(&mut self, cx: &mut Context<Self>) {
        if let Some(KeyPage::Reveal(reveal)) = self.keys.page.as_mut() {
            cx.write_to_clipboard(ClipboardItem::new_string(reveal.secret.to_string()));
            reveal.copied = true;
            cx.notify();
        }
    }

    /// Keeps the outside-click pin in step with the reveal page.
    pub(super) fn sync_key_pin(&self) {
        let revealing = self.keys.page.as_ref().is_some_and(KeyPage::pinned);
        if crate::ui::popup::is_reveal_pinned() != revealing {
            crate::ui::popup::set_reveal_pinned(revealing);
        }
    }

    // ----- small controls -----------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn key_button(
        &mut self,
        id: String,
        label: SharedString,
        glyph: Option<&'static str>,
        tone: Tone,
        disabled: bool,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.palette.clone();
        let hover_id = fx::key(("or-key-button", id.as_str()));
        let hover = self.fx.toggle(
            fx::key(("or-key-button-fx", hover_id)),
            self.hovered(hover_id) && !disabled,
            fx::FASTER,
        );
        let critical_fill = crate::ui::gui::color::rgb8(CRITICAL_FILL);
        let (background, foreground) = match tone {
            Tone::Accent => (
                Some(palette.accent.opacity(1.0 - 0.1 * hover)),
                palette.text_on_accent,
            ),
            Tone::Critical => (
                Some(critical_fill.opacity(1.0 - 0.1 * hover)),
                gpui::white(),
            ),
            Tone::Standard => (
                Some(palette.control_fill.mix(palette.subtle_fill, hover)),
                palette.text_primary,
            ),
            Tone::Subtle => (
                (hover > 0.001).then(|| palette.subtle_fill.opacity(hover)),
                palette.text_secondary,
            ),
            Tone::Danger => (
                (hover > 0.001).then(|| palette.subtle_fill.opacity(hover)),
                palette.critical,
            ),
        };
        let mut button = div()
            .id(eid(format!("or-key-button-{id}")))
            .h(px(28.0))
            .px(px(10.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .flex_none()
            .rounded(px(palette.control_radius))
            .when_some(background, |el, background| el.bg(background))
            .when(tone == Tone::Standard, |el| {
                el.border_1().border_color(palette.card_stroke)
            })
            .when(disabled, |el| el.opacity(0.45))
            .on_hover(self.hover_listener(hover_id, None, cx));
        if !disabled {
            button = button.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                on_click(this, window, cx);
            }));
        }
        if let Some(glyph) = glyph {
            button = button.child(icon(glyph, 14.0, foreground));
        }
        let text = components::body(label, foreground).whitespace_nowrap();
        button
            .child(if matches!(tone, Tone::Accent | Tone::Critical) {
                text.font_weight(gpui::FontWeight::SEMIBOLD)
            } else {
                text
            })
            .into_any_element()
    }

    /// Fluent toggle switch row; the whole row toggles.
    fn key_switch_row(
        &mut self,
        id: String,
        label: &'static str,
        on: bool,
        disabled: bool,
        on_toggle: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.palette.clone();
        let knob = self
            .fx
            .toggle(fx::key(("or-key-switch", id.as_str())), on, fx::FAST);
        let hover_id = fx::key(("or-key-switch-row", id.as_str()));
        let hovered = self.hovered(hover_id) && !disabled;
        let knob_size = if hovered { 14.0 } else { 12.0 };
        let track = div()
            .relative()
            .w(px(40.0))
            .h(px(20.0))
            .flex_none()
            .rounded(px(10.0))
            .border_1()
            .border_color(palette.text_secondary.mix(palette.accent, knob))
            .bg(palette.accent.opacity(knob))
            .child(
                div()
                    .absolute()
                    .top(px((18.0 - knob_size) / 2.0))
                    .left(px(3.0 + (18.0 - knob_size) / 2.0 - 2.0 + 20.0 * knob))
                    .size(px(knob_size))
                    .rounded(px(knob_size / 2.0))
                    .bg(palette.text_secondary.mix(palette.text_on_accent, knob)),
            );
        let mut row = div()
            .id(eid(format!("or-key-switch-{id}")))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .min_h(px(28.0))
            .when(disabled, |el| el.opacity(0.45))
            .on_hover(self.hover_listener(hover_id, None, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(components::body(label, palette.text_secondary)),
            )
            .child(track);
        if !disabled {
            row = row.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                on_toggle(this, window, cx);
                cx.notify();
            }));
        }
        row.into_any_element()
    }

    fn key_field(
        &self,
        label: &'static str,
        input: &Entity<TextInput>,
        prefix: Option<&'static str>,
        hint: Option<&'static str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.palette.clone();
        let colors = InputColors {
            text: palette.text_primary,
            placeholder: palette.text_tertiary,
            caret: palette.text_primary,
            selection: palette.accent.opacity(0.35),
        };
        // Re-read every frame so a language switch applies at once.
        let placeholder: SharedString = if prefix.is_some() {
            crate::i18n::tr("openrouter-keys-no-limit").into()
        } else {
            crate::i18n::tr("openrouter-keys-name-placeholder").into()
        };
        let focused = input.update(cx, |input, _| {
            input.colors = colors;
            input.placeholder = placeholder;
            input.is_focused(window)
        });
        let field = div()
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(palette.control_radius))
            .overflow_hidden()
            .bg(if focused {
                palette.subtle_fill
            } else {
                palette.control_fill
            })
            .border_1()
            .border_color(palette.card_stroke)
            .text_size(px(14.0))
            .line_height(px(20.0))
            .when_some(prefix, |el, prefix| {
                el.child(
                    div()
                        .mr(px(4.0))
                        .child(components::body(prefix, palette.text_tertiary)),
                )
            })
            .child(div().flex_1().min_w_0().child(input.clone()))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(if focused { 2.0 } else { 1.0 }))
                    .bg(if focused {
                        palette.accent
                    } else {
                        palette.text_tertiary.opacity(0.6)
                    }),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(caption(label, palette.text_secondary))
            .child(field)
            .when_some(hint, |el, hint| {
                el.child(caption(hint, palette.text_tertiary))
            })
            .into_any_element()
    }

    fn key_badge(
        &self,
        label: impl Into<SharedString>,
        fill: gpui::Hsla,
        text: gpui::Hsla,
    ) -> AnyElement {
        div()
            .flex_none()
            .px(px(6.0))
            .rounded(px(8.0))
            .bg(fill)
            .child(nowrap(caption(label, text)))
            .into_any_element()
    }

    fn reset_labels() -> Vec<SharedString> {
        LimitReset::ALL
            .iter()
            .map(|reset| SharedString::from(crate::i18n::tr(reset.label_id())))
            .collect()
    }

    // ----- Keys section ---------------------------------------------------------

    /// The key list at the top of an OpenRouter account's section.
    pub(super) fn render_keys_section(
        &mut self,
        provider: ProviderId,
        account_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let account = self
            .openrouter_account(provider)
            .filter(|account| account.id == account_id)?;
        let has_management_key = crate::providers::openrouter::management_key_hint(&account.id)
            .ok()
            .flatten()
            .is_some();
        if has_management_key {
            self.ensure_keys_loaded(provider, &account.id, cx);
            self.ensure_key_inputs(window, cx);
        }
        let palette = self.palette.clone();
        let account_id = account.id.clone();

        // Rows whose collapse finished leave the list for good.
        let finished = self
            .keys
            .removing
            .iter()
            .filter(|row| row.account == account_id)
            .filter(|row| {
                self.fx.is_at_target(
                    fx::key(("or-key-presence", row.account.as_str(), row.hash.as_str())),
                    0.0,
                ) && !self.fx.is_at_target(
                    fx::key(("or-key-presence", row.account.as_str(), row.hash.as_str())),
                    1.0,
                )
            })
            .cloned()
            .collect::<Vec<_>>();
        for row in finished {
            self.keys.removing.remove(&row);
            if let Some(entry) = self.keys.accounts.get_mut(&row.account) {
                entry.keys.retain(|key| key.hash != row.hash);
            }
        }
        let (managed, loading, error) = match self.keys.accounts.get(&account_id) {
            Some(entry) if has_management_key => (
                entry.loaded.then(|| entry.keys.clone()),
                entry.loading,
                entry.error.clone(),
            ),
            _ => (None, false, None),
        };
        let rows = self.listed_keys(provider, &account_id, managed.as_deref());

        let visible_count = rows
            .iter()
            .filter(|row| {
                !self.keys.removing.contains(&RowId {
                    account: account_id.clone(),
                    hash: row.hash(),
                })
            })
            .count();
        // Until the management list arrives, tracked keys stand in for it.
        let listing = managed.is_some() || !has_management_key || !rows.is_empty();
        let mut title = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .min_w_0()
            .child(nowrap(components::body_strong(
                crate::i18n::tr("openrouter-keys-title"),
                palette.text_secondary,
            )));
        if listing {
            title = title.child(caption(format!("· {visible_count}"), palette.text_tertiary));
        }
        if loading {
            title = title.child(nowrap(caption(
                crate::i18n::tr("openrouter-keys-updating"),
                palette.text_tertiary,
            )));
        }
        let new_key = if has_management_key {
            let account_id = account_id.clone();
            let page = cx.entity().downgrade();
            kit::Button::new(
                format!("or-key-new-{account_id}"),
                crate::i18n::tr("openrouter-keys-new"),
            )
            .with_icon("fluent-add")
            .size(kit::ButtonSize::Small)
            .on_click(kit::handler(move |(), window, cx| {
                let _ = page.update(cx, |this, cx| {
                    this.open_create_page(provider, account_id.clone(), window, cx)
                });
            }))
            .render(&self.kit)
        } else {
            div().into_any_element()
        };
        // The button sets the header's height; keep it without one.
        let header = components::split_row(title, new_key)
            .min_h(px(28.0))
            .px(px(4.0))
            .mt(px(4.0));

        let mut section = div().flex().flex_col().gap(px(6.0)).child(header);
        if let Some(error) = error.as_ref() {
            let retry = {
                let account_id = account_id.clone();
                self.key_button(
                    format!("retry-{account_id}"),
                    crate::i18n::tr("openrouter-keys-retry").into(),
                    None,
                    Tone::Standard,
                    loading,
                    move |this, _, cx| {
                        if let Some(entry) = this.keys.accounts.get_mut(&account_id) {
                            entry.stale = true;
                        }
                        this.ensure_keys_loaded(provider, &account_id, cx);
                    },
                    cx,
                )
            };
            section = section.child(components::info_bar_with_action(
                crate::i18n::tr("openrouter-keys-load-failed"),
                crate::i18n::localize_error(error),
                Severity::Error,
                &palette,
                Some(retry),
            ));
        }
        let hint = (!has_management_key).then(|| {
            caption(
                crate::i18n::tr("openrouter-keys-manage-hint"),
                palette.text_tertiary,
            )
            .mx(px(4.0))
        });
        if rows.is_empty() {
            let message = if !listing {
                error.is_none().then_some("openrouter-keys-loading")
            } else if has_management_key {
                Some("openrouter-keys-empty")
            } else {
                None
            };
            if let Some(message) = message {
                section = section
                    .child(caption(crate::i18n::tr(message), palette.text_tertiary).mx(px(4.0)));
            }
            return Some(section.children(hint).into_any_element());
        }

        let show_all = self.keys.show_all.contains(&account_id);
        // An open row always stays listed, even past the collapsed count.
        let open_hash = self
            .keys
            .open_row
            .as_ref()
            .filter(|row| row.account == account_id)
            .map(|row| row.hash.clone());
        let now = Utc::now();
        let mut list = components::card(&palette)
            .flex()
            .flex_col()
            .overflow_hidden();
        let has_footer = rows.len() > COLLAPSED_ROWS;
        let listed: Vec<&ListedKey> = rows
            .iter()
            .enumerate()
            .filter(|(index, row)| {
                show_all
                    || *index < COLLAPSED_ROWS
                    || open_hash.as_deref() == Some(row.hash().as_str())
            })
            .map(|(_, row)| row)
            .collect();
        for (shown, listed_key) in listed.iter().enumerate() {
            let edge = RowEdge {
                first: shown == 0,
                last: shown + 1 == listed.len() && !has_footer,
            };
            list = list.child(self.render_key_row(&account_id, listed_key, edge, now, window, cx));
        }
        if has_footer {
            let label = if show_all {
                crate::i18n::tr("openrouter-keys-show-fewer").to_owned()
            } else {
                crate::i18n::format(
                    "openrouter-keys-show-all",
                    &[("count", rows.len().to_string())],
                )
            };
            let hover_id = fx::key(("or-key-show-all", account_id.as_str()));
            let hover = self.fx.toggle(
                fx::key(("or-key-show-all-fx", hover_id)),
                self.hovered(hover_id),
                fx::FASTER,
            );
            let account_for_click = account_id.clone();
            list = list.child(
                div()
                    .id(eid(format!("or-key-show-all-{account_id}")))
                    .relative()
                    .border_t_1()
                    .border_color(palette.divider)
                    .px(px(12.0))
                    .py(px(8.0))
                    .on_hover(self.hover_listener(hover_id, None, cx))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if !this.keys.show_all.remove(&account_for_click) {
                            this.keys.show_all.insert(account_for_click.clone());
                        }
                        cx.notify();
                    }))
                    .children(edge_layer(
                        RowEdge {
                            first: false,
                            last: true,
                        },
                        palette.subtle_fill.opacity(hover),
                        palette.card_radius,
                    ))
                    .child(div().relative().child(caption(label, palette.accent_text))),
            );
        }
        Some(section.child(list).children(hint).into_any_element())
    }

    #[allow(clippy::too_many_arguments)]
    fn render_key_row(
        &mut self,
        account_id: &str,
        listed: &ListedKey,
        edge: RowEdge,
        now: DateTime<Utc>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.palette.clone();
        let hash = listed.hash();
        let row = RowId {
            account: account_id.to_owned(),
            hash: hash.clone(),
        };
        let removing = self.keys.removing.contains(&row);
        let presence = self.fx.toggle(
            fx::key(("or-key-presence", account_id, hash.as_str())),
            !removing,
            fx::NORMAL,
        );
        let open = self.keys.open_row.as_ref() == Some(&row) && !removing;
        let reveal = self.fx.toggle(
            fx::key(("or-key-open", account_id, hash.as_str())),
            open,
            fx::NORMAL,
        );
        let hover_id = fx::key(("or-key-row", account_id, hash.as_str()));
        let hover = self.fx.toggle(
            fx::key(("or-key-row-fx", hover_id)),
            self.hovered(hover_id),
            fx::FASTER,
        );
        let view = KeyRowView::new(listed, now);
        let inactive = view.expired || view.disabled;
        let warn = view.percent.is_some_and(|percent| percent >= 80.0) && !view.disabled;
        let full = view.percent.is_some_and(|percent| percent >= 100.0) && !view.disabled;

        let mut top = div().flex().flex_row().items_center().gap(px(8.0)).child(
            div()
                .flex_1()
                .min_w_0()
                .child(nowrap(components::body_strong(
                    listed.name().to_owned(),
                    palette.text_primary,
                ))),
        );
        if view.badge {
            top = top.child(self.key_badge(
                crate::i18n::tr("openrouter-keys-this-app"),
                palette.accent.opacity(0.16),
                palette.accent,
            ));
        }
        if view.expired {
            top = top.child(self.key_badge(
                crate::i18n::tr("expired"),
                palette.critical_background,
                palette.critical,
            ));
        } else if view.disabled {
            top = top.child(self.key_badge(
                crate::i18n::tr("disabled"),
                palette.subtle_fill,
                palette.text_secondary,
            ));
        } else if let Some(percent) = view.percent.filter(|_| warn) {
            let (fill, text) = if full {
                (palette.critical_background, palette.critical)
            } else {
                (palette.caution_background, palette.caution)
            };
            top = top.child(self.key_badge(format!("{}%", percent.round() as u32), fill, text));
        }
        top = top
            .child(nowrap(components::body_strong(
                view.amount,
                if inactive {
                    palette.text_tertiary
                } else {
                    palette.accent_text
                },
            )))
            .child(
                icon("fluent-chevron-down", 14.0, palette.text_tertiary).with_transformation(
                    Transformation::rotate(radians(std::f32::consts::PI * reveal)),
                ),
            );

        let mut head = div()
            .id(eid(format!("or-key-{account_id}-{hash}")))
            .relative()
            .px(px(12.0))
            .py(px(10.0))
            .on_hover(self.hover_listener(hover_id, None, cx));
        if !removing {
            let row = row.clone();
            head = head.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.toggle_key_row(row.clone(), window, cx);
            }));
        }
        let mut content = div().relative().flex().flex_col().gap(px(4.0)).child(top);
        if let Some(percent) = view.percent.filter(|_| !inactive) {
            let shown = if self.ui.settings.show_used_percentage {
                percent
            } else {
                100.0 - percent
            };
            let shown = self.fx.value(
                fx::key(("or-key-progress", account_id, hash.as_str())),
                shown,
                fx::NORMAL,
            );
            let fill = if full {
                palette.critical
            } else if warn {
                palette.caution
            } else {
                palette.accent
            };
            content = content.child(components::progress_track(shown, None, 0, fill, &palette));
        }
        content = content.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(nowrap(caption(view.summary, palette.text_tertiary))),
                )
                .when_some(view.aside, |el, aside| {
                    el.child(nowrap(caption(aside, palette.text_tertiary)).flex_none())
                }),
        );
        head = head
            .children(edge_layer(
                edge,
                palette.subtle_fill.opacity(hover),
                palette.card_radius,
            ))
            .child(content);

        let mut element = div()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(!edge.first, |el| {
                el.border_t_1().border_color(palette.divider)
            })
            .when(open, |el| {
                el.children(edge_layer(
                    edge,
                    palette.subtle_fill.opacity(0.5),
                    palette.card_radius,
                ))
            })
            .child(head);
        if reveal > 0.001 {
            let tracked = listed.tracked_id().map(str::to_owned);
            let untracking = self
                .keys
                .untrack
                .as_ref()
                .is_some_and(|untrack| untrack.row == row);
            let body = match (listed, tracked) {
                (ListedKey::Managed { key, .. }, tracked)
                    if self.keys.confirm_delete.as_ref() == Some(&row) =>
                {
                    self.render_delete_confirm(row.clone(), key, tracked, cx)
                }
                (_, Some(key_id)) if untracking => {
                    self.render_untrack_confirm(row.clone(), listed.name(), key_id, cx)
                }
                (ListedKey::Managed { key, tracked }, _) => {
                    self.render_key_editor(row.clone(), key, tracked.is_some(), window, cx)
                }
                (ListedKey::Tracked(key), _) => self.render_tracked_details(row.clone(), key, cx),
            };
            element = element.child(
                div()
                    .overflow_hidden()
                    .when(reveal < 0.999, |el| el.max_h(px(EDITOR_CAP * reveal)))
                    .opacity(reveal)
                    .child(body),
            );
        }
        if presence < 0.999 {
            element = element
                .max_h(px(
                    (ROW_CAP + if open { EDITOR_CAP } else { 0.0 }) * presence
                ))
                .opacity(presence);
        }
        element.into_any_element()
    }

    /// Opens the "Remove from app" confirmation for a row.
    fn untrack_button(
        &mut self,
        row: RowId,
        tone: Tone,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("untrack-{}-{}", row.account, row.hash);
        self.key_button(
            id,
            crate::i18n::tr("openrouter-keys-untrack").into(),
            Some("fluent-delete"),
            tone,
            disabled,
            move |this, _, cx| {
                this.keys.confirm_delete = None;
                if let Some(editor) = this.keys.editor.as_mut() {
                    editor.error = None;
                }
                this.keys.untrack = Some(Untrack {
                    row: row.clone(),
                    busy: false,
                    error: None,
                });
                cx.notify();
            },
            cx,
        )
    }

    /// An expanded tracked-only row: the key's fingerprint and its removal.
    fn render_tracked_details(
        &mut self,
        row: RowId,
        key: &TrackedKey,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.palette.clone();
        let remove = self.untrack_button(row, Tone::Danger, false, cx);
        let fingerprint = key.masked.clone().map(|masked| {
            div()
                .font_family(crate::ui::gui::theme::monospace_family("Consolas".into()))
                .child(nowrap(caption(masked, palette.text_tertiary)))
        });
        div()
            .px(px(12.0))
            .pb(px(12.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(components::rule(&palette))
            .child(components::split_row(
                div().min_w_0().children(fingerprint),
                remove,
            ))
            .into_any_element()
    }

    fn render_untrack_confirm(
        &mut self,
        row: RowId,
        name: &str,
        key_id: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.palette.clone();
        let (busy, error) = self
            .keys
            .untrack
            .as_ref()
            .filter(|untrack| untrack.row == row)
            .map_or((false, None), |untrack| {
                (untrack.busy, untrack.error.clone())
            });
        let id = format!("{}-{}", row.account, row.hash);
        let keep = self.key_button(
            format!("keep-tracking-{id}"),
            crate::i18n::tr("openrouter-keys-keep").into(),
            None,
            Tone::Subtle,
            busy,
            |this, _, cx| {
                this.keys.untrack = None;
                cx.notify();
            },
            cx,
        );
        let confirm = self.key_button(
            format!("confirm-untrack-{id}"),
            if busy {
                crate::i18n::tr("openrouter-keys-untracking").into()
            } else {
                crate::i18n::tr("openrouter-keys-untrack").into()
            },
            None,
            Tone::Accent,
            busy,
            move |this, _, cx| this.untrack_key(row.clone(), key_id.clone(), cx),
            cx,
        );
        let message = div().child(components::info_bar(
            crate::i18n::format(
                "openrouter-keys-untrack-title",
                &[("name", name.to_owned())],
            ),
            crate::i18n::tr("openrouter-keys-untrack-message"),
            Severity::Caution,
            &palette,
        ));
        key_confirmation(&palette, message, error, keep, confirm)
    }

    fn render_key_editor(
        &mut self,
        row: RowId,
        key: &ManagedKey,
        tracked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.palette.clone();
        let Some(editor) = self.keys.editor.as_ref().filter(|editor| editor.row == row) else {
            return div().into_any_element();
        };
        let (reset, byok, saving, toggling, error) = (
            editor.reset,
            editor.byok,
            editor.saving,
            editor.toggling,
            editor.error.clone(),
        );
        let Some(limit_input) = self.keys.inputs.as_ref().map(|inputs| inputs.limit.clone()) else {
            return div().into_any_element();
        };
        let typed = editor_limit(&limit_input.read(cx).text(), key.limit_microusd);
        let dirty = match typed {
            Ok(limit) => !editor_patch(key, limit, reset, byok).is_empty(),
            Err(()) => true,
        };
        let id = format!("{}-{}", row.account, row.hash);

        let breakdown = crate::i18n::format(
            "openrouter-keys-usage-breakdown",
            &[
                ("today", format_micro_usd(key.usage_daily_microusd)),
                ("week", format_micro_usd(key.usage_weekly_microusd)),
                ("month", format_micro_usd(key.usage_monthly_microusd)),
                ("total", format_micro_usd(key.usage_microusd)),
            ],
        );
        let limit_field = self.key_field(
            crate::i18n::tr("openrouter-keys-spending-limit"),
            &limit_input,
            Some("$"),
            None,
            window,
            cx,
        );
        let reset_control = {
            let row = row.clone();
            self.segmented_control_quiet_wide(
                fx::key(("or-key-reset", id.as_str())),
                Self::reset_labels(),
                LimitReset::ALL
                    .iter()
                    .position(|item| *item == reset)
                    .unwrap_or(0),
                move |this, index, _| {
                    if let Some(editor) = this.keys.editor.as_mut().filter(|e| e.row == row) {
                        editor.reset = LimitReset::ALL[index];
                        editor.error = None;
                    }
                },
                window,
                cx,
            )
        };
        let byok_row = {
            let row = row.clone();
            self.key_switch_row(
                format!("byok-{id}"),
                crate::i18n::tr("openrouter-keys-byok"),
                byok,
                saving,
                move |this, _, _| {
                    if let Some(editor) = this.keys.editor.as_mut().filter(|e| e.row == row) {
                        editor.byok = !editor.byok;
                    }
                },
                cx,
            )
        };
        let enabled_row = {
            let row = row.clone();
            self.key_switch_row(
                format!("enabled-{id}"),
                crate::i18n::tr("openrouter-keys-enabled"),
                !key.disabled,
                toggling,
                move |this, _, cx| this.toggle_key_enabled(row.clone(), cx),
                cx,
            )
        };
        let delete = {
            let row = row.clone();
            self.key_button(
                format!("delete-{id}"),
                crate::i18n::tr("openrouter-keys-delete").into(),
                Some("fluent-delete"),
                Tone::Danger,
                saving,
                move |this, _, cx| {
                    this.keys.untrack = None;
                    this.keys.confirm_delete = Some(row.clone());
                    if let Some(editor) = this.keys.editor.as_mut() {
                        editor.error = None;
                    }
                    cx.notify();
                },
                cx,
            )
        };
        let untrack = tracked.then(|| self.untrack_button(row.clone(), Tone::Subtle, saving, cx));
        let cancel = {
            let row = row.clone();
            self.key_button(
                format!("cancel-{id}"),
                crate::i18n::tr("cancel").into(),
                None,
                Tone::Subtle,
                saving,
                move |this, window, cx| this.toggle_key_row(row.clone(), window, cx),
                cx,
            )
        };
        let save = self.key_button(
            format!("save-{id}"),
            if saving {
                crate::i18n::tr("openrouter-keys-saving").into()
            } else {
                crate::i18n::tr("save").into()
            },
            None,
            Tone::Accent,
            !dirty || saving,
            |this, _, cx| this.save_editor(cx),
            cx,
        );
        div()
            .px(px(12.0))
            .pb(px(12.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(components::rule(&palette))
            .child(caption(breakdown, palette.text_tertiary))
            .child(limit_field)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(caption(
                        crate::i18n::tr("openrouter-keys-resets"),
                        palette.text_secondary,
                    ))
                    .child(reset_control),
            )
            .child(byok_row)
            .child(enabled_row)
            .when_some(untrack, |el, untrack| {
                el.child(components::split_row(
                    div().min_w_0().child(caption(
                        crate::i18n::tr("openrouter-keys-tracked-here"),
                        palette.text_secondary,
                    )),
                    untrack,
                ))
            })
            .when_some(error, |el, error| {
                el.child(caption(
                    crate::i18n::localize_error(&error),
                    palette.critical,
                ))
            })
            .child(components::split_row(
                delete,
                div()
                    .flex()
                    .flex_row()
                    .gap(px(6.0))
                    .child(cancel)
                    .child(save),
            ))
            .into_any_element()
    }

    fn render_delete_confirm(
        &mut self,
        row: RowId,
        key: &ManagedKey,
        tracked: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.palette.clone();
        let (deleting, error) = self
            .keys
            .editor
            .as_ref()
            .filter(|editor| editor.row == row)
            .map_or((false, None), |editor| {
                (editor.deleting, editor.error.clone())
            });
        let id = format!("{}-{}", row.account, row.hash);
        let also_untracks = tracked.is_some();
        let keep = self.key_button(
            format!("keep-{id}"),
            crate::i18n::tr("openrouter-keys-keep").into(),
            None,
            Tone::Subtle,
            deleting,
            |this, _, cx| {
                this.keys.confirm_delete = None;
                cx.notify();
            },
            cx,
        );
        let confirm = {
            let row = row.clone();
            self.key_button(
                format!("confirm-delete-{id}"),
                if deleting {
                    crate::i18n::tr("openrouter-keys-deleting").into()
                } else {
                    crate::i18n::tr("openrouter-keys-delete-confirm").into()
                },
                None,
                Tone::Critical,
                deleting,
                move |this, _, cx| this.delete_key(row.clone(), tracked.clone(), cx),
                cx,
            )
        };
        let message = div()
            .child(components::info_bar(
                crate::i18n::format(
                    "openrouter-keys-delete-title",
                    &[("name", key.name.clone())],
                ),
                crate::i18n::tr("openrouter-keys-delete-message"),
                Severity::Error,
                &palette,
            ))
            .when(also_untracks, |el| {
                el.child(caption(
                    crate::i18n::tr("openrouter-keys-delete-tracked"),
                    palette.text_secondary,
                ))
            });
        key_confirmation(&palette, message, error, keep, confirm)
    }

    // ----- pages ----------------------------------------------------------------

    /// The New key or reveal page, when one is open for `provider`.
    pub(super) fn render_key_page(
        &mut self,
        provider: ProviderId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let page = self.keys.page.as_ref()?;
        if page.provider() != provider {
            return None;
        }
        let tag = page.tag();
        let creating = matches!(page, KeyPage::Create(_));
        let account = match page {
            KeyPage::Create(form) => form.account.clone(),
            KeyPage::Reveal(reveal) => reveal.account.clone(),
        };
        if self.openrouter_account(provider).map(|account| account.id) != Some(account.clone()) {
            return None;
        }
        self.ensure_key_inputs(window, cx);
        let entrance = self.fx.value(
            fx::key(("or-key-page", tag, account.as_str())),
            1.0,
            fx::NORMAL,
        );
        let content = if creating {
            self.render_create_page(window, cx)
        } else {
            self.render_reveal_page(cx)
        };
        Some(
            div()
                .relative()
                .left(px(PAGE_SLIDE * (1.0 - entrance)))
                .opacity(entrance)
                .child(content)
                .into_any_element(),
        )
    }

    fn page_header(
        &mut self,
        title: &'static str,
        back: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.palette.clone();
        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(4.0));
        if back {
            let hover_id = fx::key("or-key-page-back");
            let hover = self.fx.toggle(
                fx::key(("or-key-page-back-fx", hover_id)),
                self.hovered(hover_id),
                fx::FASTER,
            );
            header = header.child(
                div()
                    .id("or-key-page-back")
                    .relative()
                    .size(px(28.0))
                    .ml(px(-4.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(palette.control_radius))
                    .on_hover(self.hover_listener(
                        hover_id,
                        Some(crate::i18n::tr("openrouter-keys-back").into()),
                        cx,
                    ))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.close_key_page(cx);
                    }))
                    .children(components::hover_layer(&palette, hover, 4.0))
                    .child(icon(
                        "fluent-arrow-left",
                        16.0,
                        palette.chrome_icon.mix(palette.accent, hover),
                    )),
            );
        }
        header
            .child(nowrap(components::body_strong(title, palette.text_primary)))
            .into_any_element()
    }

    fn render_create_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.palette.clone();
        let Some(KeyPage::Create(form)) = self.keys.page.as_ref() else {
            return div().into_any_element();
        };
        let (reset, expiry, byok, track, saving, error) = (
            form.reset,
            form.expiry,
            form.byok,
            form.track,
            form.saving,
            form.error.clone(),
        );
        let Some((name_input, limit_input)) = self
            .keys
            .inputs
            .as_ref()
            .map(|inputs| (inputs.name.clone(), inputs.new_limit.clone()))
        else {
            return div().into_any_element();
        };
        let has_limit = matches!(parse_limit(&limit_input.read(cx).text()), Ok(Some(_)));
        let can_create = !name_input.read(cx).text().trim().is_empty() && !saving;

        let header = self.page_header(crate::i18n::tr("openrouter-keys-new-title"), !saving, cx);
        let name_field = self.key_field(
            crate::i18n::tr("openrouter-keys-name"),
            &name_input,
            None,
            None,
            window,
            cx,
        );
        let limit_field = self.key_field(
            crate::i18n::tr("openrouter-keys-spending-limit"),
            &limit_input,
            Some("$"),
            Some(crate::i18n::tr("openrouter-keys-limit-hint")),
            window,
            cx,
        );
        let reset_control = self.segmented_control_quiet_wide(
            fx::key("or-key-create-reset"),
            Self::reset_labels(),
            LimitReset::ALL
                .iter()
                .position(|item| *item == reset)
                .unwrap_or(0),
            |this, index, _| {
                if let Some(KeyPage::Create(form)) = this.keys.page.as_mut() {
                    form.reset = LimitReset::ALL[index];
                }
            },
            window,
            cx,
        );
        let page = cx.entity().downgrade();
        let expiry_control = kit::dropdown(
            &self.kit,
            "or-key-create-expiry",
            Expiry::ALL
                .iter()
                .map(|expiry| SharedString::from(expiry.label()))
                .collect(),
            Expiry::ALL.iter().position(|item| *item == expiry),
            saving,
            0.0,
            kit::handler(move |index, _, cx| {
                let _ = page.update(cx, |this, cx| {
                    if let Some(KeyPage::Create(form)) = this.keys.page.as_mut() {
                        form.expiry = Expiry::ALL[index];
                    }
                    cx.notify();
                });
            }),
        );
        let byok_row = self.key_switch_row(
            "create-byok".into(),
            crate::i18n::tr("openrouter-keys-byok"),
            byok,
            saving,
            |this, _, _| {
                if let Some(KeyPage::Create(form)) = this.keys.page.as_mut() {
                    form.byok = !form.byok;
                }
            },
            cx,
        );
        let track_row = self.key_switch_row(
            "create-track".into(),
            crate::i18n::tr("openrouter-keys-track"),
            track,
            saving,
            |this, _, _| {
                if let Some(KeyPage::Create(form)) = this.keys.page.as_mut() {
                    form.track = !form.track;
                }
            },
            cx,
        );
        let cancel = self.key_button(
            "create-cancel".into(),
            crate::i18n::tr("cancel").into(),
            None,
            Tone::Subtle,
            saving,
            |this, _, cx| this.close_key_page(cx),
            cx,
        );
        let create = self.key_button(
            "create-submit".into(),
            if saving {
                crate::i18n::tr("openrouter-keys-creating").into()
            } else {
                crate::i18n::tr("openrouter-keys-create").into()
            },
            None,
            Tone::Accent,
            !can_create,
            |this, _, cx| this.submit_create(cx),
            cx,
        );
        let label = |text: &'static str| caption(text, palette.text_secondary);
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(header)
            .child(
                components::card(&palette)
                    .p(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(name_field)
                    .child(limit_field)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .when(!has_limit, |el| el.opacity(0.55))
                            .child(label(crate::i18n::tr("openrouter-keys-resets")))
                            .child(reset_control),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(label(crate::i18n::tr("openrouter-keys-expires")))
                            .child(expiry_control),
                    )
                    .child(byok_row)
                    .child(track_row),
            )
            .when_some(error, |el, error| {
                el.child(caption(crate::i18n::localize_error(&error), palette.critical).px(px(4.0)))
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(6.0))
                    .child(cancel)
                    .child(create),
            )
            .into_any_element()
    }

    fn render_reveal_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.palette.clone();
        let Some(KeyPage::Reveal(reveal)) = self.keys.page.as_ref() else {
            return div().into_any_element();
        };
        let name = reveal.key.name.clone();
        let summary = key_summary(&reveal.key, Utc::now());
        let secret = SharedString::from(reveal.secret.to_string());
        let copied = reveal.copied;
        let tracking = match &reveal.tracking {
            None => None,
            Some(TrackState::Saving) => Some((
                crate::i18n::tr("openrouter-keys-tracking").to_owned(),
                palette.text_tertiary,
            )),
            Some(TrackState::Saved) => Some((
                crate::i18n::tr("openrouter-keys-tracked").to_owned(),
                palette.text_tertiary,
            )),
            Some(TrackState::Failed(error)) => Some((
                crate::i18n::format(
                    "openrouter-keys-track-failed",
                    &[("error", crate::i18n::localize_error(error))],
                ),
                palette.critical,
            )),
        };
        let header = self.page_header(crate::i18n::tr("openrouter-keys-created"), false, cx);
        let copy = self.key_button(
            "reveal-copy".into(),
            if copied {
                crate::i18n::tr("openrouter-keys-copied").into()
            } else {
                crate::i18n::tr("openrouter-keys-copy").into()
            },
            Some(if copied {
                "fluent-checkmark-circle"
            } else {
                "fluent-copy"
            }),
            Tone::Accent,
            false,
            |this, _, cx| this.copy_revealed_key(cx),
            cx,
        );
        let done = self.key_button(
            "reveal-done".into(),
            crate::i18n::tr("openrouter-keys-done").into(),
            None,
            if copied { Tone::Accent } else { Tone::Standard },
            false,
            |this, _, cx| this.close_key_page(cx),
            cx,
        );
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(header)
            .child(
                components::card(&palette)
                    .p(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(components::split_row(
                        nowrap(components::body_strong(name, palette.text_primary)),
                        nowrap(caption(summary, palette.text_tertiary)),
                    ))
                    .child(
                        div()
                            .p(px(10.0))
                            .rounded(px(6.0))
                            .bg(if palette.dark {
                                gpui::black().opacity(0.25)
                            } else {
                                palette.subtle_fill
                            })
                            .border_1()
                            .border_color(palette.card_stroke)
                            .font_family(crate::ui::gui::theme::monospace_family("Consolas".into()))
                            .text_size(px(12.5))
                            .line_height(px(18.0))
                            .text_color(palette.text_primary)
                            .child(secret),
                    )
                    .child(div().flex().flex_col().child(copy)),
            )
            .child(components::info_bar(
                crate::i18n::tr("openrouter-keys-once-title"),
                crate::i18n::tr("openrouter-keys-once-message"),
                Severity::Caution,
                &palette,
            ))
            .when_some(tracking, |el, (text, color)| {
                el.child(caption(text, color).px(px(4.0)))
            })
            .child(
                components::split_row(
                    caption(
                        crate::i18n::tr("openrouter-keys-pinned"),
                        palette.text_tertiary,
                    ),
                    done,
                )
                .px(px(4.0)),
            )
            .into_any_element()
    }
}

fn key_confirmation(
    palette: &super::theme::Palette,
    message: gpui::Div,
    error: Option<String>,
    keep: AnyElement,
    confirm: AnyElement,
) -> AnyElement {
    div()
        .px(px(12.0))
        .pb(px(12.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(components::rule(palette))
        .child(message)
        .when_some(error, |el, error| {
            el.child(caption(
                crate::i18n::localize_error(&error),
                palette.critical,
            ))
        })
        .child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap(px(6.0))
                .child(keep)
                .child(confirm),
        )
        .into_any_element()
}

/// The fields of `key` the editor would change.
fn editor_patch(key: &ManagedKey, limit: Option<u64>, reset: LimitReset, byok: bool) -> KeyPatch {
    KeyPatch {
        limit_microusd: (limit != key.limit_microusd).then_some(limit),
        limit_reset: (reset != key.limit_reset).then_some(reset),
        include_byok_in_limit: (byok != key.include_byok_in_limit).then_some(byok),
        disabled: None,
    }
}

/// The label for one tracked OpenCode Go key. The live settings name wins over
/// the worker's sample, including when the settings name was cleared. Only
/// without settings does the sampled name precede a numbered placeholder.
fn go_key_name(
    configured: Option<&crate::settings::OpenCodeKeys>,
    key: &crate::quota::limits::OpenCodeGoKeySnapshot,
    index: usize,
) -> String {
    configured
        .map_or(key.local_name.as_deref(), |keys| keys.name_of(&key.id))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| crate::i18n::format("key-39df89", &[("v0", (index + 1).to_string())]))
}

impl PopupRoot {
    /// The OpenCode Go tab's key list: each tracked key with its own 5-hour,
    /// weekly and monthly windows, or the reason it could not be read.
    pub(super) fn render_opencode_go_keys(
        &self,
        provider: ProviderId,
        surface: PopupSurface,
    ) -> AnyElement {
        let palette = self.palette.clone();
        // Settings hold a rename before the worker samples it, so the open
        // popup can still be showing the previous snapshot's names.
        let configured = self
            .ui
            .settings
            .instance(provider)
            .and_then(|instance| instance.opencode.as_ref());
        let keys = self.limits.get(provider).opencode_go_keys.clone();
        let mut card = components::card(&palette)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .px(px(12.0))
            .py(px(10.0));
        for (index, key) in keys.iter().enumerate() {
            let name = go_key_name(configured, key, index);
            let mut block = div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(components::split_row(
                    nowrap(components::body_strong(name, palette.text_primary)),
                    nowrap(components::caption(
                        key.masked_key.clone().unwrap_or_default(),
                        palette.text_tertiary,
                    )),
                ));
            if let Some(error) = key.error.as_deref() {
                block = block.child(nowrap(components::caption(
                    error.to_owned(),
                    palette.caution,
                )));
            } else {
                let monthly = key.monthly.clone().unwrap_or_default();
                // The quota toggles in Settings choose which columns this
                // card shows, so hiding all of them leaves the key names.
                let show_tabs = self.show_provider_tabs();
                let mut columns = div().flex().flex_row().gap(px(12.0));
                let mut shown = 0;
                for metric in crate::providers::registry::descriptor(provider.kind()).metrics {
                    if !self.ui.settings.popup_visibility.is_visible_for_instance(
                        provider.id(),
                        metric.id,
                        surface,
                        show_tabs,
                    ) {
                        continue;
                    }
                    let (label, window) = match metric.source {
                        crate::providers::registry::MetricSource::Primary => {
                            (crate::i18n::tr("short-5h"), &key.rolling)
                        }
                        crate::providers::registry::MetricSource::Secondary => {
                            (crate::i18n::tr("short-7d"), &key.weekly)
                        }
                        crate::providers::registry::MetricSource::Additional(_) => {
                            (crate::i18n::tr("monthly"), &monthly)
                        }
                    };
                    columns = columns.child(self.go_key_window(label, window, &palette));
                    shown += 1;
                }
                if shown > 0 {
                    block = block.child(columns);
                }
            }
            card = card.child(block);
            if index + 1 < keys.len() {
                card = card.child(components::rule(&palette));
            }
        }
        card.into_any_element()
    }

    /// The key's name above its own lanes, for when the key list is off.
    pub(super) fn render_opencode_go_key_heading(
        &self,
        provider: ProviderId,
        key: &crate::quota::limits::OpenCodeGoKeySnapshot,
        index: usize,
    ) -> AnyElement {
        let palette = self.palette.clone();
        let configured = self
            .ui
            .settings
            .instance(provider)
            .and_then(|instance| instance.opencode.as_ref());
        let name = go_key_name(configured, key, index);
        let mut heading = div().flex().flex_col().gap(px(2.0)).px(px(2.0)).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(nowrap(components::body_strong(name, palette.text_primary)))
                .child(nowrap(components::caption(
                    key.masked_key.clone().unwrap_or_default(),
                    palette.text_tertiary,
                ))),
        );
        if let Some(error) = key.error.as_deref() {
            heading = heading.child(nowrap(components::caption(
                error.to_owned(),
                palette.caution,
            )));
        }
        heading.into_any_element()
    }

    /// One labelled quota bar for a key's window, honouring the used/remaining
    /// preference shared by every other bar in the popup.
    fn go_key_window(
        &self,
        label: &'static str,
        window: &LimitWindow,
        palette: &super::theme::Palette,
    ) -> AnyElement {
        let used = window.used_percent.map(f32::from);
        let shown = match (used, self.ui.settings.show_used_percentage) {
            (Some(used), true) => used,
            (Some(used), false) => 100.0 - used,
            (None, _) => 0.0,
        };
        let fill = match used.unwrap_or_default() {
            used if used >= 90.0 => palette.critical,
            used if used >= 75.0 => palette.caution,
            _ => palette.accent,
        };
        let value = if window.used_percent.is_some() {
            format!("{shown:.0}%")
        } else {
            "\u{2013}".to_owned()
        };
        let mut column = div()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .flex_1()
            .min_w_0()
            .child(nowrap(components::caption(
                label.to_owned(),
                palette.text_tertiary,
            )))
            .child(components::progress_track(shown, None, 0, fill, palette))
            .child(nowrap(components::caption(value, palette.text_secondary)));
        // Same reset presentation as the ordinary quota cards.
        if let Some(at) = window.resets_at {
            column = column.child(components::caption_icon_status(
                components::RESET_ICON,
                format_reset_in(Some(at)),
                palette,
            ));
        }
        column.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_typed_dollar_limits() {
        assert_eq!(parse_limit(""), Ok(None));
        assert_eq!(parse_limit("  "), Err(()));
        assert_eq!(parse_limit("25"), Ok(Some(25_000_000)));
        assert_eq!(parse_limit("$12.50"), Err(()));
        assert_eq!(parse_limit("12,5"), Ok(Some(12_500_000)));
        assert_eq!(parse_limit("1 000"), Err(()));
        assert_eq!(parse_limit("0"), Ok(Some(0)));
        assert_eq!(parse_limit("-1"), Err(()));
        assert_eq!(parse_limit("ten"), Err(()));
        assert_eq!(parse_limit("NaN"), Err(()));
    }

    #[test]
    fn amount_fields_only_take_money() {
        for ok in ["", "0", "25", "12.5", "12,50", ".5", "7.", "1000000000"] {
            assert!(is_amount_draft(ok), "{ok:?}");
        }
        for bad in [
            "ee",
            "$5",
            "-1",
            "1 000",
            "1.2.3",
            "1.234",
            "1e5",
            "12345678901",
        ] {
            assert!(!is_amount_draft(bad), "{bad:?}");
        }
    }

    #[test]
    fn formats_limits_back_into_editable_text() {
        assert_eq!(limit_text(None), "");
        assert_eq!(limit_text(Some(25_000_000)), "25");
        assert_eq!(limit_text(Some(12_500_000)), "12.5");
        assert_eq!(limit_text(Some(12_340_000)), "12.34");
        assert_eq!(
            parse_limit(&limit_text(Some(7_250_000))),
            Ok(Some(7_250_000))
        );
    }

    #[test]
    fn fractional_cents_survive_an_unrelated_edit() {
        for original in [1_234_000, 1, 1_999_999] {
            let text = limit_text(Some(original));
            assert_eq!(editor_limit(&text, Some(original)), Ok(Some(original)));
        }
        assert_eq!(editor_limit("5", Some(1_234_000)), Ok(Some(5_000_000)));
    }

    fn managed_key() -> ManagedKey {
        ManagedKey {
            hash: "h".into(),
            name: "k".into(),
            label: None,
            disabled: false,
            limit_microusd: Some(20_000_000),
            limit_reset: LimitReset::Weekly,
            include_byok_in_limit: false,
            usage_microusd: 0,
            usage_daily_microusd: 0,
            usage_weekly_microusd: 0,
            usage_monthly_microusd: 0,
            created_at: None,
            expires_at: None,
        }
    }

    #[test]
    fn replacement_credentials_invalidate_a_loaded_and_refreshing_directory() {
        let mut admin = KeyAdmin::default();
        let mut settings = Settings::default();
        let instance = ProviderInstance::primary(ProviderKind::OpenRouter);
        let account = instance.openrouter.as_ref().unwrap().id.clone();
        let revision = instance.credentials_revision;
        settings.instances = vec![instance];
        let (old, _) = admin.begin_load(&account, revision).unwrap();
        let entry = admin.loading(&account, old).unwrap();
        entry.keys.push(managed_key());
        entry.loaded = true;
        assert!(admin.begin_load(&account, revision).is_none());
        settings.instances[0].credentials_revision += 1;
        admin.sync_credentials(&settings);
        assert!(admin.accounts.is_empty());
        let (new, cache) = admin.begin_load(&account, revision + 1).unwrap();
        assert!(cache);
        assert!(admin.loading(&account, old).is_none());
        let entry = admin.loading(&account, new).unwrap();
        assert!(!entry.loaded && entry.keys.is_empty());
    }

    #[test]
    fn only_the_submitted_form_or_its_reveal_accepts_an_operation() {
        let mut admin = KeyAdmin::default();
        let stale = admin.operation();
        let operation = admin.operation();
        let provider = ProviderId::primary(ProviderKind::OpenRouter);
        let page = KeyPage::Create(CreateForm {
            operation,
            provider,
            account: "account".into(),
            reset: LimitReset::Monthly,
            expiry: Expiry::Never,
            byok: false,
            track: true,
            saving: true,
            error: None,
        });
        assert!(page.pinned() && page.creating(operation));
        assert!(!page.creating(stale));
        admin.page = Some(KeyPage::Reveal(Reveal {
            operation,
            provider,
            account: "account".into(),
            key: managed_key(),
            secret: Zeroizing::new(String::new()),
            copied: false,
            tracking: Some(TrackState::Saving),
        }));
        admin.finish_tracking(stale, Ok(()));
        assert!(matches!(
            &admin.page,
            Some(KeyPage::Reveal(Reveal {
                tracking: Some(TrackState::Saving),
                ..
            }))
        ));
        admin.finish_tracking(operation, Ok(()));
        assert!(matches!(
            &admin.page,
            Some(KeyPage::Reveal(Reveal {
                tracking: Some(TrackState::Saved),
                ..
            }))
        ));
    }

    #[test]
    fn ambiguous_masks_never_remove_local_keys() {
        let mut key = managed_key();
        key.label = Some("sk-or...0123".into());
        let local = TrackedKey {
            id: "a".into(),
            name: String::new(),
            masked: Some("sk-or-x...0123".into()),
            spending: Default::default(),
            has_live_usage: false,
            expires_at: None,
            disabled: false,
        };
        let managed = std::slice::from_ref(&key);
        let tracked = std::slice::from_ref(&local);
        assert_eq!(
            unique_tracked_id(&key, managed, tracked).as_deref(),
            Some("a")
        );
        let other = TrackedKey {
            id: "b".into(),
            ..local.clone()
        };
        assert_eq!(
            unique_tracked_id(&key, managed, &[local.clone(), other]),
            None
        );
        let second = ManagedKey {
            hash: "other".into(),
            ..key.clone()
        };
        assert_eq!(
            unique_tracked_id(&key, &[key.clone(), second], tracked),
            None
        );
    }

    #[test]
    fn editor_patch_only_carries_changes() {
        let key = managed_key();
        assert!(editor_patch(&key, Some(20_000_000), LimitReset::Weekly, false).is_empty());
        let patch = editor_patch(&key, None, LimitReset::Weekly, true);
        assert_eq!(patch.limit_microusd, Some(None));
        assert_eq!(patch.limit_reset, None);
        assert_eq!(patch.include_byok_in_limit, Some(true));
    }

    #[test]
    fn expiry_presets_match_openrouter_lifetimes() {
        let now = Utc::now();
        assert_eq!(Expiry::Never.at(now), None);
        assert_eq!(Expiry::Hour.at(now), Some(now + chrono::Duration::hours(1)));
        assert_eq!(
            Expiry::Year.at(now),
            Some(now + chrono::Duration::days(365))
        );
        assert_eq!(Expiry::ALL.last(), Some(&Expiry::Never));
        assert_eq!(Expiry::Week.at(now), Some(now + chrono::Duration::days(7)));
        assert_eq!(
            Expiry::Quarter.at(now),
            Some(now + chrono::Duration::days(90))
        );
    }

    #[test]
    fn go_key_labels_prefer_live_settings() {
        let configured = crate::settings::OpenCodeKeys {
            key_ids: vec!["a".into()],
            key_names: std::collections::BTreeMap::from([("a".to_owned(), " Team A ".to_owned())]),
        };
        let sampled =
            |id: &str, local_name: Option<&str>| crate::quota::limits::OpenCodeGoKeySnapshot {
                id: id.to_owned(),
                local_name: local_name.map(str::to_owned),
                ..Default::default()
            };
        // A rename in settings wins over the name the worker sampled.
        assert_eq!(
            go_key_name(Some(&configured), &sampled("a", Some("Old")), 0),
            "Team A"
        );
        // Without a settings name the sampled one is trimmed and shown.
        assert_eq!(go_key_name(None, &sampled("a", Some(" Old ")), 0), "Old");
        // Existing settings without a name mean it was cleared, even when
        // the worker still carries the name it read at startup.
        let cleared = crate::settings::OpenCodeKeys::legacy();
        assert_eq!(
            go_key_name(Some(&cleared), &sampled("primary", Some("Old")), 0),
            crate::i18n::format("key-39df89", &[("v0", "1".to_owned())])
        );
        // A key with no name at all falls back to its position.
        assert_eq!(
            go_key_name(Some(&configured), &sampled("b", None), 1),
            crate::i18n::format("key-39df89", &[("v0", "2".to_owned())])
        );
    }
}
