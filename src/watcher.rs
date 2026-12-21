//! Single owner of process detection, telemetry and reversible systemd changes.
//! Snapshot readers never wait for /proc, the driver, disk writes or systemd.
#[path = "watcher/access.rs"]
pub(crate) mod access;
#[path = "watcher/applications.rs"]
mod applications;
#[path = "watcher/candidates.rs"]
pub(crate) mod candidates;
#[path = "watcher/detection.rs"]
pub(crate) mod detection;
#[path = "watcher/lutris.rs"]
pub(crate) mod lutris;
#[path = "watcher/nvml.rs"]
mod nvml;
#[path = "watcher/prepare.rs"]
pub(crate) mod prepare;
#[path = "watcher/protection.rs"]
pub(crate) mod protection;
#[path = "watcher/protocol.rs"]
mod protocol;
#[path = "watcher/services.rs"]
mod services;
#[path = "watcher/sessions.rs"]
pub(crate) mod sessions;
#[path = "watcher/steam.rs"]
pub(crate) mod steam;
#[path = "watcher/suggestions.rs"]
pub(crate) mod suggestions;
#[path = "watcher/unit_policy.rs"]
mod unit_policy;

use nvml::Nvml;
pub use prepare::LaunchTarget;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
pub(crate) use services::valid_unit;
use services::{Managed, Unit};
use sessions::{Episodes, Outcome};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 5 (0.5.3): every preset has a suggestion profile.
/// 4 (0.5.2): every preset owns its rules and threshold; exceptions are global.
/// 3 (0.3.2–0.5.1): built-in presets shared one rule list.
pub const SETTINGS_VERSION: u32 = 6;
/// Background suggestion threshold of a preset without user changes.
pub(crate) const DEFAULT_THRESHOLD_MIB: u64 = 512;
pub(crate) const BUILTIN_PRESETS: [&str; 5] = [
    "autoGaming",
    "autoProductive",
    "autoUniversal",
    "autoStreaming",
    "manual",
];

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    #[serde(default)]
    pub(crate) version: u32,
    pub(crate) enabled: bool,
    pub(crate) preset: String,
    pub(crate) interval_seconds: u64,
    pub(crate) alert_below_mib: u64,
    #[serde(default = "default_on")]
    pub(crate) auto_detect_steam: bool,
    #[serde(default)]
    pub(crate) apply_preset_to_steam_games: bool,
    #[serde(default = "default_on")]
    pub(crate) auto_detect_lutris: bool,
    #[serde(default)]
    pub(crate) apply_preset_to_lutris_games: bool,
    /// Recognized game and production processes outside Steam and Lutris.
    #[serde(default)]
    pub(crate) apply_preset_to_processes: bool,
    #[serde(default = "default_on")]
    pub(crate) suggestions_enabled: bool,
    #[serde(default)]
    pub(crate) suggestion_level: SuggestionLevel,
    /// Schema 3 rules shared by all built-in presets. Read for migration,
    /// never written: each preset now owns its rules.
    #[serde(default, rename = "appRules", skip_serializing)]
    legacy_app_rules: Vec<AppRule>,
    #[serde(default, rename = "serviceRules", skip_serializing)]
    legacy_service_rules: Vec<ServiceRule>,
    /// User changes to the built-in presets, keyed by preset id. A missing
    /// entry means the preset's defaults; the defaults themselves are code.
    #[serde(default)]
    pub(crate) builtin_presets: BTreeMap<String, PresetRules>,
    /// User additions to the protected list (executable or unit names).
    /// Safety setting: applies in every preset.
    #[serde(default)]
    pub(crate) exceptions: Vec<String>,
    /// Candidate keys the user excluded from suggestions.
    #[serde(default)]
    pub(crate) excluded: Vec<String>,
    #[serde(default)]
    pub(crate) custom_presets: Vec<CustomPreset>,
    #[serde(default = "default_prepare_timeout")]
    pub(crate) prepare_timeout_seconds: u64,
    /// Lets Lutris or Steam pre-launch commands request a prepared start
    /// through the local socket. Off until the user turns it on.
    #[serde(default)]
    pub(crate) launcher_integration: bool,
    /// 0.2.0 service rules. Read once for migration, never written.
    #[serde(default, skip_serializing)]
    rules: Option<LegacyRules>,
    pub(crate) profiles: Vec<Profile>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyRules {
    plasmazones: String,
    sunshine: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) executable: String,
    pub(crate) enabled: bool,
    #[serde(default, skip_serializing_if = "Matcher::is_executable")]
    pub(crate) matcher: Matcher,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Matcher {
    #[default]
    Executable,
    Lutris,
}

impl Matcher {
    fn is_executable(&self) -> bool {
        *self == Self::Executable
    }
}

#[derive(Default, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SuggestionLevel {
    Aggressive,
    #[default]
    Normal,
    Relaxed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Action {
    Keep,
    Notify,
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ServiceAction {
    Keep,
    Notify,
    StopRestore,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Scope {
    #[default]
    User,
    System,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct AppRule {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) executable_path: String,
    pub(crate) action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ServiceRule {
    pub(crate) unit: String,
    pub(crate) scope: Scope,
    pub(crate) action: ServiceAction,
}

/// Which background work a preset proposes to close or stop. One built-in
/// profile per built-in preset; a profile never acts, it only filters
/// suggestions that the user may turn into rules.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SuggestionProfile {
    AutoGaming,
    AutoProductive,
    AutoUniversal,
    AutoStreaming,
    #[default]
    Manual,
}

impl SuggestionProfile {
    pub(crate) const ALL: [Self; 5] = [
        Self::AutoGaming,
        Self::AutoProductive,
        Self::AutoUniversal,
        Self::AutoStreaming,
        Self::Manual,
    ];

    /// Id of the built-in preset this profile belongs to.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::AutoGaming => "autoGaming",
            Self::AutoProductive => "autoProductive",
            Self::AutoUniversal => "autoUniversal",
            Self::AutoStreaming => "autoStreaming",
            Self::Manual => "manual",
        }
    }

    /// The 1:1 profile of a built-in preset.
    pub(crate) fn for_builtin(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }

    /// Roles (see `candidates::role`) this profile keeps running. They are
    /// shown, but never proposed for closing or stopping.
    /// - Auto Gaming: keeps nothing beyond the built-in protection.
    /// - Auto Productive: GPU work apps and editors.
    /// - Auto Universal: GPU work apps, editors and browsers.
    /// - Auto Streaming: streaming tools and communication (chat, music).
    /// - Manual: everything except browsers and unrecognised GPU programs.
    pub(crate) fn keeps(self, role: &str) -> bool {
        match self {
            Self::AutoGaming => false,
            Self::AutoProductive => matches!(role, "productive" | "editor"),
            Self::AutoUniversal => matches!(role, "productive" | "editor" | "browser"),
            Self::AutoStreaming => matches!(role, "streaming" | "communication"),
            Self::Manual => matches!(
                role,
                "productive" | "editor" | "communication" | "streaming"
            ),
        }
    }
}

/// Everything that defines what one preset optimises. Each preset, built-in
/// or custom, owns its own copy; nothing here is shared between presets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PresetRules {
    /// Minimum VRAM for a background suggestion. 0 shows every process.
    /// Schema 3 used 0 for "follow the global sensitivity".
    #[serde(default)]
    pub(crate) threshold_mib: u64,
    #[serde(default)]
    pub(crate) app_rules: Vec<AppRule>,
    #[serde(default)]
    pub(crate) service_rules: Vec<ServiceRule>,
    /// Chosen profile of Manual and custom presets. Built-in presets other
    /// than Manual are locked to their own profile and store nothing here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) suggestion_profile: Option<SuggestionProfile>,
    /// Whether this preset shows suggestions: priority apps and background
    /// actions alike. Suggestions never act on their own.
    #[serde(default = "show_suggestions")]
    pub(crate) suggestions: bool,
    /// Minimum VRAM of an app suggested for the priority list. Steam and
    /// Lutris entries are suggested regardless.
    #[serde(default = "priority_threshold")]
    pub(crate) priority_threshold_mib: u64,
}

fn show_suggestions() -> bool {
    true
}

fn priority_threshold() -> u64 {
    DEFAULT_THRESHOLD_MIB
}

/// Defaults of every built-in preset: no rules, the normal threshold and
/// the preset's own suggestion profile.
pub(crate) static DEFAULT_RULES: PresetRules = PresetRules {
    threshold_mib: DEFAULT_THRESHOLD_MIB,
    app_rules: Vec::new(),
    service_rules: Vec::new(),
    suggestion_profile: None,
    suggestions: true,
    priority_threshold_mib: DEFAULT_THRESHOLD_MIB,
};

impl Default for PresetRules {
    fn default() -> Self {
        DEFAULT_RULES.clone()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CustomPreset {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) base: String,
    pub(crate) games: bool,
    pub(crate) productive: bool,
    pub(crate) protect_streaming: bool,
    #[serde(flatten)]
    pub(crate) rules: PresetRules,
    /// Schema 3 per-clone exceptions. Merged into the global list once.
    #[serde(default, skip_serializing)]
    pub(crate) exceptions: Vec<String>,
}

/// What the selected preset treats as VIP and how it judges background work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Spec {
    pub(crate) games: bool,
    pub(crate) productive: bool,
    pub(crate) streaming: bool,
    pub(crate) manual: bool,
}

