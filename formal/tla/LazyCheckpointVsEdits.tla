------------------------------ MODULE LazyCheckpointVsEdits ------------------------------
(*
 * 职责：建模 Phase 6 保守写入前惰性 Git 检查点（LazyTurnCheckpoint）与用户并发编辑、回滚保真度协议。
 * 边界与依赖：对应 crates/app/src/pi/bridge.rs 与 crates/drivers/src/workspace_git/checkpoint.rs。
 * 核心不变量：纯只读问答 0 次检查点；任意回合至多生成 1 次检查点且严格先于首次写/Bash/MCP 变异；回滚精确恢复变异前脏工作树与暂存索引且不改写 HEAD。
 *)
EXTENDS Naturals, TLC

CONSTANTS MaxSteps

ASSUME MaxSteps \in Nat \ {0}

VARIABLES
    headCommit,
    initialHeadCommit,
    indexVer,
    worktreeVer,
    preMutationWorktreeVer,
    preMutationIndexVer,
    cpState,
    cpSnapshotWorktreeVer,
    cpSnapshotIndexVer,
    cpCount,
    turnMutated,
    step,
    turnPhase

vars == <<
    headCommit, initialHeadCommit, indexVer, worktreeVer,
    preMutationWorktreeVer, preMutationIndexVer,
    cpState, cpSnapshotWorktreeVer, cpSnapshotIndexVer,
    cpCount, turnMutated, step, turnPhase
>>

TypeOK ==
    /\ headCommit \in Nat
    /\ initialHeadCommit \in Nat
    /\ indexVer \in Nat
    /\ worktreeVer \in Nat
    /\ preMutationWorktreeVer \in Nat
    /\ preMutationIndexVer \in Nat
    /\ cpState \in {"unneeded", "created"}
    /\ cpSnapshotWorktreeVer \in Nat
    /\ cpSnapshotIndexVer \in Nat
    /\ cpCount \in 0..1
    /\ turnMutated \in BOOLEAN
    /\ step \in 0..MaxSteps
    /\ turnPhase \in {"running", "completed", "rolled_back"}

Init ==
    /\ headCommit = 1
    /\ initialHeadCommit = 1
    /\ indexVer = 1
    /\ worktreeVer = 1
    /\ preMutationWorktreeVer = 1
    /\ preMutationIndexVer = 1
    /\ cpState = "unneeded"
    /\ cpSnapshotWorktreeVer = 0
    /\ cpSnapshotIndexVer = 0
    /\ cpCount = 0
    /\ turnMutated = FALSE
    /\ step = 0
    /\ turnPhase = "running"

UserEditBeforeMutation ==
    /\ turnPhase = "running"
    /\ ~turnMutated
    /\ cpState = "unneeded"
    /\ step < MaxSteps
    /\ worktreeVer' = worktreeVer + 1
    /\ preMutationWorktreeVer' = worktreeVer + 1
    /\ step' = step + 1
    /\ UNCHANGED <<headCommit, initialHeadCommit, indexVer, preMutationIndexVer,
                   cpState, cpSnapshotWorktreeVer, cpSnapshotIndexVer,
                   cpCount, turnMutated, turnPhase>>

UserStageBeforeMutation ==
    /\ turnPhase = "running"
    /\ ~turnMutated
    /\ cpState = "unneeded"
    /\ step < MaxSteps
    /\ indexVer' = indexVer + 1
    /\ preMutationIndexVer' = indexVer + 1
    /\ step' = step + 1
    /\ UNCHANGED <<headCommit, initialHeadCommit, worktreeVer, preMutationWorktreeVer,
                   cpState, cpSnapshotWorktreeVer, cpSnapshotIndexVer,
                   cpCount, turnMutated, turnPhase>>

ReadOnlyToolCall ==
    /\ turnPhase = "running"
    /\ step < MaxSteps
    /\ step' = step + 1
    /\ UNCHANGED <<headCommit, initialHeadCommit, indexVer, worktreeVer,
                   preMutationWorktreeVer, preMutationIndexVer,
                   cpState, cpSnapshotWorktreeVer, cpSnapshotIndexVer,
                   cpCount, turnMutated, turnPhase>>

