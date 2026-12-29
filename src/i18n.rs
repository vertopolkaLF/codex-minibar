//! Embedded Fluent catalogs. English is the source and per-message fallback.
//!
//! Static messages are resolved lazily per language, so lookups return
//! `&'static str` and labels can be borrowed freely.
//! Parameterized messages are resolved from thread-local lazily initialized
//! bundles over shared lazily parsed resources, never translated by matching
//! rendered text (account names, paths and API data stay untouched).
use fluent_bundle::{FluentArgs, FluentBundle, FluentResource};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    cell::OnceCell,
    collections::HashMap,
    sync::{
        OnceLock,
        atomic::{AtomicU8, Ordering},
    },
};

use crate::settings::choice::Choice;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    Auto,
    English,
    Russian,
    BrazilianPortuguese,
    Spanish,
    SimplifiedChinese,
    Japanese,
    German,
    French,
    TraditionalChinese,
    Korean,
    Turkish,
}

/// One supported display language and its embedded catalog.
struct Locale {
    language: Language,
    /// Shown in every language selector.
    native_name: &'static str,
    /// The catalog's BCP 47 tag.
    tag: &'static str,
    /// Primary subtag of a system locale tag that selects this language.
    primary_subtag: &'static str,
    /// Windows primary language id that selects this language.
    #[cfg_attr(not(windows), allow(dead_code))]
    primary_langid: u16,
    catalog: &'static str,
}

/// Native names in alphabetical (Unicode) order, shared by every selector.
/// Simplified Chinese precedes Traditional, so a bare `zh` selects it.
const LOCALES: [Locale; 11] = [
    Locale {
        language: Language::German,
        native_name: "Deutsch",
        tag: "de",
        primary_subtag: "de",
        primary_langid: 0x07,
        catalog: include_str!("../locales/de/app.ftl"),
    },
    Locale {
        language: Language::English,
        native_name: "English",
        tag: "en",
        primary_subtag: "en",
        primary_langid: 0x09,
        catalog: include_str!("../locales/en/app.ftl"),
    },
    Locale {
        language: Language::Spanish,
        native_name: "Español",
        tag: "es",
        primary_subtag: "es",
        primary_langid: 0x0a,
        catalog: include_str!("../locales/es/app.ftl"),
    },
    Locale {
        language: Language::French,
        native_name: "Français",
        tag: "fr",
        primary_subtag: "fr",
        primary_langid: 0x0c,
        catalog: include_str!("../locales/fr/app.ftl"),
    },
    Locale {
        language: Language::BrazilianPortuguese,
        native_name: "Português (Brasil)",
        tag: "pt-BR",
        primary_subtag: "pt",
        primary_langid: 0x16,
        catalog: include_str!("../locales/pt-BR/app.ftl"),
    },
    Locale {
        language: Language::Turkish,
        native_name: "Türkçe",
        tag: "tr",
        primary_subtag: "tr",
        primary_langid: 0x1f,
        catalog: include_str!("../locales/tr/app.ftl"),
    },
    Locale {
        language: Language::Russian,
        native_name: "Русский",
        tag: "ru",
        primary_subtag: "ru",
        primary_langid: 0x19,
        catalog: include_str!("../locales/ru/app.ftl"),
    },
    Locale {
        language: Language::Japanese,
        native_name: "日本語",
        tag: "ja",
        primary_subtag: "ja",
        primary_langid: 0x11,
        catalog: include_str!("../locales/ja/app.ftl"),
    },
    Locale {
        language: Language::SimplifiedChinese,
        native_name: "简体中文",
        tag: "zh-CN",
        primary_subtag: "zh",
        primary_langid: 0x04,
        catalog: include_str!("../locales/zh-CN/app.ftl"),
    },
    Locale {
        language: Language::TraditionalChinese,
        native_name: "繁體中文",
        tag: "zh-TW",
        primary_subtag: "zh",
        primary_langid: 0x04,
        catalog: include_str!("../locales/zh-TW/app.ftl"),
    },
    Locale {
        language: Language::Korean,
        native_name: "한국어",
        tag: "ko-KR",
        primary_subtag: "ko",
        primary_langid: 0x12,
        catalog: include_str!("../locales/ko-KR/app.ftl"),
    },
];

/// Position of `language` in [`LOCALES`]; Auto and unknown values map to English.
const fn locale_index(language: Language) -> usize {
    let mut index = 0;
    while index < LOCALES.len() {
        if LOCALES[index].language as u8 == language as u8 {
            return index;
        }
        index += 1;
    }
    ENGLISH
}

const ENGLISH: usize = 1;
const _: () = assert!(LOCALES[ENGLISH].language as u8 == Language::English as u8);
const EN: &str = LOCALES[ENGLISH].catalog;

/// Auto first, then [`LOCALES`] in order.
const SELECTABLE: [Language; LOCALES.len() + 1] = {
    let mut languages = [Language::Auto; LOCALES.len() + 1];
    let mut index = 0;
    while index < LOCALES.len() {
        languages[index + 1] = LOCALES[index].language;
        index += 1;
    }
    languages
};

/// Index into [`LOCALES`] of the resolved process language.
static CURRENT: AtomicU8 = AtomicU8::new(ENGLISH as u8);

impl Choice for Language {
    const ALL: &'static [Self] = &SELECTABLE;
}

impl Language {
    pub fn supported() -> impl Iterator<Item = Self> {
        LOCALES.iter().map(|locale| locale.language)
    }

    pub fn apply(self) {
        CURRENT.store(locale_index(self.resolved()) as u8, Ordering::Release);
    }

    pub fn resolved(self) -> Self {
        if self == Self::Auto {
            system_language()
        } else {
            self
        }
    }

    /// Selector labels in [`Choice::ALL`] order.
    pub fn labels() -> Vec<&'static str> {
        std::iter::once(tr("auto-windows"))
            .chain(LOCALES.iter().map(|locale| locale.native_name))
            .collect()
    }
}

pub fn current_language() -> Language {
    LOCALES[usize::from(CURRENT.load(Ordering::Acquire))].language
}

