//! Application start-up: fonts, shortcuts, menus and the one window.

use crate::{
    assets::Assets,
    avatar_settings_ui::OpenAvatarSettings,
    folder::OpenFolder,
    fonts, graphics, logging, shortcuts,
    tasks_ui::{CreateAndDispatchTask, CreateTask},
    theme::{ThemeName, desktop},
    web_page::{Signal, WebRegistry},
    window_size::{self, opening_size},
    workbench::{
        ClosePane, CopySelection, FocusDown, FocusLeft, FocusNext, FocusPrevious, FocusRight,
        FocusUp, NewTerminal, OpenNewPane, Paste, Quit, SplitDown, SplitRight, ToggleInbox,
        Workbench, ZoomPane,
    },
};
use gpui::{
    App, AppContext, Bounds, Entity, KeyBinding, Menu, MenuItem, PlatformDisplay, TitlebarOptions,
    Window, WindowBounds, WindowDecorations, WindowOptions, point, px, size,
};
use gpui_platform::application;
use soyeht_client::{
    autostart::Autostart,
    local_preferences::{self, LocalPreferences},
    machines::Set,
    profile,
};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

/// Where the macOS window buttons sit; the top bar leaves room for them.
const TRAFFIC_LIGHTS: (f32, f32) = (desktop::TRAFFIC_LIGHT_INSET, desktop::TRAFFIC_LIGHT_INSET);

/// The tasks surface a replay opens on.
pub(crate) struct TasksStart {
    pub view: crate::tasks_ui::TaskView,
    /// The task whose detail is open.
    pub task: Option<String>,
    /// The new-task form is open.
    pub new_task: bool,
}

/// What the window starts from: the engine it talks to, the events it draws, and how it opens.
pub(crate) struct Setup {
    /// The application's identity to the window system: Wayland's `app_id`, and the class X11
    /// window managers group windows by. Without it a compositor shows the window as nameless
    /// and cannot match a rule or an icon to it. It is the profile's application id.
    pub app_id: &'static str,
    /// The engine of this computer and the machines beside it.
    pub set: Set,
    pub theme: ThemeName,
    /// Where the person's own choices (the theme) are kept; `None` keeps none, for a replay.
    pub preferences: Option<std::path::PathBuf>,
    /// A menu that is open from the first frame.
    pub menu: Option<crate::open_menu::Menu>,
    /// The Preferences panel that shows when Preferences are that menu.
    pub panel: Option<crate::prefs::Section>,
    /// The window's size in points, when it is not the one the display suggests.
    pub size: Option<(f32, f32)>,
    /// Files already attached in the composers, for a replay that draws them.
    pub staged: Vec<(String, soyeht_client::attachments::Staged)>,
    /// Text already written in the composers, for a replay that draws a list over it.
    pub drafts: Vec<(String, String)>,
    /// The tasks surface the window opens on, instead of the panes.
    pub tasks: Option<TasksStart>,
    /// The place of the rail the window opens on, when it is not the first.
    pub destination: Option<crate::destination::Destination>,
    /// The workspace whose avatar screen is open from the first frame, for a replay.
    pub avatar_sheet: Option<String>,
    /// The sheet of "Move to..." open from the first frame, for a replay.
    pub move_sheet: Option<soyeht_client::r#move::Held>,
    /// The web view of the window and the signals its pages raise; none where the system has
    /// no web view (a replay has none either).
    pub web: Option<(std::sync::Arc<WebRegistry>, async_channel::Receiver<Signal>)>,
    /// Whether the window asks about starting Soyeht at login: it does when it starts an engine
    /// of its own, and a replay or an engine chosen by the environment has none to register.
    pub login_start: bool,
    /// Whether the window asks GitHub once a day for a newer version: a replay asks nobody.
    pub update_checks: bool,
    /// Whether the window looks for the report a crash left and offers to send it: a replay has
    /// no crash to report.
    pub crash_reports: bool,
}

/// Where the application prints what it tells the person (the program's `main` owns the
/// terminal): what stops the window, such as which driver to install. The same text reaches the
/// person through [`logging::announce_fatal`] too, since a program with no terminal prints it
/// nowhere.
pub type Notice = fn(&str);

