use super::*;
use crate::testing::{cases, text};
use serde_json::{Value, json};

fn number(value: &Value, key: &str) -> f64 {
    value[key].as_f64().unwrap()
}

fn direction(name: &str) -> Direction {
    match name {
        "left" => Direction::Left,
        "right" => Direction::Right,
        "up" => Direction::Up,
        _ => Direction::Down,
    }
}

#[test]
fn the_keys_move_the_focus_as_the_mac_does() {
    for case in cases("pane-focus", "neighbor") {
        let regions: Vec<Region> = case["regions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|region| Region {
                pane_id: text(&region["paneId"]).to_owned(),
                x: number(region, "x"),
                y: number(region, "y"),
                width: number(region, "width"),
                height: number(region, "height"),
            })
            .collect();
        for step in case["moves"].as_array().unwrap() {
            let found = neighbor(
                &regions,
                text(&step["from"]),
                direction(text(&step["toward"])),
            );
            assert_eq!(
                found,
                step["expected"].as_str(),
                "{}: {} {}",
                text(&case["name"]),
                text(&step["from"]),
                text(&step["toward"])
            );
        }
    }
}

fn leaf(id: &str) -> Value {
    json!({"paneId": id, "kind": "terminal"})
}

fn tree(value: Value) -> Node {
    serde_json::from_value(value).unwrap()
}

/// `a` beside a column of `b` over `c`, the first twice as wide.
fn column_beside() -> Node {
    tree(json!({"axis": "horizontal", "children": [
        {"weight": 2.0, "node": leaf("a")},
        {"weight": 1.0, "node": {"axis": "vertical", "children": [
            {"weight": 1.0, "node": leaf("b")},
            {"weight": 3.0, "node": leaf("c")},
        ]}},
    ]}))
}

#[test]
fn a_split_shares_its_room_among_its_panes_by_weight() {
    let places = regions(&column_beside());
    let of = |id: &str| places.iter().find(|region| region.pane_id == id).unwrap();
    assert!((of("a").width - 2.0 / 3.0).abs() < 1e-9 && of("a").height == 1.0);
    assert!((of("b").x - 2.0 / 3.0).abs() < 1e-9 && (of("b").height - 0.25).abs() < 1e-9);
    assert!((of("c").y - 0.25).abs() < 1e-9);
}

#[test]
fn the_keys_move_through_a_tree_and_step_through_it_in_drawing_order() {
    let tree = column_beside();
    assert_eq!(
        pane_toward(&tree, "a", Direction::Right).as_deref(),
        Some("c")
    );
    assert_eq!(pane_toward(&tree, "c", Direction::Up).as_deref(), Some("b"));
    assert_eq!(
        pane_toward(&tree, "c", Direction::Left).as_deref(),
        Some("a")
    );
    assert_eq!(pane_toward(&tree, "a", Direction::Left), None);
    assert_eq!(pane_after(&tree, Some("c"), 1).as_deref(), Some("a"));
    assert_eq!(pane_after(&tree, Some("a"), -1).as_deref(), Some("c"));
    assert_eq!(pane_after(&tree, None, -1).as_deref(), Some("c"));
    assert_eq!(pane_after(&tree, Some("gone"), 1).as_deref(), Some("a"));
}

#[test]
fn panes_whose_edges_differ_by_rounding_still_touch() {
    // The thirds of a third: the end of `d` and the start of `e` are different sums that are
    // one ulp apart, and `d` must still have `e` below it.
    let tree = tree(json!({"axis": "vertical", "children": [
        {"weight": 1.0, "node": leaf("a")},
        {"weight": 2.0, "node": {"axis": "horizontal", "children": [
            {"weight": 1.0, "node": leaf("b")},
            {"weight": 1.0, "node": {"axis": "vertical", "children": [
                {"weight": 1.0, "node": leaf("c")},
                {"weight": 1.0, "node": leaf("d")},
                {"weight": 1.0, "node": leaf("e")},
            ]}},
        ]}},
    ]}));
    assert_eq!(
        pane_toward(&tree, "d", Direction::Down).as_deref(),
        Some("e")
    );
    assert_eq!(pane_toward(&tree, "e", Direction::Up).as_deref(), Some("d"));
    assert_eq!(pane_toward(&tree, "e", Direction::Down), None);
    assert_eq!(
        pane_toward(&tree, "c", Direction::Left).as_deref(),
        Some("b")
    );
}
