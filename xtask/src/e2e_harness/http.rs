//! Bounded HTTP client for operator-facing E2E tools.
//!
//! Only plain HTTP to an explicit Compose/loopback host is allowed. Redirects
//! are never followed, responses are capped at 1 MiB before parsing, and an
//! error never echoes a raw response body.

#![allow(dead_code)] // Parity surface ported incrementally; unused helpers are exercised by focused tests and the next milestone.
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use serde_json::Value;
use url::Url;

use super::common::Result;

pub const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const CORE_HOSTS: &[&str] = &["127.0.0.1", "::1", "localhost", "core", "core-control"];
const ALLOWED_HOSTS: &[&str] = &[
    "127.0.0.1",
    "::1",
    "localhost",
    "core",
    "core-control",
    "supervisor",
    "worker",
    "model-fixture",
    "git-fixture",
];

#[derive(Clone)]
pub struct ApiClient {
    base: Url,
    token: String,
    timeout: Duration,
}

impl ApiClient {
    pub fn new(base: &str, token: String, timeout: Duration) -> Result<Self> {
        Self::with_hosts(base, token, timeout, ALLOWED_HOSTS)
    }

    pub fn new_core(base: &str, token: String, timeout: Duration) -> Result<Self> {
        Self::with_hosts(base, token, timeout, CORE_HOSTS)
    }

    fn with_hosts(
        base: &str,
        token: String,
        timeout: Duration,
        allowed_hosts: &[&str],
    ) -> Result<Self> {
        let mut base =
            Url::parse(base).map_err(|error| format!("invalid core API URL: {error}"))?;
        if base.scheme() != "http" {
            return Err("only plain HTTP core API URLs are supported".into());
        }
        if !base.username().is_empty() || base.password().is_some() {
            return Err("core API URL must not carry credentials".into());
        }
        if base.query().is_some() || base.fragment().is_some() {
            return Err("core API URL must not carry a query or fragment".into());
        }
        let host = base
            .host_str()
            .ok_or_else(|| "core API URL must include a host".to_string())?;
        if !allowed_hosts.contains(&host) {
            return Err(format!(
                "core API host {host:?} is not an allowed Compose/loopback host"
            ));
        }
        if base.path().is_empty() {
            base.set_path("/");
        }
        Ok(Self {
            base,
            token,
            timeout,
        })
    }

    pub fn base(&self) -> &Url {
        &self.base
    }

    pub fn origin(&self) -> String {
        let host = self.base.host_str().unwrap_or_default();
        match self.base.port() {
            Some(port) => format!("{}://{host}:{port}", self.base.scheme()),
            None => format!("{}://{host}", self.base.scheme()),
        }
    }

    fn host_port(&self) -> Result<(String, u16)> {
        let host = self
            .base
            .host_str()
            .ok_or_else(|| "core API URL has no host".to_string())?
            .to_string();
        let port = self
            .base
            .port_or_known_default()
            .ok_or_else(|| "core API URL has no port".to_string())?;
        Ok((host, port))
    }

    fn path(&self, request_path: &str) -> String {
        let prefix = self.base.path().trim_end_matches('/');
        let suffix = if request_path.starts_with('/') {
            request_path.to_string()
        } else {
            format!("/{request_path}")
        };
        if prefix.is_empty() {
            suffix
        } else {
            format!("{prefix}{suffix}")
        }
    }

    pub fn get(&self, path: &str) -> Result<Value> {
        self.request("GET", path, None, &[200, 201])
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<Value> {
        self.request("POST", path, Some(body), &[200, 201])
    }

    pub fn put(&self, path: &str, body: &Value) -> Result<Value> {
        self.request("PUT", path, Some(body), &[200, 201])
    }

    pub fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        expected: &[u16],
    ) -> Result<Value> {
        let (host, port) = self.host_port()?;
        let address = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|error| format!("cannot resolve {host}:{port}: {error}"))?
            .next()
            .ok_or_else(|| format!("no address for {host}:{port}"))?;
        let mut stream = TcpStream::connect_timeout(&address, self.timeout)
            .map_err(|error| format!("HTTP {path} transport failure: {error}"))?;
        let _ = stream.set_read_timeout(Some(self.timeout));
        let _ = stream.set_write_timeout(Some(self.timeout));
        let body = match body {
            Some(body) => Some(
                serde_json::to_vec(body)
                    .map_err(|error| format!("cannot encode request body: {error}"))?,
            ),
            None => None,
        };
        let mut request = format!(
            "{method} {} HTTP/1.1\r\nHost: {host}:{port}\r\nAccept: application/json\r\n\
             Connection: close\r\nOrigin: {}\r\n",
            self.path(path),
            self.origin()
        );
        if !self.token.is_empty() {
            request.push_str(&format!("Authorization: Bearer {}\r\n", self.token));
        }
        if let Some(body) = &body {
            request.push_str("Content-Type: application/json\r\n");
            request.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        request.push_str("\r\n");
        stream
            .write_all(request.as_bytes())
            .map_err(|error| format!("HTTP {path} write failed: {error}"))?;
        if let Some(body) = body {
            stream
                .write_all(&body)
                .map_err(|error| format!("HTTP {path} write failed: {error}"))?;
        }
        let response = read_response(&mut stream, path)?;
        if (300..400).contains(&response.status) {
            return Err(format!(
                "HTTP {path} returned {} code=REDIRECT_NOT_FOLLOWED",
                response.status
            ));
        }
        if !expected.contains(&response.status) {
            return Err(format!(
                "HTTP {path} returned {} code={}",
                response.status,
                response_code(&response.body)
            ));
        }
        if response.body.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&response.body)
            .map_err(|error| format!("HTTP {path} returned invalid JSON: {error}"))
    }
}

