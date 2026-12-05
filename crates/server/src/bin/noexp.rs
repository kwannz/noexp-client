//! 职责：启动 noexp CLI 的 Tokio 运行时并返回可脚本化的退出码。
//! 边界与依赖：全部参数、应用生命周期和协议交给 server::cli。
//! 核心不变量：不派生进程；应用先清理，再限时关闭等待 stdin 的后台读取线程。

use std::io::Write;
use std::process::ExitCode;
use std::time::Duration;

fn main() -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            let _written = writeln!(std::io::stderr(), "Cannot start noexp: {err}");
            return ExitCode::FAILURE;
        }
    };
    let code = runtime.block_on(server::cli::main_entry(std::env::args().skip(1)));
    runtime.shutdown_timeout(Duration::from_secs(1));
    ExitCode::from(code)
}
