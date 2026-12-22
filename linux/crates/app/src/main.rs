//! QryBase Native Linux Client (GTK 4 + libadwaita) directly linked to `qrybase-core`.
//!
//! Preserves the exact 5-zone TablePlus spatial layout and pure-neutral charcoal aesthetic
//! (`docs/DESIGN_SYSTEM.md`), with zero Electron/WebView overhead.

use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, Button, CssProvider, Entry, Label, ListBox, Orientation, Paned,
    PropagationPhase, ScrolledWindow, SearchEntry, Spinner, TextView,
};
use libadwaita as adw;
use libadwaita::prelude::{AdwDialogExt, AlertDialogExt};
use qb_cloud_api::{CloudClient, ServerOrigin};
use qb_core::{CellValue, SafeModeLevel, SchemaInfo};
use qb_driver_sqlite::SqliteDriver;
use qb_export::{ExportFormat, export_result_set};
use qb_session::{CommitTarget, PendingChangeLedger};
use qb_sql::{
    SafeModeAction, SqlDialect, StatementSafetyClass, beautify_sql, evaluate_safe_mode,
    split_statements,
};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

const APP_ID: &str = "dev.qrybase.QryBase";
const THEME_CSS: &str = include_str!("theme.css");

#[derive(Clone)]
struct SidebarItem {
    name: String,
    is_view: bool,
}

struct LinuxWorkbenchState {
    driver: SqliteDriver,
    ledger: PendingChangeLedger,
    ledger_rev: u64,
    schema: Option<SchemaInfo>,
    active_table: String,
    active_is_view: bool,
    safe_mode: SafeModeLevel,
    next_insert_id: u64,
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn matches_integer_type(data_type: &str) -> bool {
    data_type
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| {
            matches!(
                tok.to_ascii_uppercase().as_str(),
                "INT"
                    | "INTEGER"
                    | "BIGINT"
                    | "SMALLINT"
                    | "TINYINT"
                    | "MEDIUMINT"
                    | "INT2"
                    | "INT4"
                    | "INT8"
                    | "SERIAL"
                    | "BIGSERIAL"
                    | "SMALLSERIAL"
            )
        })
}

fn matches_float_type(data_type: &str) -> bool {
    data_type
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| {
            matches!(
                tok.to_ascii_uppercase().as_str(),
                "REAL" | "FLOAT" | "FLOAT4" | "FLOAT8" | "DOUBLE" | "NUMERIC" | "DECIMAL"
            )
        })
}

fn main() -> gtk4::glib::ExitCode {
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gtk4::gio::ApplicationFlags::HANDLES_OPEN)
        .build();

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

    let open_dialogs: Rc<Cell<u32>> = Rc::new(Cell::new(0));

    {
        let open_dialogs = Rc::clone(&open_dialogs);
        app.connect_activate(move |app| {
            if let Some(win) = app.active_window() {
                win.present();
            } else {
                build_workspace_window(app, Rc::clone(&open_dialogs));
            }
        });
    }

    {
        let open_dialogs = Rc::clone(&open_dialogs);
        app.connect_open(move |app, files, _hint| {
            if app.windows().is_empty() {
                build_workspace_window(app, Rc::clone(&open_dialogs));
            }
            let uris: Vec<String> = files
                .iter()
                .map(|f| f.uri().to_string())
                .filter(|u| {
                    let low = u.to_ascii_lowercase();
                    low.starts_with("qrybase://") || low.starts_with("dev.qrybase:/")
                })
                .collect();
            if let Some(win) = app.active_window() {
                win.present();
                if !uris.is_empty() {
                    let body = format!(
                        "Received deep link (never auto-executes SQL):\n\n{}",
                        uris.join("\n")
                    );
                    let dialog = adw::AlertDialog::new(Some("QryBase Deep Link"), Some(&body));
                    dialog.add_response("ok", "Dismiss");
                    dialog.set_default_response(Some("ok"));
                    dialog.set_close_response("ok");
                    let open_dialogs_c = Rc::clone(&open_dialogs);
                    open_dialogs.set(open_dialogs.get().saturating_add(1));
                    dialog.connect_response(None, move |_, _| {
                        open_dialogs_c.set(open_dialogs_c.get().saturating_sub(1));
                    });
                    dialog.present(Some(&win));
                }
            }
        });
    }

    app.run()
}

