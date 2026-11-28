//! Exhaustive search of every schedule a model allows, with the first schedule that reaches
//! each result kept as its counterexample.

use std::collections::{BTreeMap, HashSet};
use std::hash::Hash;

use crate::program::Loads;

pub(crate) enum Next<S> {
    State(S),
    /// The step would break one of the machine's own invariants; the text names it.
    Broken(&'static str),
}

pub(crate) trait Model {
    type State: Clone + Eq + Hash;
    fn initial(&self) -> Self::State;
    /// Every state one step away, each with a label for counterexamples.
    fn successors(&self, state: &Self::State, out: &mut Vec<(String, Next<Self::State>)>);
    /// The trace, once every CPU thread has finished.
    fn finished(&self, state: &Self::State) -> Option<Loads>;
    /// Guest races the model logged on the way to this state.
    fn races(&self, _state: &Self::State) -> u8 {
        0
    }
}

pub(crate) struct Exploration {
    /// Each trace reached, with the first schedule that reached it.
    pub outcomes: BTreeMap<Loads, Vec<String>>,
    /// The first schedule that ends with unfinished threads and no step left.
    pub deadlock: Option<Vec<String>>,
    pub broken: Option<(&'static str, Vec<String>)>,
    /// The first schedule that finished after logging a guest race.
    pub raced: Option<Vec<String>>,
    pub states: usize,
}

/// Explores every schedule of `model`. Panics past `limit` states: a witness that large is
/// no longer small enough to search exhaustively.
pub(crate) fn explore<M: Model>(model: &M, limit: usize) -> Exploration {
    let mut found = Exploration {
        outcomes: BTreeMap::new(),
        deadlock: None,
        broken: None,
        raced: None,
        states: 0,
    };
    let mut seen = HashSet::new();
    let initial = model.initial();
    seen.insert(initial.clone());
    // Depth-first with an explicit stack: each frame holds a state's unexplored successors.
    let mut path: Vec<String> = Vec::new();
    let mut stack: Vec<std::vec::IntoIter<(String, Next<M::State>)>> = Vec::new();
    let visit = |state: &M::State,
                 path: &[String],
                 found: &mut Exploration|
     -> Option<Vec<(String, Next<M::State>)>> {
        found.states += 1;
        assert!(
            found.states <= limit,
            "more than {limit} states: the program is too big to search exhaustively"
        );
        if let Some(loads) = model.finished(state) {
            if model.races(state) > 0 && found.raced.is_none() {
                found.raced = Some(path.to_vec());
            }
            found.outcomes.entry(loads).or_insert_with(|| path.to_vec());
            return None;
        }
        let mut next = Vec::new();
        model.successors(state, &mut next);
        if next.is_empty() && found.deadlock.is_none() {
            found.deadlock = Some(path.to_vec());
        }
        Some(next)
    };
    if let Some(next) = visit(&initial, &path, &mut found) {
        stack.push(next.into_iter());
    }
    while let Some(frame) = stack.last_mut() {
        let Some((label, next)) = frame.next() else {
            stack.pop();
            path.pop();
            continue;
        };
        match next {
            Next::Broken(why) => {
                if found.broken.is_none() {
                    let mut at = path.clone();
                    at.push(label);
                    found.broken = Some((why, at));
                }
            }
            Next::State(state) => {
                if !seen.insert(state.clone()) {
                    continue;
                }
                path.push(label);
                match visit(&state, &path, &mut found) {
                    Some(next) => stack.push(next.into_iter()),
                    None => {
                        path.pop();
                    }
                }
            }
        }
    }
    found
}
