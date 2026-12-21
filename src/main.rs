mod launcher;
mod preferences;
mod text;
mod tray;
mod ui;
mod watcher;

use async_channel::Sender;
use gtk::{gdk, gio, glib, prelude::*};
use preferences::{Theme, APP_ID, APP_NAME};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use text::Lang;
use watcher::{Event, Watcher};

enum Message {
    Open,
    Quit,
    Refresh,
    Notice(Event),
    Done(Result<(), String>, Option<String>, Operation),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Other,
    Save,
    Quit,
}

struct State {
    app: glib::WeakRef<gtk::Application>,
    config: PathBuf,
    watcher: Arc<Watcher>,
    socket: Option<PathBuf>,
    tray: Option<ksni::blocking::Handle<tray::StatusItem>>,
    panel: RefCell<Option<Rc<ui::Dashboard>>>,
    lang: Cell<Lang>,
    theme: Cell<Theme>,
    system_dark: Cell<bool>,
    style: gtk::CssProvider,
    sender: Sender<Message>,
    refresh_queued: Arc<AtomicBool>,
    pending: Cell<bool>,
    size: Cell<(i32, i32)>,
}

impl State {
    fn start(app: &gtk::Application) -> Rc<Self> {
        let config = glib::user_config_dir().join(APP_ID);
        let (lang, theme) = preferences::load(&config, &glib::user_data_dir().join(APP_ID));
        let settings = gtk::Settings::default().expect("GTK display");
        let system_dark = settings.is_gtk_application_prefer_dark_theme()
            || settings
                .gtk_theme_name()
                .is_some_and(|s| s.to_lowercase().contains("dark"));
        let style = ui::style(theme == Theme::Dark || (theme == Theme::System && system_dark));
        let (sender, receiver) = async_channel::unbounded();
        let refresh_queued = Arc::new(AtomicBool::new(false));
        let update_sender = sender.clone();
        let queued = refresh_queued.clone();
        let watcher = Arc::new(Watcher::with_updates(
            config.clone(),
            false,
            move |visible, events| {
                if visible && !queued.swap(true, Ordering::AcqRel) {
                    let _ = update_sender.try_send(Message::Refresh);
                }
                for event in events.iter().filter(|e| e.severity == "notice") {
                    let _ = update_sender.try_send(Message::Notice(event.clone()));
                }
            },
        ));
        let socket = launcher::serve(watcher.clone());
        let tray_sender = sender.clone();
        let pixels = include_bytes!("../assets/tray-48.argb");
        let tray = tray::StatusItem::spawn(lang, tray_sender, pixels.to_vec(), 48);
        let state = Rc::new(Self {
            app: app.downgrade(),
            config,
            watcher,
            socket,
            tray,
            lang: Cell::new(lang),
            theme: Cell::new(theme),
            system_dark: Cell::new(system_dark),
            style,
            sender,
            refresh_queued,
            panel: RefCell::new(None),
            pending: Cell::new(false),
            size: Cell::new((
                1260,
                if std::env::var_os("DVO_PROFILE_UI").is_some() {
                    1100
                } else {
                    850
                },
            )),
        });
        let weak = Rc::downgrade(&state);
        glib::spawn_future_local(async move {
            while let Ok(message) = receiver.recv().await {
                let Some(state) = weak.upgrade() else {
                    break;
                };
                state.receive(message);
            }
        });
        let weak = Rc::downgrade(&state);
        settings.connect_gtk_application_prefer_dark_theme_notify(move |s| {
            if let Some(state) = weak.upgrade() {
                state
                    .system_dark
                    .set(s.is_gtk_application_prefer_dark_theme());
                state.apply_theme();
            }
        });
        state.watch_color_scheme();
        state
    }

