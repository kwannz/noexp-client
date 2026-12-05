#!/usr/bin/env node
/**
 * 职责：Phase 8 统一形式化验证入口（`pnpm verify:formal`），运行 Rust `#[test]` 有界穷举镜像、`formal/tla/*.tla` 的 JS 手写镜像 BFS 探索与实时轨迹校验，并诚实探测原生 `cargo-kani`/`tlc`。
 * 边界与依赖：仅依赖 Node 标准库，调用 Cargo 测试导出最新 JSON 轨迹并校验 `formal/tla/*.{tla,cfg}`。
 * 核心不变量/约束：原生 `cargo-kani` 未安装时如实说明 `#[cfg(kani)]` 包装未编译；原生 `tlc` 未安装时明确标注 BFS/轨迹校验基于 JS 镜像而非 TLC/SANY（`--require-native` 下严格失败）。
 */

import { spawnSync } from "node:child_process";
import { mkdtemp, readdir, readFile, rm, stat } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const TLA_DIR = path.join(ROOT_DIR, "formal", "tla");
const TLA_SPECS = ["EventReplayDelivery", "OAuthRefreshAndKeychain", "LazyCheckpointVsEdits"];

const KANI_TARGETS = [
  { crate: "kernel", proof: "kani_proof_redact_prefix_and_json_escape_completeness" },
  { crate: "kernel", proof: "kani_proof_redact_pem_block_completeness" },
  { crate: "kernel", proof: "kani_proof_redact_aws_key_completeness" },
  { crate: "core", proof: "kani_proof_site_policy_ipv4_cidr_completeness" },
  { crate: "core", proof: "kani_proof_site_policy_ipv6_cidr_and_tunnel_completeness" },
  { crate: "net", proof: "kani_proof_gateway_refusal_parity_and_retry_bound" },
  { crate: "core", proof: "kani_proof_mode_policy_plan_zero_writes_and_yolo_containment" },
  { crate: "kernel", proof: "kani_proof_before_tool_call_fail_closed" },
  { crate: "kernel", proof: "kani_proof_run_phase_monotonic_seq_and_terminal_lock" },
  { crate: "kernel", proof: "kani_proof_run_consumer_adversarial_terminal_irreversibility" },
  { crate: "store", proof: "kani_proof_slot_record_generation_merge_no_resurrection" },
];

function canonicalJson(v) {
  if (Array.isArray(v)) return `[${v.map(canonicalJson).join(",")}]`;
  if (v && typeof v === "object") {
    const keys = Object.keys(v).sort();
    return `{${keys.map((k) => `${JSON.stringify(k)}:${canonicalJson(v[k])}`).join(",")}}`;
  }
  return JSON.stringify(v);
}

const deepEqual = (a, b) => canonicalJson(a) === canonicalJson(b);
function assertCond(cond, msg) {
  if (!cond) throw new Error(msg);
}
function appendBounded(ring, item, cap) {
  const next = ring.length >= cap ? ring.slice(1) : ring.slice();
  next.push(item);
  return next;
}

