#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::Value;
use soyeht_lsp::{Client, Decoder, Incoming, RequestKind, encode};
use std::io::{Read, Write};
use std::process::{Command, Stdio};

/// The kinds a client is shown for the numbers 1 to 26 of the protocol and for one it does not define.
const SHOWN: &str = "module module module module type method property property method type type \
    function variable variable variable variable variable variable variable property variable \
    property type property function type variable";

#[test]
fn deterministic_server_handles_language_operations_and_diagnostics() {
    // The fake writes what it was started with into its working directory.
    let folder = std::env::temp_dir().join(format!("sn-fake-lsp-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_soyeht-fake-lsp"))
        .current_dir(&folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let mut client = Client::default();
    let initialize = client.initialize("file:///workspace", None).unwrap();
    input.write_all(&encode(&initialize).unwrap()).unwrap();
    let response = read_one(&mut output);
    assert!(
        matches!(client.accept(response).unwrap(), Incoming::Response { call, .. } if call.kind == RequestKind::Initialize)
    );
    let opened = soyeht_lsp::did_open("file:///workspace/main.rs", "rust", 1, "fn main() {}");
    input.write_all(&encode(&opened).unwrap()).unwrap();
    let event = client.accept(read_one(&mut output)).unwrap();
    assert!(matches!(event, Incoming::Diagnostics(published) if published.diagnostics.len() == 1));
    let mut ask = |name: &str| {
        let request = client.symbols(&format!("file:///workspace/{name}"), name);
        input
            .write_all(&encode(&request.unwrap()).unwrap())
            .unwrap();
        match client.accept(read_one(&mut output)).unwrap() {
            Incoming::Response { result, .. } => soyeht_lsp::symbols(&result).unwrap(),
            other => panic!("not an answer: {other:?}"),
        }
    };
    let shown = |symbols: &[soyeht_lsp::Symbol]| {
        let kinds = symbols.iter().map(|symbol| {
            let kind = serde_json::to_value(&symbol.kind).unwrap();
            kind.as_str().unwrap().to_owned()
        });
        kinds.collect::<Vec<_>>().join(" ")
    };
    let tree = ask("kinds.rs");
    assert_eq!(tree[0].name, "all");
    assert_eq!(shown(&tree[1..]), SHOWN);
    let flat = ask("flat.rs");
    assert_eq!(shown(&flat), SHOWN);
    assert_eq!(flat[4].name, tree[5].name);
    assert_eq!(flat[4].selection_range.start, tree[5].selection_range.start);
    child.kill().unwrap();
    child.wait().unwrap();
    std::fs::remove_dir_all(folder).unwrap();
}

fn read_one(reader: &mut impl Read) -> Value {
    let mut decoder = Decoder::default();
    let mut bytes = [0_u8; 128];
    loop {
        let count = reader.read(&mut bytes).unwrap();
        let values = decoder.push(&bytes[..count]).unwrap();
        if let Some(value) = values.into_iter().next() {
            return value;
        }
    }
}
