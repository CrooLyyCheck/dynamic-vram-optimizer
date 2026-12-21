mod editor;
mod permissions;

use super::{
    badge, button, choice, clear,
    dashboard::{builtin_name, custom, preset_name, Update},
    dialog, empty, entry, field, horizontal, label,
    list::{Row, VirtualRows},
    note, number, panel,
    resources::version,
    row,
    settings::service_action,
    toggle, vertical, Dashboard,
};
use crate::{
    text::{self, mib, Lang},
    watcher::{
        builtin, candidates::Candidate, protection::View, Action, AppRule, CustomPreset, Profile,
        Scope, ServiceAction, ServiceRule, Settings, Snapshot, SuggestionProfile, BUILTIN_PRESETS,
    },
};
use gtk::{glib, prelude::*};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Section {
    #[default]
    Priority,
    Detection,
    Suggestions,
    PriorityPreview,
    Processes,
    Services,
    Background,
    Preview,
    Protection,
    Options,
}

impl Section {
    /// Sections whose content belongs to the selected preset only.
    fn per_preset(self) -> bool {
        matches!(
            self,
            Self::Suggestions
                | Self::PriorityPreview
                | Self::Processes
                | Self::Services
                | Self::Background
                | Self::Preview
                | Self::Options
        )
    }

    fn parent(self) -> Self {
        match self {
            Self::Detection | Self::Suggestions | Self::PriorityPreview => Self::Priority,
            Self::Services | Self::Background | Self::Preview => Self::Processes,
            other => other,
        }
    }
}

fn section_button(
    dash: &Rc<Dashboard>,
    title: &str,
    section: Section,
    active: bool,
) -> gtk::Button {
    let title = dash.lang().t(title);
    let button = button(
        "",
        with_dash(dash, move |dash| {
            if dash.rules_section.replace(section) != section {
                dash.build_page(false);
            }
        }),
    );
    let caption = note(title, "");
    caption.set_justify(gtk::Justification::Center);
    caption.set_xalign(0.5);
    button.set_child(Some(&caption));
    button.update_property(&[gtk::accessible::Property::Label(title)]);
    button.update_state(&[gtk::accessible::State::Selected(Some(active))]);
    if active {
        button.add_css_class("selected");
    }
    button
}

fn navigation(dash: &Rc<Dashboard>, section: Section) -> gtk::Box {
    use Section::*;
    let nav = vertical(8);
    let main = horizontal(4);
    main.add_css_class("rule-sections");
    for (title, target) in [
        ("Programy priorytetowe", Priority),
        ("Działania w tle", Processes),
        ("Ochrona", Protection),
        ("Opcje presetu", Options),
    ] {
        let control = section_button(dash, title, target, target == section.parent());
        control.set_hexpand(true);
        main.append(&control);
    }
    nav.append(&main);
    let tabs = match section.parent() {
        Priority => &[
            ("Moja lista", Priority),
            ("Wykrywanie", Detection),
            ("Sugestie", Suggestions),
            ("Podgląd", PriorityPreview),
        ][..],
        Processes => &[
            ("Procesy", Processes),
            ("Usługi", Services),
            ("Sugestie", Background),
            ("Podgląd", Preview),
        ][..],
        _ => {
            nav.append(&scope_note(dash, section));
            return nav;
        }
    };
    let secondary = horizontal(4);
    secondary.add_css_class("rule-tabs");
    for &(title, target) in tabs {
        secondary.append(&section_button(dash, title, target, target == section));
    }
    nav.append(&secondary);
    nav.append(&scope_note(dash, section));
    nav
}

/// Says whether the visible section belongs to the selected preset or to all.
fn scope_note(dash: &Rc<Dashboard>, section: Section) -> gtk::Label {
    let lang = dash.lang();
    if section.per_preset() {
        note(&scope_title(lang, &dash.draft()), "muted")
    } else {
        note(
            lang.t("Ta sekcja jest wspólna dla wszystkich presetów. Ustawienia aplikacji znajdziesz w Ustawieniach."),
            "muted",
        )
    }
}

pub(super) fn build(dash: &Rc<Dashboard>, header: &gtk::Box) -> (gtk::Widget, Update) {
    use Section::*;
    let draft = dash.draft();
    let section = dash.rules_section.get();
    let top = vertical(16);
    top.append(header);
    let (selector, names) = presets(dash, &draft);
    top.append(&selector);
    top.append(&navigation(dash, section));
    let update: Update = match section {
        Priority => {
            let (vip, indicators) = profiles(dash, &draft);
            top.append(&vip);
            Box::new(move |snapshot| {
                for (id, indicator) in &indicators {
                    indicator.set_visible(snapshot.active_vips.iter().any(|vip| vip.id == *id));
                }
            })
        }
        Detection => {
            top.append(&detection(dash, &draft));
            Box::new(|_| {})
        }
        Suggestions => return suggestions(dash, &top),
        PriorityPreview => return priority_preview(dash, &top),
        Processes => {
            top.append(&application_rules(dash, &draft));
            Box::new(|_| {})
        }
        Services => {
            top.append(&service_rules(dash, &draft));
            Box::new(|_| {})
        }
        Background => return background(dash, &top),
        Preview => return preview(dash, &top),
        Protection => {
            let lang = dash.lang();
            let (protected, live) = protected(dash, &draft);
            top.append(&protected);
            let last = RefCell::new(None);
            Box::new(move |snapshot| {
                let key = version(&snapshot.protected);
                if last.borrow().as_ref() != Some(&key) {
                    render_protection(lang, &live, &snapshot.protected);
                    last.replace(Some(key));
                }
            })
        }
        Options => {
            top.append(&options(dash, &draft, names));
            Box::new(|_| {})
        }
    };
    top.add_css_class("page");
    (top.upcast(), update)
}

// The two live lists must stay direct children of the workspace scroller.
// Build only the current section so inactive lists do no work on each poll.
/// Header shared by every suggestion list: a short description, a search
/// field and a button to the settings that shape these suggestions.
fn suggestion_panel(
    dash: &Rc<Dashboard>,
    title: &str,
    description: &str,
    placeholder: &str,
    settings: impl Fn(&Rc<Dashboard>) + 'static,
) -> (gtk::Box, gtk::SearchEntry) {
    let lang = dash.lang();
    let panel = panel(title, description);
    panel.add_css_class("list-panel-first");
    let search = gtk::SearchEntry::builder()
        .placeholder_text(placeholder)
        .hexpand(true)
        .build();
    search.update_property(&[gtk::accessible::Property::Label(
        lang.t("Szukaj w sugestiach"),
    )]);
    let tools = horizontal(8);
    tools.add_css_class("panel-body");
    tools.append(&search);
    tools.append(&button(lang.t("Ustawienia sugestii"), with_dash(dash, settings)));
    panel.append(&tools);
    (panel, search)
}

/// "Suggestion settings" in both lists opens the selected preset's options.
fn open_preset_options(dash: &Rc<Dashboard>) {
    dash.rules_section.set(Section::Options);
    dash.build_page(false);
}

