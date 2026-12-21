use super::{
    button, clear, dialog, horizontal, label, note, resources, rules, scroller, settings, sidebar,
    titlebar, vertical,
};
use crate::{
    preferences::{APP_ID, APP_NAME},
    text::Lang,
    watcher::{Settings, Snapshot},
    Operation, State,
};
use gtk::{glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Resources,
    Rules,
    Services,
    Preferences,
    About,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Resources => "Zasoby",
            Self::Rules => "Reguły",
            Self::Services => "Usługi i zdarzenia",
            Self::Preferences => "Ustawienia",
            Self::About => "O aplikacji",
        }
    }

    fn symbol(self) -> &'static str {
        match self {
            Self::Resources => "view-grid-symbolic",
            Self::Rules => "preferences-system-symbolic",
            Self::Services => "view-list-symbolic",
            Self::Preferences => "emblem-system-symbolic",
            Self::About => "help-about-symbolic",
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Self::Resources => "Pamięć GPU i procesy",
            Self::Rules => "Gdy działa program priorytetowy (VIP), Optimizer może zamknąć wybrane procesy i zatrzymać usługi w tle.",
            Self::Services => "Usługi systemd pod zarządem oraz zdarzenia watchera.",
            Self::Preferences => "Sugestie, wygląd i uruchamianie aplikacji.",
            Self::About => "Wersja, diagnostyka i zgłaszanie błędów.",
        }
    }
}

pub(super) type Update = Box<dyn Fn(&Snapshot)>;

pub(crate) struct Dashboard {
    pub(crate) window: gtk::ApplicationWindow,
    state: Weak<State>,
    page: Cell<Page>,
    pub(super) rules_section: Cell<rules::Section>,
    draft: RefCell<Settings>,
    config_seen: RefCell<String>,
    live: RefCell<Snapshot>,
    pub(super) history: Rc<RefCell<Vec<(i64, u64)>>>,
    nav: gtk::Box,
    nav_items: RefCell<Vec<(Page, gtk::Button)>>,
    nav_lang: Cell<Option<Lang>>,
    collapse: gtk::ToggleButton,
    page_host: gtk::Box,
    save: gtk::Button,
    current_preset: gtk::Label,
    live_text: gtk::Label,
    live_icon: gtk::Image,
    feedback: gtk::Label,
    status_error: gtk::Label,
    authorize: gtk::Button,
    update: RefCell<Option<Update>>,
}

