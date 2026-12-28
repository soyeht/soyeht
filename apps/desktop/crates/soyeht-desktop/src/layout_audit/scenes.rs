//! The views the audit renders, and the sizes it renders them at.

use super::{Render, capture::Frame};
use crate::{fixture, open_menu::Menu, theme::ThemeName, workbench::Workbench};
use gpui::Context;
use serde_json::{Value, json};
use soyeht_client::{Event, keep_awake::Event as KeepAwakeEvent, login_start::Registration};
use soyeht_protocol::{EventName, HarnessEnvironmentIssue};
use std::path::{Path, PathBuf};

/// The sizes of a window people use, and the smallest the window can be.
pub(super) const SIZES: [(f32, f32); 4] = [
    (1280.0, 800.0),
    (1440.0, 900.0),
    (1920.0, 1080.0),
    (crate::window_size::MINIMUM.0, crate::window_size::MINIMUM.1),
];

/// What a scene changes in the window once it is open, before it draws. `scratch` is a folder of
/// the run's own, for a scene that needs one; it is removed when the scene has been drawn.
pub(super) type Prepare = std::rc::Rc<dyn Fn(&mut Workbench, &Path, &mut Context<Workbench>)>;

/// A folder that is made for one render and removed with it.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Scratch(std::env::temp_dir().join(format!(
            "soyeht-layout-audit-{}-{number}",
            std::process::id()
        )))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Nothing to report for a folder that was never made, and a test run leaves no trace.
        std::fs::remove_dir_all(&self.0).unwrap_or_default();
    }
}

/// A view of the recorded state: the workspace it opens on and what is open over it.
pub(super) struct Scene {
    pub name: String,
    pub features: bool,
    /// The recorded state is the one with moves in it: a chip, a record, an arrival and the banner.
    pub moves: bool,
    pub workspace: &'static str,
    pub open: Option<&'static str>,
    /// The workspace's panes stacked in a column, as many as it holds up to this number.
    pub stacked: Option<usize>,
    /// The workspace's folder is one the person has not yet decided to trust.
    pub undecided_trust: bool,
    pub prepare: Option<Prepare>,
    /// How many panes the audit must find laid out in their slots, to know the check of a pane's
    /// body ran (0 for a scene that does not claim it).
    pub bodies: usize,
    /// Text the frame must paint, to know the scene drew the state it is named after.
    pub shows: &'static [&'static str],
}

impl Scene {
    fn new(name: impl Into<String>, features: bool, workspace: &'static str) -> Scene {
        Scene {
            name: name.into(),
            features,
            moves: false,
            workspace,
            open: None,
            stacked: None,
            undecided_trust: false,
            prepare: None,
            bodies: 0,
            shows: &[],
        }
    }

    fn with_moves(mut self) -> Scene {
        self.moves = true;
        self
    }

    fn opened(mut self, open: &'static str) -> Scene {
        self.open = Some(open);
        self
    }

    fn stacked(mut self, count: usize) -> Scene {
        self.stacked = Some(count);
        self
    }

    fn untrusted(mut self) -> Scene {
        self.undecided_trust = true;
        self
    }

    fn with_bodies(mut self, count: usize) -> Scene {
        self.bodies = count;
        self
    }

    fn showing(mut self, shows: &'static [&'static str]) -> Scene {
        self.shows = shows;
        self
    }

    fn prepared(
        mut self,
        prepare: impl Fn(&mut Workbench, &Path, &mut Context<Workbench>) + 'static,
    ) -> Scene {
        self.prepare = Some(std::rc::Rc::new(prepare));
        self
    }
}

fn recorded(features: bool, moves: bool) -> Value {
    let text = if moves {
        include_str!("../../examples/design_audit_move.json")
    } else if features {
        include_str!("../../examples/design_audit_features.json")
    } else {
        include_str!("../../examples/design_audit.json")
    };
    serde_json::from_str(text).unwrap_or(Value::Null)
}

/// The workspaces of the recorded state that draw panes.
fn workspaces(features: bool) -> Vec<&'static str> {
    let ids: &[&str] = if features {
        &["ws-cards", "ws-cards2", "ws-attach", "ws-loop"]
    } else {
        &[
            "ws-ci",
            "ws-mix",
            "ws-cinema",
            "ws-rows",
            "ws-markdown",
            "ws-auth",
            "ws-editor",
            "ws-empty",
        ]
    };
    ids.to_vec()
}

