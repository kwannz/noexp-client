-------------------------- MODULE CredentialFileCommit --------------------------
(* PURGE-LEGACY-ENGINE-01-C: storage-level model of the OAuthRefreshAndFile.WriteStoreValue abstraction.
   No machine-checked refinement mapping is claimed.
   One gateway slot, one writer, and one competing deletion before lock acquisition.
   Mirrors SecretStore::update_slot/write_file and Doc::merge_slot_from(from_fb=false).
   blind is legacy slot metadata; there is no keychain or fallback backend transition.
   This models process death, not power loss or filesystem implementation correctness.
   MaxGeneration is a small stand-in for u64::MAX; rebasing at that bound fails closed.
   Device identity and credential contents are abstracted to presence bits. *)
EXTENDS Naturals, TLC
CONSTANTS MaxGeneration, MaxTimestamp
ASSUME /\ MaxGeneration \in Nat \ {0}
       /\ MaxTimestamp \in Nat \ {0}

VARIABLE s
vars == <<s>>
Empty == [payload |-> FALSE, gen |-> 0, ts |-> 0, device |-> FALSE, blind |-> FALSE]
Slots == [payload : BOOLEAN, gen : 0..MaxGeneration, ts : 0..MaxTimestamp,
          device : BOOLEAN, blind : BOOLEAN]
Locked == {"locked", "merged", "temp", "written", "flushed", "renamed", "synced"}
Max(a, b) == IF a > b THEN a ELSE b
RhsWins(l, r) ==
    IF ~l.blind /\ r.blind /\ r.ts > l.ts THEN TRUE
    ELSE IF l.blind /\ ~r.blind /\ l.ts > r.ts THEN FALSE
    ELSE IF r.gen # l.gen THEN r.gen > l.gen
    ELSE IF r.ts # l.ts THEN r.ts > l.ts
    ELSE IF l.payload # r.payload THEN ~r.payload ELSE FALSE
Winner(l, r) == IF RhsWins(l, r) THEN r ELSE l
Loser(l, r) == IF RhsWins(l, r) THEN l ELSE r
Rebase(l, r) == Winner(l, r).gen < Loser(l, r).gen
Overflow(l, r) == Rebase(l, r) /\ Loser(l, r).gen = MaxGeneration
Merge(l, r) ==
    LET w == Winner(l, r) v == Loser(l, r) IN
    [payload |-> w.payload,
     gen |-> IF Rebase(l, r) THEN v.gen + 1 ELSE w.gen,
     ts |-> IF Rebase(l, r) THEN Max(w.ts, v.ts) + 1 ELSE w.ts,
     device |-> w.device \/ (w.payload /\ v.device), blind |-> FALSE]

Init == s = [phase |-> "choose", fileSlot |-> Empty, candidate |-> Empty,
    original |-> Empty, merged |-> Empty, durable |-> Empty, mergeValid |-> FALSE,
    lockHeld |-> FALSE, otherWrote |-> FALSE, tmpPresent |-> FALSE,
    tmpComplete |-> FALSE, tmpSynced |-> FALSE, renamed |-> FALSE,
    renamedAfterSync |-> FALSE, directorySynced |-> FALSE, fileMode |-> "0600", tmpMode |-> "absent",
    cacheValid |-> FALSE, acknowledged |-> FALSE, stoppedAt |-> "none", stopKind |-> "none"]
ChooseInputs(l, r) ==
    /\ s.phase = "choose"
    /\ s' = [s EXCEPT !.phase = "waiting", !.fileSlot = l, !.candidate = r, !.durable = l, !.cacheValid = TRUE]
OtherProcessDelete ==
    /\ s.phase = "waiting" /\ ~s.otherWrote /\ s.fileSlot.gen < MaxGeneration
    /\ LET updated == [s.fileSlot EXCEPT !.payload = FALSE, !.gen = @ + 1,
                                         !.ts = @ + 1, !.blind = FALSE]
       IN s' = [s EXCEPT !.fileSlot = updated, !.durable = updated, !.otherWrote = TRUE]
AcquireFileLock ==
    /\ s.phase = "waiting"
    /\ s' = [s EXCEPT !.phase = "locked", !.lockHeld = TRUE, !.original = s.fileSlot]
RereadAndMerge ==
    /\ s.phase = "locked" /\ ~Overflow(s.fileSlot, s.candidate)
    /\ s' = [s EXCEPT !.phase = "merged", !.merged = Merge(s.fileSlot, s.candidate), !.mergeValid = TRUE]
RejectGenerationOverflow ==
    /\ s.phase = "locked" /\ Overflow(s.fileSlot, s.candidate)
    /\ s' = [s EXCEPT !.phase = "failed", !.lockHeld = FALSE, !.cacheValid = FALSE, !.stoppedAt = "overflow", !.stopKind = "error"]
CreatePrivateTemp ==
    /\ s.phase = "merged"
    /\ s' = [s EXCEPT !.phase = "temp", !.tmpPresent = TRUE, !.tmpMode = "0600"]
