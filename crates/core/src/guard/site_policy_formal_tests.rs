//! 职责：`site_policy` 纯同步 IPv4/IPv6 CIDR 与隧道分类核心的 Kani 位级证明与有界穷举镜像测试。
//! 边界与依赖：仅在 `#[cfg(test)]` 与 `#[cfg(kani)]` 下作为 `core::guard::site_policy` 子模块编译，零堆分配、零异步依赖。
//! 核心不变量/约束：零私网、环回、IMDS（`169.254.169.254`）、CGNAT、IPv4-mapped/compatible/SIIT/NAT64/6to4 与 Teredo（`2001::/32`）逃逸。

#![allow(unexpected_cfgs)]

use crate::guard::site_policy::*;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Independent bitwise RFC CIDR oracle for IPv4 SSRF blocking.
fn spec_ipv4_is_blocked(raw: u32) -> bool {
    let a = (raw >> 24) as u8;
    let b = (raw >> 16) as u8;
    a == 127 // 127.0.0.0/8 loopback
        || a == 10 // 10.0.0.0/8 RFC1918
        || (a == 172 && (b & 0xf0) == 16) // 172.16.0.0/12 RFC1918
        || (a == 192 && b == 168) // 192.168.0.0/16 RFC1918
        || (a == 169 && b == 254) // 169.254.0.0/16 link-local & cloud IMDS
        || a == 0 // 0.0.0.0/8 unspecified / this-network
        || (a == 100 && (b & 0xc0) == 64) // 100.64.0.0/10 CGNAT
        || (a == 198 && (b & 0xfe) == 18) // 198.18.0.0/15 benchmarking
        || a >= 224 // 224.0.0.0/4 multicast + 240.0.0.0/4 reserved + 255.255.255.255 broadcast
}

/// Independent bitwise RFC CIDR + tunnel oracle for IPv6 SSRF blocking.
fn spec_ipv6_is_blocked(raw: u128) -> bool {
    if raw == 0 || raw == 1 {
        return true; // :: unspecified and ::1 loopback
    }
    let s0 = (raw >> 112) as u16;
    let s1 = (raw >> 96) as u16;
    let s2 = (raw >> 80) as u16;
    let s3 = (raw >> 64) as u16;
    let s4 = (raw >> 48) as u16;
    let s5 = (raw >> 32) as u16;
    let tail_v4 = raw as u32;

    if (s0 & 0xff00) == 0xff00 {
        return true; // ff00::/8 multicast
    }
    // Embedded IPv4: ::ffff:0:0/96 (mapped), ::/96 (compatible, excl :: and ::1),
    // ::ffff:0:0:0/96 (SIIT), 64:ff9b::/96 (well-known NAT64).
    let has_tail_v4 = ([s0, s1, s2, s3, s4, s5] == [0, 0, 0, 0, 0, 0xffff])
        || ([s0, s1, s2, s3, s4, s5] == [0; 6])
        || ([s0, s1, s2, s3, s4, s5] == [0, 0, 0, 0, 0xffff, 0])
        || ([s0, s1, s2, s3, s4, s5] == [0x0064, 0xff9b, 0, 0, 0, 0]);
    if has_tail_v4 && spec_ipv4_is_blocked(tail_v4) {
        return true;
    }
    // 6to4 (2002::/16) embeds IPv4 in segments s1..s2.
    if s0 == 0x2002 {
        let v4_6to4 = (u32::from(s1) << 16) | u32::from(s2);
        if spec_ipv4_is_blocked(v4_6to4) {
            return true;
        }
    }
    (s0, s1, s2) == (0x0064, 0xff9b, 0x0001) // 64:ff9b:1::/48 local-use NAT64
        || (s0, s1) == (0x2001, 0x0000) // 2001::/32 Teredo
        || (s0 == 0x2001 && (s1 == 0x0db8 || s1 == 0x0002)) // doc / benchmarking
        || (s0 & 0xfe00) == 0xfc00 // fc00::/7 ULA
        || (s0 & 0xffc0) == 0xfe80 // fe80::/10 link-local
        || (s0 & 0xffc0) == 0xfec0 // fec0::/10 site-local
}

