//! The document editor, after the design reference: a document is read-only until a draft is
//! started; edits stay in the draft; Review shows exactly what would be written; Commit writes
//! only if the document is unchanged on the server since it was loaded.

use crate::bridge;
use crate::doc::EditorDoc;
use crate::editor_review::{DISCARD, REVIEW, write_rows};
use crate::icons::{Icon, icon};
use crate::model::{App, failure_title};
use ef_core::draft::{Change, changes};
use ef_value::{Fields, Value};
use leptos::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Fields,
    Source,
    Changes,
}

/// The fields on screen: the draft while one is open, else the loaded document.
pub(crate) fn shown(doc: &EditorDoc) -> &Fields {
    doc.draft.as_ref().unwrap_or(&doc.base)
}

/// The top-level fields the draft touches.
pub(crate) fn draft_changes(app: App) -> Vec<Change> {
    app.editor.with(|e| {
        e.as_ref()
            .and_then(|doc| doc.draft.as_ref().map(|draft| changes(&doc.base, draft)))
            .unwrap_or_default()
    })
}

pub(crate) fn drafting(app: App) -> bool {
    app.editor
        .with(|e| e.as_ref().is_some_and(|d| d.draft.is_some()))
}

/// Whether the key press came from a text box, where undo belongs to the box.
fn in_text_box(ev: &leptos::ev::KeyboardEvent) -> bool {
    let tag = event_target::<leptos::web_sys::Element>(ev).tag_name();
    matches!(tag.as_str(), "INPUT" | "SELECT" | "TEXTAREA")
}

/// The editor: the tab strip, then the document or why there is none.
#[component]
pub(crate) fn Editor() -> impl IntoView {
    let app = expect_context::<App>();
    let tab = RwSignal::new(Tab::Fields);
    let count = Memo::new(move |_| {
        app.editor
            .with(|e| e.as_ref().map_or(0, |doc| doc.writes().len()))
    });
    let deleting = RwSignal::new(0_u32);
    let on_key = move |ev: leptos::ev::KeyboardEvent| {
        use ef_api::Command;
        let undo = app.pressed(&ev, Command::Undo);
        let redo = app.pressed(&ev, Command::Redo) || app.pressed(&ev, Command::RedoAlt);
        if app.pressed(&ev, Command::Review) {
            ev.prevent_default();
            if count.get_untracked() != 0 {
                bridge::open_dialog(REVIEW);
            }
        } else if (undo || redo) && !in_text_box(&ev) {
            ev.prevent_default();
            app.step_draft(undo);
        }
    };
    view! {
        <crate::explorer::Tabs />
        <div class="editor" tabindex="-1" on:keydown=on_key>
            <Problem />
            <Show
                when=move || app.editor.with(Option::is_some)
                fallback=move || view! {
                    <Show when=move || app.editor_busy.get()>
                        <div class="empty">{icon(Icon::Loader)} <span>"Loading the document…"</span></div>
                    </Show>
                }
            >
                <Head count deleting />
                <StaleDraft />
                <div class="insp-tabs ed-tabs" role="tablist" aria-label="Document views">
                    {tab_button(tab, Tab::Fields, "Fields", None)}
                    {tab_button(tab, Tab::Source, "Typed source", None)}
                    {tab_button(tab, Tab::Changes, "Changes", Some(count))}
                </div>
                <div class="ed-body">
                    {move || match tab.get() {
                        Tab::Fields => view! { <crate::editor_fields::FieldsTab /> }.into_any(),
                        Tab::Source => view! { <Source /> }.into_any(),
                        Tab::Changes => view! { <ChangeList /> }.into_any(),
                    }}
                </div>
            </Show>
        </div>
        <crate::editor_review::Review count />
        <crate::editor_review::Discard count />
        <crate::delete::DeleteDialog opened=deleting />
    }
}

fn tab_button(
    tab: RwSignal<Tab>,
    this: Tab,
    label: &'static str,
    count: Option<Memo<usize>>,
) -> impl IntoView {
    view! {
        <button role="tab" aria-selected=move || if tab.get() == this { "true" } else { "false" }
            on:click=move |_| tab.set(this)>
            {label}
            {count.map(|count| view! { <span class="count">{move || count.get()}</span> })}
        </button>
    }
}