/// Why a suggestion list shows nothing yet. Both lists use the same checks:
/// unsaved suggestion settings, monitoring off, suggestions off.
fn suggestions_blocked(lang: Lang, draft: &Settings, snapshot: &Snapshot) -> Option<Row> {
    let saved = &snapshot.settings;
    let key = |s: &Settings| {
        let rules = s.rules();
        (
            s.preset.clone(),
            rules.suggestions,
            rules.priority_threshold_mib,
            rules.threshold_mib,
            s.profile(),
        )
    };
    if key(draft) != key(saved) {
        Some(message(
            "preset-changed",
            lang.t("Zapisz zmiany, aby zobaczyć sugestie wybranego presetu."),
        ))
    } else if !saved.enabled {
        Some(message(
            "disabled",
            lang.t("Włącz monitorowanie w Ustawieniach, aby zobaczyć podgląd."),
        ))
    } else if !saved.rules().suggestions {
        Some(message(
            "suggestions-off",
            lang.t("Sugestie są wyłączone w Opcjach presetu."),
        ))
    } else {
        None
    }
}

/// The search field only appears once the list is long enough to need it.
fn show_search(search: &gtk::SearchEntry, count: usize, query: &str) {
    search.set_visible(count > 6 || !query.is_empty());
}

/// One suggestion: name, one line of detail and a button that opens the rule
/// editor already filled in. Nothing changes until the user saves the rule.
fn suggestion_row(
    title: &str,
    detail: &str,
    primary: gtk::Button,
    secondary: Option<gtk::Button>,
) -> gtk::Box {
    let actions = horizontal(4);
    actions.append(&primary);
    if let Some(secondary) = secondary {
        actions.append(&secondary);
    }
    list_row(title, detail, &actions)
}

fn suggestions(dash: &Rc<Dashboard>, top: &gtk::Box) -> (gtk::Widget, Update) {
    let lang = dash.lang();
    top.add_css_class("page-top");
    let description = format!(
        "{} {}: {}.",
        lang.t("Na podstawie użycia VRAM i wykrytych wpisów Steam lub Lutris."),
        lang.t("Próg"),
        mib(lang, Some(dash.draft().rules().priority_threshold_mib as i64)),
    );
    let (suggestions, search) = suggestion_panel(
        dash,
        lang.t("Propozycje do listy priorytetowej"),
        &description,
        lang.t("Szukaj gry lub aplikacji"),
        open_preset_options,
    );
    let store = VirtualRows::new();
    store.view.add_css_class("rule-list");
    let render: Rc<dyn Fn(&Snapshot)> = Rc::new({
        let weak = Rc::downgrade(dash);
        let search = search.downgrade();
        let top = top.clone();
        let store = store.clone();
        move |snapshot: &Snapshot| {
            let (Some(dash), Some(search)) = (weak.upgrade(), search.upgrade()) else {
                return;
            };
            let query = search.text().trim().to_lowercase();
            let mut rows = vec![
                Row::fixed("setup", &top),
                Row::fixed("suggestions", &suggestions),
            ];
            let draft = dash.draft();
            if let Some(blocked) = suggestions_blocked(lang, &draft, snapshot) {
                show_search(&search, 0, &query);
                rows.push(blocked);
            } else {
                append_suggestions(&mut rows, &dash, snapshot, &draft, &query, &search);
            }
            Row::end_panel(&mut rows);
            store.update(rows);
        }
    });
    let weak = Rc::downgrade(dash);
    search.connect_search_changed({
        let render = Rc::downgrade(&render);
        move |_| {
            if let (Some(dash), Some(render)) = (weak.upgrade(), render.upgrade()) {
                render(&dash.snapshot());
            }
        }
    });
    (
        store.view.upcast(),
        Box::new(move |snapshot| render(snapshot)),
    )
}

fn profile_summary(profile: SuggestionProfile) -> &'static str {
    match profile {
        SuggestionProfile::AutoGaming => "Auto Gaming proponuje zamknięcie lub zatrzymanie wszystkich programów i usług w tle powyżej progu, poza chronionymi.",
        SuggestionProfile::AutoProductive => "Auto Productive zachowuje programy do pracy z GPU i edytory. Proponuje przeglądarki, komunikatory, streaming i inne programy.",
        SuggestionProfile::AutoUniversal => "Auto Universal zachowuje programy do pracy z GPU, edytory i przeglądarki. Proponuje komunikatory, streaming i inne programy.",
        SuggestionProfile::AutoStreaming => "Auto Streaming zachowuje narzędzia streamingu i zdalnego pulpitu (OBS, Sunshine i podobne) oraz komunikatory. Proponuje przeglądarki, edytory, programy do pracy z GPU i inne.",
        SuggestionProfile::Manual => "Manual proponuje tylko przeglądarki i nierozpoznane programy GPU. Zachowuje programy do pracy z GPU, edytory, komunikatory i streaming.",
    }
}

/// Suggestion profile of the selected preset. Locked for built-in presets
/// other than Manual.
fn profile_row(dash: &Rc<Dashboard>, draft: &Settings) -> gtk::Box {
    let lang = dash.lang();
    let locked = draft.profile_locked(&draft.preset);
    let current = draft.profile();
    let control = choice(
        &SuggestionProfile::ALL.map(|p| builtin_name(p.id())),
        SuggestionProfile::ALL
            .iter()
            .position(|p| *p == current)
            .unwrap_or(4),
    );
    control.set_sensitive(!locked);
    control.update_property(&[gtk::accessible::Property::Label(lang.t("Profil sugestii"))]);
    control.connect_selected_notify({
        let weak = Rc::downgrade(dash);
        move |control| {
            if let (Some(dash), Some(&profile)) = (
                weak.upgrade(),
                SuggestionProfile::ALL.get(control.selected() as usize),
            ) {
                glib::idle_add_local_once(move || {
                    dash.edit(true, |s| {
                        s.set_profile(profile);
                    })
                });
            }
        }
    });
    let detail = format!(
        "{} {}",
        lang.t(if locked {
            "Wbudowany preset zawsze używa własnego profilu. Inny profil wybierzesz w presecie Manual lub w kopii."
        } else {
            "Profil należy tylko do tego presetu."
        }),
        lang.t(profile_summary(current))
    );
    row(lang.t("Profil sugestii"), &detail, &control)
}

