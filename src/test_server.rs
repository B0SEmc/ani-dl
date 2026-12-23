//! Minimal local HTTP server so tests never touch a real site.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread;

pub struct Request {
    pub method: String,
    pub path: String,
    pub body: String,
    /// Names in lower case.
    headers: Vec<(String, String)>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        let (_, value) = self.headers.iter().find(|(n, _)| n == name)?;
        Some(value)
    }
}

pub struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    pub fn new(status: u16, body: impl AsRef<[u8]>) -> Self {
        Self {
            status,
            headers: vec![],
            body: body.as_ref().to_vec(),
        }
    }

    pub fn redirect(to: &str) -> Self {
        Self::new(302, "").with_header("Location", to)
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

/// Serve `handler` on a random local port and return the base URL.
pub fn serve(handler: impl Fn(Request) -> Response + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());

    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
                continue;
            }
            let mut length = 0;
            let mut headers = vec![];
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
                if let Some((name, value)) = header.split_once(':') {
                    let (name, value) = (name.to_lowercase(), value.trim());
                    if name == "content-length" {
                        length = value.parse().unwrap();
                    }
                    headers.push((name, value.to_string()));
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();

            let mut parts = request_line.split_whitespace();
            let method = parts.next().unwrap().to_string();
            let is_head = method == "HEAD";
            let resp = handler(Request {
                method,
                path: parts.next().unwrap().to_string(),
                body: String::from_utf8(body).unwrap(),
                headers,
            });

            let headers: String = resp
                .headers
                .iter()
                .map(|(name, value)| format!("{name}: {value}\r\n"))
                .collect();
            let _ = write!(
                stream,
                "HTTP/1.1 {} X\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                resp.status,
                resp.body.len(),
            );
            if !is_head {
                let _ = stream.write_all(&resp.body);
            }
        }
    });

    base
}