/// What a window on a software renderer says, as it says it on a machine with no graphics card.
fn software_note() -> String {
    let specs = gpui::GpuSpecs {
        is_software_emulated: true,
        device_name: "llvmpipe (LLVM 21.1.8, 128 bits)".into(),
        driver_name: "llvmpipe".into(),
        driver_info: "Mesa 26.0.8-1ubuntu0.3 (LLVM 21.1.8)".into(),
    };
    crate::graphics::software_note(Some(&specs)).unwrap_or_default()
}

/// The engine's word about the wake lock, as the window learns it on connecting (contract 27):
/// held with the lid not covered and a battery in use (the popover says both notes), let go at
/// the floor, and refused by the system.
const POWER_STATES: [(&str, &str, i64); 3] = [
    (
        "held, with the notes",
        r#"{"keepAwake": true, "state": "held", "lidCovered": false, "batteryPercent": 62}"#,
        50,
    ),
    (
        "paused at the floor",
        r#"{"keepAwake": true, "state": "paused", "pausedReason": "battery_floor",
            "lidCovered": false, "batteryPercent": 19}"#,
        20,
    ),
    (
        "refused by the system",
        r#"{"keepAwake": true, "state": "failed", "lidCovered": false}"#,
        100,
    ),
];

/// The keep-awake button, popover and Setup block in each state the engine can say.
fn power_scenes() -> Vec<Scene> {
    let mut scenes = Vec::new();
    for (name, status, floor) in POWER_STATES {
        let power = move |wb: &mut Workbench, _: &Path, _: &mut Context<Workbench>| {
            let status = serde_json::from_str(status).unwrap_or_else(|error| {
                panic!("the lock's state is not the wire's shape: {error}")
            });
            wb.state
                .apply(Event::KeepAwake(KeepAwakeEvent::Loaded { status, floor }));
        };
        let views = [
            ("the keep-awake popover", "ws-ci", None, true),
            (
                "the keep-awake panel of setup",
                "ws-ci",
                Some("settings:setup"),
                false,
            ),
            ("the keep-awake button", "ws-mix", None, false),
        ];
        for (view, workspace, open, open_popover) in views {
            let scene = Scene::new(format!("{view} {name}"), false, workspace).prepared(
                move |wb, path, cx| {
                    power(wb, path, cx);
                    if open_popover {
                        wb.toggle_menu(Menu::KeepAwake, cx);
                    }
                },
            );
            scenes.push(match open {
                Some(open) => scene.opened(open),
                None => scene,
            });
        }
    }
    scenes
}

/// Each workspace of the recorded state as it opens.
fn workspace_scenes() -> Vec<Scene> {
    let mut scenes = Vec::new();
    for features in [false, true] {
        for workspace in workspaces(features) {
            scenes.push(Scene::new(
                format!("workspace {workspace}"),
                features,
                workspace,
            ));
        }
    }
    scenes
}

/// Panes that share a workspace's height or one slot, with their bodies checked.
fn pane_scenes() -> Vec<Scene> {
    let mut scenes = Vec::new();
    // The cinema workspace holds terminals and an agent (a fourth pane is scrolled out of the
    // window); the CI workspace two agents; the editor workspace two editors, which share one
    // slot, so it paints one shell.
    for count in 2..=4 {
        scenes.push(
            Scene::new(
                format!("{count} stacked panes of the cinema workspace"),
                false,
                "ws-cinema",
            )
            .stacked(count)
            .with_bodies(count.min(3)),
        );
    }
    scenes.push(
        Scene::new("the two editors of one slot", false, "ws-editor")
            .stacked(2)
            .with_bodies(1),
    );
    scenes.push(
        Scene::new("2 stacked agents", false, "ws-ci")
            .stacked(2)
            .with_bodies(2),
    );
    scenes
}

/// Each menu, sheet and section that opens by name, over two workspaces.
fn opened_scenes() -> Vec<Scene> {
    let mut scenes = Vec::new();
    for open in [
        "new-pane",
        "overflow",
        "settings",
        "settings:agents",
        "settings:usage",
        "settings:skills",
        "harness:claude",
        "loop:claude",
        "config:claude:model",
        "tasks",
        "tasks:list",
        "new-task",
        "editor",
        "terminal",
    ] {
        scenes.push(Scene::new(format!("open {open}"), true, "ws-tasks").opened(open));
        scenes.push(Scene::new(format!("open {open} on the agents"), false, "ws-ci").opened(open));
    }
    scenes
}

