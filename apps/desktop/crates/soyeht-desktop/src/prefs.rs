//! Preferences: which panel is open and the small choices inside them. The panels show what the
//! engine holds (harnesses, settings, usage, skills) and what the person chose here (the theme).

use crate::theme::{ThemeName, desktop, preferences};
use crate::views::form_fields::untouched;
use crate::{
    composer_field::{ComposerEvent, ComposerField, new_form_field},
    open_menu::Menu,
    workbench::Workbench,
};
use gpui::{App, Context, Entity, FocusHandle, Window};
use soyeht_client::{Command, local_preferences::LocalPreferences, state::problem::kind};
use soyeht_platform::log::Failure;
use soyeht_protocol::UsageProvider;
use std::time::Instant;

/// A panel of Preferences, in the order of the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Setup,
    Appearance,
    Harnesses,
    Usage,
    Skills,
    Voice,
    Privacy,
}

impl Section {
    pub const ALL: [Self; 7] = [
        Self::Setup,
        Self::Appearance,
        Self::Harnesses,
        Self::Usage,
        Self::Skills,
        Self::Voice,
        Self::Privacy,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Setup => "Setup",
            Self::Appearance => "Appearance",
            Self::Harnesses => "Agents",
            Self::Usage => "Usage",
            Self::Skills => "Skills",
            Self::Voice => "Voice",
            Self::Privacy => soyeht_protocol::client_policy::PRIVACY_TITLE,
        }
    }
}

/// The fields of the form that makes a skill.
pub struct SkillForm {
    pub name: Entity<ComposerField>,
    pub description: Entity<ComposerField>,
    pub instructions: Entity<ComposerField>,
    pub submitting: Option<u64>,
    pub shown: bool,
}

struct PrefsKeys {
    sheet: FocusHandle,
    sections: Vec<FocusHandle>,
}

#[derive(Default)]
pub struct Prefs {
    pub section: Option<Section>,
    /// The provider whose detail the Usage panel shows.
    pub usage_provider: Option<UsageProvider>,
    /// The harness whose status explanation is open in the Harnesses panel.
    pub status_open: Option<String>,
    /// The harness whose list of permission modes is open. It is not a menu of the window: the
    /// panel stays open under it.
    pub mode_menu: Option<String>,
    /// The permission mode list a click outside just closed, and when.
    mode_menu_dismissed: Option<(String, Instant)>,
    /// The width of the open panel's page, as the last frame laid it out.
    pub detail_width: f32,
    /// The form that makes a skill, while it is open.
    pub skill_form: Option<SkillForm>,
    /// The skill whose deletion waits for a second press.
    pub skill_to_delete: Option<String>,
    /// The cloud provider forms of the Voice panel.
    pub(crate) cloud: crate::cloud_form::CloudUi,
    /// Harnesses for which `LoadPreferences` has been asked while Preferences is open.
    loaded_preference_harnesses: Vec<String>,
    /// Available harnesses for which `LoadCatalogue` has been asked while Preferences is open.
    loaded_catalogue_harnesses: Vec<String>,
    /// Focus handles for the sheet container and sidebar sections, created on first use.
    keys: Option<PrefsKeys>,
    /// Control to return focus to when the permission mode menu closes.
    pub(crate) mode_menu_return: Option<FocusHandle>,
}

/// How wide the sheet of Preferences is in a window of `window` points: as wide as the Mac's,
/// and no wider than the window less its margins. Returns the sheet's width and height.
pub fn sheet_extent(window: (f32, f32)) -> (f32, f32) {
    let fit = |wanted: f32, room: f32| wanted.min(room - 2.0 * desktop::PREFERENCES_INSET);
    (
        fit(preferences::WIDTH, window.0),
        fit(preferences::HEIGHT, window.1),
    )
}

/// The width of a panel's page in a sheet `sheet` points wide.
pub fn page_width(sheet: f32) -> f32 {
    sheet - preferences::SIDEBAR_WIDTH
}

/// Whether a harness row has to put its chips under its name: the page is too narrow for the
/// name, the chips and the status side by side.
pub fn rows_wrap(page: f32) -> bool {
    page < desktop::HARNESS_ROW_WIDE_MINIMUM
}

