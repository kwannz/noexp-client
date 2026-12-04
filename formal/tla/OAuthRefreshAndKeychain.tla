------------------------------ MODULE OAuthRefreshAndKeychain ------------------------------
(*
 * 职责：建模钥匙串锁/解锁切换、0600 .noexp_secret 代际合并（CE-04）与 OAuth refresh token 轮换任意步崩溃协议。
 * 边界与依赖：对应 crates/app/src/account/session.rs 与 crates/store/src/secrets.rs。
 * 核心不变量：发往网关前先本地消费旧 refresh token（零重放已消费旧令牌导致整租约吊销）；未发出网络失败无损恢复凭据；高代际墓碑绝不复活旧令牌。
 *)
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS MaxRotations

ASSUME MaxRotations \in Nat \ {0}

VARIABLES
    serverGrantGen,
    consumedTokens,
    keychainLocked,
    kcSlot,
    fbPresent,
    fbSlot,
    memLoaded,
    memObservedKc,
    memSlot,
    rotPhase,
    inflightOldTok,
    inflightNewTok,
    clock,
    staleReplayDetected

vars == <<
    serverGrantGen, consumedTokens, keychainLocked, kcSlot, fbPresent, fbSlot,
    memLoaded, memObservedKc, memSlot, rotPhase, inflightOldTok, inflightNewTok,
    clock, staleReplayDetected
>>

MaxClock == (MaxRotations + 2) * 6

RhsWins(l, r, lBlind, rBlind, fromFb) ==
    IF ~lBlind /\ rBlind /\ r.ts > l.ts THEN TRUE
    ELSE IF lBlind /\ ~rBlind /\ l.ts > r.ts THEN FALSE
    ELSE IF r.gen > l.gen THEN TRUE
    ELSE IF r.gen < l.gen THEN FALSE
    ELSE IF r.ts > l.ts THEN TRUE
    ELSE IF r.ts < l.ts THEN FALSE
    ELSE IF (l.tok > 0) /= (r.tok > 0) THEN (r.tok = 0)
    ELSE fromFb

MergeSlots(l, r, lBlind, rBlind, fromFb, nextTs) ==
    LET winR == RhsWins(l, r, lBlind, rBlind, fromFb)
        win == IF winR THEN r ELSE l
        lose == IF winR THEN l ELSE r
        rebased == win.gen < lose.gen
    IN [
        tok |-> win.tok,
        gen |-> IF rebased THEN lose.gen + 1 ELSE win.gen,
        ts  |-> IF rebased THEN nextTs ELSE win.ts
    ]

EffectivePersistedSlot ==
    IF ~fbPresent THEN kcSlot
    ELSE MergeSlots(kcSlot, [tok |-> fbSlot.tok, gen |-> fbSlot.gen, ts |-> fbSlot.ts],
                    FALSE, fbSlot.blind, TRUE, clock + 1)

TypeOK ==
    /\ serverGrantGen \in 0..(MaxRotations + 1)
    /\ consumedTokens \subseteq (1..(MaxRotations + 1))
    /\ keychainLocked \in BOOLEAN
    /\ kcSlot.tok \in 0..(MaxRotations + 1)
    /\ fbPresent \in BOOLEAN
    /\ fbSlot.tok \in 0..(MaxRotations + 1)
    /\ fbSlot.blind \in BOOLEAN
    /\ memLoaded \in BOOLEAN
    /\ memObservedKc \in BOOLEAN
    /\ memSlot.tok \in 0..(MaxRotations + 1)
    /\ rotPhase \in {"idle", "read_saved", "cleared_before_send", "received_new"}
    /\ inflightOldTok \in 0..(MaxRotations + 1)
    /\ inflightNewTok \in 0..(MaxRotations + 1)
    /\ staleReplayDetected \in BOOLEAN

