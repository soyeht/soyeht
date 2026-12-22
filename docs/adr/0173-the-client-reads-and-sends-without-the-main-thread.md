# ADR 0173: The client reads, matches and sends without the main thread

- Status: accepted. Changes where the client's connection work runs; nothing changes for the engine or the wire.
- Date: 2026-11-20

## Context

A Release build of the Mac app with agents streaming in workspaces that are not shown kept the main thread
busy for seconds at a time (the window's views read what every pane writes). The engine answered every request
in 0 to 5 ms, and still two things went wrong: keys typed into a visible terminal reached the engine 1 to 33
seconds late (all of them at once, in the worst run, when the stream ended), and the app dropped its
connection (53 request timeouts and 8 connections in 3 minutes, and a modal "Connection interrupted").

The cause was in the transport, not in the views. The wire, the table of requests waiting for an answer, the
send queue and the reader all lived on the main actor. Each frame the reader took cost it several main-actor
turns (two reads, a parse and the apply), each behind everything else the busy main thread had queued. A
request's deadline was a main-actor task too, so when the main thread came free the expired deadline and the
unread answer ran in no useful order, and the deadline closed a healthy connection. A key was sent as a
request whose answer had to come back through the same turns before the next key could leave.

## Decision

- **The wire runs on no actor.** `Wire` takes bytes off the socket in blocks, frames them from a buffer and
  resumes its reader and writer directly from the connection's callbacks. `SendQueue` is a lock-based queue of its own: a unit is queued synchronously, in the order of the calls, and sent by a task of no actor.
- **An answer is matched where it is read.** `EngineReader` runs on no actor: it frames, parses a JSON frame
  and, for a reply, takes the request out of `PendingRequests` (a lock around a table) at once, which also
  cancels its deadline. A deadline therefore never fires for an answer the app already holds, however long
  the main actor takes to apply it. A request that the engine truly leaves unanswered still fails after
  `ClientPolicy.requestTimeoutMs`, and a connection that answered nothing for that long is closed.
- **A request behind others is not a silent engine.** The engine serves a connection's requests one at a
  time (each takes as long as its wait for the Core lock, tens of milliseconds with many agents streaming),
  so a burst of the client's own requests queues in the engine. When a deadline passes and the engine has
  answered other requests since this one was sent, the request waits another window, up to
  `ClientPolicy.capsRequestWindows` (2) windows in all, so an engine that goes silent is noticed in up to two
  request timeouts, and then fails alone with the connection left open.
  The Mac app's per-pane queue refreshes (`pane.queue.list`, about 15 a second with 21 hidden agents
  streaming) were the burst in the run that measured this.
- **The main actor applies, in order, in batches, and a caller goes before the frames behind its answer.** Everything the reader does not finish itself (events,
  terminal and attachment frames, and the replies whose caller reads state events changed) goes to
  `IncomingQueue` in the order it was read. `EngineClient` takes the whole backlog at once and applies it in
  order, giving the window a turn after each `ClientPolicy.applyBudgetMs`, so a backlog does not stop the
  window from drawing and the window's own work coalesces what a batch wrote. The replica rules (event
  cursor, stream gaps, snapshot parts, reconnect hydration) are unchanged: they run on the main actor over the
  same sequence. A request made from the main actor is registered, queued for
  sending and awaited in the caller's isolation (`PendingRequests.response`, `RequestChannel.response` and
  `SendQueue.send` take it), so requests made one after the other are queued in that order. The apply loop
  does not leave an answer until its caller is back on its actor (`Acknowledgement`: `response` fires it when
  the wait ends), so the caller reads the state that answer and everything before it left, before the frame
  behind the answer is applied (`pane.create`'s answer is applied and its caller selects the pane before the
  replay that follows is applied). This is an acknowledgement, not an assumption that the caller and the apply
  loop run at one priority. Only a caller on the main actor is waited for: it reads, as soon as it
  resumes, what the apply loop writes. A caller on another actor, or on none, cannot read main-actor
  state without a suspension, so the order means nothing to it, and its acknowledgement is fired when
  the request is registered; otherwise an actor that stays busy (a probe measured 2 s) would hold every
  event and frame behind its answer for as long. What is read and not applied when the connection ends, the answer being applied
  included, fails its request.