// Hand-written JS mirror of formal/tla/EventReplayDelivery.tla (not TLC/SANY).
const EventReplayJsMirror = {
  initState: () => ({
    producedSeq: 0,
    streamedChunks: 0,
    persistedChunks: 0,
    flushedBeforeTerminal: false,
    producerClosed: false,
    headStreamId: 0,
    ring: [],
    clientSeq: 0,
    clientStreamId: 0,
    clientTerminal: false,
    clientNeedsResync: false,
    reloadedChunks: 0,
  }),
  checkInvariants(s, C) {
    assertCond(
      s.producedSeq >= 0 &&
        s.producedSeq <= C.MaxChunks + 2 &&
        s.streamedChunks >= 0 &&
        s.streamedChunks <= C.MaxChunks &&
        s.persistedChunks >= 0 &&
        s.persistedChunks <= s.streamedChunks &&
        s.ring.length <= C.RingCap &&
        s.clientSeq >= 0 &&
        s.clientSeq <= C.MaxChunks + 2 &&
        s.clientStreamId >= 0 &&
        s.clientStreamId <= C.MaxChunks + 2 &&
        s.reloadedChunks >= 0 &&
        s.reloadedChunks <= C.MaxChunks,
      "EventReplayDelivery TypeOK violated",
    );
    assertCond(
      s.clientSeq <= s.producedSeq && s.clientStreamId <= s.headStreamId,
      "EventReplayDelivery InvMonotonicSeq cursor exceeded producer",
    );
    for (let i = 1; i < s.ring.length; i += 1) {
      assertCond(
        s.ring[i].seq === s.ring[i - 1].seq + 1 && s.ring[i].streamId === s.ring[i - 1].streamId + 1,
        "EventReplayDelivery InvMonotonicSeq ring non-contiguous",
      );
    }
    if (s.producerClosed) {
      assertCond(
        s.flushedBeforeTerminal && s.persistedChunks === s.streamedChunks,
        "EventReplayDelivery InvFlushBeforeTerminal violated",
      );
    }
    if (s.clientTerminal) {
      assertCond(
        s.producerClosed && s.persistedChunks === s.streamedChunks && s.reloadedChunks === s.streamedChunks,
        "EventReplayDelivery InvZeroStaleReloadAfterDone violated",
      );
    }
    if (s.clientTerminal && !s.clientNeedsResync) {
      assertCond(s.reloadedChunks === s.streamedChunks, "EventReplayDelivery InvNoSilentLoss violated");
    }
  },
  successors(s, C) {
    const out = [];
    if (!s.producerClosed && !s.flushedBeforeTerminal && s.streamedChunks < C.MaxChunks) {
      const [nextSeq, nextSid] = [s.producedSeq + 1, s.headStreamId + 1];
      const ring = appendBounded(s.ring, { streamId: nextSid, seq: nextSeq, kind: "delta" }, C.RingCap);
      out.push({
        action: "EmitDelta",
        state: { ...s, producedSeq: nextSeq, streamedChunks: s.streamedChunks + 1, headStreamId: nextSid, ring },
      });
    }
    if (s.persistedChunks < s.streamedChunks) {
      out.push({ action: "BackgroundPersist", state: { ...s, persistedChunks: s.persistedChunks + 1 } });
    }
    if (!s.producerClosed && !s.flushedBeforeTerminal) {
      out.push({
        action: "FlushBeforeTerminal",
        state: { ...s, persistedChunks: s.streamedChunks, flushedBeforeTerminal: true },
      });
    }
    if (!s.producerClosed && s.flushedBeforeTerminal) {
      const [s1, s2, id1, id2] = [s.producedSeq + 1, s.producedSeq + 2, s.headStreamId + 1, s.headStreamId + 2];
      const r1 = appendBounded(s.ring, { streamId: id1, seq: s1, kind: "phase_completed" }, C.RingCap);
      const r2 = appendBounded(r1, { streamId: id2, seq: s2, kind: "done" }, C.RingCap);
      out.push({
        action: "EmitTerminalDone",
        state: { ...s, producedSeq: s2, headStreamId: id2, producerClosed: true, ring: r2 },
      });
    }
    for (const ev of s.ring) {
      if (ev.seq <= s.clientSeq) {
        out.push({ action: "ClientDeliverLive", state: { ...s } });
      } else if (ev.seq > s.clientSeq + 1) {
        out.push({ action: "ClientDeliverLive", state: { ...s, clientNeedsResync: true } });
      } else {
        const nowTerm = s.clientTerminal || ev.kind === "phase_completed" || ev.kind === "done";
        out.push({
          action: "ClientDeliverLive",
          state: {
            ...s,
            clientSeq: ev.seq,
            clientStreamId: ev.streamId,
            clientTerminal: nowTerm,
            reloadedChunks: nowTerm ? s.persistedChunks : s.reloadedChunks,
          },
        });
      }
    }
    if (s.clientNeedsResync || s.clientSeq < s.producedSeq) {
      const canReplay =
        s.ring.length > 0 &&
        s.clientSeq <= s.ring[s.ring.length - 1].seq &&
        s.clientSeq + 1 >= s.ring[0].seq;
      if (canReplay) {
        const maxEv = s.ring[s.ring.length - 1];
        const hasTerm = s.ring.some(
          (e) => e.seq > s.clientSeq && (e.kind === "phase_completed" || e.kind === "done"),
        );
        const nowTerm = s.clientTerminal || hasTerm;
        out.push({
          action: "ClientReplayFromRing",
          state: {
            ...s,
            clientSeq: maxEv.seq,
            clientStreamId: maxEv.streamId,
            clientTerminal: nowTerm,
            clientNeedsResync: false,
            reloadedChunks: nowTerm ? s.persistedChunks : s.reloadedChunks,
          },
        });
      } else {
        out.push({ action: "ClientReplayFromRing", state: { ...s, clientNeedsResync: true } });
      }
    }
    if (s.clientNeedsResync) {
      out.push({
        action: "ClientFullSnapshotResync",
        state: {
          ...s,
          clientSeq: s.producedSeq,
          clientStreamId: s.headStreamId,
          clientTerminal: s.producerClosed,
          clientNeedsResync: false,
          reloadedChunks: s.producerClosed ? s.persistedChunks : s.streamedChunks,
        },
      });
    }
    if (s.clientTerminal) {
      out.push({ action: "ClientReloadAfterDone", state: { ...s, reloadedChunks: s.persistedChunks } });
    }
    if (
      s.producerClosed &&
      s.clientTerminal &&
      !s.clientNeedsResync &&
      s.clientSeq === s.producedSeq &&
      s.reloadedChunks === s.streamedChunks
    ) {
      out.push({ action: "StutterWhenSettled", state: { ...s } });
    }
    return out;
  },
  validateStep(prev, action, next, C) {
    assertCond(
      this.successors(prev, C).some((cand) => cand.action === action && deepEqual(cand.state, next)),
      `EventReplayDelivery invalid transition '${action}'`,
    );
    this.checkInvariants(next, C);
  },
};

