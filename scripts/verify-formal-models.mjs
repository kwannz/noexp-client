/**
 * 职责：`formal/tla/*.tla` 三大并发与崩溃协议（`EventReplayDelivery`、`OAuthRefreshAndKeychain`、`LazyCheckpointVsEdits`）的精确状态迁移关系、安全不变量与 BFS 模型探索器。
 * 边界与依赖：仅依赖 Node 标准库，供 `scripts/verify-formal.mjs` 调用以执行有界状态空间探索与真实运行时轨迹校验。
 * 核心不变量/约束：所有状态谓词与 `formal/tla/*.tla` 算子逐字段一一对应，且内置 3 组反向破坏自检防止空洞放行。
 */

function canonicalJson(v) {
  if (Array.isArray(v)) return `[${v.map(canonicalJson).join(",")}]`;
  if (v && typeof v === "object") {
    const keys = Object.keys(v).sort();
    return `{${keys.map((k) => `${JSON.stringify(k)}:${canonicalJson(v[k])}`).join(",")}}`;
  }
  return JSON.stringify(v);
}

export function deepEqual(a, b) {
  return canonicalJson(a) === canonicalJson(b);
}

export function assertCond(cond, msg) {
  if (!cond) throw new Error(msg);
}

function appendBounded(ring, item, ringCap) {
  const next = ring.length >= ringCap ? ring.slice(1) : ring.slice();
  next.push(item);
  return next;
}

export const EventReplayModel = {
  initState() {
    return {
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
    };
  },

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
        s.ring[i].seq === s.ring[i - 1].seq + 1 &&
          s.ring[i].streamId === s.ring[i - 1].streamId + 1,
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
        s.producerClosed &&
          s.persistedChunks === s.streamedChunks &&
          s.reloadedChunks === s.streamedChunks,
        "EventReplayDelivery InvZeroStaleReloadAfterDone violated",
      );
    }
    if (s.clientTerminal && !s.clientNeedsResync) {
      assertCond(
        s.reloadedChunks === s.streamedChunks,
        "EventReplayDelivery InvNoSilentLoss violated",
      );
    }
  },

  successors(s, C) {
    const out = [];
    if (!s.producerClosed && !s.flushedBeforeTerminal && s.streamedChunks < C.MaxChunks) {
      const nextSeq = s.producedSeq + 1;
      const nextSid = s.headStreamId + 1;
      out.push({
        action: "EmitDelta",
        state: {
          ...s,
          producedSeq: nextSeq,
          streamedChunks: s.streamedChunks + 1,
          headStreamId: nextSid,
          ring: appendBounded(
            s.ring,
            { streamId: nextSid, seq: nextSeq, kind: "delta" },
            C.RingCap,
          ),
        },
      });
    }
    if (s.persistedChunks < s.streamedChunks) {
      out.push({
        action: "BackgroundPersist",
        state: { ...s, persistedChunks: s.persistedChunks + 1 },
      });
    }
    if (!s.producerClosed && !s.flushedBeforeTerminal) {
      out.push({
        action: "FlushBeforeTerminal",
        state: { ...s, persistedChunks: s.streamedChunks, flushedBeforeTerminal: true },
      });
    }
    if (!s.producerClosed && s.flushedBeforeTerminal) {
      const s1 = s.producedSeq + 1;
      const s2 = s.producedSeq + 2;
      const id1 = s.headStreamId + 1;
      const id2 = s.headStreamId + 2;
      const r1 = appendBounded(
        s.ring,
        { streamId: id1, seq: s1, kind: "phase_completed" },
        C.RingCap,
      );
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
        const nowTerm =
          s.clientTerminal || ev.kind === "phase_completed" || ev.kind === "done";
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
          (e) =>
            e.seq > s.clientSeq &&
            (e.kind === "phase_completed" || e.kind === "done"),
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
      out.push({
        action: "ClientReloadAfterDone",
        state: { ...s, reloadedChunks: s.persistedChunks },
      });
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
    const matches = this.successors(prev, C).some(
      (cand) => cand.action === action && deepEqual(cand.state, next),
    );
    assertCond(
      matches,
      `EventReplayDelivery invalid transition '${action}' from ${JSON.stringify(prev)} to ${JSON.stringify(next)}`,
    );
    this.checkInvariants(next, C);
  },
};

