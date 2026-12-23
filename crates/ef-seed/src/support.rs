//! Support tickets, and the small operational collections every real project grows.

use crate::company::person;
use crate::rng::Rng;
use crate::words::PHRASES;
use crate::{Ctx, DAY, Doc, Family, NOW, doc, int, map, s, strings, time};
use ef_value::Value;

pub(crate) fn families() -> Vec<Family> {
    vec![
        Family {
            name: "tickets",
            purpose: "Support threads: messages in many languages and scripts (right-to-left, \
                      emoji, markup, empty text), attachments three levels down with raw bytes, \
                      and nullable references.",
            build: tickets,
        },
        Family {
            name: "operations",
            purpose: "What accumulates beside the main data: singleton settings documents with \
                      maps of maps, a job queue with a time-to-live field, sharded counters, \
                      and translations keyed by locale.",
            build: operations,
        },
        Family {
            name: "embeddings",
            purpose: "Vector values of 8, 64, 768 and 2,048 dimensions (2,048 is Firestore's \
                      largest), to see how the grid and the editor cope with them.",
            build: embeddings,
        },
    ]
}

fn tickets(ctx: &Ctx) -> Vec<Doc> {
    let mut out = Vec::new();
    for number in 0..ctx.scale.tickets {
        let mut rng = Rng::of("ticket", number);
        let id = format!("tickets/tkt_{number:05}");
        let opened = NOW - rng.between(0, 300 * DAY);
        let open = rng.chance(250);
        let org = rng.below(ctx.scale.orgs);
        out.push(doc(
            id.clone(),
            [
                ("subject", s(rng.pick(&["Where is my order?", "Wrong size sent", "Refund request", "Zipper broke", "Invoice question", "Change address", "返品について", "طلب استرجاع"]))),
                ("priority", s(rng.pick_skewed(&["normal", "normal", "low", "high", "urgent"]))),
                ("status", s(if open { rng.pick(&["new", "open", "waiting"]) } else { "closed" })),
                ("customer", ctx.reference(&format!("customers/cust_{:05}", rng.skewed(ctx.scale.customers)))),
                ("assignee", if rng.chance(200) { Value::Null } else { ctx.reference(&format!("organizations/org_{org:03}/members/m_000")) }),
                ("labels", strings(&["billing", "shipping", "defect", "vip"].iter().copied().filter(|_| rng.chance(300)).collect::<Vec<_>>())),
                ("openedAt", time(opened)),
                ("closedAt", if open { Value::Null } else { time(opened + rng.between(600, 20 * DAY)) }),
                ("sla", map([("minutes", int(60 << rng.below(5))), ("breached", Value::Boolean(rng.chance(120)))])),
            ],
        ));
        for message in 0..1 + rng.skewed(8) {
            let message_id = format!("{id}/messages/m_{message:02}");
            let staff = message % 2 == 1;
            out.push(doc(
                message_id.clone(),
                [
                    ("from", s(&person(if staff { 9000 + org } else { number }))),
                    ("staff", Value::Boolean(staff)),
                    ("body", s(rng.pick(PHRASES))),
                    ("at", time(opened + i64::try_from(message).unwrap_or(0) * 5400)),
                    ("internal", Value::Boolean(staff && rng.chance(150))),
                ],
            ));
            if rng.chance(150) {
                let digest = (0..32).map(|_| u8::try_from(rng.below(256)).unwrap_or(0)).collect();
                out.push(doc(
                    format!("{message_id}/attachments/a_0"),
                    [
                        ("name", s(rng.pick(&["photo.jpg", "receipt.pdf", "screen shot (2).png", "ログ.txt"]))),
                        ("bytes", int(1000 + rng.skewed(8_000_000))),
                        ("mime", s(rng.pick(&["image/jpeg", "application/pdf", "image/png", "text/plain"]))),
                        ("sha256", Value::Bytes(digest)),
                    ],
                ));
            }
        }
    }
    out
}

