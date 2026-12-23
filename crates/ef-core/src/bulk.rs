//! Deciding, document by document, what a bulk edit or bulk delete would do, from a fresh read
//! of each document: the dry run. Nothing here talks to a server.

use crate::draft::same;
use ef_value::{Fields, Value};

/// A document as a fresh read found it.
#[derive(Debug, Clone, Copy)]
pub struct Fresh<'a> {
    /// Its fields.
    pub fields: &'a Fields,
    /// Its `update_time`.
    pub update_time: Option<&'a str>,
}

/// What the dry run found for one document.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// The field would change from `before` to `after` (`None`: not there, or removed).
    Write {
        /// The value now.
        before: Option<Value>,
        /// The value after the write.
        after: Option<Value>,
    },
    /// The document would be deleted.
    Delete,
    /// The field already holds the value (or is already absent): nothing to write.
    Same,
    /// The document changed after the version the person was looking at. Left out.
    Moved,
    /// The document no longer exists. Left out.
    Gone,
}

impl Verdict {
    /// Whether this document is part of the run.
    #[must_use]
    pub const fn included(&self) -> bool {
        matches!(self, Self::Write { .. } | Self::Delete)
    }
}

/// The value under `keys`, going through maps only.
#[must_use]
pub fn at<'a>(fields: &'a Fields, keys: &[String]) -> Option<&'a Value> {
    let (first, rest) = keys.split_first()?;
    let mut value = fields.get(first)?;
    for key in rest {
        let Value::Map(inner) = value else {
            return None;
        };
        value = inner.get(key)?;
    }
    Some(value)
}

/// What setting the value under `keys` to `target` (`None`: removing it) would do to a document
/// last seen at `seen_time`.
#[must_use]
pub fn check_edit(
    keys: &[String],
    target: Option<&Value>,
    seen_time: Option<&str>,
    fresh: Option<Fresh<'_>>,
) -> Verdict {
    let Some(fresh) = fresh else {
        return Verdict::Gone;
    };
    if fresh.update_time != seen_time {
        return Verdict::Moved;
    }
    let before = at(fresh.fields, keys);
    let unchanged = match (before, target) {
        (None, None) => true,
        (Some(before), Some(target)) => same(before, target),
        _ => false,
    };
    if unchanged {
        Verdict::Same
    } else {
        Verdict::Write {
            before: before.cloned(),
            after: target.cloned(),
        }
    }
}

/// What deleting a document last seen at `seen_time` would do.
#[must_use]
pub fn check_delete(seen_time: Option<&str>, fresh_time: Option<Option<&str>>) -> Verdict {
    match fresh_time {
        None => Verdict::Gone,
        Some(time) if time != seen_time => Verdict::Moved,
        Some(_) => Verdict::Delete,
    }
}

/// What a read found after a write whose answer never came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settled {
    /// The document is as the write would have left it.
    Applied,
    /// The document is still at the version the write was planned against: not applied.
    NotApplied,
    /// The document is neither: someone else changed or removed it. Look at it.
    Unclear,
}

/// Settle a write of unknown outcome, planned against `base_time`, from a fresh read.
#[must_use]
pub fn settle(
    verdict: &Verdict,
    keys: &[String],
    base_time: Option<&str>,
    fresh: Option<Fresh<'_>>,
) -> Settled {
    match (verdict, fresh) {
        (Verdict::Delete, None) => Settled::Applied,
        (_, Some(fresh)) if fresh.update_time == base_time => Settled::NotApplied,
        (Verdict::Write { after, .. }, Some(fresh)) => {
            let holds = match (at(fresh.fields, keys), after) {
                (None, None) => true,
                (Some(now), Some(after)) => same(now, after),
                _ => false,
            };
            if holds {
                Settled::Applied
            } else {
                Settled::Unclear
            }
        }
        _ => Settled::Unclear,
    }
}

#[cfg(test)]
mod tests {
    use super::{Fresh, Settled, Verdict, at, check_delete, check_edit, settle};
    use ef_value::{Fields, Value};

