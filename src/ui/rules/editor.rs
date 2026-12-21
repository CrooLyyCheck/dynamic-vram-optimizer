#![allow(deprecated)] // GtkDialog provides keyboard/default-response handling on GTK 4.14.

use super::{app_rules_mut, service_rules_mut, unit_label};
use crate::{
    text::{self, Lang},
    ui::{browse, button, choice, dialog, entry, field, horizontal, note, Dashboard},
    watcher::{
        valid_unit, Action, AppRule, Matcher, Profile, Scope, ServiceAction, ServiceRule, Settings,
    },
};
use gtk::prelude::*;
use std::{collections::BTreeMap, path::Path, rc::Rc};

#[derive(Clone)]
pub(super) enum Rule {
    Vip(Profile),
    App(AppRule),
    Service(ServiceRule),
}

pub(super) fn open(dash: &Rc<Dashboard>, rule: Rule, fresh: bool) {
    let lang = dash.lang();
    let (title, description) = match &rule {
        Rule::Vip(_) => ("Program priorytetowy", "Program lub wpis Lutris z listy wspólnej dla wszystkich presetów."),
        Rule::App(_) => ("Proces w tle", "Wybierz dokładny plik wykonywalny aplikacji."),
        Rule::Service(_) => ("Usługa w tle", "Jednostka systemd użytkownika lub systemu. Optimizer przywróci tylko instancję, którą sam zatrzymał."),
    };
    let form = dialog(&dash.window, lang.t(title));
    form.content_area()
        .append(&note(lang.t(description), "muted"));
    if !matches!(rule, Rule::Vip(_)) {
        form.content_area()
            .append(&note(&super::scope_title(lang, &dash.draft()), "strong"));
    }
    let error = note("", "error");
    error.set_visible(false);
    form.content_area().append(&error);
    let load: Reader = match rule.clone() {
        Rule::Vip(item) => vip_form(&form, lang, item, &error),
        Rule::App(item) => app_form(dash, &form, lang, item, &error),
        Rule::Service(item) => service_form(dash, &form, lang, item),
    };
    if !fresh {
        form.add_button(lang.t("Usuń"), gtk::ResponseType::Other(1));
    }
    form.add_button(lang.t("Anuluj"), gtk::ResponseType::Cancel);
    form.add_button(lang.t("Zastosuj"), gtk::ResponseType::Accept)
        .add_css_class("primary");
    form.set_default_response(gtk::ResponseType::Accept);
    let weak = Rc::downgrade(dash);
    form.connect_response(move |form, response| {
        let Some(dash) = weak.upgrade() else {
            form.close();
            return;
        };
        match response {
            gtk::ResponseType::Accept => match load() {
                Ok(updated) => {
                    dash.edit(true, |s| apply(s, updated, (!fresh).then_some(&rule)));
                    form.close();
                }
                Err(message) => {
                    error.set_text(lang.t(message));
                    error.set_visible(true);
                }
            },
            gtk::ResponseType::Other(1) => remove(&dash, form, rule.clone()),
            _ => form.close(),
        }
    });
    form.present();
}

fn apply(settings: &mut Settings, updated: Rule, previous: Option<&Rule>) {
    match updated {
        Rule::Vip(new) => {
            if let Some(value) = settings
                .profiles
                .iter_mut()
                .find(|value| value.id == new.id)
            {
                *value = new;
            } else {
                settings.profiles.push(new);
            }
        }
        Rule::App(new) => {
            let rules = app_rules_mut(settings);
            if let Some(value) = rules.iter_mut().find(|value| value.id == new.id) {
                *value = new;
            } else {
                rules.push(new);
            }
        }
        Rule::Service(new) => {
            let rules = service_rules_mut(settings);
            rules.retain(|rule| {
                !same_unit(rule, &new)
                    && !matches!(previous, Some(Rule::Service(old)) if same_unit(rule, old))
            });
            rules.push(new);
        }
    }
}

fn same_unit(a: &ServiceRule, b: &ServiceRule) -> bool {
    a.unit == b.unit && a.scope == b.scope
}

