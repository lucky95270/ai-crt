use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use ai_crt_protocol::HostKeyPolicy;
use ai_crt_ssh::{SshConnection, SshError, SshPrivateKey, SshTarget, TerminalEvent};
use russh::keys::{Algorithm, PrivateKey};
use russh::server::{Auth, Msg, Server as _, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId};
use tokio::net::TcpListener;
use tokio::time::timeout;

#[derive(Clone, Default)]
struct EchoServer;

impl russh::server::Server for EchoServer {
    type Handler = EchoSession;

    fn new_client(&mut self, _: Option<SocketAddr>) -> Self::Handler {
        EchoSession
    }
}

struct EchoSession;

impl russh::server::Handler for EchoSession {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if user == "tester" && password == "correct-password" {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        _key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        Ok(if user == "tester" {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: russh::server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        _channel: ChannelId,
        _term: &str,
        _col_width: u32,
        _row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.request_success();
        Ok(())
    }

    async fn shell_request(
        &mut self,
        _channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.request_success();
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        _channel: ChannelId,
        _col_width: u32,
        _row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.request_success();
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.data(channel, data.to_vec())?;
        Ok(())
    }
}

fn target(port: u16, password: &str) -> SshTarget {
    SshTarget {
        host: "127.0.0.1".to_owned(),
        port,
        username: "tester".to_owned(),
        password: password.to_owned(),
        private_key: None,
        terminal: "xterm-256color".to_owned(),
        cols: 100,
        rows: 30,
        host_key_policy: HostKeyPolicy::TrustOnFirstUse,
        expected_fingerprint: None,
    }
}

#[tokio::test]
async fn connects_authenticates_streams_and_disconnects() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let mut config = russh::server::Config::default();
    config.auth_rejection_time = Duration::ZERO;
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    config.keys =
        vec![PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("generate host key")];
    let mut server = EchoServer;
    let server = server.run_on_socket(Arc::new(config), &listener);
    let handle = server.handle();
    let server_result = timeout(Duration::from_secs(15), async {
        let test = async {
            let connection = timeout(
                Duration::from_secs(5),
                SshConnection::connect(target(port, "correct-password")),
            )
            .await
            .expect("connect timed out")
            .expect("connect failed");

            assert!(connection.host_fingerprint.starts_with("SHA256:"));
            connection
                .writer
                .send_data(bytes::Bytes::from_static(b"echo-from-client"))
                .await
                .expect("send terminal input");
            connection.writer.resize(132, 43).await.expect("resize PTY");

            let mut reader = connection.reader;
            let expected = b"echo-from-client";
            let mut received = Vec::new();
            timeout(Duration::from_secs(5), async {
                while !received
                    .windows(expected.len())
                    .any(|window| window == expected)
                {
                    let Some(event) = reader.next_event().await else {
                        break;
                    };
                    match event {
                        TerminalEvent::Data(data) => received.extend_from_slice(&data),
                        TerminalEvent::ExtendedData { data, .. } => {
                            received.extend_from_slice(&data);
                        }
                        TerminalEvent::Eof | TerminalEvent::Closed => break,
                        TerminalEvent::ExitStatus(_) | TerminalEvent::ExitSignal { .. } => {}
                    }
                }
            })
            .await
            .expect("echo timed out");
            assert!(
                received
                    .windows(expected.len())
                    .any(|window| window == expected),
                "server did not echo terminal data"
            );

            reader.disconnect().await.expect("disconnect");
            handle.shutdown("test complete".into());
        };
        let (server_result, ()) = tokio::join!(server, test);
        server_result
    })
    .await
    .expect("server shutdown timed out");
    server_result.expect("server returned an error");
}

#[tokio::test]
async fn rejects_wrong_password_and_host_key_mismatch() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let mut config = russh::server::Config::default();
    config.auth_rejection_time = Duration::ZERO;
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    config.keys =
        vec![PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("generate host key")];
    let mut server = EchoServer;
    let server = server.run_on_socket(Arc::new(config), &listener);
    let handle = server.handle();
    let server_result = timeout(Duration::from_secs(15), async {
        let test = async {
            let wrong_password = SshConnection::connect(target(port, "wrong-password"))
                .await
                .err()
                .expect("wrong password must fail");
            assert!(matches!(wrong_password, SshError::AuthenticationFailed));

            let mut strict = target(port, "correct-password");
            strict.host_key_policy = HostKeyPolicy::Strict;
            strict.expected_fingerprint = Some("SHA256:definitely-wrong".to_owned());
            let mismatch = SshConnection::connect(strict)
                .await
                .err()
                .expect("wrong host key must fail");
            assert!(matches!(mismatch, SshError::HostKeyMismatch { .. }));

            handle.shutdown("test complete".into());
        };
        let (server_result, ()) = tokio::join!(server, test);
        server_result
    })
    .await
    .expect("server shutdown timed out");
    server_result.expect("server returned an error");
}

#[tokio::test]
async fn authenticates_with_an_openssh_private_key() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let mut config = russh::server::Config::default();
    config.auth_rejection_time = Duration::ZERO;
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    config.keys =
        vec![PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("generate host key")];
    let client_key =
        PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("generate client key");
    let pem = client_key
        .to_openssh(russh::keys::ssh_key::LineEnding::LF)
        .expect("encode client key")
        .to_string();

    let mut server = EchoServer;
    let server = server.run_on_socket(Arc::new(config), &listener);
    let handle = server.handle();
    let server_result = timeout(Duration::from_secs(15), async {
        let test = async {
            let mut target = target(port, "");
            target.private_key = Some(SshPrivateKey {
                pem,
                passphrase: None,
            });
            let connection = SshConnection::connect(target)
                .await
                .expect("public-key authentication should succeed");
            assert!(connection.host_fingerprint.starts_with("SHA256:"));
            let mut reader = connection.reader;
            reader.disconnect().await.expect("disconnect");
            handle.shutdown("test complete".into());
        };
        let (server_result, ()) = tokio::join!(server, test);
        server_result
    })
    .await
    .expect("server shutdown timed out");
    server_result.expect("server returned an error");
}
