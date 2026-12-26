//! A stand-in for Soniox on this computer, which records what it is sent.

use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use tungstenite::{Message, WebSocket};

use super::connection::Endpoint;

/// How the server answers one connection once its audio has ended.
pub(crate) enum Reply {
    Text {
        text: String,
        /// Holds the final text until the test releases it.
        gate: Option<Receiver<()>>,
    },
    /// Some final text, then an error.
    Error { text: &'static str, code: u16 },
    /// Closes the socket as soon as audio arrives.
    Drop,
}

impl Reply {
    pub(crate) fn text(text: &str) -> Self {
        Self::Text {
            text: text.into(),
            gate: None,
        }
    }

    /// Final text that waits until the returned sender is used.
    pub(crate) fn held(text: &str) -> (Self, Sender<()>) {
        let (release, gate) = mpsc::channel();
        let reply = Self::Text {
            text: text.into(),
            gate: Some(gate),
        };
        (reply, release)
    }
}

#[derive(Default)]
struct Heard {
    audio: Vec<u8>,
    finished: bool,
    closed: bool,
}

type Shared = Arc<(Mutex<Vec<Heard>>, Condvar)>;

pub(crate) struct TestServer {
    address: std::net::SocketAddr,
    heard: Shared,
}

impl TestServer {
    /// Answers connections with `replies`, in the order they connect.
    pub(crate) fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let heard = Shared::default();
        thread::spawn({
            let heard = heard.clone();
            move || {
                for (index, reply) in replies.into_iter().enumerate() {
                    let Ok((stream, _)) = listener.accept() else {
                        return;
                    };
                    heard.0.lock().unwrap().push(Heard::default());
                    let heard = heard.clone();
                    thread::spawn(move || serve(stream, index, reply, &heard));
                }
            }
        });
        Self { address, heard }
    }

    pub(crate) fn endpoint(&self) -> Endpoint {
        Endpoint::Local(self.address)
    }

    /// The PCM connection `index` received.
    pub(crate) fn audio(&self, index: usize) -> Vec<u8> {
        self.heard.0.lock().unwrap()[index].audio.clone()
    }

    pub(crate) fn connections(&self) -> usize {
        self.heard.0.lock().unwrap().len()
    }

    /// Waits for connection `index` to have sent all its audio.
    pub(crate) fn wait_finished(&self, index: usize) {
        self.wait(|heard| heard.get(index).is_some_and(|heard| heard.finished));
    }

    /// Waits for the first connection to close, and says whether it did so
    /// without ending its audio.
    pub(crate) fn closed_without_finishing(&self) -> bool {
        self.wait(|heard| heard.first().is_some_and(|heard| heard.closed));
        !self.heard.0.lock().unwrap()[0].finished
    }

    fn wait(&self, ready: impl Fn(&[Heard]) -> bool) {
        let (heard, changed) = &*self.heard;
        let (_guard, timeout) = changed
            .wait_timeout_while(heard.lock().unwrap(), Duration::from_secs(10), |heard| {
                !ready(heard)
            })
            .unwrap();
        assert!(!timeout.timed_out(), "the test server heard nothing");
    }
}

fn update(heard: &Shared, index: usize, change: impl FnOnce(&mut Heard)) {
    change(&mut heard.0.lock().unwrap()[index]);
    heard.1.notify_all();
}

fn serve(stream: TcpStream, index: usize, reply: Reply, heard: &Shared) {
    let mut socket = tungstenite::accept(stream).unwrap();
    let start = socket.read().unwrap();
    assert!(start.to_text().unwrap().contains("stt-rt-v6"));
    loop {
        match socket.read() {
            Ok(Message::Binary(pcm)) => {
                update(heard, index, |heard| heard.audio.extend_from_slice(&pcm));
                if matches!(reply, Reply::Drop) {
                    return;
                }
            }
            Ok(Message::Text(text)) if text.is_empty() => break,
            Ok(Message::Close(_)) | Err(_) => {
                return update(heard, index, |heard| heard.closed = true);
            }
            Ok(_) => {}
        }
    }
    update(heard, index, |heard| heard.finished = true);
    match reply {
        Reply::Text { text, gate } => {
            if let Some(gate) = gate {
                let _ = gate.recv();
            }
            say(
                &mut socket,
                serde_json::json!({ "tokens": [final_token(&text)] }),
            );
            say(
                &mut socket,
                serde_json::json!({ "tokens": [], "finished": true }),
            );
        }
        Reply::Error { text, code } => {
            say(
                &mut socket,
                serde_json::json!({ "tokens": [final_token(text)] }),
            );
            say(
                &mut socket,
                serde_json::json!({
                    "tokens": [], "error_code": code,
                    "error_type": "refused", "error_message": "refused",
                }),
            );
        }
        Reply::Drop => {}
    }
    // Let the client read before the socket goes.
    while socket.read().is_ok() {}
}

fn final_token(text: &str) -> serde_json::Value {
    serde_json::json!({ "text": text, "is_final": true, "start_ms": 0, "end_ms": 500 })
}

fn say(socket: &mut WebSocket<TcpStream>, message: serde_json::Value) {
    socket.send(Message::text(message.to_string())).unwrap();
}
