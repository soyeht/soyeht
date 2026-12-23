//! What a program that owns pseudoterminals may do to them on each system.

/// Whether the answer to a harness that asks whether its reports are read (ADR 0211) is written to
/// its terminal. Not on Windows: what an answer does to a console program there was not measured.
pub const ANSWERS_STATUS_QUESTIONS: bool = !cfg!(windows);