/// Background suggestions of the selected preset: what to close or stop. Same
/// layout as the priority suggestions; the full reasoning stays in Preview.
fn background(dash: &Rc<Dashboard>, top: &gtk::Box) -> (gtk::Widget, Update) {
    let lang = dash.lang();
    top.add_css_class("page-top");
    let top = top.clone();
    let draft = dash.draft();
    let description = format!(
        "{} {}: {}. {}: {}.",
        lang.t("Na podstawie użycia VRAM wykrytych procesów i usług."),
        lang.t("Profil sugestii"),
        builtin_name(draft.profile().id()),
        lang.t("Próg"),
        mib(lang, Some(draft.rules().threshold_mib as i64)),
    );
    let (suggestions, search) = suggestion_panel(
        dash,
        lang.t("Propozycje działań w tle"),
        &description,
        lang.t("Szukaj procesu lub usługi"),
        open_preset_options,
    );
    let store = VirtualRows::new();
    store.view.add_css_class("rule-list");
    let weak = Rc::downgrade(dash);
    let render: Rc<dyn Fn(&Snapshot)> = Rc::new({
        let search = search.downgrade();
        let store = store.clone();
        move |snapshot: &Snapshot| {
            let (Some(dash), Some(search)) = (weak.upgrade(), search.upgrade()) else {
                return;
            };
            let query = search.text().trim().to_lowercase();
            let draft = dash.draft();
            let mut rows = vec![
                Row::fixed("setup", &top),
                Row::fixed("suggestions", &suggestions),
            ];
            if let Some(blocked) = suggestions_blocked(lang, &draft, snapshot) {
                show_search(&search, 0, &query);
                rows.push(blocked);
            } else {
                let all: Vec<_> = snapshot
                    .candidates
                    .iter()
                    .filter(|c| c.verdict == "suggest")
                    .collect();
                show_search(&search, all.len(), &query);
                let mut found = false;
                for item in all.into_iter().filter(|c| {
                    c.name.to_lowercase().contains(&query)
                        || c.unit.as_deref().is_some_and(|u| u.to_lowercase().contains(&query))
                }) {
                    found = true;
                    let candidate = item.clone();
                    let weak = weak.clone();
                    rows.push(Row::new(
                        format!("suggestion:{}", candidate.key),
                        version(&candidate),
                        move || background_row(lang, &candidate, &weak).upcast(),
                    ));
                }
                if !found {
                    rows.push(message(
                        "empty-suggestions",
                        lang.t(if query.is_empty() {
                            "Brak sugestii dla tego profilu i progu. Wszystkie decyzje zobaczysz w Podglądzie."
                        } else {
                            "Brak pasujących sugestii."
                        }),
                    ));
                }
            }
            Row::end_panel(&mut rows);
            store.update(rows);
        }
    });
    search.connect_search_changed({
        let weak = Rc::downgrade(dash);
        let render = Rc::downgrade(&render);
        move |_| {
            if let (Some(dash), Some(render)) = (weak.upgrade(), render.upgrade()) {
                render(&dash.snapshot());
            }
        }
    });
    (
        store.view.upcast(),
        Box::new(move |snapshot| render(snapshot)),
    )
}

fn candidate_kind(lang: Lang, item: &Candidate) -> &str {
    if item.kind == "app" {
        lang.t("Proces w tle")
    } else {
        lang.t(if item.scope == Some(Scope::System) {
            "Usługa systemowa"
        } else {
            "Usługa użytkownika"
        })
    }
}

/// A background suggestion in the same shape as a priority suggestion:
/// kind · VRAM · proposed action, "Add rule…" and "Exclude".
fn background_row(lang: Lang, item: &Candidate, weak: &Weak<Dashboard>) -> gtk::Box {
    let mut detail = format!(
        "{} · {}",
        candidate_kind(lang, item),
        mib(lang, Some(item.vram_mib as i64))
    );
    if let Some(action) = item.proposed {
        detail.push_str(&format!(" · {}", text::rule_action(lang, action)));
    }
    let primary = {
        let weak = weak.clone();
        let rule = proposed_rule(item);
        let add = button(lang.t("Dodaj regułę…"), move || {
            if let (Some(dash), Some(rule)) = (weak.upgrade(), rule.clone()) {
                editor::open(&dash, rule, true);
            }
        });
        add.set_sensitive(proposed_rule(item).is_some());
        add
    };
    let row = suggestion_row(
        &item.name,
        &detail,
        primary,
        Some(exclude_button(lang, &item.key, false, weak)),
    );
    row.set_tooltip_text(item.path.as_deref().or(item.unit.as_deref()).or(Some(&item.name)));
    row
}

/// The rule a suggestion proposes, ready for the editor.
fn proposed_rule(item: &Candidate) -> Option<editor::Rule> {
    if item.kind == "service" {
        item.unit.clone().map(|unit| {
            editor::Rule::Service(ServiceRule {
                unit,
                scope: item.scope.unwrap_or_default(),
                action: if item.proposed == Some("stopRestore") {
                    ServiceAction::StopRestore
                } else {
                    ServiceAction::Notify
                },
            })
        })
    } else {
        item.path.clone().map(|path| {
            editor::Rule::App(AppRule {
                executable_path: path,
                name: item.name.clone(),
                action: if item.proposed == Some("close") {
                    Action::Close
                } else {
                    Action::Notify
                },
                ..new_app()
            })
        })
    }
}

/// Excluding hides a process or service from suggestions in every preset.
fn exclude_button(lang: Lang, key: &str, excluded: bool, weak: &Weak<Dashboard>) -> gtk::Button {
    let weak = weak.clone();
    let key = key.to_owned();
    button(
        lang.t(if excluded { "Przywróć" } else { "Wyklucz" }),
        move || {
            if let Some(dash) = weak.upgrade() {
                dash.edit(false, |settings| {
                    if excluded {
                        settings.excluded.retain(|item| item != &key);
                    } else if !settings.excluded.contains(&key) {
                        settings.excluded.push(key.clone());
                    }
                });
                dash.refresh();
            }
        },
    )
}

/// What gets priority now: detected priority apps and the saved preset's
/// decision. The counterpart of the background Preview.
fn priority_preview(dash: &Rc<Dashboard>, top: &gtk::Box) -> (gtk::Widget, Update) {
    let lang = dash.lang();
    top.add_css_class("page-top");
    let top = top.clone();
    let detected = panel(
        lang.t("Co dostanie priorytet?"),
        lang.t("Podgląd pokazuje wykryte programy priorytetowe i decyzję zapisanego presetu."),
    );
    detected.add_css_class("list-panel-first");
    let store = VirtualRows::new();
    store.view.add_css_class("rule-list");
    let weak = Rc::downgrade(dash);
    (
        store.view.clone().upcast(),
        Box::new(move |snapshot| {
            let Some(dash) = weak.upgrade() else { return };
            let mut rows = vec![
                Row::fixed("setup", &top),
                Row::fixed("detected", &detected),
            ];
            if dash.draft().preset != snapshot.settings.preset {
                rows.push(message(
                    "preset-changed",
                    lang.t("Zapisz zmiany, aby zobaczyć podgląd wybranego presetu."),
                ));
            } else if !snapshot.settings.enabled {
                rows.push(message(
                    "disabled",
                    lang.t("Włącz monitorowanie w Ustawieniach, aby zobaczyć podgląd."),
                ));
            } else if snapshot.active_vips.is_empty() {
                rows.push(message(
                    "empty-detected",
                    lang.t("Brak wykrytych programów priorytetowych w bieżącym pomiarze."),
                ));
            } else {
                for vip in &snapshot.active_vips {
                    let item = vip.clone();
                    rows.push(Row::new(
                        format!("vip:{}", item.id),
                        version(&item),
                        move || {
                            let mut detail = format!(
                                "{} · VRAM {}",
                                text::source(lang, item.source),
                                mib(lang, item.gpu_mib.map(|m| m as i64))
                            );
                            if let Some(phase) = item.phase {
                                detail.push_str(&format!(" · {}", text::phase(lang, phase)));
                            }
                            detail.push('\n');
                            detail.push_str(&text::reason(lang, item.reason, item.source));
                            let state = badge(
                                if item.triggers { "VIP" } else { lang.t("Pominięto") },
                                if item.triggers { "vip" } else { "" },
                            );
                            list_row(&item.name, &detail, &state).upcast()
                        },
                    ));
                }
            }
            Row::end_panel(&mut rows);
            store.update(rows);
        }),
    )
}