/// What a move of a session leaves in a workspace, and each page of its sheet.
fn move_scenes() -> Vec<Scene> {
    let mut scenes = Vec::new();
    // The moves: the cards of a pane that moved or arrived, and the banner of a move that did not
    // finish, over the two workspaces that hold them; and every page of the sheet.
    for workspace in ["ws-ci", "ws-mix"] {
        scenes.push(Scene::new(format!("moves in {workspace}"), false, workspace).with_moves());
    }
    for open in [
        "move:checking",
        "move:ready",
        "move:moving",
        "move:stopped",
        "move:paused",
        "move:done",
    ] {
        scenes.push(
            Scene::new(format!("open {open}"), false, "ws-ci")
                .with_moves()
                .opened(open),
        );
    }
    scenes
}

/// The question before a quit, at its longest: as many files as it names, more, and the
/// engine's words.
fn quit_scene() -> Scene {
    use soyeht_client::quit_rule::{Quit, UnsentFile};
    Scene::new("the question before a quit", false, "ws-ci")
        .showing(&["Keep Soyeht open"])
        .prepared(|wb, _, _| {
            let mut quit = Quit::Open;
            quit.requested(true);
            let files = ["release-notes-draft.md", "a.rs", "b.rs", "c.rs"].map(|path| UnsentFile {
                path: path.into(),
                refusal: Some("The disk is full. Free some space, then save again.".into()),
                may_arrive: false,
            });
            quit.sent(&files);
            wb.quit.rule = quit;
        })
}

/// The avatar settings of a workspace.
fn avatar_scene() -> Scene {
    Scene::new("avatar of the workspace", false, "ws-ci").prepared(|wb, scratch, cx| {
        // The lists of hearing and voice, as a device with nothing installed offers them: made
        // at once from an empty folder of the run's own, so the frame is the same every time.
        let models = crate::voice_models::VoiceModels::over(scratch, wb.avatar_wake());
        models.look_now();
        wb.voice_models = Some(models);
        crate::avatar_settings_ui::open(wb, "ws-ci", cx)
    })
}

const LONG_HARNESS_NAME: &str = "A harness whose name is far longer than a menu or a header holds";

/// Opens the "+" menu with its list of harnesses unfolded.
fn unfold_harnesses(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    wb.toggle_menu(Menu::NewPane, cx);
    wb.toggle_terminal_harnesses(cx);
}

/// The harness choice of a new terminal: offered, gone while the list is open, and a name too
/// long for the menu and the header.
fn new_terminal_scenes() -> Vec<Scene> {
    let mut scenes = Vec::new();
    scenes.push(
        Scene::new("the harnesses of a new terminal", false, "ws-ci")
            .prepared(|wb, _, cx| unfold_harnesses(wb, cx)),
    );
    scenes.push(
        Scene::new(
            "a new terminal's harnesses, no longer offered",
            false,
            "ws-ci",
        )
        .prepared(|wb, _, cx| {
            unfold_harnesses(wb, cx);
            // With the list open, one harness leaves the engine's list and one cannot start.
            let mut harnesses = wb.state.harnesses().to_vec();
            harnesses.retain(|harness| harness.id != "registry.codex-acp");
            for harness in &mut harnesses {
                if harness.id == "registry.cursor-acp" {
                    harness.starts_in_terminal = Some(false);
                }
            }
            wb.state.apply(Event::Harnesses(harnesses, None));
        })
        .showing(&[
            "Codex (unavailable)",
            "Cursor (unavailable)",
            // The sentence wraps in the menu: its first words.
            "This harness cannot start",
        ]),
    );
    scenes.push(
        Scene::new("a long harness name", false, "ws-cinema")
            .prepared(|wb, _, cx| {
                let mut harnesses = wb.state.harnesses().to_vec();
                for harness in &mut harnesses {
                    if harness.id == "registry.claude-acp" {
                        harness.name = LONG_HARNESS_NAME.into();
                    }
                }
                wb.state.apply(Event::Harnesses(harnesses, None));
                // The same name in the header of the terminal that runs it.
                if let Some(mut pane) = wb.state.pane("t1").cloned()
                    && let Some(running) = &mut pane.terminal_harness
                {
                    running.name = LONG_HARNESS_NAME.into();
                    wb.state.apply(Event::Notification {
                        name: EventName::PaneUpdated,
                        params: json!({"eventId": "9", "at": "now", "pane": pane}),
                    });
                }
                unfold_harnesses(wb, cx);
            })
            .showing(&["A harness whose"]),
    );
    scenes
}

