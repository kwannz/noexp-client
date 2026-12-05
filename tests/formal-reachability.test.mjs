// PURGE-LEGACY-ENGINE-01-C: execute the real bounded explorers with reachable and empty domains.
// Temporary configurations leave the checked-in specs and the user's credential files untouched.
import test from "node:test";
import assert from "node:assert/strict";
import { cp, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { verifyJsMirrors } from "../scripts/verify-formal.mjs";
import { CredentialFileJsMirror } from "../formal/tla/CredentialFileCommit.mjs";

for (const [spec, constant] of [
  ["EventReplayDelivery", "MaxChunks"],
  ["LazyCheckpointVsEdits", "MaxSteps"],
  ["OAuthRefreshAndFile", "MaxRotations"],
  ["CredentialFileCommit", "MaxGeneration"],
]) {
  for (const bound of [0, 1]) {
    test(`[PURGE-LEGACY-ENGINE-01-C] ${spec} rejects vacuous success when ${constant} is ${bound}`, async () => {
      const dir = await mkdtemp(path.join(os.tmpdir(), "noexp-formal-empty-"));
      try {
        await cp(path.resolve("formal/tla"), dir, { recursive: true });
        const cfg = path.join(dir, `${spec}.cfg`);
        await writeFile(cfg, (await readFile(cfg, "utf8")).replace(new RegExp(`${constant} = \\d+`), `${constant} = ${bound}`));
        await assert.rejects(verifyJsMirrors(dir), /unreachable/i);
      } finally {
        await rm(dir, { recursive: true, force: true });
      }
    });
  }
}

test("[PURGE-LEGACY-ENGINE-01-C] every model reports executable witness paths", async () => {
  const results = await verifyJsMirrors();
  for (const result of results) {
    assert.ok(result.witnesses?.length > 0, `${result.spec} must expose reachable witnesses`);
    for (const witness of result.witnesses) {
      assert.ok(witness.path.length > 0, `${result.spec}/${witness.name} must execute a transition`);
    }
  }
});

test("[PURGE-LEGACY-ENGINE-01-C] storage invariants reject unsafe commits and live caches after failure", () => {
  const model = CredentialFileJsMirror;
  const constants = { MaxGeneration: 2, MaxTimestamp: 1 };
  let state = model.successors(model.initState(), constants).find(({ state: s }) =>
    s.fileSlot.gen === 1 && s.candidate.gen === 2 && s.candidate.payload && !s.candidate.blind).state;
  for (const action of ["AcquireFileLock", "RereadAndMerge", "CreatePrivateTemp", "WriteCompleteDocument", "SyncTemp", "AtomicRename", "SyncDirectory", "AcknowledgeCommit"]) {
    const before = state;
    state = model.successors(state, constants).find(edge => edge.action === action).state;
    model.checkInvariants(state, constants);
    if (action === "AtomicRename") {
      assert.throws(() => model.checkInvariants({ ...state, renamedAfterSync: false }, constants), /InvRenameAfterSync/);
      const failure = model.successors(before, constants).find(edge => edge.action === "StorageFailure").state;
      model.checkInvariants(failure, constants);
      assert.throws(() => model.checkInvariants({ ...failure, cacheValid: true }, constants), /InvFailClosed/);
    }
  }
  assert.throws(() => model.checkInvariants({ ...state, directorySynced: false }, constants), /InvDurableAck/);
  assert.throws(() => model.checkInvariants({ ...state, fileMode: "0644" }, constants), /InvPrivateFiles/);
  assert.throws(() => model.checkInvariants({ ...state, merged: { ...state.merged, gen: 0 } }, constants), /InvAtomicVisibility|InvGenerationMonotonic/);
});