pub(crate) fn builtin(id: &str) -> Option<Spec> {
    let (games, productive, streaming, manual) = match id {
        "autoGaming" => (true, false, false, false),
        "autoProductive" => (false, true, false, false),
        "autoUniversal" => (true, true, false, false),
        "autoStreaming" => (true, false, true, false),
        "manual" => (true, true, false, true),
        _ => return None,
    };
    Some(Spec {
        games,
        productive,
        streaming,
        manual,
    })
}

pub(crate) struct Effective<'a> {
    pub spec: Spec,
    pub profile: SuggestionProfile,
    pub threshold_mib: u64,
    app_rules: &'a [AppRule],
    service_rules: &'a [ServiceRule],
    pub exceptions: &'a [String],
}

impl Effective<'_> {
    pub fn excepted(&self, name: &str) -> bool {
        let name = name.trim_end_matches(".service");
        self.exceptions
            .iter()
            .any(|item| item.trim_end_matches(".service").eq_ignore_ascii_case(name))
    }
}

fn default_on() -> bool {
    true
}

fn default_prepare_timeout() -> u64 {
    20
}

fn level_mib(level: SuggestionLevel) -> u64 {
    match level {
        SuggestionLevel::Aggressive => 128,
        SuggestionLevel::Normal => 512,
        SuggestionLevel::Relaxed => 1024,
    }
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            enabled: true,
            preset: "manual".into(),
            interval_seconds: 3,
            alert_below_mib: 1024,
            auto_detect_steam: default_on(),
            apply_preset_to_steam_games: false,
            auto_detect_lutris: true,
            apply_preset_to_lutris_games: false,
            apply_preset_to_processes: false,
            suggestions_enabled: true,
            suggestion_level: SuggestionLevel::Normal,
            legacy_app_rules: Vec::new(),
            legacy_service_rules: Vec::new(),
            builtin_presets: BTreeMap::new(),
            exceptions: Vec::new(),
            excluded: Vec::new(),
            custom_presets: Vec::new(),
            prepare_timeout_seconds: default_prepare_timeout(),
            launcher_integration: false,
            rules: None,
            profiles: Vec::new(),
        }
    }
}

fn valid(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.trim() == s && !s.chars().any(char::is_control)
}

fn valid_match(s: &str, matcher: Matcher) -> bool {
    valid(s, 255)
        && (matcher == Matcher::Lutris
            || (!s.contains(['/', '\\', '*', '?']) && !matches!(s, "." | "..")))
}

fn legacy_action(rule: &str) -> ServiceAction {
    match rule {
        "notify" => ServiceAction::Notify,
        "stopRestore" => ServiceAction::StopRestore,
        _ => ServiceAction::Keep,
    }
}

fn validate_rules(rules: &PresetRules) -> Result<(), String> {
    let PresetRules {
        threshold_mib,
        app_rules,
        service_rules,
        suggestion_profile: _,
        suggestions: _,
        priority_threshold_mib,
    } = rules;
    if app_rules.len() > 128 || service_rules.len() > 64 {
        return Err("Możesz zapisać maksymalnie 128 profili i 128 reguł aplikacji.".into());
    }
    if *threshold_mib > 65_536 || *priority_threshold_mib > 65_536 {
        return Err("Nieprawidłowy interwał lub próg pamięci.".into());
    }
    let mut ids = HashSet::new();
    let mut paths = HashSet::new();
    for rule in app_rules {
        if !valid(&rule.id, 128)
            || !ids.insert(&rule.id)
            || !valid(&rule.name, 255)
            || !paths.insert(&rule.executable_path)
            || !applications::valid_path(&rule.executable_path)
            || (rule.action == Action::Close && applications::protected_path(&rule.executable_path))
        {
            return Err("Sprawdź regułę aplikacji i pełną ścieżkę do jej pliku. Procesy systemowe są chronione.".into());
        }
    }
    let mut units = HashSet::new();
    for rule in service_rules {
        if !services::valid_unit(&rule.unit)
            || !units.insert((rule.scope, &rule.unit))
            || (rule.action == ServiceAction::StopRestore && protection::critical_unit(&rule.unit))
        {
            return Err(
                "Sprawdź regułę usługi. Usług systemowych i sesji nie można zatrzymać.".into(),
            );
        }
    }
    Ok(())
}

impl Settings {
    fn legacy_0_2_0(&self) -> bool {
        self.rules.is_some()
            || matches!(
                self.preset.as_str(),
                "monitor" | "local" | "stream" | "custom"
            )
    }

