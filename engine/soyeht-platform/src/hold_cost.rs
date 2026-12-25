//! What a hold of a lock spent its time on.
//!
//! A slow hold of the engine's Core lock is only useful in the log when it says why. The guard of
//! the lock calls [`start`] when it takes the lock and [`finish`] when it lets go; in between, the
//! code that waits for something (a SQLite statement, a segment file, the editor's file port)
//! reports how long with [`timed`] or, for statements, [`statement_started`] and
//! [`statement_ended`]. The costs live in the thread that holds the lock, so a hold is never charged
//! for work another thread does, and work on a thread that holds no lock is not timed at all.

use std::{
    borrow::Cow,
    cell::RefCell,
    time::{Duration, Instant},
};

/// What a charged stretch of time was spent on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cost {
    /// A SQLite statement other than a `COMMIT`: its lifetime from the first step to the reset,
    /// so it includes the Rust code that runs between its steps (a row callback) as well as the
    /// engine's own work. What runs between them and is charged itself (a nested query, a read of a
    /// segment file) is not in it, so no moment is charged twice. A write outside an explicit transaction commits inside its own `INSERT`, and
    /// that wait is charged here and not to [`Cost::Commit`]; so is a `BEGIN IMMEDIATE` that waits
    /// for another writer.
    Sql,
    /// A SQLite `COMMIT` statement, the write of an explicit transaction that waits for the disk.
    /// It is the whole of the disk wait only for transactions; see [`Cost::Sql`].
    Commit,
    /// The checkpoint that SQLite runs inside a commit once the log is long. SQLite has ended the
    /// statement by then, so it is in neither [`Cost::Commit`] nor [`Cost::Sql`].
    Checkpoint,
    /// A read or an append of a terminal's segment file.
    Segment,
    /// A call of the editor's file port.
    File,
}

/// The time a hold spent on each [`Cost`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Costs {
    pub sql: Duration,
    pub commit: Duration,
    pub checkpoint: Duration,
    pub segment: Duration,
    pub file: Duration,
    /// How many commits were made ([`commit_made`]).
    pub commits: u64,
    /// The longest [`step`] of the hold and its name, if it had one. Its time holds what the other
    /// costs say of it, and what none of them sees.
    pub longest_step: Option<(Cow<'static, str>, Duration)>,
}

impl Costs {
    fn add(&mut self, cost: Cost, took: Duration) {
        let total = match cost {
            Cost::Sql => &mut self.sql,
            Cost::Commit => &mut self.commit,
            Cost::Checkpoint => &mut self.checkpoint,
            Cost::Segment => &mut self.segment,
            Cost::File => &mut self.file,
        };
        *total = total.saturating_add(took);
    }
}

/// The most statements that may be open at once in one hold. A statement that is started and never
/// finishes (a connection that is closed under it) cannot grow the stack past this.
const OPEN_STATEMENTS: usize = 64;

struct Statement {
    started: Instant,
    cost: Cost,
    /// The time of what ran between its steps and was charged itself.
    inside: Duration,
}

#[derive(Default)]
struct Account {
    costs: Costs,
    /// Statements started and not yet finished, newest last: they nest, as an iteration that runs
    /// another query inside its loop.
    statements: Vec<Statement>,
    /// Depth of [`timed`] calls in progress, so a call inside another is charged once.
    timing: u32,
}

impl Account {
    /// Charges `own` of the `took` that something lasted. Inside a [`timed`] call nothing is charged:
    /// the call has all of its time.
    fn charge(&mut self, cost: Cost, took: Duration, own: Duration) {
        if self.timing > 0 {
            return;
        }
        self.costs.add(cost, own);
        if let Some(outer) = self.statements.last_mut() {
            outer.inside = outer.inside.saturating_add(took);
        }
    }
}

thread_local! {
    static ACCOUNT: RefCell<Option<Account>> = const { RefCell::new(None) };
}

/// Starts charging this thread's time. Call it when the lock is taken.
pub fn start() {
    ACCOUNT.with(|account| *account.borrow_mut() = Some(Account::default()));
}

/// Stops charging and returns what was charged since [`start`].
pub fn finish() -> Costs {
    ACCOUNT.with(|account| {
        account
            .borrow_mut()
            .take()
            .map(|a| a.costs)
            .unwrap_or_default()
    })
}

/// Whether this thread holds a lock that is being measured. Work that waits for as long as a disk
/// takes asks this and refuses to run there.
pub fn is_holding() -> bool {
    ACCOUNT.with(|account| account.borrow().is_some())
}

fn with_account(change: impl FnOnce(&mut Account)) {
    ACCOUNT.with(|account| {
        if let Some(account) = account.borrow_mut().as_mut() {
            change(account);
        }
    });
}

/// Runs `work` and charges its time to `cost`, when this thread holds a lock that is being
/// measured. A call inside another `timed` call is not charged again.
pub fn timed<T>(cost: Cost, work: impl FnOnce() -> T) -> T {
    if !is_holding() {
        return work();
    }
    with_account(|account| account.timing += 1);
    let started = Instant::now();
    let value = work();
    let took = started.elapsed();
    with_account(|account| {
        account.timing = account.timing.saturating_sub(1);
        account.charge(cost, took, took);
    });
    value
}

