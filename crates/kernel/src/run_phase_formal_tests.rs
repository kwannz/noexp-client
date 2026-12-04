//! 职责：`RunPhase` 状态机终态不可逆性与单调连续 `seq` 纯核心的 Kani 形式化证明与穷举序列镜像测试。
//! 边界与依赖：仅在 `#[cfg(test)]` 与 `#[cfg(kani)]` 下作为 `kernel::run_phase_core` 子模块编译，零堆分配与零异步依赖。
//! 核心不变量/约束：生产者一旦终态关闭不再产生任何事件；消费者终态 `RunPhase` 不可逆且拒绝乱序/空洞/终态后异构覆写。

#![allow(unexpected_cfgs)]

use crate::run_phase_core::*;
use crate::types::RunPhase;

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

fn decode_producer_action(idx: u8) -> ProducerAction {
    match idx % 14 {
        0..=9 => ProducerAction::EmitPhase(decode_phase(idx)),
        10 => ProducerAction::EmitStream,
        11 => ProducerAction::FinishCompleted,
        12 => ProducerAction::FinishCancelled,
        _ => ProducerAction::FinishFailed,
    }
}

fn verify_producer_consumer_sequence(actions: [u8; 4]) {
    let mut prod = RunSequencerCore::new();
    let mut cons = RunConsumerCore::new();
    let mut prev_emitted_seq = 0u64;
    let mut locked_terminal_phase: Option<RunPhase> = None;

    let mut i = 0;
    while i < 4 {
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
                let (EmittedCoreEvent::Phase(seq, _, _)
                | EmittedCoreEvent::Stream(seq)
                | EmittedCoreEvent::Done(seq)
                | EmittedCoreEvent::Error(seq, _)) = ev;
                assert_eq!(seq, prev_emitted_seq + 1);
                prev_emitted_seq = seq;

                assert_eq!(cons.apply(ev), ConsumerApplyOutcome::Applied);
                assert_eq!(cons.last_seq, seq);

                if let Some(locked) = locked_terminal_phase {
                    assert!(cons.terminal && cons.phase == locked);
                } else if cons.terminal {
                    assert!(is_terminal_phase_core(cons.phase));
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
    let mut cons = RunConsumerCore {
        last_seq,
        phase: init_phase,
        terminal: init_terminal,
    };
    let ev = match ev_kind % 4 {
        0 => EmittedCoreEvent::Phase(ev_seq, decode_phase(ev_phase_idx), ev_flag),
        1 => EmittedCoreEvent::Stream(ev_seq),
        2 => EmittedCoreEvent::Done(ev_seq),
        _ => EmittedCoreEvent::Error(ev_seq, ev_flag),
    };
    let outcome = cons.apply(ev);
    if ev_seq <= last_seq {
        assert_eq!(outcome, ConsumerApplyOutcome::DuplicateOrStale);
        assert_eq!((cons.last_seq, cons.phase), (last_seq, init_phase));
    } else if ev_seq > last_seq.saturating_add(1) {
        assert_eq!(
            outcome,
            ConsumerApplyOutcome::Gap(last_seq.saturating_add(1), ev_seq)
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
