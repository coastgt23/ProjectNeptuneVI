//! The unified-memory contract of `docs/unified-memory.md` as executable models, with the
//! witnesses of `docs/unified-memory-tests.md` that tell a correct publication machine
//! from a broken one. Pure computation: no GPU, no Windows API, nothing of the title.
//!
//! - The guest model (`guest`): what the contract allows. One memory, every interleaving that
//!   respects the edges.
//! - [`machine`]: the design's publication machine over split CPU and GPU copies, with two
//!   store policies, two delivery triggers, and injectable bugs ([`Mutant`]), each named in
//!   the "Catches" column of the witness that must fail on it.
//! - [`witnesses`]: W1, W1b, W2 to W4, W6 to W9, W11 and W12.
//!
//! [`check`] explores every schedule of both models and returns a [`Verdict`]: trace inclusion
//! (each trace the machine produces is one the guest model allows) and progress (no schedule
//! of the machine deadlocks), checked separately.
//!
//! shortcut: an [`program::Cpu::Await`] records only the load that succeeds, so a machine that
//! shows a polled value and then takes it back is caught only by a later load.

mod explore;
mod guest;
pub mod machine;
pub mod program;
pub mod witnesses;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub use machine::{CORRECT, Config, Delivery, Mutant, Stores};
use program::{Loads, Program};

/// Past this many states a program is too big to search exhaustively.
const STATE_LIMIT: usize = 2_000_000;

/// Every trace a legal execution of `program` produces.
pub fn allowed(program: &Program) -> BTreeSet<Loads> {
    explore::explore(&guest::Guest { program }, STATE_LIMIT)
        .outcomes
        .into_keys()
        .collect()
}

pub struct Verdict {
    pub program: &'static str,
    pub config: Config,
    pub required: Loads,
    /// Every trace a legal execution produces.
    pub allowed: BTreeSet<Loads>,
    /// Traces the machine produced that no legal execution explains, each with the first
    /// schedule that produced it.
    pub unexplained: BTreeMap<Loads, Vec<String>>,
    /// The first schedule after which no step is left and a thread has not finished.
    pub deadlock: Option<Vec<String>>,
    /// The first step that broke one of the machine's own invariants, and its schedule.
    pub broken: Option<(&'static str, Vec<String>)>,
    /// The first schedule on which the machine logged a guest race.
    pub raced: Option<Vec<String>>,
    pub states: usize,
}

impl Verdict {
    /// The witness is well formed: its required result is the only legal one.
    pub fn witness_holds(&self) -> bool {
        self.allowed.len() == 1 && self.allowed.contains(&self.required)
    }

    pub fn passed(&self) -> bool {
        self.witness_holds()
            && self.unexplained.is_empty()
            && self.deadlock.is_none()
            && self.broken.is_none()
            && self.raced.is_none()
    }
}

pub fn check(program: &Program, config: Config) -> Verdict {
    let allowed = allowed(program);
    let found = explore::explore(&machine::Machine { program, config }, STATE_LIMIT);
    let unexplained = found
        .outcomes
        .into_iter()
        .filter(|(loads, _)| !allowed.contains(loads))
        .collect();
    Verdict {
        program: program.name,
        config,
        required: program.required.clone(),
        allowed,
        unexplained,
        deadlock: found.deadlock,
        broken: found.broken,
        raced: found.raced,
        states: found.states,
    }
}

fn schedule(f: &mut fmt::Formatter<'_>, steps: &[String]) -> fmt::Result {
    for step in steps {
        writeln!(f, "      {step}")?;
    }
    Ok(())
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let result = if self.passed() { "passed" } else { "FAILED" };
        writeln!(
            f,
            "{} on {}: {result} ({} states)",
            self.program, self.config, self.states
        )?;
        if !self.witness_holds() {
            writeln!(
                f,
                "  the guest model allows {:?}, not only the required {:?}",
                self.allowed, self.required
            )?;
        }
        for (loads, steps) in &self.unexplained {
            writeln!(f, "  unexplained trace {loads:?}, reached by:")?;
            schedule(f, steps)?;
        }
        if let Some(steps) = &self.deadlock {
            writeln!(f, "  deadlock after:")?;
            schedule(f, steps)?;
        }
        if let Some((why, steps)) = &self.broken {
            writeln!(f, "  broken invariant, {why}, at the last of:")?;
            schedule(f, steps)?;
        }
        if let Some(steps) = &self.raced {
            writeln!(f, "  a guest race was logged on:")?;
            schedule(f, steps)?;
        }
        Ok(())
    }
}
