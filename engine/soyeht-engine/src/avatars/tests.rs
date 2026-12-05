//! The avatar library through the engine's own dispatch (ADR 0166, contract 19).

use super::*;
use crate::{outbox, test_panes};
use soyeht_protocol::{Actor, ErrorKind, Role, attachment::attachment_header};

type Answer = std::result::Result<Outcome, errors::Error>;

struct Rig {
    core: Core,
    directory: crate::test_paths::Folder,
    local: String,
    /// A harness of the profile that an avatar's pane can be started with.
    harness: String,
}

/// A PNG header of the size given, with a few bytes after it: what the library checks, and no image.
fn png_of(width: u32, height: u32, extra: u8) -> Vec<u8> {
    let mut bytes = png::header_of(width, height);
    bytes.extend_from_slice(&[extra; 16]);
    bytes
}

fn png(extra: u8) -> Vec<u8> {
    png_of(64, 48, extra)
}

/// A core on `directory`, whose background work runs at once.
fn boot(directory: &Path) -> Core {
    let mut core = Core::open(directory).unwrap();
    core.background = crate::offload::Background::inline();
    core.link_supervisor(Box::new(test_panes::Answering(|_| {
        Ok(soyeht_ptyd::wire::Response::Ok)
    })));
    core
}

impl Rig {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!("soyeht-avatars-{}", Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let mut rig = Self {
            core: boot(&directory),
            directory: crate::test_paths::Folder::new(directory),
            local: String::new(),
            harness: "avatar-test".into(),
        };
        rig.local = rig.connect(Role::HumanLocal, None);
        rig.add_harness("avatar-test");
        rig
    }

    /// Adds a harness to the profile. The program is never started: the supervisor of the rig
    /// answers every start.
    fn add_harness(&mut self, id: &str) {
        let program = std::env::current_exe().unwrap();
        self.call(
            "harness.custom.create",
            json!({"harness": {"id": id, "name": id,
                "command": program.to_string_lossy(), "args": [], "version": "1"}}),
        )
        .unwrap();
    }

    /// The engine stops and starts again on the same data.
    fn restart(&mut self) {
        let local = self.local.clone();
        self.core.disconnect(&local).unwrap();
        self.core = boot(&self.directory);
        self.local = self.connect(Role::HumanLocal, None);
    }