impl Dashboard {
    pub(crate) fn new(state: &Rc<State>, app: &gtk::Application, size: (i32, i32)) -> Rc<Self> {
        let snap = state.watcher.snapshot();
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title(APP_NAME)
            .icon_name(APP_ID)
            .default_width(size.0)
            .default_height(size.1)
            .build();
        window.set_size_request(740, 550);
        window.add_css_class("dvo");
        let collapse = gtk::ToggleButton::builder()
            .active(true)
            .icon_name("go-previous-symbolic")
            .build();
        collapse.connect_toggled(|b| {
            b.set_icon_name(if b.is_active() {
                "go-previous-symbolic"
            } else {
                "go-next-symbolic"
            })
        });
        collapse.add_css_class("flat");
        let preset = label("", "badge");
        preset.set_ellipsize(gtk::pango::EllipsizeMode::End);
        preset.set_max_width_chars(20);
        preset.set_valign(gtk::Align::Center);
        let header = titlebar("");
        // GtkHeaderBar owns the native handle and double-click behaviour.
        header.set_show_title_buttons(false);
        header.pack_start(&collapse);
        header.pack_start(&preset);
        let save = gtk::Button::new();
        save.add_css_class("primary");
        let minimize = gtk::Button::from_icon_name("window-minimize-symbolic");
        let maximize = gtk::Button::from_icon_name("window-maximize-symbolic");
        let close = gtk::Button::from_icon_name("window-close-symbolic");
        for control in [&minimize, &maximize, &close] {
            control.add_css_class("flat");
        }
        header.pack_end(&close);
        header.pack_end(&maximize);
        header.pack_end(&minimize);
        header.pack_end(&save);
        window.set_titlebar(Some(&header));

        let nav = sidebar();
        let shell = horizontal(0);
        shell.append(&nav);
        let workspace = vertical(0);
        workspace.add_css_class("workspace");
        workspace.set_hexpand(true);
        let feedback = note("", "panel-body");
        feedback.set_visible(false);
        workspace.append(&feedback);
        let status_error = note("", "panel-body");
        status_error.add_css_class("error");
        status_error.set_visible(false);
        workspace.append(&status_error);
        let authorize = gtk::Button::new();
        authorize.add_css_class("primary");
        authorize.set_visible(false);
        workspace.append(&authorize);
        let page_host = vertical(0);
        page_host.set_vexpand(true);
        workspace.append(&page_host);
        shell.append(&workspace);
        window.set_child(Some(&shell));

        let result = Rc::new(Self {
            window,
            state: Rc::downgrade(state),
            page: Cell::new(Page::Resources),
            rules_section: Cell::default(),
            draft: RefCell::new(snap.settings.clone()),
            config_seen: RefCell::new(Self::signature(&snap.settings)),
            live: RefCell::new(snap),
            history: Default::default(),
            nav,
            nav_items: Default::default(),
            nav_lang: Cell::new(None),
            collapse: collapse.clone(),
            page_host,
            save,
            current_preset: preset,
            live_text: label("", "muted"),
            live_icon: gtk::Image::from_icon_name("media-record-symbolic"),
            feedback,
            status_error,
            authorize,
            update: Default::default(),
        });
        let weak = Rc::downgrade(&result);
        result.authorize.connect_clicked(move |_| {
            if let Some(dash) = weak.upgrade() {
                let names = dash.snapshot().awaiting_permission;
                dash.authorize.set_visible(false);
                dash.state().watcher.authorize_services(names);
            }
        });
        let weak = Rc::downgrade(&result);
        result.save.connect_clicked(move |_| {
            let Some(dash) = weak.upgrade() else { return };
            let draft = dash.draft();
            dash.state().execute(
                Some(dash.lang().t("Zmiany zapisane.").into()),
                Operation::Save,
                move |w| w.save_settings(draft),
            );
        });
        minimize.connect_clicked({
            let window = result.window.downgrade();
            move |_| {
                if let Some(w) = window.upgrade() {
                    w.minimize();
                }
            }
        });
        maximize.connect_clicked({
            let window = result.window.downgrade();
            move |_| {
                if let Some(w) = window.upgrade() {
                    if w.is_maximized() {
                        w.unmaximize();
                    } else {
                        w.maximize();
                    }
                }
            }
        });
        close.connect_clicked({
            let window = result.window.downgrade();
            move |_| {
                if let Some(w) = window.upgrade() {
                    w.close();
                }
            }
        });
        result.window.connect_maximized_notify({
            let maximize = maximize.downgrade();
            move |w| {
                if let Some(b) = maximize.upgrade() {
                    b.set_icon_name(if w.is_maximized() {
                        "window-restore-symbolic"
                    } else {
                        "window-maximize-symbolic"
                    });
                }
            }
        });
        let weak = Rc::downgrade(state);
        result.window.connect_close_request(move |w| {
            weak.upgrade()
                .map_or(glib::Propagation::Proceed, |s| s.close(w))
        });
        // Tooltips and accessibility names follow the in-app language.
        for (widget, pl) in [
            (
                collapse.upcast_ref::<gtk::Button>(),
                "Zwiń lub rozwiń pasek boczny",
            ),
            (&minimize, "Minimalizuj"),
            (&maximize, "Maksymalizuj"),
            (&close, "Zamknij do zasobnika"),
        ] {
            widget.set_widget_name(pl);
        }
        result.refresh();
        result.build_page(false);
        result.set_pending(state.pending.get());
        result
    }

    pub(super) fn state(&self) -> Rc<State> {
        self.state.upgrade().expect("dashboard belongs to app")
    }
    pub(super) fn lang(&self) -> Lang {
        self.state().lang.get()
    }
    pub(super) fn draft(&self) -> Settings {
        self.draft.borrow().clone()
    }
    pub(super) fn snapshot(&self) -> Snapshot {
        self.live.borrow().clone()
    }

