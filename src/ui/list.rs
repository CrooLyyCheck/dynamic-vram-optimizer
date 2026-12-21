use gtk::{gio, glib, prelude::*};

pub(super) struct Row {
    key: String,
    version: String,
    end_panel: bool,
    render: Box<dyn Fn() -> gtk::Widget>,
}

impl Row {
    pub(super) fn new(
        key: impl Into<String>,
        version: impl Into<String>,
        render: impl Fn() -> gtk::Widget + 'static,
    ) -> Self {
        Self {
            key: key.into(),
            version: version.into(),
            end_panel: false,
            render: Box::new(render),
        }
    }

    /// Rounding belongs to the logical group, independent of which rows
    /// GtkListView has mounted. Refresh the old and new ends when filtering.
    pub(super) fn end_panel(rows: &mut [Self]) {
        if let Some(last) = rows.last_mut() {
            last.end_panel = true;
        }
    }

    pub(super) fn fixed(key: &str, widget: &impl IsA<gtk::Widget>) -> Self {
        let widget = widget.clone().upcast();
        Self::new(key, "", move || widget.clone())
    }
}

/// Keep existing GObjects at unchanged keys/versions. GTK only binds visible
/// rows, while a changed sample invalidates the affected row individually.
#[derive(Clone)]
pub(super) struct VirtualRows {
    store: gio::ListStore,
    pub(super) view: gtk::ListView,
}

impl VirtualRows {
    pub(super) fn new() -> Self {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, object| {
            let item = object.downcast_ref::<gtk::ListItem>().unwrap();
            item.set_activatable(false);
            item.set_selectable(false);
            item.set_focusable(false);
        });
        factory.connect_bind(|_, object| {
            let item = object.downcast_ref::<gtk::ListItem>().unwrap();
            let data = item
                .item()
                .and_downcast::<glib::BoxedAnyObject>()
                .expect("row data");
            let row = data.borrow::<Row>();
            let rendered = (row.render)();
            if row.end_panel {
                rendered.add_css_class("panel-end");
            }
            item.set_child(Some(&rendered));
        });
        factory.connect_unbind(|_, object| {
            object
                .downcast_ref::<gtk::ListItem>()
                .unwrap()
                .set_child(gtk::Widget::NONE);
        });
        let view = gtk::ListView::new(
            Some(gtk::NoSelection::new(Some(store.clone()))),
            Some(factory),
        );
        view.add_css_class("page-list");
        Self { store, view }
    }

    pub(super) fn update(&self, rows: Vec<Row>) {
        use std::collections::{HashMap, HashSet};
        let wanted: HashSet<_> = rows.iter().map(|row| row.key.as_str()).collect();
        let mut current = HashMap::new();
        for position in (0..self.store.n_items()).rev() {
            let entry = self.entry(position);
            let key = entry.borrow::<Row>().key.clone();
            if wanted.contains(key.as_str()) {
                current.insert(key, entry);
            } else {
                self.store.remove(position);
            }
        }
        for (index, row) in rows.into_iter().enumerate() {
            let index = index as u32;
            let old = current.remove(&row.key);
            let item = old
                .as_ref()
                .filter(|item| {
                    let old = item.borrow::<Row>();
                    old.version == row.version && old.end_panel == row.end_panel
                })
                .cloned()
                .unwrap_or_else(|| glib::BoxedAnyObject::new(row));
            let original = old.and_then(|entry| {
                if index < self.store.n_items() && self.entry(index) == entry {
                    Some(index)
                } else {
                    self.store.find(&entry)
                }
            });
            match original {
                Some(position) if position == index && self.entry(index) == item => {}
                Some(position) if position == index => self.store.splice(index, 1, &[item]),
                Some(position) => {
                    self.store.remove(position);
                    self.store.insert(index, &item);
                }
                None => self.store.insert(index, &item),
            }
        }
    }

    fn entry(&self, index: u32) -> glib::BoxedAnyObject {
        self.store.item(index).and_downcast().expect("row")
    }
}
