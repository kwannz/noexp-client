//! 职责：验证生产 `RunPhase::is_terminal` / `RunEvent::seq` 契约，以及 `RunPhase` 终态不可逆性与单调连续 `seq` 测试/Kani 参考模型（`RunSequencerModel` / `RunConsumerModel`）。
//! 边界与依赖：仅在 `#[cfg(test)]` 与 `#[cfg(kani)]` 下作为 `kernel::events` 子模块编译（`0` 生产 LOC）；显式标注为协议参考模型，不向生产 crate 注入无调用方副本。
//! 核心不变量/约束：`RunPhase::is_terminal` 精确覆盖四个终态；生产者模型一旦终态关闭不再发出后续事件且 `seq` 按 `1..=N` 连续递增；消费者模型终态不可逆且拒绝乱序/断档/异构终态覆写。

#![allow(unexpected_cfgs)]

use crate::events::{RunDeltaPayload, RunEvent, RunPhasePayload};
use crate::types::RunPhase;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RunSequencerModel {
    next_seq: u64,
    phase: RunPhase,
    closed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProducerModelAction {
    EmitPhase(RunPhase),
    EmitStream,
    FinishCompleted,
    FinishCancelled,
    FinishFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EmittedModelEvent {
    Phase(u64, RunPhase, bool),
    Stream(u64),
    Done(u64),
    Error(u64, bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RunConsumerModel {
    last_seq: u64,
    phase: RunPhase,
    terminal: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConsumerModelOutcome {
    Applied,
    DuplicateOrStale,
    Gap(u64, u64),
    RejectedAfterTerminal,
}

impl RunSequencerModel {
    const fn new() -> Self {
        Self {
            next_seq: 1,
            phase: RunPhase::Idle,
            closed: false,
        }
    }

    fn step(
        &mut self,
        action: ProducerModelAction,
    ) -> (Option<EmittedModelEvent>, Option<EmittedModelEvent>) {
        if self.closed {
            return (None, None);
        }
        let s1 = self.next_seq;
        let s2 = s1.saturating_add(1);
        match action {
            ProducerModelAction::EmitPhase(target) => {
                if target.is_terminal() || self.phase == target {
                    return (None, None);
                }
                (self.next_seq, self.phase) = (s2, target);
                (Some(EmittedModelEvent::Phase(s1, target, false)), None)
            }
            ProducerModelAction::EmitStream => {
                self.next_seq = s2;
                (Some(EmittedModelEvent::Stream(s1)), None)
            }
            ProducerModelAction::FinishCompleted => {
                (self.next_seq, self.closed, self.phase) =
                    (s2.saturating_add(1), true, RunPhase::Completed);
                (
                    Some(EmittedModelEvent::Phase(s1, RunPhase::Completed, true)),
                    Some(EmittedModelEvent::Done(s2)),
                )
            }
            ProducerModelAction::FinishCancelled => {
                (self.next_seq, self.closed, self.phase) = (s2, true, RunPhase::Cancelled);
                (
                    Some(EmittedModelEvent::Phase(s1, RunPhase::Cancelled, true)),
                    None,
                )
            }
            ProducerModelAction::FinishFailed => {
                (self.next_seq, self.closed, self.phase) =
                    (s2.saturating_add(1), true, RunPhase::Failed);
                (
                    Some(EmittedModelEvent::Error(s1, true)),
                    Some(EmittedModelEvent::Phase(s2, RunPhase::Failed, true)),
                )
            }
        }
    }
}

impl RunConsumerModel {
    const fn new() -> Self {
        Self {
            last_seq: 0,
            phase: RunPhase::CompilingPrompt,
            terminal: false,
        }
    }

    fn apply(&mut self, ev: EmittedModelEvent) -> ConsumerModelOutcome {
        let (EmittedModelEvent::Phase(seq, _, _)
        | EmittedModelEvent::Stream(seq)
        | EmittedModelEvent::Done(seq)
        | EmittedModelEvent::Error(seq, _)) = ev;
        if seq <= self.last_seq {
            return ConsumerModelOutcome::DuplicateOrStale;
        }
        let expected = self.last_seq.saturating_add(1);
        if seq > expected {
            return ConsumerModelOutcome::Gap(expected, seq);
        }
        match ev {
            EmittedModelEvent::Phase(_, phase, terminal) => {
                let inc_term = terminal || phase.is_terminal();
                if self.terminal && (!inc_term || self.phase != phase) {
                    return ConsumerModelOutcome::RejectedAfterTerminal;
                }
                if !self.terminal {
                    (self.phase, self.terminal) = (phase, inc_term);
                }
            }
            EmittedModelEvent::Stream(_) if self.terminal => {
                return ConsumerModelOutcome::RejectedAfterTerminal;
            }
            EmittedModelEvent::Stream(_) => {}
            EmittedModelEvent::Done(_) => {
                if self.terminal && self.phase != RunPhase::Completed {
                    return ConsumerModelOutcome::RejectedAfterTerminal;
                }
                (self.phase, self.terminal) = (RunPhase::Completed, true);
            }
            EmittedModelEvent::Error(_, terminal) => {
                if self.terminal && (!terminal || self.phase != RunPhase::Failed) {
                    return ConsumerModelOutcome::RejectedAfterTerminal;
                }
                if terminal {
                    (self.phase, self.terminal) = (RunPhase::Failed, true);
                }
            }
        }
        self.last_seq = seq;
        ConsumerModelOutcome::Applied
    }
}

fn decode_phase(idx: u8) -> RunPhase {
    match idx % 10 {
        0 => RunPhase::Idle,
        1 => RunPhase::CompilingPrompt,
        2 => RunPhase::Streaming,
        3 => RunPhase::ExecutingTool,
        4 => RunPhase::AwaitingApproval,
        5 => RunPhase::SelfHealing,
        6 => RunPhase::Completed,
        7 => RunPhase::Cancelled,
        8 => RunPhase::Failed,
        _ => RunPhase::Interrupted,
    }
}

fn decode_producer_action(idx: u8) -> ProducerModelAction {
    match idx % 14 {
        0..=9 => ProducerModelAction::EmitPhase(decode_phase(idx)),
        10 => ProducerModelAction::EmitStream,
        11 => ProducerModelAction::FinishCompleted,
        12 => ProducerModelAction::FinishCancelled,
        _ => ProducerModelAction::FinishFailed,
    }
}

fn verify_producer_consumer_sequence(actions: [u8; 4]) {
    let mut prod = RunSequencerModel::new();
    let mut cons = RunConsumerModel::new();
    let mut prev_emitted_seq = 0u64;
    let mut locked_terminal_phase: Option<RunPhase> = None;

    let mut i = 0;
    while i < 4 {
        let cand_phase = decode_phase(actions[i]);
        assert_eq!(cand_phase.is_terminal(), (actions[i] % 10) >= 6);

        let was_closed = prod.closed;
        let phase_before = prod.phase;
        let (first, second) = prod.step(decode_producer_action(actions[i]));

        if was_closed {
            assert!(
                prod.closed && prod.phase == phase_before && first.is_none() && second.is_none()
            );
        }

        for maybe_ev in [first, second] {
            if let Some(ev) = maybe_ev {
                let (EmittedModelEvent::Phase(seq, _, _)
                | EmittedModelEvent::Stream(seq)
                | EmittedModelEvent::Done(seq)
                | EmittedModelEvent::Error(seq, _)) = ev;
                assert_eq!(seq, prev_emitted_seq + 1);
                prev_emitted_seq = seq;

                assert_eq!(cons.apply(ev), ConsumerModelOutcome::Applied);
                assert_eq!(cons.last_seq, seq);

                if let Some(locked) = locked_terminal_phase {
                    assert!(cons.terminal && cons.phase == locked);
                } else if cons.terminal {
                    assert!(cons.phase.is_terminal());
                    locked_terminal_phase = Some(cons.phase);
                }
            }
        }
        i += 1;
    }
}

fn verify_consumer_adversarial_event(
    init_phase_idx: u8,
    init_terminal: bool,
    last_seq: u64,
    ev_kind: u8,
    ev_phase_idx: u8,
    ev_flag: bool,
    ev_seq: u64,
) {
    let init_phase = if init_terminal {
        match init_phase_idx % 4 {
            0 => RunPhase::Completed,
            1 => RunPhase::Cancelled,
            2 => RunPhase::Failed,
            _ => RunPhase::Interrupted,
        }
    } else {
        decode_phase(init_phase_idx % 6)
    };
    assert_eq!(init_phase.is_terminal(), init_terminal);

    let mut cons = RunConsumerModel {
        last_seq,
        phase: init_phase,
        terminal: init_terminal,
    };
    let ev = match ev_kind % 4 {
        0 => EmittedModelEvent::Phase(ev_seq, decode_phase(ev_phase_idx), ev_flag),
        1 => EmittedModelEvent::Stream(ev_seq),
        2 => EmittedModelEvent::Done(ev_seq),
        _ => EmittedModelEvent::Error(ev_seq, ev_flag),
    };
    let outcome = cons.apply(ev);
    if ev_seq <= last_seq {
        assert_eq!(outcome, ConsumerModelOutcome::DuplicateOrStale);
        assert_eq!((cons.last_seq, cons.phase), (last_seq, init_phase));
    } else if ev_seq > last_seq.saturating_add(1) {
        assert_eq!(
            outcome,
            ConsumerModelOutcome::Gap(last_seq.saturating_add(1), ev_seq)
        );
        assert_eq!((cons.last_seq, cons.phase), (last_seq, init_phase));
    } else if init_terminal {
        assert!(cons.terminal && cons.phase == init_phase);
    }
}

#[cfg(kani)]
#[kani::proof]
#[kani::unwind(6)]
fn kani_proof_run_phase_monotonic_seq_and_terminal_lock() {
    verify_producer_consumer_sequence(kani::any());
}

#[cfg(kani)]
#[kani::proof]
fn kani_proof_run_consumer_adversarial_terminal_irreversibility() {
    let last_seq: u64 = kani::any();
    kani::assume(last_seq < u64::MAX - 2);
    verify_consumer_adversarial_event(
        kani::any(),
        kani::any(),
        last_seq,
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
    );
}

#[cfg(test)]
mod mirror_tests {
    use super::*;

    #[test]
    fn formal_mirror_run_phase_producer_4step_exhaustive() {
        for a0 in 0..14u8 {
            for a1 in 0..14u8 {
                for a2 in 0..14u8 {
                    for a3 in 0..14u8 {
                        verify_producer_consumer_sequence([a0, a1, a2, a3]);
                    }
                }
            }
        }
        let phase_ev = RunEvent::Phase(RunPhasePayload {
            run_id: "r1".into(),
            conversation_id: "c1".into(),
            message_id: "m1".into(),
            phase: RunPhase::Completed,
            detail: None,
            seq: Some(7),
            terminal: true,
        });
        assert_eq!(phase_ev.run_id(), Some("r1"));
        assert_eq!(phase_ev.seq(), Some(7));
        let delta_ev = RunEvent::Delta(RunDeltaPayload {
            run_id: "r1".into(),
            conversation_id: "c1".into(),
            message_id: "m1".into(),
            delta: "x".into(),
            seq: Some(8),
        });
        assert_eq!(delta_ev.seq(), Some(8));
    }

    #[test]
    fn formal_mirror_run_consumer_adversarial_exhaustive() {
        for init_phase_idx in 0..6u8 {
            for init_terminal in [false, true] {
                for last_seq in [0u64, 1, 5] {
                    for ev_kind in 0..4u8 {
                        for ev_phase_idx in 0..10u8 {
                            for ev_flag in [false, true] {
                                for ev_seq in [0u64, 1, 2, 5, 6, 7, 10] {
                                    verify_consumer_adversarial_event(
                                        init_phase_idx,
                                        init_terminal,
                                        last_seq,
                                        ev_kind,
                                        ev_phase_idx,
                                        ev_flag,
                                        ev_seq,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