const ZERO_SLOT = { tok: 0, gen: 0, ts: 0 };

// Legacy protocol name; this mirror models one authoritative atomic file, not an OS keyring.
// InstanceLock/AccountService serialize refresh attempts; the file lock covers one storage operation.
const OAuthJsMirror = {
  initState: () => ({
    serverGrantGen: 1,
    consumedTokens: [],
    fileSlot: { tok: 1, gen: 1, ts: 1 },
    tmpPresent: false,
    memLoaded: true,
    memSlot: { tok: 1, gen: 1, ts: 1 },
    rotPhase: "idle",
    inflightOldTok: 0,
    inflightNewTok: 0,
    clock: 1,
    staleReplayDetected: false,
  }),
  checkInit(s, C) {
    const expected = this.initState();
    expected.fileSlot.ts = s.fileSlot.ts;
    expected.memSlot.ts = s.fileSlot.ts;
    expected.clock = s.fileSlot.ts;
    assertCond(s.fileSlot.ts >= 1 && deepEqual(s, expected), "OAuthRefreshAndKeychain Init violated");
    this.checkInvariants(s, C);
  },
  checkInvariants(s, C) {
    const boundedToken = (value) => Number.isInteger(value) && value >= 0 && value <= C.MaxRotations + 1;
    const slot = (value) => boundedToken(value.tok)
      && Number.isSafeInteger(value.gen) && value.gen >= 0
      && Number.isSafeInteger(value.ts) && value.ts >= 0;
    assertCond(
      boundedToken(s.serverGrantGen)
        && s.consumedTokens.every((t) => boundedToken(t) && t > 0)
        && slot(s.fileSlot) && slot(s.memSlot)
        && typeof s.tmpPresent === "boolean"
        && typeof s.memLoaded === "boolean"
        && typeof s.staleReplayDetected === "boolean"
        && boundedToken(s.inflightOldTok) && boundedToken(s.inflightNewTok)
        && Number.isSafeInteger(s.clock) && s.clock >= Math.max(s.fileSlot.ts, s.memSlot.ts)
        && ["idle", "read_saved", "cleared_before_send", "received_new"].includes(s.rotPhase),
      "OAuthRefreshAndKeychain TypeOK violated",
    );
    assertCond(!s.staleReplayDetected, "OAuthRefreshAndKeychain InvZeroStaleRefreshReplay violated");
    assertCond(
      !s.consumedTokens.includes(s.fileSlot.tok)
        && (!s.memLoaded || !s.consumedTokens.includes(s.memSlot.tok)),
      "OAuthRefreshAndKeychain InvNoRevokedTokenResurrection violated",
    );
    assertCond(
      s.fileSlot.tok === 0 || s.fileSlot.tok === s.serverGrantGen,
      "OAuthRefreshAndKeychain InvActiveTokenMatchesServerOrCleared violated",
    );
    assertCond(
      !s.memLoaded || deepEqual(s.memSlot, s.fileSlot),
      "OAuthRefreshAndKeychain InvCommittedRead violated",
    );
    assertCond(
      !["cleared_before_send", "received_new"].includes(s.rotPhase) || s.fileSlot.tok === 0,
      "OAuthRefreshAndKeychain InvDurableConsumeBeforeSend violated",
    );
  },
  writeStoreBfs(s, token) {
    const updated = { tok: token, gen: s.fileSlot.gen + 1, ts: s.clock + 1 };
    return {
      ...s, fileSlot: updated, tmpPresent: false,
      memLoaded: true, memSlot: updated, clock: s.clock + 1,
    };
  },
  successors(s, C) {
    const maxClock = (C.MaxRotations + 2) * 6;
    const out = [];
    if (!s.tmpPresent && s.clock < maxClock) {
      out.push({ action: "CreateStaleTemp", state: { ...s, tmpPresent: true, clock: s.clock + 1 } });
    }
    if (!s.memLoaded) {
      out.push({
        action: "ReloadStore",
        state: { ...s, memLoaded: true, memSlot: s.fileSlot, tmpPresent: false },
      });
    }
    if (
      s.rotPhase === "idle" && s.clock + 4 <= maxClock && s.memLoaded && s.fileSlot.tok > 0
        && s.serverGrantGen > 0 && s.serverGrantGen <= C.MaxRotations
    ) {
      out.push({
        action: "BeginRefreshRead",
        state: {
          ...s, inflightOldTok: s.fileSlot.tok, memSlot: s.fileSlot,
          tmpPresent: false, rotPhase: "read_saved",
        },
      });
    }
    if (s.rotPhase === "read_saved" && s.clock < maxClock) {
      out.push({
        action: "ConsumeLocalBeforeSend",
        state: { ...this.writeStoreBfs(s, 0), rotPhase: "cleared_before_send" },
      });
    }
    if (s.rotPhase === "cleared_before_send" && s.clock < maxClock) {
      out.push({
        action: "NetworkFailBeforeSend",
        state: { ...this.writeStoreBfs(s, s.inflightOldTok), rotPhase: "idle", inflightOldTok: 0 },
      });
    }
    if (s.rotPhase === "cleared_before_send") {
      if (s.consumedTokens.includes(s.inflightOldTok)) {
        out.push({
          action: "SendRefreshToGateway",
          state: {
            ...s, staleReplayDetected: true, serverGrantGen: 0,
            rotPhase: "idle", inflightOldTok: 0, inflightNewTok: 0,
          },
        });
      } else {
        const consumed = [...new Set([...s.consumedTokens, s.inflightOldTok])].sort((a, b) => a - b);
        out.push({
          action: "SendRefreshToGateway",
          state: {
            ...s, consumedTokens: consumed, serverGrantGen: s.serverGrantGen + 1,
            inflightNewTok: s.serverGrantGen + 1, rotPhase: "received_new",
          },
        });
      }
    }
    if (s.rotPhase === "received_new" && s.clock < maxClock) {
      out.push({
        action: "SaveRenewedToken",
        state: {
          ...this.writeStoreBfs(s, s.inflightNewTok),
          rotPhase: "idle", inflightOldTok: 0, inflightNewTok: 0,
        },
      });
    }
    if (s.clock < maxClock) {
      out.push({
        action: "CrashAndRestart",
        state: {
          ...s, memLoaded: false, memSlot: { ...ZERO_SLOT }, rotPhase: "idle",
          inflightOldTok: 0, inflightNewTok: 0, clock: s.clock + 1,
        },
      });
    }
    if (s.rotPhase === "idle") out.push({ action: "IdleStutter", state: { ...s } });
    return out;
  },
  validateWrite(prev, next, expectedToken) {
    assertCond(
      next.fileSlot.tok === expectedToken && next.fileSlot.gen === prev.fileSlot.gen + 1
        && next.fileSlot.ts > prev.fileSlot.ts && !next.tmpPresent && next.memLoaded
        && deepEqual(next.memSlot, next.fileSlot),
      "OAuthRefreshAndKeychain atomic file commit mismatch",
    );
    return {
      ...prev, fileSlot: next.fileSlot, memSlot: next.fileSlot, memLoaded: true,
      tmpPresent: false, clock: Math.max(prev.clock, next.fileSlot.ts),
    };
  },
  validateStep(prev, action, next, C) {
    let expected;
    switch (action) {
      case "CreateStaleTemp":
        assertCond(!prev.tmpPresent, "CreateStaleTemp guard");
        expected = { ...prev, tmpPresent: true, clock: prev.clock + 1 };
        break;
      case "ReloadStore":
        assertCond(!prev.memLoaded, "ReloadStore guard");
        expected = { ...prev, memLoaded: true, memSlot: prev.fileSlot, tmpPresent: false };
        break;
      case "BeginRefreshRead":
        assertCond(
          prev.rotPhase === "idle" && prev.memLoaded && prev.fileSlot.tok > 0,
          "BeginRefreshRead guard",
        );
        expected = {
          ...prev, inflightOldTok: prev.fileSlot.tok, memSlot: prev.fileSlot,
          tmpPresent: false, rotPhase: "read_saved",
        };
        break;
      case "ConsumeLocalBeforeSend":
        assertCond(prev.rotPhase === "read_saved", "ConsumeLocalBeforeSend guard");
        expected = { ...this.validateWrite(prev, next, 0), rotPhase: "cleared_before_send" };
        break;
      case "NetworkFailBeforeSend":
        assertCond(prev.rotPhase === "cleared_before_send", "NetworkFailBeforeSend guard");
        expected = {
          ...this.validateWrite(prev, next, prev.inflightOldTok), rotPhase: "idle", inflightOldTok: 0,
        };
        break;
      case "SendRefreshToGateway":
        assertCond(
          prev.rotPhase === "cleared_before_send" && !prev.consumedTokens.includes(prev.inflightOldTok),
          "SendRefreshToGateway guard",
        );
        expected = {
          ...prev,
          consumedTokens: [...new Set([...prev.consumedTokens, prev.inflightOldTok])].sort((a, b) => a - b),
          serverGrantGen: prev.serverGrantGen + 1,
          inflightNewTok: prev.serverGrantGen + 1,
          rotPhase: "received_new",
        };
        break;
      case "SaveRenewedToken":
        assertCond(prev.rotPhase === "received_new", "SaveRenewedToken guard");
        expected = {
          ...this.validateWrite(prev, next, prev.inflightNewTok),
          rotPhase: "idle", inflightOldTok: 0, inflightNewTok: 0,
        };
        break;
      case "CrashAndRestart":
        expected = {
          ...prev, memLoaded: false, memSlot: { ...ZERO_SLOT }, rotPhase: "idle",
          inflightOldTok: 0, inflightNewTok: 0, clock: prev.clock + 1,
        };
        break;
      case "IdleStutter":
        assertCond(prev.rotPhase === "idle", "IdleStutter guard");
        expected = prev;
        break;
      default:
        throw new Error(`Unknown OAuthRefreshAndKeychain action '${action}'`);
    }
    assertCond(deepEqual(next, expected), `OAuthRefreshAndKeychain invalid transition '${action}'`);
    this.checkInvariants(next, C);
  },
};