/// The theme `saved` holds; the default when none was chosen or this build no longer has it.
pub(crate) fn saved_theme(saved: &LocalPreferences) -> ThemeName {
    saved
        .theme
        .as_deref()
        .and_then(ThemeName::from_id)
        .unwrap_or(ThemeName::DEFAULT)
}

impl Prefs {
    pub fn section(&self) -> Section {
        self.section.unwrap_or(Section::Harnesses)
    }

    fn keys(&mut self, cx: &mut App) -> &PrefsKeys {
        self.keys.get_or_insert_with(|| PrefsKeys {
            sheet: cx.focus_handle(),
            sections: Section::ALL
                .iter()
                .map(|_| cx.focus_handle().tab_index(0).tab_stop(true))
                .collect(),
        })
    }

    pub(crate) fn section_handles(&mut self, cx: &mut App) -> Vec<FocusHandle> {
        self.keys(cx).sections.clone()
    }

    pub(crate) fn section_handle(&mut self, section: Section, cx: &mut App) -> FocusHandle {
        let index = Section::ALL.iter().position(|&s| s == section).unwrap_or(0);
        self.keys(cx).sections[index].clone()
    }

    pub(crate) fn section_has_focus(&self, window: &Window) -> bool {
        self.keys
            .as_ref()
            .is_some_and(|keys| keys.sections.iter().any(|h| h.is_focused(window)))
    }

    pub(crate) fn sheet_focus(&mut self, cx: &mut App) -> FocusHandle {
        self.keys(cx).sheet.clone()
    }

    pub(crate) fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        self.keys
            .as_ref()
            .is_some_and(|keys| keys.sheet.contains_focused(window, cx))
    }

    pub(crate) fn skill_form_shown(&self) -> bool {
        self.skill_form.as_ref().is_some_and(|form| form.shown)
    }

    /// Opens or closes `harness`'s permission mode list at `now`. A click that is the second half
    /// of the click that dismissed it leaves it closed.
    pub(crate) fn toggle_mode_menu(&mut self, harness: &str, now: Instant) -> bool {
        if let Some((closed, at)) = self.mode_menu_dismissed.take()
            && closed == harness
            && now.saturating_duration_since(at) < crate::open_menu::SAME_CLICK
        {
            return false;
        }
        let open = self.mode_menu.as_deref() == Some(harness);
        self.mode_menu = (!open).then(|| harness.to_owned());
        true
    }

    /// A click outside the open permission mode list closed it at `now`.
    pub(crate) fn dismiss_mode_menu(&mut self, now: Instant) -> bool {
        let Some(harness) = self.mode_menu.take() else {
            return false;
        };
        self.mode_menu_dismissed = Some((harness, now));
        true
    }

    /// Closes the lists and questions inside Preferences.
    fn close_popups(&mut self) {
        self.status_open = None;
        self.mode_menu = None;
        self.mode_menu_dismissed = None;
        self.mode_menu_return = None;
        self.skill_to_delete = None;
    }

    /// The sheet closed: what is typed in a form stays, all else goes.
    pub(crate) fn close(&mut self) {
        self.close_popups();
        self.loaded_preference_harnesses.clear();
        self.loaded_catalogue_harnesses.clear();
    }
}

impl Workbench {
    /// Preferences have just opened: the panels read what the engine holds, as the Mac's do when
    /// they appear.
    /// The Voice panel opens, or a model changed: the models are looked at again, on a thread of their
    /// own.
    pub(crate) fn look_at_voice_models(&self) {
        if let Some(models) = &self.voice_models {
            models.refresh();
        }
    }

    pub(crate) fn begin_prefs(&mut self, cx: &mut Context<Self>) {
        self.prefs.loaded_preference_harnesses.clear();
        self.prefs.loaded_catalogue_harnesses.clear();
        self.send(Command::LoadHarnesses { rescan: false });
        self.sync_harness_loads(true);
        self.send(Command::LoadUsage);
        self.send(Command::LoadSkills { workspace_id: None });
        self.send(Command::LoadReadiness);
        self.look_at_voice_models();
        self.focus_prefs_section(cx);
        cx.notify();
    }

    pub(crate) fn focus_prefs_section(&mut self, cx: &mut Context<Self>) {
        let section = self.prefs.section();
        self.field_request = Some(self.prefs.section_handle(section, cx));
    }