    /// A connection that has said `hello`: the person at the computer, or another role.
    fn connect(&mut self, role: Role, device: Option<&str>) -> String {
        let (outbox, receiver) = outbox::channel();
        // The test never reads this connection's notifications.
        std::mem::forget(receiver);
        let connection = self.core.connect(true, true, outbox).unwrap();
        if role == Role::HumanLocal {
            let hello = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
                "client":"avatar-test","clientVersion":"1","protocolVersion":1}});
            self.core.dispatch(&connection, hello).unwrap();
            return connection;
        }
        let client = self.core.clients.get_mut(&connection).unwrap();
        client.scope = format!("device:{}", device.unwrap_or("test"));
        client.actor = Some(Actor {
            role,
            client: "test".into(),
            device_id: device.map(str::to_owned),
            pane_id: None,
        });
        connection
    }

    fn outcome(&mut self, connection: &str, method: &str, mut params: Value) -> Answer {
        if params.get("idempotencyKey").is_none() && method != "avatar.list" {
            params["idempotencyKey"] = json!(Uuid::new_v4().to_string());
        }
        let request = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
        self.core.dispatch_inline(connection, request)
    }

    fn call_as(&mut self, connection: &str, method: &str, params: Value) -> Result<Value> {
        match self.outcome(connection, method, params)? {
            Outcome::Reply(value) => {
                soyeht_protocol::validate::result(method, &value).unwrap();
                Ok(value)
            }
            _ => panic!("{method} did not reply with a value"),
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let connection = self.local.clone();
        self.call_as(&connection, method, params)
    }

    /// Sends the bytes as the frames that come before a request, and names them as the request does.
    fn upload(&mut self, bytes: &[u8]) -> Value {
        let id = Uuid::new_v4().to_string();
        let header = attachment_header(&id).unwrap();
        let local = self.local.clone();
        let attachments = &mut self.core.clients.get_mut(&local).unwrap().attachments;
        for chunk in bytes.chunks(limits::ATTACHMENT_PAYLOAD_BYTES) {
            attachments.push(header, chunk).unwrap();
        }
        json!({"attachmentId": id, "mimeType": "image/png", "name": "face.png",
               "bytes": bytes.len().to_string()})
    }

    fn create(&mut self, name: &str, bytes: &[u8]) -> Result<Value> {
        let picture = self.upload(bytes);
        self.call(
            "avatar.create",
            json!({"name": name, "kind": "uploaded", "picture": picture}),
        )
    }

    fn avatar(&mut self, name: &str) -> Avatar {
        let made = self.create(name, &png(1)).unwrap();
        serde_json::from_value(made["avatar"].clone()).unwrap()
    }

    fn workspace(&mut self, name: &str) -> String {
        let path = self.directory.join(name);
        std::fs::create_dir(&path).unwrap();
        let made = self
            .call(
                "workspace.create",
                json!({"name": name, "path": path.to_string_lossy()}),
            )
            .unwrap();
        made["workspace"]["workspaceId"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn assign_as(
        &mut self,
        connection: &str,
        workspace: &str,
        avatar: &str,
        base: &str,
        extra: Value,
    ) -> Result<Value> {
        let mut params = json!({"workspaceId": workspace, "avatarId": avatar,
            "harness": self.harness, "baseRevision": base});
        for (key, value) in extra.as_object().unwrap() {
            params[key] = value.clone();
        }
        self.call_as(connection, "avatar.assign", params)
    }

    fn assign(&mut self, workspace: &str, avatar: &str, base: &str, extra: Value) -> Result<Value> {
        let connection = self.local.clone();
        self.assign_as(&connection, workspace, avatar, base, extra)
    }

    /// The `avatar.changed` events written so far, as their parameters.
    fn changes(&mut self) -> Vec<Value> {
        self.core
            .store
            .replay(0)
            .unwrap()
            .1
            .into_iter()
            .filter(|event| event.method == "avatar.changed")
            .map(|event| {
                // What the engine publishes is what the contract says it is.
                #[cfg(feature = "contract-checks")]
                {
                    let shown =
                        soyeht_protocol::contract::roundtrip("AvatarChangedEvent", &event.params);
                    assert_eq!(shown.unwrap(), event.params);
                }
                event.params
            })
            .collect()
    }

    fn folder(&self, avatar: &str) -> PathBuf {
        avatar_directory(&self.core, avatar)
    }
}

fn kind(answer: &Result<Value>) -> ErrorKind {
    errors::kind(answer.as_ref().unwrap_err())
}

#[test]
fn an_avatar_is_made_from_a_picture_and_is_listed() {
    let mut rig = Rig::new();
    let picture = rig.upload(&png(1));
    let made = rig
        .call(
            "avatar.create",
            json!({"name": "  Sabio ", "kind": "generated", "picture": picture,
                   "imageProvider": "a-provider", "imageModel": "a-model"}),
        )
        .unwrap();
    let avatar: Avatar = serde_json::from_value(made["avatar"].clone()).unwrap();
    assert_eq!(avatar.name, "Sabio");
    assert_eq!(avatar.source_hash, hex_digest(&png(1)));
    assert_eq!(avatar.image_provider.as_deref(), Some("a-provider"));
    assert_eq!(avatar.image_model.as_deref(), Some("a-model"));
    assert_eq!(
        std::fs::read(rig.folder(&avatar.avatar_id).join(SOURCE_FILE)).unwrap(),
        png(1)
    );
    let listed = rig.call("avatar.list", json!({})).unwrap();
    assert_eq!(listed["avatars"][0]["avatarId"], avatar.avatar_id);
    assert_eq!(listed["bindings"], json!([]));
    let events = rig.changes();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["avatar"]["name"], "Sabio");
    assert!(events[0].get("binding").is_none());
}

#[test]
fn a_picture_that_is_not_a_png_of_a_size_the_library_takes_makes_nothing() {
    let mut rig = Rig::new();
    let side = u32::try_from(limits::AVATAR_PICTURE_DIMENSION).unwrap();
    let signature_only = b"\x89PNG\r\n\x1a\n\0".to_vec();
    for (label, bytes) in [
        ("a GIF", b"GIF89a not a png".to_vec()),
        ("the signature and nothing else", signature_only),
        ("no width", png_of(0, 48, 1)),
        ("no height", png_of(64, 0, 1)),
        ("a width over the limit", png_of(side + 1, 48, 1)),
        ("a height over the limit", png_of(64, side + 1, 1)),
    ] {
        let refused = rig.create("Sabio", &bytes);
        assert_eq!(kind(&refused), ErrorKind::InvalidParams, "{label}");
    }
    let mut jpeg = rig.upload(&png(1));
    jpeg["mimeType"] = json!("image/jpeg");
    let refused = rig.call(
        "avatar.create",
        json!({"name": "Sabio", "kind": "uploaded", "picture": jpeg}),
    );
    assert_eq!(kind(&refused), ErrorKind::InvalidParams);
    assert_eq!(kind(&rig.create("   ", &png(1))), ErrorKind::InvalidParams);
    for refused_kind in ["preset", "hologram"] {
        let picture = rig.upload(&png(1));
        let refused = rig.call(
            "avatar.create",
            json!({"name": "Sabio", "kind": refused_kind, "picture": picture}),
        );
        assert_eq!(kind(&refused), ErrorKind::InvalidParams, "{refused_kind}");
    }
    assert_eq!(
        rig.call("avatar.list", json!({})).unwrap()["avatars"],
        json!([])
    );
    assert!(rig.changes().is_empty());
    let leftovers = std::fs::read_dir(rig.directory.join(AVATARS_DIRECTORY))
        .map_or(0, |entries| entries.count());
    assert_eq!(leftovers, 0);
}

#[test]
fn a_picture_that_never_arrived_or_is_too_large_is_refused_with_the_kind_the_contract_names() {
    let mut rig = Rig::new();
    // Named in the request, and never sent.
    let missing = json!({"attachmentId": Uuid::new_v4().to_string(), "mimeType": "image/png",
                         "name": "face.png", "bytes": "64"});
    let never = rig.call(
        "avatar.create",
        json!({"name": "Sabio", "kind": "uploaded", "picture": missing}),
    );
    assert_eq!(kind(&never), ErrorKind::InvalidParams);
    // Sent, but not what the request says it is.
    let mut short = rig.upload(&png(1));
    short["bytes"] = json!("999");
    let wrong_size = rig.call(
        "avatar.create",
        json!({"name": "Sabio", "kind": "uploaded", "picture": short}),
    );
    assert_eq!(kind(&wrong_size), ErrorKind::InvalidParams);
    // Over the library's limit, and under the connection's.
    let mut big = png(1);
    big.resize(limits::AVATAR_PICTURE_BYTES + 1, 0);
    assert_eq!(
        kind(&rig.create("Big", &big)),
        ErrorKind::AttachmentLimitExceeded
    );
    // Over what the connection takes at all.
    let mut huge = png(1);
    huge.resize(limits::PROMPT_ATTACHMENT_TOTAL_BYTES + 1, 0);
    assert_eq!(
        kind(&rig.create("Huge", &huge)),
        ErrorKind::AttachmentLimitExceeded
    );
    assert_eq!(
        rig.call("avatar.list", json!({})).unwrap()["avatars"],
        json!([])
    );
}

#[test]
fn a_request_the_schema_refuses_after_its_frames_were_sent_leaves_nothing_pending() {
    let mut rig = Rig::new();
    // An avatar.create refused by the schema (a name past the limit).
    let picture = rig.upload(&png(1));
    let long_name = "x".repeat(limits::AVATAR_NAME_CHARS + 1);
    let refused = rig.call(
        "avatar.create",
        json!({"name": long_name, "kind": "uploaded", "picture": picture}),
    );
    assert_eq!(kind(&refused), ErrorKind::InvalidParams);
    assert!(rig.call("avatar.list", json!({})).is_ok());
    // The same for the other users of attachment frames: a prompt and a writing image.
    for method in ["pane.prompt", "writing.format"] {
        rig.upload(&png(2));
        let refused = rig.call(method, json!({}));
        assert_eq!(kind(&refused), ErrorKind::InvalidParams, "{method}");
        assert!(rig.call("avatar.list", json!({})).is_ok(), "after {method}");
    }
}

/// Sends one frame of an upload, as the client does before the request that names it.
fn push_frame(rig: &mut Rig, connection: &str, id: &str, chunk: &[u8]) {
    let header = attachment_header(id).unwrap();
    let client = rig.core.clients.get_mut(connection).unwrap();
    client.attachments.push(header, chunk).unwrap();
}

#[test]
fn a_refused_request_drops_the_frames_only_when_they_are_its_own() {
    let mut rig = Rig::new();
    let agent = rig.connect(Role::Agent, None);
    let id = Uuid::new_v4().to_string();
    // An agent may not make an avatar, and its frames go with the refusal.
    push_frame(&mut rig, &agent, &id, b"bytes");
    let picture = json!({"attachmentId": id, "mimeType": "image/png", "name": "face.png",
                         "bytes": "5"});
    let forbidden = rig.call_as(
        &agent,
        "avatar.create",
        json!({"name": "X", "kind": "uploaded", "picture": picture}),
    );
    assert_eq!(kind(&forbidden), ErrorKind::ForbiddenRole);
    assert!(!rig.core.clients[&agent].attachments.is_pending());
    // A request that takes none is refused too, and it leaves the frames of the request still on
    // its way as they are, as on main.
    push_frame(&mut rig, &agent, &Uuid::new_v4().to_string(), b"bytes");
    let forbidden = rig.call_as(&agent, "avatar.list", json!({}));
    assert_eq!(kind(&forbidden), ErrorKind::ForbiddenRole);
    assert!(rig.core.clients[&agent].attachments.is_pending());
}

#[test]
fn frames_that_arrive_before_hello_or_a_pairing_request_are_strays() {
    let mut rig = Rig::new();
    let (outbox, receiver) = outbox::channel();
    std::mem::forget(receiver);
    let connection = rig.core.connect(true, true, outbox).unwrap();
    push_frame(&mut rig, &connection, &Uuid::new_v4().to_string(), b"stray");
    let hello = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
        "client":"avatar-test","clientVersion":"1","protocolVersion":1}});
    rig.core.dispatch(&connection, hello).unwrap();
    assert!(!rig.core.clients[&connection].attachments.is_pending());
    // A pairing request, whatever its outcome.
    push_frame(&mut rig, &connection, &Uuid::new_v4().to_string(), b"stray");
    let refused = rig.outcome(&connection, "pair.begin", json!({}));
    assert!(refused.is_err());
    assert!(!rig.core.clients[&connection].attachments.is_pending());
}

