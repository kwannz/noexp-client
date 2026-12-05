//! 职责：限制 CLI 事件与输出缓冲，独立推进异步 stdout 写入。
//! 边界与依赖：仅序列化运行事件及写字节；调用方持续负责 stdin、取消和资源回收。
//! 核心不变量：不丢弃事件后继续声称成功；满缓冲明确失败；写入 future 保留部分帧进度。

use std::sync::Arc;

use kernel::{AppError, AppResult, EventSink, RunEvent};
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, watch, OwnedSemaphorePermit, Semaphore};

const CAPACITY: usize = 1024;
const MAX_BUFFER_BYTES: usize = 4_194_304;
const MAX_FRAME_BYTES: usize = 1_048_576;

pub(super) struct Buffered<T> {
    pub value: T,
    _budget: OwnedSemaphorePermit,
}

struct BoundedQueue<T> {
    sender: mpsc::Sender<Buffered<T>>,
    budget: Arc<Semaphore>,
}

impl<T> BoundedQueue<T> {
    fn channel() -> (Self, mpsc::Receiver<Buffered<T>>) {
        let (sender, receiver) = mpsc::channel(CAPACITY);
        (
            Self {
                sender,
                budget: Arc::new(Semaphore::new(MAX_BUFFER_BYTES)),
            },
            receiver,
        )
    }

    fn push(&self, value: T, bytes: usize) -> AppResult<()> {
        if bytes > MAX_FRAME_BYTES {
            return Err(AppError::InvalidInput(
                "CLI frame exceeds 1 MiB; reply stopped".into(),
            ));
        }
        let bytes = u32::try_from(bytes).map_err(|_| output_overflow())?;
        let budget = Arc::clone(&self.budget)
            .try_acquire_many_owned(bytes)
            .map_err(|_| output_overflow())?;
        self.sender
            .try_send(Buffered {
                value,
                _budget: budget,
            })
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => output_overflow(),
                mpsc::error::TrySendError::Closed(_) => {
                    AppError::Internal("CLI output reader closed".into())
                }
            })
    }
}

pub(super) struct ChannelSink {
    events: BoundedQueue<RunEvent>,
    failed: watch::Sender<Option<String>>,
}

impl ChannelSink {
    pub fn channel() -> (
        Self,
        mpsc::Receiver<Buffered<RunEvent>>,
        watch::Receiver<Option<String>>,
    ) {
        let (events, receiver) = BoundedQueue::channel();
        let (failed, failure) = watch::channel(None);
        (Self { events, failed }, receiver, failure)
    }
}

impl EventSink for ChannelSink {
    fn emit(&self, event: RunEvent) {
        if self.events.sender.is_closed() {
            tracing::debug!(module = "CLI", "CLI event reader has closed");
            return;
        }
        let result = serde_json::to_vec(&event)
            .map_err(AppError::from)
            .and_then(|bytes| self.events.push(event, bytes.len()));
        if let Err(error) = result {
            self.failed.send_replace(Some(error.to_string()));
        }
    }
}

pub(super) struct OutputQueue(BoundedQueue<Vec<u8>>);

impl OutputQueue {
    pub fn channel() -> (Self, mpsc::Receiver<Buffered<Vec<u8>>>) {
        let (sender, receiver) = BoundedQueue::channel();
        (Self(sender), receiver)
    }

    pub fn json(&self, value: &impl serde::Serialize) -> AppResult<()> {
        let mut bytes = serde_json::to_vec(value)?;
        bytes.push(b'\n');
        self.bytes(bytes)
    }

    pub fn bytes(&self, bytes: Vec<u8>) -> AppResult<()> {
        let size = bytes.len();
        self.0.push(bytes, size)
    }
}

fn output_overflow() -> AppError {
    AppError::Internal(
        "Output is not being consumed; the reply was stopped at the output buffer limit".into(),
    )
}

pub(super) async fn write_queue<W: AsyncWrite + Unpin>(
    mut writer: W,
    mut receiver: mpsc::Receiver<Buffered<Vec<u8>>>,
) -> AppResult<()> {
    while let Some(bytes) = receiver.recv().await {
        writer.write_all(&bytes.value).await?;
        writer.flush().await?;
    }
    Ok(())
}