    fn signature(data: &Settings) -> String {
        serde_json::to_string(data).expect("serializable settings")
    }

    pub(super) fn edit(self: &Rc<Self>, structural: bool, change: impl FnOnce(&mut Settings)) {
        change(&mut self.draft.borrow_mut());
        self.update_header();
        if structural {
            self.build_page(true);
        }
    }

    pub(super) fn navigate(self: &Rc<Self>, page: Page) {
        self.page.set(page);
        self.build_page(false);
    }

    pub(super) fn build_page(self: &Rc<Self>, restore_position: bool) {
        let previous = self
            .page_host
            .first_child()
            .and_downcast::<gtk::ScrolledWindow>();
        let position = if restore_position {
            previous.as_ref().map(|w| w.vadjustment().value())
        } else {
            None
        };
        self.update.take();
        clear(&self.page_host);
        self.update_nav();
        let lang = self.lang();
        let page = self.page.get();
        let header = vertical(4);
        let title = horizontal(10);
        let name = label(lang.t(page.title()), "title");
        name.set_hexpand(true);
        title.append(&name);
        if page == Page::Resources {
            let weak = Rc::downgrade(self);
            let manual = button("", move || {
                let Some(dash) = weak.upgrade() else { return };
                let active = !dash.snapshot().manual;
                dash.state()
                    .execute(None, Operation::Other, move |watcher| {
                        watcher.set_manual(active)
                    });
            });
            manual.set_valign(gtk::Align::Center);
            manual.set_widget_name("manual-session");
            title.append(&manual);
        }
        header.append(&title);
        let description = note(lang.t(page.detail()), "muted");
        description.set_widget_name("page-detail");
        header.append(&description);
        let (body, update): (gtk::Widget, Update) = match page {
            Page::Resources => resources::build(self, &header),
            Page::Rules => rules::build(self, &header),
            Page::Services => settings::services(self, &header),
            Page::Preferences => settings::preferences(self, &header),
            Page::About => settings::about(self, &header),
        };
        let scroll = scroller(&body);
        if let Some(position) = position {
            let adjustment = scroll.vadjustment();
            scroll.add_tick_callback(move |_, _| {
                adjustment.set_value(
                    position
                        .min(adjustment.upper() - adjustment.page_size())
                        .max(0.0),
                );
                glib::ControlFlow::Break
            });
        }
        self.page_host.append(&scroll);
        self.update.replace(Some(update));
        self.update_header();
        self.update_views();
    }

    fn update_nav(self: &Rc<Self>) {
        let lang = self.lang();
        if self.nav_lang.replace(Some(lang)) != Some(lang) {
            self.build_nav(lang);
        }
        for (page, button) in self.nav_items.borrow().iter() {
            if *page == self.page.get() {
                button.add_css_class("selected");
            } else {
                button.remove_css_class("selected");
            }
        }
    }