Init ==
    /\ serverGrantGen = 1
    /\ consumedTokens = {}
    /\ keychainLocked = FALSE
    /\ kcSlot = [tok |-> 1, gen |-> 1, ts |-> 1]
    /\ fbPresent = FALSE
    /\ fbSlot = [tok |-> 0, gen |-> 0, ts |-> 0, blind |-> FALSE]
    /\ memLoaded = TRUE
    /\ memObservedKc = TRUE
    /\ memSlot = [tok |-> 1, gen |-> 1, ts |-> 1]
    /\ rotPhase = "idle"
    /\ inflightOldTok = 0
    /\ inflightNewTok = 0
    /\ clock = 1
    /\ staleReplayDetected = FALSE

ToggleKeychainLock ==
    /\ clock < MaxClock
    /\ keychainLocked' = ~keychainLocked
    /\ UNCHANGED <<serverGrantGen, consumedTokens, kcSlot, fbPresent, fbSlot,
                   memLoaded, memObservedKc, memSlot, rotPhase,
                   inflightOldTok, inflightNewTok, clock, staleReplayDetected>>

ReloadStore ==
    /\ ~memLoaded
    /\ clock < MaxClock
    /\ IF keychainLocked THEN
           LET loaded == IF fbPresent
                         THEN [tok |-> fbSlot.tok, gen |-> fbSlot.gen, ts |-> fbSlot.ts]
                         ELSE [tok |-> 0, gen |-> 0, ts |-> 0]
           IN /\ memLoaded' = TRUE
              /\ memObservedKc' = FALSE
              /\ memSlot' = loaded
              /\ UNCHANGED <<kcSlot, fbPresent, fbSlot, clock>>
       ELSE
           LET nextTs == clock + 1
               merged == IF fbPresent
                         THEN MergeSlots(kcSlot, [tok |-> fbSlot.tok, gen |-> fbSlot.gen, ts |-> fbSlot.ts],
                                         FALSE, fbSlot.blind, TRUE, nextTs)
                         ELSE kcSlot
           IN /\ memLoaded' = TRUE
              /\ memObservedKc' = TRUE
              /\ memSlot' = merged
              /\ kcSlot' = merged
              /\ fbPresent' = FALSE
              /\ fbSlot' = [tok |-> 0, gen |-> 0, ts |-> 0, blind |-> FALSE]
              /\ clock' = nextTs
    /\ UNCHANGED <<serverGrantGen, consumedTokens, keychainLocked, rotPhase,
                   inflightOldTok, inflightNewTok, staleReplayDetected>>

WriteStoreValue(newTok) ==
    LET nextTs == clock + 1 IN
    IF keychainLocked THEN
        LET base == IF fbPresent
                    THEN MergeSlots(memSlot, [tok |-> fbSlot.tok, gen |-> fbSlot.gen, ts |-> fbSlot.ts],
                                    FALSE, fbSlot.blind, TRUE, nextTs)
                    ELSE memSlot
            upd == [tok |-> newTok, gen |-> base.gen + 1, ts |-> nextTs + 1]
        IN /\ fbPresent' = TRUE
           /\ fbSlot' = [tok |-> upd.tok, gen |-> upd.gen, ts |-> upd.ts, blind |-> ~memObservedKc]
           /\ memLoaded' = TRUE
           /\ memSlot' = upd
           /\ clock' = nextTs + 1
           /\ UNCHANGED <<kcSlot, memObservedKc>>
    ELSE
        LET base1 == MergeSlots(kcSlot, memSlot, FALSE, FALSE, FALSE, nextTs)
            base2 == IF fbPresent
                     THEN MergeSlots(base1, [tok |-> fbSlot.tok, gen |-> fbSlot.gen, ts |-> fbSlot.ts],
                                     FALSE, fbSlot.blind, TRUE, nextTs + 1)
                     ELSE base1
            upd == [tok |-> newTok, gen |-> base2.gen + 1, ts |-> nextTs + 2]
        IN /\ kcSlot' = upd
           /\ fbPresent' = FALSE
           /\ fbSlot' = [tok |-> 0, gen |-> 0, ts |-> 0, blind |-> FALSE]
           /\ memLoaded' = TRUE
           /\ memObservedKc' = TRUE
           /\ memSlot' = upd
           /\ clock' = nextTs + 2

