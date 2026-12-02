//! Run phase transitions and the terminal-tracking sink's sequence numbers (Card 1.2 / M4 / E0).

use std::sync::{Arc, Mutex};

use kernel::{EventSink, RunDeltaPayload, RunEvent, RunPhase, RunPhasePayload};

use crate::run::events::{transition_run_phase, TerminalTrackingSink};

#[test]
fn valid_non_terminal_transitions_succeed_and_reach_terminal() {
    let mut phase = RunPhase::Idle;
    for next in [
        RunPhase::CompilingPrompt,
        RunPhase::Streaming,
        RunPhase::ExecutingTool,
        RunPhase::AwaitingApproval,
        RunPhase::SelfHealing,
        RunPhase::Completed,
    ] {
        phase = transition_run_phase(phase, next, "run-ok", "conv-ok")
            .expect("valid transition must succeed");
        assert_eq!(phase, next);
    }
    assert!(phase.is_terminal());
}

#[test]
#[should_panic(expected = "RUN-050")]
fn transition_out_of_terminal_completed_panics_in_debug() {
    let returned = transition_run_phase(
        RunPhase::Completed,
        RunPhase::Streaming,
        "run-term",
        "conv-term",
    );
    panic!(
        "leaving a terminal phase returned (ok: {}) instead of panicking",
        returned.is_ok()
    );
}

#[test]
#[should_panic(expected = "RUN-050")]
fn transition_out_of_terminal_failed_panics_in_debug() {
    let returned = transition_run_phase(
        RunPhase::Failed,
        RunPhase::Cancelled,
        "run-term",
        "conv-term",
    );
    panic!(
        "leaving a terminal phase returned (ok: {}) instead of panicking",
        returned.is_ok()
    );
}

#[test]
fn terminal_tracking_sink_stamps_monotonic_seq_and_terminal_flag() {
    let captured = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
    let captured_clone = Arc::clone(&captured);
    let inner: Arc<dyn EventSink> = Arc::new(move |ev| {
        captured_clone.lock().expect("lock").push(ev);
    });
    let sink = TerminalTrackingSink::new(inner, "run-seq");
    sink.emit(RunEvent::Phase(RunPhasePayload {
        run_id: "run-seq".to_string(),
        conversation_id: "conv-1".to_string(),
        message_id: "msg-1".to_string(),
        phase: RunPhase::CompilingPrompt,
        detail: None,
        seq: None,
        terminal: false,
    }));
    sink.emit(RunEvent::Delta(RunDeltaPayload {
        run_id: "run-seq".to_string(),
        conversation_id: "conv-1".to_string(),
        message_id: "msg-1".to_string(),
        delta: "hello".to_string(),
        seq: None,
    }));
    sink.emit(RunEvent::Phase(RunPhasePayload {
        run_id: "run-seq".to_string(),
        conversation_id: "conv-1".to_string(),
        message_id: "msg-1".to_string(),
        phase: RunPhase::Completed,
        detail: None,
        seq: None,
        terminal: false,
    }));

    let emitted = captured.lock().expect("lock");
    let seqs: Vec<Option<u64>> = emitted.iter().map(RunEvent::seq).collect();
    assert_eq!(seqs, vec![Some(1), Some(2), Some(3)]);
    match &emitted[2] {
        RunEvent::Phase(p) => {
            assert!(p.terminal, "terminal phase payload must set terminal=true");
        }
        other => panic!("expected terminal phase event, got {other:?}"),
    }
    assert!(sink.terminal_phase_emitted());
}