#[test]
fn an_unrelated_request_between_the_frames_of_an_upload_does_not_destroy_it() {
    let mut rig = Rig::new();
    let local = rig.local.clone();
    let bytes = png(5);
    let (first, second) = bytes.split_at(20);
    let id = Uuid::new_v4().to_string();
    push_frame(&mut rig, &local, &id, first);
    // The interrupting request is refused, as it is on main, and the upload goes on.
    let interrupted = rig.call("avatar.list", json!({}));
    assert_eq!(kind(&interrupted), ErrorKind::InvalidParams);
    push_frame(&mut rig, &local, &id, second);
    let interrupted = rig.call("avatar.list", json!({}));
    assert_eq!(kind(&interrupted), ErrorKind::InvalidParams);
    let picture = json!({"attachmentId": id, "mimeType": "image/png", "name": "face.png",
                         "bytes": bytes.len().to_string()});
    let made = rig
        .call(
            "avatar.create",
            json!({"name": "Sabio", "kind": "uploaded", "picture": picture}),
        )
        .unwrap();
    assert_eq!(made["avatar"]["sourceHash"], hex_digest(&bytes));
    assert!(rig.call("avatar.list", json!({})).is_ok());
}

#[test]
fn the_same_picture_sent_again_with_the_same_key_is_one_avatar() {
    let mut rig = Rig::new();
    let key = Uuid::new_v4().to_string();
    let mut made = vec![];
    for _ in 0..2 {
        let picture = rig.upload(&png(3));
        made.push(
            rig.call(
                "avatar.create",
                json!({"name": "Sabio", "kind": "generated", "picture": picture,
                       "idempotencyKey": key}),
            )
            .unwrap(),
        );
    }
    assert_eq!(made[0], made[1]);
    let listed = rig.call("avatar.list", json!({})).unwrap();
    assert_eq!(listed["avatars"].as_array().unwrap().len(), 1);
    // Another picture under the same key is another request.
    let picture = rig.upload(&png(4));
    let other = rig.call(
        "avatar.create",
        json!({"name": "Sabio", "kind": "generated", "picture": picture, "idempotencyKey": key}),
    );
    assert_eq!(kind(&other), ErrorKind::IdempotencyConflict);
}