    fn build_nav(self: &Rc<Self>, lang: Lang) {
        clear(&self.nav);
        self.nav_items.borrow_mut().clear();
        // Keep icons and focus fixed. Only the text participates in the slide.
        let item = |icon: &gtk::Image, text: &gtk::Label| {
            let content = horizontal(0);
            icon.set_pixel_size(16);
            content.append(icon);
            text.set_margin_start(12);
            text.set_width_request(140);
            let reveal = gtk::Revealer::builder()
                .transition_type(gtk::RevealerTransitionType::SlideLeft)
                .transition_duration(190)
                .child(text)
                .build();
            self.collapse
                .bind_property("active", &reveal, "reveal-child")
                .sync_create()
                .build();
            content.append(&reveal);
            content
        };
        let add = |title: &str, symbol: &str, action: Box<dyn Fn()>| {
            let title = lang.t(title);
            let button = button("", action);
            let icon = gtk::Image::from_icon_name(symbol);
            button.set_child(Some(&item(&icon, &label(title, ""))));
            button.set_tooltip_text(Some(title));
            button.update_property(&[gtk::accessible::Property::Label(title)]);
            button.add_css_class("flat");
            self.nav.append(&button);
            button
        };
        for page in [
            Page::Resources,
            Page::Rules,
            Page::Services,
            Page::Preferences,
            Page::About,
        ] {
            if page == Page::About {
                let gap = vertical(0);
                gap.set_vexpand(true);
                self.nav.append(&gap);
            }
            let weak = Rc::downgrade(self);
            let button = add(
                page.title(),
                page.symbol(),
                Box::new(move || {
                    if let Some(dash) = weak.upgrade() {
                        dash.navigate(page);
                    }
                }),
            );
            self.nav_items.borrow_mut().push((page, button));
        }
        let weak = self.window.downgrade();
        add(
            "Do zasobnika",
            "go-bottom-symbolic",
            Box::new(move || {
                if let Some(window) = weak.upgrade() {
                    window.close();
                }
            }),
        );
        let weak = Rc::downgrade(self);
        add(
            "Zakończ",
            "system-shutdown-symbolic",
            Box::new(move || {
                if let Some(dash) = weak.upgrade() {
                    dash.confirm_quit();
                }
            }),
        );
        let status = item(&self.live_icon, &self.live_text);
        status.add_css_class("watcher-status");
        self.nav.append(&status);
    }

    fn update_header(&self) {
        let lang = self.lang();
        let live = self.live.borrow();
        self.live_text.set_text(
            if live.manual
                || live.prepare.is_some()
                || live.active_vips.iter().any(|vip| vip.triggers)
            {
                lang.t("Optymalizacja")
            } else if live.settings.enabled {
                lang.t("Watcher aktywny")
            } else {
                lang.t("Watcher wyłączony")
            },
        );
        self.live_icon
            .set_tooltip_text(Some(&self.live_text.text()));
        self.live_icon.set_css_classes(&[if live.settings.enabled {
            "ready"
        } else {
            "muted"
        }]);
        let draft = self.draft.borrow();
        self.current_preset.set_text(preset_name(&draft));
        self.current_preset
            .set_tooltip_text(Some(preset_name(&draft)));
        self.save.set_label(lang.t("Zapisz zmiany"));
        self.save
            .set_visible(Self::signature(&draft) != *self.config_seen.borrow());
        if let Some(header) = self.window.titlebar() {
            fn localize(widget: &gtk::Widget, lang: Lang, max: bool) {
                let name = widget.widget_name();
                if [
                    "Zwiń lub rozwiń pasek boczny",
                    "Minimalizuj",
                    "Maksymalizuj",
                    "Zamknij do zasobnika",
                ]
                .contains(&name.as_str())
                {
                    let text = if max && name == "Maksymalizuj" {
                        "Przywróć"
                    } else {
                        &name
                    };
                    widget.set_tooltip_text(Some(lang.t(text)));
                    widget.update_property(&[gtk::accessible::Property::Label(lang.t(text))]);
                }
                let mut next = widget.first_child();
                while let Some(child) = next {
                    next = child.next_sibling();
                    localize(&child, lang, max);
                }
            }
            localize(&header, lang, self.window.is_maximized());
        }
    }

    fn update_views(&self) {
        if let Some(update) = self.update.borrow().as_ref() {
            update(&self.live.borrow());
        }
    }

    pub(crate) fn refresh(&self) {
        let data = self.state().watcher.snapshot();
        let signature = Self::signature(&data.settings);
        if *self.config_seen.borrow() != signature {
            if Self::signature(&self.draft.borrow()) == *self.config_seen.borrow() {
                self.draft.replace(data.settings.clone());
            }
            self.config_seen.replace(signature);
        }
        if let Some(gpu) = &data.gpu {
            let now = glib::monotonic_time();
            let mut history = self.history.borrow_mut();
            if history.last().is_none_or(|(time, _)| now - time >= 750_000) {
                history.retain(|(time, _)| now - time <= 900_000_000);
                history.push((now, gpu.used_mib));
            }
        }
        let error = data.error.as_deref().unwrap_or_default();
        self.status_error.set_text(self.lang().t(error));
        self.status_error.set_visible(!error.is_empty());
        self.authorize
            .set_visible(!data.awaiting_permission.is_empty());
        if !data.awaiting_permission.is_empty() {
            self.authorize.set_label(&format!(
                "{} · {}",
                self.lang().t("Zezwól na tę sesję"),
                data.awaiting_permission.len()
            ));
            self.authorize
                .set_tooltip_text(Some(&data.awaiting_permission.join("\n")));
        }
        self.live.replace(data);
        self.update_header();
        self.update_views();
    }

