//! 职责：`BeforeToolCallDecision` fail-closed 桥接门控纯核心的 Kani 形式化证明与穷举镜像测试。
//! 边界与依赖：仅在 `#[cfg(test)]` 与 `#[cfg(kani)]` 下作为 `kernel::pi` 子模块编译，无异步或 I/O 依赖。
//! 核心不变量/约束：超时、桥接异常、畸形载荷、篡改 MCP、未知操作/工具及 `Plan` 模式写工具恒返回 `allow == false`。

#![allow(unexpected_cfgs)]

use crate::pi::*;

fn decode_gate_signal(idx: u8, plan_mode: bool, mutating_tool: bool) -> ToolGateSignal {
    match idx % 10 {
        0 => ToolGateSignal::PolicyAllowed {
            plan_mode,
            mutating_tool,
        },
        1 => ToolGateSignal::PolicyDenied,
        2 => ToolGateSignal::MalformedPayload,
        3 => ToolGateSignal::BridgeTimeout,
        4 => ToolGateSignal::BridgeError,
        5 => ToolGateSignal::ApprovalCancelled,
        6 => ToolGateSignal::StepLimitExceeded,
        7 => ToolGateSignal::TamperedMcp,
        8 => ToolGateSignal::UnknownOp,
        _ => ToolGateSignal::UnknownTool,
    }
}

fn verify_before_tool_call_fail_closed(idx: u8, plan_mode: bool, mutating_tool: bool) {
    let signal = decode_gate_signal(idx, plan_mode, mutating_tool);
    let (allow, terminate) = evaluate_tool_gate_core(signal);

    let expected_allow = matches!(
        signal,
        ToolGateSignal::PolicyAllowed {
            plan_mode: pm,
            mutating_tool: mt,
        } if !(pm && mt)
    );
    assert_eq!(allow, expected_allow);
    if plan_mode && mutating_tool {
        assert!(!allow);
    }
    if !matches!(signal, ToolGateSignal::PolicyAllowed { .. }) {
        assert!(!allow);
    }
    assert_eq!(
        terminate,
        matches!(signal, ToolGateSignal::ApprovalCancelled)
    );
    assert!(!BeforeToolCallDecision::default().allow);
}

#[cfg(kani)]
#[kani::proof]
fn kani_proof_before_tool_call_fail_closed() {
    let idx: u8 = kani::any();
    let plan_mode: bool = kani::any();
    let mutating_tool: bool = kani::any();
    verify_before_tool_call_fail_closed(idx, plan_mode, mutating_tool);
}

#[cfg(test)]
mod mirror_tests {
    use super::*;

    #[test]
    fn formal_mirror_before_tool_call_fail_closed_exhaustive() {
        for idx in 0..10u8 {
            for plan_mode in [false, true] {
                for mutating_tool in [false, true] {
                    verify_before_tool_call_fail_closed(idx, plan_mode, mutating_tool);
                }
            }
        }
        for raw in ["{}", r#"{"reason":"timeout"}"#, r#"{"terminate":true}"#] {
            let dec: BeforeToolCallDecision = serde_json::from_str(raw).expect("deserialize");
            assert!(!dec.allow, "missing allow field must be fail-closed: {raw}");
        }
    }
}
