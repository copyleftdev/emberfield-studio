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

/// One line of the palette: a command, a collection of this database to open, or the document
/// at a path that was typed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    Command(Command, Icon, &'static str),
    Collection(String),
    Document(String),
}

/// The most collections listed under the commands. A bound on the list's length; typing narrows.
const MAX_COLLECTIONS: usize = 50;

/// The document path in `typed`, if it is one: `collection/document`, an even number of parts.
fn document_path(typed: &str) -> Option<String> {
    let path = typed.trim().trim_matches('/');
    let parts: Vec<&str> = path.split('/').collect();
    (parts.len() >= 2 && parts.len().is_multiple_of(2) && parts.iter().all(|p| !p.is_empty()))
        .then(|| path.to_owned())
}

/// What the palette lists for the text typed: the document at that path, the commands that
/// match, then the collections that match.
fn entries(app: App, typed: &str) -> Vec<Entry> {
    let needle = typed.trim().to_lowercase();
    let mut found: Vec<Entry> = document_path(typed)
        .map(Entry::Document)
        .into_iter()
        .collect();
    found.extend(
        COMMANDS
            .into_iter()
            .filter(|(_, _, label)| label.to_lowercase().contains(&needle))
            .map(|(command, glyph, label)| Entry::Command(command, glyph, label)),
    );
    app.collections.with(|collections| {
        found.extend(
            collections
                .iter()
                .filter(|name| name.to_lowercase().contains(&needle))
                .take(MAX_COLLECTIONS)
                .cloned()
                .map(Entry::Collection),
        );
    });
    found
}

fn choose(app: App, entry: Entry) {
    match entry {
        Entry::Command(command, _, _) => perform(app, command),
        Entry::Collection(name) => {
            bridge::close_dialog(PALETTE);
            app.go(Region::Explorer);
            app.open_collection(name);
        }
        Entry::Document(path) => {
            bridge::close_dialog(PALETTE);
            app.open_editor(path);
        }
    }
}

fn entry_view(entry: &Entry) -> impl IntoView + use<> {
    match entry {
        Entry::Command(_, glyph, label) => view! { {icon(*glyph)} {*label} }.into_any(),
        Entry::Collection(name) => view! {
            {icon(Icon::Tree)} "Open collection " <b class="mono">{ef_core::display::name_shown(name)}</b>
        }
        .into_any(),
        Entry::Document(path) => view! {
            {icon(Icon::Link)} "Open document " <b class="mono">"/" {ef_core::display::name_shown(path)}</b>
        }
        .into_any(),
    }
}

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
        Command::Disconnect => bridge::open_dialog(crate::shell::DISCONNECT),
    }
}

/// The commands, narrowed by what is typed; arrows choose and Enter runs.
#[component]
pub(crate) fn Palette() -> impl IntoView {
    let app = expect_context::<App>();
    let typed = RwSignal::new(String::new());
    let at = RwSignal::new(0_usize);
    let matches = move || typed.with(|typed| entries(app, typed));
    let on_key = move |ev: leptos::ev::KeyboardEvent| {
        let found = matches();
        let Some(last) = found.len().checked_sub(1) else {
            return;
        };
        match ev.key().as_str() {
            "ArrowDown" => at.update(|i| *i = (*i + 1).min(last)),
            "ArrowUp" => at.update(|i| *i = i.saturating_sub(1)),
            "Enter" => {
                if let Some(entry) = found.get(at.get_untracked().min(last)) {
                    typed.set(String::new());
                    choose(app, entry.clone());
                }
            }
            _ => return,
        }
        ev.prevent_default();
    };
    view! {
        <dialog id=PALETTE aria-label="Command palette"
            on:close=move |_| {
                typed.set(String::new());
                at.set(0);
            }>
            <div class="pal-in">
                {icon(Icon::Search)}
                <label for="palette-input" class="sr-only">"Search commands and collections"</label>
                <input id="palette-input" placeholder="A command, a collection, or a document path" autocomplete="off"
                    role="combobox" aria-controls="palette-list" aria-expanded="true"
                    prop:value=move || typed.get()
                    on:input=move |ev| {
                        typed.set(event_target_value(&ev));
                        at.set(0);
                    }
                    on:keydown=on_key />
                <kbd>"Esc"</kbd>
            </div>
            <ul id="palette-list" class="pal-list" role="listbox" aria-label="Commands and collections">
                {move || matches().into_iter().enumerate().map(|(index, entry)| {
                    let shown = entry_view(&entry);
                    view! {
                        <li role="option" aria-selected=move || if at.get() == index { "true" } else { "false" }
                            on:click=move |_| {
                                typed.set(String::new());
                                choose(app, entry.clone());
                            }>
                            {shown}
                        </li>
                    }
                }).collect_view()}
                <Show when=move || matches().is_empty()>
                    <li class="note" role="presentation">"Nothing matches. A document opens by its path: collection/document."</li>
                </Show>
            </ul>
        </dialog>
    }
}

/// The shortcuts that are not the user's to change: they belong to the control in focus.
pub(crate) const FIXED_KEYS: [(&str, &str); 6] = [
    (
        "↑ ↓ Home End",
        "Move through rows, collections and palette entries",
    ),
    (
        "Enter",
        "Show the row in the inspector; choose the palette entry",
    ),
    ("Space", "Tick or clear the row"),
    ("Shift + header click", "Add a field to the sort"),
    ("Enter", "In a value box: apply; Shift Enter adds a line"),
    ("Esc", "Close a dialog"),
];

/// Every shortcut the app listens for, as it is set now.
pub(crate) fn key_rows(keys: ef_api::Keys) -> Vec<(String, &'static str)> {
    ef_api::Command::ALL
        .iter()
        .map(|command| (crate::keys::label(keys.of(*command)), command.what()))
        .chain(
            FIXED_KEYS
                .iter()
                .map(|(keys, what)| ((*keys).to_owned(), *what)),
        )
        .collect()
}

/// What the keys do.
#[component]
pub(crate) fn Shortcuts() -> impl IntoView {
    let app = expect_context::<App>();
    view! {
        <dialog id=SHORTCUTS aria-labelledby="shortcuts-title">
            <div class="dlg-body">
                <h2 id="shortcuts-title">"Keyboard shortcuts"</h2>
                <table>
                    <tbody>
                        {move || key_rows(app.keys()).into_iter().map(|(keys, what)| view! {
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
