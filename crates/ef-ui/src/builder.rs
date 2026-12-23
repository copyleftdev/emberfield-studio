//! The query builder, after the design reference: the query as boxes. It writes the same SQL
//! text the editor below it shows, so there is one query and two ways to edit it. A query the
//! boxes cannot hold exactly is left in SQL and never converted.

use crate::bridge;
use crate::icons::{Icon, icon};
use crate::model::App;
use ef_core::builder::{Condition, Form, OPS, Problem, Sort, TYPES, takes_list, unary};
use ef_core::entry::hint;
use leptos::prelude::*;

pub(crate) const SDK_DIALOG: &str = "sdk-dialog";

/// The builder's state.
#[derive(Clone, Copy)]
struct Builder {
    app: App,
    form: RwSignal<Form>,
    /// The SQL text the builder wrote last: a change to that text is its own, not an outside one.
    written: StoredValue<String>,
    /// Why the query in the editor cannot be shown as boxes.
    refusal: RwSignal<Option<String>>,
}

impl Builder {
    /// Change the form, and write the SQL if the form is a whole query.
    fn change(self, edit: impl FnOnce(&mut Form)) {
        self.form.update(edit);
        self.refusal.set(None);
        if let Ok(query) = self.form.with_untracked(Form::to_query) {
            let sql = query.to_sql();
            self.written.set_value(sql.clone());
            self.app.sql.set(sql);
        }
    }

    fn problems(self) -> Vec<Problem> {
        self.form
            .with(|form| form.to_query().err().unwrap_or_default())
    }

    /// Take a query text that came from outside the builder.
    fn read(self, sql: &str) {
        if self.written.with_value(|written| written == sql) {
            return;
        }
        self.written.set_value(sql.to_owned());
        if sql.trim().is_empty() {
            self.form.set(Form::default());
            return self.refusal.set(None);
        }
        match ef_query::parse(sql).map_err(|_| "text that is not a complete query yet".to_owned()) {
            Ok(query) => match Form::from_query(&query) {
                Ok(form) => {
                    self.form.set(form);
                    self.refusal.set(None);
                }
                Err(why) => self.refusal.set(Some(why)),
            },
            Err(why) => self.refusal.set(Some(why)),
        }
    }
}

/// A collection or a collection group, and which.
#[component]
fn Scope(builder: Builder) -> impl IntoView {
    let form = builder.form;
    view! {
        <div class="b-line">
            <span class="b-label">"Scope"</span>
            <select id="b-scope" aria-label="Scope"
                prop:value=move || if form.with(|f| f.group) { "group" } else { "collection" }
                on:change=move |ev| {
                    let group = event_target_value(&ev) == "group";
                    builder.change(|f| f.group = group);
                }>
                <option value="collection">"Collection"</option>
                <option value="group">"Collection group"</option>
            </select>
            <input id="b-path" class="mono grow" list="b-collections" autocomplete="off" spellcheck="false"
                aria-label="Collection"
                placeholder=move || if form.with(|f| f.group) { "Collection ID, like items" } else { "Collection path, like orders" }
                prop:value=move || form.with(|f| f.path.clone())
                on:input=move |ev| {
                    let path = event_target_value(&ev);
                    builder.change(|f| f.path = path);
                } />
            <datalist id="b-collections">
                {move || builder.app.collections.get().into_iter().map(|c| view! { <option value=c></option> }).collect_view()}
            </datalist>
            <datalist id="b-fields">
                {move || builder.app.loaded.with(|l| l.as_ref()
                    .map(|l| l.columns.iter().map(|c| c.name.clone()).collect::<Vec<_>>())
                    .unwrap_or_default())
                    .into_iter().map(|c| view! { <option value=c></option> }).collect_view()}
            </datalist>
        </div>
    }
}