    fn doc(status: &str) -> Fields {
        let mut ship = Fields::new();
        drop(ship.insert("carrier".into(), Value::String("ups".into())));
        let mut fields = Fields::new();
        drop(fields.insert("status".into(), Value::String(status.into())));
        drop(fields.insert("ship".into(), Value::Map(ship)));
        fields
    }

    fn keys(path: &[&str]) -> Vec<String> {
        path.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_dry_run_sorts_documents_into_change_same_moved_and_gone() {
        let fields = doc("paid");
        let fresh = |time| {
            Some(Fresh {
                fields: &fields,
                update_time: Some(time),
            })
        };
        let paid = Value::String("paid".into());
        let done = Value::String("done".into());
        let status = keys(&["status"]);
        assert_eq!(
            check_edit(&status, Some(&done), Some("t1"), fresh("t1")),
            Verdict::Write {
                before: Some(paid.clone()),
                after: Some(done.clone())
            }
        );
        assert_eq!(
            check_edit(&status, Some(&paid), Some("t1"), fresh("t1")),
            Verdict::Same
        );
        assert_eq!(
            check_edit(&status, Some(&done), Some("t1"), fresh("t2")),
            Verdict::Moved
        );
        assert_eq!(
            check_edit(&status, Some(&done), Some("t1"), None),
            Verdict::Gone
        );
        // A nested key, a key that is not there, and removing.
        let carrier = keys(&["ship", "carrier"]);
        assert_eq!(at(&fields, &carrier), Some(&Value::String("ups".into())));
        assert_eq!(
            check_edit(&keys(&["ship", "x"]), None, Some("t1"), fresh("t1")),
            Verdict::Same
        );
        assert_eq!(
            check_edit(&carrier, None, Some("t1"), fresh("t1")),
            Verdict::Write {
                before: Some(Value::String("ups".into())),
                after: None
            }
        );
        // The same number as another type is a change.
        let one = Value::Integer(1);
        let mut typed = Fields::new();
        drop(typed.insert("n".into(), Value::Double(1.0)));
        let typed_fresh = Some(Fresh {
            fields: &typed,
            update_time: Some("t1"),
        });
        assert!(check_edit(&keys(&["n"]), Some(&one), Some("t1"), typed_fresh).included());

        assert_eq!(check_delete(Some("t1"), Some(Some("t1"))), Verdict::Delete);
        assert_eq!(check_delete(Some("t1"), Some(Some("t2"))), Verdict::Moved);
        assert_eq!(check_delete(Some("t1"), None), Verdict::Gone);
    }

    #[test]
    fn a_write_with_no_answer_is_settled_only_by_what_a_read_shows() {
        let status = keys(&["status"]);
        let planned = Verdict::Write {
            before: None,
            after: Some(Value::String("done".into())),
        };
        let (old, new, other) = (doc("paid"), doc("done"), doc("void"));
        let fresh = |fields, time| {
            Some(Fresh {
                fields,
                update_time: Some(time),
            })
        };
        assert_eq!(
            settle(&planned, &status, Some("t1"), fresh(&old, "t1")),
            Settled::NotApplied
        );
        assert_eq!(
            settle(&planned, &status, Some("t1"), fresh(&new, "t2")),
            Settled::Applied
        );
        assert_eq!(
            settle(&planned, &status, Some("t1"), fresh(&other, "t2")),
            Settled::Unclear
        );
        assert_eq!(
            settle(&planned, &status, Some("t1"), None),
            Settled::Unclear
        );
        assert_eq!(
            settle(&Verdict::Delete, &[], Some("t1"), None),
            Settled::Applied
        );
        assert_eq!(
            settle(&Verdict::Delete, &[], Some("t1"), fresh(&old, "t1")),
            Settled::NotApplied
        );
        assert_eq!(
            settle(&Verdict::Delete, &[], Some("t1"), fresh(&old, "t2")),
            Settled::Unclear
        );
    }
}
