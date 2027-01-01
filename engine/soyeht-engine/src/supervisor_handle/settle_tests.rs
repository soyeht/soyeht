use super::{
    tests::{INSTANCE, core_with_stub, open_core, resize_of, typed_bytes},
    *,
};
use crate::{ports::testing::FakeSupervisor, test_panes::Answering};

fn send_carried_resize_input(
    core: &mut Core,
) -> (Supervisor, Carried, Option<(FollowUps, Result<Response>)>) {
    core.link_supervisor(Box::new(Answering(|request| match request {
        Request::Resize { .. } => Err(soyeht_ptyd::Error::InvalidResponse),
        _ => Ok(Response::Accepted { bytes: 4 }),
    })));
    core.send_later(resize_of(INSTANCE, 90));
    let link = core.supervisor().unwrap();
    let carried = core.take_later_for(INSTANCE);
    let turn = core.turn(&[INSTANCE]);
    let sent = link.send_input(&turn, &carried, typed_bytes());
    (link, carried, sent)
}

#[test]
fn settle_input_reports_link_loss_when_carried_follow_up_breaks_the_link() {
    let (mut core, root, _) = open_core();
    core.background.busy(LATER_JOB);
    let (link, carried, sent) = send_carried_resize_input(&mut core);

    let settled = core.settle_input(&link, &carried, sent);

    assert!(
        matches!(
            &settled,
            Err(error) if errors::kind(error) == soyeht_protocol::ErrorKind::PtydUnavailable
        ),
        "expected link-loss error, got {settled:?}"
    );
    assert!(core.ptyd.is_none());

    // A failure on a link that was already replaced before settle_input is still ignored.
    let (old, carried, sent) = send_carried_resize_input(&mut core);
    core.link_supervisor(Box::new(FakeSupervisor::default()));

    let settled = core.settle_input(&old, &carried, sent);

    assert!(matches!(settled, Ok(None)));
    assert!(core.ptyd.is_some());
    crate::test_paths::remove_after(core, root);
}

#[test]
fn an_old_size_that_goes_back_to_the_queue_goes_as_the_size_the_pane_has() {
    let (mut core, root, _, asked) = core_with_stub();
    core.background.busy(LATER_JOB);
    core.send_later(resize_of(INSTANCE, 90));
    let carried = core.take_later_for(INSTANCE);

    // The pane got a newer size, which left at once.
    let pane = core.panes.values_mut().next().unwrap();
    pane.stored.pane.cols = 110;
    core.background = crate::offload::Background::inline();
    core.send_later(resize_of(INSTANCE, 110));
    assert!(core.supervisor_later.is_empty());

    assert!(core.requeue_later(&carried));
    assert_eq!(asked.lock().unwrap().last().unwrap(), "shell-instance:110");
    crate::test_paths::remove_after(core, root);
}

#[test]
fn a_size_that_settles_after_a_newer_one_is_not_noted() {
    let (mut core, root, ids) = open_core();
    let pane = ids.split_once('|').unwrap().1;
    core.background.busy(LATER_JOB);
    core.link_supervisor(Box::new(Answering(|request| match request {
        Request::Resize { cols: 80, .. } => Ok(Response::Resized { end_seq: 100 }),
        Request::Resize { .. } => Ok(Response::Resized { end_seq: 105 }),
        Request::Input { .. } => Ok(Response::Accepted { bytes: 4 }),
        _ => Ok(Response::Ok),
    })));
    let resize = |cols, rows| Request::Resize {
        instance_id: INSTANCE.into(),
        cols,
        rows,
        read_through: Some(0),
    };
    let link = core.supervisor().unwrap();
    let earlier = link.call_each(vec![resize(80, 24)]);
    core.send_later(resize(120, 40));
    let carried = core.take_later_for(INSTANCE);
    let turn = core.turn(&[INSTANCE]);
    let input = link.send_input(&turn, &carried, typed_bytes());

    // The newer size, sent with the input, settles before the older one.
    core.settle_input(&link, &carried, input).unwrap();
    core.settle_follow_ups(&link, Ok(earlier));

    let expected = vec![soyeht_store::segments::Size {
        from: 105,
        cols: 120,
        rows: 40,
    }];
    assert_eq!(core.panes[pane].screen.sizes_since(0), expected);

    // The same when both were taken at one position of the output.
    let same_offset_old = link.call_each(vec![resize(100, 30)]);
    let same_offset_new = link.call_each(vec![resize(120, 40)]);
    core.settle_follow_ups(&link, Ok(same_offset_new));
    core.settle_follow_ups(&link, Ok(same_offset_old));
    assert_eq!(core.panes[pane].screen.sizes_since(0), expected);

    // Nor is one of a link that was replaced.
    let stale = link.call_each(vec![resize(80, 24)]);
    core.link_supervisor(Box::new(FakeSupervisor::default()));
    core.settle_follow_ups(&link, Ok(stale));
    assert_eq!(core.panes[pane].screen.sizes_since(0), expected);
    crate::test_paths::remove_after(core, root);
}
