//! 职责：把两个运行生命周期的取消信号合并为唯一 watch 接收端。
//! 边界与依赖：只依赖 tokio；供 SSH 命令与 pi 子回合共用，不派生进程。
//! 核心不变量：任一明确取消都生效；单方发送端关闭不掩盖另一方后续取消。

use tokio::sync::watch;

pub fn combine_cancel_receivers(
    mut parent_rx: watch::Receiver<bool>,
    mut own_rx: watch::Receiver<bool>,
) -> watch::Receiver<bool> {
    let initial = *parent_rx.borrow() || *own_rx.borrow();
    let (tx, rx) = watch::channel(initial);
    if !initial {
        tokio::spawn(async move {
            tokio::select! {
                () = wait_cancelled(&mut parent_rx) => { tx.send_replace(true); },
                () = wait_cancelled(&mut own_rx) => { tx.send_replace(true); },
                () = tx.closed() => {}
            }
        });
    }
    rx
}

async fn wait_cancelled(receiver: &mut watch::Receiver<bool>) {
    if receiver.wait_for(|cancelled| *cancelled).await.is_err() {
        std::future::pending::<()>().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn closed_source_does_not_hide_the_other_sources_cancellation() {
        let (first, first_rx) = watch::channel(false);
        let (second, second_rx) = watch::channel(false);
        let mut merged = combine_cancel_receivers(first_rx, second_rx);
        drop(first);
        tokio::task::yield_now().await;
        second.send_replace(true);
        tokio::time::timeout(
            std::time::Duration::from_secs(1),
            merged.wait_for(|stop| *stop),
        )
        .await
        .unwrap()
        .unwrap();
    }
}