#[test]
fn the_library_holds_the_most_the_contract_says() {
    let mut rig = Rig::new();
    for index in 0..limits::AVATAR_COUNT {
        rig.create(&format!("Avatar {index}"), &png(1)).unwrap();
    }
    assert_eq!(
        kind(&rig.create("One more", &png(1))),
        ErrorKind::InvalidParams
    );
}

#[test]
fn two_avatars_may_have_the_same_name() {
    let mut rig = Rig::new();
    let first = rig.avatar("Sabio");
    let second = rig.avatar("Sabio");
    assert_ne!(first.avatar_id, second.avatar_id);
    assert_eq!(first.name, second.name);
}

#[test]
fn an_avatar_is_renamed_and_its_clients_are_told() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio");
    let renamed = rig
        .call(
            "avatar.rename",
            json!({"avatarId": avatar.avatar_id, "name": "Mentor"}),
        )
        .unwrap();
    assert_eq!(renamed["avatar"]["name"], "Mentor");
    assert_eq!(rig.changes().last().unwrap()["avatar"]["name"], "Mentor");
    let missing = rig.call("avatar.rename", json!({"avatarId": "nobody", "name": "X"}));
    assert_eq!(kind(&missing), ErrorKind::NotFound);
    let blank = rig.call(
        "avatar.rename",
        json!({"avatarId": avatar.avatar_id, "name": " "}),
    );
    assert_eq!(kind(&blank), ErrorKind::InvalidParams);
}

/// Every file the database keeps, joined: the main file, the write-ahead log and the index of it.
fn database_bytes(directory: &Path) -> Vec<u8> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(directory).unwrap().flatten() {
        if entry.file_name().to_string_lossy().starts_with("soyeht.db") {
            all.extend(std::fs::read(entry.path()).unwrap());
        }
    }
    all
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