    fn watch_color_scheme(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Ok(portal) = gio::DBusProxy::for_bus_future(
                gio::BusType::Session,
                gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES,
                None,
                "org.freedesktop.portal.Desktop",
                "/org/freedesktop/portal/desktop",
                "org.freedesktop.portal.Settings",
            )
            .await
            else {
                return;
            };
            let params = ("org.freedesktop.appearance", "color-scheme").to_variant();
            if let Ok(value) = portal
                .call_future("Read", Some(&params), gio::DBusCallFlags::NONE, 2500)
                .await
            {
                if let Some(state) = weak.upgrade() {
                    state.set_portal_theme(&value.child_value(0));
                }
            }
            let changed = weak.clone();
            portal.connect_local("g-signal", false, move |args| {
                let signal = args[2].get::<String>().ok();
                if signal.as_deref() == Some("SettingChanged") {
                    let args = args[3]
                        .get::<glib::Variant>()
                        .expect("portal signal parameters");
                    if args.child_get::<String>(0) == "org.freedesktop.appearance"
                        && args.child_get::<String>(1) == "color-scheme"
                    {
                        if let Some(state) = changed.upgrade() {
                            state.set_portal_theme(&args.child_value(2));
                        }
                    }
                }
                None
            });
            if let Some(state) = weak.upgrade() {
                // Keep the proxy, and the signal subscription, for the application lifetime.
                let Some(app) = state.app.upgrade() else {
                    return;
                };
                app.connect_shutdown(move |_| {
                    let _ = &portal;
                });
            }
        });
    }

    fn set_portal_theme(&self, value: &glib::Variant) {
        let mut value = value.clone();
        while value.is_type(glib::VariantTy::VARIANT) {
            value = value.as_variant().expect("variant value");
        }
        match value.get::<u32>() {
            Some(1) => self.system_dark.set(true),
            Some(2) => self.system_dark.set(false),
            Some(0) => {
                if let Some(settings) = gtk::Settings::default() {
                    self.system_dark.set(
                        settings.is_gtk_application_prefer_dark_theme()
                            || settings
                                .gtk_theme_name()
                                .is_some_and(|s| s.to_lowercase().contains("dark")),
                    );
                }
            }
            _ => return,
        }
        self.apply_theme();
    }

    fn apply_theme(&self) {
        let theme = self.theme.get();
        ui::update_style(
            &self.style,
            theme == Theme::Dark || (theme == Theme::System && self.system_dark.get()),
        );
    }

    fn set_theme(&self, theme: Theme) -> Result<(), String> {
        preferences::write_pref(&self.config, "ui-theme", theme.code())?;
        self.theme.set(theme);
        self.apply_theme();
        Ok(())
    }

    fn set_lang(&self, lang: Lang) -> Result<(), String> {
        preferences::write_pref(&self.config, "ui-language", lang.code())?;
        self.lang.set(lang);
        if let Some(tray) = &self.tray {
            tray.update(|icon| icon.lang = lang);
        }
        Ok(())
    }

    fn show(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if let Some(panel) = self.panel.borrow().as_ref() {
            panel.window.unminimize();
            panel.window.present();
            return;
        }
        let window = ui::Dashboard::new(self, &app, self.size.get());
        window.window.present();
        self.panel.replace(Some(window));
        self.watcher.set_window_visible(true);
    }

    fn close(self: &Rc<Self>, window: &gtk::ApplicationWindow) -> glib::Propagation {
        if self.tray.is_none() {
            if let Some(panel) = self.panel.borrow().as_ref() {
                panel.confirm_quit();
            }
            return glib::Propagation::Stop;
        }
        if !window.is_maximized() {
            self.size
                .set((window.width().max(740), window.height().max(550)));
        }
        self.watcher.set_window_visible(false);
        self.panel.take();
        glib::Propagation::Proceed
    }

    fn execute(
        &self,
        success: Option<String>,
        operation: Operation,
        action: impl FnOnce(&Watcher) -> Result<(), String> + Send + 'static,
    ) {
        if self.pending.replace(true) {
            return;
        }
        if let Some(panel) = self.panel.borrow().as_ref() {
            panel.set_pending(true);
        }
        let watcher = self.watcher.clone();
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let result = action(&watcher);
            let _ = sender.send_blocking(Message::Done(result, success, operation));
        });
    }

    fn quit(&self) {
        self.execute(None, Operation::Quit, Watcher::shutdown);
    }

    fn notify(&self, title: &str, body: &str) {
        if let Some(app) = self.app.upgrade() {
            let notification = gio::Notification::new(title);
            notification.set_body(Some(body));
            notification.set_icon(&gio::ThemedIcon::new(APP_ID));
            notification.set_default_action("app.open");
            app.send_notification(None, &notification);
        }
    }

    fn receive(self: &Rc<Self>, message: Message) {
        match message {
            Message::Open => self.show(),
            Message::Quit => self.quit(),
            Message::Refresh => {
                self.refresh_queued.store(false, Ordering::Release);
                if let Some(panel) = self.panel.borrow().as_ref() {
                    panel.refresh();
                }
            }
            Message::Notice(event) => self.notify(
                APP_NAME,
                if self.lang.get() == Lang::En {
                    &event.message_en
                } else {
                    &event.message
                },
            ),
            Message::Done(result, success, operation) => {
                self.pending.set(false);
                if operation == Operation::Quit {
                    if result.is_ok() {
                        if let Some(app) = self.app.upgrade() {
                            app.quit();
                        }
                        return;
                    }
                    self.show();
                    self.notify(
                        self.lang.get().t("Nie udało się przywrócić usług"),
                        result.as_ref().unwrap_err(),
                    );
                }
                if let Some(panel) = self.panel.borrow().as_ref() {
                    panel.set_pending(false);
                    if operation == Operation::Save && result.is_ok() {
                        panel.adopt_saved();
                    }
                    panel.refresh();
                    match result {
                        Err(error) => panel.feedback(&error, true),
                        Ok(()) => {
                            if let Some(success) = success {
                                panel.feedback(&success, false);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn main() -> glib::ExitCode {
    let args: Vec<_> = std::env::args_os().collect();
    if args.iter().any(|arg| arg == "--version") {
        println!("{APP_NAME} {}", env!("CARGO_PKG_VERSION"));
        return glib::ExitCode::SUCCESS;
    }
    if args.iter().any(|arg| arg == "--prepare-launch") {
        return glib::ExitCode::try_from(launcher::client(&args))
            .unwrap_or(glib::ExitCode::FAILURE);
    }
    if args.get(1).is_some_and(|arg| arg == "--renderer-probe") {
        if let Some(output) = args.get(2).and_then(|arg| arg.to_str()) {
            ui::benchmark::run(output);
            return glib::ExitCode::SUCCESS;
        }
        return glib::ExitCode::FAILURE;
    }
    // Required for GTK 4.14 to opt into GtkFileChooserNative's portal backend.
    if std::env::var_os("GTK_USE_PORTAL").is_none() {
        std::env::set_var("GTK_USE_PORTAL", "1");
    }
    let application_id = if std::env::var_os("DVO_PROFILE_UI").is_some() {
        "io.dynamic-vram.optimizer.profile"
    } else {
        APP_ID
    };
    let app = gtk::Application::builder()
        .application_id(application_id)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    let state: Rc<RefCell<Option<Rc<State>>>> = Rc::new(RefCell::new(None));
    let hold = Rc::new(RefCell::new(None));
    app.connect_startup({
        let state = state.clone();
        let hold = hold.clone();
        move |app| {
            let current = State::start(app);
            let open = gio::SimpleAction::new("open", None);
            let sender = current.sender.clone();
            open.connect_activate(move |_, _| {
                let _ = sender.try_send(Message::Open);
            });
            app.add_action(&open);
            let quit = gio::SimpleAction::new("quit", None);
            let sender = current.sender.clone();
            quit.connect_activate(move |_, _| {
                let _ = sender.try_send(Message::Quit);
            });
            app.add_action(&quit);
            if std::env::var_os("DVO_PROFILE_UI").is_some() {
                let profile = gio::SimpleAction::new("profile", Some(glib::VariantTy::STRING));
                let weak = Rc::downgrade(&current);
                profile.connect_activate(move |_, parameter| {
                    let (Some(state), Some(output)) =
                        (weak.upgrade(), parameter.and_then(glib::Variant::str))
                    else {
                        return;
                    };
                    if let Some(window) = state.panel.borrow().as_ref() {
                        window.profile(output);
                    };
                });
                app.add_action(&profile);
            }
            for signal in [libc::SIGTERM, libc::SIGINT] {
                let weak = Rc::downgrade(&current);
                glib::unix_signal_add_local(signal, move || {
                    if let Some(state) = weak.upgrade() {
                        state.quit();
                    }
                    glib::ControlFlow::Continue
                });
            }
            hold.replace(Some(app.hold()));
            state.replace(Some(current));
            if let Some(display) = gdk::Display::default() {
                if let Some(appdir) = std::env::var_os("APPDIR") {
                    gtk::IconTheme::for_display(&display)
                        .add_search_path(PathBuf::from(appdir).join("usr/share/icons"));
                }
            }
        }
    });
    app.connect_activate({
        let state = state.clone();
        move |_| {
            if let Some(state) = state.borrow().as_ref() {
                state.show();
            }
        }
    });
    app.connect_command_line({
        let state = state.clone();
        move |_, cmd| {
            if let Some(state) = state.borrow().as_ref() {
                let background = cmd.arguments().iter().any(|arg| arg == "--background");
                if !background || state.tray.is_none() {
                    state.show();
                }
            }
            glib::ExitCode::SUCCESS
        }
    });
    app.connect_shutdown(move |_| {
        if let Some(state) = state.take() {
            state.panel.take();
            if let Some(path) = &state.socket {
                launcher::remove(path);
            }
            state.sender.close();
        }
        hold.take();
    });
    app.run()
}