fn preview(dash: &Rc<Dashboard>, top: &gtk::Box) -> (gtk::Widget, Update) {
    let lang = dash.lang();
    top.add_css_class("page-top");
    let top = top.clone();
    let candidates = panel(lang.t("Co stanie się w tle?"),
        lang.t("Podgląd pokazuje zapisane reguły dla bieżących procesów GPU i usług. Wykluczenie z sugestii dotyczy wszystkich presetów."));
    candidates.add_css_class("list-panel-first");
    let store = VirtualRows::new();
    store.view.add_css_class("rule-list");
    let weak = Rc::downgrade(dash);
    (
        store.view.clone().upcast(),
        Box::new(move |snapshot| {
            let Some(dash) = weak.upgrade() else { return };
            let draft = dash.draft();
            let mut rows = vec![
                Row::fixed("setup", &top),
                Row::fixed("candidates", &candidates),
            ];
            if draft.preset != snapshot.settings.preset {
                rows.push(message(
                    "preset-changed",
                    lang.t("Zapisz zmiany, aby zobaczyć podgląd wybranego presetu."),
                ));
            } else if snapshot.candidates.is_empty() {
                rows.push(message(
                    "empty-candidates",
                    lang.t(if snapshot.settings.enabled {
                        "Brak procesów GPU do oceny w bieżącym pomiarze."
                    } else {
                        "Włącz monitorowanie w Ustawieniach, aby zobaczyć podgląd."
                    }),
                ));
            } else {
                for item in &snapshot.candidates {
                    let excluded = draft.excluded.contains(&item.key);
                    let candidate = item.clone();
                    let weak = weak.clone();
                    rows.push(Row::new(
                        format!("candidate:{}", candidate.key),
                        format!("{}:{excluded}", version(&candidate)),
                        move || candidate_row(lang, &candidate, excluded, &weak).upcast(),
                    ));
                }
            }
            Row::end_panel(&mut rows);
            store.update(rows);
        }),
    )
}

pub(super) fn with_dash(
    dash: &Rc<Dashboard>,
    call: impl Fn(&Rc<Dashboard>) + 'static,
) -> impl Fn() + 'static {
    let dash = Rc::downgrade(dash);
    move || {
        if let Some(dash) = dash.upgrade() {
            call(&dash);
        }
    }
}

pub(super) fn update_bool(
    dash: &Rc<Dashboard>,
    active: bool,
    patch: impl Fn(&mut Settings, bool) + 'static,
) -> gtk::Switch {
    let weak = Rc::downgrade(dash);
    toggle(active, move |value| {
        if let Some(dash) = weak.upgrade() {
            dash.edit(false, |s| patch(s, value));
        }
    })
}

pub(super) fn update_int(
    dash: &Rc<Dashboard>,
    value: u64,
    min: u64,
    max: u64,
    patch: impl Fn(&mut Settings, u64) + 'static,
) -> gtk::SpinButton {
    let weak = Rc::downgrade(dash);
    number(value, min, max, move |value| {
        if let Some(dash) = weak.upgrade() {
            dash.edit(false, |s| patch(s, value));
        }
    })
}

fn current_custom(settings: &mut Settings) -> Option<&mut CustomPreset> {
    let id = settings.preset.strip_prefix("custom:")?;
    settings.custom_presets.iter_mut().find(|p| p.id == id)
}

fn app_rules(settings: &Settings) -> &[AppRule] {
    &settings.rules().app_rules
}

fn service_entries(settings: &Settings) -> &[ServiceRule] {
    &settings.rules().service_rules
}

/// Only the selected preset's own list; other presets are never touched.
fn app_rules_mut(settings: &mut Settings) -> &mut Vec<AppRule> {
    &mut settings.rules_mut().app_rules
}

fn service_rules_mut(settings: &mut Settings) -> &mut Vec<ServiceRule> {
    &mut settings.rules_mut().service_rules
}

fn custom_index(settings: &Settings) -> Option<usize> {
    let id = settings.preset.strip_prefix("custom:")?;
    settings.custom_presets.iter().position(|p| p.id == id)
}

fn scope_title(lang: Lang, draft: &Settings) -> String {
    format!(
        "{}{}{}",
        lang.t("Dotyczy tylko presetu „"),
        preset_name(draft),
        lang.t("”. Inne presety mają własne reguły i próg.")
    )
}

/// Preset ids in selector order: built-in presets, then custom ones.
fn preset_ids(settings: &Settings) -> Vec<String> {
    BUILTIN_PRESETS
        .iter()
        .map(|id| (*id).to_owned())
        .chain(
            settings
                .custom_presets
                .iter()
                .map(|p| format!("custom:{}", p.id)),
        )
        .collect()
}

fn presets(dash: &Rc<Dashboard>, draft: &Settings) -> (gtk::Box, gtk::StringList) {
    let lang = dash.lang();
    let area = vertical(8);
    let bar = horizontal(8);
    bar.append(&label(lang.t("Preset"), "strong"));
    let mut names = BUILTIN_PRESETS.map(builtin_name).to_vec();
    names.extend(draft.custom_presets.iter().map(|p| p.name.as_str()));
    let selected = custom_index(draft).map_or_else(
        || {
            BUILTIN_PRESETS
                .iter()
                .position(|&id| id == draft.preset)
                .unwrap_or(4)
        },
        |index| BUILTIN_PRESETS.len() + index,
    );
    // Keep the closed selector flexible even when a short name is later changed.
    let names = gtk::StringList::new(&names);
    let picker = choice(&[], 0);
    picker.set_model(Some(&names));
    picker.set_selected(selected as u32);
    picker.set_hexpand(true);
    picker.update_property(&[gtk::accessible::Property::Label(lang.t("Preset"))]);
    picker.connect_selected_notify({
        let weak = Rc::downgrade(dash);
        move |picker| {
            let index = picker.selected() as usize;
            if index == selected || picker.selected() == gtk::INVALID_LIST_POSITION {
                return;
            }
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                let Some(dash) = weak.upgrade() else { return };
                // Selecting a preset only changes which one is active; every
                // preset keeps its own unsaved edits in the draft.
                dash.edit(true, |s| {
                    if let Some(id) = preset_ids(s).into_iter().nth(index) {
                        s.preset = id;
                    }
                });
            });
        }
    });
    bar.append(&picker);
    bar.append(&button(
        lang.t("Utwórz kopię"),
        with_dash(dash, clone_preset),
    ));
    area.append(&bar);
    let spec = draft.effective().spec;
    let mode = if spec.manual {
        "Tryb ręczny. Rozpocznij sesję w Zasobach lub przygotuj start gry."
    } else {
        match (spec.games, spec.productive) {
            (true, true) => "Priorytet dla programów z listy. Możesz też włączyć wykrywanie gier i programów do pracy z GPU.",
            (true, false) => "Priorytet dla programów z listy. Możesz też włączyć wykrywanie gier.",
            (false, true) => "Priorytet dla programów z listy. Możesz też włączyć wykrywanie programów do pracy z GPU.",
            (false, false) => "Automatycznie tylko dla programów z listy.",
        }
    };
    let mut description = lang.t(mode).to_owned();
    if spec.streaming {
        description.push_str(lang.t(" Streaming i zdalny pulpit są chronione."));
    }
    area.append(&note(&description, "muted"));
    (area, names)
}

