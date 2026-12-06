import { assertCond, deepEqual } from "./model-helpers.mjs";

const ZERO_SLOT = { tok: 0, gen: 0, ts: 0 };

// One authoritative 0600 file. CredentialFileCommit refines the atomic storage operation.
// InstanceLock/AccountService serialize refresh attempts; the file lock covers one storage operation.
export const OAuthJsMirror = {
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
    assertCond(s.fileSlot.ts >= 1 && deepEqual(s, expected), "OAuthRefreshAndFile Init violated");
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
      "OAuthRefreshAndFile TypeOK violated",
    );
    assertCond(!s.staleReplayDetected, "OAuthRefreshAndFile InvZeroStaleRefreshReplay violated");
    assertCond(
      !s.consumedTokens.includes(s.fileSlot.tok)
        && (!s.memLoaded || !s.consumedTokens.includes(s.memSlot.tok)),
      "OAuthRefreshAndFile InvNoRevokedTokenResurrection violated",
    );
    assertCond(
      s.fileSlot.tok === 0 || s.fileSlot.tok === s.serverGrantGen,
      "OAuthRefreshAndFile InvActiveTokenMatchesServerOrCleared violated",
    );
    assertCond(
      !s.memLoaded || deepEqual(s.memSlot, s.fileSlot),
      "OAuthRefreshAndFile InvCommittedRead violated",
    );
    assertCond(
      !["cleared_before_send", "received_new"].includes(s.rotPhase) || s.fileSlot.tok === 0,
      "OAuthRefreshAndFile InvDurableConsumeBeforeSend violated",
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
      "OAuthRefreshAndFile atomic file commit mismatch",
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
        throw new Error(`Unknown OAuthRefreshAndFile action '${action}'`);
    }
    assertCond(deepEqual(next, expected), `OAuthRefreshAndFile invalid transition '${action}'`);
    this.checkInvariants(next, C);
  },
};
