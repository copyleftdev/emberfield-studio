//! The result grid and its pager, after the design reference. The explorer adds a tick box per
//! row and sort buttons in the header; Query Studio shows the same grid without them.

use crate::bridge;
use crate::icons::{Icon, icon};
use crate::model::{App, Doc, Loaded};
use ef_core::columns::Column;
use ef_core::display::{Cell, cell_text, glyph, name_shown};
use ef_value::{Kind, Value};
use leptos::prelude::*;

/// The rows a search over loaded results leaves, with their place in the result. The search
/// looks at the document ID and at each cell as it is shown. An empty search keeps every row.
pub(crate) fn visible_rows<'a>(loaded: &'a Loaded, needle: &str) -> Vec<(usize, &'a Doc)> {
    let needle = needle.trim().to_lowercase();
    loaded
        .docs
        .iter()
        .enumerate()
        .filter(|(_, doc)| {
            needle.is_empty()
                || doc.id.to_lowercase().contains(&needle)
                || loaded.columns.iter().any(|column| {
                    doc.fields.get(&column.name).is_some_and(|v| {
                        cell_text(Cell::Present(v)).to_lowercase().contains(&needle)
                    })
                })
        })
        .collect()
}

fn row_id(index: usize) -> String {
    format!("row-{index}")
}

/// The grid, and under it what is loaded and what that covers.
#[component]
pub(crate) fn Results(explorer: bool) -> impl IntoView {
    let app = expect_context::<App>();
    let started = move || app.loaded.with(Option::is_some) || app.busy.get();
    view! {
        <Show when=started>
            <Grid explorer />
            <Pager />
        </Show>
    }
}

/// Move the inspected row with the arrow keys; Space ticks it; Enter shows the inspector.
fn grid_key(app: App, explorer: bool, ev: &leptos::ev::KeyboardEvent) {
    let rows: Vec<(usize, String)> = app.loaded.with_untracked(|l| {
        l.as_ref()
            .map(|l| {
                visible_rows(l, &app.find.get_untracked())
                    .into_iter()
                    .map(|(index, doc)| (index, doc.path.clone()))
                    .collect()
            })
            .unwrap_or_default()
    });
    let Some(last) = rows.len().checked_sub(1) else {
        return;
    };
    let selected = app.selected.get_untracked();
    let at = rows.iter().position(|(index, _)| Some(*index) == selected);
    let next = match ev.key().as_str() {
        "ArrowDown" => at.map_or(0, |i| (i + 1).min(last)),
        "ArrowUp" => at.map_or(0, |i| i.saturating_sub(1)),
        "Home" => 0,
        "End" => last,
        "Enter" => {
            app.inspector.set(true);
            return;
        }
        " " if explorer => {
            ev.prevent_default();
            if let Some((_, path)) = at.and_then(|i| rows.get(i)) {
                toggle(app, path);
            }
            return;
        }
        _ => return,
    };
    ev.prevent_default();
    if let Some((index, _)) = rows.get(next) {
        app.selected.set(Some(*index));
        if rows.len() > WINDOW_FROM {
            scroll_to(ev, next);
        } else {
            bridge::reveal(&row_id(*index));
        }
    }
}

/// Bring row `at` of a windowed grid into view. The row may not be drawn yet, so the box is
/// scrolled by arithmetic; the header is one row tall.
fn scroll_to(ev: &leptos::ev::KeyboardEvent, at: usize) {
    use wasm_bindgen::JsCast;
    let Some(wrap) = ev
        .current_target()
        .and_then(|target| target.dyn_into::<leptos::web_sys::Element>().ok())
    else {
        return;
    };
    let now = Scroll::START.measure(&wrap);
    let (top, bottom) = (at * now.row, (at + 2) * now.row);
    let next = if top < now.top {
        top
    } else if bottom > now.top + now.height {
        bottom.saturating_sub(now.height)
    } else {
        return;
    };
    wrap.set_scroll_top(i32::try_from(next).unwrap_or(i32::MAX));
}

fn toggle(app: App, path: &str) {
    app.checked.update(|checked| {
        if !checked.remove(path) {
            let _new = checked.insert(path.to_owned());
        }
    });
}