    /// Loads saved permission modes and catalogues for any harnesses that arrived or became
    /// available while Preferences is open.
    pub(crate) fn sync_harness_loads(&mut self, initial: bool) {
        self.sync_loads(initial, Self::send);
    }

    fn sync_loads(&mut self, initial: bool, mut send: impl FnMut(&mut Self, Command) -> bool) {
        let harnesses = self.state.harnesses().iter();
        let harnesses: Vec<_> = harnesses.map(|h| h.id.clone()).collect();
        let need = initial
            || harnesses
                .iter()
                .any(|id| !self.prefs.loaded_preference_harnesses.contains(id));
        let load = Command::LoadPreferences {
            harnesses: harnesses.clone(),
        };
        if need && send(self, load) {
            self.prefs.loaded_preference_harnesses = harnesses;
        }
        let avail = self.state.available_harnesses();
        let available: Vec<_> = avail.map(|h| h.id.clone()).collect();
        for harness in available {
            if !self.prefs.loaded_catalogue_harnesses.contains(&harness) {
                let load = Command::LoadCatalogue {
                    harness: harness.clone(),
                };
                if send(self, load) {
                    self.prefs.loaded_catalogue_harnesses.push(harness);
                }
            }
        }
    }

    pub(crate) fn select_section(&mut self, section: Section, cx: &mut Context<Self>) {
        // Choosing the panel that is open keeps what is half typed in it.
        if self.prefs.section() != section {
            self.prefs.close_popups();
            crate::cloud_form::forget_keys(self, cx);
            self.prefs.section = Some(section);
            self.focus_prefs_section(cx);
        } else {
            self.prefs.status_open = None;
            self.prefs.mode_menu = None;
            self.prefs.skill_to_delete = None;
        }
        if section == Section::Voice {
            self.look_at_voice_models();
        }
        cx.notify();
    }

    /// Writes a device-local choice; on failure, says so in the banner and logs it.
    pub(crate) fn save_local_preference(&mut self, edit: impl FnOnce(&mut LocalPreferences)) {
        if let Some(directory) = self.preferences.as_deref()
            && let Err(error) = LocalPreferences::change(directory, edit)
        {
            self.state.report_failure(
                kind::PREFERENCE_NOT_SAVED,
                &error.failure_kind(),
                "That choice could not be saved for the next launch.",
            );
        }
    }

    /// Applies `theme` at once and keeps it for the next launch, as the Mac does.
    pub(crate) fn select_theme(&mut self, theme: ThemeName, cx: &mut Context<Self>) {
        if self.theme != theme {
            self.theme = theme;
            self.save_local_preference(|saved| saved.theme = Some(theme.id().to_owned()));
        }
        cx.notify();
    }

    pub(crate) fn toggle_status(&mut self, harness: &str, cx: &mut Context<Self>) {
        let open = self.prefs.status_open.as_deref() == Some(harness);
        self.prefs.status_open = (!open).then(|| harness.to_owned());
        cx.notify();
    }

    pub(crate) fn toggle_mode_menu(&mut self, harness: &str, cx: &mut Context<Self>) {
        if self.prefs.toggle_mode_menu(harness, Instant::now()) {
            if self.prefs.mode_menu.is_some() {
                crate::views::menus::control_forgotten(cx);
                self.field_request = Some(self.focus.clone());
            } else {
                self.restore_mode_menu_focus(cx);
            }
            cx.notify();
        }
    }

    /// Returns focus to the chip that opened the permission mode menu, or to the current section.
    pub(crate) fn restore_mode_menu_focus(&mut self, cx: &mut Context<Self>) {
        crate::views::menus::control_forgotten(cx);
        if let Some(handle) = self.prefs.mode_menu_return.take() {
            self.field_request = Some(handle);
        } else if self.prefs_open() {
            self.focus_prefs_section(cx);
        }
    }

    pub(crate) fn make_default_harness(&mut self, harness: &str, cx: &mut Context<Self>) {
        self.send(Command::SetPreferredHarness {
            harness: harness.to_owned(),
        });
        self.prefs.status_open = None;
        cx.notify();
    }

