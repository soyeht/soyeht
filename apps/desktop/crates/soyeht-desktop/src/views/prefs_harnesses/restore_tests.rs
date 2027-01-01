use super::*;
use crate::workbench::machines::testing;
use gpui::{TestAppContext, Window};

struct ModeChipView(gpui::Entity<Workbench>, HarnessInfo);

impl gpui::Render for ModeChipView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (palette, h) = (crate::theme::ThemeName::NeoMilk.palette(), self.1.clone());
        let label = mode_label(None, Some("legacy"));
        self.0
            .update(cx, |t, cx| t.mode_chip(&h, None, &label, palette, cx))
    }
}

#[gpui::test]
fn an_unoffered_saved_mode_shows_its_value_and_opens_the_menu(cx: &mut TestAppContext) {
    let offered: ConfigOption = serde_json::from_str(concat!(
        r#"{"id":"mode","name":"Mode","type":"select","category":"mode","#,
        r#""currentValue":"ask","options":[{"value":"ask","name":"Ask first"}]}"#,
    ))
    .unwrap();
    assert_eq!(mode_label(Some(&offered), None), NO_MODE);
    assert_eq!(mode_label(Some(&offered), Some("ask")), "Ask first");
    assert_eq!(
        mode_label(Some(&offered), Some("legacy")),
        "legacy (not offered)"
    );
    assert_eq!(mode_label(None, Some("legacy")), "legacy");
    let workbench = testing::agent_window(cx);
    let harness: HarnessInfo = serde_json::from_str(concat!(
        r#"{"id":"worker","name":"Worker","available":true,"#,
        r#""capabilities":[],"options":[],"authMethods":[]}"#,
    ))
    .unwrap();
    let mut prefs = soyeht_client::preferences::Preferences::default();
    prefs.default_modes.insert("worker".into(), "legacy".into());
    let ev = vec![soyeht_client::Event::Preferences(prefs)];
    workbench.update(cx, |this, cx| this.apply(ev, cx));
    let (_, window) = cx.add_window_view(|_, _| ModeChipView(workbench, harness));
    window.run_until_parked();
    assert!(window.debug_bounds("prefs-chip-menu").is_some());
}

#[gpui::test]
fn the_list_of_modes_of_an_agent_that_is_gone_takes_no_escape(cx: &mut TestAppContext) {
    let wb = testing::agent_window(cx);
    let window = testing::draw(cx, &wb);
    wb.update_in(window, |this, _, cx| {
        this.toggle_menu(crate::open_menu::Menu::Settings, cx);
        this.select_section(crate::prefs::Section::Harnesses, cx);
        this.toggle_mode_menu("gone", cx);
    });
    window.run_until_parked();
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert!(wb.read_with(window, |this, _| !this.prefs_open()));
}
