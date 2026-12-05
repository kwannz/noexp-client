------------------------------ MODULE OAuthRefreshAndKeychain ------------------------------
(*
 * 职责：建模唯一 0600 文件、原子提交与 OAuth refresh token 消费后任意协议边界崩溃恢复。
 * 边界与依赖：保留旧协议名兼容轨迹；InstanceLock 与 AccountService 串行刷新是前置，不把文件锁当网络事务锁。
 * 核心不变量：发送前消费已持久化；.tmp 不可成为已提交凭据；文件读取权威，已消费令牌不复活。
 * 抽象边界：WriteStoreValue 表示锁内 fresh 读取、tmp 同步、rename 与目录同步全部完成；进程崩溃可在提交前后发生。
 *)
EXTENDS Naturals, FiniteSets, TLC
CONSTANTS MaxRotations
ASSUME MaxRotations \in Nat \ {0}

VARIABLES serverGrantGen, consumedTokens, fileSlot, tmpPresent, memLoaded, memSlot,
          rotPhase, inflightOldTok, inflightNewTok, clock, staleReplayDetected
vars == <<serverGrantGen, consumedTokens, fileSlot, tmpPresent, memLoaded, memSlot,
          rotPhase, inflightOldTok, inflightNewTok, clock, staleReplayDetected>>
EmptySlot == [tok |-> 0, gen |-> 0, ts |-> 0]
MaxClock == (MaxRotations + 2) * 6

TypeOK ==
    /\ serverGrantGen \in 0..(MaxRotations + 1)
    /\ consumedTokens \subseteq 1..(MaxRotations + 1)
    /\ fileSlot.tok \in 0..(MaxRotations + 1)
    /\ fileSlot.gen \in Nat
    /\ fileSlot.ts \in Nat
    /\ tmpPresent \in BOOLEAN
    /\ memLoaded \in BOOLEAN
    /\ memSlot.tok \in 0..(MaxRotations + 1)
    /\ memSlot.gen \in Nat
    /\ memSlot.ts \in Nat
    /\ rotPhase \in {"idle", "read_saved", "cleared_before_send", "received_new"}
    /\ inflightOldTok \in 0..(MaxRotations + 1)
    /\ inflightNewTok \in 0..(MaxRotations + 1)
    /\ clock \in Nat
    /\ staleReplayDetected \in BOOLEAN

Init ==
    /\ serverGrantGen = 1
    /\ consumedTokens = {}
    /\ fileSlot = [tok |-> 1, gen |-> 1, ts |-> 1]
    /\ tmpPresent = FALSE
    /\ memLoaded = TRUE
    /\ memSlot = fileSlot
    /\ rotPhase = "idle"
    /\ inflightOldTok = 0
    /\ inflightNewTok = 0
    /\ clock = 1
    /\ staleReplayDetected = FALSE

WriteStoreValue(newTok) ==
    LET updated == [tok |-> newTok, gen |-> fileSlot.gen + 1, ts |-> clock + 1]
    IN /\ fileSlot' = updated
       /\ tmpPresent' = FALSE
       /\ memLoaded' = TRUE
       /\ memSlot' = updated
       /\ clock' = clock + 1

CreateStaleTemp ==
    /\ ~tmpPresent
    /\ clock < MaxClock
    /\ tmpPresent' = TRUE
    /\ clock' = clock + 1
    /\ UNCHANGED <<serverGrantGen, consumedTokens, fileSlot, memLoaded, memSlot,
                   rotPhase, inflightOldTok, inflightNewTok, staleReplayDetected>>

ReloadStore ==
    /\ ~memLoaded
    /\ memLoaded' = TRUE
    /\ memSlot' = fileSlot
    /\ tmpPresent' = FALSE
    /\ UNCHANGED <<serverGrantGen, consumedTokens, fileSlot, rotPhase,
                   inflightOldTok, inflightNewTok, clock, staleReplayDetected>>

