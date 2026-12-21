use super::{
    badge, browse, button, choice,
    dashboard::{preset_name, Page, Update},
    empty, entry, field, horizontal, label,
    list::{Row, VirtualRows},
    note, panel, row, vertical, Dashboard,
};
use crate::{
    text::{self, gib, mib, seconds, Lang},
    watcher::{Gpu, LaunchTarget, Process, Snapshot},
    Operation,
};
use gtk::{glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
};

pub(super) fn build(dash: &Rc<Dashboard>, header: &gtk::Box) -> (gtk::Widget, Update) {
    let lang = dash.lang();
    let rows = VirtualRows::new();
    let top = vertical(16);
    top.add_css_class("page-top");
    top.append(header);
    let identity = label("", "strong");
    identity.set_hexpand(true);
    identity.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let strip = horizontal(8);
    strip.add_css_class("panel");
    strip.add_css_class("panel-body");
    strip.append(&identity);
    strip.append(&button(lang.t("Reguły"), {
        let dash = Rc::downgrade(dash);
        move || {
            if let Some(dash) = dash.upgrade() {
                dash.navigate(Page::Rules);
            }
        }
    }));
    top.append(&strip);
    let prepare = Prepare::new(dash, &dash.snapshot());
    top.append(&prepare.card);
    let metrics = Metrics::new(dash);
    top.append(&metrics.host);
    let processes = Processes::new(lang);
    let model = Rc::new(ResourceList {
        rows,
        top,
        identity,
        detail: header.last_child().and_downcast::<gtk::Label>().unwrap(),
        manual: header.first_child().and_downcast::<gtk::Box>().unwrap().last_child().and_downcast::<gtk::Button>().unwrap(),
        prepare,
        metrics,
        processes,
        sessions: panel(lang.t("Wykryte sesje"), lang.t("Co wykrył watcher i dlaczego reguły działają albo nie.")),
        episodes: panel(lang.t("Przebieg optymalizacji"), lang.t("Pomiar wolnej i zajętej pamięci przed regułami, po zakończeniu celów, przy starcie VIP i po przywróceniu, z wynikami akcji.")),
        lang,
    });
    let dashboard = Rc::downgrade(dash);
    let weak = Rc::downgrade(&model);
    let redraw = Rc::new(move || {
        let (Some(model), Some(dash)) = (weak.upgrade(), dashboard.upgrade()) else {
            return;
        };
        model.refresh(&dash.snapshot());
    });
    model.processes.connect(redraw);
    (
        model.rows.view.clone().upcast(),
        Box::new(move |snapshot| model.refresh(snapshot)),
    )
}

struct ResourceList {
    rows: VirtualRows,
    top: gtk::Box,
    identity: gtk::Label,
    detail: gtk::Label,
    manual: gtk::Button,
    prepare: Prepare,
    metrics: Metrics,
    processes: Processes,
    sessions: gtk::Box,
    episodes: gtk::Box,
    lang: Lang,
}