/// Reads of the harness list a scene may have sent by the time it is drawn: opening a menu or a
/// panel asks for the list, and only the answer to the newest read is taken.
const READS_OF_A_SCENE: usize = 4;

/// A place that asks for the list of harnesses when `open` shows it, with that read failed.
fn unlisted_scene(
    name: &str,
    open: impl Fn(&mut Workbench, &mut Context<Workbench>) + 'static,
) -> Scene {
    Scene::new(name, false, "ws-ci")
        .prepared(move |wb, _, cx| {
            open(wb, cx);
            fail_the_harness_list(wb);
        })
        .showing(&["Could not load", "Retry"])
}

/// A list of harnesses that could not be read, as the window holds it.
fn fail_the_harness_list(wb: &mut Workbench) {
    for _ in 0..READS_OF_A_SCENE {
        wb.state.apply(Event::Harnesses(Vec::new(), None));
        wb.state.apply(Event::HarnessesFailed);
    }
}

/// What the lists of harnesses say when they could not be read, and when the engine had trouble
/// with the machine's environment.
fn harness_list_scenes() -> Vec<Scene> {
    vec![
        Scene::new(
            "the agents that could not be read, in Preferences",
            false,
            "ws-ci",
        )
        .opened("settings:agents")
        .prepared(|wb, _, _| fail_the_harness_list(wb))
        .showing(&["Could not load", "Retry"]),
        unlisted_scene(
            "the agents that could not be read, in the + menu",
            |wb, cx| wb.toggle_menu(Menu::NewPane, cx),
        ),
        Scene::new(
            "trouble with the login shell, in Preferences",
            false,
            "ws-ci",
        )
        .opened("settings:agents")
        .prepared(|wb, _, _| {
            let harnesses = wb.state.harnesses().to_vec();
            for _ in 0..READS_OF_A_SCENE {
                let issue = HarnessEnvironmentIssue::ProbeTimedOut;
                wb.state
                    .apply(Event::Harnesses(harnesses.clone(), Some(issue)));
            }
        })
        .showing(&["Reading the login-shell environment timed out."]),
        unlisted_scene("the agents to race on that could not be read", |wb, cx| {
            wb.toggle_menu(Menu::Race("claude".into()), cx)
        }),
        unlisted_scene("the runners of a task that could not be read", |wb, cx| {
            wb.edit_new_task(cx, |form| {
                form.choice = Some(crate::tasks_ui::NewChoice::Runner)
            })
        })
        .opened("new-task"),
    ]
}

/// Questions, notices and sheets the window puts up by itself or on request.
fn window_scenes() -> Vec<Scene> {
    let mut scenes = Vec::new();
    scenes.push(Scene::new("trust this folder", false, "ws-ci").untrusted());
    scenes.push(
        Scene::new("pairing", false, "ws-ci").prepared(|wb, _, cx| crate::pairing_ui::open(wb, cx)),
    );
    scenes.push(
        Scene::new("start with an agent", false, "ws-empty")
            .prepared(|wb, _, cx| wb.open_start(cx)),
    );
    scenes.push(
        Scene::new("setup with the software renderer note", false, "ws-ci")
            .opened("settings:setup")
            .prepared(|wb, _, _| wb.graphics_note = Some(software_note())),
    );
    scenes.push(
        Scene::new("a failure and the login question", false, "ws-ci").prepared(|wb, _, _| {
            wb.state.report(
                "layout_not_saved",
                "The layout could not be saved, so the panes come back as they were: the engine \
                 refused the change, and the log has the reason.",
            );
            wb.login_start.checked(Ok(Registration::None));
        }),
    );
    scenes.push(
        Scene::new("the crash notice and the login question", false, "ws-ci").prepared(
            |wb, _, _| {
                wb.crash_notice = vec!["report".to_owned()];
                wb.login_start.checked(Ok(Registration::None));
            },
        ),
    );
    scenes.push(
        Scene::new("the question closing a workspace", false, "ws-ci")
            .prepared(|wb, _, _| wb.closing_workspace = Some(("ws-ci".to_owned(), Vec::new()))),
    );
    scenes
}

/// The views of the audit. The audit reports them in this order.
pub(super) fn all() -> Vec<Scene> {
    let mut scenes = workspace_scenes();
    scenes.extend(pane_scenes());
    scenes.extend(opened_scenes());
    scenes.extend(move_scenes());
    scenes.push(avatar_scene());
    scenes.push(quit_scene());
    scenes.extend(new_terminal_scenes());
    scenes.extend(harness_list_scenes());
    scenes.extend(power_scenes());
    scenes.extend(window_scenes());
    scenes.extend(picker_scenes());
    scenes
}

