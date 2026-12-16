#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! The `chief-panes` skill (ADR 0182) is a plain `SKILL.md`: it must stay a valid skill and keep
//! naming the tools it sends the chief to.

#[test]
fn the_chief_panes_skill_is_valid_and_names_the_tools_it_relies_on() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/skills/chief-panes/SKILL.md");
    let text = std::fs::read_to_string(file).unwrap();
    let manifest = soyeht_skills::parse("chief-panes", &text).unwrap();
    assert_eq!(manifest.name, "chief-panes");
    for tool in [
        "open_pane",
        "list_harnesses",
        "web_open",
        "message_agent",
        "list_agents",
    ] {
        assert!(text.contains(tool), "{tool}");
    }
}
