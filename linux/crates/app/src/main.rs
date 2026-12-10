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
use qb_core::{CellValue, SafeModeLevel, SchemaInfo};
use qb_driver_sqlite::SqliteDriver;
use qb_export::{ExportFormat, export_result_set};
use qb_session::{CommitTarget, PendingChangeLedger};
use qb_sql::{
    SqlDialect, StatementSafetyClass, beautify_sql, evaluate_safe_mode, split_statements,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

const APP_ID: &str = "dev.qrybase.QryBase";
const THEME_CSS: &str = include_str!("theme.css");

struct LinuxWorkbenchState {
    driver: SqliteDriver,
    ledger: PendingChangeLedger,
    schema: Option<SchemaInfo>,
    active_table: String,
    safe_mode: SafeModeLevel,
    next_insert_id: u64,
}

fn main() -> gtk4::glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();

    app.connect_startup(|_| {
        adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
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
    let Ok(mut driver) = SqliteDriver::open_in_memory() else {
        return;
    };
    let _ = driver.execute_transaction(&[
        "CREATE TABLE users (id TEXT PRIMARY KEY, name TEXT NOT NULL, role TEXT NOT NULL, email TEXT NOT NULL, status TEXT NOT NULL)".to_owned(),
        "CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id TEXT, status TEXT, total_cents INTEGER)".to_owned(),
        "INSERT INTO users VALUES ('019ae6e1-d1af', 'Maya Lin', 'owner', 'maya@pixelhaven.dev', 'active')".to_owned(),
        "INSERT INTO users VALUES ('019ae6e2-8b3c', 'Liam Vance', 'admin', 'liam@pixelhaven.dev', 'active')".to_owned(),
        "INSERT INTO orders VALUES (1, '019ae6e1-d1af', 'paid', 184200)".to_owned(),
    ]);
    let initial_schema = driver.introspect_schema().ok();

    let state = Rc::new(RefCell::new(LinuxWorkbenchState {
        driver,
        ledger: PendingChangeLedger::new(),
        schema: initial_schema,
        active_table: "users".to_owned(),
        safe_mode: SafeModeLevel::Alert,
        next_insert_id: 1,
    }));

    let root = GtkBox::new(Orientation::Vertical, 0);

    // ZONE 1: Single-row 40px Toolbar with Full-Width Environment Banner
    let toolbar = GtkBox::new(Orientation::Horizontal, 8);
    toolbar.add_css_class("qb-toolbar");
    toolbar.set_margin_start(10);
    toolbar.set_margin_end(10);
    toolbar.set_margin_top(6);
    toolbar.set_margin_bottom(6);

    let sql_btn = Button::with_label("SQL");
    let discard_btn = Button::with_label("Discard");
    let commit_btn = Button::with_label("Commit (0)");
    discard_btn.set_sensitive(false);
    commit_btn.set_sensitive(false);
    let beautify_btn = Button::with_label("Beautify Ctrl+I");
    let run_btn = Button::with_label("Run Ctrl+Enter");
    let banner = Label::new(Some("LOCAL | SQLite : QryBase Linux : main : users"));
    banner.add_css_class("qb-env-banner-local");
    banner.set_hexpand(true);

    toolbar.append(&sql_btn);
    toolbar.append(&discard_btn);
    toolbar.append(&commit_btn);
    toolbar.append(&banner);
    toolbar.append(&beautify_btn);
    toolbar.append(&run_btn);
    root.append(&toolbar);

    // ZONES 2–5 horizontal body
    let body = GtkBox::new(Orientation::Horizontal, 0);
    body.set_vexpand(true);

    // ZONE 2: Far-left 46px vertical DB rail
    let rail = GtkBox::new(Orientation::Vertical, 10);
    rail.add_css_class("qb-rail");
    rail.set_width_request(46);
    rail.set_margin_top(8);
    rail.append(&Label::new(Some("main")));
    body.append(&rail);

    // ZONE 3: Left Object Sidebar (Items | Queries | History)
    let sidebar = GtkBox::new(Orientation::Vertical, 6);
    sidebar.add_css_class("qb-panel");
    sidebar.set_width_request(220);
    let search = SearchEntry::new();
    search.set_placeholder_text(Some("Search for item..."));
    search.set_margin_start(8);
    search.set_margin_end(8);
    search.set_margin_top(8);
    sidebar.append(&search);

    let tables_list = ListBox::new();
    tables_list.add_css_class("qb-table-list");
    tables_list.set_vexpand(true);
    let table_names: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    sidebar.append(&tables_list);

    // ZONE 4: Center SQL Editor + Tabular Result Canvas
    let center_box = GtkBox::new(Orientation::Vertical, 0);
    center_box.add_css_class("qb-canvas");
    center_box.set_hexpand(true);
    center_box.set_vexpand(true);

    let sql_view = TextView::new();
    sql_view.add_css_class("qb-editor");
    sql_view
        .buffer()
        .set_text("SELECT id, name, role, email, status FROM users ORDER BY id;");
    sql_view.set_monospace(true);
    sql_view.set_left_margin(12);
    sql_view.set_right_margin(12);
    sql_view.set_top_margin(10);
    sql_view.set_bottom_margin(10);
    let sql_scroll = ScrolledWindow::builder()
        .child(&sql_view)
        .min_content_height(140)
        .build();

    let result_view = TextView::new();
    result_view.add_css_class("qb-results");
    result_view.set_editable(false);
    result_view.set_monospace(true);
    result_view.set_left_margin(12);
    result_view.set_right_margin(12);
    result_view.set_top_margin(10);
    result_view.set_bottom_margin(10);
    result_view.set_vexpand(true);
    let result_scroll = ScrolledWindow::builder()
        .child(&result_view)
        .vexpand(true)
        .build();

    let vertical_split = Paned::new(Orientation::Vertical);
    vertical_split.set_start_child(Some(&sql_scroll));
    vertical_split.set_end_child(Some(&result_scroll));
    vertical_split.set_position(190);
    vertical_split.set_resize_start_child(false);
    vertical_split.set_vexpand(true);
    center_box.append(&vertical_split);

    // ZONE 5: Right Inspector (Details | Assistant)
    let inspector = GtkBox::new(Orientation::Vertical, 8);
    inspector.add_css_class("qb-inspector");
    inspector.set_width_request(215);
    inspector.set_margin_start(10);
    inspector.set_margin_end(10);
    inspector.set_margin_top(10);
    let inspector_title = Label::new(Some("Details | Assistant"));
    inspector_title.set_xalign(0.0);
    let inspector_stats = Label::new(Some("Loading table stats..."));
    inspector_stats.set_xalign(0.0);
    inspector_stats.set_wrap(true);
    inspector.append(&inspector_title);
    inspector.append(&inspector_stats);

    let center_paned = Paned::new(Orientation::Horizontal);
    center_paned.set_start_child(Some(&sidebar));
    center_paned.set_end_child(Some(&center_box));
    center_paned.set_position(225);
    center_paned.set_resize_start_child(false);
    center_paned.set_shrink_start_child(false);
    center_paned.set_hexpand(true);

    body.append(&center_paned);
    body.append(&inspector);
    root.append(&body);

    // Bottom status bar matching [ Data ] Structure Index + Row
    let footer = GtkBox::new(Orientation::Horizontal, 8);
    footer.add_css_class("qb-footer");
    footer.set_margin_start(10);
    footer.set_margin_end(10);
    footer.set_margin_top(4);
    footer.set_margin_bottom(4);
    let data_mode_btn = Button::with_label("Data");
    let struct_mode_btn = Button::with_label("Structure");
    let index_mode_btn = Button::with_label("Index");
    let add_row_btn = Button::with_label("+ Row");
    let footer_status = Label::new(Some("Ready · qrybase-core"));
    footer_status.set_hexpand(true);
    footer_status.set_xalign(1.0);
    footer.append(&data_mode_btn);
    footer.append(&struct_mode_btn);
    footer.append(&index_mode_btn);
    footer.append(&add_row_btn);
    footer.append(&footer_status);
    root.append(&footer);

    // Helper: populate sidebar table list with optional filter
    let refresh_sidebar = {
        let state = Rc::clone(&state);
        let tables_list = tables_list.clone();
        let table_names = Rc::clone(&table_names);
        move |filter: &str| {
            while let Some(child) = tables_list.first_child() {
                tables_list.remove(&child);
            }
            let mut names = table_names.borrow_mut();
            names.clear();
            let filter_low = filter.to_ascii_lowercase();
            if let Some(schema) = &state.borrow().schema {
                for tbl in &schema.tables {
                    if !filter_low.is_empty()
                        && !tbl.name.to_ascii_lowercase().contains(&filter_low)
                    {
                        continue;
                    }
                    names.push(tbl.name.clone());
                    let lbl = Label::new(Some(&format!(
                        "▸ {} ({} cols)",
                        tbl.name,
                        tbl.columns.len()
                    )));
                    lbl.set_xalign(0.0);
                    tables_list.append(&lbl);
                }
            }
        }
    };

    // Helper: render active table data & stats
    let load_table_into_view = {
        let state = Rc::clone(&state);
        let result_buf = result_view.buffer();
        let banner = banner.clone();
        let inspector_stats = inspector_stats.clone();
        let footer_status = footer_status.clone();
        let commit_btn = commit_btn.clone();
        let discard_btn = discard_btn.clone();
        move |table_name: &str| {
            let mut st = state.borrow_mut();
            if st.active_table != table_name && st.ledger.pending_count() > 0 {
                st.ledger.discard_all();
                commit_btn.set_label("Commit (0)");
                commit_btn.set_sensitive(false);
                discard_btn.set_sensitive(false);
            }
            st.active_table = table_name.to_owned();
            banner.set_text(&format!(
                "LOCAL | SQLite : QryBase Linux : main : {table_name}"
            ));
            let esc = table_name.replace('"', "\"\"");
            match st
                .driver
                .execute_query(&format!("SELECT * FROM \"{esc}\" LIMIT 500;"), Some(500))
            {
                Ok(rs) => {
                    let mut out = Vec::new();
                    let _ = export_result_set(
                        &rs,
                        ExportFormat::Markdown,
                        table_name,
                        SqlDialect::Sqlite,
                        &mut out,
                    );
                    result_buf.set_text(&String::from_utf8_lossy(&out));
                    footer_status.set_text(&format!(
                        "{} rows in {} ms",
                        rs.row_count, rs.execution_time_ms
                    ));
                }
                Err(e) => {
                    result_buf.set_text(&format!("Error: {e}"));
                }
            }
            if let Some(tbl) = st
                .schema
                .as_ref()
                .and_then(|s| s.tables.iter().find(|t| t.name == table_name))
            {
                let stats_text = match &tbl.stats {
                    Some(s) => format!(
                        "table: {}\ncolumns: {}\nestimated_rows: {}\ndata_size: {} B\nindex_size: {} B\ntotal_size: {} B",
                        tbl.name,
                        tbl.columns.len(),
                        tbl.estimated_rows.unwrap_or(0),
                        s.data_size_bytes,
                        s.index_size_bytes,
                        s.total_size_bytes,
                    ),
                    None => format!("table: {}\ncolumns: {}", tbl.name, tbl.columns.len()),
                };
                inspector_stats.set_text(&stats_text);
            }
        }
    };

    refresh_sidebar("");
    load_table_into_view("users");

    // Wire live search filter
    {
        let refresh_sidebar = refresh_sidebar.clone();
        search.connect_search_changed(move |entry| {
            refresh_sidebar(&entry.text());
        });
    }

    // Wire table selection in sidebar
    {
        let table_names = Rc::clone(&table_names);
        let load_table = load_table_into_view.clone();
        tables_list.connect_row_selected(move |_, row| {
            if let Some(r) = row {
                let idx = r.index();
                if idx >= 0
                    && let Some(name) = table_names.borrow().get(idx as usize).cloned()
                {
                    load_table(&name);
                }
            }
        });
    }

    // Wire SQL button (focus editor)
    {
        let sql_view = sql_view.clone();
        sql_btn.connect_clicked(move |_| {
            sql_view.grab_focus();
        });
    }

    // Wire Beautify Ctrl+I
    {
        let buf_clone = sql_view.buffer();
        beautify_btn.connect_clicked(move |_| {
            let (start, end) = buf_clone.bounds();
            let text = buf_clone.text(&start, &end, false);
            let formatted = beautify_sql(&text, SqlDialect::Sqlite);
            buf_clone.set_text(&formatted);
        });
    }

    // Wire Run Query with Safe Mode check & multi-statement support
    {
        let state = Rc::clone(&state);
        let sql_buf = sql_view.buffer();
        let res_buf = result_view.buffer();
        let footer_status = footer_status.clone();
        let refresh_sidebar = refresh_sidebar.clone();
        let search = search.clone();
        run_btn.connect_clicked(move |_| {
            let (start, end) = sql_buf.bounds();
            let text = sql_buf.text(&start, &end, false).to_string();
            let mut st = state.borrow_mut();
            let assess = evaluate_safe_mode(&text, st.safe_mode, SqlDialect::Sqlite);
            if matches!(
                assess.safety_class,
                StatementSafetyClass::Destructive | StatementSafetyClass::MutatingWithoutWhere
            ) {
                res_buf.set_text(&format!(
                    "Safe Mode blocked unsafe query: {}\nUse WHERE clause or disable Safe Mode.",
                    assess.reason
                ));
                footer_status.set_text("Blocked by Safe Mode");
                return;
            }
            let stmts = split_statements(&text, SqlDialect::Sqlite);
            let mut last_out = String::new();
            let mut had_write = assess.safety_class != StatementSafetyClass::ReadOnly;
            for stmt in &stmts {
                match st.driver.execute_query(&stmt.text, Some(500)) {
                    Ok(rs) => {
                        if rs.columns.is_empty() {
                            had_write = true;
                            last_out =
                                format!("OK ({} row(s) affected)", rs.affected_rows.unwrap_or(0));
                        } else {
                            let mut buf = Vec::new();
                            let _ = export_result_set(
                                &rs,
                                ExportFormat::Markdown,
                                "result",
                                SqlDialect::Sqlite,
                                &mut buf,
                            );
                            last_out = String::from_utf8_lossy(&buf).into_owned();
                        }
                        footer_status.set_text(&format!(
                            "{} rows in {} ms",
                            rs.row_count, rs.execution_time_ms
                        ));
                    }
                    Err(e) => {
                        last_out = format!("SQL Error: {e}");
                        footer_status.set_text("Query failed");
                        break;
                    }
                }
            }
            if had_write {
                st.schema = st.driver.introspect_schema().ok();
            }
            let filter_text = search.text();
            drop(st);
            res_buf.set_text(&last_out);
            if had_write {
                refresh_sidebar(&filter_text);
            }
        });
    }

    // Wire Data / Structure / Index footer tabs
    {
        let state = Rc::clone(&state);
        let load_table = load_table_into_view.clone();
        data_mode_btn.connect_clicked(move |_| {
            let tbl = state.borrow().active_table.clone();
            load_table(&tbl);
        });
    }
    {
        let state = Rc::clone(&state);
        let res_buf = result_view.buffer();
        struct_mode_btn.connect_clicked(move |_| {
            let st = state.borrow();
            if let Some(tbl) = st
                .schema
                .as_ref()
                .and_then(|s| s.tables.iter().find(|t| t.name == st.active_table))
            {
                let lines: Vec<String> = tbl
                    .columns
                    .iter()
                    .map(|c| {
                        format!(
                            "{:<20} {:<14} {:<10} {}",
                            c.name,
                            c.data_type,
                            if c.nullable { "NULL" } else { "NOT NULL" },
                            if c.is_primary_key { "PK" } else { "" }
                        )
                    })
                    .collect();
                res_buf.set_text(&lines.join("\n"));
            }
        });
    }
    {
        let state = Rc::clone(&state);
        let res_buf = result_view.buffer();
        index_mode_btn.connect_clicked(move |_| {
            let st = state.borrow();
            if let Some(tbl) = st
                .schema
                .as_ref()
                .and_then(|s| s.tables.iter().find(|t| t.name == st.active_table))
            {
                if tbl.indexes.is_empty() {
                    res_buf.set_text("(no explicit secondary indexes)");
                } else {
                    let lines: Vec<String> = tbl
                        .indexes
                        .iter()
                        .map(|i| {
                            format!(
                                "{:<24} ({}) {}",
                                i.name,
                                i.columns.join(", "),
                                if i.is_unique { "UNIQUE" } else { "" }
                            )
                        })
                        .collect();
                    res_buf.set_text(&lines.join("\n"));
                }
            }
        });
    }

    // Wire + Row (stages a new row into PendingChangeLedger — never auto-commits!), Discard, and Commit
    {
        let state = Rc::clone(&state);
        let commit_btn = commit_btn.clone();
        let discard_btn = discard_btn.clone();
        let footer_status = footer_status.clone();
        add_row_btn.connect_clicked(move |_| {
            let mut st = state.borrow_mut();
            let seq = st.next_insert_id;
            st.next_insert_id += 1;
            let mut row = BTreeMap::new();
            if st.active_table == "users" {
                row.insert(
                    "id".to_owned(),
                    CellValue::Text(format!("linux-staged-{seq}")),
                );
                row.insert(
                    "name".to_owned(),
                    CellValue::Text(format!("New User {seq}")),
                );
                row.insert("role".to_owned(), CellValue::Text("member".to_owned()));
                row.insert(
                    "email".to_owned(),
                    CellValue::Text(format!("user{seq}@pixelhaven.dev")),
                );
                row.insert("status".to_owned(), CellValue::Text("pending".to_owned()));
            } else if let Some(tbl) = st
                .schema
                .as_ref()
                .and_then(|s| s.tables.iter().find(|t| t.name == st.active_table))
            {
                for col in &tbl.columns {
                    let up = col.data_type.to_ascii_uppercase();
                    let val = if up.contains("INT") {
                        CellValue::Int64(100 + seq as i64)
                    } else if up.contains("REAL") || up.contains("FLOA") || up.contains("DOUB") {
                        CellValue::Float64(seq as f64)
                    } else if col.nullable && !col.is_primary_key {
                        CellValue::Null
                    } else {
                        CellValue::Text(format!("{}-{seq}", col.name))
                    };
                    row.insert(col.name.clone(), val);
                }
            } else {
                row.insert("id".to_owned(), CellValue::Int64(100 + seq as i64));
            }
            st.ledger.stage_insert(format!("tmp-{seq}"), row);
            let n = st.ledger.pending_count();
            commit_btn.set_label(&format!("Commit ({n})"));
            commit_btn.set_sensitive(true);
            discard_btn.set_sensitive(true);
            footer_status.set_text(&format!("{n} staged change(s) — click Commit or Ctrl+S"));
        });
    }
    {
        let state = Rc::clone(&state);
        let commit_btn = commit_btn.clone();
        let discard_btn_cb = discard_btn.clone();
        let footer_status = footer_status.clone();
        discard_btn.connect_clicked(move |_| {
            state.borrow_mut().ledger.discard_all();
            commit_btn.set_label("Commit (0)");
            commit_btn.set_sensitive(false);
            discard_btn_cb.set_sensitive(false);
            footer_status.set_text("Discarded staged changes");
        });
    }
    {
        let state = Rc::clone(&state);
        let commit_btn_cb = commit_btn.clone();
        let discard_btn_cb = discard_btn.clone();
        let footer_status = footer_status.clone();
        let load_table = load_table_into_view.clone();
        commit_btn.connect_clicked(move |_| {
            let tbl = {
                let mut st = state.borrow_mut();
                if st.ledger.pending_count() == 0 {
                    return;
                }
                let tbl_name = st.active_table.clone();
                let plan = st.ledger.build_commit_plan(
                    CommitTarget {
                        connection_id: "linux-local",
                        database_name: "main",
                        schema: None,
                        table: &tbl_name,
                        dialect: SqlDialect::Sqlite,
                        safe_mode: st.safe_mode,
                    },
                    0,
                );
                match st.driver.execute_transaction(&plan.statements) {
                    Ok(affected) => {
                        st.ledger.discard_all();
                        st.schema = st.driver.introspect_schema().ok();
                        commit_btn_cb.set_label("Commit (0)");
                        commit_btn_cb.set_sensitive(false);
                        discard_btn_cb.set_sensitive(false);
                        footer_status.set_text(&format!("Committed ({affected} row(s) affected)"));
                        Some(tbl_name)
                    }
                    Err(e) => {
                        footer_status.set_text(&format!("Commit failed: {e}"));
                        None
                    }
                }
            };
            if let Some(t) = tbl {
                load_table(&t);
            }
        });
    }

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("QryBase")
        .default_width(1200)
        .default_height(740)
        .content(&root)
        .build();

    // Wire native Linux keyboard shortcuts (Ctrl+I, Ctrl+Enter, Ctrl+S, Ctrl+E)
    let key_ctrl = gtk4::EventControllerKey::new();
    {
        let beautify_btn = beautify_btn.clone();
        let run_btn = run_btn.clone();
        let commit_btn = commit_btn.clone();
        let sql_view = sql_view.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, mods| {
            if mods.contains(gtk4::gdk::ModifierType::CONTROL_MASK) {
                match key {
                    gtk4::gdk::Key::i | gtk4::gdk::Key::I => {
                        beautify_btn.emit_clicked();
                        return gtk4::glib::Propagation::Stop;
                    }
                    gtk4::gdk::Key::Return | gtk4::gdk::Key::KP_Enter => {
                        run_btn.emit_clicked();
                        return gtk4::glib::Propagation::Stop;
                    }
                    gtk4::gdk::Key::s | gtk4::gdk::Key::S => {
                        if commit_btn.is_sensitive() {
                            commit_btn.emit_clicked();
                        }
                        return gtk4::glib::Propagation::Stop;
                    }
                    gtk4::gdk::Key::e | gtk4::gdk::Key::E => {
                        sql_view.grab_focus();
                        return gtk4::glib::Propagation::Stop;
                    }
                    _ => {}
                }
            }
            gtk4::glib::Propagation::Proceed
        });
    }
    window.add_controller(key_ctrl);
    window.present();
}