struct HttpResponse {
    status: u16,
    body: Vec<u8>,
}

fn read_response(stream: &mut TcpStream, path: &str) -> Result<HttpResponse> {
    let mut raw = Vec::new();
    let mut buffer = [0u8; 16 * 1024];
    let mut header_end: Option<usize> = None;
    let mut status = 0u16;
    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    loop {
        let read = stream
            .read(&mut buffer)
            .map_err(|error| format!("HTTP {path} read failed: {error}"))?;
        if read == 0 {
            break;
        }
        raw.extend_from_slice(&buffer[..read]);
        if raw.len() > MAX_RESPONSE_BYTES + 64 * 1024 {
            return Err(format!(
                "HTTP {path} response exceeds {MAX_RESPONSE_BYTES} bytes before parse"
            ));
        }
        if header_end.is_none()
            && let Some(position) = raw.windows(4).position(|window| window == b"\r\n\r\n")
        {
            header_end = Some(position + 4);
            let head = String::from_utf8_lossy(&raw[..position]);
            status = head
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .and_then(|value| value.parse::<u16>().ok())
                .ok_or_else(|| "response has no HTTP status".to_string())?;
            for line in head.lines().skip(1) {
                let Some((name, value)) = line.split_once(':') else {
                    continue;
                };
                let name = name.trim().to_ascii_lowercase();
                let value = value.trim();
                if name == "content-length" {
                    content_length = value.parse::<usize>().ok();
                } else if name == "transfer-encoding"
                    && value.to_ascii_lowercase().contains("chunked")
                {
                    chunked = true;
                }
            }
        }
        let Some(end) = header_end else {
            continue;
        };
        if let Some(length) = content_length {
            if length > MAX_RESPONSE_BYTES {
                return Err(format!(
                    "HTTP {path} response exceeds {MAX_RESPONSE_BYTES} bytes before parse"
                ));
            }
            if raw.len() >= end + length {
                break;
            }
        } else if !chunked && raw.len() > end + 1024 * 1024 {
            break;
        }
    }
    let end = header_end.ok_or_else(|| "response has no headers".to_string())?;
    let body = &raw[end..];
    let body = if chunked {
        decode_chunked(body, path)?
    } else if let Some(length) = content_length {
        body.get(..length)
            .ok_or_else(|| format!("HTTP {path} response body is truncated"))?
            .to_vec()
    } else {
        body.to_vec()
    };
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(format!(
            "HTTP {path} response exceeds {MAX_RESPONSE_BYTES} bytes while streaming"
        ));
    }
    Ok(HttpResponse { status, body })
}

fn decode_chunked(body: &[u8], path: &str) -> Result<Vec<u8>> {
    let mut decoded = Vec::new();
    let mut position = 0usize;
    loop {
        let line_end = body[position..]
            .windows(2)
            .position(|window| window == b"\r\n")
            .map(|offset| position + offset)
            .ok_or_else(|| format!("HTTP {path} chunked response is malformed"))?;
        let size_text = String::from_utf8_lossy(&body[position..line_end]);
        let size = usize::from_str_radix(size_text.trim(), 16)
            .map_err(|_| format!("HTTP {path} chunked response has an invalid size"))?;
        position = line_end + 2;
        if size == 0 {
            break;
        }
        if decoded.len() + size > MAX_RESPONSE_BYTES {
            return Err(format!(
                "HTTP {path} response exceeds {MAX_RESPONSE_BYTES} bytes while streaming"
            ));
        }
        let end = position
            .checked_add(size)
            .filter(|end| *end <= body.len())
            .ok_or_else(|| format!("HTTP {path} chunked response is truncated"))?;
        decoded.extend_from_slice(&body[position..end]);
        position = end + 2;
    }
    Ok(decoded)
}