fn remove(dash: &Rc<Dashboard>, parent: &gtk::Dialog, rule: Rule) {
    let lang = dash.lang();
    let modal = dialog(&dash.window, lang.t("Usunąć regułę?"));
    modal.set_transient_for(Some(parent));
    modal.content_area().append(&note(
        lang.t("Zmiana zacznie obowiązywać po zapisaniu reguł."),
        "muted",
    ));
    modal.add_button(lang.t("Anuluj"), gtk::ResponseType::Cancel);
    modal
        .add_button(lang.t("Usuń regułę"), gtk::ResponseType::Accept)
        .add_css_class("danger");
    let dash = Rc::downgrade(dash);
    let parent = parent.downgrade();
    modal.connect_response(move |modal, result| {
        modal.close();
        if result == gtk::ResponseType::Accept {
            if let Some(dash) = dash.upgrade() {
                dash.edit(true, |settings| match &rule {
                    Rule::Vip(item) => settings.profiles.retain(|p| p.id != item.id),
                    Rule::App(item) => app_rules_mut(settings).retain(|p| p.id != item.id),
                    Rule::Service(item) => {
                        service_rules_mut(settings).retain(|p| !same_unit(p, item))
                    }
                });
            }
            if let Some(parent) = parent.upgrade() {
                parent.close();
            }
        }
    });
    modal.present();
}

type Reader = Box<dyn Fn() -> Result<Rule, &'static str>>;

fn vip_form(form: &gtk::Dialog, lang: Lang, original: Profile, error: &gtk::Label) -> Reader {
    let content = form.content_area();
    let name = entry(&original.name, 128);
    name.set_activates_default(true);
    content.append(&field(lang.t("Nazwa"), &name));
    let matcher = choice(
        &[
            lang.t("Nazwa pliku wykonywalnego"),
            lang.t("Tytuł wpisu Lutris"),
        ],
        usize::from(original.matcher == Matcher::Lutris),
    );
    content.append(&field(lang.t("Dopasuj według"), &matcher));
    let executable = entry(&original.executable, 255);
    executable.set_activates_default(true);
    let controls = horizontal(6);
    controls.append(&executable);
    let pick = file_button(form, lang, &name, &executable, error, true);
    controls.append(&pick);
    let field_label = note(lang.t(match_label(original.matcher)), "strong");
    content.append(&field_label);
    content.append(&controls);
    pick.set_visible(original.matcher != Matcher::Lutris);
    matcher.connect_selected_notify({
        let text = executable.downgrade();
        let pick = pick.downgrade();
        let label = field_label.downgrade();
        move |matcher| {
            let matcher = if matcher.selected() == 0 {
                Matcher::Executable
            } else {
                Matcher::Lutris
            };
            if let Some(text) = text.upgrade() {
                text.set_text("");
            }
            if let Some(label) = label.upgrade() {
                label.set_text(lang.t(match_label(matcher)));
            }
            if let Some(pick) = pick.upgrade() {
                pick.set_visible(matcher == Matcher::Executable);
            }
        }
    });
    Box::new(move || {
        let title = name.text().trim().to_owned();
        if title.is_empty() {
            return Err("Nazwa");
        }
        let value = executable.text().trim().to_owned();
        let mode = if matcher.selected() == 0 {
            Matcher::Executable
        } else {
            Matcher::Lutris
        };
        if !valid_match(&value, mode) {
            return Err("Wpisz dokładny tytuł Lutris lub nazwę pliku bez ścieżki.");
        }
        Ok(Rule::Vip(Profile {
            name: title,
            executable: value,
            matcher: mode,
            ..original.clone()
        }))
    })
}

fn match_label(matcher: Matcher) -> &'static str {
    if matcher == Matcher::Lutris {
        "Tytuł wpisu Lutris"
    } else {
        "Nazwa pliku wykonywalnego"
    }
}

fn valid_match(value: &str, mode: Matcher) -> bool {
    !value.is_empty()
        && !value.chars().any(char::is_control)
        && (mode == Matcher::Lutris || !value.contains(['\\', '/', '*', '?']))
}

fn valid_path(path: &str) -> bool {
    path.starts_with('/') && path != "/" && !path.chars().any(char::is_control)
}

