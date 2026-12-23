//! The command palette and the list of keyboard shortcuts, after the design reference.

use crate::bridge;
use crate::icons::{Icon, icon};
use crate::model::{App, Region};
use leptos::prelude::*;

const PALETTE: &str = "palette";
const SHORTCUTS: &str = "shortcuts";

/// Open the palette with the search field focused.
pub(crate) fn open() {
    bridge::open_dialog(PALETTE);
    bridge::focus_element("palette-input");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Explorer,
    Query,
    Settings,
    Activity,
    Saved,
    Indexes,
    Run,
    RefreshCollections,
    Theme,
    Inspector,
    Shortcuts,
    UndoDelete,
    Disconnect,
}

const COMMANDS: [(Command, Icon, &str); 13] = [
    (Command::Explorer, Icon::Tree, "Go to Explorer"),
    (Command::Query, Icon::Code, "Go to Query Studio"),
    (Command::Settings, Icon::Settings, "Go to Settings"),
    (Command::Activity, Icon::History, "Go to Activity"),
    (Command::Saved, Icon::Bookmark, "Go to Saved queries"),
    (Command::Indexes, Icon::Lock, "Go to Indexes"),
    (Command::Run, Icon::Play, "Run query"),
    (
        Command::RefreshCollections,
        Icon::Refresh,
        "Refresh collections",
    ),
    (Command::Theme, Icon::Sun, "Switch theme"),
    (
        Command::Inspector,
        Icon::PanelRight,
        "Show or hide the inspector",
    ),
    (Command::Shortcuts, Icon::Command, "Keyboard shortcuts"),
    (
        Command::UndoDelete,
        Icon::Undo,
        "Restore the last deleted document",
    ),
    (Command::Disconnect, Icon::Unplug, "Disconnect"),
];

fn perform(app: App, command: Command) {
    bridge::close_dialog(PALETTE);
    match command {
        Command::Explorer => app.go(Region::Explorer),
        Command::Query => app.go(Region::Query),
        Command::Settings => app.go(Region::Settings),
        Command::Activity => app.go(Region::Activity),
        Command::Saved => app.go(Region::Saved),
        Command::Indexes => app.go(Region::Indexes),
        Command::Run => match app.region.get_untracked() {
            Region::Explorer => app.run_explorer(),
            Region::Query => app.run_query(),
            Region::Settings
            | Region::Editor
            | Region::Activity
            | Region::Saved
            | Region::Indexes => {}
        },
        Command::RefreshCollections => app.load_collections(),
        Command::Theme => crate::shell::toggle_theme(app),
        Command::Inspector => app.inspector.update(|open| *open = !*open),
        Command::Shortcuts => bridge::open_dialog(SHORTCUTS),
        Command::UndoDelete => {
            if app.deleted.with_untracked(Option::is_some) {
                app.undo_delete();
            } else {
                app.say("Nothing deleted in this session is waiting to be restored.");
            }
        }
        Command::Disconnect => app.disconnect(),
    }
}

/// The commands, narrowed by what is typed; arrows choose and Enter runs.
#[component]
pub(crate) fn Palette() -> impl IntoView {
    let app = expect_context::<App>();
    let typed = RwSignal::new(String::new());
    let at = RwSignal::new(0_usize);
    let matches = move || {
        let needle = typed.get().trim().to_lowercase();
        COMMANDS
            .into_iter()
            .filter(|(_, _, label)| label.to_lowercase().contains(&needle))
            .collect::<Vec<_>>()
    };
    let on_key = move |ev: leptos::ev::KeyboardEvent| {
        let found = matches();
        let Some(last) = found.len().checked_sub(1) else {
            return;
        };
        match ev.key().as_str() {
            "ArrowDown" => at.update(|i| *i = (*i + 1).min(last)),
            "ArrowUp" => at.update(|i| *i = i.saturating_sub(1)),
            "Enter" => {
                if let Some((command, _, _)) = found.get(at.get_untracked().min(last)) {
                    typed.set(String::new());
                    perform(app, *command);
                }
            }
            _ => return,
        }
        ev.prevent_default();
    };
    view! {
        <dialog id=PALETTE aria-label="Command palette">
            <div class="pal-in">
                {icon(Icon::Search)}
                <label for="palette-input" class="sr-only">"Search commands"</label>
                <input id="palette-input" placeholder="Type a command" autocomplete="off"
                    role="combobox" aria-controls="palette-list" aria-expanded="true"
                    prop:value=move || typed.get()
                    on:input=move |ev| {
                        typed.set(event_target_value(&ev));
                        at.set(0);
                    }
                    on:keydown=on_key />
                <kbd>"Esc"</kbd>
            </div>
            <ul id="palette-list" class="pal-list" role="listbox" aria-label="Commands">
                {move || matches().into_iter().enumerate().map(|(index, (command, glyph, label))| view! {
                    <li role="option" aria-selected=move || if at.get() == index { "true" } else { "false" }
                        on:click=move |_| {
                            typed.set(String::new());
                            perform(app, command);
                        }>
                        {icon(glyph)} {label}
                    </li>
                }).collect_view()}
            </ul>
        </dialog>
    }
}

/// What the keys do.
#[component]
pub(crate) fn Shortcuts() -> impl IntoView {
    let rows = [
        ("⌘/Ctrl K", "Command palette"),
        ("⌘/Ctrl Enter", "Run query"),
        ("↑ ↓ Home End", "Move through rows and collections"),
        ("Enter", "Show the row in the inspector"),
        ("Space", "Tick or clear the row"),
        ("Shift + header click", "Add a field to the sort"),
        ("Esc", "Close a dialog"),
    ];
    view! {
        <dialog id=SHORTCUTS aria-labelledby="shortcuts-title">
            <div class="dlg-body">
                <h2 id="shortcuts-title">"Keyboard shortcuts"</h2>
                <table>
                    <tbody>
                        {rows.into_iter().map(|(keys, what)| view! {
                            <tr><td><kbd>{keys}</kbd></td><td>{what}</td></tr>
                        }).collect_view()}
                    </tbody>
                </table>
                <div class="dlg-actions">
                    <button class="btn" on:click=move |_| bridge::close_dialog(SHORTCUTS)>"Close"</button>
                </div>
            </div>
        </dialog>
    }
}
