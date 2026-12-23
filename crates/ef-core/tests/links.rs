//! Witnesses for guessing which collection a string ID points into.

use ef_core::draft::Step;
use ef_core::links::{can_be_id, naming_field, target};

fn collections() -> Vec<String> {
    [
        "customers",
        "orders",
        "products",
        "paymentMethods",
        "billing_meters",
        "issuing_cards",
        "cards",
        "bus",
        "edge_names",
    ]
    .iter()
    .map(|name| (*name).to_owned())
    .collect()
}

#[test]
fn a_field_named_for_a_collection_points_into_it() {
    let all = collections();
    for (field, want) in [
        ("customerId", Some("customers")),
        ("customer_id", Some("customers")),
        ("customer", Some("customers")),
        ("CustomerID", Some("customers")),
        ("order_ids", Some("orders")),
        ("defaultPaymentMethod", Some("paymentMethods")),
        ("latest_order", Some("orders")),
        // The longest collection the name ends with.
        ("issuingCardId", Some("issuing_cards")),
        ("cardId", Some("cards")),
    ] {
        assert_eq!(target(field, &all), want, "{field}");
    }
}

#[test]
fn a_field_that_names_no_collection_points_nowhere() {
    let all = collections();
    for field in [
        "id",
        "ID",
        "",
        "status",
        "email",
        "customerName",
        "ordered",
        "___",
        "meter",
        "method",
        "name",
        "busy",
    ] {
        assert_eq!(target(field, &all), None, "{field}");
    }
    assert_eq!(target("customerId", &[]), None);
    assert_eq!(target("x", &["".to_owned(), "/".to_owned()]), None);
}

#[test]
fn only_a_possible_document_id_is_one() {
    assert!(can_be_id("cust_00042"));
    for value in ["", "a/b", ".", ".."] {
        assert!(!can_be_id(value), "{value}");
    }
}

#[test]
fn an_array_element_is_judged_by_its_array_s_name() {
    let field = |name: &str| Step::Field(name.to_owned());
    assert_eq!(
        naming_field(&[field("customerIds"), Step::Index(2)]),
        Some("customerIds")
    );
    assert_eq!(
        naming_field(&[field("a"), Step::Index(0), Step::Index(1)]),
        Some("a")
    );
    assert_eq!(
        naming_field(&[field("shipTo"), field("customerId")]),
        Some("customerId")
    );
    assert_eq!(naming_field(&[]), None);
    assert_eq!(naming_field(&[Step::Index(0)]), None);
}
