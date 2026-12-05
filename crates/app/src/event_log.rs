//! 职责：提供有界内存事件重放环形缓冲与预序列化 SSE 帧缓存，支撑零拷贝多客户端广播、`Last-Event-ID` 补发与 `/api/events/replay` 恢复。
//! 边界与依赖：归属 `crates/app`，仅依赖 `kernel::RunEvent`、`tokio::sync::broadcast`、`Arc` 与标准库互斥锁。
//! 核心不变量/约束：`stream_id` 全局严格单调递增；每条事件仅序列化一次 SSE 字节帧并由 `Arc` 共享；游标越界必返回 `resync_required: true`。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use kernel::RunEvent;
use serde::Serialize;
use tokio::sync::broadcast;

pub const EVENT_BROADCAST_CAPACITY: usize = 4096;
pub const EVENT_REPLAY_BUFFER_CAPACITY: usize = 8192;

fn pre_serialize_sse_frame(stream_id: u64, event: &RunEvent) -> Arc<[u8]> {
    let raw = match serde_json::to_string(event) {
        Ok(json_line) => format!("id: {stream_id}\ndata: {json_line}\n\n"),
        Err(err) => format!(": serialize_error {err}\n\n"),
    };
    Arc::from(raw.into_bytes())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SequencedStreamEvent {
    pub stream_id: u64,
    #[serde(flatten)]
    pub event: RunEvent,
    #[serde(skip)]
    sse_frame: Arc<[u8]>,
}

impl SequencedStreamEvent {
    /// Pre-serialized `id: <stream_id>\ndata: <json>\n\n` frame shared across all SSE subscribers.
    pub fn sse_frame(&self) -> &Arc<[u8]> {
        &self.sse_frame
    }
}

pub struct EventSubscription {
    pub backlog: Vec<SequencedStreamEvent>,
    pub shared_backlog: Vec<Arc<SequencedStreamEvent>>,
    pub resync_required: bool,
    pub head_stream_id: u64,
    pub rx: broadcast::Receiver<SequencedStreamEvent>,
    pub shared_rx: broadcast::Receiver<Arc<SequencedStreamEvent>>,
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
    ring: VecDeque<Arc<SequencedStreamEvent>>,
}

pub struct EventReplayLog {
    state: Mutex<ReplayBufferState>,
    tx: broadcast::Sender<SequencedStreamEvent>,
    shared_tx: broadcast::Sender<Arc<SequencedStreamEvent>>,
}

impl Default for EventReplayLog {
    fn default() -> Self {
        Self::new()
    }
}

impl EventReplayLog {
    pub fn new() -> Self {
        let (tx, _rx) = broadcast::channel(EVENT_BROADCAST_CAPACITY);
        let (shared_tx, _shared_rx) = broadcast::channel(EVENT_BROADCAST_CAPACITY);
        Self {
            state: Mutex::new(ReplayBufferState {
                head_stream_id: 0,
                ring: VecDeque::with_capacity(256),
            }),
            tx,
            shared_tx,
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, ReplayBufferState> {
        self.state.lock().unwrap_or_else(|poisoned| {
            tracing::error!(
                code = "APP-050",
                "EventReplayLog mutex was poisoned; recovering replay state"
            );
            poisoned.into_inner()
        })
    }

    pub fn publish(&self, event: RunEvent) -> Arc<SequencedStreamEvent> {
        let mut guard = self.lock_state();
        guard.head_stream_id = guard.head_stream_id.saturating_add(1);
        let stream_id = guard.head_stream_id;
        let sse_frame = pre_serialize_sse_frame(stream_id, &event);
        let shared = Arc::new(SequencedStreamEvent {
            stream_id,
            event,
            sse_frame,
        });
        if guard.ring.len() >= EVENT_REPLAY_BUFFER_CAPACITY {
            guard.ring.pop_front();
        }
        guard.ring.push_back(Arc::clone(&shared));
        // Allocation, replay insertion and both broadcasts share one delivery order.
        let _shared_sent = self.shared_tx.send(Arc::clone(&shared));
        if self.tx.receiver_count() > 0 {
            let _val_sent = self.tx.send((*shared).clone());
        }
        drop(guard);
        shared
    }

    fn slice_shared_since(
        guard: &ReplayBufferState,
        since_stream_id: Option<u64>,
    ) -> (Vec<Arc<SequencedStreamEvent>>, bool) {
        let head = guard.head_stream_id;
        let Some(since) = since_stream_id else {
            return (Vec::new(), false);
        };
        if since == head {
            return (Vec::new(), false);
        }
        if since > head
            || guard
                .ring
                .front()
                .is_none_or(|e| since.saturating_add(1) < e.stream_id)
        {
            return (Vec::new(), true);
        }
        let events = guard
            .ring
            .iter()
            .filter(|entry| entry.stream_id > since)
            .cloned()
            .collect();
        (events, false)
    }

    pub fn subscribe_from(&self, since_stream_id: Option<u64>) -> EventSubscription {
        let guard = self.lock_state();
        let rx = self.tx.subscribe();
        let shared_rx = self.shared_tx.subscribe();
        let (shared_backlog, resync_required) = Self::slice_shared_since(&guard, since_stream_id);
        let backlog = shared_backlog.iter().map(|e| (**e).clone()).collect();
        EventSubscription {
            backlog,
            shared_backlog,
            resync_required,
            head_stream_id: guard.head_stream_id,
            rx,
            shared_rx,
        }
    }

    pub fn replay(
        &self,
        run_id: Option<&str>,
        since_seq: Option<u64>,
        since_stream_id: Option<u64>,
    ) -> EventReplayBatch {
        let guard = self.lock_state();
        let head = guard.head_stream_id;
        if let Some(target_run_id) = run_id.map(str::trim).filter(|s| !s.is_empty()) {
            let after_seq = since_seq.unwrap_or(0);
            let run_events: Vec<&Arc<SequencedStreamEvent>> = guard
                .ring
                .iter()
                .filter(|entry| entry.event.run_id() == Some(target_run_id))
                .collect();
            let min_seq = run_events.iter().filter_map(|e| e.event.seq()).min();
            let max_seq = run_events.iter().filter_map(|e| e.event.seq()).max();
            let can_fill = matches!(
                (min_seq, max_seq),
                (Some(f), Some(l)) if after_seq <= l && after_seq.saturating_add(1) >= f
            );
            if !can_fill {
                return EventReplayBatch {
                    events: Vec::new(),
                    resync_required: true,
                    head_stream_id: head,
                };
            }
            return EventReplayBatch {
                events: run_events
                    .into_iter()
                    .filter(|entry| entry.event.seq().is_some_and(|s| s > after_seq))
                    .map(|entry| (**entry).clone())
                    .collect(),
                resync_required: false,
                head_stream_id: head,
            };
        }
        let (shared_events, resync_required) = Self::slice_shared_since(&guard, since_stream_id);
        EventReplayBatch {
            events: shared_events.into_iter().map(|e| (*e).clone()).collect(),
            resync_required,
            head_stream_id: head,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::RunDeltaPayload;

    fn delta_event(run_id: &str, seq: u64) -> RunEvent {
        RunEvent::Delta(RunDeltaPayload {
            run_id: run_id.to_string(),
            conversation_id: "conv-ce08".to_string(),
            message_id: "msg-ce08".to_string(),
            delta: format!("chunk-{seq}"),
            seq: Some(seq),
        })
    }

    #[test]
    fn ce08_replay_marks_resync_required_when_since_seq_exceeds_max_seq_across_windows() {
        for (first_seq, max_seq) in [(1_u64, 1_u64), (1, 5), (4, 9), (12, 20)] {
            let log = EventReplayLog::new();
            for seq in first_seq..=max_seq {
                let published = log.publish(delta_event("run-target", seq));
                let frame = std::str::from_utf8(published.sse_frame()).expect("utf8 sse frame");
                assert!(frame.starts_with(&format!("id: {}\ndata: ", published.stream_id)));
                assert!(frame.ends_with("\n\n"));
            }
            log.publish(delta_event("run-other", max_seq + 10));

            let mut probe_seqs: Vec<u64> = (0..=(max_seq + 6)).collect();
            probe_seqs.push(u64::MAX);

            for since in probe_seqs {
                let batch = log.replay(Some("run-target"), Some(since), None);
                let continuous = since <= max_seq && since.saturating_add(1) >= first_seq;
                assert_eq!(batch.resync_required, !continuous);
                if continuous {
                    let expected: Vec<u64> = ((since + 1)..=max_seq).collect();
                    let actual: Vec<u64> = batch
                        .events
                        .iter()
                        .map(|e| e.event.seq().expect("seq"))
                        .collect();
                    assert_eq!(actual, expected);
                } else {
                    assert!(batch.events.is_empty());
                }
            }
        }
    }
}