BeginRefreshRead ==
    /\ rotPhase = "idle"
    /\ clock + 6 <= MaxClock
    /\ memLoaded
    /\ memSlot.tok > 0
    /\ serverGrantGen > 0
    /\ serverGrantGen <= MaxRotations
    /\ inflightOldTok' = memSlot.tok
    /\ rotPhase' = "read_saved"
    /\ UNCHANGED <<serverGrantGen, consumedTokens, keychainLocked, kcSlot, fbPresent,
                   fbSlot, memLoaded, memObservedKc, memSlot, inflightNewTok,
                   clock, staleReplayDetected>>

ConsumeLocalBeforeSend ==
    /\ rotPhase = "read_saved"
    /\ clock < MaxClock
    /\ WriteStoreValue(0)
    /\ rotPhase' = "cleared_before_send"
    /\ UNCHANGED <<serverGrantGen, consumedTokens, keychainLocked,
                   inflightOldTok, inflightNewTok, staleReplayDetected>>

NetworkFailBeforeSend ==
    /\ rotPhase = "cleared_before_send"
    /\ clock < MaxClock
    /\ WriteStoreValue(inflightOldTok)
    /\ rotPhase' = "idle"
    /\ inflightOldTok' = 0
    /\ UNCHANGED <<serverGrantGen, consumedTokens, keychainLocked,
                   inflightNewTok, staleReplayDetected>>

SendRefreshToGateway ==
    /\ rotPhase = "cleared_before_send"
    /\ IF inflightOldTok \in consumedTokens THEN
           /\ staleReplayDetected' = TRUE
           /\ serverGrantGen' = 0
           /\ rotPhase' = "idle"
           /\ inflightOldTok' = 0
           /\ inflightNewTok' = 0
           /\ UNCHANGED <<consumedTokens, keychainLocked, kcSlot, fbPresent, fbSlot,
                          memLoaded, memObservedKc, memSlot, clock>>
       ELSE
           LET nextTok == serverGrantGen + 1 IN
           /\ consumedTokens' = consumedTokens \cup {inflightOldTok}
           /\ serverGrantGen' = nextTok
           /\ inflightNewTok' = nextTok
           /\ rotPhase' = "received_new"
           /\ UNCHANGED <<keychainLocked, kcSlot, fbPresent, fbSlot, memLoaded,
                          memObservedKc, memSlot, inflightOldTok, clock, staleReplayDetected>>

SaveRenewedToken ==
    /\ rotPhase = "received_new"
    /\ clock < MaxClock
    /\ WriteStoreValue(inflightNewTok)
    /\ rotPhase' = "idle"
    /\ inflightOldTok' = 0
    /\ inflightNewTok' = 0
    /\ UNCHANGED <<serverGrantGen, consumedTokens, keychainLocked, staleReplayDetected>>

CrashAndRestart ==
    /\ clock < MaxClock
    /\ memLoaded' = FALSE
    /\ memObservedKc' = FALSE
    /\ memSlot' = [tok |-> 0, gen |-> 0, ts |-> 0]
    /\ rotPhase' = "idle"
    /\ inflightOldTok' = 0
    /\ inflightNewTok' = 0
    /\ clock' = clock + 1
    /\ UNCHANGED <<serverGrantGen, consumedTokens, keychainLocked,
                   kcSlot, fbPresent, fbSlot, staleReplayDetected>>

IdleStutter ==
    /\ rotPhase = "idle"
    /\ UNCHANGED vars

Next ==
    \/ ToggleKeychainLock
    \/ ReloadStore
    \/ BeginRefreshRead
    \/ ConsumeLocalBeforeSend
    \/ NetworkFailBeforeSend
    \/ SendRefreshToGateway
    \/ SaveRenewedToken
    \/ CrashAndRestart
    \/ IdleStutter

Spec == Init /\ [][Next]_vars

\* --- Safety Invariants ---

InvZeroStaleRefreshReplay ==
    ~staleReplayDetected

InvNoRevokedTokenResurrection ==
    /\ EffectivePersistedSlot.tok \notin consumedTokens
    /\ (memLoaded => memSlot.tok \notin consumedTokens)

InvActiveTokenMatchesServerOrCleared ==
    EffectivePersistedSlot.tok \in {0, serverGrantGen}

=============================================================================