#[test]
fn an_assigned_avatar_binds_the_workspace_and_a_key_in_the_request_is_never_kept() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio");
    let workspace = rig.workspace("project");
    let bound = rig
        .assign(
            &workspace,
            &avatar.avatar_id,
            "0",
            json!({"model": "a-model", "effort": "high", "persona": "persona-marker-text",
                   "hearing": {"providerId": "cloud", "language": "pt-BR", "apiKey": "sk-secret"},
                   "voice": {"providerId": "cloud", "voiceId": "v1", "token": "sk-secret"},
                   "apiKey": "sk-secret"}),
        )
        .unwrap();
    let binding = &bound["binding"];
    assert_eq!(binding["harness"], rig.harness);
    assert_eq!(binding["persona"], "persona-marker-text");
    assert_eq!(binding["revision"], "1");
    let listed = rig.call("avatar.list", json!({})).unwrap();
    assert_eq!(listed["bindings"][0], *binding);
    let events = rig.changes();
    assert_eq!(events.last().unwrap()["workspaceId"], workspace);
    assert_eq!(events.last().unwrap()["binding"], *binding);
    // The keys went nowhere: not in an answer, an event or what the database holds. The persona is
    // found in the same bytes, so the search reads what holds the data.
    assert!(!listed.to_string().contains("sk-secret"));
    assert!(
        !serde_json::to_string(&events)
            .unwrap()
            .contains("sk-secret")
    );
    let stored = database_bytes(&rig.directory);
    assert!(contains(&stored, "persona-marker-text"));
    assert!(!contains(&stored, "sk-secret"));
}

#[test]
fn an_assignment_needs_an_open_workspace_and_an_avatar_of_the_library() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio");
    let workspace = rig.workspace("project");
    let unknown_workspace = rig.assign("nobody", &avatar.avatar_id, "0", json!({}));
    assert_eq!(kind(&unknown_workspace), ErrorKind::NotFound);
    let unknown_avatar = rig.assign(&workspace, "nobody", "0", json!({}));
    assert_eq!(kind(&unknown_avatar), ErrorKind::NotFound);
    rig.call("workspace.close", json!({"workspaceId": workspace}))
        .unwrap();
    let closed = rig.assign(&workspace, &avatar.avatar_id, "0", json!({}));
    assert_eq!(kind(&closed), ErrorKind::NotFound);
}

#[test]
fn a_client_with_an_old_copy_cannot_overwrite_a_newer_binding() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio");
    let workspace = rig.workspace("project");
    let phone = rig.connect(Role::HumanDevice, Some("phone-1"));
    rig.assign(
        &workspace,
        &avatar.avatar_id,
        "0",
        json!({"persona": "v1", "model": "m1"}),
    )
    .unwrap();
    // The computer and the phone both read revision 1. The computer changes the persona.
    let newer = rig
        .assign(
            &workspace,
            &avatar.avatar_id,
            "1",
            json!({"persona": "v2", "model": "m1"}),
        )
        .unwrap();
    assert_eq!(newer["binding"]["revision"], "2");
    // The phone writes from what it read: refused, and nothing changes.
    let stale = rig.assign_as(
        &phone,
        &workspace,
        &avatar.avatar_id,
        "1",
        json!({"persona": "v1"}),
    );
    assert_eq!(kind(&stale), ErrorKind::StaleVersion);
    let listed = rig.call("avatar.list", json!({})).unwrap();
    assert_eq!(listed["bindings"][0]["persona"], "v2");
    assert_eq!(listed["bindings"][0]["model"], "m1");
    assert_eq!(listed["bindings"][0]["revision"], "2");
    // After it reads again, it writes.
    let fresh = rig
        .assign_as(
            &phone,
            &workspace,
            &avatar.avatar_id,
            "2",
            json!({"persona": "v3"}),
        )
        .unwrap();
    assert_eq!(fresh["binding"]["revision"], "3");
    // A first assignment that thinks the workspace already has one is stale too.
    let other = rig.workspace("other");
    let early = rig.assign(&other, &avatar.avatar_id, "1", json!({}));
    assert_eq!(kind(&early), ErrorKind::StaleVersion);
}

#[test]
fn an_avatar_that_a_workspace_has_is_not_deleted_until_the_workspace_changes_or_closes() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio");
    let other = rig.avatar("Other");
    let workspace = rig.workspace("project");
    rig.assign(
        &workspace,
        &avatar.avatar_id,
        "0",
        json!({"persona": "secret persona"}),
    )
    .unwrap();
    let busy = rig.call("avatar.delete", json!({"avatarId": avatar.avatar_id}));
    assert_eq!(kind(&busy), ErrorKind::PaneBusy);
    // It tells the person what to do, not that storage failed.
    let message = errors::wire(busy.unwrap_err()).message;
    assert!(
        message.contains("another one") && message.contains("workspaces"),
        "{message}"
    );
    assert!(rig.folder(&avatar.avatar_id).exists());
    rig.assign(&workspace, &other.avatar_id, "1", json!({}))
        .unwrap();
    let gone = rig
        .call("avatar.delete", json!({"avatarId": avatar.avatar_id}))
        .unwrap();
    assert_eq!(gone, json!({"avatarId": avatar.avatar_id, "removed": true}));
    assert!(!rig.folder(&avatar.avatar_id).exists());
    let last = rig.changes().pop().unwrap();
    assert_eq!(last["avatarId"], avatar.avatar_id);
    assert!(last.get("avatar").is_none());
    assert_eq!(last["removed"], true);
    assert!(last.get("binding").is_none());
    // Closing the workspace takes its binding, and the persona in it, with it.
    rig.call("workspace.close", json!({"workspaceId": workspace}))
        .unwrap();
    let listed = rig.call("avatar.list", json!({})).unwrap();
    assert_eq!(listed["bindings"], json!([]));
    rig.call("avatar.delete", json!({"avatarId": other.avatar_id}))
        .unwrap();
    let again = rig.call("avatar.delete", json!({"avatarId": other.avatar_id}));
    assert_eq!(kind(&again), ErrorKind::NotFound);
}