/// The head of an OR group, shown above its first row: add a row to it, or take it apart.
#[component]
fn GroupHead(builder: Builder, index: usize) -> impl IntoView {
    let form = builder.form;
    let group = move || form.with(|f| f.conditions.get(index).map_or(0, |c| c.group));
    // The head belongs above the first row of a run of rows with one group number.
    let first = move || {
        let here = group();
        here != 0
            && form.with(|f| {
                index
                    .checked_sub(1)
                    .and_then(|before| f.conditions.get(before))
                    .is_none_or(|before| before.group != here)
            })
    };
    let add = move |_| {
        let here = group();
        builder.change(|f| {
            let end = f
                .conditions
                .iter()
                .enumerate()
                .skip(index)
                .find(|(_, c)| c.group != here)
                .map_or(f.conditions.len(), |(at, _)| at);
            f.conditions.insert(
                end,
                Condition {
                    group: here,
                    ..Condition::default()
                },
            );
        });
    };
    let remove = move |_| {
        let here = group();
        builder.change(|f| f.conditions.retain(|c| c.group != here));
    };
    view! {
        <Show when=first>
            <div class="b-line b-orhead" role="group" aria-label="OR group">
                <span class="chip">"OR"</span>
                <span class="note">"Match any of these"</span>
                <span class="grow"></span>
                <button class="btn quiet small b-or-add" on:click=add>{icon(Icon::Plus)} "Condition"</button>
                <button class="btn quiet small b-or-remove" on:click=remove>"Remove OR group"</button>
            </div>
        </Show>
    }
}

/// One condition: field, comparison, type and value.
#[component]
fn ConditionRow(builder: Builder, index: usize) -> impl IntoView {
    let form = builder.form;
    let grouped = move || form.with(|f| f.conditions.get(index).is_some_and(|c| c.group != 0));
    let get = move |pick: fn(&Condition) -> String| {
        form.with(|f| f.conditions.get(index).map(pick).unwrap_or_default())
    };
    let set = move |put: fn(&mut Condition, String), text: String| {
        builder.change(|f| {
            if let Some(row) = f.conditions.get_mut(index) {
                put(row, text);
            }
        });
    };
    let op = move || get(|c| c.op.clone());
    let kind = move || get(|c| c.kind.clone());
    let place = move || {
        if takes_list(&op()) {
            "Values separated by commas".to_owned()
        } else {
            hint(&kind()).to_owned()
        }
    };
    view! {
        <GroupHead builder index />
        <div class="b-line b-cond" class:b-in-or=grouped>
            <input class="mono b-field" list="b-fields" autocomplete="off" spellcheck="false"
                aria-label=format!("Field of condition {}", index + 1) placeholder="field.path"
                prop:value=move || get(|c| c.field.clone())
                on:input=move |ev| set(|c, t| c.field = t, event_target_value(&ev)) />
            <select class="b-op" aria-label=format!("Comparison of condition {}", index + 1)
                prop:value=op on:change=move |ev| set(|c, t| c.op = t, event_target_value(&ev))>
                {OPS.into_iter().map(|o| view! { <option>{o}</option> }).collect_view()}
            </select>
            <Show when=move || !unary(&op())>
                <select class="b-kind" aria-label=format!("Type of condition {}", index + 1)
                    prop:value=kind on:change=move |ev| set(|c, t| c.kind = t, event_target_value(&ev))>
                    {TYPES.into_iter().map(|t| view! { <option>{t}</option> }).collect_view()}
                </select>
                <input class="mono grow b-value" autocomplete="off" spellcheck="false"
                    aria-label=format!("Value of condition {}", index + 1) placeholder=place
                    prop:value=move || get(|c| c.text.clone())
                    on:input=move |ev| set(|c, t| c.text = t, event_target_value(&ev)) />
            </Show>
            <button class="iconbtn" aria-label=format!("Remove condition {}", index + 1) title="Remove"
                on:click=move |_| builder.change(|f| {
                    if index < f.conditions.len() {
                        drop(f.conditions.remove(index));
                    }
                })>{icon(Icon::Close)}</button>
        </div>
    }
}

