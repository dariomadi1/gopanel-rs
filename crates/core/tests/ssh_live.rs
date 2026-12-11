//! In-process SSH integration test.
//!
//! Spins up a minimal russh server on localhost, then exercises the real client
//! transport: host-key pinning, password auth, exec, exit status, and EOF/close.

use gopanel_core::{Host, SshSession};
use russh::server::{self, Auth, ChannelOpenHandle, Msg, Server as _, Session};
use russh::{Channel, ChannelId};
use std::sync::Arc;
use std::time::Duration;

const HOST_KEY: &str = r#"-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW
QyNTUxOQAAACB6jO0hdTvr8dQxUou6Ykf6tHJ6Alg51QeRsDq9OyAsBQAAAJBB693zQevd
8wAAAAtzc2gtZWQyNTUxOQAAACB6jO0hdTvr8dQxUou6Ykf6tHJ6Alg51QeRsDq9OyAsBQ
AAAEBPFYx6gG+fN+zB1TCjZAUOIi5Gu76UkyQf+aaG6Wq47nqM7SF1O+vx1DFSi7piR/q0
cnoCWDnVB5GwOr07ICwFAAAADGdvcGFuZWwtdGVzdAE=
-----END OPENSSH PRIVATE KEY-----
"#;

#[derive(Clone)]
struct TestServer;

struct TestHandler;

impl server::Server for TestServer {
    type Handler = TestHandler;

    fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> TestHandler {
        TestHandler
    }
}

impl server::Handler for TestHandler {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        if user == "tester" && password == "secret" {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(data);
        session.channel_success(channel)?;
        if command == "true" {
            session.exit_status_request(channel, 0)?;
        } else if command == "echo ok" {
            session.data(channel, b"ok\n".to_vec())?;
            session.exit_status_request(channel, 0)?;
        } else {
            session.data(channel, format!("unknown: {command}\n").into_bytes())?;
            session.exit_status_request(channel, 1)?;
        }
        session.eof(channel)?;
        session.close(channel)?;
        Ok(())
    }
}

#[cfg(unix)]
#[tokio::test]
async fn password_exec_roundtrip() {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind test listener");
    let addr = listener.local_addr().expect("listener address");
    let key = russh::keys::decode_secret_key(HOST_KEY, None).expect("test host key");
    let config = Arc::new(server::Config {
        keys: vec![key],
        inactivity_timeout: Some(Duration::from_secs(15)),
        ..Default::default()
    });

    let mut server = TestServer;
    let server_fut = server.run_on_socket(config, &listener);
    tokio::pin!(server_fut);

    let dir = std::env::temp_dir().join(format!(
        "gopanel-live-ssh-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("test dir");
    gopanel_core::ssh::set_store_path(dir.join("test.sqlite"));

    gopanel_core::ssh::set_transport_preference("russh");
    let mut host = Host::new("test", "127.0.0.1", "tester");
    host.port = addr.port();
    host.password = "secret".into();

    let client = async {
        let mut session = SshSession::connect(&host).await.expect("connect");
        let out = session.exec("echo ok").await.expect("exec");
        let fingerprint = session.host_key_fingerprint.clone();
        session.disconnect().await;
        (out, fingerprint)
    };

    let (out, fingerprint) = tokio::select! {
        _ = &mut server_fut => panic!("test SSH server exited unexpectedly"),
        result = client => result,
    };

    assert_eq!(out.stdout, "ok\n");
    assert_eq!(out.exit_code, 0);
    assert!(out.stderr.is_empty());
    assert!(
        fingerprint.starts_with("SHA256:"),
        "fingerprint: {fingerprint}"
    );
    assert!(dir.join("known_hosts").is_file());

    let _ = std::fs::remove_dir_all(&dir);
}