fn verify_ipv4_classifier_equivalence(raw: u32) {
    let addr = Ipv4Addr::from(raw);
    let actual_blocked = check_blocked_ip(IpAddr::V4(addr)).is_some();
    assert_eq!(actual_blocked, spec_ipv4_is_blocked(raw));
}

fn verify_ipv6_classifier_equivalence(raw: u128) {
    let addr = Ipv6Addr::from(raw);
    let actual_blocked = check_blocked_ip(IpAddr::V6(addr)).is_some();
    assert_eq!(actual_blocked, spec_ipv6_is_blocked(raw));
}

#[cfg(kani)]
#[kani::proof]
fn kani_proof_site_policy_ipv4_cidr_completeness() {
    let raw: u32 = kani::any();
    verify_ipv4_classifier_equivalence(raw);
}

#[cfg(kani)]
#[kani::proof]
fn kani_proof_site_policy_ipv6_cidr_and_tunnel_completeness() {
    let raw: u128 = kani::any();
    verify_ipv6_classifier_equivalence(raw);
}

#[cfg(test)]
mod mirror_tests {
    use super::*;

    #[test]
    fn formal_mirror_site_policy_ipv4_all_65536_slash16_exhaustive() {
        // Exhaustively prove every single /16 prefix (all 65,536 (a, b) pairs) across boundary tails.
        for a in 0..=255u32 {
            for b in 0..=255u32 {
                for (c, d) in [(0u32, 0u32), (169, 254), (255, 255)] {
                    let raw = (a << 24) | (b << 16) | (c << 8) | d;
                    verify_ipv4_classifier_equivalence(raw);
                }
            }
        }
    }

    #[test]
    fn formal_mirror_site_policy_ipv6_all_slash16_and_tunnels_exhaustive() {
        // 1. Sweep all 65,536 top-16-bit s0 values across critical s1/s2 boundaries.
        for s0 in 0..=u16::MAX {
            for (s1, s2, tail) in [
                (0x0000u16, 0x0000u16, 1u32),
                (0x0db8, 0x0000, 1),
                (0x0002, 0x0000, 1),
                (0xff9b, 0x0001, 1),
                (0x4860, 0x4860, 0x8888),
            ] {
                let v6 = Ipv6Addr::new(s0, s1, s2, 0, 0, 0, (tail >> 16) as u16, tail as u16);
                verify_ipv6_classifier_equivalence(u128::from(v6));
            }
        }

        // 2. Sweep all 5 IPv4-in-IPv6 embedding tunnels across blocked + public IPv4 representatives.
        let v4_samples: [u32; 12] = [
            0x0000_0000, // 0.0.0.0
            0x7f00_0001, // 127.0.0.1
            0x0a00_0001, // 10.0.0.1
            0xac10_0001, // 172.16.0.1
            0xac1f_ffff, // 172.31.255.255
            0xac20_0001, // 172.32.0.1 (public)
            0xc0a8_0101, // 192.168.1.1
            0xa9fe_a9fe, // 169.254.169.254 (IMDS)
            0x6440_0001, // 100.64.0.1 (CGNAT)
            0xc612_0001, // 198.18.0.1 (benchmarking)
            0xe000_0001, // 224.0.0.1 (multicast)
            0x0808_0808, // 8.8.8.8 (public)
        ];
        for v4 in v4_samples {
            let hi = (v4 >> 16) as u16;
            let lo = v4 as u16;
            let tunnels = [
                Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, hi, lo), // IPv4-mapped
                Ipv6Addr::new(0, 0, 0, 0, 0, 0, hi, lo),      // IPv4-compatible
                Ipv6Addr::new(0, 0, 0, 0, 0xffff, 0, hi, lo), // SIIT
                Ipv6Addr::new(0x0064, 0xff9b, 0, 0, 0, 0, hi, lo), // NAT64
                Ipv6Addr::new(0x2002, hi, lo, 0, 0, 0, 0, 1), // 6to4
            ];
            for v6 in tunnels {
                verify_ipv6_classifier_equivalence(u128::from(v6));
            }
        }
    }
}
