//! QryBase Native Linux Client (GTK 4 + libadwaita) directly linked to `qrybase-core`.
//!
//! Preserves the exact 5-zone TablePlus spatial layout and pure-neutral charcoal aesthetic
//! (`docs/DESIGN_SYSTEM.md`), with zero Electron/WebView overhead.

use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, Button, CssProvider, Label, ListBox, Orientation, Paned, ScrolledWindow,
    SearchEntry, TextView,
};
use libadwaita as adw;
use libadwaita::prelude::*;
use qb_driver_sqlite::SqliteDriver;
use qb_sql::{SqlDialect, beautify_sql};

const APP_ID: &str = "dev.qrybase.QryBase";
const THEME_CSS: &str = include_str!("theme.css");

fn main() -> gtk4::glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();

    app.connect_startup(|_| {
        let provider = CssProvider::new();
        provider.load_from_string(THEME_CSS);
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    });

    app.connect_activate(build_workspace_window);
    app.run()
}

fn build_workspace_window(app: &adw::Application) {
    // Open built-in SQLite sandbox via shared Rust core.
    let mut driver = SqliteDriver::open_in_memory().ok();
    if let Some(drv) = driver.as_mut() {
        let _ = drv.execute_transaction(&[
            "CREATE TABLE users (id TEXT PRIMARY KEY, name TEXT, role TEXT, email TEXT, status TEXT)".to_owned(),
            "INSERT INTO users VALUES ('019ae6e1-d1af', 'Maya Lin', 'owner', 'maya@pixelhaven.dev', 'active')".to_owned(),
            "INSERT INTO users VALUES ('019ae6e2-8b3c', 'Liam Vance', 'admin', 'liam@pixelhaven.dev', 'active')".to_owned(),
        ]);
    }

    let root = GtkBox::new(Orientation::Vertical, 0);

    // ZONE 1: Single-row 40px Toolbar with Full-Width Environment Banner
    let toolbar = GtkBox::new(Orientation::Horizontal, 8);
    toolbar.add_css_class("qb-toolbar");
    toolbar.set_margin_start(10);
    toolbar.set_margin_end(10);
    toolbar.set_margin_top(6);
    toolbar.set_margin_bottom(6);

    let sql_btn = Button::with_label("SQL");
    let beautify_btn = Button::with_label("Beautify Ctrl+I");
    let banner = Label::new(Some("LOCAL | SQLite : QryBase Linux : billing : users"));
    banner.add_css_class("qb-env-banner-local");
    banner.set_hexpand(true);

    toolbar.append(&sql_btn);
    toolbar.append(&banner);
    toolbar.append(&beautify_btn);
    root.append(&toolbar);

    // ZONES 2–5 horizontal body
    let body = GtkBox::new(Orientation::Horizontal, 0);
    body.set_vexpand(true);

    // ZONE 2: Far-left 46px vertical DB rail
    let rail = GtkBox::new(Orientation::Vertical, 10);
    rail.add_css_class("qb-rail");
    rail.set_width_request(46);
    rail.append(&Label::new(Some("db")));
    body.append(&rail);

    // ZONE 3: Left Object Sidebar (Items | Queries | History)
    let sidebar = GtkBox::new(Orientation::Vertical, 6);
    sidebar.add_css_class("qb-panel");
    sidebar.set_width_request(215);
    let search = SearchEntry::new();
    search.set_placeholder_text(Some("Search for item..."));
    sidebar.append(&search);

    let tables_list = ListBox::new();
    if let Some(schema) = driver.as_ref().and_then(|d| d.introspect_schema().ok()) {
        for tbl in schema.tables {
            let lbl = Label::new(Some(&format!("▸ {} ({} cols)", tbl.name, tbl.columns.len())));
            lbl.set_xalign(0.0);
            tables_list.append(&lbl);
        }
    }
    sidebar.append(&tables_list);

    // ZONE 4: Center SQL + Result Canvas
    let sql_view = TextView::new();
    sql_view
        .buffer()
        .set_text("SELECT id, name, role, email, status FROM users ORDER BY id;");
    sql_view.set_vexpand(true);
    let sql_scroll = ScrolledWindow::builder().child(&sql_view).build();

    let buf_clone = sql_view.buffer();
    beautify_btn.connect_clicked(move |_| {
        let (start, end) = buf_clone.bounds();
        let text = buf_clone.text(&start, &end, false);
        let formatted = beautify_sql(&text, SqlDialect::Sqlite);
        buf_clone.set_text(&formatted);
    });

    // ZONE 5: Right Inspector (Details | Assistant)
    let inspector = GtkBox::new(Orientation::Vertical, 8);
    inspector.add_css_class("qb-inspector");
    inspector.set_width_request(205);
    inspector.append(&Label::new(Some("Details | Assistant")));
    inspector.append(&Label::new(Some("data_size: 16 KB")));
    inspector.append(&Label::new(Some("index_size: 48 KB")));

    let center_paned = Paned::new(Orientation::Horizontal);
    center_paned.set_start_child(Some(&sidebar));
    center_paned.set_end_child(Some(&sql_scroll));
    center_paned.set_hexpand(true);

    body.append(&center_paned);
    body.append(&inspector);
    root.append(&body);

    // Bottom status bar matching [ Data ] Structure Index + Row
    let footer = GtkBox::new(Orientation::Horizontal, 8);
    footer.add_css_class("qb-footer");
    footer.append(&Label::new(Some("[ Data ]  Structure  Index  + Row")));
    root.append(&footer);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("QryBase")
        .default_width(1200)
        .default_height(740)
        .content(&root)
        .build();
    window.present();
}
