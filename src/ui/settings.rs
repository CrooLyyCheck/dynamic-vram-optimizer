use super::{
    badge, button, choice, copy,
    dashboard::Update,
    empty, entry, field, horizontal, label,
    list::{Row, VirtualRows},
    note, panel,
    resources::version,
    row,
    rules::{update_bool, update_int},
    toggle, vertical, Dashboard,
};
use crate::{
    launcher,
    preferences::{self, Theme},
    text::{self, mib, Lang},
    watcher::{Scope, ServiceAction, Settings, Snapshot},
};
use gtk::{glib, prelude::*};
use std::rc::Rc;

pub(super) fn preferences(dash: &Rc<Dashboard>, header: &gtk::Box) -> (gtk::Widget, Update) {
    let lang = dash.lang();
    let draft = dash.draft();
    let content = vertical(16);
    content.add_css_class("page");
    content.append(header);
    content.append(&note(
        lang.t("Te ustawienia dotyczą całej aplikacji i wszystkich presetów. Reguły wybranego presetu ustawisz w Regułach."),
        "muted",
    ));

    let appearance = panel(lang.t("Wygląd i język"), lang.t("Dotyczy wszystkich presetów."));
    let themes = [Theme::System, Theme::Dark, Theme::Light];
    let theme = choice(
        &[lang.t("Systemowa"), lang.t("Ciemny"), lang.t("Jasny")],
        themes
            .iter()
            .position(|theme| *theme == dash.state().theme.get())
            .unwrap_or_default(),
    );
    theme.connect_selected_notify({
        let weak = Rc::downgrade(dash);
        move |control| {
            if let (Some(dash), Some(value)) =
                (weak.upgrade(), themes.get(control.selected() as usize))
            {
                if let Err(error) = dash.state().set_theme(*value) {
                    dash.feedback(&error, true);
                }
            }
        }
    });
    appearance.append(&row(lang.t("Motyw"), "", &theme));
    let language = choice(&["Polski", "English"], usize::from(lang == Lang::En));
    language.connect_selected_notify({
        let weak = Rc::downgrade(dash);
        move |control| {
            if let Some(dash) = weak.upgrade() {
                let language = if control.selected() == 0 {
                    Lang::Pl
                } else {
                    Lang::En
                };
                match dash.state().set_lang(language) {
                    Ok(()) => {
                        glib::idle_add_local_once(move || dash.build_page(true));
                    }
                    Err(error) => dash.feedback(&error, true),
                }
            }
        }
    });
    let widths = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    widths.add_widget(&theme);
    widths.add_widget(&language);
    appearance.append(&row(lang.t("Język"), "", &language));
    content.append(&appearance);
    content.append(&watcher(dash, &draft));

    content.append(&integration(dash));

    let application = panel(lang.t("Aplikacja"), lang.t("Dotyczy wszystkich presetów."));
    let start = toggle(preferences::autostart(), {
        let weak = Rc::downgrade(dash);
        move |active| {
            if let Some(dash) = weak.upgrade() {
                let result = preferences::set_autostart(active);
                if let Err(error) = result {
                    dash.feedback(&error, true);
                } else {
                    dash.feedback(
                        lang.t(if active {
                            "Autostart włączony."
                        } else {
                            "Autostart wyłączony."
                        }),
                        false,
                    );
                }
            }
        }
    });
    application.append(&row(
        lang.t("Uruchamiaj po zalogowaniu"),
        lang.t("Uruchamia Optimizer w zasobniku systemowym."),
        &start,
    ));
    content.append(&application);
    (content.upcast(), Box::new(|_| {}))
}