    /// The permission mode new panes of `harness` start in; `None` keeps the harness's own.
    pub(crate) fn set_default_mode(
        &mut self,
        harness: &str,
        mode: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.send(Command::SetDefaultMode {
            harness: harness.to_owned(),
            mode,
        });
        self.prefs.mode_menu = None;
        self.restore_mode_menu_focus(cx);
        cx.notify();
    }

    /// Opens Preferences on the usage of `provider`: what a click on its ring does.
    pub(crate) fn open_usage(&mut self, provider: UsageProvider, cx: &mut Context<Self>) {
        self.prefs.usage_provider = Some(provider);
        self.select_section(Section::Usage, cx);
        if !self.prefs_open() {
            self.toggle_menu(Menu::Settings, cx);
        }
    }

    pub(crate) fn select_usage_provider(
        &mut self,
        provider: UsageProvider,
        cx: &mut Context<Self>,
    ) {
        self.prefs.usage_provider = Some(provider);
        cx.notify();
    }

    pub(crate) fn refresh_usage(
        &mut self,
        provider: Option<UsageProvider>,
        cx: &mut Context<Self>,
    ) {
        self.send(Command::RefreshUsage { provider });
        cx.notify();
    }

    /// Opens the form that makes a skill, or brings back a kept draft.
    pub(crate) fn begin_skill(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = self.prefs.skill_form.as_mut() {
            form.shown = true;
            let name = form.name.clone();
            self.focus_field_when_drawn(&name, cx);
            cx.notify();
            return;
        }
        let palette = self.theme.palette();
        // Return creates the skill, but adds a line in its instructions.
        let field = |many_lines: bool, cx: &mut Context<Self>| {
            let field = new_form_field(palette, cx);
            cx.subscribe(&field, move |this, field, event, cx| match event {
                ComposerEvent::Submit if many_lines => {
                    field.update(cx, |field, cx| field.insert("\n", cx));
                }
                ComposerEvent::Submit => this.create_skill(cx),
                ComposerEvent::Dismiss => this.escape_skill(cx),
                ComposerEvent::Attach => {}
            })
            .detach();
            field
        };
        let form = SkillForm {
            name: field(false, cx),
            description: field(false, cx),
            instructions: field(true, cx),
            submitting: None,
            shown: true,
        };
        self.focus_field_when_drawn(&form.name, cx);
        self.prefs.skill_form = Some(form);
        cx.notify();
    }

    /// Escape puts the skill form away; what was typed in it waits for the next "New skill".
    pub(crate) fn escape_skill(&mut self, cx: &mut Context<Self>) {
        let keep = self.prefs.skill_form.as_ref().is_some_and(|form| {
            let fields = [&form.name, &form.description, &form.instructions];
            form.submitting.is_some() || !untouched(&fields, cx)
        });
        self.leave_skill(keep, cx);
    }

    pub(crate) fn cancel_skill(&mut self, cx: &mut Context<Self>) {
        self.leave_skill(false, cx);
    }

    fn leave_skill(&mut self, keep: bool, cx: &mut Context<Self>) {
        let form = self.prefs.skill_form.as_mut();
        let was_shown = form.is_some_and(|form| std::mem::take(&mut form.shown));
        if !keep {
            self.prefs.skill_form = None;
        }
        if was_shown && self.prefs_open() {
            self.focus_prefs_section(cx);
        }
        cx.notify();
    }

    /// Makes the skill the form describes; the engine tells when the list changes.
    pub(crate) fn create_skill(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.prefs.skill_form.as_ref() else {
            return;
        };
        if form.submitting.is_some() {
            return;
        }
        let read = |field: &Entity<ComposerField>| field.read(cx).draft().text().trim().to_owned();
        let (name, description, instructions) = (
            read(&form.name),
            read(&form.description),
            read(&form.instructions),
        );
        if name.is_empty() || description.is_empty() {
            return;
        }
        let ticket = self.next_ticket();
        if self.send(Command::CreateSkill {
            name,
            description,
            instructions,
            ticket,
        }) && let Some(form) = self.prefs.skill_form.as_mut()
        {
            form.submitting = Some(ticket);
        }
        cx.notify();
    }

    pub(crate) fn skill_created(&mut self, ticket: u64, cx: &mut Context<Self>) {
        if self
            .prefs
            .skill_form
            .as_ref()
            .is_some_and(|form| form.submitting == Some(ticket))
        {
            self.cancel_skill(cx);
        }
    }