// Hand-written JS mirror of formal/tla/LazyCheckpointVsEdits.tla (not TLC/SANY).
const LazyCheckpointJsMirror = {
  initState: () => ({
    headCommit: 1,
    initialHeadCommit: 1,
    indexVer: 1,
    worktreeVer: 1,
    preMutationWorktreeVer: 1,
    preMutationIndexVer: 1,
    cpState: "unneeded",
    cpSnapshotWorktreeVer: 0,
    cpSnapshotIndexVer: 0,
    cpCount: 0,
    turnMutated: false,
    step: 0,
    turnPhase: "running",
  }),
  checkInvariants(s, C) {
    assertCond(
      s.headCommit >= 1 &&
        s.initialHeadCommit >= 1 &&
        s.indexVer >= 1 &&
        s.worktreeVer >= 1 &&
        ["unneeded", "created"].includes(s.cpState) &&
        (s.cpCount === 0 || s.cpCount === 1) &&
        typeof s.turnMutated === "boolean" &&
        s.step >= 0 &&
        s.step <= C.MaxSteps &&
        ["running", "completed", "rolled_back"].includes(s.turnPhase),
      "LazyCheckpointVsEdits TypeOK violated",
    );
    assertCond(s.headCommit === s.initialHeadCommit, "LazyCheckpointVsEdits InvHeadPreserved violated");
    if (!s.turnMutated) {
      assertCond(
        s.cpState === "unneeded" && s.cpCount === 0,
        "LazyCheckpointVsEdits InvZeroCheckpointsOnPureQA violated",
      );
    }
    assertCond(s.cpCount <= 1, "LazyCheckpointVsEdits InvAtMostOneCheckpointPerTurn violated");
    if (s.turnMutated) {
      assertCond(
        s.cpState === "created" &&
          s.cpCount === 1 &&
          s.cpSnapshotWorktreeVer === s.preMutationWorktreeVer &&
          s.cpSnapshotIndexVer === s.preMutationIndexVer,
        "LazyCheckpointVsEdits InvMutationAlwaysCheckpointed violated",
      );
    }
    if (s.turnPhase === "rolled_back") {
      assertCond(
        s.worktreeVer === s.preMutationWorktreeVer &&
          s.indexVer === s.preMutationIndexVer &&
          s.headCommit === s.initialHeadCommit,
        "LazyCheckpointVsEdits InvRollbackExactFidelity violated",
      );
    }
  },
  successors(s, C) {
    const out = [];
    if (s.turnPhase === "running" && !s.turnMutated && s.cpState === "unneeded" && s.step < C.MaxSteps) {
      out.push({
        action: "UserEditBeforeMutation",
        state: {
          ...s,
          worktreeVer: s.worktreeVer + 1,
          preMutationWorktreeVer: s.worktreeVer + 1,
          step: s.step + 1,
        },
      });
      out.push({
        action: "UserStageBeforeMutation",
        state: { ...s, indexVer: s.indexVer + 1, preMutationIndexVer: s.indexVer + 1, step: s.step + 1 },
      });
    }
    if (s.turnPhase === "running" && s.step < C.MaxSteps) {
      out.push({ action: "ReadOnlyToolCall", state: { ...s, step: s.step + 1 } });
      const firstCp = s.cpState === "unneeded";
      out.push({
        action: "MutatingToolCall",
        state: {
          ...s,
          cpState: "created",
          cpSnapshotWorktreeVer: firstCp ? s.worktreeVer : s.cpSnapshotWorktreeVer,
          cpSnapshotIndexVer: firstCp ? s.indexVer : s.cpSnapshotIndexVer,
          cpCount: firstCp ? s.cpCount + 1 : s.cpCount,
          worktreeVer: s.worktreeVer + 10,
          turnMutated: true,
          step: s.step + 1,
        },
      });
    }
    if (s.turnPhase === "running") {
      out.push({ action: "CompleteTurn", state: { ...s, turnPhase: "completed" } });
    }
    if (s.cpState === "created" && (s.turnPhase === "running" || s.turnPhase === "completed")) {
      out.push({
        action: "RollbackTurnCheckpoint",
        state: {
          ...s,
          worktreeVer: s.cpSnapshotWorktreeVer,
          indexVer: s.cpSnapshotIndexVer,
          turnPhase: "rolled_back",
        },
      });
    }
    if (s.turnPhase === "completed" || s.turnPhase === "rolled_back") {
      out.push({ action: "TerminalStutter", state: { ...s } });
    }
    return out;
  },
  validateStep(prev, action, next, C) {
    assertCond(
      this.successors(prev, C).some((cand) => cand.action === action && deepEqual(cand.state, next)),
      `LazyCheckpointVsEdits invalid transition '${action}'`,
    );
    this.checkInvariants(next, C);
  },
};