fn watcher(dash: &Rc<Dashboard>, draft: &Settings) -> gtk::Box {
    let lang = dash.lang();
    let panel = panel(
        lang.t("Monitorowanie"),
        lang.t("Dotyczy wszystkich presetów, także własnych."),
    );
    panel.append(&row(
        lang.t("Włącz monitorowanie"),
        lang.t("Monitoruje procesy także po zamknięciu panelu."),
        &update_bool(dash, draft.enabled, |s, v| s.enabled = v),
    ));
    for (title, detail, unit, input) in [
        (
            "Częstotliwość pomiarów",
            "Co ile sekund sprawdzać procesy i zużycie VRAM.",
            "s",
            update_int(dash, draft.interval_seconds, 1, 60, |s, v| {
                s.interval_seconds = v
            }),
        ),
        (
            "Limit przygotowania startu",
            "Ile sekund czekać na zwolnienie pamięci przed startem gry.",
            "s",
            update_int(dash, draft.prepare_timeout_seconds, 3, 120, |s, v| {
                s.prepare_timeout_seconds = v
            }),
        ),
        (
            "Ostrzegaj, gdy wolna pamięć VRAM spadnie poniżej",
            "Ustaw 0, aby wyłączyć powiadomienie.",
            "MiB",
            update_int(dash, draft.alert_below_mib, 0, 1_048_576, |s, v| {
                s.alert_below_mib = v
            }),
        ),
    ] {
        let controls = horizontal(5);
        controls.append(&input);
        controls.append(&label(unit, "muted"));
        panel.append(&row(lang.t(title), lang.t(detail), &controls));
    }
    panel
}

fn integration(dash: &Rc<Dashboard>) -> gtk::Box {
    let lang = dash.lang();
    let config = dash.draft();
    let info = launcher::integration(dash.state().socket.is_some());
    let panel = panel(
        lang.t("Uruchamianie gier ze Steam i Lutris"),
        lang.t("Przygotowanie pamięci przed startem gry we wszystkich presetach."),
    );
    let consent = update_bool(dash, config.launcher_integration, |s, v| {
        s.launcher_integration = v
    });
    panel.append(&row(
        lang.t("Zezwól na przygotowanie pamięci przed startem"),
        lang.t("Bez tej zgody polecenie kończy się od razu i gra startuje bez przygotowania."),
        &consent,
    ));
    if let (Some(lutris), Some(steam)) = (info.lutris, info.steam) {
        for (title, command) in [
            (
                "Lutris · Konfiguracja → Opcje systemu → Skrypt przed uruchomieniem",
                lutris,
            ),
            ("Steam · Właściwości gry → Opcje uruchamiania", steam),
        ] {
            let controls = horizontal(6);
            let value = entry(&command, 0);
            value.set_editable(false);
            controls.append(&value);
            let copy_button = gtk::Button::with_label(lang.t("Kopiuj"));
            copy_button.connect_clicked(move |button| {
                copy(&command);
                button.set_label(lang.t("Skopiowano"));
            });
            controls.append(&copy_button);
            let field = field(lang.t(title), &controls);
            field.add_css_class("panel-body");
            panel.append(&field);
        }
        empty(&panel, lang.t("W Lutris włącz też „Czekaj na zakończenie skryptu przed uruchomieniem”. Polecenie czeka najwyżej na limit przygotowania, a gdy Optimizer nie działa, kończy się natychmiast. Etykietę możesz nadać opcją --label \"Nazwa\"."));
        if !info.appimage {
            empty(&panel, lang.t("Aplikacja nie działa z pliku AppImage. Polecenie wskazuje bieżący plik programu."));
        }
        if !info.listening {
            empty(
                &panel,
                lang.t("Gniazdo integracji nie jest aktywne w tej instancji."),
            );
        }
    } else {
        empty(&panel, lang.t("Nie udało się ustalić ścieżki aplikacji."));
    }
    panel
}

pub(super) fn service_action(action: ServiceAction) -> &'static str {
    match action {
        ServiceAction::Keep => "keep",
        ServiceAction::Notify => "notify",
        ServiceAction::StopRestore => "stopRestore",
    }
}

