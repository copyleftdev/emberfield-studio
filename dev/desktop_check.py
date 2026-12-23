#!/usr/bin/env python3
"""Drive the real desktop app through WebDriver: the first-run path (gates G1.1-G1.3), then the
document editor from draft to commit and through a conflict, on a scratch document.

Needs: a seeded emulator (make emulator, make seed), tauri-driver and WebKitWebDriver on PATH, and a
display (run under xvfb-run when there is none).

    xvfb-run -a python3 dev/desktop_check.py <path to emberfield binary> [screenshot.png]
"""
import base64
import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

PORT = 4444


def call(method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(
        f"http://127.0.0.1:{PORT}{path}", data=data, method=method,
        headers={"content-type": "application/json"})
    with urllib.request.urlopen(request, timeout=60) as reply:
        return json.load(reply)["value"]


def script(session, source):
    return call("POST", f"/session/{session}/execute/sync", {"script": source, "args": []})


def wait_for(session, source, what, tries=60):
    for _ in range(tries):
        value = script(session, source)
        if value:
            return value
        time.sleep(0.25)
    raise SystemExit(f"FAIL: timed out waiting for {what}")


EMULATOR = os.environ.get("EF_EMULATOR_HOST", "127.0.0.1:8686")
SCRATCH = (f"http://{EMULATOR}/v1/projects/demo-emberfield/databases/(default)"
           "/documents/scratch/desk")

# Helpers every editor step uses, prepended to its script.
JS = """
const $ = (sel) => document.querySelector(sel);
const set = (sel, v, ev = 'input') => { const e = $(sel); e.value = v;
    e.dispatchEvent(new Event(ev, {bubbles: true})); };
const rows = () => [...document.querySelectorAll('.ed-row:not(.ed-headrow)')]
    .map(r => r.textContent.replace(/\\s+/g, ' ').trim());
"""


def rest(method="GET", body=None, query=""):
    """Read or write the scratch document directly, as another program would."""
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(
        SCRATCH + query, data=data, method=method,
        headers={"authorization": "Bearer owner", "content-type": "application/json"})
    with urllib.request.urlopen(request, timeout=30) as reply:
        return json.load(reply).get("fields", {})


def edit(session, label, kind, text):
    """Replace one value through the inline editor."""
    script(session, JS + f"$('.ed-change button[aria-label=\"Edit {label}\"]').click();")
    wait_for(session, "return !!document.querySelector('#edit-value')", f"the editor for {label}")
    script(session, JS + f"set('.ed-edit select', '{kind}', 'change'); set('#edit-value', '{text}');"
                         "$('.ed-edit button[type=submit]').click();")
    wait_for(session, "return !document.querySelector('#edit-value')", f"{label} to be applied")


def add(session, name, kind, text, into=None):
    """Add a value to the document, or to the map or array named by `into`."""
    if into:
        script(session, JS + f"$('.ed-change button[aria-label=\"Add to {into}\"]').click();")
        wait_for(session, f"return document.querySelector('#add-target').textContent"
                          f".includes('{into}')", f"the add target {into}")
    else:
        script(session, JS + "$('#add-target button')?.click();")
        wait_for(session, "return document.querySelector('#add-target').textContent"
                          ".includes('the document')", "the document as the add target")
    script(session, JS + f"if (!$('#add-name').disabled) set('#add-name', '{name}');"
                         f"set('.ed-add select', '{kind}', 'change'); set('#add-value', '{text}');"
                         "$('#add-go').click();")


def changed(session, count):
    wait_for(session, "return document.querySelector('.ed-title .chip')?.textContent"
                      f".includes('{count} changed')", f"{count} changed values")


def open_document(session):
    """Open the scratch document from the grid."""
    script(session, "[...document.querySelectorAll('.tabs .tab button[role=tab]')].find(b => b.textContent.trim() === 'scratch').click()")
    wait_for(session, "return [...document.querySelectorAll('.grid tbody tr')]"
                      ".some(r => r.textContent.includes('desk'))", "the scratch rows")
    script(session, "[...document.querySelectorAll('.grid tbody tr')]"
                    ".find(r => r.textContent.includes('desk')).click()")
    wait_for(session, "return document.querySelector('.insp-head h2')?.textContent === 'desk'",
             "the scratch document in the inspector")
    script(session, "document.querySelector('#open-editor').click()")
    wait_for(session, "return document.querySelector('.ed-title h1')?.textContent === 'desk'",
             "the editor")


def review(session):
    script(session, "document.querySelector('#review').click()")
    return wait_for(session, "return document.querySelector('#review-dialog').open && "
                             "document.querySelector('#review-dialog').textContent", "the review")


def commit(session):
    script(session, "document.querySelector('#commit').click()")
    wait_for(session, "return !document.querySelector('#review-dialog').open && "
                      "document.querySelector('.ed-title .chip')?.textContent.includes('Viewing')",
             "the commit")


def editor_flow(session):
    """Draft with every kind of edit, undo, a kept draft, and a commit that writes only paths."""
    script(session, "[...document.querySelectorAll('#collections button.lbl')]"
                    ".find(b => b.textContent.trim() === 'scratch').click()")
    open_document(session)
    # Before a draft there is nothing to edit with.
    assert script(session, "return document.querySelectorAll('.ed-change button').length") == 0
    script(session, "document.querySelector('#start-draft').click()")
    wait_for(session, "return !!document.querySelector('#review')", "the draft")
    edit(session, "n", "int64", "9007199254740993")
    script(session, JS + "$('.ed-name button[aria-label=\"Expand ship\"]').click();")
    wait_for(session, JS + "return rows().some(r => r.startsWith('city'))", "the nested field")
    edit(session, "ship.city", "string", "Salem")
    add(session, "flag", "boolean", "true")
    add(session, "tags", "array", "")
    changed(session, 4)
    add(session, "", "string", "x", into="tags")
    script(session, JS + "$('.ed-change button[aria-label=\"Remove note\"]').click();")
    changed(session, 5)
    add(session, "geo", "geopoint", "45.52, -122.68", into="ship")
    changed(session, 6)
    # Undo takes the last edit back, Redo returns it.
    script(session, "document.querySelector('#undo').click()")
    changed(session, 5)
    script(session, "document.querySelector('#redo').click()")
    changed(session, 6)
    assert rest()["n"] == {"integerValue": "1"}, "a draft writes nothing"

    # Closing the tab keeps the draft on this computer; opening the document brings it back.
    script(session, "document.querySelector('.tabs .tab.front .tab-close').click()")
    wait_for(session, "return !document.querySelector('.ed-title')", "the editor to close")
    open_document(session)
    changed(session, 6)

    text = review(session)
    for part in ("6 values", "/scratch/desk", "flag", "9007199254740993", "removed", "ship.city",
                 "Salem", "ship.geo", "tags", "still at update time"):
        assert part in text, f"the review does not say {part!r}: {text}"
    assert "zip" not in text, f"an untouched key is listed: {text}"
    commit(session)
    stored = rest()
    assert stored == {
        "n": {"integerValue": "9007199254740993"}, "flag": {"booleanValue": True},
        "ship": {"mapValue": {"fields": {
            "city": {"stringValue": "Salem"}, "zip": {"stringValue": "97205"},
            "geo": {"geoPointValue": {"latitude": 45.52, "longitude": -122.68}}}}},
        "tags": {"arrayValue": {"values": [{"stringValue": "x"}]}},
        "keep": {"doubleValue": 0.5},
    }, stored
    # The grid row it was opened from shows the committed value without a new query.
    script(session, "[...document.querySelectorAll('.tabs .tab button[role=tab]')].find(b => b.textContent.trim() === 'scratch').click()")
    wait_for(session, "return [...document.querySelectorAll('.grid tbody tr')]"
                      ".some(r => r.textContent.includes('9007199254740993'))", "the fresh row")
    script(session, "[...document.querySelectorAll('.tabs .tab button[role=tab]')].pop().click()")
    wait_for(session, "return !!document.querySelector('#start-draft')", "the editor again")
    conflict_flow(session)
    stale_flow(session)
    delete_flow(session)


def conflict_flow(session):
    """Another writer changes the document mid-draft: nothing is written, the two versions are
    shown side by side, and the draft can be carried onto the newer version."""
    script(session, "document.querySelector('#start-draft').click()")
    wait_for(session, "return !!document.querySelector('#review')", "the second draft")
    edit(session, "n", "int64", "5")
    script(session, JS + "$('.ed-name button[aria-label=\"Expand ship\"]')?.click();")
    wait_for(session, JS + "return rows().some(r => r.startsWith('city'))", "the nested field")
    edit(session, "ship.city", "string", "Bend")
    rest("PATCH", {"fields": {"n": {"integerValue": "7"},
                              "ship": {"mapValue": {"fields": {"zip": {"stringValue": "11111"}}}}}},
         "?updateMask.fieldPaths=n&updateMask.fieldPaths=ship.zip")
    review(session)
    script(session, "document.querySelector('#commit').click()")
    table = wait_for(session, "return document.querySelector('#compare')?.textContent",
                     "the comparison")
    for part in ("ship.city", "Bend", "ship.zip", "11111", "Int64 7", "Int64 5"):
        assert part in table, f"the comparison does not show {part!r}: {table}"
    clash = script(session, "return [...document.querySelectorAll('#compare tr.clash td.nm')]"
                            ".map(td => td.textContent)")
    assert clash == ["n"], clash
    after = rest()
    assert after["n"] == {"integerValue": "7"}, "the other writer's value was overwritten"
    assert after["ship"]["mapValue"]["fields"]["city"] == {"stringValue": "Salem"}, after
    assert not script(session, "return !!document.querySelector('#commit')"), "commit offered"
    script(session, "document.querySelector('#carry-over').click()")
    text = wait_for(session, "return document.querySelector('#commit') && "
                             "document.querySelector('#review-dialog').textContent", "the new review")
    assert "2 values" in text and "Int64 7" in text and "zip" not in text, text
    commit(session)
    stored = rest()
    assert stored["n"] == {"integerValue": "5"}, stored
    assert stored["ship"]["mapValue"]["fields"] == {
        "city": {"stringValue": "Bend"}, "zip": {"stringValue": "11111"},
        "geo": {"geoPointValue": {"latitude": 45.52, "longitude": -122.68}}}, stored


def stale_flow(session):
    """A kept draft whose document moved on is offered, not opened; discarding asks first."""
    script(session, "document.querySelector('#start-draft').click()")
    wait_for(session, "return !!document.querySelector('#review')", "the third draft")
    edit(session, "n", "int64", "6")
    changed(session, 1)
    script(session, "document.querySelector('.tabs .tab.front .tab-close').click()")
    wait_for(session, "return !document.querySelector('.ed-title')", "the editor to close")
    rest("PATCH", {"fields": {"keep": {"doubleValue": 0.75}}}, "?updateMask.fieldPaths=keep")
    open_document(session)
    banner = wait_for(session, "return document.querySelector('#stale-draft')?.textContent",
                      "the kept draft's banner")
    assert "older version" in banner and "would write 1 values" in banner, banner
    assert script(session, "return !!document.querySelector('#start-draft')"), "opened by itself"
    script(session, "document.querySelector('#stale-draft button').click()")
    changed(session, 1)
    assert script(session, JS + "return rows().some(r => r.startsWith('keep') && r.includes('0.75'))")
    script(session, "document.querySelector('#discard').click()")
    wait_for(session, "return document.querySelector('#discard-dialog').open", "the discard question")
    assert script(session, "return !!document.querySelector('#review')"), "discarded without asking"
    script(session, "document.querySelector('#discard-go').click()")
    wait_for(session, "return !!document.querySelector('#start-draft')", "the draft to go")
    script(session, "document.querySelector('.tabs .tab.front .tab-close').click()")
    wait_for(session, "return !document.querySelector('.ed-title')", "the editor to close")
    open_document(session)
    time.sleep(0.5)
    assert not script(session, "return !!document.querySelector('#stale-draft')"), "draft not dropped"
    assert rest()["n"] == {"integerValue": "5"}


def seed_pages():
    """120 small documents in `pages`, so there is more than one page of 50 to walk."""
    base = f"projects/demo-emberfield/databases/(default)/documents"
    writes = [{"update": {"name": f"{base}/pages/p{n:03}",
                          "fields": {"n": {"integerValue": str(n)}}}} for n in range(120)]
    # p002 already holds the value the bulk edit will set.
    writes[2]["update"]["fields"]["tag"] = {"stringValue": "x"}
    request = urllib.request.Request(
        f"http://{EMULATOR}/v1/{base}:commit", data=json.dumps({"writes": writes}).encode(),
        method="POST", headers={"authorization": "Bearer owner", "content-type": "application/json"})
    with urllib.request.urlopen(request, timeout=30) as reply:
        assert len(json.load(reply)["writeResults"]) == 120


def paging_flow(session):
    """Next and Previous walk a collection 50 at a time and stop at its end."""
    ids = ("return [...document.querySelectorAll('.grid tbody tr th.idc')]"
           ".map(c => c.textContent.trim())")
    page = lambda first, count: wait_for(  # noqa: E731
        session, f"const got = (() => {{ {ids} }})();"
                 f"return got.length === {count} && got[0] === '{first}' && got", f"the page from {first}")
    script(session, "[...document.querySelectorAll('#collections button.lbl')]"
                    ".find(b => b.textContent.trim() === 'pages').click()")
    first = page("p000", 50)
    assert first[-1] == "p049", first[-1]
    note = script(session, "return document.querySelector('#loaded-note').textContent")
    assert "Page 1" in note and "more may match" in note, note
    assert script(session, "return document.querySelector('#page-prev').disabled")
    script(session, "document.querySelector('#page-next').click()")
    assert page("p050", 50)[-1] == "p099"
    script(session, "document.querySelector('#page-next').click()")
    assert page("p100", 20)[-1] == "p119"
    note = script(session, "return document.querySelector('#loaded-note').textContent")
    assert "Page 3" in note and "end of results" in note, note
    assert script(session, "return document.querySelector('#page-next').disabled")
    script(session, "document.querySelector('#page-prev').click()")
    assert page("p050", 50)[-1] == "p099"


def page_doc(doc, method="GET", body=None, query=""):
    """Read or write one document of `pages` directly; None if it does not exist."""
    data = None if body is None else json.dumps(body).encode()
    url = SCRATCH.replace("scratch/desk", f"pages/{doc}") + query
    request = urllib.request.Request(
        url, data=data, method=method,
        headers={"authorization": "Bearer owner", "content-type": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=30) as reply:
            return json.load(reply).get("fields", {})
    except urllib.error.HTTPError as error:
        assert error.code == 404, error
        return None


def confirm_bulk(session, phrase, result):
    """Type the confirmation, run, and wait for the result line."""
    assert script(session, "return document.querySelector('#bulk-go').disabled"), "armed too soon"
    script(session, JS + f"set('#bulk-confirm', '{phrase}');")
    wait_for(session, "return !document.querySelector('#bulk-go').disabled", f"'{phrase}' to arm")
    script(session, "document.querySelector('#bulk-go').click()")
    text = wait_for(session, "return document.querySelector('#bulk-result')?.textContent",
                    "the bulk result")
    assert result in text, text


def bulk_flow(session):
    """Bulk edit, its revert, and bulk delete on four ticked rows of `pages`, with one document
    changed before the dry run and one after it."""
    summary = "return document.querySelector('#bulk-summary')?.textContent"
    rows = "return document.querySelector('#bulk-rows')?.textContent"
    script(session, "document.querySelector('#page-prev').click()")
    wait_for(session, "return [...document.querySelectorAll('.grid tbody tr th.idc')][0]"
                      "?.textContent.trim() === 'p000'", "the first page")
    script(session, """[...document.querySelectorAll('.grid tbody tr')]
        .filter(r => ['p000', 'p001', 'p002', 'p003'].includes(r.querySelector('th.idc').textContent.trim()))
        .forEach(r => r.querySelector('td.selc input').click());""")
    wait_for(session, "return document.querySelector('.selection-tray')?.textContent"
                      ".includes('4 selected')", "four ticked rows")
    page_doc("p001", "PATCH", {"fields": {"n": {"integerValue": "1001"}}}, "?updateMask.fieldPaths=n")
    script(session, "document.querySelector('#bulk-edit').click()")
    wait_for(session, "return !!document.querySelector('#bulk-field')", "the bulk setup")
    script(session, JS + "set('#bulk-field', '__x'); $('#bulk-dry').click();")
    wait_for(session, "return document.querySelector('#bulk-dialog .err-text')?.textContent"
                      ".includes('reserved')", "the reserved name refusal")
    script(session, JS + "set('#bulk-field', 'tag'); set('#bulk-value', 'x'); $('#bulk-dry').click();")
    text = wait_for(session, summary, "the dry run")
    assert "2 of 4 will change" in text, text
    listed = script(session, rows)
    for part in ("not there → String x", "already has this value", "changed on the server since listed"):
        assert part in listed, f"the dry run does not say {part!r}: {listed}"
    assert page_doc("p000").get("tag") is None, "the dry run wrote"
    # p003 changes after the dry run: its write must be refused, p000's applied.
    page_doc("p003", "PATCH", {"fields": {"n": {"integerValue": "1003"}}}, "?updateMask.fieldPaths=n")
    confirm_bulk(session, "update 2", "1 updated, 1 not written, 0 with no answer")
    assert page_doc("p000") == {"n": {"integerValue": "0"}, "tag": {"stringValue": "x"}}
    assert page_doc("p003") == {"n": {"integerValue": "1003"}}, "a refused write changed p003"
    assert page_doc("p001") == {"n": {"integerValue": "1001"}}, "a left-out document was written"
    assert "Changed on the server after the dry run" in script(session, rows)

    script(session, "document.querySelector('#bulk-revert').click()")
    text = wait_for(session, summary, "the revert's dry run")
    assert "1 of 1 will change" in text, text
    assert "String x → removed" in script(session, rows)
    confirm_bulk(session, "update 1", "1 updated, 0 not written")
    assert page_doc("p000") == {"n": {"integerValue": "0"}}, "the revert did not put it back"
    script(session, "document.querySelector('#bulk-close').click()")

    # Three rows are still ticked. Two of them changed since they were listed and are left out.
    wait_for(session, "return document.querySelector('.selection-tray')?.textContent"
                      ".includes('3 selected')", "three ticked rows")
    script(session, "document.querySelector('#bulk-delete').click()")
    text = wait_for(session, summary, "the delete's dry run")
    assert "1 of 3 will be deleted" in text and "Subcollections" in text, text
    confirm_bulk(session, "delete 1", "1 deleted, 0 not written")
    assert page_doc("p002") is None, "p002 is still on the server"
    assert page_doc("p001") is not None and page_doc("p003") is not None, "a left-out document went"
    script(session, "document.querySelector('#bulk-close').click()")
    listed = script(session, "return [...document.querySelectorAll('.grid tbody tr th.idc')]"
                             ".slice(0, 3).map(c => c.textContent.trim())")
    assert listed == ["p000", "p001", "p003"], listed


def go(session, label):
    """Follow a link of the left navigation."""
    script(session, "[...document.querySelectorAll('.side .regions a')]"
                    f".find(a => a.textContent.trim() === '{label}').click()")
    wait_for(session, "return document.querySelector('.side .regions a[aria-current=page]')"
                      f"?.textContent.trim() === '{label}'", f"the {label} page")


SQL_TEXT = ("return [...document.querySelectorAll('.cm-content .cm-line')]"
            ".map(l => l.textContent).join('\\n')")


def type_sql(session, sql):
    """Replace the editor's text by typing, as a person would: select all, then type."""
    script(session, "const c = document.querySelector('.cm-content'); c.focus();"
                    "document.execCommand('selectAll');")
    time.sleep(0.3)
    box = call("POST", f"/session/{session}/element",
               {"using": "css selector", "value": ".cm-content"})
    call("POST", f"/session/{session}/element/{next(iter(box.values()))}/value",
         {"text": sql})
    for _ in range(40):
        held = script(session, SQL_TEXT)
        if held == sql:
            return
        time.sleep(0.25)
    raise SystemExit(f"FAIL: typed {sql!r}, the editor holds {held!r}")


def builder_flow(session):
    """The builder writes the SQL the editor shows, names what is missing, runs, exports SDK
    code, and leaves alone a query it cannot show."""
    def sql_is(want):
        for _ in range(40):
            held = script(session, SQL_TEXT)
            if held == want:
                return
            time.sleep(0.25)
        boxes = script(session, "return [document.querySelector('#b-path')?.value, "
                                "document.querySelector('#b-refusal')?.textContent, "
                                "document.querySelector('#b-problems')?.textContent]")
        raise SystemExit(f"FAIL: the editor holds {held!r}, not {want!r}; builder: {boxes}")

    script(session, JS + "set('#b-path', 'pages');")
    sql_is("SELECT * FROM pages")
    script(session, "document.querySelector('#b-add-cond').click()")
    wait_for(session, "return !!document.querySelector('.b-cond .b-field')", "a condition row")
    script(session, JS + "set('.b-cond .b-field', 'n'); set('.b-cond .b-op', '>=', 'change');"
                         "set('.b-cond .b-kind', 'int64', 'change');")
    missing = wait_for(session, "return document.querySelector('#b-problems')?.textContent",
                       "the missing value to be named")
    assert "Condition 1" in missing and "whole number" in missing, missing
    # An unfinished form leaves the last complete query: here, the comparison with an empty
    # string that stood before the type was changed.
    sql_is("SELECT * FROM pages WHERE n >= ''")
    script(session, JS + "set('.b-cond .b-value', '100');")
    sql_is("SELECT * FROM pages WHERE n >= 100")
    script(session, "document.querySelector('#b-add-sort').click()")
    wait_for(session, "return !!document.querySelector('.b-sort-field')", "a sort row")
    script(session, JS + "set('.b-sort-field', 'n'); set('.b-sort-dir', 'Descending', 'change');"
                         "set('#b-limit', '3');")
    built = "SELECT * FROM pages WHERE n >= 100 ORDER BY n DESC LIMIT 3"
    sql_is(built)
    script(session, "document.querySelector('.query-bar .btn.primary').click()")
    # The bulk flow's other writer left n = 1003 in p003 and 1001 in p001.
    wait_for(session, "return [...document.querySelectorAll('.grid tbody tr th.idc')]"
                      ".map(c => c.textContent.trim()).join() === 'p003,p001,p119'",
             "the built query's three rows")
    facts = script(session, "return document.querySelector('#run-facts')?.textContent")
    for part in (built, "3, written in the query", "3 documents", "client-measured",
                 "not reported. No estimate is shown."):
        assert part in facts, f"run details lack {part!r}: {facts}"
    recent = script(session, "return document.querySelector('#recent-runs .rr-row')?.textContent")
    assert "3 returned" in recent and built in recent, recent
    assert not script(session, "return !!document.querySelector('#run-stale')")
    script(session, "document.querySelector('#sdk-export').click()")
    code = wait_for(session, "return document.querySelector('#sdk-code')?.textContent", "SDK code")
    for part in ('collection(db, "pages")', 'where("n", ">=", 100)', 'orderBy("n", "desc")', "limit(3)"):
        assert part in code, f"the SDK code lacks {part}: {code}"
    script(session, "document.querySelector('#sdk-dialog').close()")

    # Text typed in the editor fills the boxes; text the boxes cannot hold is left as it is.
    type_sql(session, "SELECT * FROM orders WHERE status = 'paid' LIMIT 9")
    boxes = wait_for(session, """
        const v = (s) => document.querySelector(s)?.value;
        const got = [v('#b-path'), v('.b-cond .b-field'), v('.b-cond .b-op'), v('.b-cond .b-kind'),
                     v('.b-cond .b-value'), v('#b-limit')];
        return got[5] === '9' && got;""", "the boxes to follow the typed query")
    assert boxes == ["orders", "status", "==", "string", "paid", "9"], boxes
    assert script(session, "return !!document.querySelector('#run-stale')"), "no edited-since-run mark"
    counted = "SELECT COUNT(*) FROM pages"
    type_sql(session, counted)
    refusal = wait_for(session, "return document.querySelector('#b-refusal')?.textContent",
                       "the builder to say it cannot show an aggregate")
    assert "aggregates" in refusal and "nothing was converted" in refusal, refusal
    sql_is(counted)


def workspace_flow(session):
    """Activity lists what the earlier flows wrote; a query is saved, run and deleted; the
    emulator's Indexes page says there is nothing to list. No navigation entry is a dead end."""
    dead = script(session, "return [...document.querySelectorAll('.side .regions a')]"
                           ".filter(a => a.getAttribute('aria-disabled') === 'true').length")
    assert dead == 0, f"{dead} navigation entries lead nowhere"
    go(session, "Activity")
    kinds = script(session, "return [...document.querySelectorAll('.act-entry summary .chip')]"
                            ".map(c => c.textContent.trim())")
    assert kinds[:3] == ["Bulk delete", "Bulk revert", "Bulk field edit"], kinds
    for kind in ("Document editor", "Delete document", "Restore after delete"):
        assert kind in kinds, f"no {kind} entry in {kinds}"
    edit_entry = script(session, """
        const e = [...document.querySelectorAll('.act-entry')]
            .find(e => e.querySelector('.chip').textContent.trim() === 'Bulk field edit');
        return e.textContent.replace(/\\s+/g, ' ');""")
    for part in ("/pages/p000", "tag", "not there", "String x"):
        assert part in edit_entry, f"the bulk edit entry lacks {part!r}: {edit_entry}"
    script(session, JS + "set('#act-find', 'no-such-document');")
    wait_for(session, "return document.querySelector('#act-empty')?.textContent"
                      ".includes('matches the current filter')", "the empty filter note")

    go(session, "Query Studio")
    sql = "SELECT * FROM pages WHERE n >= 100 LIMIT 7"
    builder_flow(session)
    type_sql(session, sql)
    wait_for(session, "return !document.querySelector('#save-query').disabled", "a query to save")
    script(session, "document.querySelector('#save-query').click()")
    script(session, JS + "set('#save-name', 'Late pages'); $('#save-go').click();")
    wait_for(session, "return document.querySelector('#saved-as')?.textContent.includes('Late pages')",
             "the saved mark")
    go(session, "Saved queries")
    listed = wait_for(session, "return document.querySelector('#saved-list')?.textContent", "the saved list")
    assert "Late pages" in listed and sql in listed, listed
    script(session, "[...document.querySelectorAll('#saved-list button')]"
                    ".find(b => b.textContent.trim() === 'Run').click()")
    wait_for(session, "return [...document.querySelectorAll('.grid tbody tr th.idc')]"
                      ".map(c => c.textContent.trim()).join() === "
                      "'p100,p101,p102,p103,p104,p105,p106'", "the saved query's seven rows")
    go(session, "Saved queries")
    script(session, "document.querySelector('#saved-list button[aria-label^=Delete]').click()")
    wait_for(session, "return !!document.querySelector('#saved-empty')", "an empty saved list")

    go(session, "Indexes")
    wait_for(session, "return document.querySelector('#idx-note')?.textContent"
                      ".includes('emulator keeps no indexes')", "the emulator's index note")
    go(session, "Explorer")


def sub(method="GET", body=None):
    """Read or write a document in a subcollection of the scratch document."""
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(
        SCRATCH + "/notes/first", data=data, method=method,
        headers={"authorization": "Bearer owner", "content-type": "application/json"})
    with urllib.request.urlopen(request, timeout=30) as reply:
        return json.load(reply).get("fields", {})


def exists():
    try:
        rest()
        return True
    except urllib.error.HTTPError as error:
        assert error.code == 404, error
        return False


def delete_flow(session):
    """Delete the scratch document: only with its ID typed, its subcollection stays, and Undo
    puts the same fields back."""
    sub("PATCH", {"fields": {"kept": {"booleanValue": True}}})
    before = rest()
    script(session, "document.querySelector('#delete-open').click()")
    words = wait_for(session, JS + "const t = $('#delete-subs').textContent;"
                                   "return $('#delete-dialog').open && !t.includes('Listing') && t",
                     "the delete dialog")
    assert "Its subcollection is not deleted: notes" in words, words
    assert script(session, "return document.querySelector('#delete-go').disabled")
    script(session, JS + "set('#delete-confirm', 'Desk');")
    time.sleep(0.3)
    assert script(session, "return document.querySelector('#delete-go').disabled"), "wrong case"
    assert exists()
    script(session, JS + "set('#delete-confirm', 'desk');")
    wait_for(session, "return !document.querySelector('#delete-go').disabled", "delete enabled")
    script(session, "document.querySelector('#delete-go').click()")
    toast = wait_for(session, "const t = document.querySelector('.toast')?.textContent;"
                              "return t && t.includes('Deleted') && t", "the delete")
    assert "Deleted /scratch/desk" in toast and "Its subcollection was not deleted" in toast, toast
    assert not exists(), "the document is still on the server"
    assert sub() == {"kept": {"booleanValue": True}}, "the subcollection document was deleted"
    gone = script(session, """
        return {editor: !!document.querySelector('.ed-title'),
                row: [...document.querySelectorAll('.grid tbody tr')].some(r => r.textContent.includes('desk'))};""")
    assert gone == {"editor": False, "row": False}, gone
    script(session, "document.querySelector('#undo-delete').click()")
    toast = wait_for(session, "const t = document.querySelector('.toast')?.textContent;"
                              "return t && t.includes('Restored') && t", "the undo")
    assert "created and updated times are new" in toast, toast
    assert rest() == before, "the restored fields differ"
    assert script(session, "return [...document.querySelectorAll('.grid tbody tr')]"
                           ".some(r => r.textContent.includes('desk'))"), "the row did not return"


def main():
    binary = sys.argv[1]
    shot = sys.argv[2] if len(sys.argv) > 2 else None
    # A fresh data directory, and a gcloud directory with nothing in it, so the run starts as a new
    # user would and never touches a real Google credential on this machine.
    fresh = tempfile.mkdtemp(prefix="ef-check-")
    env = {"XDG_DATA_HOME": fresh, "CLOUDSDK_CONFIG": fresh + "/no-gcloud",
           "GOOGLE_APPLICATION_CREDENTIALS": ""}
    seed_pages()
    # The editor's document, put back to a known state. The seeded collections are not edited.
    rest("PATCH", {"fields": {
        "n": {"integerValue": "1"}, "note": {"stringValue": "a"}, "keep": {"doubleValue": 0.5},
        "ship": {"mapValue": {"fields": {"city": {"stringValue": "Portland"},
                                         "zip": {"stringValue": "97205"}}}}}})
    driver = subprocess.Popen(["tauri-driver", "--port", str(PORT)], env={**os.environ, **env},
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        time.sleep(1)
        session = call("POST", "/session", {"capabilities": {"alwaysMatch": {
            "tauri:options": {"application": binary}}}})["sessionId"]
        found = wait_for(session, "return document.querySelector('.emulator-item')?.textContent",
                         "a detected emulator on the onboarding screen")
        assert "demo-emberfield" in found, found
        assert script(session, "return document.body.textContent.includes('No Google credential was found')")
        script(session, "document.querySelector('.emulator-item button').click()")
        wait_for(session, "return document.querySelectorAll('#collections button.lbl').length >= 3",
                 "the collection list")
        script(session, "[...document.querySelectorAll('#collections button.lbl')]"
                        ".find(b => b.textContent.trim() === 'orders').click()")
        wait_for(session, "return document.querySelectorAll('.grid tbody tr').length === 5",
                 "five order rows")
        # The design's frame: a tab for the collection, and its fonts loaded from the bundle.
        frame = script(session, """
            return {tab: document.querySelector('.tabs .tab.front')?.textContent.trim(),
                    inter: document.fonts.check('13px Inter'),
                    mono: document.fonts.check('12px "JetBrains Mono"')};""")
        assert frame == {"tab": "orders", "inter": True, "mono": True}, frame
        script(session, "document.querySelector('#row-2').click()")
        wait_for(session, "return document.querySelector('.inspect-path')?.textContent",
                 "the inspector")
        facts = script(session, """
            const cell = (r, c) => document.querySelector(`#row-${r}`).children[c].textContent;
            const head = [...document.querySelectorAll('.grid thead th')].map(t => t.querySelector('.sortbtn .mono')?.textContent ?? t.textContent);
            const col = (name) => head.indexOf(name);
            return {
              head,
              missing: cell(0, col('updatedAt')), nul: cell(1, col('status')),
              empty: cell(2, col('customerId')), fals: cell(2, col('gift')),
              zero: cell(1, col('total')), nan: cell(0, col('total')),
              big: cell(4, col('sequence')), dot: cell(4, col('a.b')),
              path: document.querySelector('.inspect-path').textContent,
              writers: [...document.querySelectorAll('button:not(:disabled)')].map(b => b.textContent.trim())
                  .filter(t => /save|delete|edit|create|write/i.test(t)),
              tauri: !!window.__TAURI__,
            };""")
        expect = {"missing": "— Missing", "nul": "null", "empty": '""', "fals": "false",
                  "zero": "0.0", "nan": "NaN", "big": "9223372036854775807", "dot": "dot",
                  "path": "/orders/ord_7A31E", "writers": ["Open editor"], "tauri": True}
        for key, want in expect.items():
            assert facts[key] == want, f"{key}: got {facts[key]!r}, want {want!r}"
        if shot:
            png = call("GET", f"/session/{session}/screenshot")
            with open(shot, "wb") as out:
                out.write(base64.b64decode(png))
        editor_flow(session)
        paging_flow(session)
        bulk_flow(session)
        workspace_flow(session)
        # G1.4: an appearance choice survives a restart of the app.
        script(session, """
            [...document.querySelectorAll('.regions a')].find(a => a.textContent.includes('Settings')).click();""")
        wait_for(session, "return !!document.querySelector('#pref-density')", "the settings page")
        script(session, """
            const pick = (id, v) => { const s = document.getElementById(id);
                s.value = v; s.dispatchEvent(new Event('change', {bubbles: true})); };
            pick('pref-theme', 'dark'); pick('pref-density', 'compact');""")
        time.sleep(1)
        call("DELETE", f"/session/{session}")
        session = call("POST", "/session", {"capabilities": {"alwaysMatch": {
            "tauri:options": {"application": binary}}}})["sessionId"]
        kept = wait_for(session, "return document.documentElement.dataset.density ? "
                                 "{...document.documentElement.dataset} : null",
                        "the saved appearance after a restart")
        assert kept == {"theme": "dark", "density": "compact"}, kept
        call("DELETE", f"/session/{session}")
        print("PASS desktop: emulator found, connected, 5 rows, typed cells distinct, "
              "draft with every edit kind, undo and a kept draft committed by path, "
              "conflict wrote nothing and was carried over, stale draft offered, "
              "delete needed the typed ID, left the subcollection and was undone, "
              "120 documents paged 50, 50, 20 and back, "
              "bulk edit skipped moved documents, reported a conflict and reverted, "
              "bulk delete removed only what the dry run showed, "
              "activity listed every write, the builder wrote, ran and exported a query and left an aggregate alone, "
              "run details and recent runs shown, "
              "a query was saved, run and deleted, no dead navigation, "
              "appearance kept across a restart")
    finally:
        driver.terminate()


if __name__ == "__main__":
    main()