const JS_PROTOCOL_MIRRORS = {
  EventReplayDelivery: EventReplayJsMirror,
  OAuthRefreshAndKeychain: OAuthJsMirror,
  LazyCheckpointVsEdits: LazyCheckpointJsMirror,
};

function bfsExploreJsMirror(specName, model, constants) {
  const init = model.initState();
  model.checkInvariants(init, constants);
  const visited = new Set([JSON.stringify(init)]);
  const queue = [init];
  let transitions = 0;
  while (queue.length > 0) {
    const cur = queue.shift();
    const nexts = model.successors(cur, constants);
    assertCond(nexts.length > 0, `${specName} JS mirror deadlock at ${JSON.stringify(cur)}`);
    for (const { state: nxt } of nexts) {
      transitions += 1;
      model.checkInvariants(nxt, constants);
      const key = JSON.stringify(nxt);
      if (!visited.has(key)) {
        visited.add(key);
        queue.push(nxt);
      }
    }
  }
  return { states: visited.size, transitions };
}

export function validateTraceDoc(doc) {
  const model = JS_PROTOCOL_MIRRORS[doc.protocol];
  assertCond(Boolean(model), `Unknown protocol '${doc.protocol}'`);
  assertCond(Array.isArray(doc.steps) && doc.steps.length >= 2, "Trace must contain >= 2 steps");
  const initStep = doc.steps[0];
  assertCond(initStep.action === "Init", `First step must be 'Init', got '${initStep.action}'`);
  if (model.checkInit) {
    model.checkInit(initStep.state, doc.constants);
  } else {
    assertCond(deepEqual(initStep.state, model.initState()), `${doc.protocol} Init state mismatch`);
    model.checkInvariants(initStep.state, doc.constants);
  }
  for (let i = 0; i < doc.steps.length - 1; i += 1) {
    const { action, state: next } = doc.steps[i + 1];
    model.validateStep(doc.steps[i].state, action, next, doc.constants);
  }
}