MutatingToolCall ==
    /\ turnPhase = "running"
    /\ step < MaxSteps
    /\ IF cpState = "unneeded" THEN
           /\ cpState' = "created"
           /\ cpSnapshotWorktreeVer' = worktreeVer
           /\ cpSnapshotIndexVer' = indexVer
           /\ cpCount' = cpCount + 1
       ELSE
           UNCHANGED <<cpState, cpSnapshotWorktreeVer, cpSnapshotIndexVer, cpCount>>
    /\ worktreeVer' = worktreeVer + 10
    /\ turnMutated' = TRUE
    /\ step' = step + 1
    /\ UNCHANGED <<headCommit, initialHeadCommit, indexVer,
                   preMutationWorktreeVer, preMutationIndexVer, turnPhase>>

CompleteTurn ==
    /\ turnPhase = "running"
    /\ turnPhase' = "completed"
    /\ UNCHANGED <<headCommit, initialHeadCommit, indexVer, worktreeVer,
                   preMutationWorktreeVer, preMutationIndexVer,
                   cpState, cpSnapshotWorktreeVer, cpSnapshotIndexVer,
                   cpCount, turnMutated, step>>

RollbackTurnCheckpoint ==
    /\ cpState = "created"
    /\ turnPhase \in {"running", "completed"}
    /\ worktreeVer' = cpSnapshotWorktreeVer
    /\ indexVer' = cpSnapshotIndexVer
    /\ turnPhase' = "rolled_back"
    /\ UNCHANGED <<headCommit, initialHeadCommit,
                   preMutationWorktreeVer, preMutationIndexVer,
                   cpState, cpSnapshotWorktreeVer, cpSnapshotIndexVer,
                   cpCount, turnMutated, step>>

TerminalStutter ==
    /\ turnPhase \in {"completed", "rolled_back"}
    /\ UNCHANGED vars

Next ==
    \/ UserEditBeforeMutation
    \/ UserStageBeforeMutation
    \/ ReadOnlyToolCall
    \/ MutatingToolCall
    \/ CompleteTurn
    \/ RollbackTurnCheckpoint
    \/ TerminalStutter

Spec == Init /\ [][Next]_vars

\* --- Safety Invariants ---

InvHeadPreserved ==
    headCommit = initialHeadCommit

InvZeroCheckpointsOnPureQA ==
    ~turnMutated => (cpState = "unneeded" /\ cpCount = 0)

InvAtMostOneCheckpointPerTurn ==
    cpCount <= 1

InvMutationAlwaysCheckpointed ==
    turnMutated => (
        /\ cpState = "created"
        /\ cpCount = 1
        /\ cpSnapshotWorktreeVer = preMutationWorktreeVer
        /\ cpSnapshotIndexVer = preMutationIndexVer
    )

InvRollbackExactFidelity ==
    (turnPhase = "rolled_back") => (
        /\ worktreeVer = preMutationWorktreeVer
        /\ indexVer = preMutationIndexVer
        /\ headCommit = initialHeadCommit
    )


\* Reachability probes: the verifier requires a counterexample to each Never* invariant.
WitnessCompletedReadOnly == turnPhase = "completed" /\ ~turnMutated /\ step > 0 /\ preMutationIndexVer = 1 /\ preMutationWorktreeVer = 1
NeverCompletedReadOnly == ~WitnessCompletedReadOnly
WitnessCheckpointAfterDirtyIndexAndWorktree == turnMutated /\ preMutationIndexVer > 1 /\ preMutationWorktreeVer > 1
NeverCheckpointAfterDirtyIndexAndWorktree == ~WitnessCheckpointAfterDirtyIndexAndWorktree
WitnessRepeatedMutation == worktreeVer >= preMutationWorktreeVer + 20 /\ cpCount = 1
NeverRepeatedMutation == ~WitnessRepeatedMutation
WitnessRollbackDirtyIndexAndWorktree == turnPhase = "rolled_back" /\ preMutationIndexVer > 1 /\ preMutationWorktreeVer > 1
NeverRollbackDirtyIndexAndWorktree == ~WitnessRollbackDirtyIndexAndWorktree
=============================================================================