/// Why the last read failed. A failed commit is shown in the review dialog instead.
#[component]
fn Problem() -> impl IntoView {
    let app = expect_context::<App>();
    let reading =
        move || app.editor_error.with(Option::is_some) && app.editor.with(Option::is_none);
    view! {
        <Show when=reading>
            <div class="banner err" role="alert">
                {icon(Icon::CircleAlert)}
                <span class="grow">
                    <b>{move || app.editor_error.with(|e| e.as_ref().map(|e| failure_title(e.kind)))}</b>
                    " "
                    {move || app.editor_error.with(|e| e.as_ref().map(|e| e.message.clone()))}
                </span>
            </div>
        </Show>
    }
}

/// A draft kept from an older version of the document: open it on this version, or drop it.
#[component]
fn StaleDraft() -> impl IntoView {
    let app = expect_context::<App>();
    let stale = move || {
        app.editor
            .with(|e| e.as_ref().and_then(|d| d.stale.clone()))
    };
    view! {
        <Show when=move || stale().is_some()>
            <div class="banner" id="stale-draft" role="status">
                {icon(Icon::History)}
                <span class="grow">
                    {move || stale().map(|s| format!(
                        "A draft of this document is kept on this computer. It was made from an \
                         older version (updated {}) and would write {} values.",
                        s.update_time,
                        s.writes.len()
                    ))}
                </span>
                <button class="btn small" disabled=move || !app.writable()
                    on:click=move |_| app.adopt_stale()>
                    "Open it on this version"
                </button>
                <button class="btn small" on:click=move |_| app.drop_draft_and_reload()>
                    "Discard it"
                </button>
            </div>
        </Show>
    }
}

/// Undo, Redo, Discard and Review: the controls of an open draft.
#[component]
fn DraftControls(count: Memo<usize>) -> impl IntoView {
    let app = expect_context::<App>();
    let none = move |pick: fn(&EditorDoc) -> &Vec<Fields>| {
        app.editor
            .with(|e| e.as_ref().is_none_or(|d| pick(d).is_empty()))
    };
    let discard = move |_| {
        if count.get_untracked() == 0 {
            app.discard_draft();
        } else {
            bridge::open_dialog(DISCARD);
        }
    };
    view! {
        <button id="undo" class="btn icon" aria-label="Undo" title="Undo"
            disabled=move || none(|d| &d.past) on:click=move |_| app.step_draft(true)>
            {icon(Icon::Undo)}
        </button>
        <button id="redo" class="btn icon" aria-label="Redo" title="Redo"
            disabled=move || none(|d| &d.future) on:click=move |_| app.step_draft(false)>
            {icon(Icon::Redo)}
        </button>
        <button id="discard" class="btn" on:click=discard>"Discard draft"</button>
        <button id="review" class="btn primary" disabled=move || count.get() == 0
            on:click=move |_| bridge::open_dialog(REVIEW)>
            {icon(Icon::Check)} "Review changes"
        </button>
    }
}

/// The document's name and version, and the draft controls.
#[component]
fn Head(count: Memo<usize>, deleting: RwSignal<u32>) -> impl IntoView {
    let app = expect_context::<App>();
    let fact = move |pick: fn(&EditorDoc) -> Option<String>| {
        app.editor.with(|e| e.as_ref().and_then(pick))
    };
    let path = move || fact(|d| Some(format!("/{}", d.path))).unwrap_or_default();
    let id = move || fact(|d| d.path.rsplit('/').next().map(str::to_owned));
    let why = move || {
        if app.writable() {
            ""
        } else {
            "This connection is read-only"
        }
    };
    let tree = crate::tree::TreeDelete::new();
    view! {
        <crate::tree::TreeDialog tree />
        <div class="ed-head">
            <div class="ed-title">
                {icon(Icon::FileJson)}
                <h1 class="mono">{id}</h1>
                <button class="btn icon quiet small" aria-label="Copy document path"
                    on:click=move |_| {
                        bridge::copy_text(&path());
                        app.say("Document path copied");
                    }>
                    {icon(Icon::Copy)}
                </button>
                <button id="copy-json" class="btn quiet small" title="Copy the fields as typed JSON, every type explicit"
                    on:click=move |_| {
                        let text = app.editor.with_untracked(|e| {
                            e.as_ref().map(|doc| ef_value::encode_pretty(&Value::Map(shown(doc).clone())))
                        });
                        if let Some(text) = text {
                            bridge::copy_text(&text);
                            app.say("Document copied as typed JSON");
                        }
                    }>
                    {icon(Icon::FileJson)} "Copy as JSON"
                </button>
                <Show when=move || drafting(app) fallback=|| view! {
                    <span class="chip ro">{icon(Icon::Lock)} "Viewing · read-only"</span>
                }>
                    <span class="chip draft">{icon(Icon::Pencil)} {move || format!("Draft · {} changed", count.get())}</span>
                </Show>
                <div class="spacer"></div>
                <Show when=move || drafting(app) fallback=move || view! {
                    <button class="btn" disabled=move || app.editor_busy.get()
                        on:click=move |_| app.reload_editor()>
                        {icon(Icon::Refresh)} "Reload"
                    </button>
                    <button id="delete-open" class="btn" disabled=move || !app.writable() title=why
                        on:click=move |_| {
                            app.editor_error.set(None);
                            deleting.update(|n| *n += 1);
                            bridge::open_dialog(crate::delete::DIALOG);
                        }>
                        {icon(Icon::Trash)} "Delete"
                    </button>
                    <details class="more" id="more-actions">
                        <summary class="btn icon" aria-label="More document actions" title="More document actions">
                            {icon(Icon::Ellipsis)}
                        </summary>
                        <div class="more-menu" role="menu">
                            <button role="menuitem" on:click=move |_| {
                                bridge::copy_text(&path());
                                app.say("Document path copied");
                            }>
                                {icon(Icon::Copy)} "Copy path"
                            </button>
                            <button role="menuitem" id="tree-open" class="danger" disabled=move || !app.writable()
                                title=why on:click=move |_| tree.open(app)>
                                {icon(Icon::Trash)} "Delete with subcollections…"
                            </button>
                        </div>
                    </details>
                    <button id="start-draft" class="btn primary" disabled=move || !app.writable()
                        title=why on:click=move |_| app.start_draft()>
                        {icon(Icon::Pencil)} "Start draft"
                    </button>
                }>
                    <DraftControls count />
                </Show>
            </div>
            <div class="ed-meta">
                <span>"Path " <b class="mono">{path}</b></span>
                <span>"Updated " <b class="mono">{move || fact(|d| d.update_time.clone())}</b></span>
                <span>"Created " <b class="mono">{move || fact(|d| d.create_time.clone())}</b></span>
            </div>
        </div>
    }
}

