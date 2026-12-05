------------------------------ MODULE EventReplayDelivery ------------------------------
(*
 * 职责：建模 EventReplayLog 环形缓冲淘汰、SSE Last-Event-ID 断线重连、useRunStore 单调序号校验与 Phase 6 终态前刷盘屏障（flush-before-terminal）。
 * 边界与依赖：对应 crates/app/src/event_log.rs、crates/app/src/pi/sequencer.rs、crates/app/src/pi/turn_exec.rs 与 src/core/runStore.ts。
 * 核心不变量：零静默丢包（乱序/断档必触发回放或全量重同步）、终态不可逆、Done 到达客户端后重载 SQLite 绝不读到陈旧半截消息。
 *)
EXTENDS Naturals, Sequences, FiniteSets, TLC

CONSTANTS RingCap, MaxChunks

ASSUME RingCap \in Nat \ {0} /\ MaxChunks \in Nat \ {0}

VARIABLES
    producedSeq,
    streamedChunks,
    persistedChunks,
    flushedBeforeTerminal,
    producerClosed,
    headStreamId,
    ring,
    clientSeq,
    clientStreamId,
    clientTerminal,
    clientNeedsResync,
    reloadedChunks

vars == <<
    producedSeq, streamedChunks, persistedChunks, flushedBeforeTerminal,
    producerClosed, headStreamId, ring, clientSeq, clientStreamId,
    clientTerminal, clientNeedsResync, reloadedChunks
>>

EventKinds == {"delta", "phase_completed", "done"}

AppendBounded(q, item) ==
    IF Len(q) >= RingCap THEN Append(SubSeq(q, 2, Len(q)), item) ELSE Append(q, item)

TypeOK ==
    /\ producedSeq \in 0..(MaxChunks + 2)
    /\ streamedChunks \in 0..MaxChunks
    /\ persistedChunks \in 0..MaxChunks
    /\ persistedChunks <= streamedChunks
    /\ flushedBeforeTerminal \in BOOLEAN
    /\ producerClosed \in BOOLEAN
    /\ headStreamId \in 0..(MaxChunks + 2)
    /\ Len(ring) <= RingCap
    /\ clientSeq \in 0..(MaxChunks + 2)
    /\ clientStreamId \in 0..(MaxChunks + 2)
    /\ clientTerminal \in BOOLEAN
    /\ clientNeedsResync \in BOOLEAN
    /\ reloadedChunks \in 0..MaxChunks

Init ==
    /\ producedSeq = 0
    /\ streamedChunks = 0
    /\ persistedChunks = 0
    /\ flushedBeforeTerminal = FALSE
    /\ producerClosed = FALSE
    /\ headStreamId = 0
    /\ ring = <<>>
    /\ clientSeq = 0
    /\ clientStreamId = 0
    /\ clientTerminal = FALSE
    /\ clientNeedsResync = FALSE
    /\ reloadedChunks = 0

EmitDelta ==
    /\ ~producerClosed
    /\ ~flushedBeforeTerminal
    /\ streamedChunks < MaxChunks
    /\ LET nextSeq == producedSeq + 1
           nextSid == headStreamId + 1
           ev == [streamId |-> nextSid, seq |-> nextSeq, kind |-> "delta"]
       IN /\ producedSeq' = nextSeq
          /\ streamedChunks' = streamedChunks + 1
          /\ headStreamId' = nextSid
          /\ ring' = AppendBounded(ring, ev)
          /\ UNCHANGED <<persistedChunks, flushedBeforeTerminal, producerClosed,
                         clientSeq, clientStreamId, clientTerminal, clientNeedsResync, reloadedChunks>>

BackgroundPersist ==
    /\ persistedChunks < streamedChunks
    /\ persistedChunks' = persistedChunks + 1
    /\ UNCHANGED <<producedSeq, streamedChunks, flushedBeforeTerminal, producerClosed,
                   headStreamId, ring, clientSeq, clientStreamId, clientTerminal,
                   clientNeedsResync, reloadedChunks>>

FlushBeforeTerminal ==
    /\ ~producerClosed
    /\ ~flushedBeforeTerminal
    /\ persistedChunks' = streamedChunks
    /\ flushedBeforeTerminal' = TRUE
    /\ UNCHANGED <<producedSeq, streamedChunks, producerClosed, headStreamId, ring,
                   clientSeq, clientStreamId, clientTerminal, clientNeedsResync, reloadedChunks>>

EmitTerminalDone ==
    /\ ~producerClosed
    /\ flushedBeforeTerminal
    /\ LET s1 == producedSeq + 1
           s2 == producedSeq + 2
           id1 == headStreamId + 1
           id2 == headStreamId + 2
           ev1 == [streamId |-> id1, seq |-> s1, kind |-> "phase_completed"]
           ev2 == [streamId |-> id2, seq |-> s2, kind |-> "done"]
       IN /\ producedSeq' = s2
          /\ headStreamId' = id2
          /\ producerClosed' = TRUE
          /\ ring' = AppendBounded(AppendBounded(ring, ev1), ev2)
          /\ UNCHANGED <<streamedChunks, persistedChunks, flushedBeforeTerminal,
                         clientSeq, clientStreamId, clientTerminal, clientNeedsResync, reloadedChunks>>

