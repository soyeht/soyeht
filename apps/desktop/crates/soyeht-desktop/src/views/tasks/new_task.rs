//! The new-task form: a title, a description, what must not change, who runs it and a few
//! options, in a panel over the surface.

use crate::composer_field::ComposerField;
use crate::{
    shortcuts,
    tasks_ui::NewChoice,
    theme::{Palette, desktop, layout, pane_interior, space, type_scale},
    views::{
        form_fields::{editor, label, single_line},
        harness_menu::not_listed,
        menus,
        prelude::*,
        sheet,
        ui::{close_button, select_box, switch},
    },
};
use gpui::{App, Entity, Stateful};
use soyeht_client::{Connection, harness_picker, tasks};
use soyeht_protocol::TaskPriority;

/// The wording of the form.
const TITLE: &str = "New task";
const SUBTITLE: &str =
    "It enters this workspace list. An agent can claim it, or you can dispatch it.";
const WHO_WILL_RUN: &str = "WHO WILL RUN";
const USE_DEFAULT: &str = "Use workspace default";
const CREATE_IN_LIST: &str = "Create in list";
const CREATE_AND_DISPATCH: &str = "Create and dispatch";

/// The card at the top of the surface and never taller than it: a longer form scrolls.
fn over_the_surface(card: Stateful<Div>) -> AnyElement {
    column()
        .absolute()
        .top(px(space::X8))
        .bottom(px(space::X8))
        .left_0()
        .right_0()
        .items_center()
        .child(card)
        .into_any_element()
}

impl Workbench {
    pub(super) fn new_task_sheet(
        &mut self,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let [title, description, must_not_change] = self.new_task_text(cx)?;
        let form = self.tasks_ui.form.as_ref().filter(|form| form.shown)?;
        let missing = tasks::missing_required_fields(&title, &description, &must_not_change);
        let harness_name = form
            .harness
            .as_ref()
            .and_then(|harness| self.state.harness_name(harness))
            .map(str::to_owned);
        let valid = missing.is_empty() && (form.workspace_default || form.harness.is_some());
        let hint = tasks::action_hint(
            &missing,
            form.workspace_default,
            form.harness.as_deref().unwrap_or_default(),
            &format!(
                "{} create \u{b7} {} create & dispatch",
                shortcuts::CREATE_TASK.label(),
                shortcuts::CREATE_AND_DISPATCH_TASK.label()
            ),
        );
        let submitting = form.submitting.is_some();
        let connected = self.state.connection == Connection::Connected;
        let error = form.error.clone();
        let (priority, worktree, choice) =
            (form.priority.clone(), form.create_worktree, form.choice);
        let dependencies: Vec<String> = form.dependencies.iter().cloned().collect();
        let runner =
            tasks::runner_title(form.workspace_default, harness_name.as_deref(), None, None);
        let default_runner = form.workspace_default;
        let fields = [
            form.title.clone(),
            form.description.clone(),
            form.how_to_verify.clone(),
            form.must_not_change.clone(),
        ];
        let choices = self.new_task_choices(choice, palette, cx);
        let options = [
            (NewChoice::Priority, Icon::Hash, priority_label(&priority)),
            (
                NewChoice::Worktree,
                Icon::Branch,
                if worktree { "worktree" } else { "workspace" }.to_owned(),
            ),
            (
                NewChoice::Dependencies,
                Icon::Circle,
                tasks::dependency_title(&dependencies),
            ),
        ];
        Some(over_the_surface(
            sheet::card(palette, "new-task-sheet")
                .w(px(layout::NEW_TASK_SHEET_WIDTH))
                .max_h_full()
                .overflow_y_scroll()
                .child(sheet_header(palette, cx))
                .child(fields_section(palette, &fields, cx))
                .child(
                    column()
                        .gap(px(space::X8))
                        .child(label(palette, WHO_WILL_RUN))
                        .child(
                            row()
                                .gap(px(space::X10))
                                .child(pill(
                                    palette,
                                    "new-task-runner",
                                    Icon::Cpu,
                                    runner,
                                    choice == Some(NewChoice::Runner),
                                    cx,
                                    |this, cx| this.pick_new_choice(NewChoice::Runner, cx),
                                ))
                                .child(spacer())
                                .child(self.default_runner_switch(default_runner, palette, cx)),
                        ),
                )
                .child(
                    row()
                        .gap(px(space::X8))
                        .children(options.map(|(which, glyph, text)| {
                            pill(
                                palette,
                                &format!("new-task-{which:?}"),
                                glyph,
                                text,
                                choice == Some(which),
                                cx,
                                move |this, cx| this.pick_new_choice(which, cx),
                            )
                        })),
                )
                .children(choices)
                .children(error.map(|message| {
                    div()
                        .text_size(px(type_scale::CONTROL))
                        .text_color(rgb(palette.danger()))
                        .child(SharedString::from(message))
                }))
                .child(footer(
                    palette,
                    hint,
                    valid && connected && !submitting,
                    valid,
                    cx,
                )),
        ))
    }

