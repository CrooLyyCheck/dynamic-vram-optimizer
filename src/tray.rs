use crate::{
    preferences::{APP_ID, APP_NAME},
    text::Lang,
    Message,
};
use async_channel::Sender;
use ksni::{
    blocking::TrayMethods,
    menu::{MenuItem, StandardItem},
    Icon, Tray,
};

pub(crate) struct StatusItem {
    pub(crate) lang: Lang,
    sender: Sender<Message>,
    argb: Vec<u8>,
    size: i32,
}

impl StatusItem {
    pub(crate) fn spawn(
        lang: Lang,
        sender: Sender<Message>,
        argb: Vec<u8>,
        size: i32,
    ) -> Option<ksni::blocking::Handle<Self>> {
        match (Self {
            lang,
            sender,
            argb,
            size,
        })
        .assume_sni_available(true)
        .spawn()
        {
            Ok(handle) => Some(handle),
            Err(error) => {
                eprintln!("StatusNotifierItem: {error}");
                None
            }
        }
    }
}

impl Tray for StatusItem {
    const MENU_ON_ACTIVATE: bool = false;

    fn id(&self) -> String {
        APP_ID.into()
    }
    fn title(&self) -> String {
        APP_NAME.into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        vec![Icon {
            width: self.size,
            height: self.size,
            data: self.argb.clone(),
        }]
    }

    fn activate(&mut self, _: i32, _: i32) {
        let _ = self.sender.try_send(Message::Open);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: self.lang.t("Otwórz panel").into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.sender.try_send(Message::Open);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: self.lang.t("Zakończ i przywróć usługi").into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.sender.try_send(Message::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}