fn options(dash: &Rc<Dashboard>, draft: &Settings, names: gtk::StringList) -> gtk::Box {
    let page = vertical(16);
    page.append(&preset_panel(dash, draft, names));
    page.append(&suggestion_options(dash, draft));
    page
}

/// Everything that shapes this preset's suggestions, for priority apps and
/// background actions alike. "Suggestion settings" in both lists opens it.
fn suggestion_options(dash: &Rc<Dashboard>, draft: &Settings) -> gtk::Box {
    let lang = dash.lang();
    let options = panel(lang.t("Sugestie"), &scope_title(lang, draft));
    let rules = draft.rules();
    options.append(&row(
        lang.t("Pokazuj sugestie"),
        lang.t("Sugestie programów priorytetowych i działań w tle w tym presecie. Nic nie zmienia się bez Twojej reguły."),
        &update_bool(dash, rules.suggestions, |settings, value| {
            settings.rules_mut().suggestions = value;
        }),
    ));
    options.append(&row(
        lang.t("Próg sugestii programów priorytetowych (MiB)"),
        lang.t("Minimalne zużycie VRAM, od którego preset proponuje program do listy priorytetowej. Gry ze Steam i Lutris są proponowane zawsze."),
        &update_int(dash, rules.priority_threshold_mib, 0, 65_536, |settings, value| {
            settings.rules_mut().priority_threshold_mib = value;
        }),
    ));
    options.append(&row(
        lang.t("Próg sugestii w tle (MiB)"),
        lang.t("Minimalne zużycie VRAM, od którego podgląd tego presetu proponuje działanie. Wpisz 0, aby pokazać wszystkie procesy GPU."),
        &update_int(dash, rules.threshold_mib, 0, 65_536, |settings, value| {
            settings.rules_mut().threshold_mib = value;
        }),
    ));
    options.append(&profile_row(dash, draft));
    options
}

fn preset_panel(dash: &Rc<Dashboard>, draft: &Settings, names: gtk::StringList) -> gtk::Box {
    let lang = dash.lang();
    let presets = panel(lang.t("Opcje presetu"), &scope_title(lang, draft));
    let Some(index) = custom_index(draft) else {
        let reset = button(lang.t("Przywróć domyślne"), with_dash(dash, reset_preset));
        reset.set_sensitive(!draft.builtin_is_default(&draft.preset));
        presets.append(&row(
            lang.t("Ustawienia domyślne presetu"),
            lang.t("Wbudowany preset zaczyna bez reguł procesów i usług, z progiem 512 MiB. Przywrócenie usuwa tylko zmiany tego presetu."),
            &reset,
        ));
        return presets;
    };
    let current = &draft.custom_presets[index];
    let name = entry(&current.name, 64);
    name.connect_changed({
        let weak = Rc::downgrade(dash);
        move |entry| {
            if let Some(dash) = weak.upgrade() {
                dash.edit(false, |s| {
                    if let Some(preset) = current_custom(s) {
                        preset.name = entry.text().to_string();
                        names.splice(
                            (BUILTIN_PRESETS.len() + index) as u32,
                            1,
                            &[&preset.name],
                        );
                    }
                });
            }
        }
    });
    presets.append(&row(lang.t("Nazwa presetu"), "", &name));
    let base = base_choice(&current.base);
    base.connect_selected_notify({
        let weak = Rc::downgrade(dash);
        move |base| {
            if let (Some(dash), Some(key)) = (
                weak.upgrade(),
                BUILTIN_PRESETS.get(base.selected() as usize).copied(),
            ) {
                glib::idle_add_local_once(move || {
                    dash.edit(true, |s| {
                        if let (Some(preset), Some(spec)) = (current_custom(s), builtin(key)) {
                            preset.base = key.into();
                            preset.games = spec.games;
                            preset.productive = spec.productive;
                            preset.protect_streaming = spec.streaming;
                        }
                    })
                });
            }
        }
    });
    presets.append(&row(
        lang.t("Preset bazowy"),
        lang.t("Zmiana bazy resetuje poniższe trzy przełączniki. Manual wymaga ręcznego startu."),
        &base,
    ));
    type PresetFlag = (
        &'static str,
        &'static str,
        bool,
        fn(&mut CustomPreset, bool),
    );
    let flags: [PresetFlag; 3] = [
        (
            "Priorytet dla gier",
            "Steam, Proton, Lutris i rozpoznane gry.",
            current.games,
            |p, v| p.games = v,
        ),
        (
            "Priorytet dla programów do pracy z GPU",
            "Renderowanie, montaż, grafika i obliczenia GPU.",
            current.productive,
            |p, v| p.productive = v,
        ),
        (
            "Chroń streaming i zdalny pulpit",
            "Sunshine, Moonlight, Parsec i podobne nie są zamykane.",
            current.protect_streaming,
            |p, v| p.protect_streaming = v,
        ),
    ];
    for (title, detail, active, change) in flags {
        presets.append(&row(
            lang.t(title),
            lang.t(detail),
            &update_bool(dash, active, move |settings, value| {
                if let Some(preset) = current_custom(settings) {
                    change(preset, value);
                }
            }),
        ));
    }
    presets.append(&row(
        lang.t("Usunięcie presetu usunie też jego reguły."),
        "",
        &button(lang.t("Usuń preset"), with_dash(dash, remove_preset)),
    ));
    presets
}

fn base_choice(base: &str) -> gtk::DropDown {
    choice(
        &BUILTIN_PRESETS.map(builtin_name),
        BUILTIN_PRESETS
            .iter()
            .position(|&id| id == base)
            .unwrap_or(4),
    )
}

#[allow(deprecated)]
fn clone_preset(dash: &Rc<Dashboard>) {
    let lang = dash.lang();
    let draft = dash.draft();
    let modal = dialog(&dash.window, lang.t("Nowy preset własny"));
    let content = modal.content_area();
    content.append(&note(lang.t("Kopia dostaje własne kopie reguł procesów, usług, progu i przełączników presetu źródłowego. Późniejsze zmiany jednego presetu nie zmieniają drugiego. Lista priorytetowa i ochrona są wspólne."), "muted"));
    let default_name = format!(
        "{}{}",
        lang.t("Własny"),
        if draft.custom_presets.is_empty() {
            String::new()
        } else {
            format!(" {}", draft.custom_presets.len() + 1)
        }
    );
    let name = entry(&default_name, 64);
    let ids = preset_ids(&draft);
    let mut titles = BUILTIN_PRESETS.map(builtin_name).to_vec();
    titles.extend(draft.custom_presets.iter().map(|p| p.name.as_str()));
    let source = choice(
        &titles,
        ids.iter()
            .position(|id| *id == draft.preset)
            .unwrap_or(4),
    );
    content.append(&field(lang.t("Nazwa"), &name));
    content.append(&field(lang.t("Kopiuj z presetu"), &source));
    modal.add_button(lang.t("Anuluj"), gtk::ResponseType::Cancel);
    modal
        .add_button(lang.t("Utwórz"), gtk::ResponseType::Accept)
        .add_css_class("primary");
    modal.set_default_response(gtk::ResponseType::Accept);
    name.set_activates_default(true);
    let weak = Rc::downgrade(dash);
    modal.connect_response(move |modal, response| {
        if response == gtk::ResponseType::Accept {
            let value = name.text();
            if value.trim().is_empty() {
                return;
            }
            let Some(dash) = weak.upgrade() else { return };
            let Some(from) = ids.get(source.selected() as usize).cloned() else {
                return;
            };
            dash.edit(true, |s| {
                let id = glib::uuid_string_random().replace('-', "")[..16].to_owned();
                s.clone_preset(&from, &id, value.trim());
            });
        }
        modal.close();
    });
    modal.present();
}