    /// The switch that runs the task with the workspace's default agent.
    fn default_runner_switch(
        &mut self,
        on: bool,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        row()
            .id("new-task-default")
            .gap(px(space::X6))
            .cursor_pointer()
            .own_press()
            .chrome()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(type_scale::CONTROL))
            .text_color(rgb(palette.secondary))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.edit_new_task(cx, |form| form.workspace_default = !form.workspace_default)
            }))
            .child(USE_DEFAULT)
            .child(switch(on, palette))
            .into_any_element()
    }

    fn pick_new_choice(&mut self, choice: NewChoice, cx: &mut Context<Self>) {
        self.edit_new_task(cx, |form| {
            form.choice = if form.choice == Some(choice) {
                None
            } else {
                Some(choice)
            };
        });
    }

    /// The agents that can run the task, or why there is none to pick.
    fn runner_choices(
        &mut self,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let rows: Vec<AnyElement> = self
            .state
            .available_harnesses()
            .map(|harness| {
                let (harness_id, name) = (harness.id.clone(), harness.name.clone());
                let checked = self.tasks_ui.form.as_ref().is_some_and(|form| {
                    !form.workspace_default && form.harness.as_deref() == Some(harness.id.as_str())
                });
                menus::on_pick(
                    menus::choice(palette, &harness_id.clone(), name, checked),
                    cx,
                    move |this, cx| {
                        let harness_id = harness_id.clone();
                        this.edit_new_task(cx, move |form| {
                            form.workspace_default = false;
                            form.harness = Some(harness_id);
                            form.choice = None;
                        })
                    },
                )
            })
            .collect();
        if !rows.is_empty() {
            return rows;
        }
        let list = self.state.harness_list(None);
        let unlisted = not_listed(list, palette, "retry-runners", cx);
        let why =
            unlisted.unwrap_or_else(|| menus::note(palette, harness_picker::none_available()));
        vec![why.into_any_element()]
    }

    /// The choices of the option that is open.
    fn new_task_choices(
        &mut self,
        open: Option<NewChoice>,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let open = open?;
        let rows: Vec<AnyElement> = match open {
            NewChoice::Priority => Self::priorities()
                .iter()
                .map(|priority| {
                    let value = priority.clone();
                    let checked = self
                        .tasks_ui
                        .form
                        .as_ref()
                        .is_some_and(|form| form.priority == value);
                    menus::on_pick(
                        menus::choice(
                            palette,
                            tasks::priority_title(priority),
                            tasks::priority_title(priority),
                            checked,
                        ),
                        cx,
                        move |this, cx| {
                            let value = value.clone();
                            this.edit_new_task(cx, move |form| {
                                form.priority = value;
                                form.choice = None;
                            })
                        },
                    )
                })
                .collect(),
            NewChoice::Worktree => [
                (true, "Create a task worktree"),
                (false, "Use the workspace directly"),
            ]
            .into_iter()
            .map(|(value, text)| {
                let checked = self
                    .tasks_ui
                    .form
                    .as_ref()
                    .is_some_and(|form| form.create_worktree == value);
                menus::on_pick(
                    menus::choice(palette, text, text, checked),
                    cx,
                    move |this, cx| {
                        this.edit_new_task(cx, move |form| {
                            form.create_worktree = value;
                            form.choice = None;
                        })
                    },
                )
            })
            .collect(),
            NewChoice::Dependencies => {
                let workspace = self
                    .tasks_ui
                    .form
                    .as_ref()
                    .and_then(|form| form.workspace_id.clone())
                    .unwrap_or_default();
                let held: Vec<(String, String)> = self
                    .state
                    .tasks_in(&workspace)
                    .map(|task| (task.task_id.clone(), tasks::dispatch_label(task)))
                    .collect();
                if held.is_empty() {
                    vec![
                        menus::note(palette, "No tasks in this workspace yet.")
                            .debug_selector(|| "new-task-dependencies-empty".to_owned())
                            .into_any_element(),
                    ]
                } else {
                    held.into_iter()
                        .map(|(task_id, label)| {
                            let checked = self
                                .tasks_ui
                                .form
                                .as_ref()
                                .is_some_and(|form| form.dependencies.contains(&task_id));
                            menus::on_pick(
                                menus::choice(palette, &task_id, label, checked),
                                cx,
                                move |this, cx| {
                                    let task_id = task_id.clone();
                                    this.edit_new_task(cx, move |form| {
                                        if !form.dependencies.remove(&task_id) {
                                            form.dependencies.insert(task_id);
                                        }
                                    })
                                },
                            )
                        })
                        .collect()
                }
            }
            NewChoice::Runner => self.runner_choices(palette, cx),
        };
        Some(menus::list(rows).max_h(px(pane_interior::STACK_SPACING * 14.0)))
    }
}