/// Opens the window and runs until the application quits.
pub fn run(notice: Notice) {
    logging::start();
    let (socket, app_id) = match profile::engine_socket()
        .and_then(|socket| Ok((socket, profile::selected()?.linux_app_id)))
    {
        Ok(found) => found,
        Err(error) => {
            logging::announce_fatal(notice, "profile_unavailable", &format!("soyeht: {error}"));
            std::process::exit(2);
        }
    };
    // Held until the program ends: an uninstall asked from another window refuses while it is.
    let _window = soyeht_client::uninstall::announce();
    launch(notice, move || {
        let preferences = local_preferences::directory(&socket);
        // Read before the window opens, so the first frame is already in the chosen theme.
        let theme = crate::prefs::saved_theme(&LocalPreferences::load(&preferences));
        // Where the web panes keep their cookies and storage: a login lasts across runs. A page
        // is the color of the pane's face until it has drawn.
        let web = soyeht_webview::supported().then(|| {
            let (signals, raised) = async_channel::unbounded();
            (
                WebRegistry::new(preferences.join("browser"), theme.palette().face, signals),
                raised,
            )
        });
        // The window's web panes are the engine's web host: its agents read them.
        let host = web.as_ref().map(|(registry, _)| {
            std::sync::Arc::new(soyeht_client::web_host::Host::new(registry.clone()))
        });
        let autostart = Autostart::resolve();
        let login_start = matches!(autostart, Autostart::On(_));
        let set = Set::open(socket.clone(), autostart, host);
        Setup {
            app_id,
            set,
            theme,
            preferences: Some(preferences),
            menu: None,
            panel: None,
            size: None,
            staged: Vec::new(),
            drafts: Vec::new(),
            tasks: None,
            destination: None,
            avatar_sheet: None,
            move_sheet: None,
            web,
            login_start,
            update_checks: true,
            crash_reports: true,
        }
    });
}

/// Binds the keys of every action of the application.
pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(&shortcuts::QUIT.binding(), Quit, None),
        KeyBinding::new(
            &shortcuts::OPEN_FOLDER.binding(),
            OpenFolder,
            Some("Workbench"),
        ),
        KeyBinding::new(
            &shortcuts::NEW_TERMINAL.binding(),
            NewTerminal,
            Some("Workbench"),
        ),
        KeyBinding::new(
            &shortcuts::NEEDS_YOU.binding(),
            ToggleInbox,
            Some("Workbench"),
        ),
        KeyBinding::new(&shortcuts::PASTE.binding(), Paste, Some("Workbench")),
        KeyBinding::new(&shortcuts::COPY.binding(), CopySelection, Some("Workbench")),
        KeyBinding::new(
            &shortcuts::CREATE_TASK.binding(),
            CreateTask,
            Some("Workbench"),
        ),
        KeyBinding::new(
            &shortcuts::CREATE_AND_DISPATCH_TASK.binding(),
            CreateAndDispatchTask,
            Some("Workbench"),
        ),
    ]);
    cx.bind_keys(crate::workbench::pane_key_bindings());
}

/// Opens the window on what `setup` says, once the application is running.
pub(crate) fn launch(notice: Notice, setup: impl FnOnce() -> Setup + 'static) {
    application().with_assets(Assets).run(move |cx: &mut App| {
        fonts::register(cx);
        let setup = setup();
        cx.on_action(|_: &Quit, cx| crate::workbench::quit::request_from_anywhere(cx));
        bind_keys(cx);
        cx.set_menus([
            Menu::new("Soyeht").items([MenuItem::action("Quit Soyeht", Quit)]),
            Menu::new("File").items([MenuItem::action("Open Folder\u{2026}", OpenFolder)]),
            Menu::new("View").items([
                MenuItem::action("Needs You", ToggleInbox),
                MenuItem::action("Avatar of This Workspace\u{2026}", OpenAvatarSettings),
            ]),
            Menu::new("Pane").items([
                MenuItem::action("New Pane", OpenNewPane),
                MenuItem::separator(),
                MenuItem::action("Split Right", SplitRight),
                MenuItem::action("Split Down", SplitDown),
                MenuItem::separator(),
                MenuItem::action("Focus Pane to the Left", FocusLeft),
                MenuItem::action("Focus Pane to the Right", FocusRight),
                MenuItem::action("Focus Pane Above", FocusUp),
                MenuItem::action("Focus Pane Below", FocusDown),
                MenuItem::action("Focus Next Pane", FocusNext),
                MenuItem::action("Focus Previous Pane", FocusPrevious),
                MenuItem::separator(),
                MenuItem::action("Zoom Pane", ZoomPane),
                MenuItem::action("Close Pane", ClosePane),
            ]),
            Menu::new("Terminal").items([
                MenuItem::action("New Terminal", NewTerminal),
                MenuItem::action("Copy", CopySelection),
                MenuItem::action("Paste", Paste),
            ]),
        ]);
        let known = || cx.primary_display().is_some() || !cx.displays().is_empty();
        if setup.size.is_some() || known() {
            open_window(cx, setup, notice);
        } else {
            open_when_displays_are_known(cx, setup, notice);
        }
    });
}

/// How long the window waits for the window system to name a display, and how often it asks.
const DISPLAY_WAIT: Duration = Duration::from_secs(2);
const DISPLAY_POLL: Duration = Duration::from_millis(20);

