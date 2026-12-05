// PURGE-LEGACY-ENGINE-01-C: required nonempty paths, separate from universal safety invariants.
// The same named Witness operators live in each .tla for native TLC counterexample searches.
export const REACHABILITY = {
  EventReplayDelivery: {
    actions: "EmitDelta BackgroundPersist FlushBeforeTerminal EmitTerminalDone ClientDeliverLive ClientReplayFromRing ClientFullSnapshotResync ClientReloadAfterDone StutterWhenSettled".split(" "),
    witnesses: {
      NonemptyTerminal: s => s.clientTerminal && s.reloadedChunks > 0,
      PartialPersistence: s => s.persistedChunks > 0 && s.persistedChunks < s.streamedChunks,
      RingEviction: s => s.ring.length > 0 && s.ring[0].seq > 1,
      GapDetected: s => s.clientNeedsResync && s.clientSeq < s.producedSeq,
      RecoveredAfterEviction: s => s.ring.length > 0 && s.ring[0].seq > 1 && !s.clientNeedsResync && s.clientSeq === s.producedSeq,
    },
  },
  OAuthRefreshAndFile: {
    actions: "CreateStaleTemp ReloadStore BeginRefreshRead ConsumeLocalBeforeSend NetworkFailBeforeSend SendRefreshToGateway SaveRenewedToken CrashAndRestart IdleStutter".split(" "),
    witnesses: {
      RotatedTwice: s => s.serverGrantGen >= 3 && s.fileSlot.tok === s.serverGrantGen && s.rotPhase === "idle",
      RestoredBeforeSend: s => s.serverGrantGen === 1 && s.fileSlot.tok === 1 && s.fileSlot.gen >= 3 && s.rotPhase === "idle",
      CrashBeforeConsume: s => !s.memLoaded && s.fileSlot.tok > 0 && s.consumedTokens.length === 0,
      CrashAfterConsume: s => !s.memLoaded && s.fileSlot.tok === 0 && s.consumedTokens.length === 0,
      CrashAfterSend: s => !s.memLoaded && s.fileSlot.tok === 0 && s.consumedTokens.length > 0,
      RestartWithStaleTemp: s => !s.memLoaded && s.tmpPresent,
      ReloadedConsumedTombstone: s => s.memLoaded && s.rotPhase === "idle" && s.consumedTokens.length > 0 && s.fileSlot.tok === 0,
    },
  },
  LazyCheckpointVsEdits: {
    actions: "UserEditBeforeMutation UserStageBeforeMutation ReadOnlyToolCall MutatingToolCall CompleteTurn RollbackTurnCheckpoint TerminalStutter".split(" "),
    witnesses: {
      CompletedReadOnly: s => s.turnPhase === "completed" && !s.turnMutated && s.step > 0 && s.preMutationIndexVer === 1 && s.preMutationWorktreeVer === 1,
      CheckpointAfterDirtyIndexAndWorktree: s => s.turnMutated && s.preMutationIndexVer > 1 && s.preMutationWorktreeVer > 1,
      RepeatedMutation: s => s.worktreeVer >= s.preMutationWorktreeVer + 20 && s.cpCount === 1,
      RollbackDirtyIndexAndWorktree: s => s.turnPhase === "rolled_back" && s.preMutationIndexVer > 1 && s.preMutationWorktreeVer > 1,
    },
  },
  CredentialFileCommit: {
    actions: "ChooseInputs OtherProcessDelete AcquireFileLock RereadAndMerge RejectGenerationOverflow CreatePrivateTemp WriteCompleteDocument SyncTemp AtomicRename SyncDirectory AcknowledgeCommit StorageFailure ProcessCrash ReloadCommittedFile TerminalStutter".split(" "),
    witnesses: {
      ChangedCommit: s => s.acknowledged && s.fileSlot.gen > s.original.gen,
      NewerTombstone: s => s.mergeValid && !s.original.blind && !s.candidate.blind && !s.original.payload && s.candidate.payload && s.original.gen > s.candidate.gen,
      EqualVersionTombstone: s => s.mergeValid && !s.original.blind && !s.candidate.blind && s.original.payload !== s.candidate.payload && s.original.gen === s.candidate.gen && s.original.ts === s.candidate.ts,
      TimestampTieBreak: s => s.mergeValid && !s.original.blind && !s.candidate.blind && s.original.gen === s.candidate.gen && s.candidate.ts > s.original.ts,
      StaleBlindRejected: s => s.mergeValid && !s.original.blind && !s.original.payload && s.original.gen > s.candidate.gen && s.candidate.blind && s.candidate.payload && s.candidate.ts <= s.original.ts,
      DeviceInherited: s => s.mergeValid && s.candidate.gen > s.original.gen && !s.original.blind && !s.candidate.blind && s.candidate.payload && !s.candidate.device && s.original.device && s.merged.device,
      RebasedGeneration: s => s.mergeValid && s.merged.gen > Math.max(s.original.gen, s.candidate.gen),
      OverflowRejected: s => s.phase === "failed" && s.stoppedAt === "overflow",
      RereadAfterOtherWriter: s => s.mergeValid && s.otherWrote && s.original.gen > s.candidate.gen && s.candidate.payload && !s.candidate.blind && !s.merged.payload,
      RecoveredBeforeRename: s => s.phase === "recovered" && s.stopKind === "crash" && s.stoppedAt === "flushed" && s.merged.gen > s.original.gen && s.fileSlot.gen === s.original.gen,
      RecoveredAfterRename: s => s.phase === "recovered" && s.stopKind === "crash" && s.stoppedAt === "renamed" && s.merged.gen > s.original.gen && s.fileSlot.gen === s.merged.gen,
      DirectorySyncFailure: s => s.phase === "failed" && s.stoppedAt === "renamed" && !s.acknowledged,
      CrashAtLocked: s => s.phase === "crashed" && s.stoppedAt === "locked",
      CrashAtMerged: s => s.phase === "crashed" && s.stoppedAt === "merged",
      CrashAtTemp: s => s.phase === "crashed" && s.stoppedAt === "temp",
      CrashAtWritten: s => s.phase === "crashed" && s.stoppedAt === "written",
      CrashAtFlushed: s => s.phase === "crashed" && s.stoppedAt === "flushed",
      CrashAtRenamed: s => s.phase === "crashed" && s.stoppedAt === "renamed",
      CrashAtSynced: s => s.phase === "crashed" && s.stoppedAt === "synced",
    },
  },
};
