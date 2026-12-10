use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// Canonical workbench actions mapped to TablePlus default muscle-memory shortcuts (`DESIGN_SYSTEM.md` §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionId {
    OpenAnything,
    OpenDatabase,
    SwitchConnection,
    NewSqlTab,
    RunCurrentQuery,
    RunAllQueries,
    BeautifySql,
    CommitStagedChanges,
    DiscardStagedChanges,
    ShowDataView,
    ShowStructureView,
    ToggleRightInspector,
    ToggleLeftSidebar,
    DuplicateRow,
    Refresh,
    CancelQuery,
    TruncateTable,
    DeleteTable,
}

/// Cross-platform keybinding descriptor consumed by native shells.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyBinding {
    pub action: ActionId,
    pub macos: Cow<'static, str>,
    pub windows_linux: Cow<'static, str>,
}

/// Default 1:1 TablePlus keymap shipped out of the box across macOS, Linux, and Windows.
#[must_use]
pub const fn default_tableplus_keymap() -> &'static [KeyBinding] {
    &[
        KeyBinding {
            action: ActionId::OpenAnything,
            macos: Cow::Borrowed("Cmd+P"),
            windows_linux: Cow::Borrowed("Ctrl+P"),
        },
        KeyBinding {
            action: ActionId::OpenDatabase,
            macos: Cow::Borrowed("Cmd+K"),
            windows_linux: Cow::Borrowed("Ctrl+K"),
        },
        KeyBinding {
            action: ActionId::SwitchConnection,
            macos: Cow::Borrowed("Shift+Cmd+K"),
            windows_linux: Cow::Borrowed("Ctrl+Shift+K"),
        },
        KeyBinding {
            action: ActionId::NewSqlTab,
            macos: Cow::Borrowed("Cmd+E"),
            windows_linux: Cow::Borrowed("Ctrl+E"),
        },
        KeyBinding {
            action: ActionId::RunCurrentQuery,
            macos: Cow::Borrowed("Cmd+Enter"),
            windows_linux: Cow::Borrowed("Ctrl+Enter"),
        },
        KeyBinding {
            action: ActionId::RunAllQueries,
            macos: Cow::Borrowed("Shift+Cmd+Enter"),
            windows_linux: Cow::Borrowed("Ctrl+Shift+Enter"),
        },
        KeyBinding {
            action: ActionId::BeautifySql,
            macos: Cow::Borrowed("Cmd+I"),
            windows_linux: Cow::Borrowed("Ctrl+I"),
        },
        KeyBinding {
            action: ActionId::CommitStagedChanges,
            macos: Cow::Borrowed("Cmd+S"),
            windows_linux: Cow::Borrowed("Ctrl+S"),
        },
        KeyBinding {
            action: ActionId::DiscardStagedChanges,
            macos: Cow::Borrowed("Shift+Cmd+Backspace"),
            windows_linux: Cow::Borrowed("Ctrl+Shift+Backspace"),
        },
        KeyBinding {
            action: ActionId::ShowDataView,
            macos: Cow::Borrowed("Ctrl+Cmd+["),
            windows_linux: Cow::Borrowed("Ctrl+Alt+["),
        },
        KeyBinding {
            action: ActionId::ShowStructureView,
            macos: Cow::Borrowed("Ctrl+Cmd+]"),
            windows_linux: Cow::Borrowed("Ctrl+Alt+]"),
        },
        KeyBinding {
            action: ActionId::ToggleRightInspector,
            macos: Cow::Borrowed("Space"),
            windows_linux: Cow::Borrowed("Space"),
        },
        KeyBinding {
            action: ActionId::ToggleLeftSidebar,
            macos: Cow::Borrowed("Cmd+0"),
            windows_linux: Cow::Borrowed("Ctrl+0"),
        },
        KeyBinding {
            action: ActionId::DuplicateRow,
            macos: Cow::Borrowed("Cmd+D"),
            windows_linux: Cow::Borrowed("Ctrl+D"),
        },
        KeyBinding {
            action: ActionId::Refresh,
            macos: Cow::Borrowed("Cmd+R"),
            windows_linux: Cow::Borrowed("Ctrl+R"),
        },
        KeyBinding {
            action: ActionId::CancelQuery,
            macos: Cow::Borrowed("Cmd+."),
            windows_linux: Cow::Borrowed("Ctrl+."),
        },
        KeyBinding {
            action: ActionId::TruncateTable,
            macos: Cow::Borrowed("Alt+Backspace"),
            windows_linux: Cow::Borrowed("Alt+Backspace"),
        },
        KeyBinding {
            action: ActionId::DeleteTable,
            macos: Cow::Borrowed("Cmd+Backspace"),
            windows_linux: Cow::Borrowed("Ctrl+Backspace"),
        },
    ]
}