fn language_from_tag(tag: &str) -> Language {
    let normalized = tag.to_ascii_lowercase().replace('_', "-");
    let mut subtags = normalized.split(['-', '.', '@']);
    let primary = subtags.next().unwrap_or("");
    if primary == "zh" {
        let subtags = subtags.collect::<Vec<_>>();
        // An explicit script takes precedence over a region (e.g. zh-Hans-HK).
        if subtags.contains(&"hant") {
            return Language::TraditionalChinese;
        }
        if subtags.contains(&"hans") {
            return Language::SimplifiedChinese;
        }
        if subtags
            .iter()
            .any(|part| matches!(*part, "tw" | "hk" | "mo"))
        {
            return Language::TraditionalChinese;
        }
    }
    LOCALES
        .iter()
        .find(|locale| locale.primary_subtag == primary)
        .map_or(Language::English, |locale| locale.language)
}

#[cfg(any(windows, test))]
fn language_from_windows_langid(langid: u16) -> Language {
    if matches!(langid, 0x0404 | 0x0c04 | 0x1404 | 0x7c04) {
        return Language::TraditionalChinese;
    }
    language_from_tag(
        LOCALES
            .iter()
            .find(|locale| locale.primary_langid == langid & 0x03ff)
            .map_or("en", |locale| locale.primary_subtag),
    )
}

fn system_language() -> Language {
    #[cfg(windows)]
    {
        // UI language, not the regional date/number format or keyboard layout.
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        language_from_windows_langid(unsafe { GetUserDefaultUILanguage() })
    }
    #[cfg(not(windows))]
    {
        unix_system_language(|name| std::env::var(name).ok())
    }
}

#[cfg(any(not(windows), test))]
fn unix_system_language(mut read: impl FnMut(&str) -> Option<String>) -> Language {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| read(name).filter(|value| !value.is_empty()))
        .unwrap_or_else(|| "C".into());
    if matches!(locale.as_str(), "C" | "POSIX") {
        return Language::English;
    }
    if let Some(preferences) = read("LANGUAGE") {
        for tag in preferences.split(':').filter(|tag| !tag.is_empty()) {
            if matches!(tag, "C" | "POSIX") {
                return Language::English;
            }
            let language = language_from_tag(tag);
            let is_english = tag
                .split(['-', '_', '.', '@'])
                .next()
                .is_some_and(|base| base.eq_ignore_ascii_case("en"));
            if language != Language::English || is_english {
                return language;
            }
        }
    }
    language_from_tag(&locale)
}

/// Layout QA only: `CODEX_MINIBAR_PSEUDO_LOCALE=1` accents English copy and
/// makes it ~40% longer, like long translations such as Portuguese or German.
const PSEUDO_LOCALE_ENV: &str = "CODEX_MINIBAR_PSEUDO_LOCALE";

/// Transforms literal Fluent text only; placeables such as numbers stay intact.
fn pseudo_localize(text: &str) -> std::borrow::Cow<'_, str> {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    if letters == 0 {
        return text.into();
    }
    let mut result: String = text
        .chars()
        .map(|c| match c {
            'a' => 'á',
            'e' => 'é',
            'i' => 'í',
            'o' => 'ó',
            'u' => 'ú',
            'c' => 'ç',
            'n' => 'ñ',
            'A' => 'Á',
            'E' => 'É',
            'O' => 'Ó',
            'U' => 'Ú',
            other => other,
        })
        .collect();
    // Pad inside the trailing whitespace so spacing around placeables stays.
    let trimmed = result.trim_end().len();
    let padding = "ẋ".repeat(letters.div_ceil(5) * 2);
    result.insert_str(trimmed, &padding);
    result.into()
}

fn pseudo_locale_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os(PSEUDO_LOCALE_ENV).is_some_and(|value| value == "1"))
}

fn bundle_with_pseudo<'a>(
    language: &str,
    resource: &'a FluentResource,
    pseudo_locale: bool,
) -> FluentBundle<&'a FluentResource> {
    let mut bundle = FluentBundle::new(vec![language.parse().expect("supported locale")]);
    // Desktop labels do not need bidi isolation around numeric substitutions.
    bundle.set_use_isolating(false);
    if language == "en" && pseudo_locale {
        bundle.set_transform(Some(pseudo_localize));
    }
    bundle
        .add_resource(resource)
        .expect("unique Fluent message IDs");
    bundle
}

fn bundle<'a>(language: &str, resource: &'a FluentResource) -> FluentBundle<&'a FluentResource> {
    bundle_with_pseudo(
        language,
        resource,
        language == "en" && pseudo_locale_enabled(),
    )
}

/// One lazily parsed [`FluentResource`] per [`LOCALES`] entry, shared across threads.
struct Resources {
    sources: [&'static str; LOCALES.len()],
    parsed: [OnceLock<FluentResource>; LOCALES.len()],
}
impl Resources {
    const fn new() -> Self {
        let mut sources = [""; LOCALES.len()];
        let mut index = 0;
        while index < LOCALES.len() {
            sources[index] = LOCALES[index].catalog;
            index += 1;
        }
        Self::from_sources(sources)
    }

    const fn from_sources(sources: [&'static str; LOCALES.len()]) -> Self {
        Self {
            sources,
            parsed: [const { OnceLock::new() }; LOCALES.len()],
        }
    }

    fn get(&self, index: usize) -> &FluentResource {
        self.parsed[index].get_or_init(|| {
            FluentResource::try_new(self.sources[index].to_owned())
                .expect("valid embedded Fluent catalog")
        })
    }
}

static RESOURCES: Resources = Resources::new();

/// One lazily initialized thread-local bundle per [`LOCALES`] entry, sharing
/// parsed resources from [`Resources`] without lock contention during formatting.
struct Catalogs<'a> {
    resources: &'a Resources,
    bundles: [OnceCell<FluentBundle<&'a FluentResource>>; LOCALES.len()],
}
impl<'a> Catalogs<'a> {
    const fn new(resources: &'a Resources) -> Self {
        Self {
            resources,
            bundles: [const { OnceCell::new() }; LOCALES.len()],
        }
    }

    fn bundle(&self, index: usize) -> &FluentBundle<&'a FluentResource> {
        self.bundles[index].get_or_init(|| bundle(LOCALES[index].tag, self.resources.get(index)))
    }

