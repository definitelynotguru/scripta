//! Persistent WebSocket sessions for massCode's HTTP workspace.
//!
//! The connection is owned by a worker thread so the Rune UI thread never blocks on socket I/O.
//! Commands are fire-and-forget; events are reintegrated by the UI through `try_recv`.

use std::sync::mpsc;
use std::thread;

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc as tokio_mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HttpWebSocketEvent {
    Connected,
    Message { body: String, binary: bool },
    Sent { body: String },
    Closed { code: Option<u16>, reason: String },
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HttpWebSocketCommand {
    Send { actual: String, display: String },
    Disconnect,
}

pub struct HttpWebSocketConnection {
    commands: tokio_mpsc::UnboundedSender<HttpWebSocketCommand>,
    events: mpsc::Receiver<HttpWebSocketEvent>,
}

impl HttpWebSocketConnection {
    pub fn send(&self, message: impl Into<String>) -> Result<(), String> {
        let message = message.into();
        self.send_with_display(message.clone(), message)
    }

    pub fn send_with_display(&self, actual: String, display: String) -> Result<(), String> {
        self.commands
            .send(HttpWebSocketCommand::Send { actual, display })
            .map_err(|_| "websocket connection is closed".into())
    }

    pub fn disconnect(&self) {
        let _ = self.commands.send(HttpWebSocketCommand::Disconnect);
    }

    pub fn try_recv(&self) -> Result<HttpWebSocketEvent, mpsc::TryRecvError> {
        self.events.try_recv()
    }

    pub fn recv_timeout(
        &self,
        timeout: std::time::Duration,
    ) -> Result<HttpWebSocketEvent, mpsc::RecvTimeoutError> {
        self.events.recv_timeout(timeout)
    }
}

pub fn connect_http_websocket(url: String) -> HttpWebSocketConnection {
    connect_http_websocket_with_headers(url, Vec::new())
}

pub fn connect_http_websocket_with_headers(
    url: String,
    headers: Vec<(String, String)>,
) -> HttpWebSocketConnection {
    let (command_sender, mut command_receiver) =
        tokio_mpsc::unbounded_channel::<HttpWebSocketCommand>();
    let (event_sender, event_receiver) = mpsc::channel::<HttpWebSocketEvent>();
    thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                let _ = event_sender.send(HttpWebSocketEvent::Error(format!(
                    "websocket runtime failed: {error}"
                )));
                return;
            }
        };
        runtime.block_on(async move {
            let mut request = match url.as_str().into_client_request() {
                Ok(request) => request,
                Err(error) => {
                    let _ = event_sender.send(HttpWebSocketEvent::Error(error.to_string()));
                    return;
                }
            };
            for (key, value) in headers {
                let Ok(name) = tokio_tungstenite::tungstenite::http::HeaderName::from_bytes(key.as_bytes()) else {
                    let _ = event_sender.send(HttpWebSocketEvent::Error("WS_INVALID".into()));
                    return;
                };
                let Ok(value) = tokio_tungstenite::tungstenite::http::HeaderValue::from_str(&value) else {
                    let _ = event_sender.send(HttpWebSocketEvent::Error("WS_INVALID".into()));
                    return;
                };
                request.headers_mut().insert(name, value);
            }
            let socket = match connect_async(request).await {
                Ok((socket, _)) => {
                    let _ = event_sender.send(HttpWebSocketEvent::Connected);
                    socket
                }
                Err(error) => {
                    let _ = event_sender.send(HttpWebSocketEvent::Error(error.to_string()));
                    return;
                }
            };
            let (mut writer, mut reader) = socket.split();
            let mut disconnecting = false;
            loop {
                tokio::select! {
                    incoming = reader.next() => {
                        match incoming {
                            Some(Ok(Message::Text(body))) => {
                                if event_sender.send(HttpWebSocketEvent::Message { body: body.to_string(), binary: false }).is_err() {
                                    break;
                                }
                            }
                            Some(Ok(Message::Binary(body))) => {
                                let body = format!("{} bytes · {}", body.len(), base64_encode(&body));
                                if event_sender.send(HttpWebSocketEvent::Message { body, binary: true }).is_err() {
                                    break;
                                }
                            }
                            Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => {}
                            Some(Ok(Message::Close(frame))) => {
                                let (code, reason) = frame.map_or((None, String::new()), |frame| {
                                    (Some(frame.code.into()), frame.reason.to_string())
                                });
                                let _ = event_sender.send(HttpWebSocketEvent::Closed { code, reason });
                                break;
                            }
                            Some(Err(error)) => {
                                let _ = event_sender.send(HttpWebSocketEvent::Error(error.to_string()));
                                break;
                            }
                            None => {
                                let _ = event_sender.send(HttpWebSocketEvent::Closed { code: None, reason: String::new() });
                                break;
                            }
                        }
                    }
                    command = command_receiver.recv() => {
                        match command {
                            Some(HttpWebSocketCommand::Send { actual, display }) => {
                                if let Err(error) = writer.send(Message::text(actual)).await {
                                    let _ = event_sender.send(HttpWebSocketEvent::Error(error.to_string()));
                                    break;
                                }
                                if event_sender.send(HttpWebSocketEvent::Sent { body: display }).is_err() {
                                    break;
                                }
                            }
                            Some(HttpWebSocketCommand::Disconnect) | None => {
                                disconnecting = true;
                                if let Err(error) = writer.close().await {
                                    let _ = event_sender.send(HttpWebSocketEvent::Error(error.to_string()));
                                }
                                break;
                            }
                        }
                    }
                }
            }
            if disconnecting {
                let _ = event_sender.send(HttpWebSocketEvent::Closed {
                    code: None,
                    reason: "Disconnected".into(),
                });
            }
        });
    });
    HttpWebSocketConnection {
        commands: command_sender,
        events: event_receiver,
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::new();
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        output.push(TABLE[(first >> 2) as usize] as char);
        output.push(TABLE[(((first & 0b11) << 4) | (second >> 4)) as usize] as char);
        if chunk.len() > 1 {
            output.push(TABLE[(((second & 0b1111) << 2) | (third >> 6)) as usize] as char);
        } else {
            output.push('=');
        }
        if chunk.len() > 2 {
            output.push(TABLE[(third & 0b11_1111) as usize] as char);
        } else {
            output.push('=');
        }
    }
    output
}