    pub(crate) fn adopt_saved(self: &Rc<Self>) {
        let saved = self.state().watcher.snapshot().settings;
        let rebuild = Self::signature(&self.draft.borrow()) != Self::signature(&saved);
        self.config_seen.replace(Self::signature(&saved));
        self.draft.replace(saved);
        if rebuild {
            self.build_page(true);
        }
    }

    pub(crate) fn profile(self: &Rc<Self>, output: &str) {
        use std::{collections::VecDeque, time::Duration};
        fn next(
            dash: Rc<Dashboard>,
            output: String,
            mut views: VecDeque<(Page, &'static str, bool)>,
        ) {
            let Some((page, name, table)) = views.pop_front() else {
                println!("profile complete");
                return;
            };
            dash.navigate(page);
            let Some(scroll) = dash
                .page_host
                .first_child()
                .and_downcast::<gtk::ScrolledWindow>()
            else {
                return;
            };
            glib::timeout_add_local_once(Duration::from_millis(450), move || {
                let window = dash.window.clone();
                let expected = output.clone();
                super::benchmark::record(
                    &window,
                    &scroll,
                    &expected,
                    name,
                    table,
                    Duration::from_secs(3),
                    move || next(dash, output, views),
                );
            });
        }
        next(
            self.clone(),
            output.to_owned(),
            [
                (Page::Resources, "Resources", false),
                (Page::Resources, "GPU processes", true),
                (Page::Rules, "Rules", false),
                (Page::Services, "Services", false),
                (Page::Preferences, "Preferences", false),
                (Page::About, "About", false),
            ]
            .into(),
        );
    }

    pub(crate) fn set_pending(&self, pending: bool) {
        self.page_host.set_sensitive(!pending);
        self.save.set_sensitive(!pending);
    }

    pub(crate) fn feedback(&self, message: &str, error: bool) {
        self.feedback.set_text(message);
        self.feedback
            .set_css_classes(&["panel-body", if error { "error" } else { "ready" }]);
        self.feedback.set_visible(true);
    }

    #[allow(deprecated)]
    pub(crate) fn confirm_quit(&self) {
        let lang = self.lang();
        let dialog = dialog(&self.window, lang.t("Zakończyć watchera?"));
        dialog.content_area().append(&note(
            lang.t("Aplikacja przywróci usługi, które zatrzymała."),
            "muted",
        ));
        dialog.add_button(lang.t("Anuluj"), gtk::ResponseType::Cancel);
        dialog
            .add_button(
                lang.t("Zakończ i przywróć usługi"),
                gtk::ResponseType::Accept,
            )
            .add_css_class("danger");
        let weak = self.state.clone();
        dialog.connect_response(move |dialog, response| {
            dialog.close();
            if response == gtk::ResponseType::Accept {
                if let Some(state) = weak.upgrade() {
                    state.quit();
                }
            }
        });
        dialog.present();
    }
}

pub(super) fn preset_name(settings: &Settings) -> &str {
    custom(settings)
        .map(|p| p.name.as_str())
        .unwrap_or_else(|| builtin_name(&settings.preset))
}

pub(super) fn custom(settings: &Settings) -> Option<&crate::watcher::CustomPreset> {
    let id = settings.preset.strip_prefix("custom:")?;
    settings.custom_presets.iter().find(|p| p.id == id)
}

pub(super) fn builtin_name(key: &str) -> &str {
    match key {
        "autoGaming" => "Auto Gaming",
        "autoProductive" => "Auto Productive",
        "autoUniversal" => "Auto Universal",
        "autoStreaming" => "Auto Streaming",
        "manual" => "Manual",
        _ => key,
    }
}