fn operations(_: &Ctx) -> Vec<Doc> {
    let flag = |on: bool, percent: usize| map([("enabled", Value::Boolean(on)), ("rollout", map([("percent", int(percent)), ("regions", strings(if on { &["us", "eu"] } else { &[] }))]))]);
    let mut out = vec![
        doc("settings/global".to_owned(), [("company", s("Ember Supply Co.")), ("defaultCurrency", s("USD")), ("supportHours", map([("from", s("08:00")), ("to", s("18:00")), ("zone", s("America/Los_Angeles"))])), ("maintenance", Value::Null)]),
        doc("settings/featureFlags".to_owned(), [("newCheckout", flag(true, 25)), ("giftWrap", flag(true, 100)), ("drones", flag(false, 0))]),
        doc("settings/empty".to_owned(), []),
    ];
    for number in 0..400_usize {
        let mut rng = Rng::of("job", number);
        let state = rng.pick_skewed(&["done", "done", "done", "queued", "running", "failed"]);
        let created = NOW - rng.between(0, 3 * DAY);
        out.push(doc(
            format!("jobs/job_{number:04}"),
            [
                ("kind", s(rng.pick(&["email", "export", "reindex", "thumbnail", "webhook"]))),
                ("state", s(state)),
                ("attempts", int(if state == "failed" { 5 } else { rng.below(3) })),
                ("payload", map([("target", s(&format!("orders/ord_{:06}", rng.below(100)))), ("dryRun", Value::Boolean(false))])),
                ("error", if state == "failed" { map([("code", s("DEADLINE_EXCEEDED")), ("message", s("upstream took longer than 30 s")), ("retryable", Value::Boolean(true))]) } else { Value::Null }),
                ("lockedBy", if state == "running" { s(&format!("worker-{}", rng.below(8))) } else { Value::Null }),
                ("createdAt", time(created)),
                ("expireAt", time(created + 7 * DAY)),
            ],
        ));
    }
    for name in ["pageViews", "signups", "ordersPlaced", "cartsAbandoned", "searches", "exports"] {
        out.push(doc(format!("counters/{name}"), [("shards", int(10)), ("description", s(&format!("Total {name}, summed over its shards")))]));
        for shard in 0..10_usize {
            let mut rng = Rng::of(name, shard);
            out.push(doc(format!("counters/{name}/shards/{shard}"), [("count", int(rng.below(1_000_000)))]));
        }
    }
    translations(&mut out);
    out
}

fn translations(out: &mut Vec<Doc>) {
    let locales: &[(&str, &str, &str, bool)] = &[
        ("en-US", "Add to cart", "Your cart is empty", false),
        ("fr-FR", "Ajouter au panier", "Votre panier est vide", false),
        ("de-DE", "In den Warenkorb", "Ihr Warenkorb ist leer", false),
        ("ja-JP", "カートに入れる", "カートは空です", false),
        ("zh-Hans", "加入购物车", "购物车是空的", false),
        ("ko-KR", "장바구니에 담기", "장바구니가 비어 있습니다", false),
        ("ar-EG", "أضف إلى السلة", "سلة التسوق فارغة", true),
        ("he-IL", "הוסף לסל", "הסל שלך ריק", true),
        ("hi-IN", "कार्ट में डालें", "आपका कार्ट खाली है", false),
        ("th-TH", "หยิบใส่ตะกร้า", "ตะกร้าของคุณว่างเปล่า", false),
        ("ru-RU", "В корзину", "Ваша корзина пуста", false),
        ("el-GR", "Προσθήκη στο καλάθι", "Το καλάθι σας είναι άδειο", false),
        ("vi-VN", "Thêm vào giỏ hàng", "Giỏ hàng của bạn đang trống", false),
        ("tr-TR", "Sepete ekle", "Sepetiniz boş", false),
    ];
    for (locale, add, empty, right_to_left) in locales {
        let id = format!("i18n/{locale}");
        out.push(doc(id.clone(), [("rightToLeft", Value::Boolean(*right_to_left)), ("strings", map([("cart.add", s(add)), ("cart.empty", s(empty))])), ("complete", Value::Boolean(*locale != "tr-TR"))]));
        out.push(doc(format!("{id}/strings/cart.add"), [("text", s(add)), ("reviewed", Value::Boolean(true))]));
        out.push(doc(format!("{id}/strings/cart.empty"), [("text", s(empty)), ("reviewed", Value::Boolean(false))]));
    }
}

fn embeddings(ctx: &Ctx) -> Vec<Doc> {
    let mut out = Vec::new();
    for number in 0..ctx.scale.embeddings {
        let mut rng = Rng::of("embedding", number);
        let dimensions = match number % 30 {
            0 if number % 300 == 0 => 2048,
            0 => 768,
            1..=5 => 64,
            _ => 8,
        };
        out.push(doc(
            format!("embeddings/emb_{number:04}"),
            [
                ("vector", Value::Vector((0..dimensions).map(|_| rng.unit() * 2.0 - 1.0).collect())),
                ("dimensions", int(dimensions)),
                ("model", s(if dimensions == 8 { "tiny-8" } else { "text-large" })),
                ("source", ctx.reference(&format!("products/sku-{:04}", number % ctx.scale.products.max(1)))),
                ("text", s(rng.pick(PHRASES))),
            ],
        ));
    }
    out
}