WriteCompleteDocument ==
    /\ s.phase = "temp"
    /\ s' = [s EXCEPT !.phase = "written", !.tmpComplete = TRUE]
SyncTemp ==
    /\ s.phase = "written"
    /\ s' = [s EXCEPT !.phase = "flushed", !.tmpSynced = TRUE]
AtomicRename ==
    /\ s.phase = "flushed" /\ s.tmpSynced /\ s.tmpComplete
    /\ s' = [s EXCEPT !.phase = "renamed", !.renamed = TRUE, !.renamedAfterSync = s.tmpSynced /\ s.tmpComplete, !.fileSlot = s.merged, !.tmpPresent = FALSE,
                     !.tmpMode = "absent", !.tmpComplete = FALSE, !.tmpSynced = FALSE]
SyncDirectory ==
    /\ s.phase = "renamed"
    /\ s' = [s EXCEPT !.phase = "synced", !.durable = s.fileSlot, !.directorySynced = TRUE]
AcknowledgeCommit ==
    /\ s.phase = "synced"
    /\ s' = [s EXCEPT !.phase = "complete", !.lockHeld = FALSE, !.cacheValid = TRUE, !.acknowledged = TRUE]
StorageFailure ==
    /\ s.phase \in Locked
    /\ s' = [s EXCEPT !.phase = "failed", !.stoppedAt = s.phase, !.stopKind = "error", !.lockHeld = FALSE, !.cacheValid = FALSE]
ProcessCrash ==
    /\ s.phase \in Locked
    /\ s' = [s EXCEPT !.phase = "crashed", !.stoppedAt = s.phase, !.stopKind = "crash", !.lockHeld = FALSE, !.cacheValid = FALSE]
ReloadCommittedFile ==
    /\ s.phase \in {"failed", "crashed"}
    /\ s' = [s EXCEPT !.phase = "recovered", !.cacheValid = TRUE, !.tmpPresent = FALSE,
                     !.tmpComplete = FALSE, !.tmpSynced = FALSE, !.tmpMode = "absent"]
TerminalStutter == /\ s.phase \in {"complete", "recovered"} /\ UNCHANGED s
Next == \/ \E l, r \in Slots : ChooseInputs(l, r)
        \/ OtherProcessDelete \/ AcquireFileLock \/ RereadAndMerge \/ RejectGenerationOverflow
        \/ CreatePrivateTemp \/ WriteCompleteDocument \/ SyncTemp \/ AtomicRename
        \/ SyncDirectory \/ AcknowledgeCommit \/ StorageFailure \/ ProcessCrash
        \/ ReloadCommittedFile \/ TerminalStutter
Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ s.stopKind \in {"none", "error", "crash"}
    /\ s.phase \in {"choose", "waiting", "complete", "failed", "crashed", "recovered"} \cup Locked
    /\ \A v \in {s.fileSlot, s.candidate, s.original, s.merged, s.durable} :
        v \in [payload : BOOLEAN, gen : 0..MaxGeneration, ts : 0..(MaxTimestamp + 2),
               device : BOOLEAN, blind : BOOLEAN]
    /\ \A b \in {s.mergeValid, s.lockHeld, s.otherWrote, s.tmpPresent, s.tmpComplete,
                 s.tmpSynced, s.renamed, s.renamedAfterSync, s.directorySynced, s.cacheValid, s.acknowledged} : b \in BOOLEAN
InvPrivateFiles == s.fileMode = "0600" /\ (s.tmpPresent => s.tmpMode = "0600")
InvLockScope == s.lockHeld = (s.phase \in Locked)
InvSyncComplete == s.tmpSynced => s.tmpComplete
InvRenameAfterSync == s.renamed => s.renamedAfterSync
InvAtomicVisibility == s.phase \notin {"choose", "waiting"} =>
    (s.fileSlot = s.original \/ (s.mergeValid /\ s.fileSlot = s.merged))
InvGenerationMonotonic == s.mergeValid =>
    (s.merged.gen >= Max(s.original.gen, s.candidate.gen) /\ ~s.merged.blind)
InvTombstoneWins ==
    s.mergeValid /\ ~s.original.blind /\ ~s.candidate.blind /\
    (\/ (s.original.gen > s.candidate.gen /\ ~s.original.payload)
     \/ (s.candidate.gen > s.original.gen /\ ~s.candidate.payload)
     \/ (s.original.gen = s.candidate.gen /\ s.original.ts = s.candidate.ts /\
         (~s.original.payload \/ ~s.candidate.payload))) => ~s.merged.payload
InvStaleBlindRejected ==
    s.mergeValid /\ ~s.original.blind /\ ~s.original.payload /\ s.original.gen > s.candidate.gen
    /\ s.candidate.blind /\ s.candidate.ts <= s.original.ts => ~s.merged.payload