function expectRejected(mutatedDoc, msg) {
  let caught = false;
  try {
    validateTraceDoc(mutatedDoc);
  } catch {
    caught = true;
  }
  assertCond(caught, msg);
}

function verifyNegativeDetection(tracesByProtocol) {
  const evTrace = structuredClone(tracesByProtocol.get("EventReplayDelivery")[0]);
  evTrace.steps[evTrace.steps.length - 1].state.reloadedChunks = 0;
  expectRejected(evTrace, "Validator failed to reject stale reload violation in EventReplayDelivery");

  const oaTrace = structuredClone(tracesByProtocol.get("OAuthRefreshAndKeychain")[0]);
  const sendIdx = oaTrace.steps.findIndex((s) => s.action === "SendRefreshToGateway");
  oaTrace.steps[sendIdx].state.fileSlot.tok = oaTrace.steps[sendIdx].state.consumedTokens[0];
  expectRejected(oaTrace, "Validator failed to reject resurrected consumed token in OAuthRefreshAndKeychain");

  const cpTrace = structuredClone(
    tracesByProtocol
      .get("LazyCheckpointVsEdits")
      .find((t) => t.steps.some((s) => s.action === "RollbackTurnCheckpoint")),
  );
  cpTrace.steps[cpTrace.steps.length - 1].state.worktreeVer += 99;
  expectRejected(cpTrace, "Validator failed to reject corrupted rollback worktree in LazyCheckpointVsEdits");
}

function whichBinary(name) {
  const res = spawnSync("which", [name], { encoding: "utf8" });
  return res.status === 0 ? res.stdout.trim().split("\n")[0] || null : null;
}

async function fileExists(p) {
  try {
    return (await stat(p)).isFile();
  } catch {
    return false;
  }
}

async function cleanJavaCrashLogs() {
  const entries = await readdir(ROOT_DIR).catch(() => []);
  for (const name of entries) {
    if (/^hs_err_pid\d+\.log$/.test(name)) {
      await rm(path.join(ROOT_DIR, name), { force: true });
    }
  }
}

// Regex-only header/identifier check (NOT a SANY TLA+ parser).
async function checkTlaHeadersAndReadCfg(specName) {
  const [tlaText, cfgText] = await Promise.all([
    readFile(path.join(TLA_DIR, `${specName}.tla`), "utf8"),
    readFile(path.join(TLA_DIR, `${specName}.cfg`), "utf8"),
  ]);
  assertCond(
    new RegExp(`----+\\s*MODULE\\s+${specName}\\s*----+`).test(tlaText),
    `${specName}.tla missing MODULE header`,
  );
  for (const op of ["Init", "Next", "Spec", "TypeOK"]) {
    assertCond(new RegExp(`^${op}\\s*==`, "m").test(tlaText), `${specName}.tla missing '${op}'`);
  }
  const constants = {};
  const invariants = [];
  let section = "";
  for (const rawLine of cfgText.split(/\r?\n/)) {
    const line = rawLine.replace(/\\\*.*$/, "").trim();
    if (!line) continue;
    if (/^SPECIFICATION\b/.test(line)) section = "spec";
    else if (line === "CONSTANTS") section = "constants";
    else if (line === "INVARIANTS") section = "invariants";
    else if (section === "constants") {
      const m = /^([A-Za-z0-9_]+)\s*=\s*([0-9]+)$/.exec(line);
      assertCond(Boolean(m), `Unrecognized constant line '${line}' in ${specName}.cfg`);
      constants[m[1]] = Number(m[2]);
    } else if (section === "invariants") {
      assertCond(
        new RegExp(`^${line}\\s*==`, "m").test(tlaText),
        `Invariant '${line}' in ${specName}.cfg is not defined in ${specName}.tla`,
      );
      invariants.push(line);
    }
  }
  assertCond(invariants.length >= 4, `${specName}.cfg must declare >= 4 invariants`);
  return { specName, constants, invariants };
}