/// The conditions and whether all or any must hold.
#[component]
fn Conditions(builder: Builder) -> impl IntoView {
    let form = builder.form;
    let count = move || form.with(|f| f.conditions.len());
    let several = move || count() > 1;
    view! {
        <div class="b-line">
            <span class="b-label">"Where"</span>
            <Show when=move || count() == 0>
                <span class="note">"No conditions. Every document in scope is eligible."</span>
            </Show>
            <Show when=several>
                <select id="b-any" aria-label="How conditions combine"
                    prop:value=move || if form.with(|f| f.any) { "any" } else { "all" }
                    on:change=move |ev| {
                        let any = event_target_value(&ev) == "any";
                        builder.change(|f| f.any = any);
                    }>
                    <option value="all">"Documents must match every row"</option>
                    <option value="any">"Match any of these"</option>
                </select>
            </Show>
            <button id="b-add-cond" class="btn quiet small"
                on:click=move |_| builder.change(|f| f.conditions.push(Condition::default()))>
                {icon(Icon::Plus)} "Condition"
            </button>
            <button id="b-add-or" class="btn quiet small" title="Two conditions, either of which may hold"
                disabled=move || form.with(|f| f.any)
                on:click=move |_| builder.change(|f| {
                    let group = f.conditions.iter().map(|c| c.group).max().unwrap_or(0) + 1;
                    f.conditions.push(Condition { group, ..Condition::default() });
                    f.conditions.push(Condition { group, ..Condition::default() });
                })>
                {icon(Icon::Plus)} "OR group"
            </button>
        </div>
        <For each=move || 0..count() key=|index| *index let:index>
            <ConditionRow builder index />
        </For>
    }
}

/// One sort term.
#[component]
fn SortRow(builder: Builder, index: usize) -> impl IntoView {
    let form = builder.form;
    let edit = move |put: fn(&mut Sort, String), text: String| {
        builder.change(|f| {
            if let Some(row) = f.sorts.get_mut(index) {
                put(row, text);
            }
        });
    };
    view! {
        <div class="b-line b-sort">
            <input class="mono b-sort-field" list="b-fields" autocomplete="off" spellcheck="false"
                aria-label=format!("Sort field {}", index + 1) placeholder="field.path or __name__"
                prop:value=move || form.with(|f| f.sorts.get(index).map(|s| s.field.clone()).unwrap_or_default())
                on:input=move |ev| edit(|s, t| s.field = t, event_target_value(&ev)) />
            <select class="b-sort-dir" aria-label=format!("Direction of sort {}", index + 1)
                prop:value=move || {
                    let down = form.with(|f| f.sorts.get(index).is_some_and(|s| s.descending));
                    if down { "Descending" } else { "Ascending" }
                }
                on:change=move |ev| edit(|s, t| s.descending = t == "Descending", event_target_value(&ev))>
                <option>"Ascending"</option>
                <option>"Descending"</option>
            </select>
            <button class="iconbtn" aria-label=format!("Remove sort {}", index + 1) title="Remove"
                on:click=move |_| builder.change(|f| {
                    if index < f.sorts.len() {
                        drop(f.sorts.remove(index));
                    }
                })>{icon(Icon::Close)}</button>
        </div>
    }
}

/// The sort terms, the limit, and what is still missing.
#[component]
fn Tail(builder: Builder) -> impl IntoView {
    let form = builder.form;
    let count = move || form.with(|f| f.sorts.len());
    view! {
        <div class="b-line">
            <span class="b-label">"Order by"</span>
            <Show when=move || count() == 0>
                <span class="note">"Firestore's own order: by document name."</span>
            </Show>
            <button id="b-add-sort" class="btn quiet small"
                on:click=move |_| builder.change(|f| f.sorts.push(Sort::default()))>
                {icon(Icon::Plus)} "Sort"
            </button>
        </div>
        <For each=move || 0..count() key=|index| *index let:index>
            <SortRow builder index />
        </For>
        <div class="b-line">
            <span class="b-label">"Limit"</span>
            <input id="b-limit" class="mono" inputmode="numeric" autocomplete="off" aria-label="Limit"
                placeholder="50 a page"
                prop:value=move || form.with(|f| f.limit.clone())
                on:input=move |ev| {
                    let limit = event_target_value(&ev);
                    builder.change(|f| f.limit = limit);
                } />
            <span class="note">"Empty pages through the results 50 at a time. Edits never run by themselves."</span>
        </div>
        <Show when=move || !builder.problems().is_empty() && form.with(|f| *f != Form::default())>
            <ul id="b-problems" class="b-problems">
                {move || builder.problems().into_iter().map(|p| view! {
                    <li>{icon(Icon::Alert)} <b>{p.at}</b> " " {p.message}</li>
                }).collect_view()}
                <li class="note">"The SQL below keeps the last complete query until these are filled in."</li>
            </ul>
        </Show>
    }
}

