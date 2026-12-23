//! The business: organizations, customers, the catalogue, stores, warehouses, orders, shipments.

use crate::rng::Rng;
use crate::words::{CARRIERS, CATEGORIES, CITIES, COLORS, CURRENCIES, FAMILY, GIVEN, PHRASES, SIZES, WAREHOUSES};
use crate::{Ctx, DAY, Doc, Family, NOW, doc, geo, int, map, real, s, strings, time, time_nanos};
use ef_value::Value;

pub(crate) fn families() -> Vec<Family> {
    vec![
        Family {
            name: "organizations",
            purpose: "Tenants with members, sessions, invoices and invoice lines: three levels of \
                      subcollections, soft-deleted records (`deletedAt`), references between \
                      documents, and maps inside maps.",
            build: organizations,
        },
        Family {
            name: "customers",
            purpose: "People with addresses and payment methods. Names in several scripts. \
                      `orderCount` and `lifetimeCents` agree with the orders collection, so sums \
                      can be checked against it.",
            build: customers,
        },
        Family {
            name: "products",
            purpose: "A catalogue whose `attributes` map differs by category (sparse columns), \
                      with variants, per-warehouse inventory three levels down, reviews, a small \
                      vector on every product, and prices as both integer cents and doubles.",
            build: products,
        },
        Family {
            name: "stores and warehouses",
            purpose: "Places on the globe (both hemispheres, near the antimeridian). Stores have \
                      `reviews` too, so the `reviews` collection group spans two parents. \
                      Warehouses go four levels deep: zones, bins, counts.",
            build: places,
        },
        Family {
            name: "orders",
            purpose: "The large collection, for paging, bulk work and live updates. A few \
                      customers place most orders. Fields come and go (`gift`, `notes`, \
                      `coupon`); `total` is an integer on most orders and a double on some. \
                      `items` and `events` subcollections; `events` is shared with shipments.",
            build: orders,
        },
        Family {
            name: "shipments",
            purpose: "Deliveries with tracking events that carry locations and times; `events` \
                      shares its ID with the one under orders.",
            build: shipments,
        },
    ]
}

/// The name of person `number`.
pub(crate) fn person(number: usize) -> String {
    let mut rng = Rng::of("person", number);
    format!("{} {}", rng.pick(GIVEN), rng.pick(FAMILY))
}

/// The customer who placed order `order`: a few customers place most of them.
pub(crate) fn customer_of(ctx: &Ctx, order: usize) -> usize {
    Rng::of("order-customer", order).skewed(ctx.scale.customers)
}

/// The line items of order `order`: product number, quantity, unit price in cents.
pub(crate) fn lines_of(ctx: &Ctx, order: usize) -> Vec<(usize, usize, usize)> {
    let mut rng = Rng::of("order-lines", order);
    let count = 1 + rng.skewed(5);
    (0..count)
        .map(|_| {
            let product = rng.skewed(ctx.scale.products);
            (product, 1 + rng.skewed(4), price_of(product))
        })
        .collect()
}

/// The price of product `product` in cents.
pub(crate) fn price_of(product: usize) -> usize {
    900 + Rng::of("price", product).skewed(600) * 100 + 99
}

/// The total of order `order` in cents.
pub(crate) fn total_of(ctx: &Ctx, order: usize) -> usize {
    lines_of(ctx, order).iter().map(|(_, qty, cents)| qty * cents).sum()
}

fn organizations(ctx: &Ctx) -> Vec<Doc> {
    let mut out = Vec::new();
    for number in 0..ctx.scale.orgs {
        let mut rng = Rng::of("org", number);
        let id = format!("organizations/org_{number:03}");
        let (city, country, _, _) = CITIES.get(rng.below(CITIES.len())).copied().unwrap_or_default();
        let members = 2 + rng.skewed(60);
        out.push(doc(
            id.clone(),
            [
                ("name", s(&format!("{} {} Outfitters", rng.pick(FAMILY), city))),
                ("plan", s(rng.pick_skewed(&["free", "team", "business", "enterprise"]))),
                ("seats", int(members)),
                ("createdAt", time(NOW - rng.between(30, 1500) * DAY)),
                ("owner", ctx.reference(&format!("{id}/members/m_000"))),
                ("features", strings(&["sso", "audit", "exports"].map(|f| f).iter().copied().take(rng.below(4)).collect::<Vec<_>>())),
                ("suspended", Value::Boolean(rng.chance(50))),
                ("deletedAt", if rng.chance(80) { time(NOW - rng.between(1, 90) * DAY) } else { Value::Null }),
                (
                    "billing",
                    map([
                        ("currency", s(rng.pick(CURRENCIES))),
                        ("taxId", if rng.chance(400) { Value::Null } else { s(&format!("TX-{:07}", rng.below(9_999_999))) }),
                        ("address", map([("city", s(city)), ("country", s(country)), ("lines", strings(&["1 Example Way", ""]))])),
                    ]),
                ),
                ("limits", map([("documents", int(1000 << rng.below(8))), ("storageGb", Value::Double(0.5 * real(rng.between(1, 400))))])),
            ],
        ));
        members_of(ctx, &id, members, &mut out);
        invoices_of(&id, number, &mut out);
    }
    out
}