/// The most field columns drawn. A bound: a document may hold thousands of fields (4,000 in the
/// sample data), and a column for each is tens of thousands of cells. Columns are ordered by how
/// many loaded documents hold the field, so the ones kept are the most common; the inspector
/// shows every field of a document.
pub(crate) const MAX_COLUMNS: usize = 100;

/// A result with more rows than this is drawn through a window: only the rows near the visible
/// part exist in the page. A bound: below it every row is drawn, as before.
const WINDOW_FROM: usize = 200;
/// Rows drawn above and below the visible part, and the step the window moves by. Bounds.
const OVERSCAN: usize = 20;
const STEP: usize = 10;

/// What the grid's scroll box last reported, in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Scroll {
    top: usize,
    height: usize,
    row: usize,
}

impl Scroll {
    /// Before anything is measured: a tall box of the default row height, so the first draw
    /// covers the visible part whatever the density.
    const START: Self = Self {
        top: 0,
        height: 1200,
        row: 40,
    };

    fn measure(self, wrap: &leptos::web_sys::Element) -> Self {
        let px = |n: i32| usize::try_from(n).ok();
        let row = wrap
            .query_selector("tbody tr[id]")
            .ok()
            .flatten()
            .and_then(|row| px(row.client_height()))
            .filter(|height| *height != 0);
        Self {
            top: px(wrap.scroll_top()).unwrap_or(0),
            height: px(wrap.client_height())
                .filter(|h| *h != 0)
                .unwrap_or(self.height),
            row: row.unwrap_or(self.row),
        }
    }

    /// The rows to draw of `count`: all of a short result, else those around the visible part.
    fn window(self, count: usize) -> (usize, usize) {
        if count <= WINDOW_FROM {
            return (0, count);
        }
        let row = self.row.max(1);
        let first = (self.top / row).saturating_sub(OVERSCAN) / STEP * STEP;
        let last = (self.top + self.height) / row + OVERSCAN;
        (first.min(count), (last.div_ceil(STEP) * STEP).min(count))
    }
}

/// An empty row as tall as the rows not drawn on that side.
fn pad(rows: usize, row: usize) -> Option<impl IntoView + use<>> {
    (rows != 0).then(|| {
        let style = format!("height:{}px;padding:0;border:0", rows.saturating_mul(row));
        view! { <tr class="pad" aria-hidden="true"><td style=style></td></tr> }
    })
}