#[test]
fn an_agent_and_a_chief_have_none_of_the_avatar_methods() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio");
    let workspace = rig.workspace("project");
    let picture = json!({"attachmentId": Uuid::new_v4().to_string(), "mimeType": "image/png",
                         "name": "face.png", "bytes": "64"});
    let calls = [
        ("avatar.list", json!({})),
        (
            "avatar.create",
            json!({"name": "X", "kind": "uploaded", "picture": picture}),
        ),
        (
            "avatar.rename",
            json!({"avatarId": avatar.avatar_id, "name": "Y"}),
        ),
        ("avatar.delete", json!({"avatarId": avatar.avatar_id})),
        (
            "avatar.assign",
            json!({"workspaceId": workspace, "avatarId": avatar.avatar_id,
                   "harness": rig.harness, "baseRevision": "0"}),
        ),
    ];
    assert_eq!(calls.len(), 5);
    let package = json!({"avatarId": avatar.avatar_id, "packageHash": "a".repeat(64),
                         "path": "avatar.json", "offset": "0", "length": "10"});
    let calls: Vec<_> = calls
        .into_iter()
        .chain([
            (
                "avatar.build",
                json!({"avatarId": avatar.avatar_id, "framesFolder": "/"}),
            ),
            ("avatar.package.read", package),
        ])
        .collect();
    for role in [Role::Agent, Role::Chief] {
        let connection = rig.connect(role, None);
        for (method, params) in &calls {
            let refused = rig.call_as(&connection, method, params.clone());
            assert_eq!(kind(&refused), ErrorKind::ForbiddenRole, "{method}");
        }
    }
    let listed = rig.call("avatar.list", json!({})).unwrap();
    assert_eq!(listed["avatars"].as_array().unwrap().len(), 1);
    assert_eq!(listed["bindings"], json!([]));
}

#[test]
fn the_library_is_still_there_when_the_engine_starts_again_and_orphan_folders_are_swept() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio");
    let workspace = rig.workspace("project");
    rig.assign(
        &workspace,
        &avatar.avatar_id,
        "0",
        json!({"persona": "Be brief."}),
    )
    .unwrap();
    let before = rig.call("avatar.list", json!({})).unwrap();
    // What a crash leaves: the folder of an avatar whose creation never committed, and a stray file.
    let orphan = rig
        .directory
        .join(AVATARS_DIRECTORY)
        .join("never-committed");
    std::fs::create_dir_all(&orphan).unwrap();
    std::fs::write(orphan.join(SOURCE_FILE), png(9)).unwrap();
    std::fs::write(
        rig.directory.join(AVATARS_DIRECTORY).join("stray.txt"),
        b"x",
    )
    .unwrap();
    rig.restart();
    assert_eq!(rig.call("avatar.list", json!({})).unwrap(), before);
    assert!(!orphan.exists());
    assert!(
        !rig.directory
            .join(AVATARS_DIRECTORY)
            .join("stray.txt")
            .exists()
    );
    assert!(rig.folder(&avatar.avatar_id).join(SOURCE_FILE).exists());
}

#[test]
fn the_engine_offers_the_avatars_capability() {
    let rig = Rig::new();
    let avatars = crate::errors::wire_name(&soyeht_protocol::EngineCapability::Avatars);
    assert!(rig.core.capabilities().contains(&avatars));
}

mod project_pane;

/// A program that makes a package of two files, or fails with a kind, and reports steps.
struct StandIn {
    fails: Option<&'static str>,
    /// What the package holds, so two builds make two packages.
    payload: Vec<u8>,
}

