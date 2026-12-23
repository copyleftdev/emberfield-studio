//! The words documents are made of.

pub(crate) const GIVEN: &[&str] = &[
    "Ada",
    "Bao",
    "Chidi",
    "Dara",
    "Elif",
    "Farah",
    "Goro",
    "Hana",
    "Ines",
    "Jamal",
    "Katya",
    "Lior",
    "Mei",
    "Nadia",
    "Omar",
    "Priya",
    "Quinn",
    "Rafael",
    "Sana",
    "Tomás",
    "Uma",
    "Viktor",
    "Wren",
    "Xochitl",
    "Yusuf",
    "Zofia",
    "Søren",
    "Zoë",
    "Nguyễn",
    "Łukasz",
    "José",
    "Björn",
    "美咲",
    "Алексей",
    "محمد",
    "אורי",
];

pub(crate) const FAMILY: &[&str] = &[
    "Okafor",
    "Lindqvist",
    "Tanaka",
    "Haddad",
    "Moreau",
    "Novak",
    "Castillo",
    "Iyer",
    "O'Brien",
    "van der Berg",
    "Müller",
    "Çelik",
    "Nakamura-Smith",
    "Ó Súilleabháin",
    "D'Angelo",
    "Petrović",
    "王",
    "Кузнецов",
    "Al-Farsi",
    "St. John",
];

pub(crate) const CITIES: &[(&str, &str, f64, f64)] = &[
    ("Los Angeles", "US", 34.0522, -118.2437),
    ("New York", "US", 40.7128, -74.006),
    ("Toronto", "CA", 43.6532, -79.3832),
    ("São Paulo", "BR", -23.5505, -46.6333),
    ("London", "GB", 51.5074, -0.1278),
    ("Berlin", "DE", 52.52, 13.405),
    ("Lagos", "NG", 6.5244, 3.3792),
    ("Dubai", "AE", 25.2048, 55.2708),
    ("Mumbai", "IN", 19.076, 72.8777),
    ("Singapore", "SG", 1.3521, 103.8198),
    ("Tokyo", "JP", 35.6762, 139.6503),
    ("Sydney", "AU", -33.8688, 151.2093),
    ("Auckland", "NZ", -36.8485, 174.7633),
    ("Reykjavík", "IS", 64.1466, -21.9426),
    ("Suva", "FJ", -18.1248, 178.4501),
    ("Ushuaia", "AR", -54.8019, -68.303),
];

pub(crate) const CATEGORIES: &[(&str, &[&str])] = &[
    (
        "tents",
        &["Ridgeline", "Basecamp", "Solo Bivy", "Family Dome"],
    ),
    ("packs", &["Daypack", "Trek 55", "Summit 70", "Hip Pack"]),
    (
        "footwear",
        &[
            "Trail Runner",
            "Approach Shoe",
            "Winter Boot",
            "Camp Sandal",
        ],
    ),
    ("stoves", &["Pocket Stove", "Two-Burner", "Wood Gasifier"]),
    ("lighting", &["Headlamp", "Lantern", "String Lights"]),
    (
        "apparel",
        &["Rain Shell", "Down Jacket", "Merino Base", "Sun Hoody"],
    ),
    ("navigation", &["Compass", "GPS Beacon", "Map Case"]),
    ("water", &["Filter Bottle", "Gravity Filter", "Soft Flask"]),
];

pub(crate) const COLORS: &[&str] = &["moss", "slate", "ember", "sand", "glacier", "ink"];
pub(crate) const SIZES: &[&str] = &["XS", "S", "M", "L", "XL", "one size"];
pub(crate) const CURRENCIES: &[&str] = &["USD", "USD", "USD", "EUR", "GBP", "JPY", "BRL"];
pub(crate) const CARRIERS: &[&str] = &["northwind", "blue-arrow", "parcelhop", "sea-lane"];
pub(crate) const WAREHOUSES: &[&str] = &[
    "lax1", "jfk2", "yyz1", "lhr1", "ber1", "dxb1", "sin1", "nrt1", "syd1", "gru1",
];

/// Review and message text in several languages and scripts, with marks that trip up layout.
pub(crate) const PHRASES: &[&str] = &[
    "Held up in a week of rain. Would buy again.",
    "Zipper failed on day two.",
    "Très bon rapport qualité-prix, livraison rapide.",
    "Passt perfekt, aber die Farbe weicht vom Foto ab.",
    "サイズがぴったりでした。また買います。",
    "质量很好，物流有点慢。",
    "가볍고 튼튼합니다.",
    "خفيف جداً ومناسب للرحلات الطويلة.",
    "מעולה, אבל המשלוח איחר.",
    "Отличная вещь, рекомендую!",
    "Πολύ καλό για την τιμή του.",
    "बहुत बढ़िया, पैसा वसूल।",
    "ใช้งานดีมาก น้ำหนักเบา",
    "Five stars ⭐⭐⭐⭐⭐ 🏕️🔥",
    "It's \"fine\" <b>not</b> great; see order #1234 & reply.",
    "Line one\nLine two\n\tindented line three",
    "",
];
