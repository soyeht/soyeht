use super::*;
use serde_json::json;
use soyeht_lsp::encode;
use soyeht_ptyd::wire::ProcessKind;

fn rust_server() -> Server {
    Server::new("workspace-1", "/tmp/workspace-1", EditorLanguage::Rust)
        .unwrap()
        .with_trust(true)
}

fn instance(server: &Server) -> Instance {
    Instance {
        instance_id: "instance-1".into(),
        supervisor_id: "supervisor-1".into(),
        spawn: server.spawn().unwrap(),
        pid: 42,
        closed: false,
        exit_code: None,
    }
}

#[test]
fn spawn_is_fixed_scoped_and_adopted_only_by_exact_identity() {
    let mut server = rust_server();
    let spawn = server.spawn().unwrap();
    assert_eq!(spawn.kind, ProcessKind::PipesLsp);
    assert_eq!(spawn.cwd, "/tmp/workspace-1");
    assert_eq!(spawn.argv, ["rust-analyzer"]);

    let exact = instance(&server);
    server.adopt(&exact, &spawn).unwrap();
    assert_eq!(server.instance_id.as_deref(), Some("instance-1"));

    let mut wrong = exact;
    wrong.spawn.argv.push("--unexpected".into());
    assert!(server.adopt(&wrong, &spawn).is_err());
}

#[test]
fn one_checkpoint_per_workspace_language_preserves_restart_state() {
    let mut service = Service::default();
    let mut server = rust_server();
    server.documents.insert(
        "file:///tmp/workspace-1/main.rs".into(),
        OpenDocument {
            file_id: "file-1".into(),
            revision: 7,
            generation: 1,
        },
    );
    server
        .pending_writes
        .insert("write-1".into(), "ZnJhbWU=".into());
    server.completed.insert(
        "symbols:file-1:7".into(),
        Completed {
            kind: RequestKind::Symbols,
            result: json!([{"name":"main"}]),
            error: None,
            transient: false,
            public_result: None,
        },
    );
    server.requests.insert(
        "symbols:file-1:7".into(),
        Query {
            kind: RequestKind::Symbols,
            file_id: "file-1".into(),
            revision: 7,
            uri: "file:///tmp/workspace-1/main.rs".into(),
            position: None,
            mutation: None,
        },
    );
    let key = service.insert(server.clone()).unwrap();
    assert!(service.insert(server).is_err());

    let checkpoint = service.checkpoint(&key).unwrap();
    let restored = Service::restore(vec![checkpoint]).unwrap();
    let server = restored.get(&key).unwrap();
    assert_eq!(server.documents.len(), 1);
    assert_eq!(server.pending_writes.len(), 1);
    assert_eq!(
        server.completed["symbols:file-1:7"].kind,
        RequestKind::Symbols
    );
    assert_eq!(
        server.completed["symbols:file-1:7"].result[0]["name"],
        "main"
    );
}

#[test]
fn partial_frame_and_request_correlation_survive_a_checkpoint() {
    let mut service = Service::default();
    let mut server = rust_server();
    server.state = LspState::Ready;
    let request = server
        .queue(
            "symbols:file-1:1",
            Query {
                kind: RequestKind::Symbols,
                file_id: "file-1".into(),
                revision: 1,
                uri: "file:///tmp/workspace-1/main.rs".into(),
                position: None,
                mutation: None,
            },
        )
        .unwrap();
    let request = request.unwrap();
    let id = request["id"].as_u64().unwrap();
    let response = encode(&json!({"jsonrpc":"2.0","id":id,"result":[]})).unwrap();
    let split = response.len() - 1;
    assert!(server.accept(&response[..split]).unwrap().is_empty());
    let key = service.insert(server).unwrap();

    let checkpoint = service.checkpoint(&key).unwrap();
    let mut restored = Service::restore(vec![checkpoint]).unwrap();
    assert!(
        restored
            .get_mut(&key)
            .unwrap()
            .accept(&response[split..])
            .unwrap()
            .is_empty()
    );
    assert!(
        restored
            .get(&key)
            .unwrap()
            .completed
            .contains_key("symbols:file-1:1")
    );
}