#[allow(deprecated)]
fn reset_preset(dash: &Rc<Dashboard>) {
    let lang = dash.lang();
    let draft = dash.draft();
    let id = draft.preset.clone();
    if builtin(&id).is_none() {
        return;
    }
    let modal = dialog(
        &dash.window,
        &format!(
            "{}{}{}",
            lang.t("Przywrócić domyślne ustawienia presetu „"),
            builtin_name(&id),
            lang.t("”?")
        ),
    );
    modal.content_area().append(&note(lang.t("Reguły procesów i usług tego presetu zostaną usunięte, a próg wróci do 512 MiB. Inne presety, ich kopie i ustawienia wspólne pozostaną bez zmian. Zmiana zacznie obowiązywać po zapisaniu."), "muted"));
    modal.add_button(lang.t("Anuluj"), gtk::ResponseType::Cancel);
    modal
        .add_button(lang.t("Przywróć domyślne"), gtk::ResponseType::Accept)
        .add_css_class("danger");
    let weak = Rc::downgrade(dash);
    modal.connect_response(move |modal, response| {
        if response == gtk::ResponseType::Accept {
            if let Some(dash) = weak.upgrade() {
                dash.edit(true, |s| s.reset_builtin(&id));
            }
        }
        modal.close();
    });
    modal.present();
}

#[allow(deprecated)]
fn remove_preset(dash: &Rc<Dashboard>) {
    let lang = dash.lang();
    let draft = dash.draft();
    let Some(value) = custom(&draft).cloned() else {
        return;
    };
    let modal = dialog(
        &dash.window,
        &format!(
            "{}{}{}",
            lang.t("Usunąć preset „"),
            value.name,
            lang.t("”?")
        ),
    );
    modal.content_area().append(&note(lang.t("Jego reguły zostaną usunięte. Aktywny stanie się preset bazowy. Zmiana zacznie obowiązywać po zapisaniu."), "muted"));
    modal.add_button(lang.t("Anuluj"), gtk::ResponseType::Cancel);
    modal
        .add_button(lang.t("Usuń preset"), gtk::ResponseType::Accept)
        .add_css_class("danger");
    let weak = Rc::downgrade(dash);
    modal.connect_response(move |modal, response| {
        if response == gtk::ResponseType::Accept {
            if let Some(dash) = weak.upgrade() {
                dash.edit(true, |s| {
                    if dash.rules_section.get() == Section::Options {
                        dash.rules_section.set(Section::Priority);
                    }
                    s.preset.clone_from(&value.base);
                    s.custom_presets.retain(|p| p.id != value.id);
                });
            }
        }
        modal.close();
    });
    modal.present();
}

fn detection(dash: &Rc<Dashboard>, draft: &Settings) -> gtk::Box {
    let lang = dash.lang();
    let panel = panel(lang.t("Automatyczne wykrywanie"), lang.t("Te ustawienia są wspólne. Gra lub program spoza listy uruchomi optymalizację, jeśli pozwalają na to preset i poniższe przełączniki."));
    let steam_vip = update_bool(dash, draft.apply_preset_to_steam_games, |s, v| {
        s.apply_preset_to_steam_games = v
    });
    let lutris_vip = update_bool(dash, draft.apply_preset_to_lutris_games, |s, v| {
        s.apply_preset_to_lutris_games = v
    });
    steam_vip.set_sensitive(draft.auto_detect_steam);
    lutris_vip.set_sensitive(draft.auto_detect_lutris);
    let steam = update_bool(dash, draft.auto_detect_steam, |s, v| {
        s.auto_detect_steam = v
    });
    let lutris = update_bool(dash, draft.auto_detect_lutris, |s, v| {
        s.auto_detect_lutris = v
    });
    for (detector, dependent) in [(&steam, &steam_vip), (&lutris, &lutris_vip)] {
        let dependent = dependent.downgrade();
        detector.connect_active_notify(move |s| {
            if let Some(dependent) = dependent.upgrade() {
                dependent.set_sensitive(s.is_active());
            }
        });
    }
    let entries = [
        ("Wykrywaj gry Steam", "Rozpoznaje gry linuksowe i działające przez Protona.", steam),
        ("Nadaj priorytet grom Steam", "Także grom spoza listy priorytetowej.", steam_vip),
        ("Wykrywaj sesje Lutris", "Rozpoznaje uruchomiony wpis po tytule przekazanym przez Lutris.", lutris),
        ("Nadaj priorytet grom Lutris", "Także wpisom spoza listy priorytetowej.", lutris_vip),
        ("Nadaj priorytet programom spoza Steam i Lutris", "Gry Wine zajmujące co najmniej 256 MiB VRAM i programy produkcyjne, jeśli obejmuje je preset.",
         update_bool(dash, draft.apply_preset_to_processes, |s,v| s.apply_preset_to_processes = v)),
    ];
    for (title, detail, control) in entries {
        panel.append(&row(lang.t(title), lang.t(detail), &control));
    }
    panel
}

fn new_profile() -> Profile {
    Profile {
        id: glib::uuid_string_random().replace('-', ""),
        name: String::new(),
        executable: String::new(),
        matcher: Default::default(),
        enabled: true,
    }
}

fn new_app() -> AppRule {
    AppRule {
        id: glib::uuid_string_random().replace('-', ""),
        name: String::new(),
        executable_path: String::new(),
        action: Action::Keep,
    }
}

