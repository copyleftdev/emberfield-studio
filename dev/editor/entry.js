// The query editor: CodeMirror 6 with SQL highlighting, completion from the connected database's
// collections and fields, and diagnostics supplied by the Rust side (ef-query compiled to
// WebAssembly), so what is underlined is exactly what the runner would refuse.
import { EditorView, keymap, placeholder, drawSelection, highlightSpecialChars } from "@codemirror/view";
import { EditorState, Compartment, Prec } from "@codemirror/state";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { sql, SQLDialect } from "@codemirror/lang-sql";
import { syntaxHighlighting, bracketMatching, indentOnInput } from "@codemirror/language";
import { autocompletion, completionKeymap, closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { setDiagnostics, lintKeymap } from "@codemirror/lint";
import { classHighlighter } from "@lezer/highlight";

// Only what the Firestore dialect accepts, so completion never offers what will be refused.
const dialect = SQLDialect.define({
  keywords: "select from where order by asc desc limit offset and or not in is null between as true false",
  builtin: "count sum avg array_contains array_contains_any collection_group timestamp ref geopoint nan infinity",
  identifierQuotes: "`",
  doubleQuotedStrings: true,
});

const theme = EditorView.theme({
  "&": { color: "var(--text-primary)", backgroundColor: "var(--surface)", fontSize: "13px" },
  "&.cm-focused": { outline: "none" },
  ".cm-content": { fontFamily: "var(--font-mono)", padding: "8px 0", caretColor: "var(--text-primary)" },
  ".cm-line": { padding: "0 12px", lineHeight: "20px" },
  ".cm-cursor": { borderLeftColor: "var(--text-primary)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground": { backgroundColor: "var(--selection)" },
  ".cm-placeholder": { color: "var(--text-muted)" },
  ".cm-tooltip": { backgroundColor: "var(--surface-raised, var(--surface))", color: "var(--text-primary)", border: "1px solid var(--border-control)", borderRadius: "6px", fontSize: "12px" },
  ".cm-tooltip-autocomplete ul li[aria-selected]": { backgroundColor: "var(--selection)", color: "var(--text-primary)" },
  ".cm-completionDetail": { color: "var(--text-secondary)", fontStyle: "normal", marginLeft: "12px" },
  ".cm-diagnostic": { fontFamily: "var(--font-ui, system-ui)", padding: "6px 10px" },
  ".cm-diagnostic-error": { borderLeft: "3px solid var(--danger)" },
  ".cm-lintRange-error": { backgroundImage: "none", textDecoration: "underline wavy var(--danger)", textUnderlineOffset: "3px" },
  ".cm-matchingBracket": { backgroundColor: "var(--surface-hover)", outline: "1px solid var(--border-control)" },
});

export function mount(parent, text, onChange, onRun) {
  const schema = new Compartment();
  // The text is handed over with the request to run, so the runner never acts on an older copy.
  const run = (target) => { onRun(target.state.doc.toString()); return true; };
  const view = new EditorView({
    parent,
    state: EditorState.create({
      doc: text,
      extensions: [
        // The shortcut that runs the query can be changed in Settings; the app says which it is.
        Prec.highest(EditorView.domEventHandlers({
          keydown(event, target) {
            const ask = globalThis.emberfieldIsRun;
            const wanted = typeof ask === "function"
              ? ask(event)
              : (event.ctrlKey || event.metaKey) && event.key === "Enter";
            if (!wanted) { return false; }
            event.preventDefault();
            return run(target);
          },
        })),
        Prec.highest(keymap.of([{ key: "Shift-Enter", run }])),
        highlightSpecialChars(), history(), drawSelection(), indentOnInput(), bracketMatching(), closeBrackets(),
        autocompletion({ icons: false }),
        keymap.of([...closeBracketsKeymap, ...defaultKeymap, ...historyKeymap, ...completionKeymap, ...lintKeymap, indentWithTab]),
        schema.of(sql({ dialect, upperCaseKeywords: true })),
        syntaxHighlighting(classHighlighter),
        theme,
        placeholder("SELECT * FROM collection WHERE field = 'value' ORDER BY field LIMIT 50"),
        EditorView.lineWrapping,
        EditorView.contentAttributes.of({ "aria-label": "Query", spellcheck: "false" }),
        EditorView.updateListener.of((update) => { if (update.docChanged) { onChange(update.state.doc.toString()); } }),
      ],
    }),
  });
  view.emberfieldSchema = schema;
  return view;
}

export function set_text(view, text) {
  if (view.state.doc.toString() !== text) {
    view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text } });
  }
}

// problems: JSON [{from, to, message}] in UTF-16 offsets.
export function set_problems(view, problems) {
  const length = view.state.doc.length;
  const diagnostics = JSON.parse(problems).map((p) => ({
    from: Math.min(p.from, length), to: Math.min(Math.max(p.to, p.from), length), severity: "error", message: p.message,
  }));
  view.dispatch(setDiagnostics(view.state, diagnostics));
}

// names: JSON {collections: [..], fields: [..]}. Each collection completes with the known fields.
export function set_schema(view, names) {
  const { collections, fields } = JSON.parse(names);
  const tables = {};
  for (const collection of collections) { tables[collection] = fields; }
  view.dispatch({ effects: view.emberfieldSchema.reconfigure(sql({ dialect, upperCaseKeywords: true, schema: tables, defaultTable: collections[0] })) });
}

export function focus(view) { view.focus(); }
