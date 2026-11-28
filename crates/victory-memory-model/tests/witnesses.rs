//! Each witness has exactly its required result under the guest model, every correct machine
//! passes every witness, and each injected bug fails the witness that names it, the way that
//! witness's "Catches" column says.

use victory_memory_model::machine::{CORRECT, Config, Mutant};
use victory_memory_model::program::{Loads, Program};
use victory_memory_model::{Verdict, allowed, check, witnesses};

const OWNERSHIP: [Config; 2] = [CORRECT[0], CORRECT[1]];
const MERGE: [Config; 2] = [CORRECT[2], CORRECT[3]];
const ON_DEMAND: [Config; 2] = [CORRECT[0], CORRECT[2]];
const EAGER: [Config; 2] = [CORRECT[1], CORRECT[3]];

#[test]
fn every_witness_allows_only_its_required_result() {
    for w in witnesses::all() {
        let allowed = allowed(&w);
        assert_eq!(
            allowed.len(),
            1,
            "{}: the guest model allows {allowed:?}",
            w.name
        );
        assert!(
            allowed.contains(&w.required),
            "{}: the guest model allows {allowed:?}",
            w.name
        );
    }
}

#[test]
fn every_correct_machine_passes_every_witness() {
    let failed: Vec<String> = witnesses::all()
        .iter()
        .flat_map(|w| CORRECT.map(|c| check(w, c)))
        .filter(|v| !v.passed())
        .map(|v| v.to_string())
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Runs `witness` on each machine with `mutant` injected and returns the verdicts, each of
/// which must have failed.
fn failing(witness: fn() -> Program, configs: &[Config], mutant: Mutant) -> Vec<Verdict> {
    let w = witness();
    configs
        .iter()
        .map(|c| {
            let v = check(&w, c.with(mutant));
            assert!(v.witness_holds(), "{v}");
            assert!(!v.passed(), "{} did not catch {mutant:?}: {v}", w.name);
            v
        })
        .collect()
}

fn some_trace(v: &Verdict, wrong: impl Fn(&Loads) -> bool) -> bool {
    v.unexplained.keys().any(wrong)
}

#[test]
fn w3_catches_upload_only_at_submission_with_y_zero() {
    for v in failing(witnesses::w3, &MERGE, Mutant::UploadOnlyAtSubmission) {
        assert!(some_trace(&v, |l| l[0][1] == 0), "{v}");
    }
}

/// Under ownership the CPU's unpublished store is still marked when the GPU's result comes
/// back, so rule 6 refuses the whole-unit delivery before a wrong value reaches a load.
#[test]
fn w3_catches_upload_only_at_submission_under_ownership_at_the_delivery() {
    for v in failing(witnesses::w3, &OWNERSHIP, Mutant::UploadOnlyAtSubmission) {
        assert!(
            v.broken
                .as_ref()
                .is_some_and(|(why, _)| why.starts_with("rule 6")),
            "{v}"
        );
    }
}

#[test]
fn w3_catches_a_merge_against_a_stale_ancestor_with_x_one() {
    for v in failing(witnesses::w3, &MERGE, Mutant::StaleAncestor) {
        assert!(some_trace(&v, |l| l[0][0] == 1), "{v}");
    }
}

#[test]
fn w2_catches_a_store_fault_that_waits_on_gated_work_as_a_deadlock() {
    for v in failing(witnesses::w2, &OWNERSHIP, Mutant::FaultWaitsOnGated) {
        assert!(v.deadlock.is_some(), "{v}");
    }
}

#[test]
fn w1_passes_by_serialising_where_w2_shows_the_wait_must_skip_gated_work() {
    for c in OWNERSHIP {
        let v = check(&witnesses::w1(), c.with(Mutant::FaultWaitsOnGated));
        assert!(v.passed(), "{v}");
    }
}

#[test]
fn w1_catches_a_whole_range_readback_restoring_word_four() {
    for v in failing(witnesses::w1, &MERGE, Mutant::WholeUnitDelivery) {
        assert!(some_trace(&v, |l| l[0][4] == 0), "{v}");
    }
}

#[test]
fn w4_catches_delivery_only_at_observed_completion_as_a_deadlock() {
    for v in failing(witnesses::w4, &CORRECT, Mutant::DeliveryOnlyAtObservation) {
        assert!(v.deadlock.is_some(), "{v}");
    }
}

#[test]
fn w4_catches_a_copy_taken_while_the_command_stores_as_a_flag_without_its_payload() {
    for v in failing(witnesses::w4, &ON_DEMAND, Mutant::CopyWhileStoring) {
        assert!(some_trace(&v, |l| l[0] == [1, 0]), "{v}");
    }
}

#[test]
fn w6_catches_tracking_by_address() {
    for v in failing(witnesses::w6, &CORRECT, Mutant::TrackByAddress) {
        assert!(!v.unexplained.is_empty(), "{v}");
    }
}

#[test]
fn w7_catches_an_unreported_host_write() {
    for v in failing(witnesses::w7, &CORRECT, Mutant::UnreportedHostWrite) {
        assert!(!v.unexplained.is_empty(), "{v}");
    }
}

#[test]
fn w8_catches_a_stale_mapping_generation() {
    for v in failing(witnesses::w8, &CORRECT, Mutant::StaleGeneration) {
        assert!(some_trace(&v, |l| l[0][1] != 2), "{v}");
    }
}

#[test]
fn w9_catches_one_version_for_all_queues() {
    for v in failing(witnesses::w9, &CORRECT, Mutant::OneVersionForAllQueues) {
        assert!(some_trace(&v, |l| l[0][1] == 0), "{v}");
    }
}

#[test]
fn w11_catches_an_ancestor_held_while_an_earlier_writer_is_in_flight() {
    for v in failing(witnesses::w11, &MERGE, Mutant::AncestorHeldWhileInFlight) {
        assert!(some_trace(&v, |l| l[0][0] == 1), "{v}");
    }
}

#[test]
fn w12_catches_a_fetch_torn_by_a_later_flight_with_x_from_in_between() {
    for v in failing(witnesses::w12, &EAGER, Mutant::FetchTornByLaterFlight) {
        assert!(some_trace(&v, |l| l[0] == [0]), "{v}");
    }
}