impl ResourceList {
    fn refresh(&self, data: &Snapshot) {
        let lang = self.lang;
        let active = data
            .active_vips
            .iter()
            .filter(|v| v.triggers)
            .map(|v| v.name.clone())
            .collect::<BTreeSet<_>>();
        let detected = data
            .active_vips
            .iter()
            .map(|v| v.name.clone())
            .chain(
                data.lutris_games
                    .iter()
                    .map(|v| format!("{} · Lutris", v.name)),
            )
            .chain(data.steam_games.iter().map(|v| {
                format!(
                    "{} · {}",
                    v.executable,
                    if matches!(v.runtime, crate::watcher::steam::Runtime::Proton) {
                        "Proton"
                    } else {
                        "Steam"
                    }
                )
            }))
            .collect::<BTreeSet<_>>();
        let state = if data.manual {
            "Sesja ręczna"
        } else if !active.is_empty() {
            "Aktywne VIP"
        } else if !detected.is_empty() {
            "Wykryte procesy"
        } else {
            "Czuwanie"
        };
        let names = if !active.is_empty() { active } else { detected };
        let description = if names.is_empty() {
            preset_name(&data.settings).to_owned()
        } else {
            names.into_iter().collect::<Vec<_>>().join(", ")
        };
        self.identity
            .set_text(&format!("{}  ·  {description}", lang.t(state)));
        self.identity.set_tooltip_text(Some(&description));
        self.detail.set_text(
            data.gpu
                .as_ref()
                .map_or_else(|| lang.t("Pamięć GPU i procesy"), |g| g.name.as_str()),
        );
        self.manual.set_sensitive(data.settings.enabled);
        self.manual.set_label(lang.t(if data.manual {
            "Zakończ tryb ręczny"
        } else {
            "Włącz tryb ręczny"
        }));
        self.prepare.refresh(data);
        self.metrics.refresh(data.gpu.as_ref());

        self.sessions
            .set_css_classes(&["panel", "list-panel-first"]);
        self.episodes
            .set_css_classes(&["panel", "list-panel-first"]);
        let mut rows = vec![
            Row::fixed("top", &self.top),
            Row::fixed("sessions", &self.sessions),
        ];
        if data.active_vips.is_empty() {
            rows.push(message_row("no-vips", lang.t("Brak wykrytych sesji.")));
        }
        for vip in &data.active_vips {
            let item = vip.clone();
            rows.push(Row::new(
                format!("vip:{}", item.id),
                version(&item),
                move || {
                    let state = badge(
                        if item.triggers {
                            "VIP"
                        } else {
                            lang.t("Pominięto")
                        },
                        if item.triggers { "vip" } else { "" },
                    );
                    let info = format!(
                        "{} · {}{}\n{}\n{}: {} · VRAM: {}",
                        lang.t("Wykryto"),
                        text::source(lang, item.source),
                        item.phase
                            .map_or_else(String::new, |p| format!(" · {}", text::phase(lang, p))),
                        text::reason(lang, item.reason, item.source),
                        lang.t("Procesy"),
                        item.pids.len(),
                        mib(lang, item.gpu_mib.map(|m| m as i64))
                    );
                    section_row(&item.name, &info, &state).upcast()
                },
            ));
        }
        let ended = data
            .recent_sessions
            .iter()
            .filter(|session| session.ended.is_some())
            .take(6);
        for session in ended {
            let item = session.clone();
            rows.push(Row::new(format!("end:{}:{}", item.id, item.started), version(&item), move || {
                let range = format!("{}–{}", time(item.started), time(item.ended.unwrap_or_default()));
                let mut detail = format!("{} · {}", text::source(lang, item.source), text::reason(lang, item.reason, item.source));
                if let Some(max) = item.max_gpu_mib { detail.push_str(&format!(" · max {}", mib(lang, Some(max as i64)))); }
                if item.note == Some("launcherExited") {
                    detail.push_str(&format!("\n{}", lang.t("Launcher zakończył się bez procesu korzystającego z GPU. Mógł wygasnąć przed startem gry albo gra działa na innym komputerze.")));
                }
                section_row(&item.name, &detail, &label(&range, "muted")).upcast()
            }));
        }
        Row::end_panel(&mut rows);
        rows.push(Row::fixed("episodes", &self.episodes));
        if data.episodes.is_empty() {
            rows.push(message_row(
                "no-runs",
                lang.t("Jeszcze nie było sesji z regułami."),
            ));
        }
        for episode in data.episodes.iter().take(5) {
            let item = episode.clone();
            rows.push(Row::new(
                format!("run:{}", item.id),
                version(&item),
                move || episode_card(lang, &item).upcast(),
            ));
        }
        Row::end_panel(&mut rows);
        self.processes.append_rows(&mut rows, &data.processes);
        self.rows.update(rows);
    }
}

fn section_row(title: &str, detail: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let content = row(title, detail, widget);
    content.add_css_class("panel");
    content.add_css_class("list-panel-row");
    content
}

fn message_row(key: &str, message: &str) -> Row {
    let text = message.to_owned();
    Row::new(key, message, move || {
        let content = note(&text, "muted");
        content.add_css_class("panel");
        content.add_css_class("panel-body");
        content.add_css_class("list-panel-row");
        content.upcast()
    })
}

pub(super) fn version(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).expect("serializable row")
}

