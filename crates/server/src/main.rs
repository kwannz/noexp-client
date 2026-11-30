#[tokio::main]
async fn main() {
    let db_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "prism_workspace.db".to_string());
    if let Err(err) = server::init_context(&db_path) {
        eprintln!("noexp server failed to initialize: {err}");
        std::process::exit(1);
    }
}