/// Runs `work`, one named part of a hold that does many things, and remembers the longest.
pub fn step<T>(name: &'static str, work: impl FnOnce() -> T) -> T {
    step_named(|| Cow::Borrowed(name), work)
}

/// [`step`] with a name that has to be made: it is asked for only when the step is the longest.
pub fn step_named<T>(name: impl FnOnce() -> Cow<'static, str>, work: impl FnOnce() -> T) -> T {
    if !is_holding() {
        return work();
    }
    let started = Instant::now();
    let value = work();
    let took = started.elapsed();
    with_account(|account| {
        let longest = &mut account.costs.longest_step;
        if longest.as_ref().is_none_or(|(_, before)| took > *before) {
            *longest = Some((name(), took));
        }
    });
    value
}

/// A SQLite statement began to run; `commit` says whether it is a `COMMIT`.
pub fn statement_started(commit: bool) {
    let cost = if commit { Cost::Commit } else { Cost::Sql };
    with_account(|account| {
        if account.statements.len() < OPEN_STATEMENTS {
            account.statements.push(Statement {
                started: Instant::now(),
                cost,
                inside: Duration::ZERO,
            });
        }
    });
}

/// The statement that began last has finished.
pub fn statement_ended() {
    with_account(|account| {
        if let Some(ended) = account.statements.pop() {
            let took = ended.started.elapsed();
            account.charge(ended.cost, took, took.saturating_sub(ended.inside));
        }
    });
}

/// The store made a commit, a write outside a transaction included.
pub fn commit_made() {
    with_account(|account| account.costs.commits += 1);
}

/// The commits made since [`start`], 0 on a thread that holds no lock.
pub fn commits() -> u64 {
    ACCOUNT.with(|account| account.borrow().as_ref().map_or(0, |a| a.costs.commits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    const PAUSE: Duration = Duration::from_millis(20);

    #[test]
    fn what_runs_inside_a_statement_is_charged_once() {
        let whole = Instant::now();
        start();
        statement_started(false);
        thread::sleep(PAUSE);
        statement_started(true);
        thread::sleep(PAUSE);
        statement_ended();
        timed(Cost::Segment, || {
            statement_started(false);
            thread::sleep(PAUSE);
            statement_ended();
        });
        statement_ended();
        let costs = finish();
        for part in [costs.sql, costs.commit, costs.segment] {
            assert!(part >= PAUSE, "{costs:?}");
        }
        let charged = costs.sql + costs.commit + costs.segment;
        assert!(charged <= whole.elapsed(), "{costs:?}");
    }

    #[test]
    fn time_is_charged_to_its_cost_while_a_hold_is_measured() {
        start();
        timed(Cost::File, || thread::sleep(PAUSE));
        let costs = finish();
        assert!(costs.file >= PAUSE, "{costs:?}");
        assert_eq!(
            (costs.sql, costs.commit, costs.segment),
            (Duration::ZERO, Duration::ZERO, Duration::ZERO)
        );

        start();
        statement_started(false);
        thread::sleep(PAUSE);
        statement_ended();
        let costs = finish();
        assert!(costs.sql >= PAUSE, "{costs:?}");
        assert_eq!((costs.commit, costs.file), (Duration::ZERO, Duration::ZERO));

        start();
        statement_started(true);
        thread::sleep(PAUSE);
        statement_ended();
        timed(Cost::Segment, || thread::sleep(PAUSE));
        let costs = finish();
        assert!(costs.commit >= PAUSE, "{costs:?}");
        assert!(costs.segment >= PAUSE, "{costs:?}");
        assert_eq!(costs.sql, Duration::ZERO);
    }

    #[test]
    fn a_call_inside_another_is_charged_once_to_the_outer_cost() {
        start();
        timed(Cost::File, || {
            timed(Cost::Segment, || thread::sleep(PAUSE));
        });
        let costs = finish();
        assert!(costs.file >= PAUSE, "{costs:?}");
        assert_eq!(costs.segment, Duration::ZERO, "{costs:?}");
    }

    #[test]
    fn nothing_is_charged_when_no_hold_is_measured_and_a_hold_starts_clean() {
        timed(Cost::File, || thread::sleep(PAUSE));
        statement_started(false);
        statement_ended();
        start();
        assert_eq!(finish(), Costs::default());
        assert_eq!(finish(), Costs::default());
    }

    #[test]
    fn a_statement_that_never_ends_does_not_grow_the_stack() {
        start();
        for _ in 0..(OPEN_STATEMENTS * 3) {
            statement_started(false);
        }
        let open = ACCOUNT.with(|account| account.borrow().as_ref().map(|a| a.statements.len()));
        assert_eq!(open, Some(OPEN_STATEMENTS));
        finish();
    }

    #[test]
    fn a_hold_names_its_longest_step() {
        assert_eq!(step("unmeasured", || 7), 7);
        start();
        step("short", || ());
        step_named(|| "long".into(), || thread::sleep(PAUSE));
        step_named(|| panic!("the name of a short step is not made"), || ());
        let (name, took) = finish().longest_step.unwrap();
        assert_eq!(name, "long");
        assert!(took >= PAUSE, "{took:?}");
        start();
        assert_eq!(finish().longest_step, None);
    }
}