fn build_workspace_window(app: &adw::Application, open_dialogs: Rc<Cell<u32>>) {
    let Ok(mut driver) = SqliteDriver::open_in_memory() else {
        return;
    };
    let _ = driver.execute_transaction(&[
        "CREATE TABLE users (id TEXT PRIMARY KEY, name TEXT NOT NULL, role TEXT NOT NULL, email TEXT NOT NULL, status TEXT NOT NULL)".to_owned(),
        "CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id TEXT, status TEXT, total_cents INTEGER)".to_owned(),
        "CREATE VIEW active_users AS SELECT id, name, role, email FROM users WHERE status = 'active'".to_owned(),
        "INSERT INTO users VALUES ('019ae6e1-d1af', 'Maya Lin', 'owner', 'maya@pixelhaven.dev', 'active')".to_owned(),
        "INSERT INTO users VALUES ('019ae6e2-8b3c', 'Liam Vance', 'admin', 'liam@pixelhaven.dev', 'active')".to_owned(),
        "INSERT INTO orders VALUES (1, '019ae6e1-d1af', 'paid', 184200)".to_owned(),
    ]);
    let initial_schema = driver.introspect_schema().ok();

    let state = Rc::new(RefCell::new(LinuxWorkbenchState {
        driver,
        ledger: PendingChangeLedger::new(),
        ledger_rev: 0,
        schema: initial_schema,
        active_table: "users".to_owned(),
        active_is_view: false,
        safe_mode: SafeModeLevel::Alert,
        next_insert_id: 1,
    }));

    let root = GtkBox::new(Orientation::Vertical, 0);

    // ZONE 1: Single-row 42px Unified Pill Toolbar + Left-Aligned Rounded Environment Banner
    let toolbar = GtkBox::new(Orientation::Horizontal, 8);
    toolbar.add_css_class("qb-toolbar");

    // Pill 1: Sidebar Toggle + Safe Mode Shield
    let pill_left = GtkBox::new(Orientation::Horizontal, 2);
    pill_left.add_css_class("qb-pill");
    let sidebar_toggle_btn = Button::with_label("◧");
    sidebar_toggle_btn.set_tooltip_text(Some("Toggle Left Sidebar"));
    let shield_btn = Button::with_label("🛡");
    shield_btn.add_css_class("qb-accent-local");
    shield_btn.set_tooltip_text(Some("Safe Mode: ALERT"));
    pill_left.append(&sidebar_toggle_btn);
    pill_left.append(&shield_btn);

    // Pill 2: Staged Actions (Discard / Commit)
    let pill_stage = GtkBox::new(Orientation::Horizontal, 2);
    pill_stage.add_css_class("qb-pill");
    let discard_btn = Button::with_label("Discard");
    let commit_btn = Button::with_label("Commit (0)");
    commit_btn.add_css_class("qb-accent-local");
    discard_btn.set_sensitive(false);
    commit_btn.set_sensitive(false);
    pill_stage.append(&discard_btn);
    pill_stage.append(&commit_btn);

    // Pill 3: SQL Tab Trigger
    let pill_sql = GtkBox::new(Orientation::Horizontal, 2);
    pill_sql.add_css_class("qb-pill");
    let sql_btn = Button::with_label("SQL");
    sql_btn.set_tooltip_text(Some("Focus SQL Query Tab (Ctrl+E)"));
    pill_sql.append(&sql_btn);

    let banner = Label::new(Some("LOCAL  |  SQLite : QryBase Linux : main : users"));
    banner.add_css_class("qb-env-banner-local");
    banner.set_xalign(0.0);
    banner.set_hexpand(true);

    // Pill 4: Org/Team Vaults Sync + Right Inspector Toggle
    let pill_right = GtkBox::new(Orientation::Horizontal, 2);
    pill_right.add_css_class("qb-pill");
    let vaults_btn = Button::with_label("Vaults");
    vaults_btn.set_tooltip_text(Some("Personal, Organization & Team E2EE Sync Vaults"));
    let inspector_toggle_btn = Button::with_label("◨");
    inspector_toggle_btn.set_tooltip_text(Some("Toggle Right Inspector"));
    pill_right.append(&vaults_btn);
    pill_right.append(&inspector_toggle_btn);

    toolbar.append(&pill_left);
    toolbar.append(&pill_stage);
    toolbar.append(&pill_sql);
    toolbar.append(&banner);
    toolbar.append(&pill_right);
    root.append(&toolbar);

    // ZONES 2–4 horizontal body (matching macOS, Windows & Web 3-column layout)
    let body = GtkBox::new(Orientation::Horizontal, 0);
    body.set_vexpand(true);

    // Left Object Sidebar (Items | Queries | History)
    let sidebar = GtkBox::new(Orientation::Vertical, 4);
    sidebar.add_css_class("qb-panel");
    sidebar.set_width_request(218);

    let side_tabs = GtkBox::new(Orientation::Horizontal, 4);
    side_tabs.set_margin_top(8);
    side_tabs.set_margin_start(8);
    side_tabs.set_margin_end(8);
    let side_items_lbl = Label::new(Some("Items"));
    side_items_lbl.add_css_class("qb-seg-tab");
    side_items_lbl.add_css_class("qb-seg-tab-active");
    let side_queries_lbl = Label::new(Some("Queries"));
    side_queries_lbl.add_css_class("qb-seg-tab");
    let side_history_lbl = Label::new(Some("History"));
    side_history_lbl.add_css_class("qb-seg-tab");
    side_tabs.append(&side_items_lbl);
    side_tabs.append(&side_queries_lbl);
    side_tabs.append(&side_history_lbl);
    sidebar.append(&side_tabs);

    let search = SearchEntry::new();
    search.set_placeholder_text(Some("Search for item..."));
    search.set_margin_start(8);
    search.set_margin_end(8);
    search.set_margin_top(4);
    sidebar.append(&search);

    let tables_hdr = Label::new(Some("▾ Tables"));
    tables_hdr.add_css_class("qb-section-lbl");
    tables_hdr.set_xalign(0.0);
    sidebar.append(&tables_hdr);

    let tables_list = ListBox::new();
    tables_list.add_css_class("qb-table-list");
    let tables_scroll = ScrolledWindow::builder()
        .child(&tables_list)
        .vexpand(true)
        .build();
    let sidebar_items: Rc<RefCell<Vec<SidebarItem>>> = Rc::new(RefCell::new(Vec::new()));
    let rebuilding_sidebar = Rc::new(Cell::new(false));
    sidebar.append(&tables_scroll);

    let sidebar_footer = GtkBox::new(Orientation::Horizontal, 6);
    sidebar_footer.add_css_class("qb-sidebar-footer");
    let sidebar_plus = Button::with_label("+");
    sidebar_plus.add_css_class("qb-btn-neutral");
    sidebar_plus.set_tooltip_text(Some("Focus SQL Query Tab (Ctrl+E)"));
    let sidebar_count_lbl = Label::new(Some("2 tables"));
    sidebar_count_lbl.set_hexpand(true);
    sidebar_count_lbl.set_xalign(1.0);
    sidebar_footer.append(&sidebar_plus);
    sidebar_footer.append(&sidebar_count_lbl);
    sidebar.append(&sidebar_footer);

    // Pinned Bottom Team/Org/Vault Switcher + Always-Displayed User / Sign In / Sign Up Card
    let sidebar_account_wrap = GtkBox::new(Orientation::Vertical, 6);
    sidebar_account_wrap.add_css_class("qb-sidebar-account-wrap");

    let sidebar_vault_btn = Button::with_label("● Personal Vault  ▾");
    sidebar_vault_btn.add_css_class("qb-sidebar-vault-btn");
    sidebar_vault_btn.set_tooltip_text(Some("Switch Personal, Organization or Team E2EE Vault"));
    sidebar_account_wrap.append(&sidebar_vault_btn);

    let sidebar_user_card = GtkBox::new(Orientation::Vertical, 7);
    sidebar_user_card.add_css_class("qb-sidebar-user-card");

    let sidebar_user_row = GtkBox::new(Orientation::Horizontal, 8);
    let sidebar_user_avatar = Label::new(Some("QB"));
    sidebar_user_avatar.add_css_class("qb-sidebar-avatar");
    let sidebar_user_meta = GtkBox::new(Orientation::Vertical, 1);
    sidebar_user_meta.set_hexpand(true);
    let sidebar_user_title = Label::new(Some("Not signed in"));
    sidebar_user_title.add_css_class("qb-sidebar-user-title");
    sidebar_user_title.set_xalign(0.0);
    sidebar_user_title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    let sidebar_user_sub = Label::new(Some("E2EE Cloud Sync · Sign in"));
    sidebar_user_sub.add_css_class("qb-sidebar-user-sub");
    sidebar_user_sub.set_xalign(0.0);
    sidebar_user_sub.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    sidebar_user_meta.append(&sidebar_user_title);
    sidebar_user_meta.append(&sidebar_user_sub);
    sidebar_user_row.append(&sidebar_user_avatar);
    sidebar_user_row.append(&sidebar_user_meta);

    let sidebar_user_btn = Button::new();
    sidebar_user_btn.add_css_class("qb-sidebar-user-btn");
    sidebar_user_btn.set_child(Some(&sidebar_user_row));
    sidebar_user_card.append(&sidebar_user_btn);

    let sidebar_auth_row = GtkBox::new(Orientation::Horizontal, 6);
    sidebar_auth_row.set_homogeneous(true);
    let sidebar_signin_btn = Button::with_label("Sign In");
    sidebar_signin_btn.add_css_class("qb-btn-primary");
    let sidebar_signup_btn = Button::with_label("Sign Up");
    sidebar_signup_btn.add_css_class("qb-btn-neutral");
    sidebar_auth_row.append(&sidebar_signin_btn);
    sidebar_auth_row.append(&sidebar_signup_btn);
    sidebar_user_card.append(&sidebar_auth_row);

    sidebar_account_wrap.append(&sidebar_user_card);
    sidebar.append(&sidebar_account_wrap);

    // Center Canvas: Rounded Pill Tab Bar + SQL Editor (with Line Gutter & Action Bar) + Results
    let center_box = GtkBox::new(Orientation::Vertical, 0);
    center_box.add_css_class("qb-canvas");
    center_box.set_hexpand(true);
    center_box.set_vexpand(true);

    // Unified 34px Rounded Pill Tab Bar matching macOS, Windows & Website
    let tabbar = GtkBox::new(Orientation::Horizontal, 6);
    tabbar.add_css_class("qb-tabbar");
    let sql_tab_btn = Button::with_label(">_ SQL Query");
    sql_tab_btn.add_css_class("qb-tab");
    sql_tab_btn.add_css_class("qb-tab-active");
    let table_tab_btn = Button::with_label("⊞ users");
    table_tab_btn.add_css_class("qb-tab");
    tabbar.append(&sql_tab_btn);
    tabbar.append(&table_tab_btn);
    center_box.append(&tabbar);

    // Subtle Violet Inline AI Hint Strip (collapsible via ✦ AI button)
    let ai_bar = GtkBox::new(Orientation::Horizontal, 8);
    ai_bar.add_css_class("qb-ai-bar");
    let ai_bar_lbl = Label::new(Some(
        "✦ AI Assistant — Use QryBase CLI/MCP or press Beautify / Run Current (Safe Mode active)",
    ));
    ai_bar_lbl.set_xalign(0.0);
    ai_bar_lbl.set_hexpand(true);
    ai_bar.append(&ai_bar_lbl);
    ai_bar.set_visible(false);
    center_box.append(&ai_bar);

    // SQL Editor with live-synced Line Number Gutter
    let sql_editor_row = GtkBox::new(Orientation::Horizontal, 0);
    let sql_gutter = Label::new(Some("1"));
    sql_gutter.add_css_class("qb-sql-gutter");
    sql_gutter.set_yalign(0.0);
    sql_gutter.set_xalign(1.0);
    sql_gutter.set_width_request(34);

    let sql_view = TextView::new();
    sql_view.add_css_class("qb-editor");
    sql_view
        .buffer()
        .set_text("SELECT id, name, role, email, status FROM users ORDER BY id;");
    sql_view.set_monospace(true);
    sql_view.set_hexpand(true);
    sql_view.set_left_margin(10);
    sql_view.set_right_margin(12);
    sql_view.set_top_margin(10);
    sql_view.set_bottom_margin(10);
    sql_editor_row.append(&sql_gutter);
    sql_editor_row.append(&sql_view);

    let sql_scroll = ScrolledWindow::builder()
        .child(&sql_editor_row)
        .min_content_height(130)
        .vexpand(true)
        .build();

    // Middle SQL Action Bar matching Website & macOS (status | ✦ AI | Beautify | Emerald Run Current)
    let sql_action_bar = GtkBox::new(Orientation::Horizontal, 6);
    sql_action_bar.add_css_class("qb-sql-bar");
    let sql_status_lbl = Label::new(Some("Limit 500 · Safe Mode: ALERT"));
    sql_status_lbl.set_xalign(0.0);
    sql_status_lbl.set_hexpand(true);
    let ai_toggle_btn = Button::with_label("✦ AI");
    ai_toggle_btn.add_css_class("qb-btn-ai");
    let beautify_btn = Button::with_label("Beautify Ctrl+I");
    beautify_btn.add_css_class("qb-btn-neutral");
    let run_btn = Button::with_label("Run Current Ctrl+Enter");
    run_btn.add_css_class("qb-btn-primary");
    sql_action_bar.append(&sql_status_lbl);
    sql_action_bar.append(&ai_toggle_btn);
    sql_action_bar.append(&beautify_btn);
    sql_action_bar.append(&run_btn);

    let sql_top_pane = GtkBox::new(Orientation::Vertical, 0);
    sql_top_pane.append(&sql_scroll);
    sql_top_pane.append(&sql_action_bar);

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
    vertical_split.set_start_child(Some(&sql_top_pane));
    vertical_split.set_end_child(Some(&result_scroll));
    vertical_split.set_position(210);
    vertical_split.set_resize_start_child(false);
    vertical_split.set_vexpand(true);
    center_box.append(&vertical_split);

    // Right Inspector (Details | Assistant pill header + crisp bordered mono field boxes)
    let inspector = GtkBox::new(Orientation::Vertical, 6);
    inspector.add_css_class("qb-inspector");
    inspector.set_width_request(214);
    let insp_tabs = GtkBox::new(Orientation::Horizontal, 4);
    let insp_details_lbl = Label::new(Some("Details"));
    insp_details_lbl.add_css_class("qb-seg-tab");
    insp_details_lbl.add_css_class("qb-seg-tab-active");
    let insp_assistant_lbl = Label::new(Some("Assistant"));
    insp_assistant_lbl.add_css_class("qb-seg-tab");
    insp_tabs.append(&insp_details_lbl);
    insp_tabs.append(&insp_assistant_lbl);
    inspector.append(&insp_tabs);

    let insp_tbl_lbl = Label::new(Some("table"));
    insp_tbl_lbl.add_css_class("qb-field-label");
    insp_tbl_lbl.set_xalign(0.0);
    let insp_tbl_val = Label::new(Some("users"));
    insp_tbl_val.add_css_class("qb-field-val");
    insp_tbl_val.set_xalign(0.0);

    let insp_eng_lbl = Label::new(Some("engine"));
    insp_eng_lbl.add_css_class("qb-field-label");
    insp_eng_lbl.set_xalign(0.0);
    let insp_eng_val = Label::new(Some("SQLite (qrybase-core)"));
    insp_eng_val.add_css_class("qb-field-val");
    insp_eng_val.set_xalign(0.0);

    let insp_stats_lbl = Label::new(Some("metadata"));
    insp_stats_lbl.add_css_class("qb-field-label");
    insp_stats_lbl.set_xalign(0.0);
    let inspector_stats = Label::new(Some("Loading table stats..."));
    inspector_stats.add_css_class("qb-field-val");
    inspector_stats.set_xalign(0.0);
    inspector_stats.set_wrap(true);

    inspector.append(&insp_tbl_lbl);
    inspector.append(&insp_tbl_val);
    inspector.append(&insp_eng_lbl);
    inspector.append(&insp_eng_val);
    inspector.append(&insp_stats_lbl);
    inspector.append(&inspector_stats);

    let center_paned = Paned::new(Orientation::Horizontal);
    center_paned.set_start_child(Some(&sidebar));
    center_paned.set_end_child(Some(&center_box));
    center_paned.set_position(220);
    center_paned.set_resize_start_child(false);
    center_paned.set_shrink_start_child(false);
    center_paned.set_hexpand(true);

    body.append(&center_paned);
    body.append(&inspector);
    root.append(&body);

    // Bottom status bar matching [ Data ] Structure Index + Row
    let footer = GtkBox::new(Orientation::Horizontal, 6);
    footer.add_css_class("qb-footer");
    let data_mode_btn = Button::with_label("Data");
    data_mode_btn.add_css_class("qb-mode-active");
    let struct_mode_btn = Button::with_label("Structure");
    let index_mode_btn = Button::with_label("Index");
    let add_row_btn = Button::with_label("+ Row");
    let update_spinner = Spinner::new();
    update_spinner.set_visible(false);
    let update_btn = Button::with_label("Check Updates");
    update_btn.set_tooltip_text(Some("Check your QryBase server for updates"));
    let footer_status = Label::new(Some("Ready · qrybase-core"));
    footer_status.set_hexpand(true);
    footer_status.set_xalign(1.0);
    footer.append(&data_mode_btn);
    footer.append(&struct_mode_btn);
    footer.append(&index_mode_btn);
    footer.append(&add_row_btn);
    footer.append(&update_spinner);
    footer.append(&update_btn);
    footer.append(&footer_status);
    root.append(&footer);

    // Wire sidebar/inspector collapse toggles, live SQL line-number gutter, AI bar toggle, and pill tabs
    {
        let sidebar = sidebar.clone();
        sidebar_toggle_btn.connect_clicked(move |_| {
            sidebar.set_visible(!sidebar.is_visible());
        });
    }
    {
        let inspector = inspector.clone();
        inspector_toggle_btn.connect_clicked(move |_| {
            inspector.set_visible(!inspector.is_visible());
        });
    }
    {
        let ai_bar = ai_bar.clone();
        ai_toggle_btn.connect_clicked(move |_| {
            ai_bar.set_visible(!ai_bar.is_visible());
        });
    }
    {
        let sql_gutter = sql_gutter.clone();
        let sync_gutter = move |buf: &gtk4::TextBuffer| {
            let lines = buf.line_count().max(1);
            let nums: String = (1..=lines)
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join("\n");
            sql_gutter.set_text(&nums);
        };
        let buf = sql_view.buffer();
        sync_gutter(&buf);
        buf.connect_changed(move |b| sync_gutter(b));
    }
    {
        let sql_tab_btn_c = sql_tab_btn.clone();
        let table_tab_btn_c = table_tab_btn.clone();
        let sql_top_pane_c = sql_top_pane.clone();
        sql_tab_btn.connect_clicked(move |_| {
            sql_tab_btn_c.add_css_class("qb-tab-active");
            table_tab_btn_c.remove_css_class("qb-tab-active");
            sql_top_pane_c.set_visible(true);
        });
    }
    {
        let sql_tab_btn_c = sql_tab_btn.clone();
        let table_tab_btn_c = table_tab_btn.clone();
        let sql_top_pane_c = sql_top_pane.clone();
        table_tab_btn.connect_clicked(move |_| {
            table_tab_btn_c.add_css_class("qb-tab-active");
            sql_tab_btn_c.remove_css_class("qb-tab-active");
            sql_top_pane_c.set_visible(false);
        });
    }

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("QryBase")
        .default_width(1200)
        .default_height(740)
        .content(&root)
        .build();
    let window_weak = window.downgrade();

    // Helper: update right-side inspector for active table or view
    let update_inspector = {
        let state = Rc::clone(&state);
        let inspector_stats = inspector_stats.clone();
        let insp_tbl_val = insp_tbl_val.clone();
        let sidebar_count_lbl = sidebar_count_lbl.clone();
        move || {
            let st = state.borrow();
            let active = st.active_table.as_str();
            insp_tbl_val.set_text(if active.is_empty() { "(none)" } else { active });
            if let Some(schema) = st.schema.as_ref() {
                sidebar_count_lbl.set_text(&format!("{} tables", schema.tables.len()));
                if let Some(tbl) = schema.tables.iter().find(|t| t.name == active) {
                    let stats_text = match &tbl.stats {
                        Some(s) => format!(
                            "columns: {}\nrows: {}\nsize: {} B",
                            tbl.columns.len(),
                            tbl.estimated_rows.unwrap_or(0),
                            s.total_size_bytes,
                        ),
                        None => format!("columns: {}", tbl.columns.len()),
                    };
                    inspector_stats.set_text(&stats_text);
                    return;
                }
                if let Some(view) = schema.views.iter().find(|v| v.name == active) {
                    let def = view.definition.as_deref().unwrap_or("(read-only view)");
                    inspector_stats.set_text(&format!("view: {}\n{def}", view.name));
                    return;
                }
            }
            inspector_stats.set_text("No object selected");
        }
    };

    // Helper: populate sidebar tables + views with re-entrancy guard (weak list ref prevents GObject cycles)
    let refresh_sidebar = {
        let state = Rc::clone(&state);
        let tables_list_weak = tables_list.downgrade();
        let sidebar_items = Rc::clone(&sidebar_items);
        let rebuilding_sidebar = Rc::clone(&rebuilding_sidebar);
        move |filter: &str| {
            let Some(tables_list) = tables_list_weak.upgrade() else {
                return;
            };
            rebuilding_sidebar.set(true);
            while let Some(child) = tables_list.first_child() {
                tables_list.remove(&child);
            }
            let mut items = sidebar_items.borrow_mut();
            items.clear();
            let filter_low = filter.to_ascii_lowercase();
            let active_name = state.borrow().active_table.clone();
            let mut active_idx: Option<i32> = None;
            if let Some(schema) = &state.borrow().schema {
                for tbl in &schema.tables {
                    if !filter_low.is_empty()
                        && !tbl.name.to_ascii_lowercase().contains(&filter_low)
                    {
                        continue;
                    }
                    if tbl.name == active_name {
                        active_idx = i32::try_from(items.len()).ok();
                    }
                    items.push(SidebarItem {
                        name: tbl.name.clone(),
                        is_view: false,
                    });
                    let lbl = Label::new(Some(&format!(
                        "▸ {} ({} cols)",
                        tbl.name,
                        tbl.columns.len()
                    )));
                    lbl.set_xalign(0.0);
                    tables_list.append(&lbl);
                }
                for view in &schema.views {
                    if !filter_low.is_empty()
                        && !view.name.to_ascii_lowercase().contains(&filter_low)
                    {
                        continue;
                    }
                    if view.name == active_name {
                        active_idx = i32::try_from(items.len()).ok();
                    }
                    items.push(SidebarItem {
                        name: view.name.clone(),
                        is_view: true,
                    });
                    let lbl = Label::new(Some(&format!("◇ {} (view)", view.name)));
                    lbl.set_xalign(0.0);
                    tables_list.append(&lbl);
                }
            }
            drop(items);
            if let Some(idx) = active_idx
                && let Some(row) = tables_list.row_at_index(idx)
            {
                tables_list.select_row(Some(&row));
            }
            rebuilding_sidebar.set(false);
        }
    };

    // Helper: render active table/view data & stats (with optional status override)
    let load_table_into_view = {
        let state = Rc::clone(&state);
        let result_buf = result_view.buffer();
        let banner = banner.clone();
        let table_tab_btn = table_tab_btn.clone();
        let footer_status = footer_status.clone();
        let add_row_btn_weak = add_row_btn.downgrade();
        let update_inspector = update_inspector.clone();
        move |table_name: &str, is_view: bool, status_override: Option<String>| {
            {
                let mut st = state.borrow_mut();
                st.active_table = table_name.to_owned();
                st.active_is_view = is_view;
                if let Some(btn) = add_row_btn_weak.upgrade() {
                    btn.set_sensitive(!is_view && !table_name.is_empty());
                }
                banner.set_text(&format!(
                    "LOCAL  |  SQLite : QryBase Linux : main : {table_name}"
                ));
                table_tab_btn.set_label(&format!(
                    "⊞ {}",
                    if table_name.is_empty() {
                        "table"
                    } else {
                        table_name
                    }
                ));
                if table_name.is_empty() {
                    result_buf.set_text("(no table or view selected)");
                    if let Some(msg) = status_override {
                        footer_status.set_text(&msg);
                    }
                } else {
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
                            if let Some(msg) = status_override {
                                footer_status.set_text(&msg);
                            } else {
                                footer_status.set_text(&format!(
                                    "{} rows in {} ms",
                                    rs.row_count, rs.execution_time_ms
                                ));
                            }
                        }
                        Err(e) => {
                            result_buf.set_text(&format!("Error: {e}"));
                            if let Some(msg) = status_override {
                                footer_status.set_text(&msg);
                            } else {
                                footer_status.set_text("Load failed");
                            }
                        }
                    }
                }
            }
            update_inspector();
        }
    };

    refresh_sidebar("");
    load_table_into_view("users", false, None);

    // Wire live search filter
    {
        let refresh_sidebar = refresh_sidebar.clone();
        search.connect_search_changed(move |entry| {
            refresh_sidebar(&entry.text());
        });
    }

    // Wire table/view selection in sidebar with dirty-ledger prompt (weak refs avoid GObject cycles)
    {
        let state = Rc::clone(&state);
        let sidebar_items = Rc::clone(&sidebar_items);
        let rebuilding_sidebar = Rc::clone(&rebuilding_sidebar);
        let commit_btn_weak = commit_btn.downgrade();
        let discard_btn_weak = discard_btn.downgrade();
        let load_table = load_table_into_view.clone();
        let window_weak = window_weak.clone();
        let open_dialogs = Rc::clone(&open_dialogs);
        tables_list.connect_row_selected(move |list_box, row| {
            if rebuilding_sidebar.get() {
                return;
            }
            let Some(r) = row else {
                return;
            };
            let Ok(idx) = usize::try_from(r.index()) else {
                return;
            };
            let Some(item) = sidebar_items.borrow().get(idx).cloned() else {
                return;
            };

            let (same_table, pending_count, prev_table) = {
                let st = state.borrow();
                (
                    st.active_table == item.name,
                    st.ledger.pending_count(),
                    st.active_table.clone(),
                )
            };
            if same_table {
                return;
            }
            if pending_count == 0 {
                load_table(&item.name, item.is_view, None);
                return;
            }

            let Some(win) = window_weak.upgrade() else {
                return;
            };
            let dialog = adw::AlertDialog::new(
                Some("Discard Staged Changes?"),
                Some(&format!(
                    "You have {pending_count} uncommitted change(s) staged on `{prev_table}`.\nDiscard them and switch to `{}`?",
                    item.name
                )),
            );
            dialog.add_response("cancel", "Cancel");
            dialog.add_response("discard", "Discard & Switch");
            dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");

            let state_c = Rc::clone(&state);
            let commit_weak = commit_btn_weak.clone();
            let discard_weak = discard_btn_weak.clone();
            let load_c = load_table.clone();
            let rebuilding_c = Rc::clone(&rebuilding_sidebar);
            let items_c = Rc::clone(&sidebar_items);
            let list_weak = list_box.downgrade();
            let open_dialogs_c = Rc::clone(&open_dialogs);
            open_dialogs.set(open_dialogs.get().saturating_add(1));
            dialog.connect_response(None, move |_, resp| {
                open_dialogs_c.set(open_dialogs_c.get().saturating_sub(1));
                if resp == "discard" {
                    {
                        let mut st = state_c.borrow_mut();
                        st.ledger.discard_all();
                        st.ledger_rev = st.ledger_rev.wrapping_add(1);
                    }
                    if let Some(cb) = commit_weak.upgrade() {
                        cb.set_label("Commit (0)");
                        cb.set_sensitive(false);
                    }
                    if let Some(db) = discard_weak.upgrade() {
                        db.set_sensitive(false);
                    }
                    load_c(&item.name, item.is_view, None);
                } else if let Some(list_c) = list_weak.upgrade() {
                    rebuilding_c.set(true);
                    if let Some(prev_idx) = items_c
                        .borrow()
                        .iter()
                        .position(|i| i.name == prev_table)
                        .and_then(|i| i32::try_from(i).ok())
                        && let Some(prev_row) = list_c.row_at_index(prev_idx)
                    {
                        list_c.select_row(Some(&prev_row));
                    } else {
                        list_c.unselect_all();
                    }
                    rebuilding_c.set(false);
                }
            });
            dialog.present(Some(&win));
        });
    }

    // Wire SQL button (switch to SQL Query tab and focus editor)
    {
        let sql_view = sql_view.clone();
        let sql_tab_btn_c = sql_tab_btn.clone();
        let table_tab_btn_c = table_tab_btn.clone();
        let sql_top_pane_c = sql_top_pane.clone();
        sql_btn.connect_clicked(move |_| {
            sql_tab_btn_c.add_css_class("qb-tab-active");
            table_tab_btn_c.remove_css_class("qb-tab-active");
            sql_top_pane_c.set_visible(true);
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

    // Helper: execute approved SQL batch and reconcile schema/sidebar/inspector
    let execute_sql_batch = {
        let state = Rc::clone(&state);
        let res_buf = result_view.buffer();
        let footer_status = footer_status.clone();
        let refresh_sidebar = refresh_sidebar.clone();
        let update_inspector = update_inspector.clone();
        let banner = banner.clone();
        let add_row_btn_weak = add_row_btn.downgrade();
        let commit_btn_weak = commit_btn.downgrade();
        let discard_btn_weak = discard_btn.downgrade();
        let search = search.clone();
        move |text: String, initial_had_write: bool| {
            let stmts = split_statements(&text, SqlDialect::Sqlite);
            let mut last_out = String::new();
            let mut had_write = initial_had_write;
            {
                let mut st = state.borrow_mut();
                for stmt in &stmts {
                    match st.driver.execute_query(&stmt.text, Some(500)) {
                        Ok(rs) => {
                            if rs.columns.is_empty() {
                                had_write = true;
                                last_out = format!(
                                    "OK ({} row(s) affected)",
                                    rs.affected_rows.unwrap_or(0)
                                );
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
                    enum ActiveObjectUpdate {
                        Dropped {
                            fallback_name: String,
                            fallback_is_view: bool,
                        },
                        KindChanged {
                            now_is_view: bool,
                        },
                    }
                    let update = st.schema.as_ref().and_then(|schema| {
                        let exists_as_table =
                            schema.tables.iter().any(|t| t.name == st.active_table);
                        let exists_as_view = schema.views.iter().any(|v| v.name == st.active_table);
                        if !exists_as_table && !exists_as_view {
                            if let Some(first_t) = schema.tables.first() {
                                Some(ActiveObjectUpdate::Dropped {
                                    fallback_name: first_t.name.clone(),
                                    fallback_is_view: false,
                                })
                            } else if let Some(first_v) = schema.views.first() {
                                Some(ActiveObjectUpdate::Dropped {
                                    fallback_name: first_v.name.clone(),
                                    fallback_is_view: true,
                                })
                            } else {
                                Some(ActiveObjectUpdate::Dropped {
                                    fallback_name: String::new(),
                                    fallback_is_view: false,
                                })
                            }
                        } else {
                            let now_is_view = exists_as_view && !exists_as_table;
                            if now_is_view != st.active_is_view {
                                Some(ActiveObjectUpdate::KindChanged { now_is_view })
                            } else {
                                None
                            }
                        }
                    });
                    match update {
                        Some(ActiveObjectUpdate::Dropped {
                            fallback_name,
                            fallback_is_view,
                        }) => {
                            // Discard any staged ledger edits belonging to the dropped table/view.
                            st.ledger.discard_all();
                            st.ledger_rev = st.ledger_rev.wrapping_add(1);
                            if let Some(cb) = commit_btn_weak.upgrade() {
                                cb.set_label("Commit (0)");
                                cb.set_sensitive(false);
                            }
                            if let Some(db) = discard_btn_weak.upgrade() {
                                db.set_sensitive(false);
                            }
                            st.active_table = fallback_name;
                            st.active_is_view = fallback_is_view;
                            banner.set_text(&format!(
                                "LOCAL | SQLite : QryBase Linux : main : {}",
                                if st.active_table.is_empty() {
                                    "(none)"
                                } else {
                                    &st.active_table
                                }
                            ));
                            if let Some(ab) = add_row_btn_weak.upgrade() {
                                ab.set_sensitive(!st.active_is_view && !st.active_table.is_empty());
                            }
                        }
                        Some(ActiveObjectUpdate::KindChanged { now_is_view }) => {
                            st.active_is_view = now_is_view;
                            if now_is_view {
                                st.ledger.discard_all();
                                st.ledger_rev = st.ledger_rev.wrapping_add(1);
                                if let Some(cb) = commit_btn_weak.upgrade() {
                                    cb.set_label("Commit (0)");
                                    cb.set_sensitive(false);
                                }
                                if let Some(db) = discard_btn_weak.upgrade() {
                                    db.set_sensitive(false);
                                }
                            }
                            if let Some(ab) = add_row_btn_weak.upgrade() {
                                ab.set_sensitive(!st.active_is_view && !st.active_table.is_empty());
                            }
                        }
                        None => {}
                    }
                }
            }
            res_buf.set_text(&last_out);
            if had_write {
                let filter_text = search.text();
                refresh_sidebar(&filter_text);
                update_inspector();
            }
        }
    };

    // Wire Run Query with full Safe Mode AlertDialog confirmation gating
    {
        let state = Rc::clone(&state);
        let sql_buf = sql_view.buffer();
        let footer_status = footer_status.clone();
        let execute_sql_batch = execute_sql_batch.clone();
        let window_weak = window_weak.clone();
        let open_dialogs = Rc::clone(&open_dialogs);
        run_btn.connect_clicked(move |_| {
            let (start, end) = sql_buf.bounds();
            let text = sql_buf.text(&start, &end, false).to_string();
            let safe_mode = state.borrow().safe_mode;
            let assess = evaluate_safe_mode(&text, safe_mode, SqlDialect::Sqlite);
            let had_write = assess.safety_class != StatementSafetyClass::ReadOnly;

            if assess.action == SafeModeAction::Allow {
                execute_sql_batch(text, had_write);
                return;
            }

            let Some(win) = window_weak.upgrade() else {
                footer_status.set_text("Blocked by Safe Mode");
                return;
            };
            let preview: String = text.chars().take(400).collect();
            let dialog = adw::AlertDialog::new(
                Some("Safe Mode Confirmation Required"),
                Some(&format!("{}\n\nSQL:\n{preview}", assess.reason)),
            );
            dialog.add_response("cancel", "Cancel");
            dialog.add_response("confirm", "Execute Anyway");
            dialog.set_response_appearance("confirm", adw::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");

            let exec_c = execute_sql_batch.clone();
            let status_c = footer_status.clone();
            let open_dialogs_c = Rc::clone(&open_dialogs);
            open_dialogs.set(open_dialogs.get().saturating_add(1));
            dialog.connect_response(None, move |_, resp| {
                open_dialogs_c.set(open_dialogs_c.get().saturating_sub(1));
                if resp == "confirm" {
                    exec_c(text.clone(), had_write);
                } else {
                    status_c.set_text("Cancelled by Safe Mode");
                }
            });
            dialog.present(Some(&win));
        });
    }

    // Wire Data / Structure / Index footer tabs with active pill state
    {
        let state = Rc::clone(&state);
        let load_table = load_table_into_view.clone();
        let d_btn = data_mode_btn.clone();
        let s_btn = struct_mode_btn.clone();
        let i_btn = index_mode_btn.clone();
        data_mode_btn.connect_clicked(move |_| {
            d_btn.add_css_class("qb-mode-active");
            s_btn.remove_css_class("qb-mode-active");
            i_btn.remove_css_class("qb-mode-active");
            let (tbl, is_view) = {
                let st = state.borrow();
                (st.active_table.clone(), st.active_is_view)
            };
            load_table(&tbl, is_view, None);
        });
    }
    {
        let state = Rc::clone(&state);
        let res_buf = result_view.buffer();
        let d_btn = data_mode_btn.clone();
        let s_btn = struct_mode_btn.clone();
        let i_btn = index_mode_btn.clone();
        struct_mode_btn.connect_clicked(move |_| {
            d_btn.remove_css_class("qb-mode-active");
            s_btn.add_css_class("qb-mode-active");
            i_btn.remove_css_class("qb-mode-active");
            let st = state.borrow();
            if let Some(schema) = st.schema.as_ref() {
                if let Some(tbl) = schema.tables.iter().find(|t| t.name == st.active_table) {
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
                } else if let Some(view) = schema.views.iter().find(|v| v.name == st.active_table) {
                    res_buf.set_text(
                        view.definition
                            .as_deref()
                            .unwrap_or("(view definition unavailable)"),
                    );
                }
            }
        });
    }
    {
        let state = Rc::clone(&state);
        let res_buf = result_view.buffer();
        let d_btn = data_mode_btn.clone();
        let s_btn = struct_mode_btn.clone();
        let i_btn = index_mode_btn.clone();
        index_mode_btn.connect_clicked(move |_| {
            d_btn.remove_css_class("qb-mode-active");
            s_btn.remove_css_class("qb-mode-active");
            i_btn.add_css_class("qb-mode-active");
            let st = state.borrow();
            if st.active_is_view {
                res_buf.set_text("(views do not have table indexes)");
                return;
            }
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

    {
        let sql_view = sql_view.clone();
        let sql_tab_btn = sql_tab_btn.clone();
        sidebar_plus.connect_clicked(move |_| {
            sql_tab_btn.emit_clicked();
            sql_view.grab_focus();
        });
    }

    // Wire + Row (schema-driven, nullable-first, disabled on views — never auto-commits!)
    {
        let state = Rc::clone(&state);
        let commit_btn_weak = commit_btn.downgrade();
        let discard_btn_weak = discard_btn.downgrade();
        let footer_status = footer_status.clone();
        add_row_btn.connect_clicked(move |_| {
            let mut st = state.borrow_mut();
            if st.active_is_view || st.active_table.is_empty() {
                footer_status.set_text("Cannot insert rows into a read-only view");
                return;
            }
            let seq = st.next_insert_id;
            st.next_insert_id += 1;
            let mut row = BTreeMap::new();
            if let Some(tbl) = st
                .schema
                .as_ref()
                .and_then(|s| s.tables.iter().find(|t| t.name == st.active_table))
            {
                for col in &tbl.columns {
                    // Never supply values for SQLite GENERATED ALWAYS columns.
                    if col
                        .extra
                        .as_deref()
                        .is_some_and(|e| e.to_ascii_uppercase().starts_with("GENERATED"))
                    {
                        continue;
                    }
                    let val = if col.nullable && !col.is_primary_key {
                        CellValue::Null
                    } else if matches_integer_type(&col.data_type) {
                        CellValue::Int64(100 + i64::try_from(seq).unwrap_or(0))
                    } else if matches_float_type(&col.data_type) {
                        CellValue::Float64(seq as f64)
                    } else if col.name.eq_ignore_ascii_case("email") {
                        CellValue::Text(format!("user{seq}@pixelhaven.dev"))
                    } else if col.is_primary_key {
                        CellValue::Text(format!("linux-staged-{seq}"))
                    } else {
                        CellValue::Text(format!("{}-{seq}", col.name))
                    };
                    row.insert(col.name.clone(), val);
                }
            } else {
                row.insert(
                    "id".to_owned(),
                    CellValue::Int64(100 + i64::try_from(seq).unwrap_or(0)),
                );
            }
            st.ledger.stage_insert(format!("tmp-{seq}"), row);
            st.ledger_rev = st.ledger_rev.wrapping_add(1);
            let n = st.ledger.pending_count();
            if let Some(cb) = commit_btn_weak.upgrade() {
                cb.set_label(&format!("Commit ({n})"));
                cb.set_sensitive(true);
            }
            if let Some(db) = discard_btn_weak.upgrade() {
                db.set_sensitive(true);
            }
            footer_status.set_text(&format!("{n} staged change(s) — click Commit or Ctrl+S"));
        });
    }
    {
        let state = Rc::clone(&state);
        let commit_btn_weak = commit_btn.downgrade();
        let footer_status = footer_status.clone();
        discard_btn.connect_clicked(move |btn| {
            {
                let mut st = state.borrow_mut();
                st.ledger.discard_all();
                st.ledger_rev = st.ledger_rev.wrapping_add(1);
            }
            if let Some(cb) = commit_btn_weak.upgrade() {
                cb.set_label("Commit (0)");
                cb.set_sensitive(false);
            }
            btn.set_sensitive(false);
            footer_status.set_text("Discarded staged changes");
        });
    }

    // Helper: execute staged commit statements atomically and verify ledger revision did not change
    let execute_commit = {
        let state = Rc::clone(&state);
        let commit_btn_weak = commit_btn.downgrade();
        let discard_btn_weak = discard_btn.downgrade();
        let footer_status = footer_status.clone();
        let load_table = load_table_into_view.clone();
        let refresh_sidebar = refresh_sidebar.clone();
        let search_weak = search.downgrade();
        move |tbl_name: String, expected_rev: u64, statements: Vec<String>| {
            let result = {
                let mut st = state.borrow_mut();
                if st.ledger_rev != expected_rev || st.active_table != tbl_name || st.active_is_view
                {
                    Err("staged changes changed before confirmation; review and retry".to_owned())
                } else {
                    match st.driver.execute_transaction(&statements) {
                        Ok(affected) => {
                            st.ledger.discard_all();
                            st.ledger_rev = st.ledger_rev.wrapping_add(1);
                            st.schema = st.driver.introspect_schema().ok();
                            if let Some(cb) = commit_btn_weak.upgrade() {
                                cb.set_label("Commit (0)");
                                cb.set_sensitive(false);
                            }
                            if let Some(db) = discard_btn_weak.upgrade() {
                                db.set_sensitive(false);
                            }
                            Ok(affected)
                        }
                        Err(e) => Err(e.to_string()),
                    }
                }
            };
            match result {
                Ok(affected) => {
                    let msg = format!("Committed cleanly ({affected} row(s) affected)");
                    let filter_text = search_weak
                        .upgrade()
                        .map(|s| s.text().to_string())
                        .unwrap_or_default();
                    refresh_sidebar(&filter_text);
                    load_table(&tbl_name, false, Some(msg));
                }
                Err(err) => {
                    footer_status.set_text(&format!("Commit failed: {err}"));
                }
            }
        }
    };

    // Wire Commit with real Unix timestamp and Safe Mode AlertDialog confirmation
    {
        let state = Rc::clone(&state);
        let footer_status = footer_status.clone();
        let execute_commit = execute_commit.clone();
        let window_weak = window_weak.clone();
        let open_dialogs = Rc::clone(&open_dialogs);
        commit_btn.connect_clicked(move |_| {
            let plan_data = {
                let st = state.borrow();
                if st.ledger.pending_count() == 0 || st.active_is_view || st.active_table.is_empty()
                {
                    return;
                }
                let tbl_name = st.active_table.clone();
                let rev = st.ledger_rev;
                let plan = st.ledger.build_commit_plan(
                    CommitTarget {
                        connection_id: "linux-local",
                        database_name: "main",
                        schema: None,
                        table: &tbl_name,
                        dialect: SqlDialect::Sqlite,
                        safe_mode: st.safe_mode,
                    },
                    now_unix_secs(),
                );
                (tbl_name, rev, plan)
            };

            let (tbl_name, rev, plan) = plan_data;
            if plan.strictest_safe_mode.action == SafeModeAction::Allow {
                execute_commit(tbl_name, rev, plan.statements);
                return;
            }

            let Some(win) = window_weak.upgrade() else {
                footer_status.set_text("Commit blocked by Safe Mode");
                return;
            };
            let preview_sql = plan.statements.join("\n");
            let truncated: String = preview_sql.chars().take(600).collect();
            let dialog = adw::AlertDialog::new(
                Some("Confirm Staged Commit"),
                Some(&format!(
                    "{}\n\nSQL ({} statement(s)):\n{truncated}",
                    plan.strictest_safe_mode.reason,
                    plan.statements.len()
                )),
            );
            dialog.add_response("cancel", "Cancel");
            dialog.add_response("confirm", "Commit Changes");
            dialog.set_response_appearance("confirm", adw::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");

            let exec_c = execute_commit.clone();
            let status_c = footer_status.clone();
            let open_dialogs_c = Rc::clone(&open_dialogs);
            let statements = plan.statements;
            open_dialogs.set(open_dialogs.get().saturating_add(1));
            dialog.connect_response(None, move |_, resp| {
                open_dialogs_c.set(open_dialogs_c.get().saturating_sub(1));
                if resp == "confirm" {
                    exec_c(tbl_name.clone(), rev, statements.clone());
                } else {
                    status_c.set_text("Commit cancelled");
                }
            });
            dialog.present(Some(&win));
        });
    }

    // Wire Org & Team E2EE Sync Vaults modal (non-blocking background tokio worker -> qb-cloud-api)
    // Load persisted non-secret metadata and 0600 session token synchronously before building UI so
    // already-signed-in users never see the logged-out prompt flash.
    let (init_origin, init_summary, init_token) = load_linux_cloud_state();
    let saved_origin = Rc::new(RefCell::new(
        std::env::var("QRYBASE_CLOUD_ORIGIN")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or(init_origin),
    ));
    let saved_token: Rc<RefCell<String>> = Rc::new(RefCell::new(init_token));
    let saved_summary: Rc<RefCell<String>> = Rc::new(RefCell::new(init_summary));
    let saved_orgs: Rc<RefCell<Vec<(String, String, String)>>> = Rc::new(RefCell::new(Vec::new()));
    let saved_teams: Rc<RefCell<Vec<(String, String)>>> = Rc::new(RefCell::new(Vec::new()));
    let active_vault_scope: Rc<RefCell<String>> = Rc::new(RefCell::new("all".to_owned()));
    let active_vault_label: Rc<RefCell<String>> =
        Rc::new(RefCell::new("Personal Vault".to_owned()));
    let refresh_sidebar_account: Rc<dyn Fn()> = {
        let saved_origin = Rc::clone(&saved_origin);
        let saved_token = Rc::clone(&saved_token);
        let saved_summary = Rc::clone(&saved_summary);
        let saved_orgs = Rc::clone(&saved_orgs);
        let saved_teams = Rc::clone(&saved_teams);
        let active_vault_label = Rc::clone(&active_vault_label);
        let sidebar_vault_btn = sidebar_vault_btn.clone();
        let sidebar_user_avatar = sidebar_user_avatar.clone();
        let sidebar_user_title = sidebar_user_title.clone();
        let sidebar_user_sub = sidebar_user_sub.clone();
        let sidebar_auth_row = sidebar_auth_row.clone();
        Rc::new(move || {
            let tok = saved_token.borrow();
            let sum = saved_summary.borrow();
            let orig = saved_origin.borrow();
            let orgs_ref = saved_orgs.borrow();
            let teams_ref = saved_teams.borrow();
            let signed_in = !tok.trim().is_empty() || sum.starts_with("Signed in as ");
            if signed_in {
                let email = sum
                    .lines()
                    .next()
                    .and_then(|l| l.strip_prefix("Signed in as "))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Cloud Account");
                let initials: String = email
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .take(2)
                    .collect::<String>()
                    .to_ascii_uppercase();
                sidebar_user_avatar.set_text(if initials.is_empty() { "QB" } else { &initials });
                sidebar_user_title.set_text(email);
                let host = orig
                    .trim_start_matches("https://")
                    .trim_start_matches("http://");
                sidebar_user_sub.set_text(&format!(
                    "{} org · {} team · {host}",
                    orgs_ref.len(),
                    teams_ref.len()
                ));
                let active_lbl = active_vault_label.borrow();
                sidebar_vault_btn.set_label(&format!("● {}  ▾", active_lbl.as_str()));
                sidebar_auth_row.set_visible(false);
            } else {
                sidebar_user_avatar.set_text("QB");
                sidebar_user_title.set_text("Not signed in");
                sidebar_user_sub.set_text("E2EE Cloud Sync · Sign in");
                sidebar_vault_btn.set_label("● Personal Vault  ▾");
                sidebar_auth_row.set_visible(true);
            }
        })
    };
    refresh_sidebar_account();

    // Background auto-refresh of organizations, teams, and sync scopes whenever a saved token exists
    let trigger_bg_org_refresh: Rc<dyn Fn()> = {
        let saved_origin = Rc::clone(&saved_origin);
        let saved_token = Rc::clone(&saved_token);
        let saved_summary = Rc::clone(&saved_summary);
        let saved_orgs = Rc::clone(&saved_orgs);
        let saved_teams = Rc::clone(&saved_teams);
        let refresh_sidebar_account = Rc::clone(&refresh_sidebar_account);
        let footer_status_bg = footer_status.clone();
        Rc::new(move || {
            let origin_str = saved_origin.borrow().trim().to_owned();
            let token_str = saved_token.borrow().trim().to_owned();
            if token_str.is_empty() {
                return;
            }
            let (tx, rx) = std::sync::mpsc::channel::<
                Result<(String, Vec<(String, String, String)>, Vec<(String, String)>), String>,
            >();
            std::thread::spawn(move || {
                let res = (|| -> Result<_, String> {
                    let parsed = ServerOrigin::parse(&origin_str).map_err(|e| e.to_string())?;
                    let client = CloudClient::new(parsed).map_err(|e| e.to_string())?;
                    let rt = tokio::runtime::Runtime::new()
                        .map_err(|e| format!("async runtime error: {e}"))?;
                    rt.block_on(async {
                        let me = client
                            .get_me(&token_str)
                            .await
                            .map_err(|e| e.to_string())?;
                        let orgs = client
                            .list_organizations(&token_str)
                            .await
                            .map(|r| r.organizations)
                            .unwrap_or_default();
                        let teams = client
                            .list_teams(&token_str)
                            .await
                            .map(|r| r.teams)
                            .unwrap_or_default();
                        let invites = client
                            .list_incoming_invitations(&token_str)
                            .await
                            .map(|r| r.invitations)
                            .unwrap_or_default();
                        let scopes = client
                            .list_sync_scopes(&token_str, None)
                            .await
                            .ok()
                            .flatten()
                            .map(|(s, _)| s.scopes)
                            .unwrap_or_default();
                        let org_rows: Vec<(String, String, String)> = orgs
                            .iter()
                            .map(|o| (o.organization_id.clone(), o.name.clone(), o.role.clone()))
                            .collect();
                        let team_rows: Vec<(String, String)> = teams
                            .iter()
                            .map(|t| (t.team_id.clone(), t.name.clone()))
                            .collect();
                        let org_names: Vec<String> = orgs
                            .iter()
                            .map(|o| format!("{} [{}]", o.name, o.role))
                            .collect();
                        let team_names: Vec<String> =
                            teams.iter().map(|t| t.name.clone()).collect();
                        let summary = format!(
                            "Signed in as {}\nScopes: {} active (Personal + Org + Team)\nOrganizations ({}): {}\nTeams ({}): {}\nPending Invitations: {}",
                            me.email,
                            scopes.len(),
                            orgs.len(),
                            if org_names.is_empty() {
                                "none".to_owned()
                            } else {
                                org_names.join(", ")
                            },
                            teams.len(),
                            if team_names.is_empty() {
                                "none".to_owned()
                            } else {
                                team_names.join(", ")
                            },
                            invites.len(),
                        );
                        Ok((summary, org_rows, team_rows))
                    })
                })();
                let _ = tx.send(res);
            });
            let saved_origin_c = Rc::clone(&saved_origin);
            let saved_token_c = Rc::clone(&saved_token);
            let saved_summary_c = Rc::clone(&saved_summary);
            let saved_orgs_c = Rc::clone(&saved_orgs);
            let saved_teams_c = Rc::clone(&saved_teams);
            let refresh_sb = Rc::clone(&refresh_sidebar_account);
            let footer_c = footer_status_bg.clone();
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(100), move || match rx
                .try_recv()
            {
                Ok(Ok((summary, org_rows, team_rows))) => {
                    *saved_summary_c.borrow_mut() = summary.clone();
                    *saved_orgs_c.borrow_mut() = org_rows;
                    *saved_teams_c.borrow_mut() = team_rows;
                    save_linux_cloud_state(
                        &saved_origin_c.borrow(),
                        &summary,
                        &saved_token_c.borrow(),
                    );
                    refresh_sb();
                    footer_c.set_text(&format!(
                        "Synced {} org(s), {} team(s)",
                        saved_orgs_c.borrow().len(),
                        saved_teams_c.borrow().len()
                    ));
                    gtk4::glib::ControlFlow::Break
                }
                Ok(Err(_)) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    gtk4::glib::ControlFlow::Break
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
            });
        })
    };
    {
        let bg_ref = Rc::clone(&trigger_bg_org_refresh);
        gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
            bg_ref();
        });
    }

    {
        let vaults_btn = vaults_btn.clone();
        let saved_orgs_p = Rc::clone(&saved_orgs);
        let saved_teams_p = Rc::clone(&saved_teams);
        let active_scope_p = Rc::clone(&active_vault_scope);
        let active_label_p = Rc::clone(&active_vault_label);
        let refresh_sb_p = Rc::clone(&refresh_sidebar_account);
        let bg_refresh_p = Rc::clone(&trigger_bg_org_refresh);
        sidebar_vault_btn.connect_clicked(move |anchor_btn| {
            let pop = gtk4::Popover::new();
            pop.set_parent(anchor_btn);
            pop.set_position(gtk4::PositionType::Top);
            let menu = GtkBox::new(Orientation::Vertical, 2);
            menu.set_margin_top(6);
            menu.set_margin_bottom(6);
            menu.set_margin_start(6);
            menu.set_margin_end(6);

            let mut entries: Vec<(String, String)> = vec![
                ("all".to_owned(), "All Vaults".to_owned()),
                ("personal".to_owned(), "Personal Vault".to_owned()),
            ];
            for (oid, oname, orole) in saved_orgs_p.borrow().iter() {
                entries.push((format!("org:{oid}"), format!("{oname} ({orole})")));
            }
            for (tid, tname) in saved_teams_p.borrow().iter() {
                entries.push((format!("team:{tid}"), format!("Team: {tname}")));
            }
            let current_scope = active_scope_p.borrow().clone();
            for (scope_key, display_title) in entries {
                let caption = if current_scope == scope_key {
                    format!("✓ {display_title}")
                } else {
                    display_title.clone()
                };
                let item_btn = Button::with_label(&caption);
                item_btn.add_css_class("flat");
                let pop_c = pop.clone();
                let sc_ref = Rc::clone(&active_scope_p);
                let lb_ref = Rc::clone(&active_label_p);
                let rs_ref = Rc::clone(&refresh_sb_p);
                item_btn.connect_clicked(move |_| {
                    *sc_ref.borrow_mut() = scope_key.clone();
                    *lb_ref.borrow_mut() = display_title.clone();
                    rs_ref();
                    pop_c.popdown();
                });
                menu.append(&item_btn);
            }

            let refresh_btn = Button::with_label("Refresh Orgs & Teams");
            refresh_btn.add_css_class("flat");
            {
                let pop_c = pop.clone();
                let bg_c = Rc::clone(&bg_refresh_p);
                refresh_btn.connect_clicked(move |_| {
                    pop_c.popdown();
                    bg_c();
                });
            }
            menu.append(&refresh_btn);

            let manage_btn = Button::with_label("Manage Orgs & Teams…");
            manage_btn.add_css_class("flat");
            {
                let pop_c = pop.clone();
                let vb = vaults_btn.clone();
                manage_btn.connect_clicked(move |_| {
                    pop_c.popdown();
                    vb.emit_clicked();
                });
            }
            menu.append(&manage_btn);

            pop.set_child(Some(&menu));
            pop.connect_closed(WidgetExt::unparent);
            pop.popup();
        });
    }
    {
        let vaults_btn = vaults_btn.clone();
        sidebar_user_btn.connect_clicked(move |_| vaults_btn.emit_clicked());
    }
    {
        let vaults_btn = vaults_btn.clone();
        sidebar_signin_btn.connect_clicked(move |_| vaults_btn.emit_clicked());
    }
    {
        let saved_origin = Rc::clone(&saved_origin);
        let vaults_btn = vaults_btn.clone();
        sidebar_signup_btn.connect_clicked(move |_| {
            let orig = saved_origin.borrow().clone();
            let portal_url = if orig.contains("api.qrybase.dev") {
                "https://account.qrybase.dev".to_owned()
            } else {
                orig
            };
            if std::process::Command::new("xdg-open")
                .arg(&portal_url)
                .spawn()
                .is_err()
            {
                vaults_btn.emit_clicked();
            }
        });
    }
    if !saved_summary.borrow().is_empty()
        && let Some(first_line) = saved_summary.borrow().lines().next()
    {
        footer_status.set_text(first_line);
    }
    {
        let window_c = window.clone();
        let footer_status_c = footer_status.clone();
        let open_dialogs_c = Rc::clone(&open_dialogs);
        let saved_origin = Rc::clone(&saved_origin);
        let saved_token = Rc::clone(&saved_token);
        let saved_summary = Rc::clone(&saved_summary);
        let refresh_sidebar_account = Rc::clone(&refresh_sidebar_account);
        let trigger_bg_org_refresh = Rc::clone(&trigger_bg_org_refresh);
        vaults_btn.connect_clicked(move |_| {
            let has_session = !saved_token.borrow().is_empty();
            let dialog = adw::AlertDialog::new(
                Some(if has_session {
                    "QryBase Account & Vaults"
                } else {
                    "Sign in to QryBase"
                }),
                Some("Sync encrypted database connections, saved queries, and team vaults across all your devices."),
            );
            dialog.add_response("close", "Close");
            dialog.set_default_response(Some("close"));
            dialog.set_close_response("close");

            let content = GtkBox::new(Orientation::Vertical, 10);
            content.set_width_request(400);

            if !has_session {
                let google_btn = Button::with_label("Continue with Google");
                google_btn.add_css_class("qb-btn-google");
                {
                    let saved_origin = Rc::clone(&saved_origin);
                    google_btn.connect_clicked(move |_| {
                        let origin = saved_origin.borrow().clone();
                        let url = format!(
                            "{origin}/oauth/authorize?response_type=code&client_id=qrybase-linux&redirect_uri=dev.qrybase%3A%2Foauth%2Fcallback&scope=openid+email+offline_access+app&provider=google"
                        );
                        let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
                    });
                }
                content.append(&google_btn);

                let email_btn = Button::with_label("Continue with Email or Passkey →");
                email_btn.add_css_class("qb-btn-neutral");
                {
                    let saved_origin = Rc::clone(&saved_origin);
                    email_btn.connect_clicked(move |_| {
                        let origin = saved_origin.borrow().clone();
                        let portal = if origin.contains("api.qrybase.dev") {
                            "https://account.qrybase.dev".to_owned()
                        } else {
                            origin
                        };
                        let _ = std::process::Command::new("xdg-open").arg(&portal).spawn();
                    });
                }
                content.append(&email_btn);

                let signup_btn = gtk4::LinkButton::with_label(
                    "https://account.qrybase.dev/?mode=register",
                    "New to QryBase? Create a free account",
                );
                content.append(&signup_btn);
            }

            let origin_entry = Entry::new();
            origin_entry.set_placeholder_text(Some("https://qrybase.company.internal"));
            origin_entry.set_text(&saved_origin.borrow());

            let token_entry = Entry::new();
            token_entry.set_placeholder_text(Some("Access token"));
            token_entry.set_visibility(false);
            token_entry.set_text(&saved_token.borrow());

            let name_row = GtkBox::new(Orientation::Horizontal, 6);
            let ws_name_entry = Entry::new();
            ws_name_entry.set_placeholder_text(Some("New Org / Team Name"));
            ws_name_entry.set_hexpand(true);
            let ws_slug_entry = Entry::new();
            ws_slug_entry.set_placeholder_text(Some("slug"));
            ws_slug_entry.set_width_request(130);
            name_row.append(&ws_name_entry);
            name_row.append(&ws_slug_entry);

            let btn_row = GtkBox::new(Orientation::Horizontal, 6);
            let load_btn = Button::with_label(if has_session {
                "Sync Vaults"
            } else {
                "Connect Token"
            });
            load_btn.add_css_class("qb-btn-primary");
            let create_org_btn = Button::with_label("Create Org");
            create_org_btn.add_css_class("qb-btn-neutral");
            let create_team_btn = Button::with_label("Create Team");
            create_team_btn.add_css_class("qb-btn-neutral");
            let sign_out_btn = Button::with_label("Sign Out");
            sign_out_btn.add_css_class("qb-btn-neutral");
            sign_out_btn.set_visible(has_session);
            btn_row.append(&load_btn);
            btn_row.append(&create_org_btn);
            btn_row.append(&create_team_btn);
            btn_row.append(&sign_out_btn);

            let initial_label_text = if !saved_summary.borrow().is_empty() {
                saved_summary.borrow().clone()
            } else {
                "End-to-end encrypted · Built by Pixel Haven".to_owned()
            };
            let summary_lbl = Label::new(Some(&initial_label_text));
            summary_lbl.set_wrap(true);
            summary_lbl.set_xalign(0.0);

            // Collapse self-hosted server & manual token controls cleanly when signed out
            let self_host_exp = gtk4::Expander::new(Some("Self-hosted server"));
            self_host_exp.set_child(Some(&origin_entry));

            let adv_box = GtkBox::new(Orientation::Vertical, 8);
            adv_box.append(&token_entry);
            adv_box.append(&name_row);
            adv_box.append(&btn_row);

            if has_session {
                content.append(&summary_lbl);
                content.append(&adv_box);
                content.append(&self_host_exp);
            } else {
                let token_exp = gtk4::Expander::new(Some("Sign in with an API token instead"));
                token_exp.set_child(Some(&adv_box));
                content.append(&self_host_exp);
                content.append(&token_exp);
                content.append(&summary_lbl);
            }
            dialog.set_extra_child(Some(&content));

            {
                let token_entry = token_entry.clone();
                let summary_lbl = summary_lbl.clone();
                let load_btn = load_btn.clone();
                let footer_status_c = footer_status_c.clone();
                let saved_token = Rc::clone(&saved_token);
                let saved_summary = Rc::clone(&saved_summary);
                let refresh_sidebar_account = Rc::clone(&refresh_sidebar_account);
                sign_out_btn.connect_clicked(move |btn| {
                    clear_linux_cloud_state();
                    saved_token.borrow_mut().clear();
                    saved_summary.borrow_mut().clear();
                    token_entry.set_text("");
                    load_btn.set_label("Connect & Load Vaults");
                    btn.set_visible(false);
                    summary_lbl.set_text(
                        "Signed out. Paste a token from account.qrybase.dev to reconnect.",
                    );
                    footer_status_c.set_text("Signed out of cloud sync");
                    refresh_sidebar_account();
                });
            }

            let run_cloud_action = {
                let origin_entry = origin_entry.clone();
                let token_entry = token_entry.clone();
                let summary_lbl = summary_lbl.clone();
                let load_btn = load_btn.clone();
                let sign_out_btn = sign_out_btn.clone();
                let footer_status_c = footer_status_c.clone();
                let saved_origin = Rc::clone(&saved_origin);
                let saved_token = Rc::clone(&saved_token);
                let saved_summary = Rc::clone(&saved_summary);
                let refresh_sidebar_account = Rc::clone(&refresh_sidebar_account);
                let trigger_bg_org_refresh = Rc::clone(&trigger_bg_org_refresh);
                move |action: String, name: String, slug: String| {
                    let origin_str = origin_entry.text().to_string();
                    let token_str = token_entry.text().to_string();
                    *saved_origin.borrow_mut() = origin_str.clone();
                    *saved_token.borrow_mut() = token_str.clone();
                    let origin_for_save = origin_str.clone();
                    let token_for_save = token_str.clone();
                    let is_load_action = action == "load";
                    summary_lbl.set_text("Contacting sync server…");

                    let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
                    std::thread::spawn(move || {
                        let res = (|| -> Result<String, String> {
                            let parsed =
                                ServerOrigin::parse(&origin_str).map_err(|e| e.to_string())?;
                            let client = CloudClient::new(parsed).map_err(|e| e.to_string())?;
                            let rt = tokio::runtime::Runtime::new()
                                .map_err(|e| format!("async runtime error: {e}"))?;
                            rt.block_on(async {
                                if action == "create_org" {
                                    let org = client
                                        .create_organization(&token_str, &name, &slug)
                                        .await
                                        .map_err(|e| e.to_string())?;
                                    return Ok(format!(
                                        "Created Organization '{}' ({})",
                                        org.name, org.sync_scope
                                    ));
                                }
                                if action == "create_team" {
                                    let tm = client
                                        .create_team(&token_str, &name, &slug)
                                        .await
                                        .map_err(|e| e.to_string())?;
                                    return Ok(format!(
                                        "Created Team '{}' (team:{})",
                                        tm.name, tm.team_id
                                    ));
                                }
                                let me = client
                                    .get_me(&token_str)
                                    .await
                                    .map_err(|e| e.to_string())?;
                                let orgs = client
                                    .list_organizations(&token_str)
                                    .await
                                    .map(|r| r.organizations)
                                    .unwrap_or_default();
                                let teams = client
                                    .list_teams(&token_str)
                                    .await
                                    .map(|r| r.teams)
                                    .unwrap_or_default();
                                let invites = client
                                    .list_incoming_invitations(&token_str)
                                    .await
                                    .map(|r| r.invitations)
                                    .unwrap_or_default();
                                let scopes = client
                                    .list_sync_scopes(&token_str, None)
                                    .await
                                    .ok()
                                    .flatten()
                                    .map(|(s, _)| s.scopes)
                                    .unwrap_or_default();
                                let org_names: Vec<String> = orgs
                                    .iter()
                                    .map(|o| format!("{} [{}]", o.name, o.role))
                                    .collect();
                                let team_names: Vec<String> =
                                    teams.iter().map(|t| t.name.clone()).collect();
                                Ok(format!(
                                    "Signed in as {}\nScopes: {} active (Personal + Org + Team)\nOrganizations ({}): {}\nTeams ({}): {}\nPending Invitations: {}",
                                    me.email,
                                    scopes.len(),
                                    orgs.len(),
                                    if org_names.is_empty() {
                                        "none".to_owned()
                                    } else {
                                        org_names.join(", ")
                                    },
                                    teams.len(),
                                    if team_names.is_empty() {
                                        "none".to_owned()
                                    } else {
                                        team_names.join(", ")
                                    },
                                    invites.len(),
                                ))
                            })
                        })();
                        let _ = tx.send(res);
                    });

                    let summary_lbl = summary_lbl.clone();
                    let footer_status_c = footer_status_c.clone();
                    let load_btn = load_btn.clone();
                    let sign_out_btn = sign_out_btn.clone();
                    let saved_summary = Rc::clone(&saved_summary);
                    let refresh_sidebar_account = Rc::clone(&refresh_sidebar_account);
                    let trigger_bg_org_refresh_modal = Rc::clone(&trigger_bg_org_refresh);
                    gtk4::glib::timeout_add_local(
                        std::time::Duration::from_millis(100),
                        move || match rx.try_recv() {
                            Ok(Ok(msg)) => {
                                summary_lbl.set_text(&msg);
                                if is_load_action {
                                    *saved_summary.borrow_mut() = msg.clone();
                                    save_linux_cloud_state(&origin_for_save, &msg, &token_for_save);
                                    load_btn.set_label("Refresh Vaults");
                                    sign_out_btn.set_visible(true);
                                    refresh_sidebar_account();
                                    trigger_bg_org_refresh_modal();
                                    if let Some(first) = msg.lines().next() {
                                        footer_status_c.set_text(first);
                                    }
                                } else {
                                    footer_status_c.set_text("Org & Team Sync status updated");
                                }
                                gtk4::glib::ControlFlow::Break
                            }
                            Ok(Err(err)) => {
                                summary_lbl.set_text(&format!("Error: {err}"));
                                gtk4::glib::ControlFlow::Break
                            }
                            Err(std::sync::mpsc::TryRecvError::Empty) => {
                                gtk4::glib::ControlFlow::Continue
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                gtk4::glib::ControlFlow::Break
                            }
                        },
                    );
                }
            };

            {
                let run = run_cloud_action.clone();
                load_btn.connect_clicked(move |_| {
                    run("load".to_owned(), String::new(), String::new());
                });
            }
            {
                let run = run_cloud_action.clone();
                let ws_name_entry = ws_name_entry.clone();
                let ws_slug_entry = ws_slug_entry.clone();
                create_org_btn.connect_clicked(move |_| {
                    run(
                        "create_org".to_owned(),
                        ws_name_entry.text().to_string(),
                        ws_slug_entry.text().to_string(),
                    );
                });
            }
            {
                let run = run_cloud_action.clone();
                let ws_name_entry = ws_name_entry.clone();
                let ws_slug_entry = ws_slug_entry.clone();
                create_team_btn.connect_clicked(move |_| {
                    run(
                        "create_team".to_owned(),
                        ws_name_entry.text().to_string(),
                        ws_slug_entry.text().to_string(),
                    );
                });
            }

            let open_dialogs_r = Rc::clone(&open_dialogs_c);
            open_dialogs_c.set(open_dialogs_c.get().saturating_add(1));
            dialog.connect_response(None, move |_, _| {
                open_dialogs_r.set(open_dialogs_r.get().saturating_sub(1));
            });
            dialog.present(Some(&window_c));
        });
    }

    // Wire native Linux keyboard shortcuts (blocked whenever any modal AlertDialog is open)
    let key_ctrl = gtk4::EventControllerKey::new();
    key_ctrl.set_propagation_phase(PropagationPhase::Capture);
    {
        let beautify_btn = beautify_btn.clone();
        let run_btn = run_btn.clone();
        let commit_btn = commit_btn.clone();
        let sql_view = sql_view.clone();
        let open_dialogs = Rc::clone(&open_dialogs);
        key_ctrl.connect_key_pressed(move |_, key, _, mods| {
            if open_dialogs.get() > 0 {
                return gtk4::glib::Propagation::Proceed;
            }
            let masked = mods
                & (gtk4::gdk::ModifierType::CONTROL_MASK
                    | gtk4::gdk::ModifierType::ALT_MASK
                    | gtk4::gdk::ModifierType::SUPER_MASK);
            if masked == gtk4::gdk::ModifierType::CONTROL_MASK {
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
    // Background update checker with visible "Checking for updates…" spinner indicator.
    let checking_updates = Rc::new(Cell::new(false));
    let trigger_update_check = {
        let update_spinner = update_spinner.clone();
        let update_btn = update_btn.clone();
        let footer_status = footer_status.clone();
        let checking_updates = Rc::clone(&checking_updates);
        move || {
            if checking_updates.get() {
                return;
            }
            checking_updates.set(true);
            update_spinner.set_visible(true);
            update_spinner.start();
            update_btn.set_label("Checking for updates…");
            update_btn.set_sensitive(false);
            footer_status.set_text("Checking for updates…");

            let origin = std::env::var("QRYBASE_CLOUD_ORIGIN")
                .ok()
                .map(|s| s.trim().trim_end_matches('/').to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "https://api.qrybase.dev".to_owned());
            let arch = match std::env::consts::ARCH {
                "aarch64" => "arm64",
                _ => "amd64",
            };
            let version = env!("CARGO_PKG_VERSION");
            let url = format!(
                "{origin}/v2/updates/latest?platform=linux&arch={arch}&current_version={version}&current_build=17"
            );

            let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
            std::thread::spawn(move || {
                let out = std::process::Command::new("curl")
                    .args(["-fsSL", "--max-time", "8", &url])
                    .output();
                let res = match out {
                    Ok(o) if o.status.success() => {
                        Ok(String::from_utf8_lossy(&o.stdout).into_owned())
                    }
                    Ok(o) => Err(format!(
                        "Update check failed (status {})",
                        o.status.code().unwrap_or(-1)
                    )),
                    Err(e) => Err(format!("Update check unavailable: {e}")),
                };
                let _ = tx.send(res);
            });

            let update_spinner = update_spinner.clone();
            let update_btn = update_btn.clone();
            let footer_status = footer_status.clone();
            let checking_updates = Rc::clone(&checking_updates);
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(120), move || match rx
                .try_recv()
            {
                Ok(result) => {
                    checking_updates.set(false);
                    update_spinner.stop();
                    update_spinner.set_visible(false);
                    update_btn.set_sensitive(true);
                    match result {
                        Ok(body) => {
                            let has_update = body.contains("\"update_available\":true");
                            if has_update {
                                update_btn.set_label("Update Ready");
                                footer_status.set_text(
                                    "New QryBase update available — download at qrybase.dev",
                                );
                            } else {
                                update_btn.set_label("Check Updates");
                                footer_status.set_text(&format!(
                                    "Up to date (v{})",
                                    env!("CARGO_PKG_VERSION")
                                ));
                            }
                        }
                        Err(err) => {
                            update_btn.set_label("Check Updates");
                            footer_status.set_text(&err);
                        }
                    }
                    gtk4::glib::ControlFlow::Break
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    checking_updates.set(false);
                    update_spinner.stop();
                    update_spinner.set_visible(false);
                    update_btn.set_sensitive(true);
                    update_btn.set_label("Check Updates");
                    gtk4::glib::ControlFlow::Break
                }
            });
        }
    };
    {
        let trigger = trigger_update_check.clone();
        update_btn.connect_clicked(move |_| trigger());
    }
    if std::env::var("QRYBASE_DISABLE_UPDATE_CHECK").as_deref() != Ok("1") {
        let trigger = trigger_update_check.clone();
        gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
            trigger();
        });
    }

    window.add_controller(key_ctrl);
    window.present();
}

fn linux_cloud_dir() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("qrybase"))
}

fn write_mode_0600(path: &std::path::Path, content: &str) {
    use std::io::Write;
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;

    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    opts.mode(0o600);
    if let Ok(mut file) = opts.open(path) {
        let _ = file.write_all(content.as_bytes());
    }
}

fn load_linux_cloud_state() -> (String, String, String) {
    let default_origin = "https://api.qrybase.dev".to_owned();
    let Some(dir) = linux_cloud_dir() else {
        return (default_origin, String::new(), String::new());
    };
    let origin = std::fs::read_to_string(dir.join("cloud_origin"))
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or(default_origin);
    let summary = std::fs::read_to_string(dir.join("cloud_summary"))
        .ok()
        .map(|s| s.trim().to_owned())
        .unwrap_or_default();
    let account = format!("bearer:{origin}");
    let mut token = qb_storage::load_local_secret(&dir, "cloudsync", &account)
        .ok()
        .flatten()
        .map(|z| z.as_str().trim().to_owned())
        .unwrap_or_default();
    // One-time silent migration of legacy plaintext `cloud_session` into AES-256-GCM `secrets.qbvault`.
    let legacy_path = dir.join("cloud_session");
    if legacy_path.exists() {
        if let Ok(legacy) = std::fs::read_to_string(&legacy_path) {
            let trimmed = legacy.trim();
            if token.is_empty() && !trimmed.is_empty() {
                if qb_storage::save_local_secret(&dir, "cloudsync", &account, trimmed).is_ok() {
                    token = trimmed.to_owned();
                    let _ = std::fs::remove_file(&legacy_path);
                }
            } else {
                let _ = std::fs::remove_file(&legacy_path);
            }
        }
    }
    (origin, summary, token)
}

fn save_linux_cloud_state(origin: &str, summary: &str, token: &str) {
    let Some(dir) = linux_cloud_dir() else {
        return;
    };
    let clean_origin = origin.trim().trim_end_matches('/');
    write_mode_0600(&dir.join("cloud_origin"), clean_origin);
    write_mode_0600(&dir.join("cloud_summary"), summary.trim());
    let clean_token = token.trim();
    if !clean_token.is_empty() {
        let account = format!("bearer:{clean_origin}");
        let _ = qb_storage::save_local_secret(&dir, "cloudsync", &account, clean_token);
        let _ = std::fs::remove_file(dir.join("cloud_session"));
    }
}

fn clear_linux_cloud_state() {
    let Some(dir) = linux_cloud_dir() else {
        return;
    };
    let origin = std::fs::read_to_string(dir.join("cloud_origin"))
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "https://api.qrybase.dev".to_owned());
    let _ = qb_storage::delete_local_secret(&dir, "cloudsync", &format!("bearer:{origin}"));
    let _ = std::fs::remove_file(dir.join("cloud_summary"));
    let _ = std::fs::remove_file(dir.join("cloud_session"));
}
