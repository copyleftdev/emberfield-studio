//! Activity, after the design reference: the writes this app sent in this session, newest first,
//! with the value each field had before. It is not an audit trail: it sees only what was done
//! here, and it is gone when the app closes or the connection is dropped.

use crate::icons::{Icon, icon};
use crate::model::App;
use ef_core::display::Home;
use ef_core::draft::{Compared, compare_from};
use ef_value::Fields;
use leptos::prelude::*;

/// What kind of write an entry records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Edit,
    Delete,
    Restore,
    BulkEdit,
    BulkRevert,
    BulkDelete,
    TreeDelete,
}

impl Kind {
    const fn label(self) -> &'static str {
        match self {
            Self::Edit => "Document editor",
            Self::Delete => "Delete document",
            Self::Restore => "Restore after delete",
            Self::BulkEdit => "Bulk field edit",
            Self::BulkRevert => "Bulk revert",
            Self::BulkDelete => "Bulk delete",
            Self::TreeDelete => "Delete with subcollections",
        }
    }

    const fn removes(self) -> bool {
        matches!(
            self,
            Self::Delete | Self::Restore | Self::BulkDelete | Self::TreeDelete
        )
    }
}

/// One value a write changed: where, and its typed text before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    pub at: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// One document a write touched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Touched {
    pub path: String,
    pub lines: Vec<Line>,
}

/// One write this app sent and the server applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// When the answer arrived, by this computer's clock, ISO 8601.
    pub at: String,
    pub kind: Kind,
    pub docs: Vec<Touched>,
}

/// The lines that turn `before` into `after`, for a reader in `home`.
fn lines_from(before: &Fields, after: &Fields, home: Option<Home<'_>>) -> Vec<Line> {
    compare_from(before, after, before, home)
        .into_iter()
        .map(|Compared { at, base, mine, .. }| Line {
            at,
            before: base,
            after: mine.flatten(),
        })
        .collect()
}

/// What the log keeps of a value when values are left out.
pub(crate) const NOT_KEPT: &str = "(value not kept)";

/// Cut a line's typed text down to its type: the text is the type's name, a space, the value,
/// and no type's name has a space in it.
fn type_only(text: &mut Option<String>) {
    if let Some(text) = text {
        let kind = text.split(' ').next().unwrap_or_default();
        *text = format!("{kind} {NOT_KEPT}");
    }
}

/// Whether `after` differs from `before` at all.
pub(crate) fn differ(before: &Fields, after: &Fields) -> bool {
    !lines_from(before, after, None).is_empty()
}

impl App {
    /// The lines that turn `before` into `after`. A reference into a database other than the
    /// one in use names it.
    pub(crate) fn lines(self, before: &Fields, after: &Fields) -> Vec<Line> {
        let home = crate::refs::home(self);
        let home = home
            .as_ref()
            .map(|(project, database)| Home { project, database });
        lines_from(before, after, home)
    }