fn time(ms: u64) -> String {
    glib::DateTime::from_unix_local((ms / 1000) as i64)
        .and_then(|d| d.format("%H:%M:%S"))
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn episode_card(lang: Lang, item: &crate::watcher::sessions::Episode) -> gtk::Box {
    let body = vertical(5);
    body.add_css_class("panel");
    body.add_css_class("panel-body");
    body.add_css_class("list-panel-row");
    let title = horizontal(8);
    title.append(&label(
        if item.trigger.is_empty() {
            lang.t("Sesja")
        } else {
            &item.trigger
        },
        "strong",
    ));
    title.append(&label(&time(item.started), "muted"));
    if item.prepared {
        title.append(&badge(lang.t("Przygotowany start"), ""));
    }
    if item.cancelled {
        title.append(&badge(lang.t("Anulowano"), ""));
    }
    if item.ended.is_none() {
        title.append(&badge(lang.t("Trwa"), "vip"));
    }
    body.append(&title);
    if !item.measurements.is_empty() {
        let grid = gtk::Grid::builder()
            .column_homogeneous(true)
            .column_spacing(7)
            .row_spacing(4)
            .build();
        for (i, title) in ["Moment", "Czas", "Zajęty", "Wolny", "Zmiana wolnego"]
            .into_iter()
            .enumerate()
        {
            let text = if title == "Czas" && lang == Lang::En {
                "Time"
            } else {
                lang.t(title)
            };
            grid.attach(&label(text, "muted"), i as i32, 0, 1, 1);
        }
        let initial = item.measurements.first().and_then(|m| m.free_mib);
        for (i, measurement) in item.measurements.iter().enumerate() {
            let delta = initial
                .zip(measurement.free_mib)
                .map(|(from, to)| to as i64 - from as i64);
            for (j, cell) in [
                text::measurement(lang, measurement.phase).to_owned(),
                format!("+{}", seconds(lang, measurement.elapsed_ms)),
                mib(lang, measurement.used_mib.map(|v| v as i64)),
                mib(lang, measurement.free_mib.map(|v| v as i64)),
                format!(
                    "{}{}",
                    if delta.is_some_and(|v| v > 0) {
                        "+"
                    } else {
                        ""
                    },
                    mib(lang, delta)
                ),
            ]
            .iter()
            .enumerate()
            {
                grid.attach(&note(cell, ""), j as i32, i as i32 + 1, 1, 1);
            }
        }
        body.append(&grid);
    }
    for outcome in &item.outcomes {
        let mut status = vec![
            text::action(lang, outcome.action).to_owned(),
            text::outcome(lang, outcome.result).to_owned(),
        ];
        if let Some(reason) = outcome.reason {
            status.push(text::protection(lang, reason).into());
        }
        if let Some(latency) = outcome.latency_ms {
            status.push(seconds(lang, latency));
        }
        if let Some(saved) = outcome.mib.filter(|&n| n > 0) {
            status.push(mib(lang, Some(saved as i64)));
        }
        let line = note(
            &format!("{} · {}", outcome.target, status.join(" · ")),
            if matches!(outcome.result, "denied" | "failed" | "noExit") {
                "error"
            } else {
                "muted"
            },
        );
        body.append(&line);
    }
    body
}

#[derive(Clone)]
struct Prepare {
    card: gtk::Box,
    controls: gtk::Box,
    kind: gtk::DropDown,
    target_box: gtk::Box,
    path_box: gtk::Box,
    target: gtk::DropDown,
    path: gtk::Entry,
    target_label: gtk::Label,
    missing: gtk::Label,
    start: gtk::Button,
    status: gtk::Box,
    progress: gtk::ProgressBar,
    phase: gtk::Label,
    facts: gtk::Label,
    notice: gtk::Label,
    targets: Rc<RefCell<Vec<(String, String)>>>,
    lang: Lang,
}

impl Prepare {
    fn new(dash: &Rc<Dashboard>, data: &Snapshot) -> Self {
        let lang = dash.lang();
        let card = panel(lang.t("Przygotuj VRAM i uruchom"), lang.t("Stosuje zaakceptowane reguły aktywnego presetu, czeka na zakończenie celów i odczyt pamięci, potem uruchamia wybrany wpis."));
        let controls = horizontal(12);
        controls.add_css_class("panel-body");
        let kind = choice(
            &["Lutris", "Steam", lang.t("Program")],
            usize::from(
                data.launch_targets.lutris.is_empty() && !data.launch_targets.steam.is_empty(),
            ),
        );
        controls.append(&field(lang.t("Źródło"), &kind));
        let target_box = vertical(6);
        target_box.set_hexpand(true);
        let target = choice(&[], 0);
        let target_label = label("", "strong");
        target_label.set_mnemonic_widget(Some(&target));
        let missing = note("", "muted");
        missing.add_css_class("missing-target");
        target_box.append(&target_label);
        target_box.append(&target);
        target_box.append(&missing);
        controls.append(&target_box);
        let path = entry("", 4096);
        path.set_placeholder_text(Some("/opt/app/program"));
        let path_controls = horizontal(8);
        path_controls.append(&path);
        let input = path.downgrade();
        let window = dash.window.downgrade();
        let weak = Rc::downgrade(dash);
        path_controls.append(&button(lang.t("Wybierz"), move || {
            let (Some(window), Some(input)) = (window.upgrade(), input.upgrade()) else {
                return;
            };
            let weak = weak.clone();
            browse(
                &window,
                lang.t("Wybierz program do uruchomienia"),
                move |result| match result {
                    Ok(Some(file)) => input.set_text(&file),
                    Err(error) => {
                        if let Some(dash) = weak.upgrade() {
                            dash.feedback(&error, true);
                        }
                    }
                    Ok(None) => {}
                },
            );
        }));
        let path_box = field(lang.t("Pełna ścieżka do programu"), &path_controls);
        path_box.set_hexpand(true);
        controls.append(&path_box);
        let targets = Rc::new(RefCell::new(Vec::<(String, String)>::new()));
        let start = button(lang.t("Przygotuj i uruchom"), {
            let dash = Rc::downgrade(dash);
            let targets = targets.clone();
            let kind = kind.downgrade();
            let target = target.downgrade();
            let path = path.downgrade();
            move || {
                let (Some(dash), Some(kind), Some(target), Some(path)) = (
                    dash.upgrade(),
                    kind.upgrade(),
                    target.upgrade(),
                    path.upgrade(),
                ) else {
                    return;
                };
                let items = targets.borrow();
                let selected = items
                    .get(target.selected() as usize)
                    .map(|(key, _)| key.to_owned());
                let launch = match kind.selected() {
                    0 => selected.map(|id| LaunchTarget::Lutris { id }),
                    1 => selected
                        .and_then(|id| id.parse().ok())
                        .map(|app_id| LaunchTarget::Steam { app_id }),
                    _ => {
                        let value = path.text();
                        let name = value.trim();
                        std::path::Path::new(name)
                            .is_absolute()
                            .then(|| LaunchTarget::Program {
                                path: name.into(),
                                args: vec![],
                            })
                    }
                };
                if let Some(launch) = launch {
                    dash.state()
                        .execute(None, Operation::Other, move |w| w.prepare_launch(launch));
                }
            }
        });
        start.set_valign(gtk::Align::End);
        start.add_css_class("primary");
        controls.append(&start);
        card.append(&controls);
        let status = vertical(8);
        status.add_css_class("panel-body");
        let phase = note("", "strong");
        let progress = gtk::ProgressBar::new();
        let facts = note("", "muted");
        let notice = note("", "");
        for widget in [
            phase.clone().upcast::<gtk::Widget>(),
            progress.clone().upcast(),
            facts.clone().upcast(),
            notice.clone().upcast(),
        ] {
            status.append(&widget);
        }
        let weak = Rc::downgrade(dash);
        let cancel = button(lang.t("Anuluj"), move || {
            if let Some(dash) = weak.upgrade() {
                dash.state().execute(
                    Some(
                        lang.t("Anulowano. Usługi i aplikacje wracają według reguł.")
                            .into(),
                    ),
                    Operation::Other,
                    |w| w.cancel_prepare(),
                );
            }
        });
        cancel.set_halign(gtk::Align::Start);
        status.append(&cancel);
        card.append(&status);
        empty(&card, lang.t("Gry uruchomione poza aplikacją są wykrywane automatycznie, ale wtedy reguły działają dopiero po starcie. Silnik gry może dobrać wielkość puli pamięci już przy starcie, więc późniejsze zwolnienie VRAM nie gwarantuje większej puli ani FPS."));
        let this = Self {
            card,
            controls,
            kind,
            target_box,
            path_box,
            target,
            path,
            target_label,
            missing,
            start,
            status,
            progress,
            phase,
            facts,
            notice,
            targets,
            lang,
        };
        // Weak captures avoid a widget keeping its parent dashboard alive.
        let weak = Rc::downgrade(dash);
        this.kind.connect_selected_notify(move |_| {
            if let Some(dash) = weak.upgrade() {
                dash.refresh();
            }
        });
        let weak = Rc::downgrade(dash);
        this.path.connect_changed(move |_| {
            if let Some(dash) = weak.upgrade() {
                dash.refresh();
            }
        });
        this.refresh(data);
        this
    }

    fn refresh(&self, data: &Snapshot) {
        let lang = self.lang;
        let kind = self.kind.selected();
        let new: Vec<_> = match kind {
            0 => data
                .launch_targets
                .lutris
                .iter()
                .map(|v| {
                    (
                        v.id.clone(),
                        if v.id.starts_with("flatpak:") {
                            format!("{} · Flatpak", v.name)
                        } else {
                            v.name.clone()
                        },
                    )
                })
                .collect(),
            1 => data
                .launch_targets
                .steam
                .iter()
                .map(|v| (v.app_id.to_string(), v.name.clone()))
                .collect(),
            _ => Vec::new(),
        };
        if *self.targets.borrow() != new {
            let old = self
                .targets
                .borrow()
                .get(self.target.selected() as usize)
                .map(|(id, _)| id.clone());
            let wanted = new
                .iter()
                .position(|(id, _)| Some(id) == old.as_ref())
                .unwrap_or(0);
            let names: Vec<_> = new.iter().map(|(_, name)| name.as_str()).collect();
            self.target.set_enable_search(names.len() > 8);
            self.target.set_model(Some(&gtk::StringList::new(&names)));
            self.target.set_selected(wanted as u32);
            self.targets.replace(new);
        }
        let has_targets = !self.targets.borrow().is_empty();
        self.controls.set_visible(data.prepare.is_none());
        self.status.set_visible(data.prepare.is_some());
        self.target_box.set_visible(kind < 2);
        self.path_box.set_visible(kind >= 2);
        self.target_label.set_text(lang.t(if kind == 0 {
            "Wpis Lutris"
        } else {
            "Gra Steam"
        }));
        self.missing.set_text(lang.t(if kind == 0 {
            "Nie znaleziono zainstalowanych wpisów Lutris."
        } else {
            "Nie znaleziono zainstalowanych gier Steam."
        }));
        self.target.set_visible(has_targets);
        self.missing.set_visible(!has_targets);
        self.start.set_sensitive(
            data.settings.enabled
                && if kind < 2 {
                    has_targets
                } else {
                    self.path.text().trim().starts_with('/')
                },
        );
        if let Some(prep) = &data.prepare {
            let state = if prep.phase == "preparing" {
                if prep.pending {
                    "Zamykam cele reguł…"
                } else {
                    "Czekam na stabilny wolny VRAM…"
                }
            } else {
                "Uruchomiono · czekam na proces gry"
            };
            self.phase.set_text(&format!(
                "{} · {} · {}",
                prep.label,
                match prep.kind {
                    "lutris" => "Lutris",
                    "steam" => "Steam",
                    "external" => "Launcher",
                    _ => lang.t("Program"),
                },
                lang.t(state)
            ));
            self.progress.set_fraction(
                (prep.elapsed_ms as f64 / (prep.timeout_seconds.max(1) * 1000) as f64).min(1.0),
            );
            self.facts.set_text(&format!(
                "{}  {} / {} s    ·    {}  {}    ·    {}  {}",
                lang.t("Czas"),
                seconds(lang, prep.elapsed_ms),
                prep.timeout_seconds,
                lang.t("Cele reguł"),
                lang.t(if prep.pending {
                    "jeszcze działają"
                } else {
                    "zakończone"
                }),
                lang.t("Wolny VRAM"),
                prep.free_mib.map_or_else(
                    || lang.t("brak danych GPU").into(),
                    |v| mib(lang, Some(v as i64))
                )
            ));
            let notice = match prep.note {
                Some("stable") => "Gotowe: cele zakończone, wolny VRAM stabilny przez 0,5 s.",
                Some("noGpuData") => {
                    "Gotowe po zakończeniu celów. Brak danych GPU, więc nie zmierzono pamięci."
                }
                Some("timeout") => "Upłynął limit czasu. Uruchomiono mimo niezakończonych celów.",
                _ => "",
            };
            self.notice.set_text(lang.t(notice));
            self.notice.set_visible(!notice.is_empty());
        }
    }
}

struct Metrics {
    host: gtk::Box,
    gauge: gtk::Box,
    empty: gtk::Box,
    used: gtk::Label,
    free: gtk::Label,
    reserve: gtk::Label,
    used_detail: gtk::Label,
    free_detail: gtk::Label,
    name: gtk::Label,
    upper: gtk::Label,
    middle: gtk::Label,
    graph: gtk::DrawingArea,
    total: Rc<Cell<u64>>,
    lang: Lang,
}

#[allow(deprecated)]
impl Metrics {
    fn new(dash: &Dashboard) -> Self {
        let lang = dash.lang();
        let host = vertical(16);
        let gauge = vertical(16);
        let metrics = horizontal(12);
        metrics.set_homogeneous(true);
        let titles = gtk::SizeGroup::new(gtk::SizeGroupMode::Vertical);
        let metric = |title: &str, description: &str| {
            let card = vertical(4);
            card.add_css_class("panel");
            card.add_css_class("panel-body");
            let title = note(lang.t(title), "strong");
            titles.add_widget(&title);
            title.set_yalign(0.0);
            card.append(&title);
            let value = label("—", "metric-value");
            let detail = note(lang.t(description), "muted");
            card.append(&value);
            card.append(&detail);
            metrics.append(&card);
            (value, detail)
        };
        let (used, used_detail) = metric("Zajęty VRAM", "");
        let (free, free_detail) = metric("Wolny VRAM", "");
        let (reserve, _) = metric("Rezerwa sterownika", "Pamięć zarezerwowana przez sterownik");
        gauge.append(&metrics);
        let name = note("", "muted");
        let chart = super::panel_with_subtitle(lang.t("Zużycie VRAM w czasie"), Some(&name));
        let range = choice(
            &[
                lang.t("Ostatnia minuta"),
                lang.t("Ostatnie 5 min"),
                lang.t("Ostatnie 15 min"),
            ],
            1,
        );
        super::panel_action(&chart, &range);
        let plot_row = gtk::Grid::builder()
            .column_spacing(12)
            .row_spacing(8)
            .build();
        plot_row.add_css_class("panel-body");
        let axis = vertical(0);
        let upper = label("—", "muted");
        let middle = label("—", "muted");
        let lowest = label("0", "muted");
        middle.set_vexpand(true);
        for mark in [&upper, &middle, &lowest] {
            mark.set_xalign(1.0);
            axis.append(mark);
        }
        plot_row.attach(&axis, 0, 0, 1, 1);
        let graph = gtk::DrawingArea::builder()
            .height_request(178)
            .hexpand(true)
            .build();
        plot_row.attach(&graph, 1, 0, 1, 1);
        let labels = horizontal(8);
        let past = label("−5 min", "muted");
        past.set_hexpand(true);
        labels.append(&past);
        labels.append(&label(lang.t("Teraz"), "muted"));
        plot_row.attach(&labels, 1, 1, 1, 1);
        chart.append(&plot_row);
        gauge.append(&chart);
        let empty = panel(lang.t("Zużycie VRAM"), "");
        super::empty(&empty, lang.t("Brak pomiaru NVIDIA NVML"));
        super::empty(
            &empty,
            lang.t("Do pomiaru potrzebna jest obsługiwana karta i sterownik NVIDIA."),
        );
        host.append(&gauge);
        host.append(&empty);
        let total = Rc::new(Cell::new(0));
        let span = Rc::new(Cell::new(300_i64));
        range.connect_selected_notify({
            let span = span.clone();
            let graph = graph.downgrade();
            let past = past.downgrade();
            move |range| {
                let seconds = [60, 300, 900]
                    .get(range.selected() as usize)
                    .copied()
                    .unwrap_or(300);
                span.set(seconds);
                if let Some(past) = past.upgrade() {
                    past.set_text(&format!("−{} min", seconds / 60));
                }
                if let Some(graph) = graph.upgrade() {
                    graph.queue_draw();
                }
            }
        });
        let history = dash.history.clone();
        graph.set_draw_func({
            let total = total.clone();
            move |area, cr, width, height| {
                let total = total.get().max(1) as f64;
                let width = f64::from(width);
                let height = f64::from(height) - 2.0;
                let color = area
                    .style_context()
                    .lookup_color("chart_grid")
                    .unwrap_or(gtk::gdk::RGBA::BLACK);
                cr.set_source_rgba(
                    color.red().into(),
                    color.green().into(),
                    color.blue().into(),
                    color.alpha().into(),
                );
                cr.set_line_width(1.0);
                for i in 0..=4 {
                    let y = f64::from(i) * height / 4.0 + 1.0;
                    cr.move_to(0.0, y);
                    cr.line_to(width, y);
                }
                let _ = cr.stroke();
                let data = history.borrow();
                let Some(&(now, _)) = data.last() else { return };
                let since = now - span.get() * 1_000_000;
                let points: Vec<_> = data
                    .iter()
                    .filter(|&&(t, _)| t >= since)
                    .map(|&(time, mib)| {
                        (
                            (time - since) as f64 * width / (now - since) as f64,
                            (1.0 - (mib as f64 / total).min(1.0)) * height + 1.0,
                        )
                    })
                    .collect();
                let Some(&(x, y)) = points.first() else {
                    return;
                };
                cr.move_to(x, y);
                for &(x, y) in points.iter().skip(1) {
                    cr.line_to(x, y);
                }
                let path = cr.copy_path().ok();
                cr.line_to(width, height + 1.0);
                cr.line_to(x, height + 1.0);
                cr.close_path();
                let fill = area
                    .style_context()
                    .lookup_color("chart_fill")
                    .unwrap_or(gtk::gdk::RGBA::BLACK);
                cr.set_source_rgba(
                    fill.red().into(),
                    fill.green().into(),
                    fill.blue().into(),
                    fill.alpha().into(),
                );
                let _ = cr.fill();
                if let Some(path) = path {
                    cr.append_path(&path);
                    let color = area
                        .style_context()
                        .lookup_color("chart_line")
                        .unwrap_or(gtk::gdk::RGBA::BLACK);
                    cr.set_source_rgba(
                        color.red().into(),
                        color.green().into(),
                        color.blue().into(),
                        color.alpha().into(),
                    );
                    cr.set_line_width(1.8);
                    let _ = cr.stroke();
                }
            }
        });
        Self {
            host,
            gauge,
            empty,
            used,
            free,
            reserve,
            used_detail,
            free_detail,
            name,
            upper,
            middle,
            graph,
            total,
            lang,
        }
    }

    fn refresh(&self, gpu: Option<&Gpu>) {
        self.gauge.set_visible(gpu.is_some());
        self.empty.set_visible(gpu.is_none());
        if let Some(gpu) = gpu {
            let lang = self.lang;
            self.used.set_text(&gib(lang, gpu.used_mib));
            self.free.set_text(&gib(lang, gpu.free_mib));
            self.reserve
                .set_text(&mib(lang, Some(gpu.reserved_mib as i64)));
            self.used_detail.set_text(&format!(
                "{:.0}% {}",
                gpu.used_mib as f64 * 100.0 / gpu.total_mib.max(1) as f64,
                lang.t("całości")
            ));
            self.free_detail
                .set_text(&format!("{}{}", lang.t("Z "), gib(lang, gpu.total_mib)));
            self.name.set_text(&gpu.name);
            self.total.set(gpu.total_mib);
            self.upper.set_text(&gib(lang, gpu.total_mib));
            self.middle.set_text(&gib(lang, gpu.total_mib / 2));
            self.graph.queue_draw();
        }
    }
}

const FIELDS: [&str; 5] = ["Proces", "PID", "Typ", "VRAM", "Stan"];
const FILTERS: [&str; 4] = ["", "readonly", "stopped", "vip"];

struct Processes {
    heading: gtk::Box,
    sort_buttons: Vec<(gtk::Button, gtk::Image)>,
    footer: gtk::Box,
    search: gtk::SearchEntry,
    filter: gtk::DropDown,
    count: gtk::Label,
    order: Rc<Cell<(usize, bool)>>,
    lang: Lang,
}

impl Processes {
    fn new(lang: Lang) -> Self {
        let heading = panel(lang.t("Procesy GPU"), "");
        heading.add_css_class("list-panel-first");
        let tools = horizontal(8);
        tools.add_css_class("panel-body");
        let count = label("", "muted");
        count.set_hexpand(true);
        tools.append(&count);
        let search = gtk::SearchEntry::builder()
            .placeholder_text(lang.t("Proces lub PID"))
            .build();
        search.update_property(&[gtk::accessible::Property::Label(lang.t("Szukaj procesu"))]);
        tools.append(&search);
        let filter = choice(
            &[
                lang.t("Wszystkie stany"),
                text::status(lang, "readonly"),
                text::status(lang, "stopped"),
                "VIP",
            ],
            0,
        );
        tools.append(&filter);
        heading.append(&tools);
        let header = horizontal(0);
        header.add_css_class("table-head");
        let sort_buttons = FIELDS
            .iter()
            .enumerate()
            .map(|(column, title)| {
                let button = gtk::Button::new();
                button.add_css_class("flat");
                let title = lang.t(title);
                button.update_property(&[gtk::accessible::Property::Label(title)]);
                let content = horizontal(4);
                content.append(&label(title, "strong"));
                let arrow = gtk::Image::new();
                arrow.set_pixel_size(12);
                content.append(&arrow);
                button.set_child(Some(&content));
                set_column(&button, column);
                header.append(&button);
                (button, arrow)
            })
            .collect();
        heading.append(&header);
        let footer = vertical(6);
        footer.add_css_class("panel");
        footer.add_css_class("panel-body");
        footer.add_css_class("list-panel-last");
        for (status, legend) in [
            ("readonly", "Optimizer tylko monitoruje ten proces."),
            (
                "stopped",
                "Optimizer zatrzymał ten proces zgodnie z regułą.",
            ),
            ("vip", "Wykryty proces uruchomił optymalizację."),
        ] {
            let legend_row = horizontal(8);
            legend_row.append(&badge(text::status(lang, status), status));
            legend_row.append(&note(lang.t(legend), "muted"));
            footer.append(&legend_row);
        }
        Self {
            heading,
            sort_buttons,
            footer,
            search,
            filter,
            count,
            order: Rc::new(Cell::new((3, false))),
            lang,
        }
    }

    fn connect(&self, redraw: Rc<dyn Fn()>) {
        self.search.connect_search_changed({
            let redraw = redraw.clone();
            move |_| redraw()
        });
        self.filter.connect_selected_notify({
            let redraw = redraw.clone();
            move |_| redraw()
        });
        for (index, (button, _)) in self.sort_buttons.iter().enumerate() {
            let order = self.order.clone();
            let redraw = redraw.clone();
            button.connect_clicked(move |_| {
                let (column, ascending) = order.get();
                order.set((
                    index,
                    if index == column {
                        !ascending
                    } else {
                        index != 3
                    },
                ));
                redraw();
            });
        }
    }

    fn append_rows(&self, rows: &mut Vec<Row>, processes: &[Process]) {
        let lang = self.lang;
        let (column, ascending) = self.order.get();
        let query = self.search.text().trim().to_lowercase();
        let status = FILTERS
            .get(self.filter.selected() as usize)
            .copied()
            .unwrap_or_default();
        let mut filtered: Vec<_> = processes
            .iter()
            .filter(|p| {
                (status.is_empty() || p.status == status)
                    && (p.name.to_lowercase().contains(&query)
                        || p.pid.to_string().contains(&query))
            })
            .collect();
        filtered.sort_by(|a, b| {
            let comparison = match column {
                0 => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                1 => a.pid.cmp(&b.pid),
                2 => text::process_kind(lang, &a.kind).cmp(text::process_kind(lang, &b.kind)),
                4 => text::status(lang, a.status).cmp(text::status(lang, b.status)),
                _ => a.used_mib.cmp(&b.used_mib),
            };
            (if ascending {
                comparison
            } else {
                comparison.reverse()
            })
            .then(a.name.cmp(&b.name))
            .then(a.pid.cmp(&b.pid))
        });
        for (index, (_, arrow)) in self.sort_buttons.iter().enumerate() {
            arrow.set_visible(index == column);
            if index == column {
                arrow.set_icon_name(Some(if ascending {
                    "go-up-symbolic"
                } else {
                    "go-down-symbolic"
                }));
            }
        }
        self.count
            .set_text(&format!("{} / {}", filtered.len(), processes.len()));
        rows.push(Row::fixed("gpu-processes", &self.heading));
        if filtered.is_empty() {
            rows.push(message_row(
                "no-processes",
                lang.t(if processes.is_empty() {
                    "Brak procesów GPU w bieżącym pomiarze."
                } else {
                    "Brak procesów pasujących do filtra."
                }),
            ));
        }
        for (index, process) in filtered.iter().enumerate() {
            let process = (*process).clone();
            let key = if process.pid != 0 {
                format!("pid:{}", process.pid)
            } else {
                format!("stopped:{}:{index}", process.name)
            };
            rows.push(Row::new(key, version(&process), move || {
                process_row(lang, &process).upcast()
            }));
        }
        rows.push(Row::fixed("status-legend", &self.footer));
    }
}

fn set_column(widget: &impl IsA<gtk::Widget>, column: usize) {
    if column == 0 {
        widget.set_hexpand(true);
    } else {
        widget.set_hexpand(false);
        widget.set_size_request([0, 60, 136, 88, 104][column], -1);
    }
}

fn process_row(lang: Lang, data: &Process) -> gtk::Box {
    let line = horizontal(0);
    line.add_css_class("table-row");
    line.add_css_class("list-panel-row");
    let name = label(&data.name, "strong");
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name.set_tooltip_text(data.executable_path.as_deref().or(Some(&data.name)));
    let pid = if data.pid == 0 {
        "—".into()
    } else {
        data.pid.to_string()
    };
    let cells = [
        name,
        label(&pid, ""),
        label(text::process_kind(lang, &data.kind), ""),
        label(&mib(lang, Some(data.used_mib as i64)), ""),
        badge(text::status(lang, data.status), data.status),
    ];
    for (index, cell) in cells.iter().enumerate() {
        let frame = horizontal(4);
        frame.append(cell);
        set_column(&frame, index);
        if index == 2 {
            cell.set_margin_end(12);
            cell.set_hexpand(true);
            cell.set_ellipsize(gtk::pango::EllipsizeMode::End);
            cell.set_max_width_chars(1);
            cell.set_tooltip_text(Some(&cell.text()));
        }
        if index == 0 {
            cell.set_margin_end(8);
            cell.set_hexpand(true);
        }
        line.append(&frame);
    }
    line
}