- **The backlog is bounded.** More than `ClientPolicy.capsIncomingQueueBytes` waiting means the main actor
  has lost the screen: the connection ends with `invalidStream`, every request whose answer was read but not
  applied fails, and the reconnect hydrates the replicas again. The engine never sees this client as slow
  while the queue has room, so `slow_consumer` does not close the connection of a busy window.
- **Terminal input has its own path.** `EngineClient.input` checks the pane on the main actor and queues the
  bytes in `TerminalInputQueue` with no suspension. A task of no actor sends them in pieces of
  `ClientPolicy.terminalInputChunkBytes`, in order, each after the engine said how much of the previous piece
  it took, and its answers are `immediate`: they resume the sender from the reader, not through the main
  actor. Connection loss is retried with the same idempotency key, as `mutation` does. A piece the
  terminal took none of (`acceptedBytes` of 0) is sent again as a new request, after the waits of
  `contracts/vectors/input-retry.json`, with what was typed later into that pane behind it (each pane has its own line, so another pane
  is never held back); after `ClientPolicy.terminalInputStallMs` the rest of that pane's input is
  dropped and the person is told.
- **The client does not queue a burst in front of its own keys.** At most `ClientPolicy.capsRequestsInFlight`
  requests wait for the engine at once (`RequestAdmission`); the others wait in the client, in the order they
  were made. A request's deadline starts when it leaves that line for the wire, not when it is made: one that
  waits for a place has not been given to the engine, so it is never timed out as the engine's fault (a
  deadline that passes while the engine answers others meanwhile is extended, below). The line is bounded by
  `ClientPolicy.capsRequestsQueued`: a request that would join a full line fails at once, unsent, with
  `ClientFailure.requestLineFull`, which a load nobody asked for logs and never shows (and a pane's read that
  it refuses is marked stale, to be read again when the pane is next seen). The requests of the session itself
  (`hello`, the snapshot, `events.subscribe` and the terminal stream subscribes, one at a time) go in the
  priority lane, so a full line cannot fail the connection. A burst of reads of
  one pane (the transcript or the queue after each event) is one read in flight and one waiting for it
  (`ReadFlights`), not one for each event: on VM1 with 24 streaming agents, 600 to 2000 queue reads a run
  stood in the line, 140 to 240 of their deadlines passed before the request was sent, and the line's wait,
  not the engine or the reply path, was the 24 s. Requests are queued for sending synchronously, in call order, so two requests
  made one after the other reach the engine in that order. When a place is freed the next waiters are started
  by one thread, one after the other: a start refused at once (the wire is closed) must not nest one level
  deeper for every request in a line of thousands. A request that finds a free place while that thread
  is running goes out behind the waiters it has, started by that thread, and a waiter that finished before
  the thread reached it does not go out. Terminal input, and a request the engine is given longer than the usual wait for (it can hold its place
  for a long time; the engine serves some methods concurrently), skip the line, so a key waits at most for the requests
  already sent, not for a burst of queue refreshes (in the run that measured this, keys reached the engine
  24 to 34 seconds late behind about 15 refreshes a second). Slots are given back when the answer is read,
  not when the main actor applies it.
- **Which answers wait for the main actor.** `ReplyDelivery.ordered` (the default) resumes the caller from the
  main actor after the events read before the answer, because callers read the state those events changed.
  `immediate` is for a request whose answer reads nothing the main actor holds.

## Consequences

- With the main thread busy, a key reaches the engine in the time of a local round trip, and a request is
  answered or fails on the engine's own account.
- The apply order is the read order, as before; only when it happens changed. A caller that awaits an
  `ordered` request still resumes after the events that preceded the answer.
- A main actor that stays behind for longer than the queue holds costs a reconnect, not a longer queue. The
  limit is in the contract (`x-clientPolicy`), measured in the bytes of the frames.
- The Windows and Linux client reads on a thread of its own and matches answers there, but its reader waits
  when the 1024 events it hands the interface are unread, so a stalled interface thread also stops the
  answers. It is not changed here.
