//! 职责：`SecretStore` 文件文档`SlotRecord` 代际合并核心的 Kani 形式化证明与穷举镜像测试。
//! 边界与依赖：仅在 `#[cfg(test)]` 与 `#[cfg(kani)]` 下作为 `store::secrets` 子模块编译，零外部 I/O 与零外部存储访问。
//! 核心不变量/约束：输出代际严格 `>= max(lhs.gen, rhs.gen)`；非历史盲写标记场景下高代际墓碑严格击败低代际令牌，绝不复活已吊销或已消费凭据。

#![allow(unexpected_cfgs)]

use crate::secrets::{merge_slot_meta_core, SlotMergeMeta};

fn verify_slot_generation_merge_invariants(l: SlotMergeMeta, r: SlotMergeMeta, from_fb: bool) {
    let out = merge_slot_meta_core(l, r, from_fb);
    let win = if out.rhs_wins { r } else { l };
    let lose = if out.rhs_wins { l } else { r };

    // Invariant 1: Resulting generation is monotonically >= max(l.generation, r.generation).
    let max_gen = l.generation.max(r.generation);
    assert!(out.generation >= max_gen);
    if out.rebased_generation && lose.generation < u64::MAX {
        assert_eq!(out.generation, lose.generation + 1);
    }

    // Invariant 2: Without newer legacy blind-write override, higher generation strictly wins,
    // so a higher-generation tombstone (`has_payload == false`) NEVER resurrects a lower-gen token!
    if !l.blind_degraded && !r.blind_degraded {
        if l.generation > r.generation {
            assert!(!out.rhs_wins);
            if !l.has_payload {
                assert!(!win.has_payload);
            }
        } else if r.generation > l.generation {
            assert!(out.rhs_wins);
            if !r.has_payload {
                assert!(!win.has_payload);
            }
        } else if l.updated_at_ms == r.updated_at_ms && l.has_payload != r.has_payload {
            // Equal (generation, updated_at_ms) tie: deletion tombstone ALWAYS defeats live payload.
            assert!(!win.has_payload);
        }
    }

    // Invariant 3: Even a legacy blind_degraded slot NEVER resurrects if its timestamp <= revocation timestamp.
    if !l.blind_degraded
        && !l.has_payload
        && l.generation > r.generation
        && r.blind_degraded
        && r.updated_at_ms <= l.updated_at_ms
    {
        assert!(!out.rhs_wins);
        assert!(!win.has_payload);
    }

    // Invariant 4: Device ID preservation whenever winning slot retains payload.
    let final_has_device_id = win.has_device_id || out.inherit_loser_device_id;
    if win.has_payload && (l.has_device_id || r.has_device_id) {
        assert!(final_has_device_id);
    }
}

#[cfg(kani)]
#[kani::proof]
fn kani_proof_slot_record_generation_merge_no_resurrection() {
    let l = SlotMergeMeta {
        generation: kani::any(),
        updated_at_ms: kani::any(),
        has_payload: kani::any(),
        has_device_id: kani::any(),
        blind_degraded: kani::any(),
    };
    let r = SlotMergeMeta {
        generation: kani::any(),
        updated_at_ms: kani::any(),
        has_payload: kani::any(),
        has_device_id: kani::any(),
        blind_degraded: kani::any(),
    };
    let from_fb: bool = kani::any();
    verify_slot_generation_merge_invariants(l, r, from_fb);
}

#[cfg(test)]
mod mirror_tests {
    use super::*;

    #[test]
    fn formal_mirror_slot_record_generation_merge_exhaustive() {
        let gens = [0u64, 1, 2, 5, u64::MAX - 1, u64::MAX];
        let times = [0i64, 100, 200, i64::MAX];
        let bools = [false, true];

        for &lg in &gens {
            for &lt in &times {
                for &lp in &bools {
                    for &ld in &bools {
                        for &lb in &bools {
                            let l = SlotMergeMeta {
                                generation: lg,
                                updated_at_ms: lt,
                                has_payload: lp,
                                has_device_id: ld,
                                blind_degraded: lb,
                            };
                            for &rg in &gens {
                                for &rt in &times {
                                    for &rp in &bools {
                                        for &rb in &bools {
                                            let r = SlotMergeMeta {
                                                generation: rg,
                                                updated_at_ms: rt,
                                                has_payload: rp,
                                                has_device_id: !ld,
                                                blind_degraded: rb,
                                            };
                                            for &fb in &bools {
                                                verify_slot_generation_merge_invariants(l, r, fb);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod pe10_properties {
    use super::*;
    use proptest::prelude::*;
    fn meta() -> impl Strategy<Value = SlotMergeMeta> {
        (
            any::<u64>(),
            any::<i64>(),
            any::<bool>(),
            any::<bool>(),
            any::<bool>(),
        )
            .prop_map(
                |(generation, updated_at_ms, has_payload, has_device_id, blind_degraded)| {
                    SlotMergeMeta {
                        generation,
                        updated_at_ms,
                        has_payload,
                        has_device_id,
                        blind_degraded,
                    }
                },
            )
    }
    proptest! {
        #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..Default::default() })]
        #[test]
        fn pe10_arbitrary_generation_and_clock_skew_preserve_merge_invariants(left in meta(), right in meta(), from_file in any::<bool>()) {
            verify_slot_generation_merge_invariants(left, right, from_file);
        }
    }
}