fn profiles(dash: &Rc<Dashboard>, draft: &Settings) -> (gtk::Box, Vec<(String, gtk::Label)>) {
    let lang = dash.lang();
    let panel = panel(
        lang.t("Moje programy priorytetowe"),
        lang.t("Lista jest wspólna dla wszystkich presetów. W trybie automatycznym każdy włączony wpis uruchamia optymalizację."),
    );
    append_action(
        &panel,
        lang.t("Dodaj program"),
        with_dash(dash, |dash| {
            editor::open(dash, editor::Rule::Vip(new_profile()), true)
        }),
    );
    if draft.profiles.is_empty() {
        empty(
            &panel,
            lang.t("Dodaj program z pliku albo wybierz go w Sugestiach."),
        );
    }
    let mut matched = Vec::new();
    for profile in &draft.profiles {
        let controls = horizontal(6);
        let detected = badge(lang.t("Wykryty"), "vip");
        controls.append(&detected);
        let id = profile.id.clone();
        matched.push((format!("profile:{id}"), detected));
        let enabled = update_bool(dash, profile.enabled, move |s, active| {
            if let Some(profile) = s.profiles.iter_mut().find(|p| p.id == id) {
                profile.enabled = active;
            }
        });
        enabled.update_property(&[gtk::accessible::Property::Label(&format!(
            "{}{}",
            lang.t("Wykrywaj "),
            profile.name
        ))]);
        controls.append(&enabled);
        let item = profile.clone();
        controls.append(&button(
            lang.t("Edytuj"),
            with_dash(dash, move |dash| {
                let profile = dash
                    .draft()
                    .profiles
                    .into_iter()
                    .find(|profile| profile.id == item.id)
                    .unwrap_or_else(|| item.clone());
                editor::open(dash, editor::Rule::Vip(profile), false);
            }),
        ));
        let name = if profile.matcher == crate::watcher::Matcher::Lutris {
            format!("Lutris · {}", profile.executable)
        } else {
            profile.executable.clone()
        };
        panel.append(&row(&profile.name, &name, &controls));
    }
    (panel, matched)
}

fn append_action(parent: &gtk::Box, text: &str, handler: impl Fn() + 'static) {
    let action = button(text, handler);
    super::panel_action(parent, &action);
}

fn append_suggestions(
    rows: &mut Vec<Row>,
    dash: &Rc<Dashboard>,
    snap: &Snapshot,
    draft: &Settings,
    query: &str,
    search: &gtk::SearchEntry,
) {
    let lang = dash.lang();
    let all: Vec<_> = snap
        .suggestions
        .iter()
        .filter(|item| {
            !draft.profiles.iter().any(|rule| {
                rule.matcher == item.matcher
                    && rule.executable.to_lowercase() == item.executable.to_lowercase()
            })
        })
        .collect();
    show_search(search, all.len(), query);
    let mut found = false;
    for suggestion in all
        .into_iter()
        .filter(|s| s.name.to_lowercase().contains(query))
    {
        found = true;
        let item = suggestion.clone();
        let weak = Rc::downgrade(dash);
        rows.push(Row::new(
            format!("suggestion:{}", item.id),
            version(&item),
            move || {
                let profile = Profile {
                    name: item.name.clone(),
                    executable: item.executable.clone(),
                    matcher: item.matcher,
                    ..new_profile()
                };
                let weak = weak.clone();
                let detail = match item.source {
                    "lutris" => "Lutris",
                    "steam" => "Steam",
                    _ => lang.t("Zużycie GPU"),
                };
                let detail = item.used_mib.map_or_else(
                    || detail.to_owned(),
                    |usage| format!("{detail} · {}", mib(lang, Some(usage as i64))),
                );
                suggestion_row(
                    &item.name,
                    &detail,
                    button(lang.t("Dodaj program"), move || {
                        if let Some(dash) = weak.upgrade() {
                            editor::open(&dash, editor::Rule::Vip(profile.clone()), true);
                        }
                    }),
                    None,
                )
                .upcast()
            },
        ));
    }
    if !found {
        rows.push(message(
            "no-suggestions",
            lang.t(if query.is_empty() {
                "Brak nowych sugestii przy tym progu."
            } else {
                "Brak pasujących sugestii."
            }),
        ));
    }
}

fn candidate_row(lang: Lang, item: &Candidate, excluded: bool, weak: &Weak<Dashboard>) -> gtk::Box {
    let kind = candidate_kind(lang, item);
    let mut detail = format!(
        "{kind} · {} · VRAM {}",
        text::role(lang, item.role),
        mib(lang, Some(item.vram_mib as i64))
    );
    if item.verdict != "protected" {
        detail.push_str(&format!(
            " · {}{}",
            lang.t("przewidywana oszczędność "),
            mib(lang, Some(item.predicted_mib as i64))
        ));
    }
    if item.history_runs > 0 {
        detail.push_str(&format!(
            " · {}{}× {}{}",
            lang.t("historia: "),
            item.history_runs,
            lang.t("śr. "),
            mib(lang, item.history_avg_mib.map(|m| m as i64))
        ));
    }
    if !item.reasons.is_empty() {
        detail.push('\n');
        detail.push_str(
            &item
                .reasons
                .iter()
                .map(|reason| text::candidate_reason(lang, reason))
                .collect::<Vec<_>>()
                .join(" · "),
        );
    }
    let verdict = lang.t(match item.verdict {
        "rule" => "Reguła",
        "suggest" => "Sugestia",
        "below" => "Poniżej progu",
        "excluded" => "Wykluczony",
        "kept" => "Zachowany przez profil",
        "protected" => "Chroniony",
        value => value,
    });
    let controls = vertical(5);
    let state = item.action.or(item.proposed).map_or_else(
        || verdict.to_owned(),
        |action| format!("{verdict} · {}", text::rule_action(lang, action)),
    );
    controls.append(&badge(
        &state,
        if matches!(item.action, Some("close" | "stopRestore")) {
            "stopped"
        } else {
            ""
        },
    ));
    let actions = horizontal(4);
    if item.verdict == "rule" {
        let weak = weak.clone();
        let item = item.clone();
        actions.append(&button(lang.t("Usuń regułę"), move || {
            if let Some(dash) = weak.upgrade() {
                dash.edit(true, |settings| {
                    if item.kind == "service" {
                        service_rules_mut(settings).retain(|rule| {
                            Some(&rule.unit) != item.unit.as_ref() || Some(rule.scope) != item.scope
                        });
                    } else {
                        app_rules_mut(settings)
                            .retain(|rule| Some(&rule.executable_path) != item.path.as_ref());
                    }
                });
            }
        }));
    } else if item.verdict != "protected" {
        if matches!(item.verdict, "suggest" | "below" | "kept") && !excluded {
            // A suggestion opens the editor with its proposed action; the
            // user still confirms it there.
            if let Some(rule) = proposed_rule(item) {
                let weak = weak.clone();
                let title = if item.proposed.is_some() {
                    "Zatwierdź…"
                } else {
                    "Dodaj regułę…"
                };
                actions.append(&button(lang.t(title), move || {
                    if let Some(dash) = weak.upgrade() {
                        editor::open(&dash, rule.clone(), true);
                    }
                }));
            }
        }
        actions.append(&exclude_button(lang, &item.key, excluded, weak));
    }
    controls.append(&actions);
    let row = list_row(&item.name, &detail, &controls);
    row.set_tooltip_text(
        item.path
            .as_deref()
            .or(item.unit.as_deref())
            .or(Some(&item.name)),
    );
    row
}