    /// Name of the backup kept when `migrate` rewrites this file at startup.
    fn backup_name(&self) -> &'static str {
        if self.legacy_0_2_0() || self.version < 3 {
            "settings-0.2.0.json"
        } else if self.version == 3 {
            "settings-0.5.1.json"
        } else if self.version == 4 {
            "settings-0.5.2.json"
        } else {
            "settings-0.5.5.json"
        }
    }

    /// Bring 0.2.0 and schema 3 data to the current schema. Never enables a
    /// new automatic action and keeps what every preset did before.
    fn migrate(&mut self) -> bool {
        let legacy = self.legacy_0_2_0();
        let shared = |s: &Self| !s.legacy_app_rules.is_empty() || !s.legacy_service_rules.is_empty();
        if !legacy && !shared(self) && self.version >= SETTINGS_VERSION {
            return false;
        }
        let from = self.version;
        if legacy {
            self.migrate_0_2_0();
        }
        // 0.2.0 service rules land in the shared list first.
        let shared = shared(self);
        let level = level_mib(self.suggestion_level);
        if from < 4 {
            // Schema 3: a clone with threshold 0 followed the global
            // sensitivity, and each clone had its own exceptions. Exceptions
            // only ever protect, so the union never adds an action.
            for preset in &mut self.custom_presets {
                if preset.rules.threshold_mib == 0 {
                    preset.rules.threshold_mib = level;
                }
                for item in std::mem::take(&mut preset.exceptions) {
                    if !self.exceptions.iter().any(|known| same_name(known, &item)) {
                        self.exceptions.push(item);
                    }
                }
            }
            self.exceptions.truncate(512);
        }
        if from < 4 || shared {
            // The one schema 3 list applied to every built-in preset. Each now
            // gets its own deep copy, so the active preset behaves as before.
            let app_rules = std::mem::take(&mut self.legacy_app_rules);
            let service_rules = std::mem::take(&mut self.legacy_service_rules);
            let threshold = if from < 4 { level } else { DEFAULT_THRESHOLD_MIB };
            for id in BUILTIN_PRESETS {
                let entry = self
                    .builtin_presets
                    .entry(id.into())
                    .or_insert_with(|| PresetRules {
                        threshold_mib: threshold,
                        ..PresetRules::default()
                    });
                entry.app_rules.clone_from(&app_rules);
                entry.service_rules.clone_from(&service_rules);
            }
        }
        if from < 5 {
            // Schema 4 had no profiles. A copy gets the profile of the preset
            // it was based on; Manual keeps its default. Suggestions never
            // act, so no automatic action changes.
            for preset in &mut self.custom_presets {
                if preset.rules.suggestion_profile.is_none() {
                    preset.rules.suggestion_profile = Some(
                        SuggestionProfile::for_builtin(&preset.base).unwrap_or_default(),
                    );
                }
            }
        }
        if from < 6 {
            // Schema 5 had one global switch and sensitivity for priority
            // suggestions. Every preset gets the old values, so nothing
            // changes until the user edits a preset.
            let shown = self.suggestions_enabled;
            let minimum = level_mib(self.suggestion_level);
            if shown != DEFAULT_RULES.suggestions || minimum != DEFAULT_RULES.priority_threshold_mib {
                for id in BUILTIN_PRESETS {
                    let entry = self.builtin_presets.entry(id.into()).or_default();
                    entry.suggestions = shown;
                    entry.priority_threshold_mib = minimum;
                }
            }
            for preset in &mut self.custom_presets {
                preset.rules.suggestions = shown;
                preset.rules.priority_threshold_mib = minimum;
            }
        }
        self.version = SETTINGS_VERSION;
        true
    }

    /// Translate 0.2.0 presets and fixed service rules into schema 3.
    /// VIP source switches and app rules keep their values.
    fn migrate_0_2_0(&mut self) {
        let rules = self.rules.take();
        let mut mapped = Vec::new();
        if let Some(rules) = &rules {
            let plasmazones = legacy_action(&rules.plasmazones);
            let sunshine = legacy_action(&rules.sunshine);
            if plasmazones != ServiceAction::Keep {
                mapped.push(ServiceRule {
                    unit: "plasmazones.service".into(),
                    scope: Scope::User,
                    action: plasmazones,
                });
            }
            // 0.2.0 never stopped Sunshine in the streaming preset.
            if sunshine != ServiceAction::Keep && self.preset != "stream" {
                mapped.push(ServiceRule {
                    unit: "sunshine-prelogin.service".into(),
                    scope: Scope::System,
                    action: sunshine,
                });
            }
        }
        match self.preset.as_str() {
            "monitor" => self.preset = "manual".into(),
            "local" => self.preset = "autoGaming".into(),
            "stream" => self.preset = "autoStreaming".into(),
            "custom" => {
                let id = "legacy-0-2".to_string();
                self.custom_presets.retain(|preset| preset.id != id);
                self.custom_presets.push(CustomPreset {
                    id: id.clone(),
                    name: "Własny 0.2.0".into(),
                    base: "autoGaming".into(),
                    games: true,
                    productive: false,
                    protect_streaming: false,
                    rules: PresetRules {
                        threshold_mib: 0,
                        app_rules: std::mem::take(&mut self.legacy_app_rules),
                        service_rules: std::mem::take(&mut mapped),
                        ..PresetRules::default()
                    },
                    exceptions: Vec::new(),
                });
                self.preset = format!("custom:{id}");
            }
            _ => {}
        }
        for rule in mapped {
            if !self
                .legacy_service_rules
                .iter()
                .any(|existing| existing.unit == rule.unit && existing.scope == rule.scope)
            {
                self.legacy_service_rules.push(rule);
            }
        }
        if self.version < 3 {
            self.version = 3;
        }
    }

    fn custom_of(&self, preset: &str) -> Option<&CustomPreset> {
        let id = preset.strip_prefix("custom:")?;
        self.custom_presets.iter().find(|p| p.id == id)
    }

    fn custom(&self) -> Option<&CustomPreset> {
        self.custom_of(&self.preset)
    }

    /// Rules owned by one preset (`autoGaming`, `custom:<id>`, …).
    pub(crate) fn rules_of(&self, preset: &str) -> Option<&PresetRules> {
        if preset.starts_with("custom:") {
            self.custom_of(preset).map(|p| &p.rules)
        } else if builtin(preset).is_some() {
            Some(self.builtin_presets.get(preset).unwrap_or(&DEFAULT_RULES))
        } else {
            None
        }
    }

    /// Rules of the selected preset.
    pub(crate) fn rules(&self) -> &PresetRules {
        self.rules_of(&self.preset).unwrap_or(&DEFAULT_RULES)
    }

    /// Mutable rules of the selected preset only. A built-in preset gets its
    /// own entry on first change; other presets are never touched.
    pub(crate) fn rules_mut(&mut self) -> &mut PresetRules {
        let id = self.preset.strip_prefix("custom:").map(str::to_owned);
        if let Some(index) = id.and_then(|id| self.custom_presets.iter().position(|p| p.id == id)) {
            return &mut self.custom_presets[index].rules;
        }
        self.builtin_presets.entry(self.preset.clone()).or_default()
    }

    /// Whether a built-in preset still matches its code defaults.
    pub(crate) fn builtin_is_default(&self, preset: &str) -> bool {
        self.builtin_presets
            .get(preset)
            .is_none_or(|rules| *rules == DEFAULT_RULES)
    }

    /// Built-in presets other than Manual always use their own profile.
    pub(crate) fn profile_locked(&self, preset: &str) -> bool {
        preset != "manual" && builtin(preset).is_some()
    }

    /// Suggestion profile of one preset.
    pub(crate) fn profile_of(&self, preset: &str) -> SuggestionProfile {
        if self.profile_locked(preset) {
            return SuggestionProfile::for_builtin(preset).unwrap_or_default();
        }
        let fallback = self
            .custom_of(preset)
            .and_then(|p| SuggestionProfile::for_builtin(&p.base))
            .unwrap_or_default();
        self.rules_of(preset)
            .and_then(|rules| rules.suggestion_profile)
            .unwrap_or(fallback)
    }

    /// Profile of the selected preset.
    pub(crate) fn profile(&self) -> SuggestionProfile {
        self.profile_of(&self.preset)
    }

    /// Changes the selected preset's profile. Refused for locked presets.
    pub(crate) fn set_profile(&mut self, profile: SuggestionProfile) -> bool {
        if self.profile_locked(&self.preset) {
            return false;
        }
        let manual_default = self.preset == "manual" && profile == SuggestionProfile::Manual;
        self.rules_mut().suggestion_profile = (!manual_default).then_some(profile);
        true
    }

    /// Drops the user's changes to one built-in preset.
    pub(crate) fn reset_builtin(&mut self, preset: &str) {
        self.builtin_presets.remove(preset);
    }

    /// New custom preset as a deep copy of `source`, built-in or custom:
    /// class switches, threshold and rules. Selects the copy.
    pub(crate) fn clone_preset(&mut self, source: &str, id: &str, name: &str) -> bool {
        let Some(mut rules) = self.rules_of(source).cloned() else {
            return false;
        };
        rules.suggestion_profile = Some(self.profile_of(source));
        let (base, games, productive, protect_streaming) = match self.custom_of(source) {
            Some(p) => (p.base.clone(), p.games, p.productive, p.protect_streaming),
            None => {
                let Some(spec) = builtin(source) else {
                    return false;
                };
                (source.to_owned(), spec.games, spec.productive, spec.streaming)
            }
        };
        self.custom_presets.push(CustomPreset {
            id: id.into(),
            name: name.into(),
            base,
            games,
            productive,
            protect_streaming,
            rules,
            exceptions: Vec::new(),
        });
        self.preset = format!("custom:{id}");
        true
    }

    pub(crate) fn effective(&self) -> Effective<'_> {
        let rules = self.rules();
        let spec = match self.custom() {
            Some(custom) => Spec {
                games: custom.games,
                productive: custom.productive,
                streaming: custom.protect_streaming,
                manual: builtin(&custom.base).is_some_and(|spec| spec.manual),
            },
            None => builtin(&self.preset).unwrap_or(Spec {
                games: false,
                productive: false,
                streaming: false,
                manual: true,
            }),
        };
        Effective {
            spec,
            profile: self.profile(),
            threshold_mib: rules.threshold_mib,
            app_rules: &rules.app_rules,
            service_rules: &rules.service_rules,
            exceptions: &self.exceptions,
        }
    }

    fn validate(&self) -> Result<(), String> {
        if !(BUILTIN_PRESETS.contains(&self.preset.as_str()) || self.custom().is_some()) {
            return Err("Nieznany tryb lub reguła usługi.".into());
        }
        if !(1..=60).contains(&self.interval_seconds)
            || self.alert_below_mib > 1_048_576
            || !(3..=120).contains(&self.prepare_timeout_seconds)
        {
            return Err("Nieprawidłowy interwał lub próg pamięci.".into());
        }
        if self.profiles.len() > 128 || self.custom_presets.len() > 32 || self.excluded.len() > 512
        {
            return Err("Możesz zapisać maksymalnie 128 profili i 128 reguł aplikacji.".into());
        }
        let mut ids = HashSet::new();
        for p in &self.profiles {
            if !valid(&p.id, 128)
                || !ids.insert(&p.id)
                || !valid(&p.name, 255)
                || !valid_match(&p.executable, p.matcher)
            {
                return Err(
                    "Sprawdź nazwę profilu, nazwę pliku wykonywalnego lub tytuł Lutris.".into(),
                );
            }
        }
        if !self.legacy_app_rules.is_empty() || !self.legacy_service_rules.is_empty() {
            return Err("Nieznany tryb lub reguła usługi.".into());
        }
        for (id, rules) in &self.builtin_presets {
            if builtin(id).is_none()
                || (self.profile_locked(id) && rules.suggestion_profile.is_some())
            {
                return Err("Nieznany tryb lub reguła usługi.".into());
            }
            validate_rules(rules)?;
        }
        ids.clear();
        for preset in &self.custom_presets {
            if !valid(&preset.id, 64)
                || preset.id.contains(':')
                || !ids.insert(&preset.id)
                || !valid(&preset.name, 64)
                || builtin(&preset.base).is_none()
                || !preset.exceptions.is_empty()
            {
                return Err("Sprawdź nazwę i bazę własnego presetu.".into());
            }
            validate_rules(&preset.rules)?;
        }
        if self.exceptions.len() > 512 || self.exceptions.iter().any(|item| !valid(item, 255)) {
            return Err("Sprawdź listę wyjątków.".into());
        }
        if self.excluded.iter().any(|item| !valid(item, 4200)) {
            return Err("Sprawdź listę wykluczeń.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Gpu {
    pub(crate) name: String,
    pub(crate) total_mib: u64,
    pub(crate) used_mib: u64,
    pub(crate) free_mib: u64,
    pub(crate) reserved_mib: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Process {
    pub(crate) pid: u32,
    pub(crate) name: String,
    pub(crate) used_mib: u64,
    pub(crate) kind: String,
    pub(crate) status: &'static str,
    pub(crate) executable_path: Option<String>,
    pub(crate) may_close: bool,
    pub(crate) unit: Option<String>,
}

impl Process {
    fn stopped(previous: Option<&Self>, pid: u32, name: &str, path: Option<String>) -> Self {
        Self {
            pid: previous.map_or(pid, |p| p.pid),
            name: previous.map_or_else(|| name.into(), |p| p.name.clone()),
            kind: previous.map_or_else(String::new, |p| p.kind.clone()),
            used_mib: 0,
            status: "stopped",
            executable_path: previous.and_then(|p| p.executable_path.clone()).or(path),
            may_close: false,
            unit: previous.and_then(|p| p.unit.clone()),
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Service {
    pub(crate) id: String,
    pub(crate) unit: String,
    pub(crate) scope: Scope,
    pub(crate) name: String,
    pub(crate) active: bool,
    pub(crate) available: bool,
    pub(crate) state: String,
    pub(crate) rule: ServiceAction,
    pub(crate) owned: bool,
}

#[derive(Clone, Serialize)]
pub struct Event {
    pub timestamp: u64,
    pub severity: String,
    pub message: String,
    #[serde(rename = "messageEn")]
    pub message_en: String,
}

impl Event {
    fn new(severity: &str, message: impl Into<String>, message_en: impl Into<String>) -> Self {
        Self {
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            severity: severity.into(),
            message: message.into(),
            message_en: message_en.into(),
        }
    }
}

#[derive(Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub(crate) settings: Settings,
    pub(crate) gpu: Option<Gpu>,
    pub(crate) processes: Vec<Process>,
    pub(crate) services: Vec<Service>,
    pub(crate) active_profiles: Vec<String>,
    pub(crate) active_vips: Vec<detection::Vip>,
    pub(crate) recent_sessions: Vec<sessions::SessionRecord>,
    pub(crate) episodes: Vec<sessions::Episode>,
    pub(crate) candidates: Vec<candidates::Candidate>,
    pub(crate) protected: protection::View,
    pub(crate) prepare: Option<prepare::View>,
    pub(crate) launch_targets: prepare::Targets,
    pub(crate) lutris_games: Vec<lutris::Game>,
    pub(crate) suggestions: Vec<suggestions::Suggestion>,
    pub(crate) steam_games: Vec<steam::Game>,
    pub(crate) manual: bool,
    pub(crate) awaiting_permission: Vec<String>,
    pub(crate) events: Vec<Event>,
    pub(crate) error: Option<String>,
}

fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    match File::open(path) {
        Ok(file) => Ok(Some(serde_json::from_reader(file.take(2 * 1024 * 1024))?)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

// Temporary and destination files share a directory, so rename is atomic.
fn atomic_json(path: &Path, data: &impl Serialize) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut file = OpenOptions::new()
        .write(true)
        .truncate(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp)?;
    file.write_all(&serde_json::to_vec_pretty(data)?)?;
    file.sync_all()?;
    fs::rename(tmp, path)?;
    File::open(path.parent().unwrap_or(Path::new(".")))?.sync_all()
}

fn lock_directory(dir: &Path) -> io::Result<File> {
    fs::create_dir_all(dir)?;
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(dir.join("watcher.lock"))?;
    // SAFETY: the live file owns this descriptor until the worker returns.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}

fn basename(name: &str) -> &str {
    name.trim_matches('"')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
}

fn command_names(cmdline: &[u8]) -> impl Iterator<Item = &str> {
    let mut argv = cmdline.split(|&v| v == 0);
    let first = basename(std::str::from_utf8(argv.next().unwrap_or_default()).unwrap_or_default());
    // Wine and Proton can place the actual Windows executable after argv[0].
    // Ignore ordinary programs' document/file arguments and shell text.
    let launcher = matches!(
        first.to_ascii_lowercase().as_str(),
        "wine"
            | "wine64"
            | "wine-preloader"
            | "wine64-preloader"
            | "proton"
            | "umu-run"
            | "pressure-vessel-wrap"
            | "reaper"
    );
    std::iter::once(first).chain(
        argv.take(if launcher { usize::MAX } else { 0 })
            .filter_map(|s| std::str::from_utf8(s).ok())
            .filter(|s| !s.starts_with('-'))
            .map(basename),
    )
}

fn read_proc(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)
        .ok()?
        .take(limit)
        .read_to_end(&mut data)
        .ok()?;
    Some(data)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

type Reply = mpsc::Sender<Result<(), String>>;
enum Request {
    Save(Settings, Reply),
    Manual(bool, Reply),
    Authorize(Vec<String>),
    Prepare(LaunchTarget, Reply),
    PrepareExternal(String, mpsc::Sender<String>),
    CancelPrepare(Reply),
    Visible(bool),
    Shutdown(Reply),
}

pub struct Watcher {
    view: Arc<Mutex<Snapshot>>,
    tx: mpsc::Sender<Request>,
    worker: Mutex<Option<thread::JoinHandle<()>>>,
}

impl Watcher {
    #[allow(dead_code)]
    pub fn new(config_dir: PathBuf) -> Self {
        Self::with_updates(config_dir, true, |_, _| {})
    }

    pub fn with_updates(
        config_dir: PathBuf,
        visible: bool,
        updates: impl Fn(bool, &[Event]) + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut snapshot = Snapshot::default();
        let lock = lock_directory(&config_dir);
        if lock.is_err() {
            snapshot.settings.enabled = false;
            snapshot.error = Some("Katalog konfiguracji jest zajęty lub niedostępny.".into());
        } else {
            let invalid = Event::new(
                "error",
                "Nieprawidłowa konfiguracja. Włączono bezpieczny preset Manual.",
                "Invalid configuration. Using the safe Manual preset.",
            );
            match read_json::<Settings>(&config_dir.join("settings.json")) {
                Ok(None) => {}
                Ok(Some(mut settings)) => {
                    let backup_name = settings.backup_name();
                    let migrated = settings.migrate();
                    if settings.validate().is_ok() {
                        if migrated {
                            let backup = config_dir.join(backup_name);
                            if !backup.exists() {
                                let _ = fs::copy(config_dir.join("settings.json"), backup);
                            }
                            let _ = atomic_json(&config_dir.join("settings.json"), &settings);
                            snapshot.events.push(match backup_name {
                                "settings-0.2.0.json" => Event::new(
                                    "info",
                                    "Przeniesiono ustawienia z wersji 0.2.0. Automatyczne akcje pozostały bez zmian.",
                                    "Migrated 0.2.0 settings. Automatic actions were left unchanged.",
                                ),
                                "settings-0.5.1.json" => Event::new(
                                    "info",
                                    "Przeniesiono ustawienia z wersji 0.5.1. Każdy preset ma teraz własne reguły i profil sugestii, a dotychczasowe reguły wbudowanych presetów skopiowano do każdego z nich.",
                                    "Migrated 0.5.1 settings. Each preset now has its own rules and suggestion profile; the rules shared by the built-in presets were copied to each of them.",
                                ),
                                _ => Event::new(
                                    "info",
                                    "Przeniesiono ustawienia z wersji 0.5.2. Presety otrzymały domyślne profile sugestii. Reguły pozostały bez zmian.",
                                    "Migrated 0.5.2 settings. Presets received their default suggestion profiles. Rules were left unchanged.",
                                ),
                            });
                        }
                        snapshot.settings = settings;
                    } else {
                        snapshot.events.push(invalid);
                    }
                }
                Err(_) => snapshot.events.push(invalid),
            }
        }
        let view = Arc::new(Mutex::new(snapshot.clone()));
        let shared = view.clone();
        let worker = lock.ok().map(move |lock| {
            thread::spawn(move || {
                let _guard = lock;
                run(config_dir, rx, shared, snapshot, visible, updates);
            })
        });
        Self {
            view,
            tx,
            worker: Mutex::new(worker),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.view.lock().unwrap().clone()
    }

    fn request(&self, build: impl FnOnce(Reply) -> Request) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        let offline = "Moduł monitorowania jest niedostępny.";
        self.tx.send(build(tx)).map_err(|_| offline)?;
        rx.recv().map_err(|_| offline)?
    }

    pub fn save_settings(&self, mut settings: Settings) -> Result<(), String> {
        settings.migrate();
        settings.validate()?;
        // Resolve a selected symlink once, at explicit save time. A later
        // change to its destination must never silently retarget a rule.
        let resolve = |rules: &mut Vec<AppRule>| {
            for rule in rules {
                if let Ok(path) = fs::canonicalize(&rule.executable_path) {
                    rule.executable_path = path.to_str().unwrap_or_default().into();
                }
            }
        };
        for rules in settings.builtin_presets.values_mut() {
            resolve(&mut rules.app_rules);
        }
        for preset in &mut settings.custom_presets {
            resolve(&mut preset.rules.app_rules);
        }
        settings.validate()?;
        self.request(|reply| Request::Save(settings, reply))
    }

    pub(crate) fn authorize_services(&self, names: Vec<String>) {
        let _ = self.tx.send(Request::Authorize(names));
    }

    pub fn set_manual(&self, active: bool) -> Result<(), String> {
        self.request(|reply| Request::Manual(active, reply))
    }

    pub fn prepare_launch(&self, target: LaunchTarget) -> Result<(), String> {
        self.request(|reply| Request::Prepare(target, reply))
    }

    pub fn cancel_prepare(&self) -> Result<(), String> {
        self.request(Request::CancelPrepare)
    }

    /// Blocks until rules are ready, cancelled or timed out. Used by the
    /// launcher integration socket. Returns a one-word status.
    pub fn prepare_external(&self, label: String) -> String {
        let (tx, rx) = mpsc::channel();
        if self.tx.send(Request::PrepareExternal(label, tx)).is_err() {
            return "offline".into();
        }
        rx.recv_timeout(Duration::from_secs(150))
            .unwrap_or_else(|_| "timeout".into())
    }

    pub fn set_window_visible(&self, visible: bool) {
        let _ = self.tx.send(Request::Visible(visible));
    }

    pub fn shutdown(&self) -> Result<(), String> {
        let mut guard = self.worker.lock().unwrap();
        if guard.is_some() {
            self.request(Request::Shutdown)?;
            if let Some(worker) = guard.take() {
                worker
                    .join()
                    .map_err(|_| "Błąd zamykania modułu monitorowania.")?;
            }
        }
        Ok(())
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

fn sample(nvml: &mut Option<Nvml>) -> Option<Gpu> {
    if nvml.is_none() {
        *nvml = Nvml::open();
    }
    let gpu = nvml.as_ref().and_then(Nvml::sample);
    if gpu.is_none() {
        *nvml = None;
    }
    gpu
}

/// Keeps services with a rule or an open recovery record under management.
fn sync_services(
    services: &mut Vec<Managed>,
    rules: &[ServiceRule],
    dir: &Path,
    events: &mut Vec<Event>,
) {
    for rule in rules {
        let unit = Unit::new(rule.scope, &rule.unit);
        if !services.iter().any(|m| m.unit == unit) {
            services.push(Managed::load(unit, dir, events));
        }
    }
    services.retain(|m| m.pending() || rules.iter().any(|r| Unit::new(r.scope, &r.unit) == m.unit));
}

fn run(
    dir: PathBuf,
    rx: mpsc::Receiver<Request>,
    shared: Arc<Mutex<Snapshot>>,
    mut view: Snapshot,
    mut visible: bool,
    updates: impl Fn(bool, &[Event]),
) {
    let mut events = std::mem::take(&mut view.events);
    let mut services: Vec<Managed> = services::journals(&dir)
        .into_iter()
        .map(|unit| Managed::load(unit, &dir, &mut events))
        .collect();
    let mut history = candidates::History::load(&dir);
    let mut tracker = lutris::Tracker::default();
    let mut library = prepare::Library::default();
    let mut access = access::Session::default();
    let mut session = applications::Session::default();
    let mut observed = sessions::Tracker::default();
    let mut episodes = Episodes::default();
    let mut adoption = prepare::Adoption::default();
    let mut prep: Option<prepare::Prepare> = None;
    let mut heavy_since: HashMap<u32, Instant> = HashMap::new();
    let mut nvml = None;
    let mut low = false;
    let mut refresh = Instant::now() + Duration::from_secs(15);
    let mut quitting: Option<Reply> = None;
    loop {
        let settings = &view.settings;
        let effective = settings.effective();
        let mut error = None;
        let mut outcomes: Vec<Outcome> = Vec::new();
        sync_services(&mut services, effective.service_rules, &dir, &mut events);
        let gpu_by_pid: HashMap<u32, u64> = view
            .processes
            .iter()
            .filter(|p| p.status != "stopped")
            .map(|p| (p.pid, p.used_mib))
            .collect();
        let heavy: HashSet<u32> = heavy_since
            .iter()
            .filter(|(_, since)| since.elapsed() >= Duration::from_secs(30))
            .map(|(&pid, _)| pid)
            .collect();
        let context = detection::Context {
            heavy: &heavy,
            gpu: &gpu_by_pid,
            adoption: &adoption,
            effective: &effective,
        };
        let scan = detection::Detected::poll(settings, &mut tracker, &context);
        let scanned = scan.is_ok();
        let found = match scan {
            Ok(active) => active,
            Err(_) => {
                error = Some("Brak dostępu do listy procesów.".into());
                detection::Detected::default()
            }
        };
        if settings.enabled {
            library.refresh();
        }
        adoption.update(&found);
        observed.update(&found.vips, &mut events);
        let playing = quitting.is_none()
            && settings.enabled
            && (view.manual || prep.is_some() || found.vips.iter().any(|v| v.triggers));
        let poll_services = visible && Instant::now() >= refresh;
        if poll_services {
            refresh = Instant::now() + Duration::from_secs(15);
        }
        // Measure before any rule acts on a new optimization run.
        if playing && !episodes.active() {
            let gpu = sample(&mut nvml);
            let trigger = if let Some(p) = &prep {
                p.label.clone()
            } else if view.manual {
                "Manual".into()
            } else {
                found
                    .vips
                    .iter()
                    .filter(|v| v.triggers)
                    .map(|v| v.name.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            episodes.start(trigger, prep.is_some(), gpu.as_ref());
        }
        for service in &mut services {
            service.remember(&view.processes);
        }
        // Act on fresh /proc identities before waiting for systemd jobs.
        let stopped = if scanned {
            session.tick(
                &effective,
                playing,
                &found,
                &view.processes,
                &mut events,
                &mut outcomes,
            )
        } else {
            Vec::new()
        };
        let vip_units: HashSet<String> = if playing
            && effective
                .service_rules
                .iter()
                .any(|r| r.action == ServiceAction::StopRestore)
        {
            found
                .vip_pids
                .iter()
                .filter_map(|&pid| services::unit_of(pid))
                .map(|unit| unit.key())
                .collect()
        } else {
            HashSet::new()
        };
        let mut applied_rules = Vec::new();
        for service in &mut services {
            let rule = effective
                .service_rules
                .iter()
                .find(|r| Unit::new(r.scope, &r.unit) == service.unit)
                .map_or(ServiceAction::Keep, |r| r.action);
            let applied = if !playing {
                ServiceAction::Keep
            } else if rule == ServiceAction::StopRestore {
                match protection::service_reason(&service.unit, &effective, &vip_units) {
                    Some(reason) => {
                        service.note_protected(reason, &mut events, &mut outcomes);
                        ServiceAction::Keep
                    }
                    None => rule,
                }
            } else {
                rule
            };
            applied_rules.push(applied);
        }
        let names = if playing && !access.selected() {
            services
                .iter_mut()
                .zip(&applied_rules)
                .filter(|(_, r)| **r == ServiceAction::StopRestore)
                .filter_map(|(s, _)| s.candidate())
                .collect()
        } else {
            Vec::new()
        };
        access.advance(playing, names, &mut events);
        view.awaiting_permission = access.pending.clone();
        for (service, applied) in services.iter_mut().zip(applied_rules) {
            service.tick(
                applied,
                &mut access,
                poll_services,
                quitting.is_some(),
                &mut events,
                &mut outcomes,
            );
        }
        view.services = services.iter().map(|m| m.view(&effective)).collect();
        let alert = settings.enabled && settings.alert_below_mib > 0;
        if quitting.is_none() && (visible || alert || playing) {
            view.gpu = sample(&mut nvml);
            if view.gpu.is_none() {
                error = Some("Nie można odczytać pamięci GPU przez NVIDIA NVML.".into());
            }
        } else {
            nvml = None;
            view.gpu = None;
        }
        view.processes = if visible || playing {
            nvml.as_ref().map(Nvml::processes).unwrap_or_default()
        } else {
            Vec::new()
        };
        let now = Instant::now();
        for row in &mut view.processes {
            row.executable_path = found
                .table
                .entries
                .get(&row.pid)
                .and_then(|entry| entry.path.clone());
            row.may_close = found.may_close(row.pid);
            row.unit = services::unit_of(row.pid).map(|unit| unit.key());
            if found.vip_pids.contains(&row.pid) {
                row.status = "vip";
            }
            if matches!(row.kind.as_str(), "compute" | "both") && row.used_mib >= 2048 {
                heavy_since.entry(row.pid).or_insert(now);
            }
        }
        heavy_since.retain(|pid, _| {
            view.processes
                .iter()
                .any(|p| p.pid == *pid && p.used_mib >= 2048)
        });
        history.observe(&outcomes);
        episodes.record_outcomes(&outcomes);
        // Readiness of a prepared launch and later measurements.
        let pending_actions = session.busy() || access.busy();
        episodes.progress(pending_actions, view.gpu.as_ref(), &found);
        if let Some(p) = &mut prep {
            if p.advance(
                pending_actions,
                view.gpu.as_ref(),
                &found,
                &mut adoption,
                &mut episodes,
                &mut events,
            ) {
                prep = None;
            }
        }
        if !playing && episodes.active() && !services.iter().any(Managed::pending) {
            let gpu = view.gpu.clone().or_else(|| sample(&mut nvml));
            episodes.end(gpu.as_ref());
        }
        if visible {
            view.processes.extend(stopped);
            for service in &services {
                service.show_stopped(&mut view.processes);
            }
            view.suggestions = suggestions::list(settings, &found, &tracker, &view.processes);
            view.candidates =
                candidates::list(settings, &effective, &found, &view.processes, &history);
            view.protected = protection::view(&effective, &found, &view.processes);
            view.launch_targets = prepare::Targets::new(&tracker, &library);
        } else {
            view.processes.clear();
            view.suggestions.clear();
            view.candidates.clear();
        }
        view.active_profiles = found.profiles.clone();
        view.active_vips = found.vips.clone();
        view.recent_sessions = observed.recent();
        view.episodes = episodes.list();
        view.prepare = prep.as_ref().map(|p| p.view());
        view.steam_games = found.steam_games.clone();
        view.lutris_games = found.lutris_games.clone();
        if !alert {
            low = false;
        }
        if let Some(gpu) = &view.gpu {
            let below = alert && gpu.free_mib < settings.alert_below_mib;
            if below && !low {
                events.push(Event::new(
                    "notice",
                    format!("Mało wolnej pamięci VRAM · {} MiB", gpu.free_mib),
                    format!("Low free VRAM · {} MiB", gpu.free_mib),
                ));
            }
            low = below;
        }
        view.error = error;
        let new_events = std::mem::take(&mut events);
        view.events.splice(0..0, new_events.iter().rev().cloned());
        view.events.truncate(150);
        *shared.lock().unwrap() = view.clone();
        updates(visible, &new_events);
        if let Some(reply) = quitting.take() {
            if services.iter().any(Managed::pending) {
                let _ = reply.send(Err("Nie udało się przywrócić wszystkich usług. Monitorowanie wstrzymane. Ponowię próbę za 15 s.".into()));
            } else {
                let _ = reply.send(Ok(()));
                return;
            }
        }
        let mut wait = Duration::from_secs(view.settings.interval_seconds);
        if let Some(p) = &prep {
            wait = wait.min(p.poll_interval());
        } else if episodes.needs_fast_poll() {
            wait = wait.min(Duration::from_secs(1));
        }
        if !visible
            && !alert
            && prep.is_none()
            && !episodes.active()
            && (!view.settings.enabled
                || !(view.settings.auto_detect_steam
                    || view.settings.auto_detect_lutris
                    || view.settings.profiles.iter().any(|p| p.enabled)))
        {
            wait = Duration::from_secs(60);
        }
        if access.busy() {
            wait = wait.min(Duration::from_millis(300));
        }
        if let Some(retry) = services.iter().filter_map(Managed::retry_in).min() {
            wait = wait.min(retry);
        }
        match rx.recv_timeout(wait) {
            Ok(Request::Save(settings, reply)) => {
                let result = atomic_json(&dir.join("settings.json"), &settings)
                    .map_err(|e| format!("Nie udało się zapisać ustawień · {e}"));
                if result.is_ok() {
                    if !settings.enabled {
                        view.manual = false;
                        if let Some(p) = prep.take() {
                            p.cancel(&mut adoption, &mut events);
                        }
                    }
                    view.settings = settings;
                    let mut data = shared.lock().unwrap();
                    data.settings = view.settings.clone();
                    data.manual = view.manual;
                    events.push(Event::new(
                        "info",
                        "Zapisano ustawienia.",
                        "Settings saved.",
                    ));
                }
                let _ = reply.send(result);
            }
            Ok(Request::Authorize(names)) => access.approve(names),
            Ok(Request::Manual(active, reply)) => {
                if active && !view.settings.enabled {
                    let _ = reply.send(Err("Najpierw włącz monitorowanie.".into()));
                } else {
                    if active {
                        access.interactive();
                    }
                    view.manual = active;
                    shared.lock().unwrap().manual = active;
                    events.push(Event::new(
                        "info",
                        if active {
                            "Włączono tryb ręczny."
                        } else {
                            "Wyłączono tryb ręczny."
                        },
                        if active {
                            "Manual mode enabled."
                        } else {
                            "Manual mode disabled."
                        },
                    ));
                    let _ = reply.send(Ok(()));
                }
            }
            Ok(Request::Prepare(target, reply)) => {
                let result = if !view.settings.enabled {
                    Err("Najpierw włącz monitorowanie.".into())
                } else if prep.is_some() {
                    Err("Przygotowanie uruchomienia już trwa.".into())
                } else {
                    prepare::Prepare::new(
                        target,
                        &view.settings,
                        &tracker,
                        &library,
                        &found,
                        None,
                        &mut events,
                    )
                    .map(|p| {
                        access.interactive();
                        prep = Some(p)
                    })
                };
                let _ = reply.send(result);
            }
            Ok(Request::PrepareExternal(label, reply)) => {
                if !view.settings.enabled || !view.settings.launcher_integration {
                    let _ = reply.send("disabled".into());
                } else if prep.is_some() {
                    let _ = reply.send("busy".into());
                } else {
                    match prepare::Prepare::new(
                        LaunchTarget::External { label },
                        &view.settings,
                        &tracker,
                        &library,
                        &found,
                        Some(reply.clone()),
                        &mut events,
                    ) {
                        Ok(p) => prep = Some(p),
                        Err(_) => {
                            let _ = reply.send("error".into());
                        }
                    }
                }
            }
            Ok(Request::CancelPrepare(reply)) => {
                let result = match prep.take() {
                    Some(p) => {
                        p.cancel(&mut adoption, &mut events);
                        episodes.note_cancelled();
                        Ok(())
                    }
                    None => Err("Brak przygotowania do anulowania.".into()),
                };
                let _ = reply.send(result);
            }
            Ok(Request::Visible(value)) => {
                if value && !visible {
                    refresh = Instant::now();
                }
                visible = value;
            }
            Ok(Request::Shutdown(reply)) => {
                view.settings.enabled = false;
                view.manual = false;
                if let Some(p) = prep.take() {
                    p.cancel(&mut adoption, &mut events);
                }
                quitting = Some(reply);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_names_survive_proton_paths_and_spaces() {
        let game = |line: &[u8]| command_names(line).any(|s| s.eq_ignore_ascii_case("my game.exe"));
        assert!(game(b"/usr/bin/wine64\0C:\\Games\\MY GAME.EXE\0-debug\0"));
        assert!(game(b"/path/my game.exe\0"));
        assert!(!game(b"wine\0C:\\Game\\other my game.exe\0"));
        assert!(!game(b"editor\0/path/my game.exe\0"));
        assert!(!game(b"sh\0-c\0launch my game.exe\0"));
    }

    fn legacy(preset: &str, pz: &str, sun: &str) -> Settings {
        serde_json::from_str(&format!(
            r#"{{
            "enabled": true, "preset": "{preset}", "intervalSeconds": 3,
            "alertBelowMib": 1024, "autoDetectSteam": true, "applyPresetToSteamGames": true,
            "autoDetectLutris": true, "applyPresetToLutrisGames": false,
            "suggestionsEnabled": true, "suggestionLevel": "normal",
            "appRules": [{{"id":"a","name":"Tool","executablePath":"/opt/tool","action":"close"}}],
            "rules": {{"plasmazones":"{pz}", "sunshine":"{sun}"}},
            "profiles":[{{"id":"legacy","name":"Old profile","executable":"game.exe","enabled":true}}]
        }}"#
        ))
        .unwrap()
    }

    #[test]
    fn migration_of_0_2_0_keeps_switches_and_never_adds_automation() {
        let mut s = legacy("local", "stopRestore", "notify");
        assert_eq!(s.backup_name(), "settings-0.2.0.json");
        assert!(s.migrate());
        s.validate().unwrap();
        assert_eq!(s.preset, "autoGaming");
        assert!(s.apply_preset_to_steam_games && !s.apply_preset_to_lutris_games);
        assert!(!s.apply_preset_to_processes);
        let rules = s.effective();
        assert_eq!(rules.service_rules.len(), 2);
        assert_eq!(rules.service_rules[0].action, ServiceAction::StopRestore);
        assert_eq!(rules.service_rules[1].unit, "sunshine-prelogin.service");
        assert_eq!(rules.service_rules[1].action, ServiceAction::Notify);
        assert_eq!(rules.app_rules.len(), 1);
        assert!(!s.migrate());
        let json = serde_json::to_value(&s).unwrap();
        assert!(json.get("rules").is_none());
        assert!(json.get("appRules").is_none() && json.get("serviceRules").is_none());
        assert_eq!(json["version"], SETTINGS_VERSION);

        let mut s = legacy("monitor", "keep", "keep");
        s.migrate();
        assert_eq!(s.preset, "manual");
        assert!(s.effective().service_rules.is_empty());
        assert!(s.effective().spec.manual);

        let mut s = legacy("stream", "stopRestore", "stopRestore");
        s.migrate();
        assert_eq!(s.preset, "autoStreaming");
        assert_eq!(s.effective().service_rules.len(), 1);
        assert!(s.effective().spec.streaming);

        let mut s = legacy("custom", "stopRestore", "keep");
        s.migrate();
        s.validate().unwrap();
        assert_eq!(s.preset, "custom:legacy-0-2");
        assert!(s.rules_of("autoGaming").unwrap().app_rules.is_empty());
        assert!(s.rules_of("manual").unwrap().service_rules.is_empty());
        let e = s.effective();
        assert_eq!(e.app_rules.len(), 1);
        assert_eq!(e.service_rules.len(), 1);
        assert_eq!(e.threshold_mib, 512);
    }

    fn rule(unit: &str, action: ServiceAction) -> ServiceRule {
        ServiceRule {
            unit: unit.into(),
            scope: Scope::User,
            action,
        }
    }

    fn app(id: &str, path: &str) -> AppRule {
        AppRule {
            id: id.into(),
            name: id.into(),
            executable_path: path.into(),
            action: Action::Close,
        }
    }

    /// Schema 3 as 0.5.1 wrote it: one rule list for all built-in presets,
    /// a clone following the global sensitivity and with its own exceptions.
    const SCHEMA_3: &str = r#"{
        "version": 3, "enabled": true, "preset": "autoStreaming", "intervalSeconds": 2,
        "alertBelowMib": 1024, "autoDetectSteam": true, "applyPresetToSteamGames": true,
        "autoDetectLutris": true, "applyPresetToLutrisGames": false,
        "applyPresetToProcesses": false, "suggestionsEnabled": true,
        "suggestionLevel": "relaxed",
        "appRules": [{"id":"c","name":"ChatGPT","executablePath":"/opt/chat/chat","action":"notify"}],
        "serviceRules": [
            {"unit":"plasmazones.service","scope":"user","action":"stopRestore"},
            {"unit":"sunshine-prelogin.service","scope":"system","action":"keep"}],
        "exceptions": ["obs"], "excluded": ["app:/opt/x"],
        "customPresets": [{"id":"mine","name":"Mój","base":"autoGaming","games":true,
            "productive":false,"protectStreaming":false,"thresholdMib":0,
            "appRules":[],"serviceRules":[{"unit":"a.service","scope":"user","action":"notify"}],
            "exceptions":["Discord","OBS"]},
            {"id":"fixed","name":"Stały","base":"manual","games":true,"productive":true,
            "protectStreaming":true,"thresholdMib":300}],
        "prepareTimeoutSeconds": 20, "launcherIntegration": true, "profiles": []
    }"#;

    #[test]
    fn migration_from_0_5_1_gives_every_preset_its_own_copy() {
        let mut s: Settings = serde_json::from_str(SCHEMA_3).unwrap();
        assert_eq!(s.backup_name(), "settings-0.5.1.json");
        assert!(s.migrate());
        s.validate().unwrap();
        assert_eq!(s.version, SETTINGS_VERSION);
        assert_eq!(s.preset, "autoStreaming");
        for id in BUILTIN_PRESETS {
            let rules = s.rules_of(id).unwrap();
            assert_eq!(rules.app_rules.len(), 1, "{id}");
            assert_eq!(rules.service_rules.len(), 2, "{id}");
            assert_eq!(rules.service_rules[0].action, ServiceAction::StopRestore);
            // The relaxed global sensitivity was every built-in's threshold.
            assert_eq!(rules.threshold_mib, 1024, "{id}");
        }
        assert_eq!(s.rules_of("custom:mine").unwrap().threshold_mib, 1024);
        assert_eq!(s.rules_of("custom:fixed").unwrap().threshold_mib, 300);
        assert_eq!(s.rules_of("custom:mine").unwrap().service_rules[0].unit, "a.service");
        // Default profiles: a copy follows its base, Manual its own.
        assert_eq!(s.profile_of("custom:mine"), SuggestionProfile::AutoGaming);
        assert_eq!(s.profile_of("custom:fixed"), SuggestionProfile::Manual);
        assert_eq!(s.profile_of("manual"), SuggestionProfile::Manual);
        assert_eq!(s.profile_of("autoStreaming"), SuggestionProfile::AutoStreaming);
        // Exceptions only protect; the union keeps every earlier protection.
        assert_eq!(s.exceptions, ["obs", "Discord"]);
        assert!(s.custom_presets.iter().all(|p| p.exceptions.is_empty()));
        // Global values are untouched.
        assert_eq!(s.interval_seconds, 2);
        assert!(s.launcher_integration && s.apply_preset_to_steam_games);
        assert_eq!(s.excluded, ["app:/opt/x"]);
        let json = serde_json::to_value(&s).unwrap();
        assert!(json.get("appRules").is_none() && json.get("serviceRules").is_none());
        assert!(json["customPresets"][0].get("exceptions").is_none());
        assert_eq!(json["builtinPresets"]["manual"]["thresholdMib"], 1024);
        // The written file reads back unchanged and needs no second pass.
        let mut again: Settings = serde_json::from_value(json.clone()).unwrap();
        assert!(!again.migrate());
        again.validate().unwrap();
        assert_eq!(serde_json::to_value(&again).unwrap(), json);
        // The copies are independent: editing one built-in leaves the rest.
        again.preset = "autoGaming".into();
        again.rules_mut().service_rules.clear();
        assert_eq!(again.rules_of("autoStreaming").unwrap().service_rules.len(), 2);
    }

    #[test]
    fn editing_one_preset_leaves_every_other_preset_unchanged() {
        let mut s = Settings::default();
        s.clone_preset("autoGaming", "mine", "Mój");
        let before: Vec<_> = BUILTIN_PRESETS
            .iter()
            .map(|id| s.rules_of(id).unwrap().clone())
            .collect();
        s.preset = "autoGaming".into();
        s.rules_mut().app_rules.push(app("a", "/opt/a"));
        s.rules_mut().service_rules.push(rule("x.service", ServiceAction::StopRestore));
        s.rules_mut().threshold_mib = 64;
        s.validate().unwrap();
        for (id, rules) in BUILTIN_PRESETS.iter().zip(&before).skip(1) {
            assert_eq!(s.rules_of(id).unwrap(), rules, "{id}");
        }
        let copy = PresetRules {
            suggestion_profile: Some(SuggestionProfile::AutoGaming),
            ..PresetRules::default()
        };
        assert_eq!(s.rules_of("custom:mine").unwrap(), &copy);
        s.preset = "custom:mine".into();
        s.rules_mut().service_rules.push(rule("y.service", ServiceAction::Notify));
        let gaming = s.rules_of("autoGaming").unwrap();
        assert_eq!(gaming.threshold_mib, 64);
        assert_eq!(gaming.service_rules, [rule("x.service", ServiceAction::StopRestore)]);
        s.preset = "autoProductive".into();
        let e = s.effective();
        assert!(e.app_rules.is_empty() && e.service_rules.is_empty());
        assert_eq!(e.threshold_mib, DEFAULT_THRESHOLD_MIB);
    }

    #[test]
    fn a_clone_is_a_deep_copy_of_its_source() {
        let mut s = Settings {
            preset: "autoStreaming".into(),
            ..Settings::default()
        };
        s.rules_mut().threshold_mib = 300;
        s.rules_mut().app_rules.push(app("a", "/opt/a"));
        s.rules_mut().service_rules.push(rule("x.service", ServiceAction::StopRestore));
        let source = s.rules().clone();
        assert!(s.clone_preset("autoStreaming", "one", "Jeden"));
        assert_eq!(s.preset, "custom:one");
        let copy = PresetRules {
            suggestion_profile: Some(SuggestionProfile::AutoStreaming),
            ..source.clone()
        };
        assert_eq!(s.rules(), &copy);
        let spec = s.effective().spec;
        assert!(spec.games && spec.streaming && !spec.productive && !spec.manual);
        // Changing the copy leaves the source, and the other way round.
        s.rules_mut().service_rules[0].action = ServiceAction::Notify;
        s.rules_mut().app_rules.clear();
        s.rules_mut().threshold_mib = 1;
        assert_eq!(s.rules_of("autoStreaming").unwrap(), &source);
        s.preset = "autoStreaming".into();
        s.rules_mut().app_rules[0].name = "changed".into();
        assert_eq!(s.rules_of("custom:one").unwrap().service_rules[0].action, ServiceAction::Notify);
        assert!(s.rules_of("custom:one").unwrap().app_rules.is_empty());
        // A clone of a clone copies its switches and base too.
        s.custom_presets[0].productive = true;
        assert!(s.clone_preset("custom:one", "two", "Dwa"));
        let two = s.custom().unwrap();
        assert_eq!((two.base.as_str(), two.productive), ("autoStreaming", true));
        assert_eq!(two.rules.threshold_mib, 1);
        assert!(!s.clone_preset("custom:missing", "three", "Trzy"));
        s.validate().unwrap();
    }

    #[test]
    fn switching_presets_preserves_each_presets_edits() {
        let mut s = Settings::default();
        let mut expected = Vec::new();
        for (index, id) in BUILTIN_PRESETS.iter().enumerate() {
            s.preset = (*id).into();
            s.rules_mut().threshold_mib = 100 + index as u64;
            s.rules_mut().service_rules.push(rule(&format!("u{index}.service"), ServiceAction::Notify));
            expected.push(s.rules().clone());
        }
        s.clone_preset("manual", "c", "C");
        s.rules_mut().app_rules.push(app("c", "/opt/c"));
        let custom = s.rules().clone();
        // Through a save and reload as well as in the draft.
        let saved: Settings = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        saved.validate().unwrap();
        for settings in [&mut s, &mut saved.clone()] {
            for (id, rules) in BUILTIN_PRESETS.iter().zip(&expected) {
                settings.preset = (*id).into();
                assert_eq!(settings.rules(), rules, "{id}");
                assert_eq!(settings.effective().threshold_mib, rules.threshold_mib);
            }
            settings.preset = "custom:c".into();
            assert_eq!(settings.rules(), &custom);
        }
    }

    #[test]
    fn built_in_defaults_are_never_mutated() {
        let spec = builtin("autoGaming").unwrap();
        let mut s = Settings {
            preset: "autoGaming".into(),
            ..Settings::default()
        };
        assert!(s.builtin_is_default("autoGaming"));
        s.rules_mut().service_rules.push(rule("x.service", ServiceAction::StopRestore));
        s.rules_mut().threshold_mib = 8;
        s.clone_preset("autoGaming", "c", "C");
        s.custom_presets[0].games = false;
        s.rules_mut().threshold_mib = 9;
        assert_eq!(builtin("autoGaming"), Some(spec));
        assert_eq!(DEFAULT_RULES.threshold_mib, DEFAULT_THRESHOLD_MIB);
        assert!(DEFAULT_RULES.app_rules.is_empty() && DEFAULT_RULES.service_rules.is_empty());
        assert_eq!(Settings::default().rules_of("autoGaming"), Some(&DEFAULT_RULES));
        assert!(!s.builtin_is_default("autoGaming"));
        s.reset_builtin("autoGaming");
        assert!(s.builtin_is_default("autoGaming"));
        assert_eq!(s.rules_of("autoGaming"), Some(&DEFAULT_RULES));
        // Resetting the built-in keeps its clone's own copy.
        assert_eq!(s.rules_of("custom:c").unwrap().service_rules.len(), 1);
        assert!(!s.builtin_presets.contains_key("x"));
        s.builtin_presets.insert("unknown".into(), PresetRules::default());
        assert!(s.validate().is_err());
    }

    #[test]
    fn global_settings_do_not_depend_on_the_active_preset() {
        let mut s = Settings {
            exceptions: vec!["Discord".into()],
            ..Settings::default()
        };
        s.clone_preset("autoStreaming", "c", "C");
        s.preset = "autoGaming".into();
        s.enabled = false;
        s.interval_seconds = 7;
        s.prepare_timeout_seconds = 30;
        s.alert_below_mib = 2048;
        s.launcher_integration = true;
        s.suggestion_level = SuggestionLevel::Aggressive;
        s.exceptions.push("obs".into());
        let globals = |s: &Settings| {
            (
                s.enabled,
                s.interval_seconds,
                s.prepare_timeout_seconds,
                s.alert_below_mib,
                s.launcher_integration,
                s.exceptions.clone(),
                serde_json::to_string(&s.suggestion_level).unwrap(),
            )
        };
        let expected = globals(&s);
        for id in BUILTIN_PRESETS.iter().copied().chain(["custom:c"]) {
            s.preset = id.into();
            s.rules_mut().threshold_mib = 2;
            assert_eq!(globals(&s), expected, "{id}");
            let e = s.effective();
            assert!(e.excepted("discord") && e.excepted("OBS"), "{id}");
        }
        // The global suggestion sensitivity no longer moves preset thresholds.
        s.suggestion_level = SuggestionLevel::Relaxed;
        assert_eq!(s.effective().threshold_mib, 2);
        // Schema 3 per-clone exceptions are refused once migrated.
        s.custom_presets[0].exceptions.push("x".into());
        assert!(s.validate().is_err());
    }

    #[test]
    fn migration_from_0_5_2_assigns_default_profiles_and_keeps_rules() {
        let mut v3: Settings = serde_json::from_str(SCHEMA_3).unwrap();
        v3.migrate();
        // Schema 4 as 0.5.2 wrote it: no profiles anywhere.
        let mut json = serde_json::to_value(&v3).unwrap();
        json["version"] = serde_json::json!(4);
        for preset in json["customPresets"].as_array_mut().unwrap() {
            preset.as_object_mut().unwrap().remove("suggestionProfile");
        }
        let mut s: Settings = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(s.backup_name(), "settings-0.5.2.json");
        assert!(s.migrate());
        s.validate().unwrap();
        assert_eq!(s.version, SETTINGS_VERSION);
        let out = serde_json::to_value(&s).unwrap();
        assert_eq!(out["builtinPresets"], json["builtinPresets"]);
        assert_eq!(out["exceptions"], json["exceptions"]);
        assert_eq!(out["customPresets"][0]["suggestionProfile"], "autoGaming");
        assert_eq!(out["customPresets"][1]["suggestionProfile"], "manual");
        assert_eq!(out["customPresets"][0]["serviceRules"], json["customPresets"][0]["serviceRules"]);
        assert!(out["builtinPresets"]["manual"].get("suggestionProfile").is_none());
        assert!(!s.migrate());
    }

    #[test]
    fn built_in_presets_are_locked_to_their_own_profile() {
        let mut s = Settings::default();
        for id in BUILTIN_PRESETS {
            s.preset = id.into();
            let own = SuggestionProfile::for_builtin(id).unwrap();
            assert_eq!(own.id(), id);
            assert_eq!(s.profile(), own);
            assert_eq!(s.effective().profile, own);
            if id == "manual" {
                continue;
            }
            assert!(s.profile_locked(id));
            assert!(!s.set_profile(SuggestionProfile::Manual));
            assert_eq!(s.profile(), own, "{id}");
            assert!(s.builtin_is_default(id));
        }
        // A stored profile on a locked preset is refused, not obeyed.
        s.builtin_presets.insert(
            "autoGaming".into(),
            PresetRules {
                suggestion_profile: Some(SuggestionProfile::Manual),
                ..PresetRules::default()
            },
        );
        assert!(s.validate().is_err());
        assert_eq!(s.profile_of("autoGaming"), SuggestionProfile::AutoGaming);
    }

    #[test]
    fn manual_and_copies_choose_profiles_with_correct_defaults() {
        let mut s = Settings::default();
        assert!(!s.profile_locked("manual"));
        assert_eq!(s.profile(), SuggestionProfile::Manual);
        assert!(s.set_profile(SuggestionProfile::AutoStreaming));
        assert_eq!(s.effective().profile, SuggestionProfile::AutoStreaming);
        assert!(!s.builtin_is_default("manual"));
        // A copy starts with its source's profile, as its own value.
        s.clone_preset("manual", "m", "M");
        assert_eq!(s.profile(), SuggestionProfile::AutoStreaming);
        s.clone_preset("autoProductive", "p", "P");
        assert_eq!(s.profile(), SuggestionProfile::AutoProductive);
        assert!(s.set_profile(SuggestionProfile::AutoGaming));
        assert_eq!(s.profile_of("autoProductive"), SuggestionProfile::AutoProductive);
        assert_eq!(s.profile_of("custom:m"), SuggestionProfile::AutoStreaming);
        s.preset = "custom:m".into();
        s.set_profile(SuggestionProfile::Manual);
        assert_eq!(s.profile_of("manual"), SuggestionProfile::AutoStreaming);
        assert_eq!(s.profile_of("custom:p"), SuggestionProfile::AutoGaming);
        // Selecting Manual's own profile again restores its defaults.
        s.preset = "manual".into();
        s.set_profile(SuggestionProfile::Manual);
        assert!(s.builtin_is_default("manual"));
        s.validate().unwrap();
        let saved: Settings = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        assert_eq!(saved.profile_of("custom:p"), SuggestionProfile::AutoGaming);
        assert_eq!(saved.profile_of("custom:m"), SuggestionProfile::Manual);
    }

    #[test]
    fn schema_5_suggestion_settings_move_into_every_preset() {
        let mut s = Settings::default();
        s.clone_preset("autoGaming", "mine", "Mój");
        s.version = 5;
        s.suggestions_enabled = false;
        s.suggestion_level = SuggestionLevel::Aggressive;
        assert_eq!(s.backup_name(), "settings-0.5.5.json");
        assert!(s.migrate());
        assert_eq!(s.version, SETTINGS_VERSION);
        for id in BUILTIN_PRESETS.iter().map(|id| id.to_string()).chain(["custom:mine".into()]) {
            let rules = s.rules_of(&id).unwrap();
            assert!(!rules.suggestions, "{id}");
            assert_eq!(rules.priority_threshold_mib, 128, "{id}");
        }
        // Default global values leave built-in presets at their defaults.
        let mut s = Settings::default();
        s.version = 5;
        assert!(s.migrate());
        assert!(BUILTIN_PRESETS.iter().all(|id| s.builtin_is_default(id)));
        // Each preset then changes on its own.
        s.preset = "autoGaming".into();
        s.rules_mut().priority_threshold_mib = 2048;
        assert_eq!(s.rules_of("autoStreaming").unwrap().priority_threshold_mib, DEFAULT_THRESHOLD_MIB);
    }

    #[test]
    fn invalid_rules_in_any_preset_are_refused() {
        let mut s = Settings::default();
        s.clone_preset("autoStreaming", "mine", "Mój");
        s.rules_mut().service_rules.push(rule("dbus-broker.service", ServiceAction::StopRestore));
        assert!(s.validate().is_err());
        s.rules_mut().service_rules[0].action = ServiceAction::Notify;
        s.validate().unwrap();
        s.preset = "manual".into();
        s.rules_mut().threshold_mib = 70_000;
        assert!(s.validate().is_err());
        s.preset = "custom:missing".into();
        assert!(s.validate().is_err());
    }
}

/// Live read-only sample for renderer profiling. Does not start the watcher.
#[allow(dead_code)]
pub(crate) fn benchmark_gpu() -> Option<(Gpu, Vec<Process>)> {
    let nvml = Nvml::open()?;
    Some((nvml.sample()?, nvml.processes()))
}