function runCargoChecked(args, extraEnv = {}) {
  const res = spawnSync("cargo", args, {
    cwd: ROOT_DIR,
    env: { ...process.env, ...extraEnv },
    encoding: "utf8",
  });
  if (res.status !== 0) {
    throw new Error(`cargo ${args.join(" ")} failed (exit ${res.status}):\n${res.stdout}\n${res.stderr}`);
  }
  return `${res.stdout}\n${res.stderr}`;
}

async function detectTlcRunner() {
  const tlcBin = whichBinary("tlc");
  if (tlcBin) return { kind: "tlc-bin", cmd: tlcBin, argsPrefix: [] };
  const candidateJars = [
    process.env.TLA2TOOLS_JAR,
    "/opt/homebrew/opt/tla-plus-toolbox/libexec/tla2tools.jar",
    "/usr/local/share/java/tla2tools.jar",
  ].filter(Boolean);
  for (const jar of candidateJars) {
    if (await fileExists(jar)) {
      const javaBin = whichBinary("java");
      if (!javaBin) continue;
      const probe = spawnSync(javaBin, ["-version"], { encoding: "utf8" });
      await cleanJavaCrashLogs();
      if (probe.status === 0) {
        return { kind: "java-jar", cmd: javaBin, argsPrefix: ["-XX:+UseParallelGC", "-cp", jar, "tlc2.TLC"] };
      }
    }
  }
  return null;
}

