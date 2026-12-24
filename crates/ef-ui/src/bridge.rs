//! The one bridge to the shell, and the few browser calls the UI needs.
//!
//! In the desktop app the request goes through Tauri's `invoke("api")`. In the development web
//! shell it is `POST /api` with the per-launch token from the URL fragment, which a browser never
//! sends by itself.

use ef_api::{ErrorKind, Request, Response};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen(inline_js = "
export function api_call(body) {
  const tauri = window.__TAURI__;
  if (tauri && tauri.core) { return tauri.core.invoke('api', { body }); }
  const token = new URLSearchParams(location.hash.slice(1)).get('token') || '';
  return fetch('/api', {
    method: 'POST',
    headers: { 'content-type': 'application/json', 'x-emberfield-token': token },
    body,
  }).then((r) => r.text());
}
export function copy_text(text) {
  if (navigator.clipboard) { navigator.clipboard.writeText(text).catch(() => {}); }
}
export function reveal(id) {
  const el = document.getElementById(id);
  if (el) { el.scrollIntoView({ block: 'nearest', inline: 'nearest' }); }
}
export function set_appearance(theme, density) {
  const root = document.documentElement;
  if (theme === 'system') { root.removeAttribute('data-theme'); } else { root.dataset.theme = theme; }
  root.dataset.density = density;
}
export function open_dialog(id) {
  const el = document.getElementById(id);
  if (el && !el.open) { el.showModal(); }
}
export function close_dialog(id) {
  const el = document.getElementById(id);
  if (el && el.open) { el.close(); }
}
export function focus_element(id) {
  const el = document.getElementById(id);
  if (el) { el.focus(); }
}
export function now_ms() { return performance.now(); }
export function click_element(id) {
  const el = document.getElementById(id);
  if (el) { el.click(); }
}
export function read_chosen_file(id) {
  const el = document.getElementById(id);
  const file = el && el.files && el.files[0];
  if (!file) { return Promise.resolve(''); }
  el.value = '';
  // A key file is a few kilobytes; anything large is the wrong file and is not read.
  if (file.size > 32768) { return Promise.resolve('too-large'); }
  return file.text();
}
export function hold_widths(wrap, key) {
  const table = wrap && wrap.querySelector('table.grid');
  if (!table || (table.dataset.held || '') === key) { return; }
  const heads = Array.from(table.querySelectorAll('thead th'));
  table.style.tableLayout = '';
  table.style.width = '';
  heads.forEach((th) => { th.style.width = ''; });
  delete table.dataset.held;
  if (!key) { return; }
  const widths = heads.map((th) => th.getBoundingClientRect().width);
  let sum = 0;
  heads.forEach((th, i) => { th.style.width = widths[i] + 'px'; sum += widths[i]; });
  table.style.width = sum + 'px';
  table.style.tableLayout = 'fixed';
  table.dataset.held = key;
}
export function is_mac() { return /Mac|iPhone|iPad/.test(navigator.platform || ''); }
export function set_run_chord(key, shift) {
  globalThis.emberfieldIsRun = (e) =>
    (e.ctrlKey || e.metaKey) && !e.altKey && e.shiftKey === shift && e.key.toLowerCase() === key;
}
export function move_focus(container_id, delta) {
  const box = document.getElementById(container_id);
  if (!box) { return; }
  const items = Array.from(box.querySelectorAll('[data-roving]'));
  const at = items.indexOf(document.activeElement);
  const next = items[Math.min(items.length - 1, Math.max(0, at + delta))];
  if (next) { next.focus(); }
}
")]
extern "C" {
    fn api_call(body: String) -> js_sys::Promise;
    /// Put `text` on the clipboard.
    pub fn copy_text(text: &str);
    /// Scroll the element with this id into view if it is not.
    pub fn reveal(id: &str);
    /// Apply the theme (`system`, `dark`, `light`) and density to the document root.
    pub fn set_appearance(theme: &str, density: &str);
    /// Open the `<dialog>` with this id as a modal.
    pub fn open_dialog(id: &str);
    /// Close the `<dialog>` with this id.
    pub fn close_dialog(id: &str);
    /// Move keyboard focus to the element with this id.
    pub fn focus_element(id: &str);
    /// Milliseconds on this window's monotonic clock, for measuring a round trip.
    pub fn now_ms() -> f64;
    /// Click the element with this id: opens a hidden file chooser from a real button.
    pub fn click_element(id: &str);
    fn read_chosen_file(id: &str) -> js_sys::Promise;
    /// Hold the columns of the grid inside `wrap` at the widths they have now, until `key`
    /// changes; an empty key lets them follow their content again. A held column cuts a longer
    /// value with an ellipsis.
    pub fn hold_widths(wrap: &leptos::web_sys::Element, key: &str);
    /// Tell the query editor which key press runs the query: Ctrl or ⌘, Shift or not, and
    /// `key` (`enter`, or a lower-case letter or digit).
    pub fn set_run_chord(key: &str, shift: bool);
    /// Whether this is an Apple platform, where the command key is the shortcut modifier.
    pub fn is_mac() -> bool;
    /// Move focus `delta` items along the `[data-roving]` elements inside a container.
    pub fn move_focus(container_id: &str, delta: i32);
}

/// Send `request` to the shell. A transport failure comes back as an error response.
pub async fn call(request: &Request) -> Response {
    match JsFuture::from(api_call(request.to_json())).await {
        Ok(value) => match value.as_string() {
            Some(text) => Response::from_json(&text),
            None => Response::error(
                ErrorKind::Other,
                "the shell answered with something not text",
            ),
        },
        Err(error) => Response::error(ErrorKind::Unreachable, describe(&error)),
    }
}

/// The text of the file chosen in the file input with this id, then clear the input. Empty if
/// nothing was chosen or it could not be read.
pub async fn chosen_file_text(id: &str) -> String {
    JsFuture::from(read_chosen_file(id))
        .await
        .ok()
        .and_then(|value| value.as_string())
        .unwrap_or_default()
}

fn describe(error: &JsValue) -> String {
    error.dyn_ref::<js_sys::Error>().map_or_else(
        || error.as_string().unwrap_or_default(),
        |e| String::from(e.message()),
    )
}

/// The query editor: CodeMirror 6, bundled by `dev/editor` into `vendor/editor.js`.
#[wasm_bindgen(module = "/vendor/editor.js")]
extern "C" {
    /// Put an editor in `parent`. `on_change` gets the whole text after each edit; `on_run` gets
    /// the whole text on Ctrl/Cmd+Enter. Returns the editor's handle.
    #[wasm_bindgen(js_name = mount)]
    pub fn editor_mount(
        parent: &JsValue,
        text: &str,
        on_change: &js_sys::Function,
        on_run: &js_sys::Function,
    ) -> JsValue;
    /// Replace the text, unless it is already this.
    #[wasm_bindgen(js_name = set_text)]
    pub fn editor_set_text(view: &JsValue, text: &str);
    /// Underline problems: JSON `[{from, to, message}]` with UTF-16 offsets.
    #[wasm_bindgen(js_name = set_problems)]
    pub fn editor_set_problems(view: &JsValue, problems: &str);
    /// Offer these names in completion: JSON `{collections: [..], fields: [..]}`.
    #[wasm_bindgen(js_name = set_schema)]
    pub fn editor_set_schema(view: &JsValue, names: &str);
    /// Move keyboard focus into the editor.
    #[wasm_bindgen(js_name = focus)]
    pub fn editor_focus(view: &JsValue);
}
