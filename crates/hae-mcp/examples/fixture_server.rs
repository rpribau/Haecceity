//! Fixture MCP server over stdio, used by the integration tests.

#[path = "../tests/common/fixture.rs"]
mod fixture;

use rmcp::ServiceExt;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let service = fixture::Fixture::default()
        .serve(rmcp::transport::stdio())
        .await
        .expect("serve");
    let _ = service.waiting().await;
}