BeginRefreshRead ==
    /\ rotPhase = "idle"
    /\ clock + 4 <= MaxClock
    /\ memLoaded
    /\ fileSlot.tok > 0
    /\ serverGrantGen > 0
    /\ serverGrantGen <= MaxRotations
    /\ inflightOldTok' = fileSlot.tok
    /\ memSlot' = fileSlot
    /\ tmpPresent' = FALSE
    /\ rotPhase' = "read_saved"
    /\ UNCHANGED <<serverGrantGen, consumedTokens, fileSlot, memLoaded,
                   inflightNewTok, clock, staleReplayDetected>>

ConsumeLocalBeforeSend ==
    /\ rotPhase = "read_saved"
    /\ clock < MaxClock
    /\ WriteStoreValue(0)
    /\ rotPhase' = "cleared_before_send"
    /\ UNCHANGED <<serverGrantGen, consumedTokens, inflightOldTok,
                   inflightNewTok, staleReplayDetected>>

NetworkFailBeforeSend ==
    /\ rotPhase = "cleared_before_send"
    /\ clock < MaxClock
    /\ WriteStoreValue(inflightOldTok)
    /\ rotPhase' = "idle"
    /\ inflightOldTok' = 0
    /\ UNCHANGED <<serverGrantGen, consumedTokens, inflightNewTok, staleReplayDetected>>

SendRefreshToGateway ==
    /\ rotPhase = "cleared_before_send"
    /\ IF inflightOldTok \in consumedTokens THEN
           /\ staleReplayDetected' = TRUE
           /\ serverGrantGen' = 0
           /\ rotPhase' = "idle"
           /\ inflightOldTok' = 0
           /\ inflightNewTok' = 0
           /\ UNCHANGED consumedTokens
       ELSE
           /\ consumedTokens' = consumedTokens \cup {inflightOldTok}
           /\ serverGrantGen' = serverGrantGen + 1
           /\ inflightNewTok' = serverGrantGen + 1
           /\ rotPhase' = "received_new"
           /\ UNCHANGED <<inflightOldTok, staleReplayDetected>>
    /\ UNCHANGED <<fileSlot, tmpPresent, memLoaded, memSlot, clock>>

SaveRenewedToken ==
    /\ rotPhase = "received_new"
    /\ clock < MaxClock
    /\ WriteStoreValue(inflightNewTok)
    /\ rotPhase' = "idle"
    /\ inflightOldTok' = 0
    /\ inflightNewTok' = 0
    /\ UNCHANGED <<serverGrantGen, consumedTokens, staleReplayDetected>>

CrashAndRestart ==
    /\ clock < MaxClock
    /\ memLoaded' = FALSE
    /\ memSlot' = EmptySlot
    /\ rotPhase' = "idle"
    /\ inflightOldTok' = 0
    /\ inflightNewTok' = 0
    /\ clock' = clock + 1
    /\ UNCHANGED <<serverGrantGen, consumedTokens, fileSlot, tmpPresent, staleReplayDetected>>

IdleStutter ==
    /\ rotPhase = "idle"
    /\ UNCHANGED vars

Next ==
    \/ CreateStaleTemp
    \/ ReloadStore
    \/ BeginRefreshRead
    \/ ConsumeLocalBeforeSend
    \/ NetworkFailBeforeSend
    \/ SendRefreshToGateway
    \/ SaveRenewedToken
    \/ CrashAndRestart
    \/ IdleStutter
Spec == Init /\ [][Next]_vars

InvZeroStaleRefreshReplay == ~staleReplayDetected
InvNoRevokedTokenResurrection ==
    /\ fileSlot.tok \notin consumedTokens
    /\ (memLoaded => memSlot.tok \notin consumedTokens)
InvActiveTokenMatchesServerOrCleared == fileSlot.tok \in {0, serverGrantGen}
InvCommittedRead == memLoaded => memSlot = fileSlot
InvDurableConsumeBeforeSend ==
    rotPhase \in {"cleared_before_send", "received_new"} => fileSlot.tok = 0
=============================================================================