async function main() {
  const argv = process.argv.slice(2);
  const requireNative = argv.includes("--require-native");
  const jsonOutput = argv.includes("--json");
  const traceDirFlagIdx = argv.indexOf("--trace-dir");
  const customTraceDir =
    traceDirFlagIdx !== -1 && argv[traceDirFlagIdx + 1]
      ? path.resolve(argv[traceDirFlagIdx + 1])
      : null;

  const tempTraceDir = customTraceDir
    ? null
    : await mkdtemp(path.join(os.tmpdir(), "noexp-formal-traces-"));
  const traceDir = customTraceDir ?? tempTraceDir;

  try {
    const mirrorOut = runCargoChecked([
      "test", "--locked", "-p", "kernel", "-p", "core", "-p", "net", "-p", "store",
      "--lib", "--features", "net/test-gateway", "formal_tests",
    ]);
    const passedMirrors = [...mirrorOut.matchAll(/test\s+\S*formal_mirror_\S+\s+\.\.\.\s+ok/g)].length;
    assertCond(passedMirrors >= 9, `Expected >= 9 formal_mirror_* tests, saw ${passedMirrors}`);

    const jsMirrorStats = await verifyJsMirrors();

    runCargoChecked(["test", "--locked", "-p", "store", "--test", "formal_trace_export"], {
      NOEXP_FORMAL_TRACE_DIR: traceDir,
    });
    runCargoChecked(
      ["test", "--locked", "-p", "app", "--test", "formal_trace_export", "--features", "net/test-gateway"],
      { NOEXP_FORMAL_TRACE_DIR: traceDir },
    );

    const traceFiles = (await readdir(traceDir)).filter((f) => f.endsWith(".json")).sort();
    assertCond(traceFiles.length >= 8, `Expected >= 8 trace files, found ${traceFiles.length}`);

    const tracesByProtocol = new Map(TLA_SPECS.map((s) => [s, []]));
    let totalValidatedSteps = 0;
    for (const file of traceFiles) {
      const doc = JSON.parse(await readFile(path.join(traceDir, file), "utf8"));
      validateTraceDoc(doc);
      tracesByProtocol.get(doc.protocol).push(doc);
      totalValidatedSteps += doc.steps.length;
    }
    for (const specName of TLA_SPECS) {
      const count = tracesByProtocol.get(specName)?.length ?? 0;
      assertCond(count >= 2, `Protocol ${specName} must have >= 2 traces, got ${count}`);
    }
    verifyNegativeDetection(tracesByProtocol);

    const kaniBin = whichBinary("cargo-kani");
    const tlcRunner = await detectTlcRunner();
    if (requireNative && (!kaniBin || !tlcRunner)) {
      throw new Error(
        `--require-native specified, but missing native binary: cargo-kani=${Boolean(kaniBin)}, tlc=${Boolean(tlcRunner)}`,
      );
    }

    let nativeKaniRan = 0;
    if (kaniBin) {
      for (const t of KANI_TARGETS) {
        const res = spawnSync("cargo", ["kani", "-p", t.crate, "--harness", t.proof], {
          cwd: ROOT_DIR,
          encoding: "utf8",
        });
        if (res.status !== 0) {
          throw new Error(`Native cargo kani failed on ${t.proof}:\n${res.stdout}\n${res.stderr}`);
        }
        nativeKaniRan += 1;
      }
    }

    let nativeTlcRan = 0;
    if (tlcRunner) {
      for (const specName of TLA_SPECS) {
        const res = spawnSync(
          tlcRunner.cmd,
          [...tlcRunner.argsPrefix, "-cleanup", "-config", `${specName}.cfg`, `${specName}.tla`],
          { cwd: TLA_DIR, encoding: "utf8" },
        );
        await cleanJavaCrashLogs();
        if (res.status !== 0) {
          throw new Error(`Native TLC failed on ${specName}:\n${res.stdout}\n${res.stderr}`);
        }
        nativeTlcRan += 1;
      }
    }

    const summary = {
      ok: true,
      formalTargetModules: 6,
      kaniProofDefinitionsInSource: KANI_TARGETS.length,
      kaniHarnessesCompiled: Boolean(kaniBin),
      rustExhaustiveMirrorsPassed: passedMirrors,
      tlaHeaderRegexChecksPassed: TLA_SPECS.length,
      jsMirrorBfsResults: jsMirrorStats,
      runtimeTracesValidatedAgainstJsMirror: traceFiles.length,
      runtimeTraceStepsValidated: totalValidatedSteps,
      negativeMutationChecksCaught: "3/3",
      nativeTooling: {
        cargoKaniInstalled: Boolean(kaniBin),
        nativeKaniHarnessesExecuted: nativeKaniRan,
        tlcInstalled: Boolean(tlcRunner),
        nativeTlcSpecsExecuted: nativeTlcRan,
      },
    };

    if (jsonOutput) {
      console.log(JSON.stringify(summary, null, 2));
    } else {
      console.log("=== noexp Phase 8 Formal Verification (pnpm verify:formal) ===");
      const kaniNote = kaniBin
        ? `${nativeKaniRan}/${KANI_TARGETS.length} #[kani::proof] harnesses verified by native cargo-kani`
        : `${KANI_TARGETS.length} #[kani::proof] harness wrappers not compiled — #[cfg(kani)] gated, native cargo-kani absent`;
      console.log(
        `[PASS] 6 formal target modules: ${passedMirrors} Rust bounded-exhaustive #[test] mirrors passed (${kaniNote})`,
      );
      console.log(
        `[PASS] TLA+ spec header/identifier check (regex only, not SANY parser): ${TLA_SPECS.length} .tla/.cfg pairs`,
      );
      for (const s of jsMirrorStats) {
        console.log(
          `[PASS] JS mirror of ${s.spec}.tla (not TLC/SANY): ${s.states} reachable states, ${s.transitions} transitions, ${s.invariants} invariants held`,
        );
      }
      console.log(
        `[PASS] Runtime trace check against JS mirrors of .tla (not TLC): ${traceFiles.length} traces (${totalValidatedSteps} states) satisfied Init / Next & invariants (EventReplay uses model-driven producer over real EventReplayLog/SqliteStore; OAuth & LazyCheckpoint drive real prod functions; 3/3 negative corruption checks caught)`,
      );
      if (kaniBin && tlcRunner) {
        console.log(
          `[PASS] Native formal binaries executed: cargo-kani (${nativeKaniRan}/${KANI_TARGETS.length}), tlc (${nativeTlcRan}/${TLA_SPECS.length})`,
        );
      } else {
        console.log(
          `[SKIP-NATIVE] native cargo-kani/tlc not installed on host (cargo-kani=${Boolean(kaniBin)}, tlc=${Boolean(tlcRunner)}); #[cfg(kani)] harness wrappers not compiled and .tla specs not parsed by SANY/TLC; verified via Rust bounded-exhaustive #[test] mirrors + JS mirrors of .tla + runtime trace validator`,
        );
      }
    }
  } finally {
    if (tempTraceDir) {
      await rm(tempTraceDir, { recursive: true, force: true });
    }
  }
}

export async function verifyJsMirrors() {
  const parsedSpecs = await Promise.all(TLA_SPECS.map(checkTlaHeadersAndReadCfg));
  return parsedSpecs.map((spec) => ({
    spec: spec.specName,
    ...bfsExploreJsMirror(spec.specName, JS_PROTOCOL_MIRRORS[spec.specName], spec.constants),
    invariants: spec.invariants.length,
  }));
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((err) => {
    console.error("verify:formal failed:", err.message || err);
    process.exitCode = 1;
  });
}
