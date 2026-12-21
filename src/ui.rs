pub(crate) mod benchmark;
use gtk::{gdk, gio, glib, prelude::*};
use std::{cell::Cell, rc::Rc};

pub(crate) fn style(dark: bool) -> gtk::CssProvider {
    let provider = gtk::CssProvider::new();
    update_style(&provider, dark);
    gtk::style_context_add_provider_for_display(
        &gdk::Display::default().expect("display"),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    provider
}

pub(crate) fn update_style(provider: &gtk::CssProvider, dark: bool) {
    let palette = if dark {
        include_str!("ui/dark.css")
    } else {
        include_str!("ui/light.css")
    };
    provider.load_from_string(&format!("{palette}\n{}", include_str!("ui/theme.css")));
}

pub(crate) fn label(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::builder().label(text).xalign(0.0).build();
    if !class.is_empty() {
        label.add_css_class(class);
    }
    label
}

pub(crate) fn vertical(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

pub(crate) fn horizontal(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

pub(crate) fn panel(title: &str, description: &str) -> gtk::Box {
    let subtitle = (!description.is_empty()).then(|| note(description, "muted"));
    panel_with_subtitle(title, subtitle.as_ref())
}

fn panel_with_subtitle(title: &str, subtitle: Option<&gtk::Label>) -> gtk::Box {
    let panel = vertical(0);
    panel.add_css_class("panel");
    let heading = horizontal(16);
    heading.add_css_class("panel-body");
    let text = vertical(4);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    text.append(&note(title, "heading"));
    if let Some(subtitle) = subtitle {
        text.append(subtitle);
    }
    heading.append(&text);
    panel.append(&heading);
    panel
}

/// Keep actions aligned with their section title and inside the same inset.
fn panel_action(panel: &gtk::Box, action: &impl IsA<gtk::Widget>) {
    action.set_valign(gtk::Align::Center);
    panel
        .first_child()
        .and_downcast::<gtk::Box>()
        .expect("panel heading")
        .append(action);
}

pub(crate) fn titlebar(preset: &str) -> gtk::HeaderBar {
    let bar = gtk::HeaderBar::builder()
        .decoration_layout(":minimize,maximize,close")
        .build();
    let title = horizontal(8);
    let bytes = glib::Bytes::from_static(include_bytes!("../assets/io.dynamic-vram.optimizer.png"));
    let icon = gtk::Image::from_paintable(Some(
        &gdk::Texture::from_bytes(&bytes).expect("application icon"),
    ));
    icon.set_pixel_size(24);
    title.append(&icon);
    title.append(&label(crate::preferences::APP_NAME, "heading"));
    if !preset.is_empty() {
        title.append(&label(preset, "muted"));
    }
    bar.set_title_widget(Some(&title));
    bar
}

pub(crate) fn sidebar() -> gtk::Box {
    let nav = vertical(4);
    nav.add_css_class("navigation");
    nav
}

pub(crate) fn scroller(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let scroll = gtk::ScrolledWindow::builder()
        .child(child)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .kinetic_scrolling(true)
        .hexpand(true)
        .vexpand(true)
        .build();

    // Bubble from the content so controls such as spin buttons get first refusal.
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
    let adjustment = scroll.vadjustment();
    let motion = Rc::new(Cell::new(None::<WheelMotion>));
    wheel.connect_scroll(move |controller, dx, dy| {
        if controller.unit() != gdk::ScrollUnit::Wheel
            || dx != 0.0
            || dy == 0.0
            || controller
                .current_event_state()
                .intersects(gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::CONTROL_MASK)
        {
            return glib::Propagation::Proceed;
        }
        let widget = controller.widget().unwrap();
        if !widget.settings().is_gtk_enable_animations() {
            return glib::Propagation::Proceed;
        }

        let position = adjustment.value();
        let pending = motion
            .get()
            .filter(|m| (m.position.round() - position).abs() <= 1.0);
        let base = pending
            .filter(|m| (m.target - position) * dy > 0.0)
            .map_or(position, |m| m.target);
        // Keep GtkScrolledWindow's native distance per wheel notch.
        let step = adjustment.page_size().powf(2.0 / 3.0);
        let target = (base + dy * step).clamp(adjustment.lower(), scroll_limit(&adjustment));
        let time = pending.map_or_else(glib::monotonic_time, |m| m.time);
        if motion
            .replace(Some(WheelMotion {
                position,
                target,
                time,
            }))
            .is_none()
        {
            let motion = motion.clone();
            let adjustment = adjustment.clone();
            widget.add_tick_callback(move |_, clock| {
                let mut m = motion.take().unwrap();
                // GtkListView can shift a rounded offset by one pixel during layout.
                // Larger changes mean another input took over.
                if (adjustment.value() - m.position.round()).abs() > 1.0 {
                    return glib::ControlFlow::Break;
                }
                m.target = m
                    .target
                    .clamp(adjustment.lower(), scroll_limit(&adjustment));
                let now = clock.frame_time();
                let elapsed = (now - m.time).clamp(0, 50_000) as f64;
                m.time = now;
                m.position += (m.target - m.position) * (1.0 - (-elapsed / 55_000.0).exp());
                if (m.target - m.position).abs() < 0.5 {
                    adjustment.set_value(m.target.round());
                    return glib::ControlFlow::Break;
                }
                adjustment.set_value(m.position.round());
                motion.set(Some(m));
                glib::ControlFlow::Continue
            });
        }
        glib::Propagation::Stop
    });
    child.add_controller(wheel);
    scroll
}

#[derive(Clone, Copy)]
struct WheelMotion {
    position: f64,
    target: f64,
    time: i64,
}

fn scroll_limit(adjustment: &gtk::Adjustment) -> f64 {
    (adjustment.upper() - adjustment.page_size()).max(adjustment.lower())
}

mod dashboard;
mod list;
mod resources;
mod rules;
mod settings;
pub(crate) use dashboard::Dashboard;

pub(crate) fn button(text: &str, action: impl Fn() + 'static) -> gtk::Button {
    let button = gtk::Button::with_label(text);
    button.connect_clicked(move |_| action());
    button
}

pub(crate) fn note(text: &str, class: &str) -> gtk::Label {
    let note = label(text, class);
    note.set_wrap(true);
    note.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    note
}

pub(crate) fn row(title: &str, detail: &str, right: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = horizontal(12);
    row.add_css_class("rule-row");
    let left = vertical(4);
    left.set_hexpand(true);
    left.set_valign(gtk::Align::Center);
    left.append(&note(title, "strong"));
    if !detail.is_empty() {
        left.append(&note(detail, "muted"));
    }
    right.set_valign(gtk::Align::Center);
    row.append(&left);
    row.append(right);
    row
}

pub(crate) fn badge(text: &str, variant: &str) -> gtk::Label {
    let label = label(text, "badge");
    label.set_halign(gtk::Align::Start);
    label.set_valign(gtk::Align::Center);
    if !variant.is_empty() {
        label.add_css_class(variant);
    }
    label
}

pub(crate) fn empty(panel: &gtk::Box, text: &str) {
    let info = note(text, "muted");
    info.add_css_class("panel-body");
    panel.append(&info);
}

pub(crate) fn toggle(active: bool, action: impl Fn(bool) + 'static) -> gtk::Switch {
    let toggle = gtk::Switch::builder()
        .active(active)
        .halign(gtk::Align::End)
        .build();
    toggle.connect_active_notify(move |s| action(s.is_active()));
    toggle
}

pub(crate) fn choice(options: &[&str], selected: usize) -> gtk::DropDown {
    let dropdown = gtk::DropDown::from_strings(options);
    // Native selection/search, with a bounded text column in both surfaces.
    // The closed control must never force a whole game title into the window.
    let flexible = options.is_empty() || options.iter().any(|option| option.chars().count() > 32);
    let factory = |popup: bool| {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_bind(move |_, object| {
            let item = object.downcast_ref::<gtk::ListItem>().unwrap();
            let value = item.item().and_downcast::<gtk::StringObject>().unwrap();
            let text = label(&value.string(), "");
            text.set_hexpand(true);
            if popup {
                text.set_wrap(true);
                text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
                text.set_max_width_chars(44);
                let row = horizontal(12);
                row.append(&text);
                let check = gtk::Image::from_icon_name("object-select-symbolic");
                check.add_css_class("choice-check");
                row.append(&check);
                item.set_child(Some(&row));
            } else {
                if flexible {
                    text.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    text.set_tooltip_text(Some(&value.string()));
                }
                item.set_child(Some(&text));
            }
        });
        factory
    };
    dropdown.set_factory(Some(&factory(false)));
    dropdown.set_list_factory(Some(&factory(true)));
    dropdown.set_selected(selected as u32);
    dropdown
}

pub(crate) fn number(
    value: u64,
    min: u64,
    max: u64,
    action: impl Fn(u64) + 'static,
) -> gtk::SpinButton {
    let control = gtk::SpinButton::with_range(min as f64, max as f64, 1.0);
    control.set_value(value as f64);
    control.connect_value_changed(move |spin| action(spin.value_as_int() as u64));
    control
}

pub(crate) fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

pub(crate) fn field(title: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let field = vertical(6);
    let name = label(title, "strong");
    name.set_mnemonic_widget(Some(widget));
    field.append(&name);
    field.append(widget);
    field
}

pub(crate) fn entry(value: &str, max_length: i32) -> gtk::Entry {
    gtk::Entry::builder()
        .text(value)
        .max_length(max_length)
        .hexpand(true)
        .build()
}

pub(crate) fn copy(value: &str) {
    if let Some(display) = gdk::Display::default() {
        display.clipboard().set_text(value);
    }
}

#[allow(deprecated)]
pub(crate) fn dialog(window: &gtk::ApplicationWindow, title: &str) -> gtk::Dialog {
    let dialog = gtk::Dialog::builder()
        .title(title)
        .transient_for(window)
        .modal(true)
        .destroy_with_parent(true)
        .default_width(510)
        .build();
    dialog.add_css_class("dvo");
    let content = dialog.content_area();
    content.set_spacing(12);
    content.add_css_class("panel-body");
    dialog
}

pub(crate) fn browse(
    parent: &impl IsA<gtk::Window>,
    title: &str,
    done: impl FnOnce(Result<Option<String>, String>) + 'static,
) {
    gtk::FileDialog::builder()
        .title(title)
        .modal(true)
        .build()
        .open(Some(parent), gio::Cancellable::NONE, move |result| {
            let result = match result {
                Ok(file) => file
                    .path()
                    .and_then(|path| path.into_os_string().into_string().ok())
                    .map(Some)
                    .ok_or_else(|| "Ścieżka zawiera nieobsługiwane znaki.".into()),
                Err(error)
                    if error.matches(gtk::DialogError::Dismissed)
                        || error.matches(gio::IOErrorEnum::Cancelled) =>
                {
                    Ok(None)
                }
                Err(error) => Err(error.to_string()),
            };
            done(result);
        });
}
