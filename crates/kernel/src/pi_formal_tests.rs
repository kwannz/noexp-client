//! 职责：验证 `kernel::pi` 生产类型（`BeforeToolCallDecision`、`PiBridgeOp::parse_editor_title`、`PiBuiltinTool`）与测试专用桥接门控参考模型（`BridgeFailClosedModel`）的 fail-closed 属性。
//! 边界与依赖：仅在 `#[cfg(test)]` 与 `#[cfg(kani)]` 下作为 `kernel::pi` 子模块编译（`0` 生产 LOC）；`BridgeFailClosedModel` 显式作为测试/Kani 参考模型，不混入生产代码。
//! 核心不变量/约束：生产默认/拒绝构造器与缺省反序列化恒满足 `allow == false`；未知桥接操作与未知内置工具解析恒失败；测试模型中异常/超时/取消及 `Plan` 写工具恒拒绝。

#![allow(unexpected_cfgs)]

use std::str::FromStr;

use crate::pi::*;

/// Test/Kani-only reference model of the stdio bridge gate (`drivers::pi::transport` + `app::pi::bridge`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BridgeFailClosedModel {
    PolicyAllowed {
        plan_mode: bool,
        mutating_tool: bool,
    },
    PolicyDenied,
    MalformedPayload,
    BridgeTimeout,
    BridgeError,
    ApprovalCancelled,
    UnknownOp,
    UnknownTool,
}

fn evaluate_bridge_gate_model(signal: BridgeFailClosedModel) -> BeforeToolCallDecision {
    match signal {
        BridgeFailClosedModel::PolicyAllowed {
            plan_mode,
            mutating_tool,
        } if !(plan_mode && mutating_tool) => BeforeToolCallDecision::new(true, None),
        BridgeFailClosedModel::ApprovalCancelled => {
            let mut dec = BeforeToolCallDecision::deny("cancelled");
            dec.terminate = true;
            dec
        }
        _ => BeforeToolCallDecision::deny("fail-closed"),
    }
}

fn decode_gate_model(idx: u8, plan_mode: bool, mutating_tool: bool) -> BridgeFailClosedModel {
    match idx % 8 {
        0 => BridgeFailClosedModel::PolicyAllowed {
            plan_mode,
            mutating_tool,
        },
        1 => BridgeFailClosedModel::PolicyDenied,
        2 => BridgeFailClosedModel::MalformedPayload,
        3 => BridgeFailClosedModel::BridgeTimeout,
        4 => BridgeFailClosedModel::BridgeError,
        5 => BridgeFailClosedModel::ApprovalCancelled,
        6 => BridgeFailClosedModel::UnknownOp,
        _ => BridgeFailClosedModel::UnknownTool,
    }
}

fn verify_before_tool_call_fail_closed(idx: u8, plan_mode: bool, mutating_tool: bool) {
    let default_dec = BeforeToolCallDecision::default();
    assert!(!default_dec.allow && !default_dec.terminate && default_dec.reason.is_some());

    let deny_dec = BeforeToolCallDecision::deny("denied");
    assert!(!deny_dec.allow && !deny_dec.terminate);

    let new_dec = BeforeToolCallDecision::new(plan_mode, None);
    assert_eq!(new_dec.allow, plan_mode);
    assert!(!new_dec.terminate);

    let candidate_op = match idx % 10 {
        0 => "__noexp_bridge_v1__:hello",
        1 => "__noexp_bridge_v1__:get_proxy_token",
        2 => "__noexp_bridge_v1__:before_tool_call",
        3 => "__noexp_bridge_v1__:user_bash",
        4 => "__noexp_bridge_v1__:recall_context",
        5 => "__noexp_bridge_v1__:exec_tool",
        6 => "__noexp_bridge_v1__:compaction_event",
        7 => "__noexp_bridge_v1__:unknown_op",
        8 => "before_tool_call",
        _ => "",
    };
    let parsed_op = PiBridgeOp::parse_editor_title(candidate_op);
    assert_eq!(parsed_op.is_some(), (idx % 10) <= 6);

    let candidate_tool = match idx % 6 {
        0 => "read",
        1 => "write",
        2 => "edit",
        3 => "bash",
        4 => "rm",
        _ => "unknown_tool",
    };
    assert_eq!(
        PiBuiltinTool::from_str(candidate_tool).is_ok(),
        (idx % 6) <= 3
    );

    let signal = decode_gate_model(idx, plan_mode, mutating_tool);
    let dec = evaluate_bridge_gate_model(signal);
    let expected_allow = matches!(
        signal,
        BridgeFailClosedModel::PolicyAllowed {
            plan_mode: pm,
            mutating_tool: mt,
        } if !(pm && mt)
    );
    assert_eq!(dec.allow, expected_allow);
    if plan_mode && mutating_tool {
        assert!(!dec.allow);
    }
    assert_eq!(
        dec.terminate,
        matches!(signal, BridgeFailClosedModel::ApprovalCancelled)
    );
}

#[cfg(kani)]
#[kani::proof]
fn kani_proof_before_tool_call_fail_closed() {
    verify_before_tool_call_fail_closed(kani::any(), kani::any(), kani::any());
}

#[cfg(test)]
mod mirror_tests {
    use super::*;

    #[test]
    fn formal_mirror_before_tool_call_fail_closed_exhaustive() {
        for idx in 0..40u8 {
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
