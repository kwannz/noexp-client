// PURGE-LEGACY-ENGINE-01-C: executable mirror of CredentialFileCommit.tla, not a TLA+ interpreter.
import { assertCond, deepEqual } from "./model-helpers.mjs";

const EMPTY = { payload: false, gen: 0, ts: 0, device: false, blind: false };
const LOCKED_PHASES = ["locked", "merged", "temp", "written", "flushed", "renamed", "synced"];

// CE-04 production merge, from_fb=false. The blind bit is legacy document metadata, not a backend.
function mergeSlot(left, right, maxGeneration) {
  const rhsWins = !left.blind && right.blind && right.ts > left.ts ? true
    : left.blind && !right.blind && left.ts > right.ts ? false
      : right.gen !== left.gen ? right.gen > left.gen
        : right.ts !== left.ts ? right.ts > left.ts
          : left.payload !== right.payload ? !right.payload : false;
  const [win, lose] = rhsWins ? [right, left] : [left, right];
  const rebase = win.gen < lose.gen;
  if (rebase && lose.gen === maxGeneration) return null; // Doc::merge_slot_from uses checked_add.
  return { ...win, gen: rebase ? lose.gen + 1 : win.gen, ts: rebase ? Math.max(win.ts, lose.ts) + 1 : win.ts,
    device: win.device || (win.payload && lose.device), blind: false };
}

function slots(C) {
  const out = [];
  for (let gen = 0; gen <= C.MaxGeneration; gen += 1)
    for (let ts = 0; ts <= C.MaxTimestamp; ts += 1)
      for (const payload of [false, true])
        for (const device of [false, true])
          for (const blind of [false, true]) out.push({ payload, gen, ts, device, blind });
  return out;
}

