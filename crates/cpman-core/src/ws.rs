//! WebSocket support: connect, send, receive, close.
//!
//! The blocking `tungstenite` client is wrapped in a small type that the GUI keeps in its state
//! and the CLI/MCP use for one-shot sends.

use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use tungstenite::http::Uri;
use tungstenite::stream::{MaybeTlsStream, Mode};
use tungstenite::{ClientRequestBuilder, Message, WebSocket};

#[derive(Debug, thiserror::Error)]
pub enum WsError {
    #[error("connect failed: {0}")]
    Connect(String),
    #[error("send failed: {0}")]
    Send(String),
    #[error("read failed: {0}")]
    Read(String),
    #[error("no message arrived before the timeout")]
    Timeout,
    #[error("the connection is closed")]
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsMessageKind {
    Text,
    Binary,
    Ping,
    Pong,
    Close,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WsMessage {
    pub kind: WsMessageKind,
    pub text: Option<String>,
    pub bytes: usize,
}

type WsStream = WebSocket<MaybeTlsStream<TcpStream>>;

pub struct WsConnection {
    inner: Option<WsStream>,
    closed: bool,
}

impl WsConnection {
    /// Opens `ws://` or `wss://` with optional extra headers.
    pub fn connect(
        url: &str,
        headers: &[(String, String)],
        timeout: Duration,
    ) -> Result<Self, WsError> {
        let uri: Uri = url
            .parse()
            .map_err(|e| WsError::Connect(format!("invalid URL {url:?}: {e}")))?;
        let mode = tungstenite::client::uri_mode(&uri)
            .map_err(|e| WsError::Connect(format!("unsupported URL {url:?}: {e}")))?;

        let host = uri
            .host()
            .ok_or_else(|| WsError::Connect(format!("URL {url:?} has no host")))?;
        let port = uri.port_u16().unwrap_or(match mode {
            Mode::Plain => 80,
            Mode::Tls => 443,
        });

        let addrs = (host, port)
            .to_socket_addrs()
            .map_err(|e| WsError::Connect(format!("resolve {host}:{port}: {e}")))?;

        let mut stream = None;
        let mut last_err = None;
        for addr in addrs {
            match TcpStream::connect_timeout(&addr, timeout) {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(e) => last_err = Some(e),
            }
        }
        let stream = stream.ok_or_else(|| {
            let reason = match last_err {
                Some(e) => e.to_string(),
                None => "no resolved addresses".to_string(),
            };
            WsError::Connect(format!("connect to {host}:{port}: {reason}"))
        })?;

        let _ = stream.set_nodelay(true);
        // Bound the TLS + WebSocket handshake as well, so connect() cannot block forever.
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));

        let mut builder = ClientRequestBuilder::new(uri);
        for (key, value) in headers {
            builder = builder.with_header(key.clone(), value.clone());
        }

        let (mut ws, _response) =
            tungstenite::client_tls_with_config(builder, stream, None, None)
                .map_err(|e| WsError::Connect(format!("websocket handshake failed: {e}")))?;

        // Re-apply on the underlying TCP socket (for wss this reaches through the TLS wrapper).
        set_stream_timeouts(ws.get_mut(), timeout);

        Ok(Self {
            inner: Some(ws),
            closed: false,
        })
    }

    pub fn send_text(&mut self, text: &str) -> Result<(), WsError> {
        self.send_message(Message::text(text))
    }

    pub fn send_binary(&mut self, data: &[u8]) -> Result<(), WsError> {
        self.send_message(Message::from(data))
    }

    /// Reads one message, giving up after `timeout`.
    pub fn read(&mut self, timeout: Duration) -> Result<WsMessage, WsError> {
        if self.closed || self.inner.is_none() {
            return Err(WsError::Closed);
        }

        {
            let ws = self.inner.as_ref().expect("checked above");
            set_stream_timeouts(ws.get_ref(), timeout);
        }

        let result = {
            let ws = self.inner.as_mut().expect("checked above");
            ws.read()
        };

        match result {
            Ok(message) => Ok(self.into_ws_message(message)),
            Err(e) => {
                let err = map_read_error(e);
                if matches!(&err, WsError::Closed) {
                    self.mark_closed();
                }
                Err(err)
            }
        }
    }

    pub fn close(&mut self) {
        if let Some(mut ws) = self.inner.take() {
            // Best effort: queue and flush the closing frame, then drop the socket.
            let _ = ws.close(None);
        }
        self.closed = true;
    }

    pub fn is_open(&self) -> bool {
        self.inner.is_some() && !self.closed
    }

    fn send_message(&mut self, message: Message) -> Result<(), WsError> {
        if self.closed || self.inner.is_none() {
            return Err(WsError::Closed);
        }

        let result = {
            let ws = self.inner.as_mut().expect("checked above");
            ws.send(message)
        };

        match result {
            Ok(()) => Ok(()),
            Err(e) => {
                let is_closed = matches!(
                    e,
                    tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed
                );
                let err = if is_closed {
                    WsError::Closed
                } else {
                    WsError::Send(e.to_string())
                };
                if is_closed {
                    self.mark_closed();
                }
                Err(err)
            }
        }
    }