fn members_of(ctx: &Ctx, org: &str, count: usize, out: &mut Vec<Doc>) {
    for member in 0..count {
        let mut rng = Rng::of(org, member);
        let id = format!("{org}/members/m_{member:03}");
        let mut fields = crate::map_of([
            ("name", s(&person(rng.below(100_000)))),
            ("email", s(&format!("member{member}@{}.example", org.replace('/', "-")))),
            ("role", s(if member == 0 { "owner" } else { rng.pick_skewed(&["viewer", "editor", "admin"]) })),
            ("invitedBy", if member == 0 { Value::Null } else { ctx.reference(&format!("{org}/members/m_000")) }),
            ("prefs", map([("theme", s(rng.pick(&["light", "dark", "system"]))), ("digest", Value::Boolean(rng.chance(600)))])),
        ]);
        // Someone who never signed in has no `lastSeen` at all, not a null one.
        if rng.chance(800) {
            let _ = fields.insert("lastSeen".to_owned(), time(NOW - rng.between(0, 40 * DAY)));
        }
        out.push(Doc { path: id.clone(), fields });
        for session in 0..rng.skewed(4) {
            let started = NOW - rng.between(0, 20 * DAY);
            out.push(doc(
                format!("{id}/sessions/s_{session}"),
                [("device", s(rng.pick(&["macOS", "Windows", "Linux", "iOS", "Android"]))), ("ip", s(&format!("203.0.113.{}", rng.below(255)))), ("startedAt", time(started)), ("expireAt", time(started + 30 * DAY))],
            ));
        }
    }
}

fn invoices_of(org: &str, number: usize, out: &mut Vec<Doc>) {
    for month in 1..=12_usize {
        let mut rng = Rng::of("invoice", number * 100 + month);
        let id = format!("{org}/invoices/inv_2026_{month:02}");
        let lines = 1 + rng.below(4);
        let mut total = 0;
        for line in 0..lines {
            let cents = 500 + rng.below(90_000);
            total += cents;
            out.push(doc(format!("{id}/lines/l_{line}"), [("description", s(rng.pick(&["Seats", "Storage", "Support plan", "Overage", "Credit"]))), ("cents", int(cents)), ("quantity", int(1 + rng.below(40)))]));
        }
        let issued = NOW - i64::try_from(12 - month).unwrap_or(0) * 30 * DAY;
        out.push(doc(
            id,
            [
                ("totalCents", int(total)),
                ("status", s(if month == 12 { "open" } else { rng.pick_skewed(&["paid", "paid", "void", "overdue"]) })),
                ("issuedAt", time(issued)),
                ("lineCount", int(lines)),
                ("pdf", Value::Bytes(format!("%PDF-1.7 invoice {number}-{month}").into_bytes())),
            ],
        ));
    }
}