#[test]
fn formatting_mutation_and_public_result_survive_a_checkpoint() {
    let mut service = Service::default();
    let mut server = rust_server();
    server.state = LspState::Ready;
    let context = "format:file-1:1:fingerprint";
    let intent = MutationIntent {
        scope: "client-scope".into(),
        key: "format-once".into(),
        fingerprint: "fingerprint".into(),
        author: FileAuthor {
            actor: soyeht_protocol::Actor {
                role: soyeht_protocol::Role::HumanLocal,
                client: "mac".into(),
                device_id: None,
                pane_id: None,
            },
            name: "you".into(),
        },
    };
    let request = server
        .queue(
            context,
            Query {
                kind: RequestKind::Formatting,
                file_id: "file-1".into(),
                revision: 1,
                uri: "file:///tmp/workspace-1/main.rs".into(),
                position: None,
                mutation: Some(intent.clone()),
            },
        )
        .unwrap()
        .unwrap();
    let id = request["id"].as_u64().unwrap();
    let response = encode(&json!({"jsonrpc":"2.0","id":id,"result":[]})).unwrap();
    server.accept(&response).unwrap();
    server
        .set_public_result(context, Some(json!({"file":{"revision":"2"}})))
        .unwrap();
    let key = service.insert(server).unwrap();

    let restored = Service::restore(vec![service.checkpoint(&key).unwrap()]).unwrap();
    let server = restored.get(&key).unwrap();
    assert_eq!(server.query(context).unwrap().mutation, Some(intent));
    assert_eq!(
        server.completed(context).unwrap().public_result,
        Some(json!({"file":{"revision":"2"}}))
    );
}

#[test]
fn restart_changes_process_identity_but_keeps_documents_for_reopen() {
    let mut server = rust_server();
    server.documents.insert(
        "file:///tmp/workspace-1/main.rs".into(),
        OpenDocument {
            file_id: "file-1".into(),
            revision: 3,
            generation: 1,
        },
    );
    server.pending_writes.insert("write".into(), "eA==".into());
    let prior_key = server.instance_key.clone();
    server.restart("lost").unwrap();
    assert_eq!(server.generation, 2);
    assert_ne!(server.instance_key, prior_key);
    assert_eq!(server.documents.len(), 1);
    assert!(server.pending_writes.is_empty());
    assert_eq!(server.state, LspState::Restarting);
}

#[test]
fn queued_queries_survive_restart_and_cached_facts_survive_same_revision_sync() {
    let mut server = rust_server();
    server.state = LspState::Ready;
    server.documents.insert(
        "file:///tmp/workspace-1/main.rs".into(),
        OpenDocument {
            file_id: "file-1".into(),
            revision: 7,
            generation: 1,
        },
    );
    server.diagnostics.insert("file-1".into(), Vec::new());
    let query = Query {
        kind: RequestKind::Symbols,
        file_id: "file-1".into(),
        revision: 7,
        uri: "file:///tmp/workspace-1/main.rs".into(),
        position: None,
        mutation: None,
    };
    assert!(
        server
            .queue("symbols:file-1:7", query.clone())
            .unwrap()
            .is_some()
    );
    assert!(server.retain_current_revision("file-1", 7).is_empty());
    assert!(server.diagnostics.contains_key("file-1"));

    server.restart("lost").unwrap();
    assert!(server.query("symbols:file-1:7").is_some());
    server.state = LspState::Ready;
    assert!(server.queue("symbols:file-1:7", query).unwrap().is_some());

    assert_eq!(
        server.retain_current_revision("file-1", 8),
        ["symbols:file-1:7"]
    );
    assert!(server.query("symbols:file-1:7").is_none());
    assert!(!server.diagnostics.contains_key("file-1"));
}