    /// Record a write the server applied.
    pub(crate) fn log(self, kind: Kind, mut docs: Vec<Touched>) {
        if docs.is_empty() {
            return;
        }
        if self
            .status
            .with_untracked(|s| s.as_ref().is_some_and(|s| s.prefs.redact_log))
        {
            for line in docs.iter_mut().flat_map(|doc| doc.lines.iter_mut()) {
                type_only(&mut line.before);
                type_only(&mut line.after);
            }
        }
        let at = String::from(js_sys::Date::new_0().to_iso_string());
        self.activity
            .update(|entries| entries.insert(0, Entry { at, kind, docs }));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Show {
    All,
    Edits,
    Removals,
}

/// Whether the entry mentions `needle` (lower case): in the kind of change, a document path, a
/// field's place, or a value before or after.
fn mentions(entry: &Entry, needle: &str) -> bool {
    let has = |text: &str| text.to_lowercase().contains(needle);
    has(entry.kind.label())
        || entry.docs.iter().any(|doc| {
            has(&doc.path)
                || doc.lines.iter().any(|line| {
                    has(&line.at)
                        || line.before.as_deref().is_some_and(has)
                        || line.after.as_deref().is_some_and(has)
                })
        })
}

fn matching(app: App, show: Show, find: &str) -> Vec<Entry> {
    let find = find.trim();
    app.activity.with(|entries| {
        entries
            .iter()
            .filter(|entry| match show {
                Show::All => true,
                Show::Edits => !entry.kind.removes(),
                Show::Removals => entry.kind.removes(),
            })
            .filter(|entry| find.is_empty() || mentions(entry, &find.to_lowercase()))
            .cloned()
            .collect()
    })
}

fn side(text: Option<String>, absent: &'static str) -> impl IntoView {
    match text {
        Some(text) => view! { <span class="mono">{text}</span> }.into_any(),
        None => view! { <span class="c-missing">{absent}</span> }.into_any(),
    }
}

fn entry_view(app: App, entry: Entry) -> impl IntoView {
    let count = entry.docs.len();
    let headline = match entry.docs.first() {
        Some(only) if count == 1 => format!("/{}", only.path),
        _ => format!("{count} documents"),
    };
    let values: usize = entry.docs.iter().map(|d| d.lines.len()).sum();
    // A deleted document cannot be opened; a restored one can.
    let gone = entry.kind.removes() && entry.kind != Kind::Restore;
    view! {
        <details class="act-entry">
            <summary>
                <span class="mono act-time">{entry.at.clone()}</span>
                <span class="chip">{entry.kind.label()}</span>
                <span class="mono act-doc">{headline}</span>
                <span class="act-count">{format!("{values} values")}</span>
            </summary>
            {entry.docs.into_iter().map(|doc| {
                let path = doc.path.clone();
                view! {
                    <div class="act-docrow">
                        <b class="mono">{format!("/{}", doc.path)}</b>
                        {(!gone).then(|| view! {
                            <button class="btn quiet small" on:click=move |_| app.open_editor(path.clone())>
                                "Open"
                            </button>
                        })}
                    </div>
                    <ul class="ed-changes">
                        {doc.lines.into_iter().map(|line| view! {
                            <li>
                                <span class="nm">{line.at}</span>
                                {side(line.before, "not there")}
                                <span class="arrow" aria-hidden="true">"→"</span>
                                {side(line.after, "removed")}
                            </li>
                        }).collect_view()}
                    </ul>
                }
            }).collect_view()}
        </details>
    }
}

/// The Activity page.
#[component]
pub(crate) fn Activity() -> impl IntoView {
    let app = expect_context::<App>();
    let show = RwSignal::new(Show::All);
    let find = RwSignal::new(String::new());
    let listed = move || find.with(|f| matching(app, show.get(), f));
    let total = move || app.activity.with(Vec::len);
    let tab = move |this: Show, label: &'static str| {
        view! {
            <button role="tab" aria-selected=move || if show.get() == this { "true" } else { "false" }
                on:click=move |_| show.set(this)>{label}</button>
        }
    };
    view! {
        <div class="settings activity">
            <h1>"Activity" <span class="chip">"This session"</span></h1>
            <section aria-labelledby="act-about">
                <h2 id="act-about">"About this log"</h2>
                <p class="dlg-note">
                    "Lists the writes this app sent in this session, newest first, with the value each \
                     field had before. It resets when you close the app or disconnect."
                </p>
                <p class="dlg-note">
                    "It only sees changes made here. Other clients and other people are not included. \
                     It isn't an audit trail: for who changed what across the project, use Cloud Audit Logs."
                </p>
            </section>
            <section aria-labelledby="act-list">
                <h2 id="act-list">"Changes, newest first"</h2>
                <div class="act-tools">
                    <div class="insp-tabs" role="tablist" aria-label="Kinds of change">
                        {tab(Show::All, "All")}
                        {tab(Show::Edits, "Edits")}
                        {tab(Show::Removals, "Deletes and restores")}
                    </div>
                    <input id="act-find" aria-label="Filter changes" placeholder="Filter by path, field, value or kind of change"
                        autocomplete="off" prop:value=move || find.get()
                        on:input=move |ev| find.set(event_target_value(&ev)) />
                    <button class="btn small" on:click=move |_| {
                        show.set(Show::All);
                        find.set(String::new());
                    }>"Clear filters"</button>
                </div>
                <div id="act-entries">
                    {move || listed().into_iter().map(|entry| entry_view(app, entry)).collect_view()}
                </div>
                <Show when=move || listed().is_empty()>
                    <p class="side-note" id="act-empty">
                        {icon(Icon::History)} " "
                        {move || if total() == 0 {
                            "No changes yet. Edits, deletes and restores you make here show up with before and after values."
                        } else {
                            "Nothing in this session matches the current filter."
                        }}
                    </p>
                </Show>
            </section>
        </div>
    }
}
