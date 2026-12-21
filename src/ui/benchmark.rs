//! Read-only renderer probe for the target Wayland session.
use super::{horizontal, label, panel, scroller, sidebar, style, titlebar, vertical};
use crate::watcher::{benchmark_gpu, Process};
use gtk::{gio, glib, prelude::*};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub(crate) fn run(output: &str) {
    let output = output.to_owned();
    let app = gtk::Application::builder()
        .application_id("io.dynamic-vram.optimizer.probe")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        let Some((gpu, rows)) = benchmark_gpu() else {
            eprintln!("GPU NVML unavailable");
            app.quit();
            return;
        };
        println!("GPU={} rows={}", gpu.name, rows.len());
        style(false);
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title(format!("DVO GTK4 probe {output}"))
            .default_width(1260)
            .default_height(1100)
            .build();
        window.add_css_class("dvo");
        window.set_titlebar(Some(&titlebar("Manual")));
        let outer = horizontal(0);
        let nav = sidebar();
        nav.set_width_request(200);
        for name in ["Zasoby", "Reguły", "Usługi i zdarzenia", "Ustawienia"] {
            let button = gtk::Button::with_label(name);
            button.add_css_class("flat");
            nav.append(&button);
        }
        outer.append(&nav);
        let list = gio::ListStore::new::<glib::BoxedAnyObject>();
        let content = vertical(16);
        content.set_margin_top(24);
        content.set_margin_bottom(12);
        content.set_margin_start(22);
        content.set_margin_end(22);
        content.append(&label("Zasoby", "title"));
        let metrics = horizontal(12);
        for (title, usage) in [
            ("Zajęty VRAM", gpu.used_mib),
            ("Wolny VRAM", gpu.free_mib),
            ("Rezerwa sterownika", gpu.reserved_mib),
        ] {
            let card = panel(title, "");
            let amount = label(&format!("{usage} MiB"), "metric-value");
            amount.add_css_class("panel-body");
            card.append(&amount);
            card.set_hexpand(true);
            metrics.append(&card);
        }
        content.append(&metrics);
        let chart = panel("Zużycie VRAM w czasie", &gpu.name);
        let plot = gtk::DrawingArea::builder().height_request(420).build();
        plot.set_draw_func(move |_, cr, width, height| {
            cr.set_source_rgb(0.87, 0.87, 0.88);
            cr.set_line_width(1.0);
            for line in 1..8 {
                let y = f64::from(height * line) / 8.0;
                cr.move_to(16.0, y);
                cr.line_to(f64::from(width - 16), y);
            }
            let _ = cr.stroke();
            let y = f64::from(height) * (1.0 - gpu.used_mib as f64 / gpu.total_mib.max(1) as f64);
            cr.set_source_rgb(0.27, 0.27, 0.31);
            cr.move_to(16.0, y);
            cr.line_to(f64::from(width - 16), y);
            let _ = cr.stroke();
        });
        chart.append(&plot);
        content.append(&chart);
        content.append(&panel("Procesy GPU", &rows.len().to_string()));
        list.append(&glib::BoxedAnyObject::new(content.upcast::<gtk::Widget>()));
        for row in rows {
            list.append(&glib::BoxedAnyObject::new(row));
        }
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_bind(|_, obj| {
            let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let first = item.item().and_downcast::<glib::BoxedAnyObject>().unwrap();
            item.set_activatable(false);
            if let Ok(widget) = first.try_borrow::<gtk::Widget>() {
                item.set_child(Some(&*widget));
            } else {
                let data = first.borrow::<Process>();
                let row = horizontal(14);
                row.add_css_class("table-row");
                let name = label(&data.name, "");
                name.set_hexpand(true);
                row.append(&name);
                row.append(&label(&data.pid.to_string(), "muted"));
                row.append(&label(&data.kind, ""));
                row.append(&label(&format!("{} MiB", data.used_mib), ""));
                row.append(&label("Tylko odczyt", "badge"));
                item.set_child(Some(&row));
            };
        });
        factory.connect_unbind(|_, obj| {
            obj.downcast_ref::<gtk::ListItem>()
                .unwrap()
                .set_child(gtk::Widget::NONE);
        });
        let table = gtk::ListView::new(Some(gtk::NoSelection::new(Some(list))), Some(factory));
        let scroll = scroller(&table);
        scroll.add_css_class("workspace");
        scroll.set_margin_top(8);
        scroll.set_margin_bottom(8);
        scroll.set_margin_end(9);
        outer.append(&scroll);
        window.set_child(Some(&outer));
        window.present();
        let app = app.clone();
        let output = output.clone();
        glib::timeout_add_local_once(Duration::from_secs(2), move || {
            measure(&window, &scroll, &app, &output)
        });
    });
    let _ = app.run_with_args(&["dvo-probe"]);
}

fn measure(
    window: &gtk::ApplicationWindow,
    scroll: &gtk::ScrolledWindow,
    app: &gtk::Application,
    expected: &str,
) {
    let app = app.clone();
    record(
        window,
        scroll,
        expected,
        "prototype",
        false,
        Duration::from_secs(6),
        move || app.quit(),
    );
}

pub(super) fn record(
    window: &gtk::ApplicationWindow,
    scroll: &gtk::ScrolledWindow,
    expected: &str,
    page: &str,
    table: bool,
    duration: Duration,
    done: impl FnOnce() + 'static,
) {
    let Some(surface) = window.surface() else {
        done();
        return;
    };
    let display = surface.display();
    let monitor = display.monitor_at_surface(&surface);
    let output = monitor
        .as_ref()
        .and_then(|m| m.connector())
        .unwrap_or_default();
    let hz = monitor.map_or(0.0, |m| f64::from(m.refresh_rate()) / 1000.0);
    let renderer = window
        .renderer()
        .map(|r| r.type_().name())
        .unwrap_or_default();
    let adjustment = scroll.vadjustment();
    let scroll_extent = adjustment.upper() - adjustment.page_size();
    println!("page={page} output={output} expected={expected} hz={hz} scale={} size={}x{} renderer={renderer} scroll_extent={scroll_extent}",
        surface.scale(), window.width(), window.height());
    if output != expected || scroll_extent < 1.0 {
        done();
        return;
    }
    let clock = surface.frame_clock();
    let frames = Rc::new(Cell::new(0));
    let painted = Rc::clone(&frames);
    let after_paint = clock.connect_after_paint(move |_| painted.set(painted.get() + 1));
    let start = Instant::now();
    if table {
        adjustment.set_value(scroll_extent);
    }
    let tick = scroll.add_tick_callback(move |_, _| {
        let elapsed = start.elapsed().as_secs_f64();
        let maximum = adjustment.upper() - adjustment.page_size();
        let fraction = (elapsed * 5.0).cos().mul_add(-0.49, 0.5);
        let range = if table { maximum.min(220.0) } else { maximum };
        adjustment.set_value(maximum - range + fraction * range);
        glib::ControlFlow::Continue
    });
    let page = page.to_owned();
    glib::timeout_add_local_once(duration, move || {
        let seconds = start.elapsed().as_secs_f64();
        let frames = frames.get();
        let memory = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let rss = memory
            .lines()
            .find(|line| line.starts_with("VmRSS:"))
            .unwrap_or_default();
        println!(
            "page={page} after_paint={frames} elapsed={seconds:.3}s fps={:.2} {rss}",
            f64::from(frames) / seconds
        );
        tick.remove();
        clock.disconnect(after_paint);
        done();
    });
}
