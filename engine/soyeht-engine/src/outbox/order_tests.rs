use super::*;
use std::sync::{Arc, atomic::AtomicBool};

async fn drain(rx: &mut Receiver) -> Vec<Frame> {
    let mut out = Vec::new();
    while let std::task::Poll::Ready(p) = futures_util::poll!(std::pin::pin!(rx.next())) {
        out.push(p.unwrap().unwrap().frame);
    }
    out
}

#[tokio::test]
async fn frames_of_a_stream_wait_for_its_answer_and_other_streams_pass() {
    let marks = Marks::of_a_new_engine();
    marks.lag();
    let (outbox, mut rx) = channel_of(marks.clone());
    let [first, second, other] = [(); 3].map(|()| Arc::new(AtomicBool::new(true)));
    let text = |text: &str| Frame::Json(text.as_bytes().to_vec());
    let send = |frame: &str, stream: &Arc<AtomicBool>| {
        assert!(outbox.send_stream(text(frame), Arc::clone(stream)));
    };
    let written = marks.commit_undurable();
    assert!(outbox.send_stream_answer(text("answer 1"), &first));
    send("1a", &first);
    marks.commit_undurable();
    assert!(outbox.send_stream_answer(text("answer 2"), &second));
    send("2a", &second);
    send("1b", &first);
    send("other", &other);
    assert_eq!(drain(&mut rx).await, [text("other")]);

    marks.flush_to(written);
    assert_eq!(drain(&mut rx).await, ["answer 1", "1a"].map(text));
    send("2b", &second);
    send("other", &other);
    assert_eq!(drain(&mut rx).await, [text("other")]);
    marks.flush();
    assert_eq!(
        drain(&mut rx).await,
        ["answer 2", "2a", "1b", "2b"].map(text)
    );

    // An answer that waits for nothing does not wait for the bytes of the other terminals either.
    send("other", &other);
    assert!(outbox.send_stream_answer(text("answer 3"), &first));
    assert_eq!(drain(&mut rx).await, ["answer 3", "other"].map(text));
}