fn response_code(body: &[u8]) -> String {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|value| {
            value
                .get("code")
                .or_else(|| value.get("error"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 128
                && value.chars().all(|character| {
                    character.is_ascii_alphanumeric() || character == '_' || character == '-'
                })
        })
        .unwrap_or_else(|| "UNKNOWN".into())
}

pub fn get_json_unauthenticated(url: &str, timeout: Duration) -> Result<Value> {
    let parsed = Url::parse(url).map_err(|error| format!("invalid URL: {error}"))?;
    let origin = format!(
        "{}://{}",
        parsed.scheme(),
        parsed.host_str().unwrap_or_default()
    );
    let base = match parsed.port() {
        Some(port) => format!("{origin}:{port}"),
        None => origin,
    };
    let path = if parsed.path().is_empty() {
        "/"
    } else {
        parsed.path()
    };
    let client = ApiClient::new(&base, String::new(), timeout)?;
    client.get(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::thread;

    fn mock_server(response: Vec<u8>) -> (String, Arc<Mutex<String>>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(String::new()));
        let observed = captured.clone();
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 8192];
                let read = stream.read(&mut request).unwrap_or(0);
                *observed.lock().unwrap() = String::from_utf8_lossy(&request[..read]).into_owned();
                let _ = stream.write_all(&response);
            }
        });
        (format!("http://{address}"), captured, handle)
    }

    fn response(status: &str, body: &[u8]) -> Vec<u8> {
        let mut encoded = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        encoded.extend_from_slice(body);
        encoded
    }

    #[test]
    fn only_plain_http_compose_or_loopback_hosts_are_allowed() {
        assert!(
            ApiClient::new(
                "http://evil.example/",
                String::new(),
                Duration::from_secs(1)
            )
            .is_err()
        );
        assert!(
            ApiClient::new(
                "https://127.0.0.1:8765",
                String::new(),
                Duration::from_secs(1)
            )
            .is_err()
        );
        assert!(
            ApiClient::new(
                "http://user:pass@127.0.0.1:8765",
                String::new(),
                Duration::from_secs(1)
            )
            .is_err()
        );
        assert!(
            ApiClient::new(
                "http://127.0.0.1:8765",
                String::new(),
                Duration::from_secs(1)
            )
            .is_ok()
        );
        assert!(
            ApiClient::new(
                "http://core-control:8765/core-api",
                String::new(),
                Duration::from_secs(1)
            )
            .is_ok()
        );
    }

    #[test]
    fn redirects_are_never_followed() {
        let (url, _, server) = mock_server(
            b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        );
        let client = ApiClient::new(&url, "token".into(), Duration::from_secs(2)).unwrap();
        let error = client.get("/x").unwrap_err();
        assert!(error.contains("REDIRECT_NOT_FOLLOWED"), "{error}");
        server.join().unwrap();
    }

    #[test]
    fn oversized_declared_and_streamed_bodies_fail_before_parse() {
        let body = vec![b'x'; MAX_RESPONSE_BYTES + 1];
        let (url, _, server) = mock_server(response("200 OK", &body));
        let client = ApiClient::new(&url, "token".into(), Duration::from_secs(2)).unwrap();
        let error = client.get("/x").unwrap_err();
        assert!(error.contains("exceeds"), "{error}");
        server.join().unwrap();

        let chunk = "x".repeat(MAX_RESPONSE_BYTES + 1);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
            chunk.len(),
            chunk
        )
        .into_bytes();
        let (url, _, server) = mock_server(response);
        let client = ApiClient::new(&url, "token".into(), Duration::from_secs(2)).unwrap();
        let error = client.get("/x").unwrap_err();
        assert!(error.contains("exceeds"), "{error}");
        server.join().unwrap();
    }

    #[test]
    fn json_is_parsed_and_the_origin_has_no_path() {
        let (url, captured, server) = mock_server(response("200 OK", br#"{"ok":true}"#));
        let client = ApiClient::new(
            &format!("{url}/core-api"),
            "secret-token".into(),
            Duration::from_secs(2),
        )
        .unwrap();
        let value = client.get("/health").unwrap();
        assert_eq!(value["ok"], true);
        let request = captured.lock().unwrap().clone();
        assert!(request.contains("GET /core-api/health HTTP/1.1"));
        assert!(request.contains("Origin: http://127.0.0.1:"));
        assert!(!request.contains("Origin: http://127.0.0.1:/core-api"));
        assert!(
            request
                .to_lowercase()
                .contains("authorization: bearer secret-token")
        );
        server.join().unwrap();
    }

    #[test]
    fn error_bodies_are_not_echoed() {
        let (url, _, server) = mock_server(response(
            "401 Unauthorized",
            br#"{"code":"UNAUTHORIZED","error":"secret body"}"#,
        ));
        let client = ApiClient::new(&url, "token".into(), Duration::from_secs(2)).unwrap();
        let error = client.get("/x").unwrap_err();
        assert!(error.contains("401 code=UNAUTHORIZED"), "{error}");
        assert!(!error.contains("secret body"), "{error}");
        server.join().unwrap();
    }
}
