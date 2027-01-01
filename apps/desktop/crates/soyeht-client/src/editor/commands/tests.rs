use super::*;

fn author() -> FileAuthor {
    FileAuthor {
        actor: soyeht_protocol::Actor {
            role: soyeht_protocol::Role::HumanLocal,
            client: "desktop".into(),
            device_id: None,
            pane_id: None,
        },
        name: "you".into(),
    }
}

#[test]
fn a_file_is_opened_at_a_line_and_never_asks_for_a_column() {
    let command = EditorCommand::Open {
        workspace_id: "w".into(),
        path: "a.rs".into(),
        preview: false,
        at: Some(TextPosition {
            line: 8,
            column: 200,
        }),
    };
    let Some(Request::FileOpen(params)) = request(&command, &author()) else {
        panic!("no open");
    };
    assert_eq!((params.line, params.column), (Some(8), None));
}

#[test]
fn a_tab_is_pinned_by_an_open_that_is_no_preview_and_its_answer_is_not_taken() {
    let command = EditorCommand::Pin {
        workspace_id: "w".into(),
        path: "a.rs".into(),
    };
    assert!(matches!(
        request(&command, &author()),
        Some(Request::FileOpen(open))
            if open.path == "a.rs" && open.preview.is_none() && open.line.is_none()
    ));
    assert!(matches!(outcome(&command, Value::Null), Ok(None)));
    assert!(failure(&command, &Error::Disconnected).is_none());
}

/// The parameters that the page read `command` makes of lines 40 to 140 is sent with.
fn read_params(command: fn(PageRequest) -> EditorCommand) -> FileReadParams {
    let command = command(PageRequest {
        file_id: "f".into(),
        from_line: 40,
        lines: 100,
        attempt: 0,
    });
    let Some(Request::FileRead(params)) = request(&command, &author()) else {
        panic!("no read");
    };
    assert_eq!((params.from_line, params.line_count), (40, 100));
    assert!(command.is_background() && params.revision.is_none());
    params
}

#[test]
fn the_disk_text_of_a_conflict_is_read_from_the_disk_source() {
    let params = read_params(EditorCommand::ReadDisk);
    assert_eq!(params.source, Some(EditorContentSource::Disk));
}

#[test]
fn a_page_is_read_without_pinning_a_revision() {
    assert!(read_params(EditorCommand::Read).source.is_none());
}

#[test]
fn a_save_is_a_command_of_several_requests() {
    let page = PageRequest {
        file_id: "f".into(),
        from_line: 0,
        lines: 10,
        attempt: 0,
    };
    assert!(request(&EditorCommand::Save(page), &author()).is_none());
}

#[test]
fn a_choice_is_one_save_that_names_the_version_it_was_made_on() {
    let command = EditorCommand::Keep {
        file_id: "f".into(),
        keep: FileConflictChoice::Disk,
        disk_revision: "7".into(),
        base_revision: "3".into(),
    };
    let Some(Request::FileSave(params)) = request(&command, &author()) else {
        panic!("no save");
    };
    assert_eq!(params.keep, Some(FileConflictChoice::Disk));
    assert_eq!(params.disk_revision.as_deref(), Some("7"));
    assert_eq!(params.base_revision.as_deref(), Some("3"));
    assert!(
        !command.is_background(),
        "it goes after the writes before it"
    );
}

#[test]
fn a_refused_choice_says_whether_the_disk_changed_again() {
    let command = EditorCommand::Keep {
        file_id: "f".into(),
        keep: FileConflictChoice::Draft,
        disk_revision: "7".into(),
        base_revision: "3".into(),
    };
    let remote = |kind: ErrorKind| {
        Error::Remote(
            serde_json::from_value(serde_json::json!({
                "code": -32000, "message": "refused", "data": {"kind": kind}
            }))
            .unwrap(),
        )
    };
    let Some(Event::Editor(EditorEvent::Failed(Failure::Choice { stale: true, .. }))) =
        refused(&command, &remote(ErrorKind::StaleVersion))
    else {
        panic!("a changed disk is said in the pane, not on the problem line");
    };
    assert!(refused(&command, &Error::Disconnected).is_none());
    let Some(Event::Editor(EditorEvent::Failed(Failure::Choice { stale: false, .. }))) =
        failure(&command, &Error::Disconnected)
    else {
        panic!("no failure");
    };
    let page_read = EditorCommand::Read(PageRequest {
        file_id: "f".into(),
        from_line: 5,
        lines: 100,
        attempt: 0,
    });
    assert!(matches!(
        refused(&page_read, &remote(ErrorKind::FileTooLarge)),
        Some(Event::Editor(EditorEvent::Failed(Failure::ReadTooLarge {
            from_line: 5,
            ..
        })))
    ));
}

#[test]
fn a_failed_write_is_told_to_the_replica() {
    let mut command = EditorCommand::Write {
        file_id: "f".into(),
        base: "3".into(),
        edits: Vec::new(),
        key: "k".into(),
        send: 4,
        writing: false,
        told: false,
        after: Duration::ZERO,
    };
    let Some(Event::Editor(EditorEvent::Failed(Failure::Write {
        file_id, send, why, ..
    }))) = failure(&command, &Error::Disconnected)
    else {
        panic!("no failure");
    };
    assert_eq!(
        (file_id.as_str(), send, why),
        ("f", 4, Unsent::Disconnected)
    );
    assert_eq!(Unsent::of(&Error::NotOffered("no")), Unsent::Recurring);
    let broken = Error::Io(std::io::Error::from(std::io::ErrorKind::BrokenPipe));
    for error in [&broken, &Error::TerminalNotTakingInput] {
        assert_eq!(Unsent::of(error), Unsent::Recurring);
        assert!(command.failure_is_shown_by_the_pane(error));
    }
    let watch = EditorCommand::Watch {
        workspace_id: "w".into(),
        paths: Vec::new(),
    };
    let Some(Event::Editor(EditorEvent::Failed(Failure::Watch(workspace)))) =
        failure(&watch, &Error::Disconnected)
    else {
        panic!("a tree that is not watched has to be asked for again");
    };
    assert_eq!(workspace, "w");
    let pin = EditorCommand::Pin {
        workspace_id: "w".into(),
        path: "a.rs".into(),
    };
    assert!(failure(&pin, &Error::Disconnected).is_none());
    let unreadable = Error::NotOffered("no");
    assert!(!command.failure_is_shown_by_the_pane(&unreadable));
    if let EditorCommand::Write { told, .. } = &mut command {
        *told = true;
    }
    assert!(command.failure_is_shown_by_the_pane(&unreadable));

    // A writing pane has a line only for a file that changed under it.
    if let EditorCommand::Write { writing, .. } = &mut command {
        *writing = true;
    }
    let stale = crate::testing::refused(ErrorKind::StaleVersion);
    assert!(command.failure_is_shown_by_the_pane(&stale));
    let gone = crate::testing::refused(ErrorKind::NotFound);
    assert!(!command.failure_is_shown_by_the_pane(&gone));
}
