//! The last step before a write: exactly what will be written and on what condition; after a
//! conflict, the draft beside the server's newer version; and the confirmation before a draft
//! with changes is thrown away.

use crate::bridge;
use crate::doc::EditorDoc;
use crate::model::App;
use ef_core::display::Home;
use ef_core::draft::{Compared, compare_from};
use leptos::prelude::*;

pub(crate) const REVIEW: &str = "review-dialog";
pub(crate) const DISCARD: &str = "discard-dialog";

fn cell(text: Option<String>, absent: &'static str) -> impl IntoView + use<> {
    match text {
        Some(text) => view! { <span class="mono">{text}</span> }.into_any(),
        None => view! { <span class="c-missing">{absent}</span> }.into_any(),
    }
}

/// One line per value the draft writes: where, what is there now, what it becomes.
pub(crate) fn write_rows(app: App) -> impl IntoView {
    let home = crate::refs::home(app);
    let home = home
        .as_ref()
        .map(|(project, database)| Home { project, database });
    let found = app.editor.with(|e| {
        e.as_ref()
            .and_then(|doc| {
                doc.draft
                    .as_ref()
                    .map(|draft| compare_from(&doc.base, draft, &doc.base, home))
            })
            .unwrap_or_default()
    });
    found
        .into_iter()
        .map(|row| {
            view! {
                <li>
                    <span class="nm">{row.at}</span>
                    {cell(row.base, "not in the document")}
                    <span class="arrow" aria-hidden="true">"→"</span>
                    {cell(row.mine.flatten(), "removed")}
                </li>
            }
        })
        .collect_view()
}

/// What one side did at a place: nothing, removed it, or set it.
fn did(what: Option<Option<String>>) -> impl IntoView + use<> {
    match what {
        None => view! { <span class="c-missing">"unchanged"</span> }.into_any(),
        Some(None) => view! { <span class="c-missing">"removed"</span> }.into_any(),
        Some(Some(text)) => view! { <span class="mono">{text}</span> }.into_any(),
    }
}

fn compared(app: App) -> Vec<Compared> {
    let home = crate::refs::home(app);
    let home = home
        .as_ref()
        .map(|(project, database)| Home { project, database });
    app.editor
        .with(|e| {
            let doc = e.as_ref()?;
            let newer = doc.conflict.as_ref()?.fields.as_ref()?;
            Some(compare_from(&doc.base, doc.draft.as_ref()?, newer, home))
        })
        .unwrap_or_default()
}

/// The draft beside the version now on the server, place by place.
#[component]
fn Compare() -> impl IntoView {
    let app = expect_context::<App>();
    let clashes = move || compared(app).iter().filter(|row| row.both).count();
    view! {
        <table class="ed-compare" id="compare">
            <thead><tr>
                <th>"Value"</th><th>"When you loaded it"</th><th>"Your draft"</th><th>"On the server now"</th>
            </tr></thead>
            <tbody>
                {move || compared(app).into_iter().map(|row| view! {
                    <tr class:clash=row.both>
                        <td class="nm">{row.at}</td>
                        <td>{cell(row.base, "not there")}</td>
                        <td>{did(row.mine)}</td>
                        <td>{did(row.theirs)}</td>
                    </tr>
                }).collect_view()}
            </tbody>
        </table>
        <p class="dlg-note" id="compare-note">
            {move || match clashes() {
                0 => "You and the server changed different values. Keeping your changes loses \
                      nothing of theirs.".to_owned(),
                n => format!(
                    "Both of you changed {n} of these values (highlighted). Keeping your \
                     changes replaces the server's value there."
                ),
            }}
            " Nothing is written until you review and commit again."
        </p>
    }
}

