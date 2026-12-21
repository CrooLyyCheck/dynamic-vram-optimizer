//! Permission changes take effect immediately, independently of draft rules.
use super::{button, clear, dialog, note, row, vertical, Dashboard, Lang};
use crate::watcher::access::{self, Change};
use gtk::{glib, prelude::*};
use std::rc::Rc;

struct Panel {
    lang: Lang,
    names: Vec<String>,
    status: gtk::Label,
    controls: gtk::Box,
}

#[allow(deprecated)]
pub(super) fn open(dash: &Rc<Dashboard>) {
    let lang = dash.lang();
    let modal = dialog(&dash.window, lang.t("Uprawnienia usług"));
    modal.set_default_size(620, 520);
    modal.add_button(lang.t("Zamknij"), gtk::ResponseType::Close);
    modal.connect_response(|d, _| d.close());
    let content = modal.content_area();
    content.append(&note(lang.t("Domyślnie jedna zgoda obejmuje bieżącą sesję. Przy ręcznym starcie system zapyta od razu. Po wykryciu gry kliknij „Zezwól na tę sesję”. Przywracanie usług nie wymaga kolejnej zgody."),"muted"));
    content.append(&note(lang.t("Stała zgoda działa od razu dla tego konta na tym komputerze, we wszystkich presetach. Inne programy tego konta też mogą wtedy wstrzymać wymienione usługi. Cofnięcie nie blokuje przywracania."),"muted"));
    let status = note("", "strong");
    content.append(&status);
    let controls = vertical(8);
    content.append(&crate::ui::scroller(&controls));
    let panel = Rc::new(Panel {
        lang,
        names: access::configured(&dash.draft()),
        status,
        controls,
    });
    modal.connect_destroy({
        let panel = panel.clone();
        move |_| clear(&panel.controls)
    });
    modal.present();
    if access::installed() {
        panel.perform(Change::List)
    } else {
        panel.render(None)
    }
}

impl Panel {
    fn control(self: &Rc<Self>, title: &str, action: Change) -> gtk::Button {
        let weak = Rc::downgrade(self);
        button(self.lang.t(title), move || {
            if let Some(panel) = weak.upgrade() {
                panel.perform(action.clone());
            }
        })
    }

    fn perform(self: &Rc<Self>, action: Change) {
        self.controls.set_sensitive(false);
        self.status.set_text(self.lang.t(match &action {
            Change::Install => "Oczekiwanie na zgodę administratora na instalację…",
            Change::Grant(_) => "Potwierdź dokładną listę usług w oknie polkit…",
            _ => "Sprawdzam uprawnienia…",
        }));
        let (tx, rx) = async_channel::bounded(1);
        let installing = matches!(action, Change::Install);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(access::change(action));
        });
        let panel = self.clone();
        glib::spawn_future_local(async move {
            let Ok(result) = rx.recv().await else {
                return;
            };
            panel.controls.set_sensitive(true);
            match result {
                Ok(grants) => panel.render(Some(grants)),
                Err(err) => {
                    if panel.controls.first_child().is_none() || installing {
                        panel.render(None);
                    }
                    panel.status.set_text(panel.lang.t(if installing {
                        "Nie zainstalowano pomocnika. Sprawdź agenta polkit, dostęp do zapisu i istniejące pliki. Instalator nie nadpisuje innej wersji."
                    } else if err.kind()==std::io::ErrorKind::PermissionDenied {
                        "Brak zgody. Możliwe anulowanie lub brak aktywnej sesji z agentem polkit."
                    } else if err.kind()==std::io::ErrorKind::InvalidInput {
                        "Sprawdź nazwę i dostępność usługi. Podaj nazwę kanoniczną zamiast aliasu."
                    } else {
                        "Pomocnik nie odpowiada. Sprawdź systemd i polkit, a następnie odśwież."
                    }));
                }
            }
        });
    }

    fn render(self: &Rc<Self>, grants: Option<Vec<String>>) {
        clear(&self.controls);
        let lang = self.lang;
        let Some(grants) = grants else {
            if access::installed() {
                self.controls
                    .append(&self.control("Odśwież zgody", Change::List));
            } else {
                self.status
                    .set_text(lang.t("Pomocnik usług nie jest aktywny"));
                self.controls.append(&note(lang.t("Jednorazowa instalacja dodaje mały program systemowy, gniazdo systemd i dwie akcje polkit. Wymaga zaufanego AppImage, systemd, Python 3, pkexec i graficznego agenta polkit. Bez pomocnika obowiązują dotychczasowe uprawnienia systemd."),"muted"));
                let install = self.control("Zainstaluj pomocnika…", Change::Install);
                install.set_sensitive(access::supported());
                self.controls.append(&install);
                if !access::supported() {
                    self.controls.append(&note(
                        lang.t("Brakuje wymaganych narzędzi lub pakietu instalacyjnego AppImage."),
                        "error",
                    ));
                }
            }
            return;
        };
        self.status
            .set_text(lang.t("Pomocnik aktywny · automatyczne przywracanie"));
        let missing: Vec<_> = self
            .names
            .iter()
            .filter(|n| !grants.contains(n))
            .cloned()
            .collect();
        if self.names.is_empty() {
            self.controls.append(&note(
                lang.t(
                    "Ten preset nie ma kwalifikujących się reguł zatrzymania usług systemowych.",
                ),
                "muted",
            ));
        } else {
            self.controls.append(&note(lang.t("Zgoda dla wszystkich obejmuje tylko poniższe reguły bieżącego presetu, także niezapisane. Nowe usługi wymagają osobnej zgody."),"muted"));
            for name in &self.names {
                if grants.contains(name) {
                    self.controls.append(&row(
                        name,
                        lang.t("Stała zgoda"),
                        &self.control("Cofnij", Change::Revoke(name.clone())),
                    ));
                } else {
                    self.controls.append(&row(
                        name,
                        lang.t("Raz na sesję"),
                        &self.control("Zezwól na stałe…", Change::Grant(vec![name.clone()])),
                    ));
                }
            }
            if !missing.is_empty() {
                self.controls.append(&self.control(
                    "Zezwól na stałe dla wszystkich z listy…",
                    Change::Grant(missing),
                ));
            }
        }
        for name in grants.iter().filter(|n| !self.names.contains(n)) {
            self.controls.append(&row(
                name,
                lang.t("Stała zgoda poza bieżącą listą"),
                &self.control("Cofnij", Change::Revoke(name.clone())),
            ));
        }
        if !grants.is_empty() {
            self.controls.append(
                &self.control("Cofnij wszystkie stałe zgody tego konta", Change::RevokeAll),
            );
        }
        self.controls
            .append(&self.control("Odśwież zgody", Change::List));
    }
}