fn priority_label(priority: &TaskPriority) -> String {
    tasks::priority_title(priority).to_lowercase()
}

/// A raised pill that opens or closes the choices of an option.
fn pill(
    palette: &'static Palette,
    key: &str,
    glyph: Icon,
    text: String,
    open: bool,
    cx: &mut Context<Workbench>,
    pressed: impl Fn(&mut Workbench, &mut Context<Workbench>) + 'static,
) -> AnyElement {
    select_box(palette, id("pill", key), glyph, text, open)
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| pressed(this, cx)))
        .into_any_element()
}

/// Create (raised) and Create and dispatch (the accent), disabled until the form is complete.
fn action(
    palette: &'static Palette,
    key: &str,
    text: &str,
    dispatch: bool,
    enabled: bool,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    sheet::button(palette, id("action", key), dispatch)
        .when(!enabled, |button| {
            button.opacity(pane_interior::DISABLED_OPACITY)
        })
        .when(enabled, |button| button.cursor_pointer())
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            if enabled {
                this.submit_new_task(dispatch, cx);
            }
        }))
        .children(dispatch.then(|| icon(Icon::Send, desktop::INLINE_GLYPH, palette.on_accent)))
        .child(SharedString::from(text.to_owned()))
        .into_any_element()
}

/// The title of the panel and the way to close it.
fn sheet_header(palette: &'static Palette, cx: &mut Context<Workbench>) -> AnyElement {
    sheet::header(
        palette,
        TITLE,
        SUBTITLE,
        close_button("new-task-close", palette)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_new_task(cx))),
    )
}

/// The title, the description, how to verify and what must not change, each in a well.
fn fields_section(palette: &Palette, fields: &[Entity<ComposerField>; 4], cx: &App) -> Div {
    let line = |heading: &'static str, field: &Entity<ComposerField>| {
        column()
            .gap(px(space::X6))
            .child(label(palette, heading))
            .child(single_line(palette, field, cx))
    };
    column()
        .gap(px(space::X10))
        .child(line("TITLE \u{b7} REQUIRED", &fields[0]))
        .child(editor(
            palette,
            "DESCRIPTION \u{b7} REQUIRED",
            (&fields[1], layout::TASK_EDITOR_HEIGHT),
            cx,
        ))
        .child(line("HOW TO VERIFY \u{b7} OPTIONAL", &fields[2]))
        .child(editor(
            palette,
            "MUST NOT CHANGE \u{b7} REQUIRED",
            (&fields[3], layout::TASK_EDITOR_HEIGHT),
            cx,
        ))
}

/// What the form says about what is missing, and the two ways to create the task.
fn footer(
    palette: &'static Palette,
    hint: String,
    enabled: bool,
    complete: bool,
    cx: &mut Context<Workbench>,
) -> Div {
    row()
        .gap(px(space::X10))
        .pt(px(space::X6))
        .child(
            grow()
                .truncate()
                .chrome()
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(type_scale::CONTROL))
                .text_color(rgb(if complete {
                    palette.muted
                } else {
                    palette.warning()
                }))
                .child(SharedString::from(hint)),
        )
        .child(action(
            palette,
            "new-task-create",
            CREATE_IN_LIST,
            false,
            enabled,
            cx,
        ))
        .child(action(
            palette,
            "new-task-dispatch",
            CREATE_AND_DISPATCH,
            true,
            enabled,
            cx,
        ))
}

#[cfg(test)]
mod tests {
    use crate::{destination::Destination, tasks_ui::NewChoice, workbench::machines::testing};
    use gpui::TestAppContext;
    use soyeht_client::Event;

    #[gpui::test]
    fn dependencies_picker_shows_a_note_when_the_workspace_has_no_tasks(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, cx| {
            testing::tell(this, vec![Event::Connected(testing::snapshot("agent"))], cx);
            this.select_destination(Destination::Tasks, cx);
            this.open_new_task(cx);
            this.pick_new_choice(NewChoice::Dependencies, cx);
        });
        assert!(testing::draws(
            cx,
            &workbench,
            "new-task-dependencies-empty"
        ));
    }
}