InvDevicePreserved == s.mergeValid /\ s.merged.payload /\ (s.original.device \/ s.candidate.device) => s.merged.device
InvRebase == s.mergeValid /\ s.merged.gen > Max(s.original.gen, s.candidate.gen) =>
    (s.merged.gen = Max(s.original.gen, s.candidate.gen) + 1 /\ s.merged.ts > Max(s.original.ts, s.candidate.ts))
InvDurableAck == s.acknowledged =>
    (s.phase = "complete" /\ s.cacheValid /\ s.directorySynced /\ s.fileSlot = s.merged /\ s.durable = s.fileSlot)
InvFailClosed == s.phase \in {"failed", "crashed"} => ~s.cacheValid

\* Reachability probes: the verifier requires a counterexample to each Never* invariant.
WitnessChangedCommit == s.acknowledged /\ s.fileSlot.gen > s.original.gen
NeverChangedCommit == ~WitnessChangedCommit
WitnessNewerTombstone == s.mergeValid /\ ~s.original.blind /\ ~s.candidate.blind /\ ~s.original.payload /\ s.candidate.payload /\ s.original.gen > s.candidate.gen
NeverNewerTombstone == ~WitnessNewerTombstone
WitnessEqualVersionTombstone == s.mergeValid /\ ~s.original.blind /\ ~s.candidate.blind /\ s.original.payload # s.candidate.payload /\ s.original.gen = s.candidate.gen /\ s.original.ts = s.candidate.ts
NeverEqualVersionTombstone == ~WitnessEqualVersionTombstone
WitnessTimestampTieBreak == s.mergeValid /\ ~s.original.blind /\ ~s.candidate.blind /\ s.original.gen = s.candidate.gen /\ s.candidate.ts > s.original.ts
NeverTimestampTieBreak == ~WitnessTimestampTieBreak
WitnessStaleBlindRejected == s.mergeValid /\ ~s.original.blind /\ ~s.original.payload /\ s.original.gen > s.candidate.gen /\ s.candidate.blind /\ s.candidate.payload /\ s.candidate.ts <= s.original.ts
NeverStaleBlindRejected == ~WitnessStaleBlindRejected
WitnessDeviceInherited == s.mergeValid /\ s.candidate.gen > s.original.gen /\ ~s.original.blind /\ ~s.candidate.blind /\ s.candidate.payload /\ ~s.candidate.device /\ s.original.device /\ s.merged.device
NeverDeviceInherited == ~WitnessDeviceInherited
WitnessRebasedGeneration == s.mergeValid /\ s.merged.gen > Max(s.original.gen, s.candidate.gen)
NeverRebasedGeneration == ~WitnessRebasedGeneration
WitnessOverflowRejected == s.phase = "failed" /\ s.stoppedAt = "overflow"
NeverOverflowRejected == ~WitnessOverflowRejected
WitnessRereadAfterOtherWriter == s.mergeValid /\ s.otherWrote /\ s.original.gen > s.candidate.gen /\ s.candidate.payload /\ ~s.candidate.blind /\ ~s.merged.payload
NeverRereadAfterOtherWriter == ~WitnessRereadAfterOtherWriter
WitnessRecoveredBeforeRename == s.phase = "recovered" /\ s.stopKind = "crash" /\ s.stoppedAt = "flushed" /\ s.merged.gen > s.original.gen /\ s.fileSlot.gen = s.original.gen
NeverRecoveredBeforeRename == ~WitnessRecoveredBeforeRename
WitnessRecoveredAfterRename == s.phase = "recovered" /\ s.stopKind = "crash" /\ s.stoppedAt = "renamed" /\ s.merged.gen > s.original.gen /\ s.fileSlot.gen = s.merged.gen
NeverRecoveredAfterRename == ~WitnessRecoveredAfterRename
WitnessDirectorySyncFailure == s.phase = "failed" /\ s.stoppedAt = "renamed" /\ ~s.acknowledged
NeverDirectorySyncFailure == ~WitnessDirectorySyncFailure
WitnessCrashAtLocked == s.phase = "crashed" /\ s.stoppedAt = "locked"
NeverCrashAtLocked == ~WitnessCrashAtLocked
WitnessCrashAtMerged == s.phase = "crashed" /\ s.stoppedAt = "merged"
NeverCrashAtMerged == ~WitnessCrashAtMerged
WitnessCrashAtTemp == s.phase = "crashed" /\ s.stoppedAt = "temp"
NeverCrashAtTemp == ~WitnessCrashAtTemp
WitnessCrashAtWritten == s.phase = "crashed" /\ s.stoppedAt = "written"
NeverCrashAtWritten == ~WitnessCrashAtWritten
WitnessCrashAtFlushed == s.phase = "crashed" /\ s.stoppedAt = "flushed"
NeverCrashAtFlushed == ~WitnessCrashAtFlushed
WitnessCrashAtRenamed == s.phase = "crashed" /\ s.stoppedAt = "renamed"
NeverCrashAtRenamed == ~WitnessCrashAtRenamed
WitnessCrashAtSynced == s.phase = "crashed" /\ s.stoppedAt = "synced"
NeverCrashAtSynced == ~WitnessCrashAtSynced
=============================================================================