    pub(crate) fn skill_create_failed(&mut self, ticket: u64) {
        if let Some(form) = self.prefs.skill_form.as_mut() {
            form.submitting.take_if(|sent| *sent == ticket);
        }
    }

    /// Deletes a skill on the second press, as the Mac asks first.
    pub(crate) fn delete_skill(&mut self, name: &str, clicks: usize, cx: &mut Context<Self>) {
        if self.prefs.skill_to_delete.as_deref() == Some(name) {
            if !soyeht_client::switch::may_end(clicks) {
                return;
            }
            self.send(Command::DeleteSkill {
                name: name.to_owned(),
            });
            self.prefs.skill_to_delete = None;
        } else {
            self.prefs.skill_to_delete = Some(name.to_owned());
        }
        cx.notify();
    }

    /// Whether Preferences are the open menu.
    pub(crate) fn prefs_open(&self) -> bool {
        self.menus.is_open(&Menu::Settings)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn fail_harnesses(this: &mut Workbench, cx: &mut Context<Workbench>) {
        for _ in 0..10 {
            if this.state.harness_list(None) == soyeht_client::HarnessList::Failed {
                break;
            }
            this.apply(vec![soyeht_client::Event::HarnessesFailed], cx);
        }
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("soyeht-theme-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        path
    }

    #[test]
    fn the_chosen_theme_is_the_one_the_next_launch_opens_in() {
        let directory = scratch("chosen");
        assert_eq!(
            saved_theme(&LocalPreferences::load(&directory)),
            ThemeName::DEFAULT,
            "a first launch opens in the default"
        );
        for theme in ThemeName::ALL.iter().copied() {
            LocalPreferences::change(&directory, |saved| {
                saved.theme = Some(theme.id().to_owned())
            })
            .unwrap();
            assert_eq!(saved_theme(&LocalPreferences::load(&directory)), theme);
        }
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_theme_chosen_before_the_default_changed_is_kept() {
        let milk = LocalPreferences {
            theme: Some("neoMilk".into()),
            ..LocalPreferences::default()
        };
        assert_eq!(saved_theme(&milk), ThemeName::NeoMilk);
        assert_ne!(saved_theme(&milk), ThemeName::DEFAULT);
        let default = LocalPreferences::default();
        assert_eq!(saved_theme(&default), ThemeName::NeoSunriseGold);
    }

    #[test]
    fn a_theme_this_build_does_not_know_falls_back_to_the_default() {
        for theme in ["neoRemovedYesterday", ""] {
            let saved = LocalPreferences {
                theme: Some(theme.into()),
                ..LocalPreferences::default()
            };
            assert_eq!(saved_theme(&saved), ThemeName::DEFAULT);
        }
    }

    #[test]
    fn the_names_are_the_ones_the_mac_persists() {
        assert_eq!(ThemeName::NeoDeepForest.id(), "neoDeepForest");
        for theme in ThemeName::ALL.iter().copied() {
            assert_eq!(ThemeName::from_id(theme.id()), Some(theme));
        }
        assert_eq!(ThemeName::from_id("Neo · Milk"), None);
    }

    #[test]
    fn the_harnesses_open_first() {
        assert_eq!(Prefs::default().section(), Section::Harnesses);
    }

    #[test]
    fn clicking_an_open_mode_chip_closes_it_instead_of_reopening_it() {
        let start = Instant::now();
        let mut prefs = Prefs::default();
        assert!(prefs.toggle_mode_menu("claude", start));
        assert_eq!(prefs.mode_menu.as_deref(), Some("claude"));
        assert!(prefs.dismiss_mode_menu(start));
        assert_eq!(prefs.mode_menu, None);
        let same_click = start + std::time::Duration::from_millis(50);
        assert!(!prefs.toggle_mode_menu("claude", same_click));
        assert_eq!(prefs.mode_menu, None);
        // The next click opens it again, and clicking another harness opens that one at once.
        let next = start + std::time::Duration::from_millis(60);
        assert!(prefs.toggle_mode_menu("claude", next));
        assert!(prefs.dismiss_mode_menu(next));
        assert!(prefs.toggle_mode_menu("codex", next));
        assert_eq!(prefs.mode_menu.as_deref(), Some("codex"));
    }

    #[test]
    fn the_sheet_fits_the_smallest_window_and_its_rows_wrap_there() {
        let (width, height) = sheet_extent((640.0, 440.0));
        assert!(width > 0.0 && width <= 640.0 - 2.0 * desktop::PREFERENCES_INSET);
        assert!(height > 0.0 && height <= 440.0 - 2.0 * desktop::PREFERENCES_INSET);
        assert!(page_width(width) > 0.0);
        assert!(
            rows_wrap(page_width(width)),
            "the rows cannot hold side by side here"
        );
        // The window of the audit and the default window.
        assert!(rows_wrap(page_width(sheet_extent((960.0, 640.0)).0)));
        // The sheet is 880 wide, so a page of 672 points holds the chips under the name.
        assert!(rows_wrap(page_width(sheet_extent((1280.0, 800.0)).0)));
    }

    #[gpui::test]
    fn the_skill_form_keeps_its_text_after_a_refusal_and_closes_after_skill_created(
        cx: &mut gpui::TestAppContext,
    ) {
        crate::tasks_ui::tests::assert_ticketed_form(
            cx,
            |this, cx| {
                this.begin_skill(cx);
                let form = this.prefs.skill_form.as_ref().unwrap();
                for (field, text) in [
                    (form.name.clone(), "review"),
                    (form.description.clone(), "Checks diffs"),
                    (form.instructions.clone(), "Keep every word"),
                ] {
                    field.update(cx, |field, cx| field.replace(text, cx));
                }
            },
            Workbench::create_skill,
            |this| this.prefs.skill_form.as_ref().map(|form| form.submitting),
            |this, cx| {
                let form = this.prefs.skill_form.as_ref().unwrap();
                assert_eq!(form.name.read(cx).draft().text(), "review");
                assert_eq!(form.description.read(cx).draft().text(), "Checks diffs");
                assert_eq!(form.instructions.read(cx).draft().text(), "Keep every word");
            },
            |ticket| soyeht_client::Event::SkillCreated { ticket },
        );
    }

    /// A window with Preferences open and nothing chosen in them.
    fn opened(cx: &mut gpui::TestAppContext) -> gpui::Entity<Workbench> {
        let workbench = crate::workbench::machines::testing::agent_window(cx);
        workbench.update(cx, |this, cx| this.toggle_menu(Menu::Settings, cx));
        workbench
    }

    /// Starts a skill with a name typed, and gives the field of the name.
    fn named_skill(
        this: &mut Workbench,
        cx: &mut Context<Workbench>,
    ) -> gpui::Entity<crate::composer_field::ComposerField> {
        this.select_section(Section::Skills, cx);
        this.begin_skill(cx);
        let name = this.prefs.skill_form.as_ref().unwrap().name.clone();
        name.update(cx, |field, cx| field.replace("review", cx));
        name
    }

    #[gpui::test]
    fn closing_preferences_closes_its_permission_menu(cx: &mut gpui::TestAppContext) {
        let workbench = opened(cx);
        workbench.update(cx, |this, cx| {
            this.toggle_mode_menu("claude", cx);
            assert_eq!(this.prefs.mode_menu.as_deref(), Some("claude"));
            this.close_menu(cx);
            assert_eq!(this.prefs.mode_menu, None);

            this.toggle_menu(Menu::Overflow, cx);
            assert!(this.escape_menu(cx));
            assert!(!this.menus.any_open(), "Escape was not eaten");

            this.toggle_menu(Menu::Overflow, cx);
            this.dismiss_menu(cx);
            assert!(!this.menus.any_open(), "outside click was not eaten");
        });
    }

    #[gpui::test]
    fn escape_on_another_section_keeps_the_hidden_skill_draft(cx: &mut gpui::TestAppContext) {
        let workbench = opened(cx);
        workbench.update(cx, |this, cx| {
            let name = named_skill(this, cx);
            this.select_section(Section::Harnesses, cx);
            assert!(this.escape_menu(cx));
            assert!(!this.prefs_open());
            assert!(this.prefs.skill_form.is_some());
            assert_eq!(name.read(cx).draft().text(), "review");
        });
    }

    #[gpui::test]
    fn drafts_survive_section_change_and_outside_click_without_secret_key(
        cx: &mut gpui::TestAppContext,
    ) {
        let workbench = opened(cx);
        workbench.update(cx, |this, cx| {
            let name = named_skill(this, cx);
            let instructions = this.prefs.skill_form.as_ref().unwrap().instructions.clone();
            instructions.update(cx, |_, cx| cx.emit(ComposerEvent::Submit));

            this.select_section(Section::Voice, cx);
            crate::cloud_form::begin(this, cx);
            let cloud_name = this.prefs.cloud.form.as_ref().unwrap().name.clone();
            // The field itself, as its undo history holds the key too.
            let key = |this: &Workbench| this.prefs.cloud.form.as_ref().unwrap().key.clone();
            let typed = key(this);
            cloud_name.update(cx, |field, cx| field.replace("Speech", cx));
            typed.update(cx, |field, cx| field.replace("sk-secret", cx));

            this.select_section(Section::Harnesses, cx);
            assert_eq!(cloud_name.read(cx).draft().text(), "Speech");
            assert_ne!(key(this), typed);
            assert_eq!(key(this).read(cx).draft().text(), "");

            this.toggle_mode_menu("claude", cx);
            this.delete_skill("review", 1, cx);
            key(this).update(cx, |field, cx| field.replace("sk-secret", cx));
            this.field_request = None;
            this.open_usage(UsageProvider::Claude, cx);
            assert_eq!(this.prefs.section(), Section::Usage);
            assert_eq!(this.prefs.usage_provider, Some(UsageProvider::Claude));
            assert!(this.prefs.mode_menu.is_none() && this.prefs.skill_to_delete.is_none());
            assert_eq!(key(this).read(cx).draft().text(), "");
            let usage = this.prefs.section_handle(Section::Usage, cx);
            assert_eq!(this.field_request, Some(usage));

            key(this).update(cx, |field, cx| field.replace("sk-secret", cx));
            this.dismiss_menu(cx);
            assert!(!this.prefs_open());
            assert_eq!(name.read(cx).draft().text(), "review");
            assert_eq!(cloud_name.read(cx).draft().text(), "Speech");
            assert_eq!(key(this).read(cx).draft().text(), "");
        });
        // An event reaches its listener after the update: Return in the instructions was a new line,
        // and the skill was not sent.
        workbench.read_with(cx, |this, cx| {
            let form = this.prefs.skill_form.as_ref().unwrap();
            assert_eq!(form.instructions.read(cx).draft().text(), "\n");
            assert!(form.submitting.is_none());
        });
    }

    #[gpui::test]
    fn preferences_loads_modes_and_catalogues_when_harnesses_arrive_or_grow(
        cx: &mut gpui::TestAppContext,
    ) {
        let h = |id: &str, available: bool| -> soyeht_protocol::HarnessInfo {
            serde_json::from_value(serde_json::json!({
                "id": id, "name": id, "available": available,
                "capabilities": [], "options": [], "authMethods": []
            }))
            .unwrap()
        };
        let workbench = opened(cx);
        workbench.update(cx, |this, cx| {
            assert!(this.prefs.loaded_preference_harnesses.is_empty());
            assert!(this.prefs.loaded_catalogue_harnesses.is_empty());

            fail_harnesses(this, cx);
            let apply = |this: &mut Workbench, list, cx: &mut Context<Workbench>| {
                this.apply(vec![soyeht_client::Event::Harnesses(list, None)], cx);
            };
            apply(this, vec![h("claude", true), h("codex", false)], cx);
            assert_eq!(this.prefs.loaded_preference_harnesses, ["claude", "codex"]);
            assert_eq!(this.prefs.loaded_catalogue_harnesses, ["claude"]);

            apply(this, vec![h("claude", true), h("codex", true)], cx);
            assert_eq!(this.prefs.loaded_catalogue_harnesses, ["claude", "codex"]);

            this.prefs.close();
            this.sync_loads(true, |_, _| false);
            assert!(this.prefs.loaded_preference_harnesses.is_empty());
            assert!(this.prefs.loaded_catalogue_harnesses.is_empty());
            this.sync_loads(false, Workbench::send);
            assert_eq!(this.prefs.loaded_preference_harnesses, ["claude", "codex"]);
            assert_eq!(this.prefs.loaded_catalogue_harnesses, ["claude", "codex"]);
        });
    }
}
