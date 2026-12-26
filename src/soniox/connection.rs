//! The WebSocket: a blocking socket over the platform's TLS, read with a
//! short timeout so one thread both sends audio and hears tokens.
//!
//! It connects directly. Unlike [`crate::net`]'s HTTPS it doesn't go through
//! a proxy the computer is set to use.

use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::{HandshakeError, Message, WebSocket};

use super::Error;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a read waits for tokens before the thread sends more audio.
const READ_POLL: Duration = Duration::from_millis(15);

/// Where a stream connects: Soniox, or a test's server on this computer.
#[derive(Clone, Debug)]
pub(crate) enum Endpoint {
    Soniox,
    #[cfg(test)]
    Local(std::net::SocketAddr),
}

const HOST: &str = "stt-rt.soniox.com";
const URL: &str = "wss://stt-rt.soniox.com/transcribe-websocket";

enum Transport {
    Tls(Box<native_tls::TlsStream<TcpStream>>),
    #[cfg(test)]
    Plain(TcpStream),
}

impl Transport {
    fn tcp(&self) -> &TcpStream {
        match self {
            Self::Tls(stream) => stream.get_ref(),
            #[cfg(test)]
            Self::Plain(stream) => stream,
        }
    }
}

impl Read for Transport {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Tls(stream) => stream.read(buffer),
            #[cfg(test)]
            Self::Plain(stream) => stream.read(buffer),
        }
    }
}

impl Write for Transport {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match self {
            Self::Tls(stream) => stream.write(buffer),
            #[cfg(test)]
            Self::Plain(stream) => stream.write(buffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Tls(stream) => stream.flush(),
            #[cfg(test)]
            Self::Plain(stream) => stream.flush(),
        }
    }
}

pub(super) struct Connection {
    socket: WebSocket<Transport>,
}

impl Connection {
    pub(super) fn open(endpoint: &Endpoint, key: &str) -> Result<Self, Error> {
        let (transport, url) = match endpoint {
            Endpoint::Soniox => {
                let tcp = connect((HOST, 443))?;
                let tls = native_tls::TlsConnector::new()
                    .map_err(|error| Error::Connection(error.to_string()))?
                    .connect(HOST, tcp)
                    .map_err(|error| match error {
                        native_tls::HandshakeError::Failure(error) => {
                            Error::Connection(format!("the secure connection failed ({error})"))
                        }
                        native_tls::HandshakeError::WouldBlock(_) => timed_out(),
                    })?;
                (Transport::Tls(Box::new(tls)), URL.to_owned())
            }
            #[cfg(test)]
            Endpoint::Local(address) => (
                Transport::Plain(connect(*address)?),
                format!("ws://{address}/transcribe-websocket"),
            ),
        };
        let mut request = url
            .into_client_request()
            .map_err(|error| Error::Connection(error.to_string()))?;
        // The error never names the value: it is the key.
        let mut bearer =
            HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| Error::Server {
                code: 401,
                message: String::new(),
            })?;
        bearer.set_sensitive(true);
        request.headers_mut().insert("Authorization", bearer);
        let (socket, _) = tungstenite::client(request, transport).map_err(|error| match error {
            HandshakeError::Failure(error) => failure(error),
            HandshakeError::Interrupted(_) => timed_out(),
        })?;
        socket
            .get_ref()
            .tcp()
            .set_read_timeout(Some(READ_POLL))
            .map_err(|error| Error::Connection(error.to_string()))?;
        Ok(Self { socket })
    }

    pub(super) fn send_text(&mut self, text: &str) -> Result<(), Error> {
        self.send(Message::text(text))
    }

    pub(super) fn send_audio(&mut self, pcm: Vec<u8>) -> Result<(), Error> {
        self.send(Message::binary(pcm))
    }

    fn send(&mut self, message: Message) -> Result<(), Error> {
        match self.socket.send(message) {
            Ok(()) => Ok(()),
            // Soniox explains a rejection in a last message before it closes
            // the socket; that beats "broken pipe".
            Err(error) => Err(self.rejection().unwrap_or_else(|| failure(error))),
        }
    }

    fn rejection(&mut self) -> Option<Error> {
        while let Ok(message) = self.socket.read() {
            if let Message::Text(text) = message
                && let Err(error @ Error::Server { .. }) =
                    super::protocol::Collected::default().consume(&text)
            {
                return Some(error);
            }
        }
        None
    }

    /// The next message, or `None` when none came within [`READ_POLL`].
    pub(super) fn read(&mut self) -> Result<Option<String>, Error> {
        match self.socket.read() {
            Ok(Message::Text(text)) => Ok(Some(text.as_str().to_owned())),
            Ok(Message::Close(_)) => Err(Error::EndedEarly),
            Ok(_) => Ok(None),
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                Ok(None)
            }
            Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                Err(Error::EndedEarly)
            }
            Err(error) => Err(failure(error)),
        }
    }

    /// Says goodbye without waiting for the answer.
    pub(super) fn close(mut self) {
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
    }
}

fn connect(address: impl ToSocketAddrs) -> Result<TcpStream, Error> {
    let addresses = address
        .to_socket_addrs()
        .map_err(|_| Error::Connection("the name couldn't be looked up (DNS)".into()))?;
    let mut last = Error::Connection("the name has no address".into());
    for address in addresses {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(stream) => {
                let ready = stream
                    .set_nodelay(true)
                    .and_then(|()| stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT)))
                    .and_then(|()| stream.set_write_timeout(Some(WRITE_TIMEOUT)));
                return match ready {
                    Ok(()) => Ok(stream),
                    Err(error) => Err(Error::Connection(error.to_string())),
                };
            }
            Err(error) => last = Error::Connection(error.to_string()),
        }
    }
    Err(last)
}

fn timed_out() -> Error {
    Error::Connection("the connection timed out".into())
}

fn failure(error: tungstenite::Error) -> Error {
    match error {
        tungstenite::Error::Http(response) => Error::Server {
            code: response.status().as_u16(),
            message: String::new(),
        },
        error => Error::Connection(error.to_string()),
    }
}