function rhsWins(l, r, lBlind, rBlind, fromFb) {
  if (!lBlind && rBlind && r.ts > l.ts) return true;
  if (lBlind && !rBlind && l.ts > r.ts) return false;
  if (r.gen !== l.gen) return r.gen > l.gen;
  if (r.ts !== l.ts) return r.ts > l.ts;
  if ((l.tok > 0) !== (r.tok > 0)) return r.tok === 0;
  return fromFb;
}

function mergeSlots(l, r, lBlind, rBlind, fromFb, nextTs) {
  const winR = rhsWins(l, r, lBlind, rBlind, fromFb);
  const win = winR ? r : l;
  const lose = winR ? l : r;
  const rebased = win.gen < lose.gen;
  return {
    tok: win.tok,
    gen: rebased ? lose.gen + 1 : win.gen,
    ts: rebased ? nextTs : win.ts,
  };
}

function effectivePersistedSlot(s) {
  if (!s.fbPresent) return s.kcSlot;
  return mergeSlots(
    s.kcSlot,
    { tok: s.fbSlot.tok, gen: s.fbSlot.gen, ts: s.fbSlot.ts },
    false,
    s.fbSlot.blind,
    true,
    s.clock + 1,
  );
}

export const OAuthModel = {
  initState() {
    return {
      serverGrantGen: 1,
      consumedTokens: [],
      keychainLocked: false,
      kcSlot: { tok: 1, gen: 1, ts: 1 },
      fbPresent: false,
      fbSlot: { tok: 0, gen: 0, ts: 0, blind: false },
      memLoaded: true,
      memObservedKc: true,
      memSlot: { tok: 1, gen: 1, ts: 1 },
      rotPhase: "idle",
      inflightOldTok: 0,
      inflightNewTok: 0,
      clock: 1,
      staleReplayDetected: false,
    };
  },

  checkInit(s, C) {
    assertCond(
      s.serverGrantGen === 1 &&
        s.consumedTokens.length === 0 &&
        s.keychainLocked === false &&
        s.kcSlot.tok === 1 &&
        s.kcSlot.gen === 1 &&
        s.kcSlot.ts >= 1 &&
        s.fbPresent === false &&
        s.memLoaded === true &&
        s.memObservedKc === true &&
        deepEqual(s.memSlot, s.kcSlot) &&
        s.rotPhase === "idle" &&
        s.inflightOldTok === 0 &&
        s.inflightNewTok === 0 &&
        s.staleReplayDetected === false,
      "OAuthRefreshAndKeychain Init violated",
    );
    this.checkInvariants(s, C);
  },

  checkInvariants(s, C) {
    assertCond(
      s.serverGrantGen >= 0 &&
        s.serverGrantGen <= C.MaxRotations + 1 &&
        s.consumedTokens.every((t) => t >= 1 && t <= C.MaxRotations + 1) &&
        typeof s.keychainLocked === "boolean" &&
        s.kcSlot.tok >= 0 &&
        s.kcSlot.tok <= C.MaxRotations + 1 &&
        typeof s.fbPresent === "boolean" &&
        s.fbSlot.tok >= 0 &&
        s.fbSlot.tok <= C.MaxRotations + 1 &&
        typeof s.fbSlot.blind === "boolean" &&
        typeof s.memLoaded === "boolean" &&
        typeof s.memObservedKc === "boolean" &&
        s.memSlot.tok >= 0 &&
        s.memSlot.tok <= C.MaxRotations + 1 &&
        ["idle", "read_saved", "cleared_before_send", "received_new"].includes(s.rotPhase),
      "OAuthRefreshAndKeychain TypeOK violated",
    );
    assertCond(
      !s.staleReplayDetected,
      "OAuthRefreshAndKeychain InvZeroStaleRefreshReplay violated",
    );
    const eff = effectivePersistedSlot(s);
    assertCond(
      !s.consumedTokens.includes(eff.tok) &&
        (!s.memLoaded || !s.consumedTokens.includes(s.memSlot.tok)),
      `OAuthRefreshAndKeychain InvNoRevokedTokenResurrection violated (eff=${eff.tok})`,
    );
    assertCond(
      eff.tok === 0 || eff.tok === s.serverGrantGen,
      `OAuthRefreshAndKeychain InvActiveTokenMatchesServerOrCleared violated`,
    );
  },

  writeStoreBfs(s, newTok) {
    const nextTs = s.clock + 1;
    if (s.keychainLocked) {
      const base = s.fbPresent
        ? mergeSlots(
            s.memSlot,
            { tok: s.fbSlot.tok, gen: s.fbSlot.gen, ts: s.fbSlot.ts },
            false,
            s.fbSlot.blind,
            true,
            nextTs,
          )
        : s.memSlot;
      const upd = { tok: newTok, gen: base.gen + 1, ts: nextTs + 1 };
      return {
        ...s,
        fbPresent: true,
        fbSlot: { ...upd, blind: !s.memObservedKc },
        memLoaded: true,
        memSlot: upd,
        clock: nextTs + 1,
      };
    }
    const base1 = mergeSlots(s.kcSlot, s.memSlot, false, false, false, nextTs);
    const base2 = s.fbPresent
      ? mergeSlots(
          base1,
          { tok: s.fbSlot.tok, gen: s.fbSlot.gen, ts: s.fbSlot.ts },
          false,
          s.fbSlot.blind,
          true,
          nextTs + 1,
        )
      : base1;
    const upd = { tok: newTok, gen: base2.gen + 1, ts: nextTs + 2 };
    return {
      ...s,
      kcSlot: upd,
      fbPresent: false,
      fbSlot: { tok: 0, gen: 0, ts: 0, blind: false },
      memLoaded: true,
      memObservedKc: true,
      memSlot: upd,
      clock: nextTs + 2,
    };
  },

  successors(s, C) {
    const maxClock = (C.MaxRotations + 2) * 4;
    const out = [];
    if (s.clock < maxClock) {
      out.push({
        action: "ToggleKeychainLock",
        state: { ...s, keychainLocked: !s.keychainLocked },
      });
    }
    if (!s.memLoaded && s.clock < maxClock) {
      if (s.keychainLocked) {
        const loaded = s.fbPresent
          ? { tok: s.fbSlot.tok, gen: s.fbSlot.gen, ts: s.fbSlot.ts }
          : { tok: 0, gen: 0, ts: 0 };
        out.push({
          action: "ReloadStore",
          state: { ...s, memLoaded: true, memObservedKc: false, memSlot: loaded },
        });
      } else {
        const nextTs = s.clock + 1;
        const merged = s.fbPresent
          ? mergeSlots(
              s.kcSlot,
              { tok: s.fbSlot.tok, gen: s.fbSlot.gen, ts: s.fbSlot.ts },
              false,
              s.fbSlot.blind,
              true,
              nextTs,
            )
          : s.kcSlot;
        out.push({
          action: "ReloadStore",
          state: {
            ...s,
            memLoaded: true,
            memObservedKc: true,
            memSlot: merged,
            kcSlot: merged,
            fbPresent: false,
            fbSlot: { tok: 0, gen: 0, ts: 0, blind: false },
            clock: nextTs,
          },
        });
      }
    }
    if (
      s.rotPhase === "idle" &&
      s.clock + 6 <= maxClock &&
      s.memLoaded &&
      s.memSlot.tok > 0 &&
      s.serverGrantGen > 0 &&
      s.serverGrantGen <= C.MaxRotations
    ) {
      out.push({
        action: "BeginRefreshRead",
        state: { ...s, inflightOldTok: s.memSlot.tok, rotPhase: "read_saved" },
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
        state: {
          ...this.writeStoreBfs(s, s.inflightOldTok),
          rotPhase: "idle",
          inflightOldTok: 0,
        },
      });
    }
    if (s.rotPhase === "cleared_before_send") {
      if (s.consumedTokens.includes(s.inflightOldTok)) {
        out.push({
          action: "SendRefreshToGateway",
          state: {
            ...s,
            staleReplayDetected: true,
            serverGrantGen: 0,
            rotPhase: "idle",
            inflightOldTok: 0,
            inflightNewTok: 0,
          },
        });
      } else {
        const nextTok = s.serverGrantGen + 1;
        const consumed = [...new Set([...s.consumedTokens, s.inflightOldTok])].sort(
          (a, b) => a - b,
        );
        out.push({
          action: "SendRefreshToGateway",
          state: {
            ...s,
            consumedTokens: consumed,
            serverGrantGen: nextTok,
            inflightNewTok: nextTok,
            rotPhase: "received_new",
          },
        });
      }
    }
    if (s.rotPhase === "received_new" && s.clock < maxClock) {
      out.push({
        action: "SaveRenewedToken",
        state: {
          ...this.writeStoreBfs(s, s.inflightNewTok),
          rotPhase: "idle",
          inflightOldTok: 0,
          inflightNewTok: 0,
        },
      });
    }
    if (s.clock < maxClock) {
      out.push({
        action: "CrashAndRestart",
        state: {
          ...s,
          memLoaded: false,
          memObservedKc: false,
          memSlot: { tok: 0, gen: 0, ts: 0 },
          rotPhase: "idle",
          inflightOldTok: 0,
          inflightNewTok: 0,
          clock: s.clock + 1,
        },
      });
    }
    if (s.rotPhase === "idle") {
      out.push({ action: "IdleStutter", state: { ...s } });
    }
    return out;
  },

  validateWriteTransition(prev, next, expectedTok) {
    if (prev.keychainLocked) {
      const base = prev.fbPresent
        ? mergeSlots(
            prev.memSlot,
            { tok: prev.fbSlot.tok, gen: prev.fbSlot.gen, ts: prev.fbSlot.ts },
            false,
            prev.fbSlot.blind,
            true,
            next.fbSlot.ts,
          )
        : prev.memSlot;
      assertCond(
        next.fbPresent === true &&
          next.fbSlot.tok === expectedTok &&
          next.fbSlot.gen === base.gen + 1 &&
          next.fbSlot.ts > base.ts &&
          next.fbSlot.blind === !prev.memObservedKc &&
          next.memLoaded === true &&
          next.memSlot.tok === expectedTok &&
          next.memSlot.gen === next.fbSlot.gen &&
          next.memSlot.ts === next.fbSlot.ts &&
          deepEqual(next.kcSlot, prev.kcSlot) &&
          next.memObservedKc === prev.memObservedKc,
        `OAuthRefreshAndKeychain locked WriteStoreValue(${expectedTok}) mismatch`,
      );
    } else {
      const base1 = mergeSlots(prev.kcSlot, prev.memSlot, false, false, false, next.kcSlot.ts);
      const base2 = prev.fbPresent
        ? mergeSlots(
            base1,
            { tok: prev.fbSlot.tok, gen: prev.fbSlot.gen, ts: prev.fbSlot.ts },
            false,
            prev.fbSlot.blind,
            true,
            next.kcSlot.ts,
          )
        : base1;
      assertCond(
        next.kcSlot.tok === expectedTok &&
          next.kcSlot.gen === base2.gen + 1 &&
          next.kcSlot.ts > base2.ts &&
          next.fbPresent === false &&
          next.memLoaded === true &&
          next.memObservedKc === true &&
          deepEqual(next.memSlot, next.kcSlot),
        `OAuthRefreshAndKeychain unlocked WriteStoreValue(${expectedTok}) mismatch`,
      );
    }
  },

  validateStep(prev, action, next, C) {
    switch (action) {
      case "ToggleKeychainLock":
        assertCond(
          next.keychainLocked === !prev.keychainLocked &&
            deepEqual(next.kcSlot, prev.kcSlot) &&
            next.fbPresent === prev.fbPresent &&
            deepEqual(next.fbSlot, prev.fbSlot) &&
            next.rotPhase === prev.rotPhase,
          "ToggleKeychainLock transition mismatch",
        );
        break;
      case "BeginRefreshRead":
        assertCond(
          prev.rotPhase === "idle" &&
            prev.memLoaded &&
            prev.memSlot.tok > 0 &&
            next.inflightOldTok === prev.memSlot.tok &&
            next.rotPhase === "read_saved",
          "BeginRefreshRead transition mismatch",
        );
        break;
      case "ConsumeLocalBeforeSend":
        assertCond(
          prev.rotPhase === "read_saved" && next.rotPhase === "cleared_before_send",
          "ConsumeLocalBeforeSend phase mismatch",
        );
        this.validateWriteTransition(prev, next, 0);
        break;
      case "NetworkFailBeforeSend":
        assertCond(
          prev.rotPhase === "cleared_before_send" &&
            next.rotPhase === "idle" &&
            next.inflightOldTok === 0,
          "NetworkFailBeforeSend phase mismatch",
        );
        this.validateWriteTransition(prev, next, prev.inflightOldTok);
        break;
      case "SendRefreshToGateway": {
        assertCond(prev.rotPhase === "cleared_before_send", "SendRefreshToGateway guard");
        const expConsumed = [...new Set([...prev.consumedTokens, prev.inflightOldTok])].sort(
          (a, b) => a - b,
        );
        assertCond(
          !prev.consumedTokens.includes(prev.inflightOldTok) &&
            deepEqual(next.consumedTokens, expConsumed) &&
            next.serverGrantGen === prev.serverGrantGen + 1 &&
            next.inflightNewTok === prev.serverGrantGen + 1 &&
            next.rotPhase === "received_new",
          "SendRefreshToGateway transition mismatch",
        );
        break;
      }
      case "SaveRenewedToken":
        assertCond(
          prev.rotPhase === "received_new" &&
            next.rotPhase === "idle" &&
            next.inflightOldTok === 0 &&
            next.inflightNewTok === 0,
          "SaveRenewedToken phase mismatch",
        );
        this.validateWriteTransition(prev, next, prev.inflightNewTok);
        break;
      case "CrashAndRestart":
        assertCond(
          !next.memLoaded &&
            !next.memObservedKc &&
            deepEqual(next.memSlot, { tok: 0, gen: 0, ts: 0 }) &&
            next.rotPhase === "idle" &&
            next.inflightOldTok === 0 &&
            next.inflightNewTok === 0 &&
            deepEqual(next.kcSlot, prev.kcSlot) &&
            next.fbPresent === prev.fbPresent &&
            deepEqual(next.fbSlot, prev.fbSlot),
          "CrashAndRestart transition mismatch",
        );
        break;
      case "ReloadStore":
        assertCond(!prev.memLoaded && next.memLoaded, "ReloadStore guard");
        if (prev.keychainLocked) {
          const exp = prev.fbPresent
            ? { tok: prev.fbSlot.tok, gen: prev.fbSlot.gen, ts: prev.fbSlot.ts }
            : { tok: 0, gen: 0, ts: 0 };
          assertCond(
            !next.memObservedKc && deepEqual(next.memSlot, exp),
            "ReloadStore locked mismatch",
          );
        } else {
          const merged = prev.fbPresent
            ? mergeSlots(
                prev.kcSlot,
                { tok: prev.fbSlot.tok, gen: prev.fbSlot.gen, ts: prev.fbSlot.ts },
                false,
                prev.fbSlot.blind,
                true,
                next.kcSlot.ts,
              )
            : prev.kcSlot;
          assertCond(
            next.memObservedKc &&
              !next.fbPresent &&
              next.kcSlot.tok === merged.tok &&
              next.kcSlot.gen === merged.gen &&
              deepEqual(next.memSlot, next.kcSlot),
            "ReloadStore unlocked merge mismatch",
          );
        }
        break;
      default:
        throw new Error(`Unknown OAuthRefreshAndKeychain action '${action}'`);
    }
    this.checkInvariants(next, C);
  },
};

