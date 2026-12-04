//! 职责：`ModePolicy` 三态权限表纯同步核心的 Kani 形式化证明与全状态笛卡尔积穷举测试。
//! 边界与依赖：仅在 `#[cfg(test)]` 与 `#[cfg(kani)]` 下作为 `core::guard::mode_policy` 子模块编译，零外部 I/O。
//! 核心不变量/约束：`Plan` 模式下任何写路径、变异子系统或非只读命令恒拒绝（零写入放行）；高危基线任何模式绝不静默 `Allow`；`Yolo` 工作区外写删严格拦截。

#![allow(unexpected_cfgs)]

use crate::guard::mode_policy::*;
use kernel::PermissionMode;

fn decode_mode(idx: u8) -> PermissionMode {
    match idx % 3 {
        0 => PermissionMode::Plan,
        1 => PermissionMode::Collaborate,
        _ => PermissionMode::Yolo,
    }
}

fn decode_capability(idx: u8) -> ModeCapability {
    match idx % 3 {
        0 => ModeCapability::FileWrite,
        1 => ModeCapability::GitCommit,
        _ => ModeCapability::ComputerInput,
    }
}

fn decode_input(kind: u8, flag_a: bool, flag_b: bool) -> PureM5Input {
    match kind % 14 {
        0 => PureM5Input::ReadWorkspace {
            allowed: flag_a,
            err_code: if flag_b { "GRD-030" } else { "GRD-031" },
        },
        1 => PureM5Input::WriteWorkspace(PureWritePathState::InWorkspace),
        2 => PureM5Input::WriteWorkspace(PureWritePathState::OutsideWorkspace),
        3 => PureM5Input::WriteWorkspace(PureWritePathState::SensitiveBaseline),
        4 => PureM5Input::WriteWorkspace(PureWritePathState::OtherDenied("GRD-034")),
        5 => PureM5Input::ExecCommand(PureExecClass::Empty),
        6 => PureM5Input::ExecCommand(PureExecClass::DeniedPrefix),
        7 => PureM5Input::ExecCommand(PureExecClass::FixedBaseline {
            outside_delete: flag_a,
        }),
        8 => PureM5Input::ExecCommand(PureExecClass::ReadOnlyInspection),
        9 => PureM5Input::ExecCommand(PureExecClass::OutsideWorkspace),
        10 => PureM5Input::ExecCommand(PureExecClass::InlineArbitraryCode),
        11 => PureM5Input::ExecCommand(PureExecClass::GeneralMutating {
            prefix_allowed: flag_a,
        }),
        12 => PureM5Input::Subsystem(if flag_a {
            SubsystemAction::BrowserMutating
        } else {
            SubsystemAction::BrowserReadOnly
        }),
        _ => PureM5Input::Subsystem(if flag_a {
            SubsystemAction::SshMutating
        } else {
            SubsystemAction::SshReadOnly
        }),
    }
}

fn verify_mode_policy_invariants(
    mode_idx: u8,
    cap_idx: u8,
    granted: bool,
    kind: u8,
    flag_a: bool,
    flag_b: bool,
) {
    let mode = decode_mode(mode_idx);
    let cap = decode_capability(cap_idx);
    let input = decode_input(kind, flag_a, flag_b);
    let out = classify_mode_policy_core(mode, granted, input);

    if mode == PermissionMode::Plan {
        assert!(!mode_allows(mode, cap) && require_mode_capability(mode, cap).is_err());
    } else {
        assert!(mode_allows(mode, cap) && require_mode_capability(mode, cap).is_ok());
    }

    if mode == PermissionMode::Plan {
        match input {
            PureM5Input::WriteWorkspace(_) => assert!(matches!(out, PureVerdictKind::Deny(..))),
            PureM5Input::Subsystem(
                SubsystemAction::BrowserMutating | SubsystemAction::SshMutating,
            ) => assert!(matches!(out, PureVerdictKind::Deny("PRM-013", _, _))),
            PureM5Input::ExecCommand(exec) if exec != PureExecClass::ReadOnlyInspection => {
                assert!(matches!(out, PureVerdictKind::Deny(..)));
            }
            _ => {}
        }
    }

    if matches!(
        input,
        PureM5Input::ExecCommand(PureExecClass::Empty | PureExecClass::DeniedPrefix)
            | PureM5Input::ExecCommand(PureExecClass::FixedBaseline { .. })
    ) {
        assert_ne!(out, PureVerdictKind::Allow);
    }

    if mode == PermissionMode::Yolo
        && matches!(
            input,
            PureM5Input::WriteWorkspace(PureWritePathState::OutsideWorkspace)
                | PureM5Input::ExecCommand(PureExecClass::OutsideWorkspace)
                | PureM5Input::ExecCommand(PureExecClass::FixedBaseline {
                    outside_delete: true
                })
        )
    {
        assert!(matches!(
            out,
            PureVerdictKind::Deny("GRD-030", _, RULE_YOLO_OUTSIDE_WORKSPACE_DENY)
        ));
    }
}

#[cfg(kani)]
#[kani::proof]
fn kani_proof_mode_policy_plan_zero_writes_and_yolo_containment() {
    verify_mode_policy_invariants(
        kani::any(),
        kani::any(),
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
    fn formal_mirror_mode_policy_full_cartesian_exhaustive() {
        for mode_idx in 0..3u8 {
            for cap_idx in 0..3u8 {
                for granted in [false, true] {
                    for kind in 0..14u8 {
                        for flag_a in [false, true] {
                            for flag_b in [false, true] {
                                verify_mode_policy_invariants(
                                    mode_idx, cap_idx, granted, kind, flag_a, flag_b,
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