/// The document on screen as a Firestore value, every type explicit. In a draft the text can be
/// changed and put back into the draft: one undo step, reviewed and committed like any edit.
#[component]
fn Source() -> impl IntoView {
    let app = expect_context::<App>();
    let current = move || {
        app.editor.with(|e| {
            e.as_ref()
                .map(|doc| ef_value::encode_pretty(&Value::Map(shown(doc).clone())))
                .unwrap_or_default()
        })
    };
    let drafting = move || {
        app.editor
            .with(|e| e.as_ref().is_some_and(|doc| doc.draft.is_some()))
    };
    let text = RwSignal::new(String::new());
    let problem = RwSignal::new(None::<String>);
    // The box follows the draft: an edit made in the field table, an undo, a new document.
    let _follow = Effect::new(move |_| {
        text.set(current());
        problem.set(None);
    });
    let edited = move || text.with(|text| *text != current());
    let apply = move |_| match ef_core::draft::from_source(&text.get_untracked()) {
        Ok(fields) => {
            problem.set(None);
            app.edit_draft(|draft| *draft = fields);
            // Show the text as the draft now prints it, whatever spacing was typed.
            text.set(current());
        }
        Err(why) => problem.set(Some(why)),
    };
    view! {
        <Show when=drafting
            fallback=move || view! { <pre class="src" tabindex="0" aria-label="Typed source">{current}</pre> }>
            <div class="src-edit">
                <p class="side-note">
                    "Every value is written with its Firestore type. Apply puts this text into the draft; nothing is written until you review and commit."
                </p>
                <textarea id="source-text" class="src" spellcheck="false" autocomplete="off"
                    aria-label="Typed source" prop:value=move || text.get()
                    on:input=move |ev| text.set(event_target_value(&ev))></textarea>
                {move || problem.get().map(|why| view! { <p class="err-text" role="alert">{why}</p> })}
                <div class="src-actions">
                    <button id="source-apply" class="btn primary small" disabled=move || !edited()
                        on:click=apply>"Apply to draft"</button>
                    <button id="source-reset" class="btn small" disabled=move || !edited()
                        on:click=move |_| { text.set(current()); problem.set(None); }>"Reset"</button>
                </div>
            </div>
        </Show>
    }
}

/// What the draft would write, value by value.
#[component]
fn ChangeList() -> impl IntoView {
    let app = expect_context::<App>();
    let none = move || {
        app.editor
            .with(|e| e.as_ref().is_none_or(|doc| doc.writes().is_empty()))
    };
    view! {
        <Show when=none>
            <p class="side-note">"No changes. A commit writes only the values listed here."</p>
        </Show>
        <ul class="ed-changes">{move || write_rows(app)}</ul>
    }
}
