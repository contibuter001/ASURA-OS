use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::Command;
use std::time::Duration;

pub struct HttpResponse {
    pub status: u16,
    pub reason: String,
    pub body: Vec<u8>,
}

pub fn get(url: &str, timeout: Duration, limit: usize) -> Result<HttpResponse, String> {
    if url.starts_with("https://") {
        return https_get(url, timeout, limit);
    }
    http_get(url, timeout, limit)
}

fn parse_http_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("unsupported url {url}"))?;
    let (hostport, path) = match rest.split_once('/') {
        Some((h, p)) => (h, format!("/{p}")),
        None => (rest, "/".into()),
    };
    let (host, port) = if let Some((h, p)) = hostport.split_once(':') {
        (h.to_string(), p.parse::<u16>().map_err(|e| e.to_string())?)
    } else {
        (hostport.to_string(), 80)
    };
    Ok((host, port, path))
}

fn http_get(url: &str, timeout: Duration, limit: usize) -> Result<HttpResponse, String> {
    let (host, port, path) = parse_http_url(url)?;
    let mut stream = TcpStream::connect((host.as_str(), port)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept: application/json\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    stream
        .take((limit + 8192) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    parse_http_response(&buf, limit)
}

fn parse_http_response(buf: &[u8], limit: usize) -> Result<HttpResponse, String> {
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut resp = httparse::Response::new(&mut headers);
    let parsed = resp.parse(buf).map_err(|e| e.to_string())?;
    let header_len = match parsed {
        httparse::Status::Complete(n) => n,
        httparse::Status::Partial => return Err("partial http response".into()),
    };
    let status = resp.code.unwrap_or(0);
    let reason = resp.reason.unwrap_or("").to_string();
    let mut body = buf[header_len..].to_vec();
    if body.len() > limit {
        body.truncate(limit);
    }
    Ok(HttpResponse {
        status,
        reason,
        body,
    })
}

fn https_get(url: &str, timeout: Duration, limit: usize) -> Result<HttpResponse, String> {
    let secs = timeout.as_secs().max(1);
    let out = Command::new("curl")
        .args([
            "-sS",
            "-L",
            "--max-time",
            &secs.to_string(),
            "-w",
            "\n%{http_code}",
            url,
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() && out.stdout.is_empty() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let text = out.stdout;
    let split = text.iter().rposition(|b| *b == b'\n').unwrap_or(text.len());
    let (body, code_bytes) = if split < text.len() {
        (&text[..split], &text[split + 1..])
    } else {
        (text.as_slice(), &b"0"[..])
    };
    let status: u16 = String::from_utf8_lossy(code_bytes)
        .trim()
        .parse()
        .unwrap_or(0);
    let mut body = body.to_vec();
    if body.len() > limit {
        body.truncate(limit);
    }
    Ok(HttpResponse {
        status,
        reason: if status == 200 {
            "OK".into()
        } else {
            format!("{status}")
        },
        body,
    })
}