pub(super) fn services(dash: &Rc<Dashboard>, header: &gtk::Box) -> (gtk::Widget, Update) {
    let lang = dash.lang();
    let live_label = panel(lang.t("Usługi systemd"), lang.t("Usługi z regułą w aktywnym presecie oraz usługi zatrzymane przez Optimizer, które czekają na przywrócenie."));
    let top = vertical(16);
    top.add_css_class("page-top");
    live_label.add_css_class("panel-start");
    top.append(header);
    top.append(&live_label);
    let events = panel(lang.t("Dziennik zdarzeń"), "");
    events.add_css_class("list-panel-first");
    let keys = ["all", "info", "success", "notice", "warning", "error"];
    let labels = [
        "Wszystkie zdarzenia",
        "Informacja",
        "Wykonano",
        "Powiadomienie",
        "Ostrzeżenie",
        "Błąd",
    ];
    let filter = choice(&labels.map(|title| lang.t(title)), 0);
    super::panel_action(&events, &filter);

    let store = VirtualRows::new();
    let render: Rc<dyn Fn(&Snapshot)> = Rc::new({
        let filter = filter.downgrade();
        let store = store.clone();
        move |snapshot: &Snapshot| {
            let Some(filter) = filter.upgrade() else {
                return;
            };
            let mut rows = vec![Row::fixed("top", &top)];
            for service in &snapshot.services {
                let item = service.clone();
                rows.push(Row::new(
                    format!("service:{}", item.id),
                    version(&item),
                    move || {
                        let info = format!(
                            "{} · {} · {}",
                            item.unit,
                            lang.t(if item.scope == Scope::System {
                                "systemowa"
                            } else {
                                "użytkownika"
                            }),
                            text::rule_action(lang, service_action(item.rule))
                        );
                        let state = horizontal(6);
                        if item.owned {
                            state.append(&badge(lang.t("Zatrzymana przez Optimizer"), "stopped"));
                        }
                        state.append(&badge(
                            lang.t(if !item.available {
                                "Niedostępna"
                            } else if item.active {
                                "Aktywna"
                            } else if item.state == "failed" {
                                "Błąd usługi"
                            } else {
                                "Zatrzymana"
                            }),
                            if item.active { "ready" } else { "" },
                        ));
                        let widget = row(&item.name, &info, &state);
                        widget.set_tooltip_text(Some(&item.id));
                        widget.add_css_class("panel");
                        widget.add_css_class("list-panel-row");
                        widget.upcast()
                    },
                ));
            }
            if snapshot.services.is_empty() {
                rows.push(info(
                    "no-services",
                    lang.t("Dodaj usługę w Regułach. Wybierz Działania w tle, a następnie Usługi."),
                ));
            }
            Row::end_panel(&mut rows);
            rows.push(Row::fixed("events", &events));
            let selection = filter.selected() as usize;
            let selected = keys.get(selection).copied().unwrap_or("all");
            let mut duplicates = std::collections::HashMap::<_, usize>::new();
            for event in snapshot
                .events
                .iter()
                .filter(|event| selected == "all" || selected == event.severity)
            {
                let key = format!(
                    "event:{}:{}:{}",
                    event.timestamp, event.severity, event.message
                );
                let duplicate = duplicates.entry(key.clone()).or_default();
                let id = format!("{key}:{duplicate}");
                *duplicate += 1;
                let event = event.clone();
                rows.push(Row::new(id, version(&event), move || {
                    let detail = glib::DateTime::from_unix_local(event.timestamp as i64)
                        .and_then(|d| d.format("%H:%M:%S"))
                        .map(|d| d.to_string())
                        .unwrap_or_default();
                    let severity = keys
                        .iter()
                        .position(|value| *value == event.severity)
                        .map_or_else(|| event.severity.as_str(), |i| lang.t(labels[i]));
                    let message = if lang == Lang::En && !event.message_en.is_empty() {
                        &event.message_en
                    } else {
                        &event.message
                    };
                    let widget = row(
                        message,
                        &detail,
                        &badge(
                            severity,
                            if event.severity == "error" {
                                "error"
                            } else {
                                ""
                            },
                        ),
                    );
                    widget.add_css_class("panel");
                    widget.add_css_class("list-panel-row");
                    widget.upcast()
                }));
            }
            if duplicates.is_empty() {
                rows.push(info(
                    "no-events",
                    lang.t("Brak zdarzeń dla wybranego filtra."),
                ));
            }
            Row::end_panel(&mut rows);
            store.update(rows);
        }
    });
    filter.connect_selected_notify({
        let dash = Rc::downgrade(dash);
        let render = Rc::downgrade(&render);
        move |_| {
            if let (Some(dash), Some(render)) = (dash.upgrade(), render.upgrade()) {
                render(&dash.snapshot());
            }
        }
    });
    (
        store.view.upcast(),
        Box::new(move |snapshot| render(snapshot)),
    )
}