fn customers(ctx: &Ctx) -> Vec<Doc> {
    let mut placed = vec![(0_usize, 0_usize); ctx.scale.customers];
    for order in 0..ctx.scale.orders {
        if let Some(slot) = placed.get_mut(customer_of(ctx, order)) {
            slot.0 += 1;
            slot.1 += total_of(ctx, order);
        }
    }
    let mut out = Vec::new();
    for (number, (count, cents)) in placed.into_iter().enumerate() {
        let mut rng = Rng::of("customer", number);
        let id = format!("customers/cust_{number:05}");
        out.push(doc(
            id.clone(),
            [
                ("name", s(&person(number))),
                ("email", s(&format!("customer{number}@example.com"))),
                ("tier", s(rng.pick_skewed(&["standard", "standard", "silver", "gold", "platinum"]))),
                ("organization", ctx.reference(&format!("organizations/org_{:03}", rng.below(ctx.scale.orgs)))),
                ("tags", strings(&["wholesale", "newsletter", "vip", "at-risk"].iter().copied().filter(|_| rng.chance(250)).collect::<Vec<_>>())),
                ("orderCount", int(count)),
                ("lifetimeCents", int(cents)),
                ("joinedAt", time(NOW - rng.between(1, 2000) * DAY)),
                ("marketing", if rng.chance(300) { Value::Null } else { Value::Boolean(rng.chance(500)) }),
            ],
        ));
        for address in 0..1 + rng.skewed(3) {
            let (city, country, lat, lon) = CITIES.get(rng.below(CITIES.len())).copied().unwrap_or_default();
            out.push(doc(
                format!("{id}/addresses/a_{address}"),
                [
                    ("city", s(city)),
                    ("country", s(country)),
                    ("location", geo(lat + rng.unit() / 10.0, lon + rng.unit() / 10.0)),
                    ("primary", Value::Boolean(address == 0)),
                    ("line2", if rng.chance(700) { s("") } else { s(&format!("Unit {}", rng.below(900))) }),
                ],
            ));
        }
        for method in 0..rng.skewed(3) {
            out.push(doc(
                format!("{id}/paymentMethods/pm_{method}"),
                [
                    ("brand", s(rng.pick(&["visa", "mastercard", "amex", "bank"]))),
                    ("last4", s(&format!("{:04}", rng.below(10_000)))),
                    ("expires", map([("month", int(1 + rng.below(12))), ("year", int(2026 + rng.below(6)))])),
                    ("default", Value::Boolean(method == 0)),
                ],
            ));
        }
    }
    out
}

fn products(ctx: &Ctx) -> Vec<Doc> {
    let mut out = Vec::new();
    for number in 0..ctx.scale.products {
        let mut rng = Rng::of("product", number);
        let id = format!("products/sku-{number:04}");
        let (category, models) = CATEGORIES.get(number % CATEGORIES.len()).copied().unwrap_or_default();
        let cents = price_of(number);
        // Each category has its own attributes, so most columns are empty for most products.
        let attributes = match category {
            "tents" => map([("sleeps", int(1 + rng.below(6))), ("seasons", int(3 + rng.below(2))), ("freestanding", Value::Boolean(rng.chance(600)))]),
            "packs" => map([("litres", int(12 + rng.below(70))), ("frame", s(rng.pick(&["internal", "external", "none"])))]),
            "footwear" => map([("waterproof", Value::Boolean(rng.chance(500))), ("sizes", Value::Array((38..47).map(int).collect()))]),
            "stoves" => map([("fuel", strings(&["canister", "wood"])), ("boilSeconds", int(120 + rng.below(240)))]),
            "lighting" => map([("lumens", int(50 + rng.below(1200))), ("rechargeable", Value::Boolean(rng.chance(700)))]),
            _ => Value::Map(ef_value::Fields::new()),
        };
        out.push(doc(
            id.clone(),
            [
                ("title", s(format!("{} {}", rng.pick(models), rng.pick(&["", "II", "Pro", "Lite", "XT"])).trim_end())),
                ("category", strings(&["outdoor", category])),
                ("priceCents", int(cents)),
                ("price", Value::Double(real(i64::try_from(cents).unwrap_or(0)) / 100.0)),
                ("rating", if rng.chance(150) { Value::Null } else { Value::Double(1.0 + real(rng.between(0, 40)) / 10.0) }),
                ("stock", int(rng.skewed(5000))),
                ("discontinued", Value::Boolean(rng.chance(60))),
                ("launchedAt", time(NOW - rng.between(10, 2500) * DAY)),
                ("attributes", attributes),
                ("dimensions", map([("cm", map([("w", int(5 + rng.below(80))), ("h", int(5 + rng.below(80))), ("d", int(2 + rng.below(40)))])), ("grams", int(40 + rng.below(9000)))])),
                ("images", Value::Array((0..rng.below(4)).map(|n| map([("url", s(&format!("https://img.example/sku-{number:04}/{n}.webp"))), ("alt", s(""))])).collect())),
                ("embedding", Value::Vector((0..8).map(|_| rng.unit() * 2.0 - 1.0).collect())),
            ],
        ));
        variants_of(ctx, &id, number, &mut out);
        reviews_of(ctx, &id, &format!("product-review-{number}"), 7, &mut out);
    }
    out
}

