//! Alone in its own test binary: it changes the process environment.

use macrovix_ai_core::{AiBudget, AiCompletionRequest, ProviderAdapter};
use macrovix_ai_transport::LoopbackAdapter;
use macrovix_protocol::ai::AiMode;
use std::net::TcpListener;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

#[test]
fn an_environment_proxy_is_ignored() {
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    proxy.set_nonblocking(true).unwrap();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_url = format!("http://{}", proxy.local_addr().unwrap());
    // SAFETY: the only test in this binary, before any thread is started.
    unsafe {
        for name in ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
            std::env::set_var(name, &proxy_url);
        }
        std::env::remove_var("NO_PROXY");
        std::env::remove_var("no_proxy");
    }
    let endpoint = format!("http://{}", server.local_addr().unwrap());
    let adapter = LoopbackAdapter::new(&endpoint, "m", Duration::from_millis(500)).unwrap();
    let request = AiCompletionRequest::new("ais-1", AiMode::Ask, "p", None).unwrap();
    let _ = adapter.stream(
        &request,
        &mut AiBudget::default_offline(),
        &AtomicBool::new(false),
        &mut |_| {},
    );
    server.set_nonblocking(true).unwrap();
    assert!(server.accept().is_ok(), "the server is reached directly");
    assert!(proxy.accept().is_err(), "nothing goes to the proxy");
}