#[component]
fn Grid(explorer: bool) -> impl IntoView {
    let app = expect_context::<App>();
    let shown = Memo::new(move |_| {
        app.loaded.with(|l| {
            l.as_ref()
                .map_or(0, |l| visible_rows(l, &app.find.get()).len())
        })
    });
    let total = move || app.loaded.with(|l| l.as_ref().map_or(0, |l| l.docs.len()));
    let all_hidden = move || total() != 0 && shown.get() == 0;
    let scroll = RwSignal::new(Scroll::START);
    let window = Memo::new(move |_| scroll.get().window(shown.get()));
    let wrap = NodeRef::<leptos::html::Div>::new();
    // A new result may change the row height (density) and the box: measure once it is drawn.
    let _measure = Effect::new(move |_| {
        let _rows = shown.get();
        if let Some(wrap) = wrap.get() {
            scroll.update(|s| *s = s.measure(&wrap));
        }
    });
    // A windowed grid draws a few dozen rows, and columns as wide as their content would
    // change width as the rows change. So its columns are held at the widths of the first
    // draw, and held again when the result, its columns or the row height change.
    let held = Memo::new(move |_| {
        if shown.get() <= WINDOW_FROM {
            return String::new();
        }
        let row = scroll.with(|s| s.row);
        app.loaded.with(|l| {
            l.as_ref().map_or_else(String::new, |l| {
                let first = l.docs.first().map_or("", |doc| doc.path.as_str());
                let names: Vec<&str> = drawn(&l.columns).iter().map(|c| c.name.as_str()).collect();
                format!("{row}\u{1}{first}\u{1}{}", names.join("\u{1}"))
            })
        })
    });
    let _hold = Effect::new(move |_| {
        let key = held.get();
        // After the frame, so the rows the key describes are the rows measured.
        request_animation_frame(move || {
            if let Some(wrap) = wrap.get_untracked() {
                crate::bridge::hold_widths(&wrap, &key);
            }
        });
    });
    view! {
        <div class="gridwrap" tabindex="0" node_ref=wrap
            aria-busy=move || if app.busy.get() { "true" } else { "false" }
            aria-activedescendant=move || app.selected.get().map(row_id)
            on:scroll=move |_| {
                if let Some(wrap) = wrap.get_untracked() {
                    let next = scroll.get_untracked().measure(&wrap);
                    if next != scroll.get_untracked() {
                        scroll.set(next);
                    }
                }
            }
            on:keydown=move |ev| grid_key(app, explorer, &ev)>
            <Show when=move || app.loaded.with(Option::is_some)
                fallback=|| view! { <div class="empty">{icon(Icon::Loader)} <span>"Loading documents…"</span></div> }>
                <table class="grid" role="grid" aria-label="Documents"
                    aria-multiselectable=if explorer { "true" } else { "false" }
                    aria-rowcount=move || total() + 1>
                    <thead>
                        <tr>
                            <Show when=move || explorer>
                                <th class="selc" scope="col"><SelectAll /></th>
                            </Show>
                            <th class="idc" class:first=!explorer scope="col">
                                {move || app.loaded.with(|l| match l {
                                    Some(l) if l.aggregate => "Result",
                                    _ if app.current.with(Option::is_none) => "Document path",
                                    _ => "Document ID",
                                })}
                            </th>
                            {move || app.loaded.with(|l| l.as_ref().map(|l| {
                                drawn(&l.columns).iter().map(|column| header(app, explorer, column)).collect_view()
                            }))}
                        </tr>
                    </thead>
                    <tbody>
                        {move || {
                            let (first, end) = window.get();
                            let height = scroll.with_untracked(|s| s.row);
                            app.loaded.with(|l| l.as_ref().map(|l| {
                                let rows = visible_rows(l, &app.find.get());
                                let after = rows.len().saturating_sub(end);
                                let columns = drawn(&l.columns);
                                let body = rows
                                    .into_iter()
                                    .skip(first)
                                    .take(end.saturating_sub(first))
                                    .map(|(index, doc)| row(app, explorer, index, doc, columns))
                                    .collect_view();
                                let span = columns.len();
                                let missing = explorer
                                    .then(|| app.current.get())
                                    .flatten()
                                    .map(|at| crate::missing::found_in(app, &at))
                                    .unwrap_or_default()
                                    .into_iter()
                                    .map(|path| crate::missing::row(app, explorer, path, span))
                                    .collect_view();
                                (pad(first, height), body, pad(after, height), missing)
                            }))
                        }}
                    </tbody>
                </table>
                <Show when=move || total() == 0>
                    <div class="empty">
                        {icon(Icon::SearchX)}
                        <strong>"No documents"</strong>
                        <span>"The request succeeded and the query matched nothing."</span>
                    </div>
                </Show>
                <Show when=all_hidden>
                    <div class="empty">
                        {icon(Icon::SearchX)}
                        <strong>"No loaded row matches the search"</strong>
                        <span>"The search looks only at the rows already loaded, not at the server."</span>
                    </div>
                </Show>
            </Show>
        </div>
    }
}

/// The columns drawn: the first [`MAX_COLUMNS`], which are the most common fields.
fn drawn(columns: &[Column]) -> &[Column] {
    columns.get(..MAX_COLUMNS).unwrap_or(columns)
}