/// Opens the window once the window system has told the application its displays. A Wayland
/// session announces them only after the application has started: a window opened before then
/// is sized for no display, and is larger than a small screen holds, which the compositor then
/// maximizes, and restoring brings back a window wider than the screen. A session that never
/// names one opens the window at the design size after [`DISPLAY_WAIT`].
fn open_when_displays_are_known(cx: &mut App, setup: Setup, notice: Notice) {
    cx.spawn(async move |cx| {
        let started = Instant::now();
        while started.elapsed() < DISPLAY_WAIT
            && !cx.update(|cx| cx.primary_display().is_some() || !cx.displays().is_empty())
        {
            cx.background_executor().timer(DISPLAY_POLL).await;
        }
        cx.update(|cx| open_window(cx, setup, notice));
    })
    .detach();
}

/// The window, sized for the display it opens on, showing what `setup` says.
fn open_window(cx: &mut App, setup: Setup, notice: Notice) {
    let extent = |display: &Rc<dyn PlatformDisplay>| {
        let size = display.bounds().size;
        (f32::from(size.width), f32::from(size.height))
    };
    let display = window_size::display_to_fit(
        cx.primary_display().map(|display| extent(&display)),
        &cx.displays().iter().map(extent).collect::<Vec<_>>(),
    );
    let (width, height) = setup.size.unwrap_or_else(|| opening_size(display));
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(window_size::MINIMUM.0), px(window_size::MINIMUM.1))),
        // The application draws its own title bar and window buttons: the top bar.
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(setup.app_id.into()),
        titlebar: Some(TitlebarOptions {
            title: Some("Soyeht".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(TRAFFIC_LIGHTS.0), px(TRAFFIC_LIGHTS.1))),
        }),
        ..WindowOptions::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        let workbench = build_workbench(setup, window, cx);
        workbench.update(cx, |_, cx| crate::motion::follow(window, cx));
        workbench
    });
    if let Err(error) = opened {
        logging::announce_fatal(
            notice,
            "window_open_failed",
            &graphics::open_failure(&error, cfg!(target_os = "linux")),
        );
        cx.quit();
    }
    cx.activate(true);
}

/// The window's one view, the workbench, built from `setup`: it holds the engine, replays the
/// state the inbox carries, and shows what `setup` says is open. A headless render builds the
/// same view (`layout_audit`).
pub(crate) fn build_workbench(
    setup: Setup,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Workbench> {
    let workbench = cx.new(|cx| {
        let mut workbench = Workbench::new(setup.set, cx);
        workbench.theme = setup.theme;
        workbench.voice_models = setup
            .preferences
            .as_deref()
            .map(|folder| crate::voice_models::VoiceModels::over(folder, workbench.avatar_wake()));
        workbench.voice = workbench
            .voice_models
            .clone()
            .map(crate::voice_session::session_factory);
        workbench.kept_drafts = setup
            .preferences
            .as_ref()
            .map(|dir| soyeht_client::composer::KeptDrafts::load(dir.clone()));
        workbench.alerts.set_folder(setup.preferences.clone());
        workbench.preferences = setup.preferences;
        if setup.update_checks {
            workbench.start_update_checks(cx);
        }
        if setup.crash_reports {
            workbench.check_crash_reports(cx);
        }
        if setup.login_start {
            workbench.check_login_start(cx);
        }
        workbench.prefs.section = setup.panel;
        for (pane_id, staged) in setup.staged {
            workbench.panes.of(&pane_id).staged = Some(staged);
        }
        for (pane_id, text) in setup.drafts {
            let field = workbench.composer_field(&pane_id, cx);
            field.update(cx, |field, cx| field.insert(&text, cx));
        }
        if let Some(place) = setup.destination {
            workbench.destination = place;
        }
        if let Some((registry, signals)) = setup.web {
            workbench.attach_web(registry, signals, cx);
        }
        if let Some(start) = setup.tasks {
            workbench.destination = crate::destination::Destination::Tasks;
            workbench.tasks_ui.view = start.view;
            workbench.tasks_ui.selected = start
                .task
                .zip(workbench.tasks_workspace())
                .map(|(task, workspace)| (workspace, task));
            if start.new_task {
                workbench.open_new_task(cx);
            }
        }
        if let Some(menu) = setup.menu {
            workbench.toggle_menu(menu, cx);
        }
        workbench.moving = setup.move_sheet;
        if let Some(workspace_id) = setup.avatar_sheet {
            crate::avatar_settings_ui::open_sheet(&mut workbench, &workspace_id, cx);
        }
        workbench
    });
    let focus = workbench.read(cx).focus.clone();
    window.focus(&focus, cx);
    workbench.update(cx, |workbench, cx| workbench.listen_for_alerts(window, cx));
    crate::workbench::quit::watch_close(window, cx, &workbench);
    let specs = window.gpu_specs();
    graphics::log_software_renderer(specs.as_ref());
    // Setup shows it too, under "Graphics": a line in the window would crowd the panes of a
    // window that is slow already, and nothing in the window can fix a driver.
    let note = graphics::software_note(specs.as_ref());
    workbench.update(cx, |workbench, _| workbench.graphics_note = note);
    workbench
}