/// The builder panel.
#[component]
pub(crate) fn BuilderPanel() -> impl IntoView {
    let app = expect_context::<App>();
    let builder = Builder {
        app,
        form: RwSignal::new(Form::default()),
        written: StoredValue::new(String::new()),
        refusal: RwSignal::new(None),
    };
    let _read = Effect::new(move |_| app.sql.with(|sql| builder.read(sql)));
    view! {
        <section class="builder" id="builder" aria-label="Query builder">
            <Show when=move || builder.refusal.with(Option::is_some)
                fallback=move || view! {
                    <Scope builder />
                    <Conditions builder />
                    <Tail builder />
                }>
                <p class="dlg-note" id="b-refusal">
                    "This query uses "
                    {move || builder.refusal.get()}
                    ", which the builder can't show. It stays in SQL below; nothing was converted."
                </p>
                <button id="b-reset" class="btn small" on:click=move |_| {
                    builder.form.set(Form::default());
                    builder.refusal.set(None);
                }>"Start a new query in the builder"</button>
            </Show>
        </section>
    }
}

/// The query as Firebase JavaScript SDK code, to copy.
#[component]
pub(crate) fn SdkDialog() -> impl IntoView {
    let app = expect_context::<App>();
    // Which SDK the code is for: the web one, or the Node.js Admin one.
    let admin = RwSignal::new(false);
    let export = Memo::new(move |_| {
        let admin = admin.get();
        app.sql.with(|sql| {
            ef_query::parse(sql)
                .map_err(|_| "text that is not a complete query".to_owned())
                .and_then(|query| {
                    if admin {
                        ef_core::sdk::admin(&query)
                    } else {
                        ef_core::sdk::javascript(&query)
                    }
                })
        })
    });
    let code = move || export.with(|e| e.as_ref().map(|e| e.code.clone()).unwrap_or_default());
    view! {
        <dialog id=SDK_DIALOG aria-labelledby="sdk-title">
            <div class="dlg-body">
                <h2 id="sdk-title">"SDK export"</h2>
                <p class="dlg-note">
                    "The query in the editor as code. Read-only: Emberfield doesn't run code."
                </p>
                <label class="sdk-lang">"Written for"
                    <select id="sdk-lang"
                        on:change=move |ev| admin.set(event_target_value(&ev) == "admin")>
                        <option value="web">"Web: Firebase JavaScript SDK (modular API)"</option>
                        <option value="admin">"Server: Node.js Admin SDK (firebase-admin)"</option>
                    </select>
                </label>
                <Show when=move || export.with(Result::is_ok)
                    fallback=move || view! {
                        <p class="err-text" id="sdk-refusal" role="alert">
                            {icon(Icon::CircleAlert)} "This query uses "
                            {move || export.with(|e| e.as_ref().err().cloned())}
                            {move || if admin.get() {
                                ". There is no Admin SDK code for it."
                            } else {
                                ". There is no web SDK code for it; the Admin SDK may have a call."
                            }}
                        </p>
                    }>
                    <pre class="mono saved-sql" id="sdk-code">{code}</pre>
                    <ul class="b-problems" id="sdk-notes">
                        {move || export.with(|e| e.as_ref().map(|e| e.notes.clone()).unwrap_or_default())
                            .into_iter().map(|note| view! { <li>{icon(Icon::Alert)} {note}</li> }).collect_view()}
                    </ul>
                </Show>
                <div class="dlg-actions">
                    <button class="btn" on:click=move |_| bridge::close_dialog(SDK_DIALOG)>"Close"</button>
                    <button id="sdk-copy" class="btn primary" disabled=move || export.with(Result::is_err)
                        on:click=move |_| {
                            bridge::copy_text(&code());
                            app.say("SDK snippet copied");
                        }>{icon(Icon::Copy)} "Copy"</button>
                </div>
            </div>
        </dialog>
    }
}