/// Tick or clear every row the search leaves visible.
#[component]
fn SelectAll() -> impl IntoView {
    let app = expect_context::<App>();
    let paths = move || {
        app.loaded.with(|l| {
            l.as_ref()
                .map(|l| {
                    visible_rows(l, &app.find.get())
                        .into_iter()
                        .map(|(_, doc)| doc.path.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };
    let all = move || {
        let paths = paths();
        !paths.is_empty() && app.checked.with(|c| paths.iter().all(|p| c.contains(p)))
    };
    view! {
        <input type="checkbox" aria-label="Select all loaded rows" prop:checked=all
            on:change=move |_| {
                let every = all();
                let paths = paths();
                app.checked.update(|checked| {
                    for path in paths {
                        if every {
                            let _was = checked.remove(&path);
                        } else {
                            let _new = checked.insert(path);
                        }
                    }
                });
            } />
    }
}

/// A click sorts by this field alone: ascending, then descending, then not at all. With Shift it
/// joins or leaves the sort after the fields already there.
fn sort_click(app: App, name: &str, add: bool) {
    app.draft.update(|draft| {
        let at = draft.sort.iter().position(|(field, _)| field == name);
        let state = at.and_then(|i| draft.sort.get(i)).map(|(_, desc)| *desc);
        if !add {
            draft.sort.clear();
        } else if let Some(at) = at {
            drop(draft.sort.remove(at));
        }
        match state {
            None => draft.sort.push((name.to_owned(), false)),
            Some(false) => draft.sort.push((name.to_owned(), true)),
            Some(true) => {}
        }
    });
}

fn header(app: App, explorer: bool, column: &Column) -> impl IntoView + use<> {
    let kinds: String = column
        .kinds
        .iter()
        .map(|k| glyph(*k))
        .collect::<Vec<_>>()
        .join(" ");
    let names: Vec<&str> = column.kinds.iter().map(|k| k.name()).collect();
    let title = format!(
        "{} · in {} loaded documents · {}",
        column.name,
        column.present,
        names.join(", ")
    );
    let name = column.name.clone();
    let label = name_shown(&name);
    if !explorer {
        return view! {
            <th scope="col" title=title>
                <span class="sortbtn plain">
                    <span class="ty" aria-hidden="true">{kinds}</span>
                    <span class="mono">{label}</span>
                </span>
            </th>
        }
        .into_any();
    }
    let field = name.clone();
    let place = move || {
        app.draft.with(|draft| {
            let at = draft.sort.iter().position(|(f, _)| *f == field)?;
            let (_, descending) = draft.sort.get(at)?;
            Some((at + 1, *descending, draft.sort.len()))
        })
    };
    let aria = {
        let place = place.clone();
        move || match place() {
            Some((_, false, _)) => "ascending",
            Some((_, true, _)) => "descending",
            None => "none",
        }
    };
    let on = place.clone();
    let rank = place.clone();
    let clicked = name.clone();
    view! {
        <th scope="col" aria-sort=aria title=title>
            <button class="sortbtn" class:on=move || on().is_some()
                on:click=move |ev| sort_click(app, &clicked, ev.shift_key())>
                <span class="ty" aria-hidden="true">{kinds}</span>
                <span class="mono">{label}</span>
                <span class="ind">
                    {move || match place() {
                        Some((_, false, _)) => icon(Icon::SortUp).into_any(),
                        Some((_, true, _)) => icon(Icon::SortDown).into_any(),
                        None => icon(Icon::SortNone).into_any(),
                    }}
                </span>
                {move || rank().filter(|(_, _, of)| *of > 1).map(|(at, _, _)| view! {
                    <span class="rank">{at}</span>
                })}
            </button>
        </th>
    }
    .into_any()
}

fn cell(app: App, field: &str, value: Option<&Value>) -> impl IntoView + use<> {
    let Some(value) = value else {
        return view! { <span class="c-missing">"— Missing"</span> }.into_any();
    };
    let text = cell_text(Cell::Present(value));
    match value.kind() {
        Kind::Null => view! { <span class="c-null">{text}</span> }.into_any(),
        Kind::Integer | Kind::Double => view! { <span class="c-num">{text}</span> }.into_any(),
        Kind::Boolean => view! { <span class="c-bool">{text}</span> }.into_any(),
        Kind::Reference => match value {
            Value::Reference(name) => crate::refs::reference(app, name),
            _ => view! { <span class="c-ref">{text}</span> }.into_any(),
        },
        Kind::String => {
            let link = match value {
                Value::String(id) => crate::refs::id_link(app, field, id, text.clone()),
                _ => None,
            };
            link.unwrap_or_else(|| view! { <span>{text}</span> }.into_any())
        }
        Kind::Array | Kind::Map => view! { <span class="c-coll">{text}</span> }.into_any(),
        _ => view! { <span class="mono">{text}</span> }.into_any(),
    }
}

fn row(
    app: App,
    explorer: bool,
    index: usize,
    doc: &Doc,
    columns: &[Column],
) -> impl IntoView + use<> {
    let cells = columns
        .iter()
        .map(|column| view! { <td>{cell(app, &column.name, doc.fields.get(&column.name))}</td> })
        .collect_view();
    let active = move || app.selected.get() == Some(index);
    let path = doc.path.clone();
    let checked = {
        let path = path.clone();
        move || app.checked.with(|c| c.contains(&path))
    };
    let ticked = checked.clone();
    let label = format!("Select {}", doc.id);
    let mark = {
        let path = path.clone();
        move || app.live.marks.with(|marks| marks.get(&path).copied())
    };
    let (added, changed) = (mark.clone(), mark);
    view! {
        <tr id=row_id(index) aria-rowindex=index + 2 class:active=active
            class:live-added=move || added() == Some(crate::live::Mark::Added)
            class:live-changed=move || changed() == Some(crate::live::Mark::Changed)
            aria-selected=move || if checked() { "true" } else { "false" }
            on:click=move |_| app.selected.set(Some(index))>
            <Show when=move || explorer>
                <td class="selc">
                    <input type="checkbox" aria-label=label.clone() prop:checked=ticked.clone()
                        on:click=|ev| ev.stop_propagation()
                        on:change={
                            let path = path.clone();
                            move |_| toggle(app, &path)
                        } />
                </td>
            </Show>
            <th class="idc c-id" class:first=!explorer scope="row">{name_shown(&doc.id)}</th>
            {cells}
        </tr>
    }
}

/// What is loaded and what that covers: never a total that was not counted.
#[component]
fn Pager() -> impl IntoView {
    let app = expect_context::<App>();
    let sampled = move || {
        app.loaded.with(|l| {
            l.as_ref().map(|l| {
                if l.aggregate {
                    "Aggregation computed by the server".to_owned()
                } else if l.columns.len() > MAX_COLUMNS {
                    format!(
                        "Showing the {MAX_COLUMNS} most common of {} fields in {} loaded documents; the inspector shows every field",
                        l.columns.len(),
                        l.docs.len()
                    )
                } else {
                    match l.docs.len() {
                        1 => "Sampled fields from 1 loaded document".to_owned(),
                        n => format!("Sampled fields from {n} loaded documents"),
                    }
                }
            })
        })
    };
    let loaded = move || app.loaded.with(|l| l.as_ref().map_or(0, |l| l.docs.len()));
    let limit = move || {
        app.loaded
            .with(|l| l.as_ref().and_then(|l| l.limit))
            .unwrap_or_else(|| app.prefs().default_limit)
    };
    let at_limit = move || usize::try_from(limit()).is_ok_and(|limit| loaded() >= limit);
    let page = move || app.trail.with(Vec::len) + 1;
    // A LIMIT written in the query is the most the person asked for, not a page size.
    let pageable = move || {
        app.loaded
            .with(|l| l.as_ref().is_some_and(|l| !l.aggregate && !l.limit_written))
    };
    let no_next = move || !pageable() || !at_limit() || app.last_page.get() || app.busy.get();
    let next_title = move || {
        if !pageable() {
            "This result has no pages".to_owned()
        } else if app.last_page.get() {
            "This is the last page".to_owned()
        } else if at_limit() {
            format!("Load the next {} after the last row", limit())
        } else {
            format!("Fewer than {} results returned; no further page", limit())
        }
    };
    let note = move || {
        let place = if page() > 1 || (pageable() && at_limit()) {
            format!("Page {} · ", page())
        } else {
            String::new()
        };
        if app.last_page.get() || !at_limit() {
            format!("{place}{} loaded · end of results", loaded())
        } else if pageable() {
            format!("{place}{} loaded · more may match", loaded())
        } else {
            format!(
                "{} loaded · limit {} reached, more may match",
                loaded(),
                limit()
            )
        }
    };
    view! {
        <div class="pager">
            <span>{sampled}</span>
            <span class="grow"></span>
            <span id="loaded-note">{note}</span>
            <button id="page-prev" class="btn small"
                disabled=move || page() == 1 || app.busy.get()
                title=move || if page() == 1 { "No earlier page" } else { "Load the page before, as it is now" }
                on:click=move |_| app.previous_page()>"Previous"</button>
            <button id="page-next" class="btn small" disabled=no_next title=next_title
                on:click=move |_| app.next_page()>"Next"</button>
        </div>
    }
}
