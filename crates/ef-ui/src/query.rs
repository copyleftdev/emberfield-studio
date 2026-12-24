//! The query editor: SQL text, checked as it is typed by the same parser the runner uses.

use crate::bridge;
use crate::icons::{Icon, icon};
use crate::model::App;
use ef_query::Diagnostic;
use leptos::prelude::*;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::closure::Closure;

/// The editor's handle and the callbacks it calls, kept together so they are dropped together.
struct Mounted {
    view: wasm_bindgen::JsValue,
    _on_change: Closure<dyn FnMut(String)>,
    _on_run: Closure<dyn FnMut(String)>,
}

/// The offset in UTF-16 code units of a byte offset: the editor counts as JavaScript does.
fn utf16(text: &str, byte: usize) -> usize {
    let mut end = byte.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end)
        .map_or(0, |head| head.encode_utf16().count())
}

fn problems_json(text: &str, problems: &[Diagnostic]) -> String {
    let list: Vec<serde_json::Value> = problems
        .iter()
        .map(|p| {
            let message = match &p.hint {
                Some(hint) => format!("{} {hint}", p.message),
                None => p.message.clone(),
            };
            serde_json::json!({"from": utf16(text, p.start), "to": utf16(text, p.end), "message": message})
        })
        .collect();
    serde_json::Value::Array(list).to_string()
}

/// The shortcut that runs the query, as this platform writes it.
fn run_shortcut(app: App) -> String {
    crate::keys::label(app.keys().run)
}

/// Query Studio: a query built in boxes or written as text (the same query either way), saved
/// under a name if wanted, and what it returned.
#[component]
pub(crate) fn QueryStudio() -> impl IntoView {
    let app = expect_context::<App>();
    app.load_saved();
    let saved_as = move || app.saved_as();
    let builder = RwSignal::new(true);
    view! {
        <QueryTabs />
        <div class="studio-head">
            <h1>"Query Studio"</h1>
            <div class="insp-tabs" role="tablist" aria-label="How the query is edited">
                <button role="tab" id="mode-builder" aria-selected=move || if builder.get() { "true" } else { "false" }
                    on:click=move |_| builder.set(true)>"Builder"</button>
                <button role="tab" id="mode-sql" aria-selected=move || if builder.get() { "false" } else { "true" }
                    on:click=move |_| builder.set(false)>"SQL only"</button>
            </div>
            <Show when=move || saved_as().is_some()>
                <span class="chip chip-info" id="saved-as">{icon(Icon::Bookmark)} "Saved: " {saved_as}</span>
            </Show>
            <span class="grow"></span>
            <button id="save-query" class="btn small" disabled=move || app.sql.with(|s| s.trim().is_empty())
                on:click=move |_| bridge::open_dialog(crate::saved::DIALOG)>
                {icon(Icon::Bookmark)} "Save query…"
            </button>
            <button id="sdk-export" class="btn small" disabled=move || app.sql.with(|s| s.trim().is_empty())
                on:click=move |_| bridge::open_dialog(crate::builder::SDK_DIALOG)>
                {icon(Icon::Code)} "SDK export"
            </button>
            <button class="btn quiet small" on:click=move |_| app.go(crate::model::Region::Saved)>"Saved queries"</button>
        </div>
        <crate::saved::SaveDialog />
        <crate::builder::SdkDialog />
        <Show when=move || builder.get()>
            <crate::builder::BuilderPanel />
        </Show>
        <QueryEditor />
        <div class="rd-pair">
            <crate::runs::RunDetails />
            <crate::runs::RecentRuns />
            <crate::runs::SqlReference />
        </div>
        <crate::explorer::PageNotice />
        <crate::live::LiveBanner />
        <crate::runs::IndexNotice />
        <crate::results::Results explorer=false />
    }
}

/// A short name for a query tab: the collection it reads, or its number while it is empty.
fn tab_name(number: usize, sql: &str) -> String {
    let source = ef_query::parse(sql).ok().map(|query| {
        if query.source.all_descendants {
            format!("{} (group)", query.source.collection_id)
        } else {
            query.source.collection_id
        }
    });
    source.unwrap_or_else(|| format!("Query {number}"))
}

/// One tab per query. Each keeps its own text, results and place in them.
#[component]
fn QueryTabs() -> impl IntoView {
    let app = expect_context::<App>();
    view! {
        <div class="tabs" id="query-tabs" role="tablist" aria-label="Query tabs">
            {move || app.query_tabs().into_iter().enumerate().map(|(place, (index, sql))| {
                let front = move || app.front_query_tab() == index;
                let name = tab_name(place + 1, &sql);
                let close_label = format!("Close {name}");
                view! {
                    <span class="tab" class:front=front>
                        <button role="tab" title=sql aria-selected=move || if front() { "true" } else { "false" }
                            tabindex=move || if front() { "0" } else { "-1" }
                            on:click=move |_| app.show_query_tab(index)>
                            {icon(Icon::Code)} <span class="mono">{name}</span>
                        </button>
                        {(place != 0).then(|| view! {
                            <button class="tab-close" aria-label=close_label
                                on:click=move |_| app.close_query_tab(index)>
                                {icon(Icon::Close)}
                            </button>
                        })}
                    </span>
                }
            }).collect_view()}
            <button id="new-query-tab" class="btn icon quiet small" aria-label="New query tab" title="New query tab"
                on:click=move |_| app.new_query_tab()>
                {icon(Icon::Plus)}
            </button>
        </div>
    }
}