export const LazyCheckpointModel = {
  initState() {
    return {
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
    };
  },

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
    assertCond(
      s.headCommit === s.initialHeadCommit,
      "LazyCheckpointVsEdits InvHeadPreserved violated",
    );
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
    if (
      s.turnPhase === "running" &&
      !s.turnMutated &&
      s.cpState === "unneeded" &&
      s.step < C.MaxSteps
    ) {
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
        state: {
          ...s,
          indexVer: s.indexVer + 1,
          preMutationIndexVer: s.indexVer + 1,
          step: s.step + 1,
        },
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
    const matches = this.successors(prev, C).some(
      (cand) => cand.action === action && deepEqual(cand.state, next),
    );
    assertCond(
      matches,
      `LazyCheckpointVsEdits invalid transition '${action}' from ${JSON.stringify(prev)} to ${JSON.stringify(next)}`,
    );
    this.checkInvariants(next, C);
  },
};

export const PROTOCOL_MODELS = {
  EventReplayDelivery: EventReplayModel,
  OAuthRefreshAndKeychain: OAuthModel,
  LazyCheckpointVsEdits: LazyCheckpointModel,
};

export function bfsExploreModel(specName, model, constants) {
  const init = model.initState();
  model.checkInvariants(init, constants);
  const visited = new Set([JSON.stringify(init)]);
  const queue = [init];
  let transitions = 0;

  while (queue.length > 0) {
    const cur = queue.shift();
    const nexts = model.successors(cur, constants);
    assertCond(nexts.length > 0, `${specName} deadlock detected at ${JSON.stringify(cur)}`);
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
  const model = PROTOCOL_MODELS[doc.protocol];
  assertCond(Boolean(model), `Unknown TLA+ protocol '${doc.protocol}'`);
  assertCond(Array.isArray(doc.steps) && doc.steps.length >= 2, "Trace must contain >= 2 steps");
  const initStep = doc.steps[0];
  assertCond(initStep.action === "Init", `First step must be 'Init', got '${initStep.action}'`);
  if (model.checkInit) {
    model.checkInit(initStep.state, doc.constants);
  } else {
    assertCond(
      deepEqual(initStep.state, model.initState()),
      `${doc.protocol} Init state mismatch: got=${JSON.stringify(initStep.state)} expected=${JSON.stringify(model.initState())}`,
    );
    model.checkInvariants(initStep.state, doc.constants);
  }
  for (let i = 0; i < doc.steps.length - 1; i += 1) {
    const prev = doc.steps[i].state;
    const { action, state: next } = doc.steps[i + 1];
    model.validateStep(prev, action, next, doc.constants);
  }
}

export function verifyNegativeDetection(tracesByProtocol) {
  const evTrace = structuredClone(tracesByProtocol.get("EventReplayDelivery")[0]);
  evTrace.steps[evTrace.steps.length - 1].state.reloadedChunks = 0;
  let caughtEv = false;
  try {
    validateTraceDoc(evTrace);
  } catch {
    caughtEv = true;
  }
  assertCond(caughtEv, "Validator failed to reject stale reload violation in EventReplayDelivery");

  const oaTrace = structuredClone(tracesByProtocol.get("OAuthRefreshAndKeychain")[0]);
  const sendIdx = oaTrace.steps.findIndex((s) => s.action === "SendRefreshToGateway");
  oaTrace.steps[sendIdx].state.kcSlot.tok = oaTrace.steps[sendIdx].state.consumedTokens[0];
  oaTrace.steps[sendIdx].state.fbPresent = false;
  let caughtOa = false;
  try {
    validateTraceDoc(oaTrace);
  } catch {
    caughtOa = true;
  }
  assertCond(
    caughtOa,
    "Validator failed to reject resurrected consumed token in OAuthRefreshAndKeychain",
  );

  const cpTrace = structuredClone(
    tracesByProtocol
      .get("LazyCheckpointVsEdits")
      .find((t) => t.steps.some((s) => s.action === "RollbackTurnCheckpoint")),
  );
  cpTrace.steps[cpTrace.steps.length - 1].state.worktreeVer += 99;
  let caughtCp = false;
  try {
    validateTraceDoc(cpTrace);
  } catch {
    caughtCp = true;
  }
  assertCond(
    caughtCp,
    "Validator failed to reject corrupted rollback worktree in LazyCheckpointVsEdits",
  );
}