fn app_form(
    dash: &Dashboard,
    form: &gtk::Dialog,
    lang: Lang,
    original: AppRule,
    error: &gtk::Label,
) -> Reader {
    let content = form.content_area();
    let name = entry(&original.name, 128);
    name.set_activates_default(true);
    content.append(&field(lang.t("Nazwa"), &name));
    let path = entry(&original.executable_path, 4096);
    path.set_activates_default(true);
    let processes: BTreeMap<_, _> = dash
        .snapshot()
        .processes
        .into_iter()
        .filter(|item| item.may_close && item.status != "stopped")
        .filter_map(|item| item.executable_path.map(|path| (path, item.name)))
        .collect();
    if !processes.is_empty() {
        let processes: Vec<_> = processes.into_iter().collect();
        let labels: Vec<_> = std::iter::once(lang.t("Wybierz proces…").to_owned())
            .chain(
                processes
                    .iter()
                    .map(|(path, name)| format!("{name} · {path}")),
            )
            .collect();
        let dropdown = choice(&labels.iter().map(String::as_str).collect::<Vec<_>>(), 0);
        dropdown.set_enable_search(true);
        dropdown.connect_selected_notify({
            let path = path.downgrade();
            let name = name.downgrade();
            move |control| {
                if let (Some((chosen, _)), Some(path), Some(name)) = (
                    control
                        .selected()
                        .checked_sub(1)
                        .and_then(|i| processes.get(i as usize)),
                    path.upgrade(),
                    name.upgrade(),
                ) {
                    apply_path(chosen, &name, &path, false);
                }
            }
        });
        content.append(&field(lang.t("Proces z bieżącego pomiaru"), &dropdown));
    }
    let controls = horizontal(6);
    controls.append(&path);
    controls.append(&file_button(form, lang, &name, &path, error, false));
    content.append(&field(lang.t("Pełna ścieżka do pliku"), &controls));
    let choices = [Action::Keep, Action::Notify, Action::Close];
    let action = choice(
        &["keep", "notify", "close"].map(|key| text::rule_action(lang, key)),
        choices
            .iter()
            .position(|&a| a == original.action)
            .unwrap_or_default(),
    );
    content.append(&field(lang.t("Co zrobić podczas optymalizacji?"), &action));
    let warning = note(
        lang.t("Zamknięcie może przerwać pracę i spowodować utratę niezapisanych zmian."),
        "error",
    );
    warning.set_visible(original.action == Action::Close);
    content.append(&warning);
    action.connect_selected_notify({
        let warning = warning.downgrade();
        move |control| {
            if let Some(warning) = warning.upgrade() {
                warning.set_visible(control.selected() == 2);
            }
        }
    });
    Box::new(move || {
        let title = name.text().trim().to_owned();
        if title.is_empty() {
            return Err("Nazwa");
        }
        let value = path.text().trim().to_owned();
        if !valid_path(&value) {
            return Err("Wybierz plik wykonywalny albo podaj pełną ścieżkę.");
        }
        Ok(Rule::App(AppRule {
            name: title,
            executable_path: value,
            action: choices[action.selected() as usize],
            ..original.clone()
        }))
    })
}

fn service_form(dash: &Dashboard, form: &gtk::Dialog, lang: Lang, original: ServiceRule) -> Reader {
    let content = form.content_area();
    let unit = entry(&original.unit, 256);
    unit.set_placeholder_text(Some("example.service"));
    unit.set_activates_default(true);
    let scope = choice(
        &[lang.t("Użytkownika"), lang.t("Systemowa")],
        usize::from(original.scope == Scope::System),
    );
    let snap = dash.snapshot();
    let detected: BTreeMap<_, _> = snap
        .processes
        .into_iter()
        .filter_map(|p| p.unit)
        .filter_map(|key| {
            let (scope, unit) = key.split_once(':')?;
            ((scope == "user" || scope == "system") && valid_unit(unit))
                .then(|| (key.clone(), (scope == "system", unit.to_owned())))
        })
        .chain(
            snap.services
                .into_iter()
                .map(|p| (p.id, (p.scope == Scope::System, p.unit))),
        )
        .collect();
    if !detected.is_empty() {
        let detected: Vec<_> = detected.into_values().collect();
        let options: Vec<_> = std::iter::once(lang.t("Wybierz usługę…").to_owned())
            .chain(detected.iter().map(|(system, name)| {
                format!(
                    "{} · {}",
                    unit_label(name),
                    lang.t(if *system { "systemowa" } else { "użytkownika" })
                )
            }))
            .collect();
        let dropdown = choice(&options.iter().map(String::as_str).collect::<Vec<_>>(), 0);
        dropdown.set_enable_search(true);
        dropdown.connect_selected_notify({
            let unit = unit.downgrade();
            let scope = scope.downgrade();
            move |control| {
                if let (Some((system, selected)), Some(unit), Some(scope)) = (
                    control
                        .selected()
                        .checked_sub(1)
                        .and_then(|i| detected.get(i as usize)),
                    unit.upgrade(),
                    scope.upgrade(),
                ) {
                    unit.set_text(selected);
                    scope.set_selected(u32::from(*system));
                }
            }
        });
        content.append(&field(lang.t("Wykryta usługa"), &dropdown));
    }
    content.append(&field(lang.t("Pełna nazwa usługi"), &unit));
    content.append(&field(lang.t("Typ usługi"), &scope));
    let actions = [
        ServiceAction::Keep,
        ServiceAction::Notify,
        ServiceAction::StopRestore,
    ];
    let action = choice(
        &["keep", "notify", "stopRestore"].map(|key| text::rule_action(lang, key)),
        actions
            .iter()
            .position(|&a| a == original.action)
            .unwrap_or_default(),
    );
    content.append(&field(lang.t("Co zrobić podczas optymalizacji?"), &action));
    let warning = note(lang.t("W sekcji Usługi otwórz Uprawnienia usług, aby zezwolić na zatrzymanie raz na sesję lub na stałe."), "error");
    warning.set_visible(scope.selected() == 1 && action.selected() == 2);
    content.append(&warning);
    for dropdown in [&scope, &action] {
        let scope = scope.downgrade();
        let action = action.downgrade();
        let warning = warning.downgrade();
        dropdown.connect_selected_notify(move |_| {
            if let (Some(scope), Some(action), Some(warning)) =
                (scope.upgrade(), action.upgrade(), warning.upgrade())
            {
                warning.set_visible(scope.selected() == 1 && action.selected() == 2);
            }
        });
    }
    Box::new(move || {
        let value = unit.text().trim().to_owned();
        if !valid_unit(&value) {
            return Err("Podaj pełną nazwę jednostki, np. plasmazones.service.");
        }
        let manager = if scope.selected() == 1 {
            Scope::System
        } else {
            Scope::User
        };
        Ok(Rule::Service(ServiceRule {
            unit: value,
            scope: manager,
            action: actions[action.selected() as usize],
        }))
    })
}