    fn into_ws_message(&mut self, message: Message) -> WsMessage {
        match message {
            Message::Text(text) => WsMessage {
                kind: WsMessageKind::Text,
                text: Some(text.as_str().to_string()),
                bytes: text.len(),
            },
            Message::Binary(data) => WsMessage {
                kind: WsMessageKind::Binary,
                text: None,
                bytes: data.len(),
            },
            Message::Ping(data) => WsMessage {
                kind: WsMessageKind::Ping,
                text: None,
                bytes: data.len(),
            },
            Message::Pong(data) => WsMessage {
                kind: WsMessageKind::Pong,
                text: None,
                bytes: data.len(),
            },
            Message::Close(_) | Message::Frame(_) => {
                self.mark_closed();
                WsMessage {
                    kind: WsMessageKind::Close,
                    text: None,
                    bytes: 0,
                }
            }
        }
    }

    fn mark_closed(&mut self) {
        self.closed = true;
        self.inner = None;
    }
}

/// Applies the read/write timeout to the TCP stream inside a possibly TLS-wrapped stream.
fn set_stream_timeouts(stream: &MaybeTlsStream<TcpStream>, timeout: Duration) {
    let tcp = match stream {
        MaybeTlsStream::Plain(stream) => stream,
        MaybeTlsStream::NativeTls(stream) => stream.get_ref(),
        // `MaybeTlsStream` is `#[non_exhaustive]`; ignore any future variants.
        _ => return,
    };
    let _ = tcp.set_read_timeout(Some(timeout));
    let _ = tcp.set_write_timeout(Some(timeout));
}

fn map_read_error(error: tungstenite::Error) -> WsError {
    match error {
        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => WsError::Closed,
        tungstenite::Error::Io(err)
            if err.kind() == io::ErrorKind::WouldBlock
                || err.kind() == io::ErrorKind::TimedOut =>
        {
            WsError::Timeout
        }
        tungstenite::Error::Io(err) => WsError::Read(err.to_string()),
        other => WsError::Read(other.to_string()),
    }
}

/// Connects, sends one text message, collects messages for `timeout`, then closes.
pub fn one_shot(
    url: &str,
    headers: &[(String, String)],
    message: &str,
    timeout: Duration,
) -> Result<Vec<WsMessage>, WsError> {
    let mut conn = WsConnection::connect(url, headers, timeout)?;

    if !message.is_empty() {
        if let Err(e) = conn.send_text(message) {
            conn.close();
            return Err(e);
        }
    }

    let deadline = Instant::now() + timeout;
    let mut messages = Vec::new();

    while messages.len() < 100 {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let remaining = deadline.saturating_duration_since(now);

        match conn.read(remaining) {
            Ok(message) => {
                let closed = message.kind == WsMessageKind::Close;
                messages.push(message);
                if closed {
                    break;
                }
            }
            // A read timeout (or a remote close) simply ends the collection window.
            Err(WsError::Timeout) | Err(WsError::Closed) => break,
            Err(e) => {
                conn.close();
                return Err(e);
            }
        }
    }

    conn.close();
    Ok(messages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    /// Starts a local echo server: text messages are echoed with an `echo:` prefix and a `bye`
    /// message closes the connection.
    fn spawn_echo_server() -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let addr = listener.local_addr().expect("local addr");
        let handle = thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept test connection");
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
            let mut ws = match tungstenite::accept(stream) {
                Ok(ws) => ws,
                Err(_) => return,
            };
            loop {
                match ws.read() {
                    Ok(Message::Text(text)) => {
                        let text = text.as_str();
                        if text == "bye" {
                            let _ = ws.close(None);
                            break;
                        }
                        let reply = format!("echo:{text}");
                        if ws.send(Message::text(reply)).is_err() {
                            break;
                        }
                    }
                    Ok(Message::Close(_)) => break,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        });
        (format!("ws://{addr}"), handle)
    }

    #[test]
    fn connect_send_read_close() {
        let (url, handle) = spawn_echo_server();
        let mut conn =
            WsConnection::connect(&url, &[], Duration::from_secs(2)).expect("connect");
        assert!(conn.is_open());

        conn.send_text("hi").expect("send");
        let message = conn.read(Duration::from_secs(2)).expect("read");
        assert_eq!(message.kind, WsMessageKind::Text);
        assert_eq!(message.text.as_deref(), Some("echo:hi"));

        conn.close();
        assert!(!conn.is_open());
        assert!(matches!(conn.read(Duration::from_millis(50)), Err(WsError::Closed)));

        handle.join().expect("server thread");
    }

    #[test]
    fn one_shot_collects_echo() {
        let (url, handle) = spawn_echo_server();
        let messages = one_shot(&url, &[], "hi", Duration::from_secs(1)).expect("one_shot");
        assert!(
            messages
                .iter()
                .any(|m| m.kind == WsMessageKind::Text && m.text.as_deref() == Some("echo:hi")),
            "expected the echo message, got {messages:?}"
        );
        handle.join().expect("server thread");
    }

    #[test]
    fn connect_failure_is_an_error() {
        let result = WsConnection::connect("ws://127.0.0.1:9", &[], Duration::from_millis(500));
        match result {
            Err(WsError::Connect(reason)) => assert!(!reason.is_empty()),
            Err(other) => panic!("expected a connect error, got {other}"),
            Ok(_) => panic!("expected the connection to fail"),
        }
    }
}