#[test]
fn dropping_or_superseding_requests_frees_client_slots() {
    let mut server = rust_server();
    server.state = LspState::Ready;
    for revision in 1..=140u64 {
        let context = format!("symbols:file-1:{revision}");
        let query = Query {
            kind: RequestKind::Symbols,
            file_id: "file-1".into(),
            revision,
            uri: "file:///tmp/workspace-1/main.rs".into(),
            position: None,
            mutation: None,
        };
        assert!(server.queue(&context, query).unwrap().is_some());
        if revision % 2 == 0 {
            server.drop_unanswered(|item| item.file_id == "file-1");
        } else {
            server.retain_current_revision("file-1", revision + 1);
        }
    }
    assert_eq!(server.client.pending(), 0);
}

#[test]
fn requests_are_bounded_before_the_server_is_ready() {
    let mut server = rust_server();
    for index in 0..REQUEST_LIMIT {
        let context = format!("symbols:file-{index}:1");
        let query = Query {
            kind: RequestKind::Symbols,
            file_id: format!("file-{index}"),
            revision: 1,
            uri: format!("file:///tmp/workspace-1/{index}.rs"),
            position: None,
            mutation: None,
        };
        assert!(server.queue(&context, query).unwrap().is_none());
    }
    let overflow = Query {
        kind: RequestKind::Symbols,
        file_id: "overflow".into(),
        revision: 1,
        uri: "file:///tmp/workspace-1/overflow.rs".into(),
        position: None,
        mutation: None,
    };
    assert!(matches!(
        server.queue("symbols:overflow:1", overflow),
        Err(errors::Error::PaneBusy(_))
    ));
}

fn cache_answer(server: &mut Server, context: &str, kind: RequestKind, file_id: &str) {
    let position = (kind != RequestKind::Symbols).then_some(PositionValue {
        line: 0,
        character: 0,
    });
    let query = Query {
        kind,
        file_id: file_id.into(),
        revision: 1,
        uri: format!("file:///tmp/workspace-1/{file_id}.rs"),
        position,
        mutation: None,
    };
    let id = server.queue(context, query).unwrap().unwrap()["id"]
        .as_u64()
        .unwrap();
    let reply = encode(&json!({"jsonrpc":"2.0","id":id,"result":[]})).unwrap();
    server.accept(&reply).unwrap();
}

#[test]
fn cached_answers_are_cleared_on_cross_file_edits_and_restart() {
    let mut server = rust_server();
    server.state = LspState::Ready;
    for file_id in ["main", "lib"] {
        server.documents.insert(
            format!("file:///tmp/workspace-1/{file_id}.rs"),
            OpenDocument {
                file_id: file_id.into(),
                revision: 1,
                generation: 1,
            },
        );
    }
    cache_answer(&mut server, "symbols:main:1", RequestKind::Symbols, "main");
    cache_answer(
        &mut server,
        "definition:main:1:0:0",
        RequestKind::Definition,
        "main",
    );
    cache_answer(
        &mut server,
        "references:main:1:0:0",
        RequestKind::References,
        "main",
    );

    // Same-revision sync of another file keeps cached answers.
    assert!(server.retain_current_revision("lib", 1).is_empty());
    assert!(server.completed("definition:main:1:0:0").is_some());
    assert!(server.completed("references:main:1:0:0").is_some());

    // Editing another file evicts cross-file answers but keeps same-file symbols.
    assert!(server.retain_current_revision("lib", 2).is_empty());
    assert!(server.completed("symbols:main:1").is_some());
    assert!(server.query("definition:main:1:0:0").is_none());
    assert!(server.query("references:main:1:0:0").is_none());
    assert!(!server.has_pending_work());

    // Restarting (including a trust change) clears cached answers without turning them pending,
    // while preserving unanswered queries.
    let pending = Query {
        kind: RequestKind::Symbols,
        file_id: "lib".into(),
        revision: 2,
        uri: "file:///tmp/workspace-1/lib.rs".into(),
        position: None,
        mutation: None,
    };
    assert!(server.queue("symbols:lib:2", pending).unwrap().is_some());
    server.set_trusted(true).unwrap();
    assert!(server.completed.is_empty() && server.completed_order.is_empty());
    assert!(server.query("symbols:main:1").is_none());
    assert!(server.query("symbols:lib:2").is_some());
}
