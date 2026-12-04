//! 职责：`RunPhase` 状态机终态不可逆性与单调连续序号（`seq`）纯同步有界核心。
//! 边界与依赖：归属 `crates/kernel`，仅依赖 `crate::types::RunPhase` 与 `crate::events::RunEvent`，无锁、无异步与无堆分配。
//! 核心不变量/约束：终态一旦确立（`closed == true` / `terminal == true`）绝不产生后续定序事件且终态不可覆写；`seq` 严格按 `1..=N` 连续递增。

#![allow(unexpected_cfgs)]

use crate::events::RunEvent;
use crate::types::RunPhase;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunSequencerCore {
    pub next_seq: u64,
    pub phase: RunPhase,
    pub closed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProducerAction {
    EmitPhase(RunPhase),
    EmitStream,
    FinishCompleted,
    FinishCancelled,
    FinishFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmittedCoreEvent {
    Phase(u64, RunPhase, bool),
    Stream(u64),
    Done(u64),
    Error(u64, bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunConsumerCore {
    pub last_seq: u64,
    pub phase: RunPhase,
    pub terminal: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsumerApplyOutcome {
    Applied,
    DuplicateOrStale,
    Gap(u64, u64),
    RejectedAfterTerminal,
}

pub const fn is_terminal_phase_core(phase: RunPhase) -> bool {
    matches!(
        phase,
        RunPhase::Completed | RunPhase::Cancelled | RunPhase::Failed | RunPhase::Interrupted
    )
}

pub(crate) fn is_terminal_run_event(event: &RunEvent) -> bool {
    match event {
        RunEvent::Phase(p) => p.terminal || is_terminal_phase_core(p.phase),
        RunEvent::Done(_) => true,
        RunEvent::Error(e) => e.terminal,
        _ => false,
    }
}

impl RunSequencerCore {
    pub const fn new() -> Self {
        Self {
            next_seq: 1,
            phase: RunPhase::Idle,
            closed: false,
        }
    }

    pub const fn step(
        &mut self,
        action: ProducerAction,
    ) -> (Option<EmittedCoreEvent>, Option<EmittedCoreEvent>) {
        if self.closed {
            return (None, None);
        }
        let s1 = self.next_seq;
        let s2 = s1.saturating_add(1);
        match action {
            ProducerAction::EmitPhase(target) => {
                if is_terminal_phase_core(target) || (self.phase as u8) == (target as u8) {
                    return (None, None);
                }
                (self.next_seq, self.phase) = (s2, target);
                (Some(EmittedCoreEvent::Phase(s1, target, false)), None)
            }
            ProducerAction::EmitStream => {
                self.next_seq = s2;
                (Some(EmittedCoreEvent::Stream(s1)), None)
            }
            ProducerAction::FinishCompleted => {
                (self.next_seq, self.closed, self.phase) =
                    (s2.saturating_add(1), true, RunPhase::Completed);
                (
                    Some(EmittedCoreEvent::Phase(s1, RunPhase::Completed, true)),
                    Some(EmittedCoreEvent::Done(s2)),
                )
            }
            ProducerAction::FinishCancelled => {
                (self.next_seq, self.closed, self.phase) = (s2, true, RunPhase::Cancelled);
                (
                    Some(EmittedCoreEvent::Phase(s1, RunPhase::Cancelled, true)),
                    None,
                )
            }
            ProducerAction::FinishFailed => {
                (self.next_seq, self.closed, self.phase) =
                    (s2.saturating_add(1), true, RunPhase::Failed);
                (
                    Some(EmittedCoreEvent::Error(s1, true)),
                    Some(EmittedCoreEvent::Phase(s2, RunPhase::Failed, true)),
                )
            }
        }
    }
}

impl RunConsumerCore {
    pub const fn new() -> Self {
        Self {
            last_seq: 0,
            phase: RunPhase::CompilingPrompt,
            terminal: false,
        }
    }

    pub const fn apply(&mut self, ev: EmittedCoreEvent) -> ConsumerApplyOutcome {
        let (EmittedCoreEvent::Phase(seq, _, _)
        | EmittedCoreEvent::Stream(seq)
        | EmittedCoreEvent::Done(seq)
        | EmittedCoreEvent::Error(seq, _)) = ev;
        if seq <= self.last_seq {
            return ConsumerApplyOutcome::DuplicateOrStale;
        }
        let expected = self.last_seq.saturating_add(1);
        if seq > expected {
            return ConsumerApplyOutcome::Gap(expected, seq);
        }
        match ev {
            EmittedCoreEvent::Phase(_, phase, terminal) => {
                let inc_term = terminal || is_terminal_phase_core(phase);
                if self.terminal && (!inc_term || (self.phase as u8) != (phase as u8)) {
                    return ConsumerApplyOutcome::RejectedAfterTerminal;
                }
                if !self.terminal {
                    (self.phase, self.terminal) = (phase, inc_term);
                }
            }
            EmittedCoreEvent::Stream(_) if self.terminal => {
                return ConsumerApplyOutcome::RejectedAfterTerminal;
            }
            EmittedCoreEvent::Stream(_) => {}
            EmittedCoreEvent::Done(_) => {
                if self.terminal && !matches!(self.phase, RunPhase::Completed) {
                    return ConsumerApplyOutcome::RejectedAfterTerminal;
                }
                (self.phase, self.terminal) = (RunPhase::Completed, true);
            }
            EmittedCoreEvent::Error(_, terminal) => {
                if self.terminal && (!terminal || !matches!(self.phase, RunPhase::Failed)) {
                    return ConsumerApplyOutcome::RejectedAfterTerminal;
                }
                if terminal {
                    (self.phase, self.terminal) = (RunPhase::Failed, true);
                }
            }
        }
        self.last_seq = seq;
        ConsumerApplyOutcome::Applied
    }
}

#[cfg(test)]
#[path = "run_phase_formal_tests.rs"]
mod formal_tests;

#[cfg(kani)]
#[path = "run_phase_formal_tests.rs"]
mod formal_kani;