    #[cfg(test)]
    fn for_language(&self, language: Language) -> &FluentBundle<&'a FluentResource> {
        self.bundle(locale_index(language.resolved()))
    }

    fn resolve_in<'b>(
        bundle: &'b FluentBundle<&'a FluentResource>,
        key: &str,
        args: Option<&FluentArgs>,
    ) -> Option<Cow<'b, str>> {
        let message = bundle.get_message(key)?;
        let pattern = message.value()?;
        let mut errors = Vec::new();
        let value = bundle.format_pattern(pattern, args, &mut errors);
        (errors.is_empty() && !value.trim().is_empty()).then_some(value)
    }

    fn resolve_index(&self, index: usize, key: &str, args: Option<&FluentArgs>) -> Option<String> {
        if let Some(value) = Self::resolve_in(self.bundle(index), key, args) {
            return Some(value.into_owned());
        }
        if index != ENGLISH {
            return Self::resolve_in(self.bundle(ENGLISH), key, args).map(Cow::into_owned);
        }
        None
    }

    #[cfg(test)]
    fn resolve(&self, language: Language, key: &str, args: Option<&FluentArgs>) -> Option<String> {
        self.resolve_index(locale_index(language.resolved()), key, args)
    }
}

thread_local! {
    static CATALOGS: Catalogs<'static> = const { Catalogs::new(&RESOURCES) };
}

/// Static messages resolved lazily per [`LOCALES`] entry, reusing [`CATALOGS`].
static LABELS: [OnceLock<HashMap<&'static str, &'static str>>; LOCALES.len()] =
    [const { OnceLock::new() }; LOCALES.len()];

/// Reverse index from English error text to its message key for [`localize_error`].
static ENGLISH_KEYS: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();

fn build_labels(index: usize) -> HashMap<&'static str, &'static str> {
    if index == ENGLISH {
        return CATALOGS.with(|catalogs| {
            let english = catalogs.bundle(ENGLISH);
            let mut labels = HashMap::new();
            for line in EN
                .lines()
                .filter(|line| !line.starts_with([' ', '#']) && line.contains(" = "))
            {
                let key = line.split(" = ").next().unwrap();
                if let Some(value) = Catalogs::resolve_in(english, key, None) {
                    labels.insert(
                        key,
                        Box::leak(value.into_owned().into_boxed_str()) as &'static str,
                    );
                }
            }
            labels
        });
    }

    let english = locale_labels(ENGLISH);
    CATALOGS.with(|catalogs| {
        let target = catalogs.bundle(index);
        let mut labels = HashMap::with_capacity(english.len());
        for (&key, &fallback) in english {
            let value = Catalogs::resolve_in(target, key, None)
                .map(|value| Box::leak(value.into_owned().into_boxed_str()) as &'static str)
                .unwrap_or(fallback);
            labels.insert(key, value);
        }
        labels
    })
}

fn locale_labels(index: usize) -> &'static HashMap<&'static str, &'static str> {
    LABELS[index].get_or_init(|| build_labels(index))
}