export const CredentialFileJsMirror = {
  initState: () => ({
    phase: "choose", fileSlot: EMPTY, candidate: EMPTY, original: EMPTY, merged: EMPTY, durable: EMPTY,
    mergeValid: false, lockHeld: false, otherWrote: false, tmpPresent: false, tmpComplete: false,
    tmpSynced: false, renamed: false, renamedAfterSync: false, directorySynced: false, fileMode: "0600", tmpMode: "absent", cacheValid: false, acknowledged: false, stoppedAt: "none", stopKind: "none",
  }),
  checkInvariants(s, C) {
    const slot = v => [v.payload, v.device, v.blind].every(x => typeof x === "boolean")
      && Number.isInteger(v.gen) && v.gen >= 0 && v.gen <= C.MaxGeneration
      && Number.isInteger(v.ts) && v.ts >= 0 && v.ts <= C.MaxTimestamp + 2;
    assertCond([s.fileSlot, s.candidate, s.original, s.merged, s.durable].every(slot)
      && ["choose", "waiting", ...LOCKED_PHASES, "complete", "failed", "crashed", "recovered"].includes(s.phase)
      && ["none", "error", "crash"].includes(s.stopKind)
      && [s.mergeValid, s.lockHeld, s.otherWrote, s.tmpPresent, s.tmpComplete, s.tmpSynced, s.renamed, s.renamedAfterSync, s.directorySynced, s.cacheValid, s.acknowledged]
        .every(v => typeof v === "boolean"), "CredentialFileCommit TypeOK violated");
    assertCond(s.fileMode === "0600" && (!s.tmpPresent || s.tmpMode === "0600"), "CredentialFileCommit InvPrivateFiles violated");
    assertCond(s.lockHeld === LOCKED_PHASES.includes(s.phase), "CredentialFileCommit InvLockScope violated");
    assertCond(!s.tmpSynced || s.tmpComplete, "CredentialFileCommit InvSyncComplete violated");
    assertCond(!s.renamed || s.renamedAfterSync, "CredentialFileCommit InvRenameAfterSync violated");
    if (!["choose", "waiting"].includes(s.phase)) {
      assertCond(deepEqual(s.fileSlot, s.original) || (s.mergeValid && deepEqual(s.fileSlot, s.merged)),
        "CredentialFileCommit InvAtomicVisibility violated");
    }
    if (s.mergeValid) {
      const [l, r, m] = [s.original, s.candidate, s.merged];
      assertCond(m.gen >= Math.max(l.gen, r.gen) && !m.blind, "CredentialFileCommit InvGenerationMonotonic violated");
      if (!l.blind && !r.blind) {
        if (l.gen > r.gen && !l.payload || r.gen > l.gen && !r.payload
          || l.gen === r.gen && l.ts === r.ts && (!l.payload || !r.payload)) {
          assertCond(!m.payload, "CredentialFileCommit InvTombstoneWins violated");
        }
      }
      if (!l.blind && !l.payload && l.gen > r.gen && r.blind && r.ts <= l.ts) {
        assertCond(!m.payload, "CredentialFileCommit InvStaleBlindRejected violated");
      }
      if (m.payload && (l.device || r.device)) {
        assertCond(m.device, "CredentialFileCommit InvDevicePreserved violated");
      }
      if (m.gen > Math.max(l.gen, r.gen)) {
        assertCond(m.gen === Math.max(l.gen, r.gen) + 1 && m.ts > Math.max(l.ts, r.ts),
          "CredentialFileCommit InvRebase violated");
      }
    }
    assertCond(!s.acknowledged || (s.phase === "complete" && s.cacheValid && s.directorySynced
      && deepEqual(s.fileSlot, s.merged) && deepEqual(s.durable, s.fileSlot)), "CredentialFileCommit InvDurableAck violated");
    assertCond(!["failed", "crashed"].includes(s.phase) || !s.cacheValid, "CredentialFileCommit InvFailClosed violated");
  },
  successors(s, C) {
    const out = [];
    const add = (action, patch) => out.push({ action, state: { ...s, ...patch } });
    if (s.phase === "choose") {
      const domain = slots(C);
      for (const fileSlot of domain) for (const candidate of domain)
        add("ChooseInputs", { phase: "waiting", fileSlot, candidate, durable: fileSlot, cacheValid: true });
    }
    if (s.phase === "waiting") {
      if (!s.otherWrote && s.fileSlot.gen < C.MaxGeneration) {
        const fileSlot = { ...s.fileSlot, payload: false, gen: s.fileSlot.gen + 1, ts: s.fileSlot.ts + 1, blind: false };
        add("OtherProcessDelete", { fileSlot, durable: fileSlot, otherWrote: true });
      }
      add("AcquireFileLock", { phase: "locked", lockHeld: true, original: s.fileSlot });
    }
    if (s.phase === "locked") {
      const merged = mergeSlot(s.fileSlot, s.candidate, C.MaxGeneration);
      if (merged) add("RereadAndMerge", { phase: "merged", merged, mergeValid: true });
      else add("RejectGenerationOverflow", { phase: "failed", lockHeld: false, cacheValid: false, stoppedAt: "overflow", stopKind: "error" });
    }
    if (s.phase === "merged") add("CreatePrivateTemp", { phase: "temp", tmpPresent: true, tmpMode: "0600" });
    if (s.phase === "temp") add("WriteCompleteDocument", { phase: "written", tmpComplete: true });
    if (s.phase === "written") add("SyncTemp", { phase: "flushed", tmpSynced: true });
    if (s.phase === "flushed" && s.tmpSynced && s.tmpComplete)
      add("AtomicRename", { phase: "renamed", renamed: true, renamedAfterSync: s.tmpSynced && s.tmpComplete, fileSlot: s.merged, tmpPresent: false, tmpMode: "absent", tmpComplete: false, tmpSynced: false });
    if (s.phase === "renamed") add("SyncDirectory", { phase: "synced", durable: s.fileSlot, directorySynced: true });
    if (s.phase === "synced") add("AcknowledgeCommit", { phase: "complete", lockHeld: false, cacheValid: true, acknowledged: true });
    if (LOCKED_PHASES.includes(s.phase)) {
      add("StorageFailure", { phase: "failed", stoppedAt: s.phase, stopKind: "error", lockHeld: false, cacheValid: false });
      add("ProcessCrash", { phase: "crashed", stoppedAt: s.phase, stopKind: "crash", lockHeld: false, cacheValid: false });
    }
    if (["failed", "crashed"].includes(s.phase))
      add("ReloadCommittedFile", { phase: "recovered", cacheValid: true, tmpPresent: false, tmpComplete: false, tmpSynced: false, tmpMode: "absent" });
    if (["complete", "recovered"].includes(s.phase)) add("TerminalStutter", {});
    return out;
  },
};