fn service_rules(dash: &Rc<Dashboard>, draft: &Settings) -> gtk::Box {
    let lang = dash.lang();
    let panel = panel(
        lang.t("Usługi podczas optymalizacji"),
        &scope_title(lang, draft),
    );
    append_action(
        &panel,
        lang.t("Dodaj usługę"),
        with_dash(dash, |dash| {
            editor::open(
                dash,
                editor::Rule::Service(ServiceRule {
                    scope: Scope::User,
                    unit: String::new(),
                    action: ServiceAction::Notify,
                }),
                true,
            )
        }),
    );
    panel.append(&row(
        lang.t("Uprawnienia usług"),
        lang.t("Usługi systemowe wymagają zgody. Stała zgoda obowiązuje we wszystkich presetach."),
        &button(lang.t("Zarządzaj…"), with_dash(dash, permissions::open)),
    ));
    let entries = service_entries(draft);

    for rule in entries {
        let controls = horizontal(6);
        controls.append(&badge(
            text::rule_action(lang, service_action(rule.action)),
            if rule.action == ServiceAction::StopRestore {
                "stopped"
            } else {
                ""
            },
        ));
        let item = rule.clone();
        controls.append(&button(
            lang.t("Edytuj"),
            with_dash(dash, move |dash| {
                editor::open(dash, editor::Rule::Service(item.clone()), false)
            }),
        ));
        let detail = format!(
            "{} · {}",
            rule.unit,
            lang.t(if rule.scope == Scope::System {
                "usługa systemowa"
            } else {
                "usługa użytkownika"
            })
        );
        panel.append(&row(unit_label(&rule.unit), &detail, &controls));
    }
    empty(&panel, lang.t(if entries.is_empty() {
        "Bez reguły Optimizer nie zatrzyma żadnej usługi."
    } else {
        "Po sesji Optimizer przywróci tylko usługi, które sam zatrzymał. Usługi sesji, D-Bus, dźwięku i sieci są chronione."
    }));
    panel
}

fn app_action(action: Action) -> &'static str {
    match action {
        Action::Keep => "keep",
        Action::Notify => "notify",
        Action::Close => "close",
    }
}

fn application_rules(dash: &Rc<Dashboard>, draft: &Settings) -> gtk::Box {
    let lang = dash.lang();
    let panel = panel(
        lang.t("Procesy podczas optymalizacji"),
        &scope_title(lang, draft),
    );
    append_action(
        &panel,
        lang.t("Dodaj proces"),
        with_dash(dash, |dash| {
            editor::open(dash, editor::Rule::App(new_app()), true)
        }),
    );
    let rules = app_rules(draft);

    for rule in rules {
        let controls = horizontal(6);
        controls.append(&badge(
            text::rule_action(lang, app_action(rule.action)),
            if rule.action == Action::Close {
                "stopped"
            } else {
                ""
            },
        ));
        let item = rule.clone();
        controls.append(&button(
            lang.t("Edytuj"),
            with_dash(dash, move |dash| {
                editor::open(dash, editor::Rule::App(item.clone()), false)
            }),
        ));
        panel.append(&row(&rule.name, &rule.executable_path, &controls));
    }
    empty(&panel, lang.t(if rules.is_empty() {
        "Bez reguły Optimizer nie zamknie żadnego procesu."
    } else {
        "Wybierz, które procesy zamknąć, a o których tylko powiadomić. Zamknięte programy uruchom ponownie ręcznie."
    }));
    panel
}

fn protected(dash: &Rc<Dashboard>, draft: &Settings) -> (gtk::Box, gtk::Box) {
    let lang = dash.lang();
    let panel = panel(
        lang.t("Chronione procesy"),
        lang.t("Zapisany preset chroni te procesy i usługi przed zatrzymaniem."),
    );
    let live = vertical(0);
    let add = vertical(8);
    add.add_css_class("panel-body");
    let chips = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .row_spacing(4)
        .column_spacing(5)
        .build();
    for item in &draft.exceptions {
        let chip = horizontal(3);
        chip.add_css_class("badge");
        chip.append(&note(item, ""));
        let value = item.clone();
        let remove = button(
            "",
            with_dash(dash, move |dash| {
                dash.edit(true, |s| s.exceptions.retain(|x| *x != value))
            }),
        );
        remove.set_icon_name("window-close-symbolic");
        remove.set_tooltip_text(Some(&format!("{}{}", lang.t("Usuń wyjątek "), item)));
        remove.add_css_class("flat");
        chip.append(&remove);
        chips.append(&chip);
    }
    if draft.exceptions.is_empty() {
        add.append(&note(lang.t("Brak własnych wyjątków."), "muted"));
    } else {
        add.append(&chips);
    }
    let input = entry("", 255);
    input.set_placeholder_text(Some(lang.t("Nazwa programu lub usługi, np. discord")));
    let add_item = {
        let input = input.downgrade();
        with_dash(dash, move |dash| {
            if let Some(input) = input.upgrade() {
                let text = input.text();
                let text = text.trim();
                if text.is_empty() {
                    return;
                }
                dash.edit(true, |s| {
                    let current = &mut s.exceptions;
                    if !current
                        .iter()
                        .any(|item| item.to_lowercase() == text.to_lowercase())
                    {
                        current.push(text.into());
                    }
                });
            }
        })
    };
    let controls = horizontal(6);
    controls.append(&input);
    let add_item = Rc::new(add_item);
    input.connect_activate({
        let add_item = add_item.clone();
        move |_| add_item()
    });
    controls.append(&button(lang.t("Dodaj"), move || add_item()));
    add.append(&controls);
    let content = vertical(16);
    let exceptions = super::panel(
        lang.t("Twoje wyjątki"),
        lang.t("Dotyczy wszystkich presetów. Wyjątek nigdy nie zostanie zamknięty ani zatrzymany, także gdy preset ma dla niego regułę."),
    );
    exceptions.append(&add);
    content.append(&exceptions);
    panel.append(&live);
    content.append(&panel);
    (content, live)
}

fn render_protection(lang: Lang, panel: &gtk::Box, view: &View) {
    clear(panel);
    for group in &view.builtin {
        panel.append(&row(
            text::protection_group(lang, group.id),
            &group.names.join(", "),
            &badge(lang.t("Wbudowane"), ""),
        ));
    }
    panel.append(&row(
        lang.t("Procesy innych użytkowników i aktywne programy priorytetowe"),
        lang.t("Obejmuje też powiązane procesy podrzędne i nadrzędne."),
        &badge(lang.t("Zawsze"), ""),
    ));
    if !view.streaming.is_empty() {
        panel.append(&row(
            lang.t("Streaming i zdalny pulpit"),
            &view.streaming.join(", "),
            &badge(lang.t("Aktywny preset"), ""),
        ));
    }
    if !view.dynamic.is_empty() {
        let details = view
            .dynamic
            .iter()
            .map(|item| {
                format!(
                    "{}{} · {}",
                    item.name,
                    item.pid.map_or_else(String::new, |p| format!(" · PID {p}")),
                    text::protection(lang, item.reason)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        panel.append(&row(lang.t("Teraz chronione"), &details, &horizontal(0)));
    }
}

fn list_row(title: &str, detail: &str, action: &impl IsA<gtk::Widget>) -> gtk::Box {
    let result = row(title, detail, action);
    result.add_css_class("panel");
    result.add_css_class("list-panel-row");
    result
}

fn message(key: &str, detail: &str) -> Row {
    let detail = detail.to_owned();
    Row::new(key, detail.clone(), move || {
        let text = note(&detail, "muted");
        text.add_css_class("panel-body");
        text.add_css_class("list-panel-row");
        text.upcast()
    })
}

fn unit_label(name: &str) -> &str {
    name.strip_suffix(".service").unwrap_or(name)
}