/// The dialog's buttons: after a conflict the ways out of it, otherwise Commit.
#[component]
fn Actions(count: Memo<usize>, close: Callback<()>) -> impl IntoView {
    let app = expect_context::<App>();
    let conflict = move || {
        app.editor
            .with(|e| e.as_ref().and_then(|d| d.conflict.clone()))
    };
    let can_carry = move || conflict().is_some_and(|theirs| theirs.fields.is_some());
    view! {
        <div class="dlg-actions">
            <Show when=move || conflict().is_some()>
                <button id="conflict-reload" class="btn" on:click=move |_| {
                    close.run(());
                    app.drop_draft_and_reload();
                }>"Reload from server (drops this draft)"</button>
            </Show>
            <button class="btn" on:click=move |_| close.run(())>"Cancel"</button>
            <Show when=can_carry>
                <button id="carry-over" class="btn primary" on:click=move |_| app.carry_over()>
                    "Keep my changes on the server's version"
                </button>
            </Show>
            <Show when=move || conflict().is_none()>
                <button id="commit" class="btn primary"
                    disabled=move || app.editor_busy.get() || count.get() == 0
                    on:click=move |_| app.commit_editor(move || bridge::close_dialog(REVIEW))>
                    {move || if app.editor_busy.get() {
                        "Committing…".to_owned()
                    } else {
                        format!("Commit {} changed", count.get())
                    }}
                </button>
            </Show>
        </div>
    }
}

/// Review, and after a conflict the comparison.
#[component]
pub(crate) fn Review(count: Memo<usize>) -> impl IntoView {
    let app = expect_context::<App>();
    let fact = move |pick: fn(&EditorDoc) -> Option<String>| {
        app.editor.with(|e| e.as_ref().and_then(pick))
    };
    let conflict = move || {
        app.editor
            .with(|e| e.as_ref().and_then(|d| d.conflict.clone()))
    };
    let close = Callback::new(move |()| {
        app.editor_error.set(None);
        app.editor_note.set(None);
        app.editor.update(|e| {
            if let Some(doc) = e {
                doc.conflict = None;
            }
        });
        bridge::close_dialog(REVIEW);
    });
    view! {
        <dialog id=REVIEW aria-labelledby="review-title">
            <div class="dlg-body">
                <h2 id="review-title">
                    {move || if conflict().is_some() { "The document changed on the server" } else { "Review changes" }}
                </h2>
                <crate::delete::WriteProblem id="verify-commit" label="Verify server state"
                    title="Read the document and compare it with your draft. Nothing is sent again."
                    check=Callback::new(move |()| app.verify_commit(move || close.run(()))) />
                {move || match conflict() {
                    Some(theirs) if theirs.fields.is_none() => view! {
                        <p class="dlg-note" id="compare-note">
                            "The document was deleted on the server after you loaded it. Your \
                             draft is still here; cancel to keep it open and copy what you need."
                        </p>
                    }.into_any(),
                    Some(_) => view! { <Compare /> }.into_any(),
                    None => view! {
                        <p class="dlg-note">
                            {move || format!("{} values will be written to ", count.get())}
                            <b class="mono">{move || fact(|d| Some(format!("/{}", d.path)))}</b>
                            ". Nothing else in the document is touched."
                        </p>
                        <ul class="ed-changes">{move || write_rows(app)}</ul>
                        <p class="dlg-note">
                            "The commit goes through only if the document is still at update time "
                            <b class="mono">{move || fact(|d| d.update_time.clone())}</b>
                            ". If anyone changed it since, nothing is written."
                        </p>
                    }.into_any(),
                }}
                <Actions count close />
            </div>
        </dialog>
    }
}

/// Asked before a draft with changes is thrown away.
#[component]
pub(crate) fn Discard(count: Memo<usize>) -> impl IntoView {
    let app = expect_context::<App>();
    view! {
        <dialog id=DISCARD aria-labelledby="discard-title">
            <div class="dlg-body">
                <h2 id="discard-title">"Discard this draft?"</h2>
                <p class="dlg-note">
                    {move || format!(
                        "{} changed values will be lost, and the copy kept on this computer is \
                         removed. Nothing was written to the server.",
                        count.get()
                    )}
                </p>
                <div class="dlg-actions">
                    <button class="btn" on:click=move |_| bridge::close_dialog(DISCARD)>"Keep editing"</button>
                    <button id="discard-go" class="btn danger" on:click=move |_| {
                        bridge::close_dialog(DISCARD);
                        app.discard_draft();
                    }>"Discard draft"</button>
                </div>
            </div>
        </dialog>
    }
}