/// The picker of another machine's folders, with a listing and with none.
fn picker_scenes() -> [Scene; 2] {
    let listed = Scene::new("the folder picker of another machine", false, "ws-ci");
    let failed = Scene::new("the folder picker that could list nothing", false, "ws-ci");
    [
        listed.prepared(|wb, _, cx| {
            picker(wb, cx, |wb, ticket| {
                crate::folder_flow::listed(wb, ticket, long_folders())
            });
        }),
        failed.prepared(|wb, _, cx| {
            picker(wb, cx, |wb, ticket| {
                // The longest of its sentences.
                let why = soyeht_protocol::client_policy::FOLDER_PICKER_NO_ANSWER_MACOS;
                crate::folder_flow::not_listed(wb, ticket, why);
            });
        }),
    ]
}

/// Opens the folder picker and has `hear` answer what it asked for.
fn picker(
    wb: &mut crate::workbench::Workbench,
    cx: &mut gpui::Context<crate::workbench::Workbench>,
    hear: fn(&mut crate::workbench::Workbench, u64),
) {
    crate::folder_flow::open(wb, |_, _, _| {}, cx);
    hear(wb, crate::workbench::machines::testing::last_ticket(wb));
}

/// A listing that is long in every way: a deep path, more folders than the list shows, one with a
/// very long name, and not all of them.
fn long_folders() -> soyeht_protocol::FolderListResult {
    let mut folders = vec!["a folder with a very long name ".repeat(8)];
    folders.extend((1..40).map(|at| format!("project-{at}")));
    soyeht_protocol::FolderListResult {
        path: format!("/home/ana{}", "/a-deep-folder".repeat(12)),
        parent: Some("/home".to_owned()),
        roots: None,
        folders,
        truncated: true,
    }
}

/// Renders `scene` at `size` and returns the frame it settles on.
pub(super) fn render(scene: &Scene, size: (f32, f32)) -> Result<Frame, String> {
    let mut fixture = recorded(scene.features, scene.moves);
    fixture["focus"] = json!({"workspaceId": scene.workspace});
    if scene.undecided_trust {
        fixture["trust"] = json!([{"workspaceId": scene.workspace, "trust": "undecided"}]);
    }
    if let Some(count) = scene.stacked {
        stack(&mut fixture, scene.workspace, count);
    }
    let replay = fixture::replay(&fixture, ThemeName::DEFAULT, Some(size), scene.open)?;
    let mut render = Render::open(replay.into_setup(), size)?;
    let scratch = Scratch::new();
    if let Some(prepare) = &scene.prepare {
        // The recorded state reaches the window only once it runs: without this first round the
        // replay would undo what the scene changes.
        render.settled()?;
        render.update(|wb, _, cx| prepare(wb, &scratch.0, cx))?;
    }
    let mut frame = render.settled()?;
    frame.panes = render.panes(&frame.shells)?;
    Ok(frame)
}

/// Keeps up to `count` of the workspace's panes, in one column (the layout adds a pane it does
/// not name, so the others must go).
fn stack(fixture: &mut Value, workspace: &str, count: usize) {
    let mut kept = 0;
    if let Some(all) = fixture["panes"].as_array_mut() {
        all.retain(|pane| {
            if pane["workspaceId"] != workspace {
                return true;
            }
            kept += 1;
            kept <= count
        });
    }
    let panes: Vec<Value> = fixture["panes"]
        .as_array()
        .map(|panes| {
            panes
                .iter()
                .filter(|pane| pane["workspaceId"] == workspace)
                .take(count)
                .map(|pane| {
                    json!({"weight": 1.0, "node": {"paneId": pane["paneId"], "kind": pane["mode"]}})
                })
                .collect()
        })
        .unwrap_or_default();
    if let Some(entry) = fixture["workspaces"].as_array_mut().and_then(|all| {
        all.iter_mut()
            .find(|entry| entry["workspaceId"] == workspace)
    }) {
        entry["layout"] = json!({
            "version": 2, "mode": "custom",
            "tree": {"axis": "vertical", "children": panes}
        });
    }
}

/// The window on the recorded state with moves, at `size`, the way a scene opens it.
pub(super) fn moves_window(size: (f32, f32)) -> Result<super::Render, String> {
    let fixture = recorded(false, true);
    let replay = fixture::replay(&fixture, ThemeName::DEFAULT, Some(size), None)?;
    super::Render::open(replay.into_setup(), size)
}