ClientDeliverLive ==
    /\ Len(ring) > 0
    /\ \E i \in 1..Len(ring) :
        LET ev == ring[i] IN
        IF ev.seq <= clientSeq THEN
            UNCHANGED vars
        ELSE IF ev.seq > clientSeq + 1 THEN
            /\ clientNeedsResync' = TRUE
            /\ UNCHANGED <<producedSeq, streamedChunks, persistedChunks, flushedBeforeTerminal,
                           producerClosed, headStreamId, ring, clientSeq, clientStreamId,
                           clientTerminal, reloadedChunks>>
        ELSE
            LET nowTerm == clientTerminal \/ (ev.kind \in {"phase_completed", "done"}) IN
            /\ clientSeq' = ev.seq
            /\ clientStreamId' = ev.streamId
            /\ clientTerminal' = nowTerm
            /\ reloadedChunks' = IF nowTerm THEN persistedChunks ELSE reloadedChunks
            /\ UNCHANGED <<producedSeq, streamedChunks, persistedChunks, flushedBeforeTerminal,
                           producerClosed, headStreamId, ring, clientNeedsResync>>

CanReplayFromRing ==
    /\ Len(ring) > 0
    /\ clientSeq <= ring[Len(ring)].seq
    /\ clientSeq + 1 >= ring[1].seq

ClientReplayFromRing ==
    /\ (clientNeedsResync \/ clientSeq < producedSeq)
    /\ IF CanReplayFromRing THEN
           LET maxEv == ring[Len(ring)]
               hasTerm == \E j \in 1..Len(ring) :
                            ring[j].seq > clientSeq /\ ring[j].kind \in {"phase_completed", "done"}
               nowTerm == clientTerminal \/ hasTerm
           IN /\ clientSeq' = maxEv.seq
              /\ clientStreamId' = maxEv.streamId
              /\ clientTerminal' = nowTerm
              /\ clientNeedsResync' = FALSE
              /\ reloadedChunks' = IF nowTerm THEN persistedChunks ELSE reloadedChunks
              /\ UNCHANGED <<producedSeq, streamedChunks, persistedChunks,
                             flushedBeforeTerminal, producerClosed, headStreamId, ring>>
       ELSE
           /\ clientNeedsResync' = TRUE
           /\ UNCHANGED <<producedSeq, streamedChunks, persistedChunks, flushedBeforeTerminal,
                          producerClosed, headStreamId, ring, clientSeq, clientStreamId,
                          clientTerminal, reloadedChunks>>

ClientFullSnapshotResync ==
    /\ clientNeedsResync
    /\ clientSeq' = producedSeq
    /\ clientStreamId' = headStreamId
    /\ clientTerminal' = producerClosed
    /\ clientNeedsResync' = FALSE
    /\ reloadedChunks' = IF producerClosed THEN persistedChunks ELSE streamedChunks
    /\ UNCHANGED <<producedSeq, streamedChunks, persistedChunks,
                   flushedBeforeTerminal, producerClosed, headStreamId, ring>>

ClientReloadAfterDone ==
    /\ clientTerminal
    /\ reloadedChunks' = persistedChunks
    /\ UNCHANGED <<producedSeq, streamedChunks, persistedChunks, flushedBeforeTerminal,
                   producerClosed, headStreamId, ring, clientSeq, clientStreamId,
                   clientTerminal, clientNeedsResync>>

StutterWhenSettled ==
    /\ producerClosed
    /\ clientTerminal
    /\ ~clientNeedsResync
    /\ clientSeq = producedSeq
    /\ reloadedChunks = streamedChunks
    /\ UNCHANGED vars

Next ==
    \/ EmitDelta
    \/ BackgroundPersist
    \/ FlushBeforeTerminal
    \/ EmitTerminalDone
    \/ ClientDeliverLive
    \/ ClientReplayFromRing
    \/ ClientFullSnapshotResync
    \/ ClientReloadAfterDone
    \/ StutterWhenSettled

Spec == Init /\ [][Next]_vars

\* --- Safety Invariants ---

InvMonotonicSeq ==
    /\ clientSeq <= producedSeq
    /\ clientStreamId <= headStreamId
    /\ \A i \in 1..Len(ring) :
        i > 1 => (ring[i].seq = ring[i - 1].seq + 1 /\ ring[i].streamId = ring[i - 1].streamId + 1)

InvFlushBeforeTerminal ==
    producerClosed => (flushedBeforeTerminal /\ persistedChunks = streamedChunks)

InvZeroStaleReloadAfterDone ==
    clientTerminal => (producerClosed /\ persistedChunks = streamedChunks /\ reloadedChunks = streamedChunks)

InvNoSilentLoss ==
    (clientTerminal /\ ~clientNeedsResync) => (reloadedChunks = streamedChunks)


\* Reachability probes: the verifier requires a counterexample to each Never* invariant.
WitnessNonemptyTerminal == clientTerminal /\ reloadedChunks > 0
NeverNonemptyTerminal == ~WitnessNonemptyTerminal
WitnessPartialPersistence == persistedChunks > 0 /\ persistedChunks < streamedChunks
NeverPartialPersistence == ~WitnessPartialPersistence
WitnessRingEviction == Len(ring) > 0 /\ ring[1].seq > 1
NeverRingEviction == ~WitnessRingEviction
WitnessGapDetected == clientNeedsResync /\ clientSeq < producedSeq
NeverGapDetected == ~WitnessGapDetected
WitnessRecoveredAfterEviction == Len(ring) > 0 /\ ring[1].seq > 1 /\ ~clientNeedsResync /\ clientSeq = producedSeq
NeverRecoveredAfterEviction == ~WitnessRecoveredAfterEviction
=============================================================================
