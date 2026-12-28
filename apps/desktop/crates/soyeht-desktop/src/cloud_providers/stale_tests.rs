use super::*;
use std::{sync::mpsc, time::Duration};

type Runner = Box<dyn FnOnce(&CloudProviders, &CloudSpeechConfiguration) -> Vec<TestLine> + Send>;

fn gate(what: &'static str) -> (mpsc::Sender<()>, mpsc::Receiver<()>, Runner) {
    let ((go_tx, go_rx), (done_tx, done_rx)) = (mpsc::channel(), mpsc::channel());
    let run: Runner = Box::new(move |_, _| {
        go_rx.recv().unwrap();
        done_tx.send(()).unwrap();
        vec![TestLine {
            what,
            problem: None,
        }]
    });
    (go_tx, done_rx, run)
}

#[test]
fn stale_results_are_dropped_after_key_change_newer_test_or_remove() {
    let dir = &Scratch::new("stale").0;
    let vault = Arc::new(soyeht_voice_providers::FileKeyVault::new(dir.join("keys")));
    let p = CloudProviders::open(&dir.join("p.json"), vault, dir.join("u"), Arc::new(|| {}));
    p.add(&stub_form("https://speech.example.com/v1")).unwrap();
    let id = p.rows()[0].id.clone();
    let end = |tx: mpsc::Sender<()>, rx: mpsc::Receiver<()>| {
        tx.send(()).unwrap();
        rx.recv().unwrap();
        std::thread::sleep(Duration::from_millis(20));
    };
    let (g1, g2, g3, g4) = (gate("Old"), gate("Older"), gate("New"), gate("Gone"));
    p.test_with(&id, g1.2);
    p.set_key(&id, "sk-new").unwrap();
    end(g1.0, g1.1);
    assert_eq!(p.rows()[0].test, None);
    p.test_with(&id, g2.2);
    p.clear_key(&id).unwrap();
    p.test_with(&id, g3.2);
    end(g3.0, g3.1);
    end(g2.0, g2.1);
    let new = Some(Test::Finished(vec![TestLine {
        what: "New",
        problem: None,
    }]));
    let landed = (0..500).any(|_| {
        std::thread::sleep(Duration::from_millis(10));
        p.rows()[0].test == new
    });
    assert!(landed, "{:?}", p.rows()[0].test);
    p.test_with(&id, g4.2);
    p.remove(&id).unwrap();
    end(g4.0, g4.1);
    assert!(lock(&p.tests).by_id.is_empty());
}