/// The editor, its Run button, and what the parser says about the text.
#[component]
fn QueryEditor() -> impl IntoView {
    let app = expect_context::<App>();
    let holder = NodeRef::<leptos::html::Div>::new();
    let mounted = StoredValue::new_local(None::<Mounted>);
    let parsed = Memo::new(move |_| app.sql.with(|sql| ef_query::parse(sql)));
    let problems = move || parsed.with(|p| p.as_ref().err().cloned().unwrap_or_default());

    // Mount once the element exists.
    let _mount = Effect::new(move |_| {
        let Some(element) = holder.get() else { return };
        if mounted.with_value(Option::is_some) {
            return;
        }
        let on_change = Closure::<dyn FnMut(String)>::new(move |text: String| {
            if app.sql.with_untracked(|sql| *sql != text) {
                app.sql.set(text);
            }
        });
        let on_run = Closure::<dyn FnMut(String)>::new(move |text: String| {
            if app.sql.with_untracked(|sql| *sql != text) {
                app.sql.set(text);
            }
            app.run_query();
        });
        let view = bridge::editor_mount(
            element.as_ref(),
            &app.sql.get_untracked(),
            on_change.as_ref().unchecked_ref(),
            on_run.as_ref().unchecked_ref(),
        );
        mounted.set_value(Some(Mounted {
            view,
            _on_change: on_change,
            _on_run: on_run,
        }));
    });
    // Text set from outside the editor (choosing a collection) goes into it, and every change is
    // checked: the underlines are the parser's, not a second opinion.
    let _sync = Effect::new(move |_| {
        let text = app.sql.get();
        let found = if text.trim().is_empty() {
            Vec::new()
        } else {
            problems()
        };
        mounted.with_value(|m| {
            if let Some(m) = m {
                bridge::editor_set_text(&m.view, &text);
                bridge::editor_set_problems(&m.view, &problems_json(&text, &found));
            }
        });
    });
    // Completion offers the collections of this database and the fields seen in loaded results.
    let _schema = Effect::new(move |_| {
        let collections = app.collections.get();
        let fields: Vec<String> = app.loaded.with(|l| {
            l.as_ref()
                .map(|l| l.columns.iter().map(|c| c.name.clone()).collect())
                .unwrap_or_default()
        });
        let names = serde_json::json!({"collections": collections, "fields": fields}).to_string();
        mounted.with_value(|m| {
            if let Some(m) = m {
                bridge::editor_set_schema(&m.view, &names);
            }
        });
    });

    view! {
        <div class="query">
            <div class="query-editor" node_ref=holder></div>
            <QueryBar parsed />
        </div>
    }
}

/// What the text parsed to: the query, or what is wrong with it.
type Parsed = Memo<Result<ef_query::Query, Vec<Diagnostic>>>;

/// The Run button and what the parser says: the first problem, or the notes for a sound query.
#[component]
fn QueryBar(parsed: Parsed) -> impl IntoView {
    let app = expect_context::<App>();
    let empty = move || app.sql.with(|sql| sql.trim().is_empty());
    let first_problem =
        move || parsed.with(|p| p.as_ref().err().and_then(|all| all.first().cloned()));
    let notes = move || parsed.with(|p| p.as_ref().map(ef_query::Query::notes).unwrap_or_default());
    view! {
        <div class="query-bar">
            <button class="btn primary" on:click=move |_| app.run_query()
                disabled=move || app.busy.get() || empty() || first_problem().is_some()>
                {icon(Icon::Play)}
                {move || if app.busy.get() { "Running…" } else { "Run" }}
            </button>
            <span class="kbd" aria-hidden="true">{move || run_shortcut(app)}</span>
            <Show when=move || app.runs_pipelines()>
                <div class="seg" id="engine" role="radiogroup" aria-label="How the query is run">
                    <button role="radio" id="engine-core"
                        aria-checked=move || if app.as_pipeline.get() { "false" } else { "true" }
                        title="The core query interface. Most queries with more than one condition need an index."
                        on:click=move |_| app.as_pipeline.set(false)>"Core query"</button>
                    <button role="radio" id="engine-pipeline"
                        aria-checked=move || if app.as_pipeline.get() { "true" } else { "false" }
                        title="This Enterprise edition database's pipeline interface. The same query, with no index needed. Read-only."
                        on:click=move |_| app.as_pipeline.set(true)>"Pipeline"</button>
                </div>
            </Show>
            <crate::live::LiveSwitch />
            <Show when=move || app.busy.get()>
                <button id="stop-waiting" class="btn small" title="The answer, if one comes, is dropped"
                    on:click=move |_| app.stop_waiting()>
                    "Stop waiting"
                </button>
            </Show>
            <Show when=move || app.loaded.with(|l| l.as_ref().is_some_and(|l| app.sql.with(|sql| *sql != l.sql)))>
                <button id="discard-edits" class="btn quiet small"
                    title="Put back the text of the query whose results are shown"
                    on:click=move |_| {
                        if let Some(ran) = app.loaded.with_untracked(|l| l.as_ref().map(|l| l.sql.clone())) {
                            app.sql.set(ran);
                        }
                    }>
                    "Discard edits"
                </button>
            </Show>
            <div class="query-says" role="status">
                {move || {
                    if empty() {
                        return view! {
                            <span class="note">"Write a query: SELECT * FROM a collection."</span>
                        }.into_any();
                    }
                    match first_problem() {
                        Some(problem) => view! {
                            <span class="query-problem">
                                {icon(Icon::Alert)} {problem.message} " " {problem.hint}
                            </span>
                        }.into_any(),
                        None => notes().into_iter().map(|note| view! {
                            <span class="query-note" title=note.code>{note.message}</span>
                        }).collect_view().into_any(),
                    }
                }}
            </div>
        </div>
    }
}