impl crate::ports::AvatarBuilder for StandIn {
    fn build(
        &self,
        job: &crate::ports::BuildJob,
        step: &mut dyn FnMut(crate::ports::Step),
    ) -> std::result::Result<crate::ports::BuildReport, &'static str> {
        for done in 1..=2 {
            step(crate::ports::Step {
                stage: "frame".into(),
                done,
                total: 3,
            });
        }
        assert!(job.frames.is_dir() && job.source.is_file());
        if let Some(kind) = self.fails {
            return Err(kind);
        }
        let document = br#"{"format":"soyeht-avatar"}"#.to_vec();
        std::fs::create_dir_all(job.out.join("eyes")).unwrap();
        let mut files = Vec::new();
        for (path, bytes) in [("avatar.json", &document), ("eyes/half.png", &self.payload)] {
            std::fs::write(job.out.join(path), bytes).unwrap();
            files.push(soyeht_protocol::AvatarPackageFile {
                path: path.into(),
                bytes: bytes.len().to_string(),
                sha256: hex_digest(bytes),
            });
        }
        Ok(crate::ports::BuildReport {
            hash: hex_digest(&self.payload),
            files,
        })
    }
}

struct Builds(std::sync::Arc<StandIn>);

impl crate::hooks::Hooks for Builds {
    fn avatar_builder(&self) -> Option<std::sync::Arc<dyn crate::ports::AvatarBuilder>> {
        Some(self.0.clone())
    }
}

impl Rig {
    /// The engine builds with `payload` in its package, or fails with `fails`.
    fn builds(&mut self, fails: Option<&'static str>, payload: Vec<u8>) {
        self.core.hooks =
            std::sync::Arc::new(Builds(std::sync::Arc::new(StandIn { fails, payload })));
    }

    fn build(&mut self, avatar: &str) -> Result<Value> {
        let frames = self.directory.to_string_lossy().into_owned();
        self.call(
            "avatar.build",
            json!({"avatarId": avatar, "framesFolder": frames}),
        )
    }

    fn build_of(&mut self, avatar: &str) -> Value {
        let listed = self.call("avatar.list", json!({})).unwrap();
        let found = listed["avatars"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["avatarId"] == avatar)
            .unwrap();
        found["build"].clone()
    }

    fn read(&mut self, avatar: &str, hash: &str, path: &str, offset: u64, length: u64) -> Answer {
        self.outcome(
            &self.local.clone(),
            "avatar.package.read",
            json!({"avatarId": avatar, "packageHash": hash, "path": path,
                   "offset": offset.to_string(), "length": length.to_string()}),
        )
    }
}

#[test]
fn a_build_makes_a_package_that_is_read_back_in_ranges_under_its_hash() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    assert_eq!(rig.build_of(&avatar)["state"], "none");
    let payload: Vec<u8> = (0..600_000u32).map(|i| (i % 251) as u8).collect();
    rig.builds(None, payload.clone());
    let started = rig.build(&avatar).unwrap();
    assert_eq!(started["avatar"]["build"]["state"], "building");
    let build = rig.build_of(&avatar);
    assert_eq!(build["state"], "ready");
    let hash = build["packageHash"].as_str().unwrap().to_owned();
    assert_eq!(hash, hex_digest(&payload));
    assert_eq!(build["files"].as_array().unwrap().len(), 2);
    assert!(build.get("failure").is_none());
    // The building state and then the ready one were both published.
    let states: Vec<_> = rig
        .changes()
        .iter()
        .map(|event| event["avatar"]["build"]["state"].clone())
        .collect();
    assert_eq!(states, ["none", "building", "ready"]);
    // The whole file in the ranges of an attachment, the last one short.
    let mut read_back = Vec::new();
    loop {
        let Outcome::Attachment {
            result,
            reference,
            bytes,
        } = rig
            .read(
                &avatar,
                &hash,
                "eyes/half.png",
                read_back.len() as u64,
                262_144,
            )
            .unwrap()
        else {
            panic!("a read answers with an attachment");
        };
        assert_eq!(result["size"], payload.len().to_string());
        assert_eq!(reference.mime_type, "image/png");
        assert_eq!(reference.bytes, bytes.len().to_string());
        read_back.extend_from_slice(&bytes);
        if read_back.len() == payload.len() {
            break;
        }
    }
    assert_eq!(read_back, payload);
    // What is refused: another package, a file the build does not list, a path out of it, an empty
    // or an oversized read, a start past the end, and a package nobody built.
    let refused = |answer: Answer| kind(&answer.map(|_| json!({})));
    assert_eq!(
        refused(rig.read(&avatar, &"0".repeat(64), "eyes/half.png", 0, 10)),
        ErrorKind::StaleVersion
    );
    for path in ["eyes/up.png", "../source.png", "/etc/passwd"] {
        assert_eq!(
            refused(rig.read(&avatar, &hash, path, 0, 10)),
            ErrorKind::NotFound,
            "{path}"
        );
    }
    for (offset, length) in [(0, 0), (0, 262_145), (600_000, 10)] {
        assert_eq!(
            refused(rig.read(&avatar, &hash, "eyes/half.png", offset, length)),
            ErrorKind::InvalidParams
        );
    }
    let other = rig.avatar("Other").avatar_id;
    assert_eq!(
        refused(rig.read(&other, &hash, "eyes/half.png", 0, 10)),
        ErrorKind::NotFound
    );
    // The package is on disk where the avatar's folder keeps it, and nothing of the build is left.
    let folder = rig.directory.join("avatars").join(&avatar);
    assert!(folder.join("package/avatar.json").is_file());
    assert!(!folder.join("package.building").exists());
    assert!(!folder.join("build-progress.json").exists());
}

