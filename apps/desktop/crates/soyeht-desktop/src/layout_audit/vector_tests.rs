//! `contracts/vectors/layout-overlap.json`: the cases the rules pass.

use super::rules::{self, Cover, Mark, Pane, Rect, Rules, Side};
use serde_json::Value;

const VECTORS: &str = include_str!("../../../../../../contracts/vectors/layout-overlap.json");

fn rect(value: &Value) -> Rect {
    let at = |index: usize| value[index].as_f64().unwrap_or(0.0) as f32;
    Rect {
        x: at(0),
        y: at(1),
        w: at(2),
        h: at(3),
    }
}

/// A clip that holds everything: the window.
const WINDOW: Rect = Rect {
    x: -100_000.0,
    y: -100_000.0,
    w: 200_000.0,
    h: 200_000.0,
};

#[test]
fn the_rules_pass_every_case_of_the_shared_vectors() {
    let vectors: Value = serde_json::from_str(VECTORS).unwrap();
    let rules_of = Rules::from_vector(&vectors["rules"]);
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let entries = case["marks"].as_array().unwrap();
        let ids: Vec<&str> = entries.iter().map(|m| m["id"].as_str().unwrap()).collect();
        let marks: Vec<Mark> = entries
            .iter()
            .map(|entry| Mark {
                rect: rect(&entry["rect"]),
                mask: entry.get("mask").map_or(WINDOW, rect),
                order: entry["order"].as_u64().unwrap_or(0) as u32,
            })
            .collect();
        let covers: Vec<Cover> = case["covers"]
            .as_array()
            .map(|covers| {
                covers
                    .iter()
                    .map(|cover| Cover {
                        rect: rect(&cover["rect"]),
                        order: cover["order"].as_u64().unwrap_or(0) as u32,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let fades: Vec<Rect> = case["fades"]
            .as_array()
            .map(|fades| fades.iter().map(rect).collect())
            .unwrap_or_default();
        let found: Vec<[&str; 2]> = rules::overlaps(&marks, &covers, &fades, &rules_of)
            .into_iter()
            .map(|(a, b)| [ids[a], ids[b]])
            .collect();
        let expected: Vec<[&str; 2]> = case["overlaps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| [pair[0].as_str().unwrap(), pair[1].as_str().unwrap()])
            .collect();
        assert_eq!(found, expected, "{name}: overlaps");
        let window = case.get("window").map_or(
            Rect {
                x: 0.0,
                y: 0.0,
                w: 1000.0,
                h: 1000.0,
            },
            rect,
        );
        let found: Vec<(&str, Side)> = rules::clipped(&marks, &fades, &window, &rules_of)
            .into_iter()
            .map(|(index, side)| (ids[index], side))
            .collect();
        let expected: Vec<(&str, Side)> = case["clipped"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| {
                (
                    pair[0].as_str().unwrap(),
                    Side::named(pair[1].as_str().unwrap()).unwrap(),
                )
            })
            .collect();
        assert_eq!(found, expected, "{name}: clipped");
        let panes: Vec<Pane> = case["panes"]
            .as_array()
            .map(|panes| {
                panes
                    .iter()
                    .map(|pane| Pane {
                        slot: rect(&pane["slot"]),
                        body: rect(&pane["body"]),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let found: Vec<(&str, usize)> = rules::spilled(&marks, &panes, &rules_of)
            .into_iter()
            .map(|(index, pane)| (ids[index], pane))
            .collect();
        let mut expected: Vec<(&str, usize)> = Vec::new();
        for pair in case["spilled"].as_array().into_iter().flatten() {
            let pane = pair[1].as_u64().unwrap() as usize;
            expected.push((pair[0].as_str().unwrap(), pane));
        }
        assert_eq!(found, expected, "{name}: spilled");
        let displaced: Vec<usize> = case["displaced"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|index| index.as_u64().unwrap() as usize)
            .collect();
        assert_eq!(
            rules::displaced(&panes, &rules_of),
            displaced,
            "{name}: displaced"
        );
    }
}
