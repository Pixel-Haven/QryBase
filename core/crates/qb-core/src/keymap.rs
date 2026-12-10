use serde::{Deserialize, Serialize};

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
    pub macos: &'static str,
    pub windows_linux: &'static str,
}

/// Default 1:1 TablePlus keymap shipped out of the box across macOS, Linux, and Windows.
#[must_use]
pub const fn default_tableplus_keymap() -> &'static [KeyBinding] {
    &[
        KeyBinding {
            action: ActionId::OpenAnything,
            macos: "Cmd+P",
            windows_linux: "Ctrl+P",
        },
        KeyBinding {
            action: ActionId::OpenDatabase,
            macos: "Cmd+K",
            windows_linux: "Ctrl+K",
        },
        KeyBinding {
            action: ActionId::SwitchConnection,
            macos: "Shift+Cmd+K",
            windows_linux: "Ctrl+Shift+K",
        },
        KeyBinding {
            action: ActionId::NewSqlTab,
            macos: "Cmd+E",
            windows_linux: "Ctrl+E",
        },
        KeyBinding {
            action: ActionId::RunCurrentQuery,
            macos: "Cmd+Enter",
            windows_linux: "Ctrl+Enter",
        },
        KeyBinding {
            action: ActionId::RunAllQueries,
            macos: "Shift+Cmd+Enter",
            windows_linux: "Ctrl+Shift+Enter",
        },
        KeyBinding {
            action: ActionId::BeautifySql,
            macos: "Cmd+I",
            windows_linux: "Ctrl+I",
        },
        KeyBinding {
            action: ActionId::CommitStagedChanges,
            macos: "Cmd+S",
            windows_linux: "Ctrl+S",
        },
        KeyBinding {
            action: ActionId::DiscardStagedChanges,
            macos: "Shift+Cmd+Backspace",
            windows_linux: "Ctrl+Shift+Backspace",
        },
        KeyBinding {
            action: ActionId::ShowDataView,
            macos: "Ctrl+Cmd+[",
            windows_linux: "Ctrl+Alt+[",
        },
        KeyBinding {
            action: ActionId::ShowStructureView,
            macos: "Ctrl+Cmd+]",
            windows_linux: "Ctrl+Alt+]",
        },
        KeyBinding {
            action: ActionId::ToggleRightInspector,
            macos: "Space",
            windows_linux: "Space",
        },
        KeyBinding {
            action: ActionId::ToggleLeftSidebar,
            macos: "Cmd+0",
            windows_linux: "Ctrl+0",
        },
        KeyBinding {
            action: ActionId::DuplicateRow,
            macos: "Cmd+D",
            windows_linux: "Ctrl+D",
        },
        KeyBinding {
            action: ActionId::Refresh,
            macos: "Cmd+R",
            windows_linux: "Ctrl+R",
        },
        KeyBinding {
            action: ActionId::CancelQuery,
            macos: "Cmd+.",
            windows_linux: "Ctrl+.",
        },
        KeyBinding {
            action: ActionId::TruncateTable,
            macos: "Alt+Backspace",
            windows_linux: "Alt+Backspace",
        },
        KeyBinding {
            action: ActionId::DeleteTable,
            macos: "Cmd+Backspace",
            windows_linux: "Ctrl+Backspace",
        },
    ]
}