fn file_button(
    form: &gtk::Dialog,
    lang: Lang,
    name: &gtk::Entry,
    input: &gtk::Entry,
    error: &gtk::Label,
    basename: bool,
) -> gtk::Button {
    let form = form.downgrade();
    let name = name.downgrade();
    let input = input.downgrade();
    let error = error.downgrade();
    button(lang.t("Wybierz"), move || {
        let Some(form) = form.upgrade() else { return };
        let (name, input, error) = (name.clone(), input.clone(), error.clone());
        browse(&form, lang.t("Wybierz plik wykonywalny"), move |result| {
            let (Some(name), Some(input), Some(error)) =
                (name.upgrade(), input.upgrade(), error.upgrade())
            else {
                return;
            };
            match result {
                Ok(Some(file)) => {
                    apply_path(&file, &name, &input, basename);
                    error.set_visible(false);
                }
                Ok(None) => {}
                Err(message) => {
                    error.set_text(&message);
                    error.set_visible(true);
                }
            }
        });
    })
}

fn apply_path(path: &str, name: &gtk::Entry, input: &gtk::Entry, basename: bool) {
    let filename = Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if name.text().is_empty() {
        name.set_text(filename);
    }
    input.set_text(if basename { filename } else { path });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editor_accepts_full_paths_and_exact_matchers() {
        assert!(valid_path("/opt/Some Name/game"));
        assert!(!valid_path("/"));
        assert!(!valid_path("relative/game"));
        assert!(valid_match("A Game.exe", Matcher::Executable));
        assert!(!valid_match("/opt/A Game.exe", Matcher::Executable));
        assert!(!valid_match("*.exe", Matcher::Executable));
        assert!(valid_match("Wine / My entry", Matcher::Lutris));
    }
    #[test]
    fn services_require_a_safe_systemd_service_name() {
        assert!(valid_unit("plasma-zones@work.1.service"));
        assert!(valid_unit("app:gpu_notify.service"));
        assert!(!valid_unit("-x.service"));
        assert!(!valid_unit("foo.scope"));
        assert!(!valid_unit("foo bar.service"));
        assert!(!valid_unit("Ż.service"));
    }
    #[test]
    fn editing_a_service_replaces_both_old_and_duplicate_keys() {
        let mut settings = Settings::default();
        let mk = |unit: &str, scope| ServiceRule {
            unit: unit.into(),
            scope,
            action: ServiceAction::Notify,
        };
        let old = mk("old.service", Scope::User);
        let new = mk("new.service", Scope::System);
        settings.preset = "autoGaming".into();
        settings.rules_mut().service_rules =
            vec![old.clone(), new.clone(), mk("other.service", Scope::System)];
        apply(
            &mut settings,
            Rule::Service(new.clone()),
            Some(&Rule::Service(old)),
        );
        assert_eq!(settings.rules().service_rules.len(), 2);
        assert!(settings.rules_of("autoProductive").unwrap().service_rules.is_empty());
        assert!(settings
            .rules()
            .service_rules
            .iter()
            .any(|rule| same_unit(rule, &new)));
    }
}