/// Resolve a static label with English fallback. Keys are checked in tests.
pub fn tr(key: &'static str) -> &'static str {
    let index = usize::from(CURRENT.load(Ordering::Acquire));
    locale_labels(index).get(key).copied().unwrap_or(key)
}

/// Keep stored errors in the source language so login detection and future
/// language switches are independent of the language at the time of a poll.
pub fn english(key: &'static str) -> &'static str {
    locale_labels(ENGLISH).get(key).copied().unwrap_or(key)
}

/// Resolve an explicit language without changing the process language. Also
/// used by a second process to find windows opened in any supported language.
pub fn tr_in(language: Language, key: &'static str) -> &'static str {
    locale_labels(locale_index(language.resolved()))
        .get(key)
        .copied()
        .unwrap_or(key)
}

/// This boundary is only for application error summaries, never user labels.
pub fn localize_error(source: &str) -> String {
    localize_error_in(usize::from(CURRENT.load(Ordering::Acquire)), source)
}

fn localize_error_in(index: usize, source: &str) -> String {
    if index == ENGLISH {
        return source.lines().collect::<Vec<_>>().join("\n");
    }
    let english_keys = ENGLISH_KEYS.get_or_init(|| {
        let english = locale_labels(ENGLISH);
        let mut keys = HashMap::with_capacity(english.len());
        for (&key, &value) in english {
            keys.entry(value).or_insert(key);
        }
        keys
    });
    let target = locale_labels(index);
    source
        .lines()
        .map(|line| {
            english_keys
                .get(line)
                .and_then(|key| target.get(key).copied())
                .unwrap_or(line)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Locale-aware textual dates; numeric clock/date preferences stay independent.
pub fn month_day(date: impl chrono::Datelike) -> String {
    month_day_in(current_language(), date)
}

fn month_day_in(language: Language, date: impl chrono::Datelike) -> String {
    let month = tr_in(
        language,
        [
            "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
        ][(date.month() - 1) as usize],
    );
    match language {
        Language::Russian | Language::French | Language::Turkish => {
            format!("{} {month}", date.day())
        }
        Language::German => format!("{}. {month}", date.day()),
        Language::BrazilianPortuguese | Language::Spanish => format!("{} de {month}", date.day()),
        Language::Korean => format!("{month} {}일", date.day()),
        Language::SimplifiedChinese | Language::TraditionalChinese | Language::Japanese => {
            format!("{month}{}日", date.day())
        }
        _ => format!("{month} {}", date.day()),
    }
}

pub fn weekday(day: chrono::Weekday) -> &'static str {
    tr(["mon", "tue", "wed", "thu", "fri", "sat", "sun"][day.num_days_from_monday() as usize])
}

pub fn date_with_year(date: impl chrono::Datelike + Copy) -> String {
    date_with_year_in(current_language(), date)
}

fn date_with_year_in(language: Language, date: impl chrono::Datelike + Copy) -> String {
    match language {
        Language::Korean => format!("{}년 {}", date.year(), month_day_in(language, date)),
        Language::SimplifiedChinese | Language::TraditionalChinese | Language::Japanese => {
            format!("{}年{}", date.year(), month_day_in(language, date))
        }
        Language::German | Language::French | Language::Turkish => {
            format!("{} {}", month_day_in(language, date), date.year())
        }
        Language::BrazilianPortuguese | Language::Spanish => {
            format!("{} de {}", month_day_in(language, date), date.year())
        }
        _ => format!("{}, {}", month_day_in(language, date), date.year()),
    }
}

/// Translate a full message; parameters are data, never lookup keys.
pub fn format(key: &str, values: &[(&str, String)]) -> String {
    format_index(usize::from(CURRENT.load(Ordering::Acquire)), key, values)
}

#[cfg(test)]
fn format_in(language: Language, key: &str, values: &[(&str, String)]) -> String {
    format_index(locale_index(language.resolved()), key, values)
}

fn format_index(index: usize, key: &str, values: &[(&str, String)]) -> String {
    let mut args = FluentArgs::new();
    for (name, value) in values {
        let plural_parameter = matches!(
            (key, *name),
            (
                "requests" | "requests-priced" | "sessions" | "sessions-0e5e29" | "api-key-count",
                "v0"
            ) | ("count-banked-resets", "count")
                | ("name-login-expires-in-days-left", "days_left")
        );
        if plural_parameter && let Ok(number) = value.parse::<u64>() {
            args.set(*name, number);
        } else {
            args.set(*name, value.as_str());
        }
    }
    CATALOGS
        .with(|catalogs| catalogs.resolve_index(index, key, Some(&args)))
        .unwrap_or_else(|| key.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluent_syntax::ast::{Entry, Expression, InlineExpression, Pattern, PatternElement};
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn native_language_names_are_sorted_and_match_their_selection_indices() {
        let labels = Language::labels();
        assert!(labels[1..].windows(2).all(|pair| pair[0] < pair[1]));
        for (offset, language) in Language::supported().enumerate() {
            assert_eq!(language.index(), offset + 1);
            assert_eq!(Language::from_index(offset + 1), language);
        }
        assert_eq!(labels[Language::English.index()], "English");
        assert_eq!(labels[Language::Turkish.index()], "Türkçe");
        assert_eq!(labels[Language::Russian.index()], "Русский");
        // Reordering the selector must not change source-language diagnostics.
        assert_eq!(english("settings"), "Settings");
        assert_eq!(tr_in(Language::English, "settings"), "Settings");
        assert_eq!(tr_in(Language::German, "settings"), "Einstellungen");
    }

    #[test]
    fn turkish_detection_dates_counts_and_settings() {
        for tag in ["tr", "tr-TR", "TR_tr.UTF-8", "tr-CY"] {
            assert_eq!(language_from_tag(tag), Language::Turkish);
        }
        for langid in [0x041f, 0x001f] {
            assert_eq!(language_from_windows_langid(langid), Language::Turkish);
        }
        let date = chrono::NaiveDate::from_ymd_opt(2026, 10, 8).unwrap();
        assert_eq!(month_day_in(Language::Turkish, date), "8 Eki");
        assert_eq!(date_with_year_in(Language::Turkish, date), "8 Eki 2026");
        assert_eq!(tr_in(Language::Turkish, "settings"), "Ayarlar");
        assert_eq!(
            tr_in(Language::Turkish, "codex-minibar-settings"),
            "Codex Minibar Ayarları"
        );
        for number in [0, 1, 2, 5, 21, 1_000_000] {
            assert_eq!(
                format_in(Language::Turkish, "requests", &[("v0", number.to_string())]),
                format!("{number} istek")
            );
        }
        assert_eq!(
            format_in(
                Language::Turkish,
                "name-deleted",
                &[("name", "İş hesabı 🦀".into())]
            ),
            "İş hesabı 🦀 silindi."
        );
        let settings: crate::settings::Settings = toml::from_str("language = 'turkish'").unwrap();
        assert_eq!(settings.language, Language::Turkish);
        assert!(
            toml::to_string(&settings)
                .unwrap()
                .contains("language = \"turkish\"")
        );
    }

    fn inline_variables(expression: &InlineExpression<&str>, result: &mut BTreeSet<String>) {
        match expression {
            InlineExpression::VariableReference { id } => {
                result.insert(id.name.into());
            }
            InlineExpression::Placeable { expression } => expression_variables(expression, result),
            _ => {}
        }
    }
    fn expression_variables(expression: &Expression<&str>, result: &mut BTreeSet<String>) {
        match expression {
            Expression::Inline(inline) => inline_variables(inline, result),
            Expression::Select { selector, variants } => {
                inline_variables(selector, result);
                for variant in variants {
                    pattern_variables(&variant.value, result);
                }
            }
        }
    }
    fn pattern_variables(pattern: &Pattern<&str>, result: &mut BTreeSet<String>) {
        for element in &pattern.elements {
            if let PatternElement::Placeable { expression } = element {
                expression_variables(expression, result);
            }
        }
    }
    fn catalog_parameters(source: &str) -> BTreeMap<String, BTreeSet<String>> {
        let resource = fluent_syntax::parser::parse(source).expect("valid Fluent syntax");
        let mut messages = BTreeMap::new();
        for entry in resource.body {
            if let Entry::Message(message) = entry {
                let mut variables = BTreeSet::new();
                pattern_variables(
                    message.value.as_ref().expect("message value"),
                    &mut variables,
                );
                assert!(
                    messages.insert(message.id.name.into(), variables).is_none(),
                    "duplicate message ID"
                );
            }
        }
        messages
    }

    #[test]
    fn pseudo_locale_lengthens_text_and_keeps_placeable_spacing() {
        assert_eq!(pseudo_localize("Resets in "), "Réséts íñẋẋẋẋ ");
        assert_eq!(pseudo_localize(" / "), " / ");
        let resource = FluentResource::try_new("msg = Expires in { $time }".to_owned()).unwrap();
        let mut bundle = bundle_with_pseudo("en", &resource, true);
        bundle.set_transform(Some(pseudo_localize));
        let message = bundle.get_message("msg").unwrap();
        let mut args = FluentArgs::new();
        args.set("time", "6 d 23 h");
        let mut errors = Vec::new();
        let value = bundle.format_pattern(message.value().unwrap(), Some(&args), &mut errors);
        assert!(errors.is_empty());
        assert_eq!(value, "Éxpírés íñẋẋẋẋ 6 d 23 h");
    }

    #[test]
    fn catalogs_cover_the_same_messages_and_parameters_and_resolve_without_errors() {
        let en = catalog_parameters(EN);
        for locale in LOCALES
            .iter()
            .filter(|locale| locale.language != Language::English)
        {
            let (language, source) = (locale.language, locale.catalog);
            assert_eq!(
                en,
                catalog_parameters(source),
                "{language:?} must cover every English key and preserve its parameters"
            );
        }
        let template = catalog_parameters(include_str!("../locales/template/app.ftl"));
        assert_eq!(
            en.keys().collect::<Vec<_>>(),
            template.keys().collect::<Vec<_>>()
        );
        let catalogs = Catalogs::new(&RESOURCES);
        for language in Language::supported() {
            let catalog = catalogs.for_language(language);
            for (key, parameters) in &en {
                // Exercise every plural branch, including Portuguese zero and
                // large-number categories. Read directly: no English fallback.
                for number in [0_u64, 1, 2, 5, 21, 1_000_000] {
                    let mut args = FluentArgs::new();
                    for name in parameters {
                        args.set(name.as_str(), number);
                    }
                    let message = catalog.get_message(key).unwrap();
                    let mut errors = Vec::new();
                    let value =
                        catalog.format_pattern(message.value().unwrap(), Some(&args), &mut errors);
                    assert!(
                        errors.is_empty() && !value.trim().is_empty(),
                        "{language:?}: {key}: {number}: {errors:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_literal_translation_call_has_an_english_message() {
        fn walk(path: &std::path::Path, keys: &BTreeMap<String, BTreeSet<String>>) {
            for entry in std::fs::read_dir(path).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, keys);
                    continue;
                }
                if path.extension().is_none_or(|ext| ext != "rs")
                    || path.file_name().unwrap() == "i18n.rs"
                {
                    continue;
                }
                let source = std::fs::read_to_string(&path).unwrap();
                for call in source.split("crate::i18n::").skip(1) {
                    let Some((function, argument)) = call.split_once('(') else {
                        continue;
                    };
                    if !matches!(function, "tr" | "format" | "english") {
                        continue;
                    }
                    if let Some(literal) = argument.trim_start().strip_prefix('"') {
                        let key = literal.split('"').next().unwrap();
                        assert!(keys.contains_key(key), "{}: {key}", path.display());
                    }
                }
            }
        }
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &catalog_parameters(EN),
        );
    }

    #[test]
    fn russian_uses_plural_rules_for_one_few_many_and_twenty_one() {
        let catalogs = Catalogs::new(&RESOURCES);
        for (number, expected) in [
            (1, "1 API-ключ"),
            (2, "2 API-ключа"),
            (5, "5 API-ключей"),
            (21, "21 API-ключ"),
        ] {
            let mut args = FluentArgs::new();
            args.set("v0", number);
            assert_eq!(
                catalogs
                    .resolve(Language::Russian, "api-key-count", Some(&args))
                    .as_deref(),
                Some(expected)
            );
        }
    }

    #[test]
    fn parameters_are_never_translated_or_treated_as_message_keys() {
        let catalogs = Catalogs::new(&RESOURCES);
        let mut args = FluentArgs::new();
        args.set("name", "Settings");
        assert_eq!(
            catalogs
                .resolve(Language::Russian, "name-deleted", Some(&args))
                .as_deref(),
            Some("Settings удалён.")
        );
    }

    #[test]
    fn old_settings_default_to_auto_and_explicit_language_round_trips() {
        let settings: crate::settings::Settings = toml::from_str("version = 1").unwrap();
        assert_eq!(settings.language, Language::Auto);
        for language in Language::ALL.iter().copied() {
            let settings = crate::settings::Settings {
                language,
                ..Default::default()
            };
            let encoded = toml::to_string(&settings).unwrap();
            let decoded: crate::settings::Settings = toml::from_str(&encoded).unwrap();
            assert_eq!(decoded.language, language);
        }
    }
    #[test]
    fn metric_labels_keep_standalone_and_sentence_forms_separate() {
        assert_eq!(tr_in(Language::Russian, "cost"), "Расход");
        assert_eq!(tr_in(Language::Russian, "tokens"), "Токены");
        assert_eq!(tr_in(Language::Russian, "cost-885dc4"), "расхода");
        assert_eq!(tr_in(Language::Russian, "tokens-339143"), "токенов");
    }

    #[test]
    fn missing_empty_or_invalid_translation_falls_back_to_english() {
        let mut sources = ["empty = { \"\" }\nbad = Hello { $unknown }\n"; LOCALES.len()];
        sources[ENGLISH] = "missing = English\nempty = English\nbad = Hello { $name }\n";
        sources[locale_index(Language::Russian)] = "empty = { \"\" }\nbad = Привет { $unknown }\n";
        let resources = Resources::from_sources(sources);
        let catalogs = Catalogs::new(&resources);
        let mut args = FluentArgs::new();
        args.set("name", "Ada");
        for language in Language::supported().filter(|language| *language != Language::English) {
            assert_eq!(
                catalogs.resolve(language, "missing", None).as_deref(),
                Some("English")
            );
            assert_eq!(
                catalogs.resolve(language, "empty", None).as_deref(),
                Some("English")
            );
            assert_eq!(
                catalogs.resolve(language, "bad", Some(&args)).as_deref(),
                Some("Hello Ada")
            );
        }
    }

    #[test]
    fn unix_ui_language_honors_priority_lists_and_message_locale_precedence() {
        for (all, messages, lang, preferences, expected) in [
            (None, None, "en_US.UTF-8", "sv:de", Language::German),
            (None, None, "ru_RU.UTF-8", "en:ru", Language::English),
            (
                None,
                None,
                "en_US.UTF-8",
                "xx:zh_TW:de",
                Language::TraditionalChinese,
            ),
            (Some("C"), Some("ru_RU"), "de_DE", "ru", Language::English),
            (None, Some("POSIX"), "de_DE", "ru", Language::English),
            (None, Some("fr_FR.UTF-8"), "de_DE", "xx", Language::French),
            (
                Some("ru_RU.UTF-8"),
                Some("fr_FR"),
                "de_DE",
                "",
                Language::Russian,
            ),
        ] {
            assert_eq!(
                unix_system_language(|name| match name {
                    "LC_ALL" => all.map(str::to_owned),
                    "LC_MESSAGES" => messages.map(str::to_owned),
                    "LANG" => Some(lang.into()),
                    "LANGUAGE" => Some(preferences.into()),
                    _ => None,
                }),
                expected
            );
        }
    }

    #[test]
    fn traditional_chinese_display_languages_do_not_use_simplified_chinese() {
        for tag in ["zh-TW", "zh_HK.UTF-8", "zh-MO", "zh-Hant", "ZH-hant-TW"] {
            assert_eq!(
                language_from_tag(tag),
                Language::TraditionalChinese,
                "{tag}"
            );
        }
    }

    #[test]
    fn windows_display_language_preserves_chinese_script() {
        for langid in [0x0404, 0x0c04, 0x1404, 0x7c04] {
            assert_eq!(
                language_from_windows_langid(langid),
                Language::TraditionalChinese
            );
        }
        for langid in [0x0004, 0x0804, 0x1004, 0x7804] {
            assert_eq!(
                language_from_windows_langid(langid),
                Language::SimplifiedChinese
            );
        }
        assert_eq!(language_from_windows_langid(0x0409), Language::English);
        assert_eq!(language_from_windows_langid(0x0411), Language::Japanese);
        assert_eq!(language_from_windows_langid(0x0412), Language::Korean);
        assert_eq!(language_from_windows_langid(0x0012), Language::Korean);
    }

    #[test]
    fn language_selection_indices_and_display_language_tags() {
        for language in Language::ALL.iter().copied() {
            assert_eq!(Language::from_index(language.index()), language);
        }
        assert_eq!(Language::from_index(usize::MAX), Language::Auto);
        assert_eq!(Language::labels().len(), Language::ALL.len());
        for (tag, expected) in [
            ("pt-BR", Language::BrazilianPortuguese),
            ("pt_PT.UTF-8", Language::BrazilianPortuguese),
            ("ES-mx", Language::Spanish),
            ("zh_CN.UTF-8", Language::SimplifiedChinese),
            ("zh-Hans", Language::SimplifiedChinese),
            ("zh-Hans-HK", Language::SimplifiedChinese),
            ("zh-Hant-CN", Language::TraditionalChinese),
            ("zh-TW", Language::TraditionalChinese),
            ("zh_HK.UTF-8", Language::TraditionalChinese),
            ("zh-MO", Language::TraditionalChinese),
            ("zh-Hant", Language::TraditionalChinese),
            ("ZH-hant-TW", Language::TraditionalChinese),
            ("ru_RU", Language::Russian),
            ("ja-JP", Language::Japanese),
            ("ja_JP.UTF-8", Language::Japanese),
            ("de-DE", Language::German),
            ("de_AT.UTF-8", Language::German),
            ("fr-FR", Language::French),
            ("fr_CA.UTF-8", Language::French),
            ("ko-KR", Language::Korean),
            ("ko_KR.UTF-8", Language::Korean),
            ("KO", Language::Korean),
            ("ko-KP", Language::Korean),
            ("it-IT", Language::English),
            ("C", Language::English),
            ("", Language::English),
        ] {
            assert_eq!(language_from_tag(tag), expected, "{tag}");
        }
    }

    #[test]
    fn new_locales_resolve_static_labels_and_window_titles() {
        for (language, label, title) in [
            (
                Language::BrazilianPortuguese,
                "Configurações",
                "Configurações do Codex Minibar",
            ),
            (
                Language::Spanish,
                "Configuración",
                "Configuración de Codex Minibar",
            ),
            (Language::SimplifiedChinese, "设置", "Codex Minibar 设置"),
            (Language::TraditionalChinese, "設定", "Codex Minibar 設定"),
            (Language::Japanese, "設定", "Codex Minibar の設定"),
            (Language::Korean, "설정", "Codex Minibar 설정"),
            (
                Language::German,
                "Einstellungen",
                "Codex Minibar – Einstellungen",
            ),
            (
                Language::French,
                "Paramètres",
                "Paramètres de Codex Minibar",
            ),
        ] {
            assert_eq!(tr_in(language, "settings"), label);
            assert_eq!(tr_in(language, "codex-minibar-settings"), title);
            assert_eq!(tr_in(language, "unknown-key"), "unknown-key");
        }
        assert_eq!(english("settings"), "Settings");
    }

    #[test]
    fn new_locales_pluralize_numeric_string_parameters_and_preserve_account_data() {
        for (language, one, two, deleted) in [
            (
                Language::Korean,
                "API 키 1개",
                "API 키 2개",
                "Settings 삭제됨.",
            ),
            (
                Language::BrazilianPortuguese,
                "1 chave de API",
                "2 chaves de API",
                "Settings excluído.",
            ),
            (
                Language::Spanish,
                "1 clave de API",
                "2 claves de API",
                "Se eliminó Settings.",
            ),
            (
                Language::SimplifiedChinese,
                "1 个 API 密钥",
                "2 个 API 密钥",
                "已删除 Settings。",
            ),
            (
                Language::TraditionalChinese,
                "1 個 API 金鑰",
                "2 個 API 金鑰",
                "已刪除 Settings。",
            ),
            (
                Language::Japanese,
                "1 個の API キー",
                "2 個の API キー",
                "Settings を削除しました。",
            ),
            (
                Language::German,
                "1 API-Schlüssel",
                "2 API-Schlüssel",
                "Settings gelöscht.",
            ),
            (
                Language::French,
                "1 clé API",
                "2 clés API",
                "Settings supprimé.",
            ),
        ] {
            assert_eq!(
                format_in(language, "api-key-count", &[("v0", "1".into())]),
                one
            );
            assert_eq!(
                format_in(language, "api-key-count", &[("v0", "2".into())]),
                two
            );
            assert_eq!(
                format_in(language, "name-deleted", &[("name", "Settings".into())]),
                deleted
            );
        }
        for (language, zero) in [
            (Language::BrazilianPortuguese, "0 solicitação"),
            (Language::Spanish, "0 solicitudes"),
            (Language::SimplifiedChinese, "0 次请求"),
            (Language::TraditionalChinese, "0 次請求"),
            (Language::Japanese, "0 件のリクエスト"),
            (Language::German, "0 Anfragen"),
            (Language::French, "0 requête"),
            (Language::Korean, "요청 0건"),
        ] {
            assert_eq!(format_in(language, "requests", &[("v0", "0".into())]), zero);
        }
    }

    #[test]
    fn textual_dates_follow_locale_order_and_month_labels() {
        let date = chrono::NaiveDate::from_ymd_opt(2026, 10, 8).unwrap();
        for (language, expected) in [
            (Language::English, "Oct 8, 2026"),
            (Language::Russian, "8 окт., 2026"),
            (Language::BrazilianPortuguese, "8 de out de 2026"),
            (Language::Spanish, "8 de oct de 2026"),
            (Language::SimplifiedChinese, "2026年10月8日"),
            (Language::TraditionalChinese, "2026年10月8日"),
            (Language::Japanese, "2026年10月8日"),
            (Language::German, "8. Okt. 2026"),
            (Language::French, "8 oct. 2026"),
            (Language::Korean, "2026년 10월 8일"),
        ] {
            assert_eq!(date_with_year_in(language, date), expected);
        }
    }

    #[test]
    fn japanese_german_and_french_counts_follow_their_plural_rules() {
        for (number, german, french) in [
            (0, "0 Anfragen", "0 requête"),
            (1, "1 Anfrage", "1 requête"),
            (2, "2 Anfragen", "2 requêtes"),
            (1_000_000, "1000000 Anfragen", "1000000 requêtes"),
        ] {
            let values = [("v0", number.to_string())];
            assert_eq!(format_in(Language::German, "requests", &values), german);
            assert_eq!(format_in(Language::French, "requests", &values), french);
            assert_eq!(
                format_in(Language::Japanese, "requests", &values),
                format!("{number} 件のリクエスト")
            );
        }
        for (number, suffix) in [(0, "jour"), (1, "jour"), (2, "jours"), (1_000_000, "jours")] {
            assert_eq!(
                format_in(
                    Language::French,
                    "name-login-expires-in-days-left",
                    &[
                        ("name", "仕事 / Work".into()),
                        ("days_left", number.to_string())
                    ],
                ),
                format!("La connexion de 仕事 / Work expire dans {number} {suffix}")
            );
        }
    }

    #[test]
    fn japanese_dates_use_numeric_months_throughout_the_year() {
        for month in 1..=12 {
            let date = chrono::NaiveDate::from_ymd_opt(2026, month, 8).unwrap();
            assert_eq!(
                date_with_year_in(Language::Japanese, date),
                format!("2026年{month}月8日")
            );
        }
    }

    #[test]
    fn korean_dates_and_counts_preserve_parameters() {
        for month in 1..=12 {
            let date = chrono::NaiveDate::from_ymd_opt(2026, month, 8).unwrap();
            assert_eq!(
                date_with_year_in(Language::Korean, date),
                format!("2026년 {month}월 8일")
            );
        }
        for number in [0, 1, 2, 5, 21, 1_000_000] {
            assert_eq!(
                format_in(Language::Korean, "requests", &[("v0", number.to_string())]),
                format!("요청 {number}건")
            );
            assert_eq!(
                format_in(
                    Language::Korean,
                    "name-login-expires-in-days-left",
                    &[
                        ("name", "Work / 작업".into()),
                        ("days_left", number.to_string())
                    ]
                ),
                format!("Work / 작업 로그인은 {number}일 후 만료됩니다")
            );
        }
        assert_eq!(Language::labels()[Language::Korean.index()], "한국어");
        assert!(
            toml::to_string(&crate::settings::Settings {
                language: Language::Korean,
                ..Default::default()
            })
            .unwrap()
            .contains("language = \"korean\"")
        );
    }

    #[test]
    fn every_locale_directory_has_the_complete_english_key_set() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
        let english = catalog_parameters(EN);
        let expected = english.keys().collect::<BTreeSet<_>>();
        let mut count = 0;
        for entry in std::fs::read_dir(root).unwrap() {
            let entry = entry.unwrap();
            if !entry.file_type().unwrap().is_dir() {
                continue;
            }
            let path = entry.path().join("app.ftl");
            let source = std::fs::read_to_string(&path).unwrap();
            let messages = catalog_parameters(&source);
            assert_eq!(
                messages.keys().collect::<BTreeSet<_>>(),
                expected,
                "{}",
                path.display()
            );
            count += 1;
        }
        assert!(count > LOCALES.len(), "include English and the template");
    }

    #[test]
    fn lazy_catalogs_initialize_only_requested_locales_and_english_fallback() {
        let resources = Resources::new();
        let catalogs = Catalogs::new(&resources);
        assert_eq!(
            resources
                .parsed
                .iter()
                .filter(|r| r.get().is_some())
                .count(),
            0
        );
        assert_eq!(
            catalogs
                .bundles
                .iter()
                .filter(|b| b.get().is_some())
                .count(),
            0
        );

        let mut args = FluentArgs::new();
        args.set("v0", 5_u64);
        assert_eq!(
            catalogs
                .resolve(Language::Russian, "requests", Some(&args))
                .as_deref(),
            Some("5 запросов")
        );
        let ru = locale_index(Language::Russian);
        assert!(resources.parsed[ru].get().is_some());
        assert!(resources.parsed[ENGLISH].get().is_none());
        assert!(catalogs.bundles[ru].get().is_some());
        assert!(catalogs.bundles[ENGLISH].get().is_none());
        assert_eq!(
            resources
                .parsed
                .iter()
                .filter(|r| r.get().is_some())
                .count(),
            1
        );
        assert_eq!(
            catalogs
                .bundles
                .iter()
                .filter(|b| b.get().is_some())
                .count(),
            1
        );

        let mut days = FluentArgs::new();
        days.set("days", "3");
        assert_eq!(
            catalogs
                .resolve(Language::German, "days-d", Some(&days))
                .as_deref(),
            Some("3 T")
        );
        let de = locale_index(Language::German);
        assert!(resources.parsed[de].get().is_some());
        assert!(resources.parsed[ENGLISH].get().is_none());
        assert!(catalogs.bundles[de].get().is_some());
        assert!(catalogs.bundles[ENGLISH].get().is_none());
        assert_eq!(
            resources
                .parsed
                .iter()
                .filter(|r| r.get().is_some())
                .count(),
            2
        );
        assert_eq!(
            catalogs
                .bundles
                .iter()
                .filter(|b| b.get().is_some())
                .count(),
            2
        );

        // Missing translation in a non-English locale loads only that locale plus English fallback.
        let mut sources = ["ok = OK\n"; LOCALES.len()];
        sources[ENGLISH] = "only-en = English fallback\n";
        sources[locale_index(Language::Turkish)] = "other = Diğer\n";
        let fallback_resources = Resources::from_sources(sources);
        let fallback_catalogs = Catalogs::new(&fallback_resources);
        assert_eq!(
            fallback_catalogs
                .resolve(Language::Turkish, "only-en", None)
                .as_deref(),
            Some("English fallback")
        );
        assert!(
            fallback_resources.parsed[locale_index(Language::Turkish)]
                .get()
                .is_some()
        );
        assert!(fallback_resources.parsed[ENGLISH].get().is_some());
        assert!(
            fallback_catalogs.bundles[locale_index(Language::Turkish)]
                .get()
                .is_some()
        );
        assert!(fallback_catalogs.bundles[ENGLISH].get().is_some());
        assert_eq!(
            fallback_resources
                .parsed
                .iter()
                .filter(|r| r.get().is_some())
                .count(),
            2
        );
        assert_eq!(
            fallback_catalogs
                .bundles
                .iter()
                .filter(|b| b.get().is_some())
                .count(),
            2
        );
    }

    #[test]
    fn lazy_catalogs_format_concurrently_across_worker_threads() {
        let resources = std::sync::Arc::new(Resources::new());
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|thread| {
                let resources = resources.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    let catalogs = Catalogs::new(&resources);
                    barrier.wait();
                    let mut args = FluentArgs::new();
                    args.set("v0", 2_u64);
                    if thread % 2 == 0 {
                        assert_eq!(
                            catalogs
                                .resolve(Language::Russian, "api-key-count", Some(&args))
                                .as_deref(),
                            Some("2 API-ключа")
                        );
                    } else {
                        assert_eq!(
                            catalogs
                                .resolve(Language::German, "requests", Some(&args))
                                .as_deref(),
                            Some("2 Anfragen")
                        );
                    }
                    assert_eq!(
                        catalogs
                            .bundles
                            .iter()
                            .filter(|b| b.get().is_some())
                            .count(),
                        1
                    );
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        assert!(
            resources.parsed[locale_index(Language::Russian)]
                .get()
                .is_some()
        );
        assert!(
            resources.parsed[locale_index(Language::German)]
                .get()
                .is_some()
        );
        assert!(resources.parsed[ENGLISH].get().is_none());
        assert_eq!(
            resources
                .parsed
                .iter()
                .filter(|r| r.get().is_some())
                .count(),
            2
        );
    }

    #[test]
    fn localize_error_translates_known_lines_across_languages_and_preserves_unknown() {
        let timeout_en = english("the-request-timed-out-try-refreshing-again");
        let auth_en = english("authentication-failed-sign-in-again-or-update-the-provider-key");
        let combined = format!("{timeout_en}\nAccount: Work / API\n{auth_en}");

        assert_eq!(localize_error_in(ENGLISH, &combined), combined);

        for language in [Language::Russian, Language::German, Language::Turkish] {
            let index = locale_index(language);
            let expected = format!(
                "{}\nAccount: Work / API\n{}",
                tr_in(language, "the-request-timed-out-try-refreshing-again"),
                tr_in(
                    language,
                    "authentication-failed-sign-in-again-or-update-the-provider-key"
                )
            );
            assert_eq!(localize_error_in(index, &combined), expected);
        }

        // Unknown lines stay untouched in every language.
        assert_eq!(
            localize_error_in(locale_index(Language::Russian), "HTTP 502 Bad Gateway"),
            "HTTP 502 Bad Gateway"
        );
        assert_eq!(localize_error_in(locale_index(Language::Russian), ""), "");
    }

    #[test]
    fn pseudo_locale_transforms_only_english_bundle_for_static_and_formatted_messages() {
        let en_res =
            FluentResource::try_new("title = Settings\nexp = Expires in { $time }\n".to_owned())
                .unwrap();
        let ru_res = FluentResource::try_new("title = Настройки\n".to_owned()).unwrap();
        let en = bundle_with_pseudo("en", &en_res, true);
        let ru = bundle_with_pseudo("ru", &ru_res, true);

        assert_eq!(
            Catalogs::resolve_in(&en, "title", None).as_deref(),
            Some("Séttíñgsẋẋẋẋ")
        );
        let mut args = FluentArgs::new();
        args.set("time", "6 d 23 h");
        assert_eq!(
            Catalogs::resolve_in(&en, "exp", Some(&args)).as_deref(),
            Some("Éxpírés íñẋẋẋẋ 6 d 23 h")
        );
        // Non-English catalogs must ignore pseudo-localization even when enabled.
        assert_eq!(
            Catalogs::resolve_in(&ru, "title", None).as_deref(),
            Some("Настройки")
        );
    }

    #[test]
    fn language_lookup_switches_cleanly_between_locales() {
        for (language, settings_label, five_requests) in [
            (Language::English, "Settings", "5 requests"),
            (Language::Russian, "Настройки", "5 запросов"),
            (Language::German, "Einstellungen", "5 Anfragen"),
            (Language::Turkish, "Ayarlar", "5 istek"),
            (Language::English, "Settings", "5 requests"),
        ] {
            assert_eq!(tr_in(language, "settings"), settings_label);
            assert_eq!(
                format_in(language, "requests", &[("v0", "5".into())]),
                five_requests
            );
        }
    }
}