#[test]
fn a_build_that_fails_says_why_with_a_kind_and_a_later_build_replaces_the_package() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    rig.builds(Some("no_face"), vec![1; 10]);
    rig.build(&avatar).unwrap();
    let build = rig.build_of(&avatar);
    assert_eq!(
        (build["state"].as_str(), build["failure"].as_str()),
        (Some("failed"), Some("no_face"))
    );
    assert!(build.get("packageHash").is_none() && build.get("files").is_none());
    // A kind the contract does not list is `build_failed`, never the program's own word.
    rig.builds(Some("a message with /a/path"), vec![1; 10]);
    rig.build(&avatar).unwrap();
    assert_eq!(rig.build_of(&avatar)["failure"], "build_failed");
    // A frames folder that is not one is refused before anything changes.
    rig.builds(None, vec![2; 10]);
    for folder in ["relative/folder", "/no/such/folder/at/all"] {
        let refused = rig.call(
            "avatar.build",
            json!({"avatarId": avatar, "framesFolder": folder}),
        );
        assert_eq!(kind(&refused), ErrorKind::InvalidParams, "{folder}");
    }
    assert_eq!(rig.build_of(&avatar)["failure"], "build_failed");
    rig.build(&avatar).unwrap();
    let first = rig.build_of(&avatar)["packageHash"].clone();
    rig.builds(None, vec![3; 10]);
    rig.build(&avatar).unwrap();
    assert_ne!(rig.build_of(&avatar)["packageHash"], first);
    let unknown = rig.call(
        "avatar.build",
        json!({"avatarId": "nobody", "framesFolder": "/"}),
    );
    assert_eq!(kind(&unknown), ErrorKind::NotFound);
}

#[test]
fn a_build_that_was_running_when_the_engine_stopped_is_failed_as_interrupted_and_none_is_deleted_while_it_runs()
 {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    // The state a running build leaves: the engine stops before the job ends.
    let running = soyeht_protocol::AvatarBuild {
        state: "building".into(),
        failure: None,
        package_hash: None,
        files: None,
    };
    crate::ports::StorePort::mutate(&mut rig.core.store, "engine", "key", "avatar.build", |tx| {
        soyeht_store::avatars::set_build_in(tx, &avatar, &running)?;
        Ok((json!({}), vec![]))
    })
    .unwrap();
    assert_eq!(kind(&rig.build(&avatar)), ErrorKind::PaneBusy);
    assert_eq!(
        kind(&rig.call("avatar.delete", json!({"avatarId": avatar}))),
        ErrorKind::PaneBusy
    );
    std::fs::create_dir_all(
        rig.directory
            .join("avatars")
            .join(&avatar)
            .join("package.building"),
    )
    .unwrap();
    rig.restart();
    let build = rig.build_of(&avatar);
    assert_eq!(
        (build["state"].as_str(), build["failure"].as_str()),
        (Some("failed"), Some("interrupted"))
    );
    assert_eq!(
        rig.changes().last().unwrap()["avatar"]["build"]["failure"],
        "interrupted"
    );
    assert!(
        !rig.directory
            .join("avatars")
            .join(&avatar)
            .join("package.building")
            .exists()
    );
    // It can be built again.
    rig.builds(None, vec![5; 10]);
    rig.build(&avatar).unwrap();
    assert_eq!(rig.build_of(&avatar)["state"], "ready");
}

#[test]
fn each_step_the_build_reports_is_a_progress_event_and_none_is_written_to_the_log() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    let (outbox, receiver) = outbox::channel();
    std::mem::forget(receiver);
    let watcher = rig.core.connect(true, true, outbox.clone()).unwrap();
    rig.core
        .dispatch(
            &watcher,
            json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
            "client":"watcher","clientVersion":"1","protocolVersion":1}}),
        )
        .unwrap();
    // The watcher hears events from now on.
    rig.core.clients.get_mut(&watcher).unwrap().events = true;
    let before = outbox.queued();
    rig.builds(None, vec![4; 10]);
    rig.build(&avatar).unwrap();
    // The two changes of state were published at once; the steps wait for the tick like any
    // result of a job, and are published then (what is queued is a count of bytes).
    let states = outbox.queued();
    assert!(states > before);
    rig.core.apply_background();
    assert!(outbox.queued() > states);
    assert!(
        rig.core
            .store
            .replay(0)
            .unwrap()
            .1
            .iter()
            .all(|event| event.method != "avatar.build.progress")
    );
}