fn info(key: &str, detail: &str) -> Row {
    let detail = detail.to_owned();
    Row::new(key, detail.clone(), move || {
        let label = note(&detail, "muted");
        label.add_css_class("panel-body");
        label.add_css_class("list-panel-row");
        label.upcast()
    })
}

pub(super) fn about(dash: &Rc<Dashboard>, header: &gtk::Box) -> (gtk::Widget, Update) {
    let lang = dash.lang();
    let content = vertical(16);
    content.add_css_class("page");
    content.append(header);
    let diagnostics = panel(
        lang.t("Diagnostyka"),
        lang.t("Dołącz te informacje do zgłoszenia błędu."),
    );
    let (os, kernel) = preferences::diagnostics();
    let vram = label(lang.t("Niedostępne"), "");
    let fields = [
        ("Wersja", label(env!("CARGO_PKG_VERSION"), "")),
        ("System", note(&os, "")),
        ("Jądro", label(&kernel, "")),
        ("Architektura", label(std::env::consts::ARCH, "")),
        ("VRAM", vram.clone()),
    ];
    for (title, value) in &fields {
        diagnostics.append(&row(lang.t(title), "", value));
    }
    let report = entry("", 0);
    report.set_editable(false);
    report.update_property(&[gtk::accessible::Property::Label(
        lang.t("Raport diagnostyczny"),
    )]);
    let command = horizontal(8);
    command.add_css_class("panel-body");
    command.append(&report);
    command.append(&button(lang.t("Kopiuj raport"), {
        let report = report.downgrade();
        let dash = Rc::downgrade(dash);
        move || {
            if let Some(report) = report.upgrade() {
                copy(&report.text());
                if let Some(dash) = dash.upgrade() {
                    dash.feedback(lang.t("Raport skopiowany."), false);
                }
            }
        }
    }));
    diagnostics.append(&command);
    content.append(&diagnostics);
    let support = panel(
        lang.t("Zgłoszenia i społeczność"),
        lang.t("Przykładowe odnośniki do zgłoszeń i rozmów o projekcie."),
    );
    let links = horizontal(8);
    links.add_css_class("panel-body");
    for (name, url) in [
        ("GitHub", "https://github.com/issues"),
        ("Discord", "https://discord.com/"),
    ] {
        let weak = Rc::downgrade(dash);
        links.append(&button(name, move || {
            let mut command = std::process::Command::new("/usr/bin/xdg-open");
            crate::watcher::prepare::clean_environment(&mut command);
            match command.arg(url).spawn() {
                Ok(mut child) => {
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                }
                Err(_) => {
                    if let Some(dash) = weak.upgrade() {
                        dash.feedback(
                            lang.t("Nie udało się otworzyć domyślnej przeglądarki."),
                            true,
                        );
                    }
                }
            }
        }));
    }
    support.append(&links);
    content.append(&support);
    (
        content.upcast(),
        Box::new(move |snap| {
            let memory = snap.gpu.as_ref().map_or_else(
                || lang.t("Niedostępne").into(),
                |gpu| mib(lang, Some(gpu.total_mib as i64)),
            );
            vram.set_text(&memory);
            let values = fields
                .iter()
                .map(|(key, value)| format!("{}: {}", lang.t(key), value.text()))
                .collect::<Vec<_>>();
            report.set_text(&format!(
                "Dynamic VRAM Optimizer · {}\n{}",
                env!("CARGO_PKG_VERSION"),
                values.join("\n")
            ));
        }),
    )
}
