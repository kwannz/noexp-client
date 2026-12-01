//! Bounded in-memory event replay log backing SSE `Last-Event-ID` reconnect replay
//! and explicit `/api/events/replay` gap recovery (Card 1.2 / M4).

use std::collections::VecDeque;
use std::sync::Mutex;

use kernel::RunEvent;
use serde::Serialize;
use tokio::sync::broadcast;

/// Live broadcast channel capacity expanded to 4096 (Card 3.5) to eliminate transient
/// `RecvError::Lagged` flashes under concurrent sub-runs and high-frequency terminal streams,
/// while still bounding memory and falling back to replay/resync on extreme slow subscribers.
pub const EVENT_BROADCAST_CAPACITY: usize = 4096;

/// Bounded ring-buffer capacity for reconnect and sequence-gap replay.
pub const EVENT_REPLAY_BUFFER_CAPACITY: usize = 8192;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SequencedStreamEvent {
    pub stream_id: u64,
    #[serde(flatten)]
    pub event: RunEvent,
}

pub struct EventSubscription {
    pub backlog: Vec<SequencedStreamEvent>,
    pub resync_required: bool,
    pub head_stream_id: u64,
    pub rx: broadcast::Receiver<SequencedStreamEvent>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventReplayBatch {
    pub events: Vec<SequencedStreamEvent>,
    pub resync_required: bool,
    pub head_stream_id: u64,
}

struct ReplayBufferState {
    head_stream_id: u64,
    ring: VecDeque<SequencedStreamEvent>,
}

pub struct EventReplayLog {
    state: Mutex<ReplayBufferState>,
    tx: broadcast::Sender<SequencedStreamEvent>,
}

impl Default for EventReplayLog {
    fn default() -> Self {
        Self::new()
    }
}

impl EventReplayLog {
    pub fn new() -> Self {
        let (tx, _rx) = broadcast::channel(EVENT_BROADCAST_CAPACITY);
        Self {
            state: Mutex::new(ReplayBufferState {
                head_stream_id: 0,
                ring: VecDeque::with_capacity(256),
            }),
            tx,
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, ReplayBufferState> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                tracing::error!(
                    code = "APP-050",
                    "EventReplayLog mutex was poisoned; recovering replay state"
                );
                poisoned.into_inner()
            }
        }
    }

    /// Assigns a monotonic stream ID, records the event in the bounded replay ring,
    /// and broadcasts it to all live subscribers atomically under the buffer lock.
    pub fn publish(&self, event: RunEvent) -> SequencedStreamEvent {
        let mut guard = self.lock_state();
        guard.head_stream_id = guard.head_stream_id.saturating_add(1);
        let item = SequencedStreamEvent {
            stream_id: guard.head_stream_id,
            event,
        };
        if guard.ring.len() >= EVENT_REPLAY_BUFFER_CAPACITY {
            guard.ring.pop_front();
        }
        guard.ring.push_back(item.clone());
        if let Err(err) = self.tx.send(item.clone()) {
            tracing::debug!(
                code = "APP-001",
                stream_id = item.stream_id,
                error = %err,
                "Recorded event in replay buffer with no active live SSE subscribers"
            );
        }
        item
    }

    /// Subscribes to live events while atomically snapshotting any missed events since
    /// `since_stream_id` (from SSE `Last-Event-ID` or `?since_seq=` / `?since_id=`).
    pub fn subscribe_from(&self, since_stream_id: Option<u64>) -> EventSubscription {
        let guard = self.lock_state();
        let rx = self.tx.subscribe();
        let head = guard.head_stream_id;

        let Some(since) = since_stream_id else {
            return EventSubscription {
                backlog: Vec::new(),
                resync_required: false,
                head_stream_id: head,
                rx,
            };
        };

        if since == head {
            return EventSubscription {
                backlog: Vec::new(),
                resync_required: false,
                head_stream_id: head,
                rx,
            };
        }

        if since > head {
            return EventSubscription {
                backlog: Vec::new(),
                resync_required: true,
                head_stream_id: head,
                rx,
            };
        }

        let oldest_available = guard.ring.front().map(|entry| entry.stream_id);
        let can_replay_continuously = match oldest_available {
            Some(oldest) => since.saturating_add(1) >= oldest,
            None => false,
        };

        if !can_replay_continuously {
            return EventSubscription {
                backlog: Vec::new(),
                resync_required: true,
                head_stream_id: head,
                rx,
            };
        }

        let backlog: Vec<SequencedStreamEvent> = guard
            .ring
            .iter()
            .filter(|entry| entry.stream_id > since)
            .cloned()
            .collect();

        EventSubscription {
            backlog,
            resync_required: false,
            head_stream_id: head,
            rx,
        }
    }

    /// Returns missed events for an explicit replay request (`/api/events/replay`).
    /// Supports filtering by `(run_id, since_seq)` for per-run sequence gaps or global `since_stream_id`.
    pub fn replay(
        &self,
        run_id: Option<&str>,
        since_seq: Option<u64>,
        since_stream_id: Option<u64>,
    ) -> EventReplayBatch {
        let guard = self.lock_state();
        let head = guard.head_stream_id;

        if let Some(target_run_id) = run_id.map(str::trim).filter(|s| !s.is_empty()) {
            let after_seq = match since_seq {
                Some(seq) => seq,
                None => 0,
            };
            let run_events: Vec<SequencedStreamEvent> = guard
                .ring
                .iter()
                .filter(|entry| entry.event.run_id() == Some(target_run_id))
                .cloned()
                .collect();

            if run_events.is_empty() {
                return EventReplayBatch {
                    events: Vec::new(),
                    resync_required: true,
                    head_stream_id: head,
                };
            }

            let min_seq = run_events.iter().filter_map(|e| e.event.seq()).min();
            let can_fill = match min_seq {
                Some(first_seq) => after_seq.saturating_add(1) >= first_seq,
                None => false,
            };
            if !can_fill {
                return EventReplayBatch {
                    events: Vec::new(),
                    resync_required: true,
                    head_stream_id: head,
                };
            }

            let missed: Vec<SequencedStreamEvent> = run_events
                .into_iter()
                .filter(|entry| entry.event.seq().is_some_and(|s| s > after_seq))
                .collect();
            return EventReplayBatch {
                events: missed,
                resync_required: false,
                head_stream_id: head,
            };
        }

        let Some(since) = since_stream_id else {
            return EventReplayBatch {
                events: Vec::new(),
                resync_required: false,
                head_stream_id: head,
            };
        };
        if since == head {
            return EventReplayBatch {
                events: Vec::new(),
                resync_required: false,
                head_stream_id: head,
            };
        }
        if since > head {
            return EventReplayBatch {
                events: Vec::new(),
                resync_required: true,
                head_stream_id: head,
            };
        }
        let oldest_available = guard.ring.front().map(|entry| entry.stream_id);
        let can_replay = match oldest_available {
            Some(oldest) => since.saturating_add(1) >= oldest,
            None => false,
        };
        if !can_replay {
            return EventReplayBatch {
                events: Vec::new(),
                resync_required: true,
                head_stream_id: head,
            };
        }
        let missed: Vec<SequencedStreamEvent> = guard
            .ring
            .iter()
            .filter(|entry| entry.stream_id > since)
            .cloned()
            .collect();
        EventReplayBatch {
            events: missed,
            resync_required: false,
            head_stream_id: head,
        }
    }
}