fn variants_of(ctx: &Ctx, product: &str, number: usize, out: &mut Vec<Doc>) {
    let mut rng = Rng::of("variant", number);
    for variant in 0..1 + rng.below(3) {
        let id = format!("{product}/variants/v{variant}");
        out.push(doc(id.clone(), [("color", s(rng.pick(COLORS))), ("size", s(rng.pick(SIZES))), ("priceDeltaCents", Value::Integer(rng.between(-500, 1500)))]));
        for _ in 0..1 + rng.below(3) {
            let warehouse = rng.pick(WAREHOUSES);
            let inventory = format!("{id}/inventory/{warehouse}");
            if out.iter().rev().take(4).any(|d| d.path == inventory) {
                continue;
            }
            out.push(doc(inventory, [("warehouse", ctx.reference(&format!("warehouses/wh_{warehouse}"))), ("onHand", int(rng.skewed(800))), ("reserved", int(rng.skewed(40))), ("countedAt", time_nanos(NOW - rng.between(0, 9 * DAY), 123_456_000))]));
        }
    }
}

/// Reviews under `parent`: the same collection ID under products and under stores.
fn reviews_of(ctx: &Ctx, parent: &str, stream: &str, most: usize, out: &mut Vec<Doc>) {
    let mut rng = Rng::of(stream, 0);
    for review in 0..rng.skewed(most) {
        out.push(doc(
            format!("{parent}/reviews/r_{review}"),
            [
                ("stars", int(1 + rng.below(5))),
                ("text", s(rng.pick(PHRASES))),
                ("author", ctx.reference(&format!("customers/cust_{:05}", rng.below(ctx.scale.customers)))),
                ("verified", Value::Boolean(rng.chance(700))),
                ("createdAt", time(NOW - rng.between(0, 700 * DAY))),
            ],
        ));
    }
}

fn places(ctx: &Ctx) -> Vec<Doc> {
    let mut out = Vec::new();
    for number in 0..50_usize.min(ctx.scale.customers) {
        let mut rng = Rng::of("store", number);
        let (city, country, lat, lon) = CITIES.get(number % CITIES.len()).copied().unwrap_or_default();
        let id = format!("stores/store_{number:03}");
        out.push(doc(
            id.clone(),
            [
                ("name", s(&format!("Ember Supply {city} #{}", number / CITIES.len() + 1))),
                ("country", s(country)),
                ("location", geo(lat, lon)),
                ("openedAt", time(NOW - rng.between(100, 4000) * DAY)),
                ("manager", map([("name", s(&person(number + 7000))), ("phone", if rng.chance(300) { Value::Null } else { s("+1 555 0100") })])),
            ],
        ));
        for (at, day) in ["mon", "tue", "wed", "thu", "fri", "sat", "sun"].iter().enumerate() {
            out.push(doc(format!("{id}/hours/{day}"), [("opens", s("09:00")), ("closes", s(if at >= 5 { "17:00" } else { "20:00" })), ("closed", Value::Boolean(at == 6 && rng.chance(500)))]));
        }
        reviews_of(ctx, &id, &format!("store-review-{number}"), 12, &mut out);
    }
    for (number, code) in WAREHOUSES.iter().enumerate() {
        let (city, country, lat, lon) = CITIES.get((number * 3) % CITIES.len()).copied().unwrap_or_default();
        let id = format!("warehouses/wh_{code}");
        out.push(doc(id.clone(), [("city", s(city)), ("country", s(country)), ("location", geo(lat, lon)), ("capacityPallets", int(400 + number * 350))]));
        for zone in ["A", "B", "C", "D"] {
            let zone_id = format!("{id}/zones/z_{zone}");
            out.push(doc(zone_id.clone(), [("kind", s(if zone == "D" { "cold" } else { "ambient" })), ("aisles", int(6))]));
            for bin in 1..=6_usize {
                let bin_id = format!("{zone_id}/bins/b_{bin:02}");
                out.push(doc(bin_id.clone(), [("level", int(bin % 3)), ("maxKg", int(250 * bin))]));
                for day in ["2026-11-29", "2026-11-30"] {
                    let mut rng = Rng::of(&bin_id, day.len() + bin);
                    out.push(doc(format!("{bin_id}/counts/{day}"), [("units", int(rng.below(900))), ("discrepancy", Value::Integer(rng.between(-3, 3)))]));
                }
            }
        }
    }
    out
}

const STATUSES: &[&str] = &["delivered", "delivered", "delivered", "delivered", "delivered", "shipped", "shipped", "paid", "pending", "cancelled", "refunded"];

