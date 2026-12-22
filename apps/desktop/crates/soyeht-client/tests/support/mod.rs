//! What the device tests share: a WebSocket server on a loopback port, and reading and sending JSON.

use serde_json::Value;
use std::net::{SocketAddr, TcpListener, TcpStream};
use tungstenite::{Message, WebSocket, accept};

pub type Socket = WebSocket<TcpStream>;

/// An empty folder of this test's own.
#[allow(dead_code)]
pub fn scratch(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("soyeht-{name}-{}", std::process::id()));
    // ignored: there is nothing to remove the first time.
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// Runs `script` on the first connection to a loopback port, after the WebSocket handshake.
#[allow(dead_code)]
pub fn serve<T: Send + 'static>(
    script: impl FnOnce(Socket) -> T + Send + 'static,
) -> (SocketAddr, std::thread::JoinHandle<T>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || script(accept(listener.accept().unwrap().0).unwrap()));
    (address, handle)
}

/// The WebSocket handshake on a connection that was accepted, or none when it fails. (Only the
/// engines that take several connections use it.)
#[allow(dead_code)]
pub fn accept_socket(stream: TcpStream) -> Option<Socket> {
    accept(stream).ok()
}

/// The next JSON message, or none when the connection ended.
pub fn read(socket: &mut Socket) -> Option<Value> {
    loop {
        match socket.read().ok()? {
            Message::Text(text) => return serde_json::from_str(text.as_str()).ok(),
            Message::Close(_) => return None,
            _ => continue,
        }
    }
}

pub fn send(socket: &mut Socket, message: &Value) {
    socket.send(Message::text(message.to_string())).unwrap();
}
