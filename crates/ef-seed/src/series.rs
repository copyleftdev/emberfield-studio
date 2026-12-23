//! Time series: sensor readings and an audit log, where order and timestamps matter.

use crate::company::person;
use crate::rng::Rng;
use crate::words::CITIES;
use crate::{Ctx, DAY, Doc, Family, NOW, doc, geo, int, map, real, s, time, time_nanos};
use ef_value::{Timestamp, Value};

pub(crate) fn families() -> Vec<Family> {
    vec![
        Family {
            name: "sensors",
            purpose: "Readings every five minutes under each sensor, with the time as the \
                      document ID. Values are doubles with the odd NaN, null or missing reading, \
                      and timestamps keep nanoseconds.",
            build: sensors,
        },
        Family {
            name: "auditLog",
            purpose: "An append-only log whose IDs sort by time, with `before` and `after` maps \
                      of different shapes: the classic diff view.",
            build: audit,
        },
    ]
}

fn sensors(ctx: &Ctx) -> Vec<Doc> {
    let mut out = Vec::new();
    for number in 0..ctx.scale.sensors {
        let mut rng = Rng::of("sensor", number);
        let (_, _, lat, lon) = CITIES.get(number % CITIES.len()).copied().unwrap_or_default();
        let id = format!("sensors/sensor_{number:03}");
        let kind = rng.pick(&["temperature", "humidity", "door", "vibration"]);
        out.push(doc(
            id.clone(),
            [
                ("kind", s(kind)),
                (
                    "unit",
                    s(match kind {
                        "temperature" => "°C",
                        "humidity" => "%",
                        "door" => "",
                        _ => "mm/s",
                    }),
                ),
                ("location", geo(lat, lon)),
                ("installedAt", time(NOW - rng.between(30, 900) * DAY)),
                ("calibration", map([("offset", Value::Double(rng.unit() - 0.5)), ("gain", Value::Double(1.0)), ("by", s(&person(number + 500)))])),
            ],
        ));
        for reading in 0..ctx.scale.readings {
            let at = NOW - i64::try_from(reading).unwrap_or(0) * 300;
            let label = Timestamp::new(at, 0).map(|t| t.to_string()).unwrap_or_default();
            let wave = (real(i64::try_from(reading).unwrap_or(0)) / 12.0).sin() * 4.0;
            let mut fields = crate::map_of([("at", time_nanos(at, u32::try_from(rng.below(1_000_000_000)).unwrap_or(0))), ("quality", s(rng.pick_skewed(&["good", "good", "good", "suspect", "bad"])))]);
            // A sensor that failed reports NaN; one that was off reports null; a lost packet
            // leaves no value at all.
            match rng.below(100) {
                0 => drop(fields.insert("value".to_owned(), Value::Double(f64::NAN))),
                1 => drop(fields.insert("value".to_owned(), Value::Null)),
                2 => {}
                _ => drop(fields.insert("value".to_owned(), Value::Double(18.0 + wave + rng.unit()))),
            }
            out.push(Doc { path: format!("{id}/readings/{label}"), fields });
        }
    }
    out
}

fn audit(ctx: &Ctx) -> Vec<Doc> {
    let mut out = Vec::new();
    for number in 0..ctx.scale.audit {
        let mut rng = Rng::of("audit", number);
        let at = NOW - i64::try_from(ctx.scale.audit - number).unwrap_or(0) * 211;
        let action = rng.pick(&["order.update", "order.refund", "member.invite", "member.remove", "product.price", "settings.change"]);
        let (before, after) = match action {
            "product.price" => (map([("priceCents", int(1000 + rng.below(9000)))]), map([("priceCents", int(1000 + rng.below(9000))), ("reason", s("promotion"))])),
            "member.remove" => (map([("role", s("editor"))]), Value::Null),
            "member.invite" => (Value::Null, map([("role", s("viewer")), ("email", s("new.person@example.com"))])),
            _ => (map([("status", s("paid"))]), map([("status", s("refunded")), ("note", Value::Null)])),
        };
        out.push(doc(
            format!("auditLog/{at:011}-{number:06}"),
            [
                ("action", s(action)),
                ("actor", ctx.reference(&format!("organizations/org_{:03}/members/m_000", rng.below(ctx.scale.orgs)))),
                ("target", s(&format!("orders/ord_{:06}", rng.below(ctx.scale.orders)))),
                ("ip", s(&format!("198.51.100.{}", rng.below(255)))),
                ("at", time(at)),
                ("before", before),
                ("after", after),
            ],
        ));
    }
    out
}