fn orders(ctx: &Ctx) -> Vec<Doc> {
    let mut out = Vec::new();
    for number in 0..ctx.scale.orders {
        let mut rng = Rng::of("order", number);
        let id = format!("orders/ord_{number:06}");
        let customer = customer_of(ctx, number);
        let lines = lines_of(ctx, number);
        let cents = total_of(ctx, number);
        // Recent days are busier than old ones.
        let placed = NOW - i64::try_from(rng.skewed(730 * 86_400)).unwrap_or(0);
        let (city, country, lat, lon) = CITIES.get(rng.below(CITIES.len())).copied().unwrap_or_default();
        let status = rng.pick(STATUSES);
        let mut fields = crate::map_of([
            ("customer", ctx.reference(&format!("customers/cust_{customer:05}"))),
            ("customerId", s(&format!("cust_{customer:05}"))),
            ("status", s(status)),
            // One order in twenty keeps its total as a double: the same field, two number types.
            ("total", if number % 20 == 7 { Value::Double(real(i64::try_from(cents).unwrap_or(0)) / 100.0) } else { int(cents) }),
            ("currency", s(rng.pick(CURRENCIES))),
            ("placedAt", time_nanos(placed, u32::try_from(rng.below(1_000_000_000)).unwrap_or(0))),
            ("updatedAt", time(placed + rng.between(0, 5 * DAY))),
            ("itemCount", int(lines.len())),
            ("channel", s(rng.pick_skewed(&["web", "app", "store", "phone", "partner"]))),
            ("shipTo", map([("city", s(city)), ("country", s(country)), ("location", geo(lat, lon))])),
            ("items", Value::Array(lines.iter().map(|(product, qty, cents)| map([("sku", s(&format!("sku-{product:04}"))), ("qty", int(*qty)), ("cents", int(*cents))])).collect())),
        ]);
        if rng.chance(300) {
            let _ = fields.insert("gift".to_owned(), Value::Boolean(rng.chance(500)));
        }
        if rng.chance(400) {
            let _ = fields.insert("notes".to_owned(), if rng.chance(500) { Value::Null } else { s(rng.pick(PHRASES)) });
        }
        if rng.chance(120) {
            let _ = fields.insert("coupon".to_owned(), s(rng.pick(&["WELCOME10", "TRAIL25", "FREESHIP"])));
        }
        out.push(Doc { path: id.clone(), fields });
        for (line, (product, qty, cents)) in lines.iter().enumerate() {
            out.push(doc(format!("{id}/items/i_{line}"), [("product", ctx.reference(&format!("products/sku-{product:04}"))), ("qty", int(*qty)), ("unitCents", int(*cents))]));
        }
        let steps = ["placed", "paid", "packed", "shipped", "delivered"];
        let reached = match status {
            "pending" => 1,
            "paid" | "cancelled" => 2,
            "shipped" => 4,
            _ => 5,
        };
        for (step, kind) in steps.iter().take(reached).enumerate() {
            out.push(doc(format!("{id}/events/e_{step}"), [("type", s(kind)), ("at", time(placed + i64::try_from(step).unwrap_or(0) * 7200)), ("source", s("orders"))]));
        }
    }
    out
}

fn shipments(ctx: &Ctx) -> Vec<Doc> {
    let mut out = Vec::new();
    for number in 0..ctx.scale.shipments {
        let mut rng = Rng::of("shipment", number);
        let id = format!("shipments/shp_{number:05}");
        let order = rng.below(ctx.scale.orders);
        let (_, _, lat, lon) = CITIES.get(rng.below(CITIES.len())).copied().unwrap_or_default();
        let sent = NOW - rng.between(0, 400 * DAY);
        let delivered = rng.chance(750);
        out.push(doc(
            id.clone(),
            [
                ("order", ctx.reference(&format!("orders/ord_{order:06}"))),
                ("carrier", s(rng.pick(CARRIERS))),
                ("tracking", s(&format!("ES{:012}", rng.below(999_999_999)))),
                ("origin", ctx.reference(&format!("warehouses/wh_{}", rng.pick(WAREHOUSES)))),
                ("destination", geo(lat, lon)),
                ("weightKg", Value::Double(real(rng.between(1, 30_000)) / 1000.0)),
                ("sentAt", time(sent)),
                ("eta", time(sent + rng.between(1, 9) * DAY)),
                ("deliveredAt", if delivered { time(sent + rng.between(1, 12) * DAY) } else { Value::Null }),
            ],
        ));
        for step in 0..2 + rng.skewed(5) {
            out.push(doc(
                format!("{id}/events/e_{step}"),
                [("type", s(rng.pick(&["scan", "handoff", "customs", "delay", "out-for-delivery"]))), ("at", time(sent + i64::try_from(step).unwrap_or(0) * 9 * 3600)), ("location", geo(lat + rng.unit(), lon + rng.unit())), ("source", s("shipments"))],
            ));
        }
    }
    out
}
