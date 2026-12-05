//! 职责：PE10-COUNTERS-01 核验真实续传的饱和用量及超窗或聚合。
//! 边界与依赖：复用真实 HTTP/SSE 对端，生产模型调用入口保持原样。
//! 核心不变量：最多四次请求，逐次用量保留，累计不回绕，早期超窗不被末轮覆盖。

use super::*;
use proptest::prelude::*;

async fn check_rounds(usages: Vec<[u32; 3]>) {
    let seen = Arc::new(Mutex::new(0));
    let count = seen.clone();
    let replies = usages.clone();
    let (port, shutdown) = spawn_mock_http_server(true, move |_, mut socket| {
        let count = count.clone();
        let replies = replies.clone();
        async move {
            let index = {
                let mut n = count.lock().unwrap();
                let i = *n;
                *n += 1;
                i
            };
            let last = index + 1 == replies.len();
            reply(
                &mut socket,
                &format!("m{index}"),
                "中👩‍💻é",
                if last { "completed" } else { "incomplete" },
                if last {
                    None
                } else {
                    Some("max_output_tokens")
                },
                replies[index],
            )
            .await;
        }
    })
    .await;
    let client = HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).unwrap();
    let cfg = http_config();
    let (_tx, mut rx) = watch::channel(false);
    let output = client
        .stream_turn(request(&cfg, &[], &[]), &mut rx, &|_, _| {})
        .await
        .unwrap();
    let sum = |column: usize| {
        usages
            .iter()
            .map(|u| u64::from(u[column]))
            .sum::<u64>()
            .min(u64::from(u32::MAX)) as u32
    };
    assert_eq!(output.reported_usage.prompt_tokens, Some(sum(0)));
    assert_eq!(output.reported_usage.completion_tokens, Some(sum(1)));
    assert_eq!(output.reported_usage.total_tokens, Some(sum(2)));
    assert_eq!(
        output.context_overflow,
        usages.iter().any(|u| u[0] > 1_050_000)
    );
    assert_eq!(output.request_usages.len(), usages.len());
    assert_eq!(output.content, "中👩‍💻é".repeat(usages.len()));
    assert_eq!(*seen.lock().unwrap(), usages.len());
    shutdown.send(()).unwrap();
}

#[tokio::test]
async fn max_continuations_saturate_and_keep_earlier_overflow() {
    check_rounds(vec![
        [u32::MAX, u32::MAX, u32::MAX],
        [1, 2, 3],
        [5, 6, 11],
        [0, 0, 0],
    ])
    .await;
}

#[test]
fn arbitrary_continuations_match_wide_arithmetic_and_boolean_union() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: 512,
        failure_persistence: None,
        ..Default::default()
    });
    runner
        .run(&prop::collection::vec(any::<[u32; 3]>(), 1..=4), |usages| {
            runtime.block_on(check_rounds(usages));
            Ok(())
        })
        .unwrap();
}
