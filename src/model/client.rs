use anyhow::{bail, ensure, Context, Result};
use std::{
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const MAX: usize = 256 * 1024;

pub(super) fn connect(port: u16, cancel: &AtomicBool) -> Result<TcpStream> {
    ensure!(!cancel.load(Ordering::Relaxed), "已取消");
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let socket =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).context("本机模型未连接")?;
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    socket.set_read_timeout(Some(Duration::from_millis(200)))?;
    Ok(socket)
}

pub(super) fn write(
    stream: &mut TcpStream,
    port: u16,
    body: &[u8],
    cancel: &AtomicBool,
) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "已取消");
    write!(stream,"POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",body.len())?;
    stream.write_all(body)?;
    Ok(())
}

fn end(bytes: &[u8], marker: &[u8]) -> Option<usize> {
    bytes.windows(marker.len()).position(|w| w == marker)
}

fn chunks(mut bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut payload = vec![];
    while let Some(n) = end(bytes, b"\r\n") {
        let len = usize::from_str_radix(
            std::str::from_utf8(&bytes[..n])?.split(';').next().unwrap(),
            16,
        )?;
        ensure!(len <= MAX, "本机模型响应过大");
        bytes = &bytes[n + 2..];
        if bytes.len() < len + 2 {
            return Ok(None);
        }
        ensure!(bytes[len..].starts_with(b"\r\n"), "分块响应无效");
        if len == 0 {
            return Ok(Some(payload));
        }
        payload.extend_from_slice(&bytes[..len]);
        bytes = &bytes[len + 2..];
    }
    Ok(None)
}

fn decode(raw: &[u8], eof: bool) -> Result<Option<Vec<u8>>> {
    let Some(offset) = end(raw, b"\r\n\r\n") else {
        ensure!(raw.len() <= 16384, "本机响应头过长");
        return Ok(None);
    };
    let mut headers = std::str::from_utf8(&raw[..offset])?.lines();
    let mut status = headers
        .next()
        .context("本机模型未响应")?
        .split_ascii_whitespace();
    ensure!(
        matches!(status.next(), Some("HTTP/1.1" | "HTTP/1.0")) && status.next() == Some("200"),
        "本机模型请求失败"
    );
    let mut length = None;
    let mut chunked = false;
    for line in headers {
        let (name, value) = line.split_once(':').context("本机响应头无效")?;
        if name.eq_ignore_ascii_case("content-length") {
            let n = value.trim().parse::<usize>()?;
            ensure!(length.is_none() && n <= MAX, "本机响应长度无效");
            length = Some(n);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            ensure!(
                value.trim().eq_ignore_ascii_case("chunked"),
                "不支持此传输格式"
            );
            chunked = true;
        }
    }
    let bytes = &raw[offset + 4..];
    if chunked {
        ensure!(length.is_none(), "本机响应长度冲突");
        return chunks(bytes);
    }
    Ok(match length {
        Some(n) if bytes.len() >= n => Some(bytes[..n].to_owned()),
        None if eof => Some(bytes.to_owned()),
        _ => None,
    })
}

pub(super) fn read(stream: &mut TcpStream, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut buf = [0u8; 8192];
    let mut raw = vec![];
    loop {
        ensure!(!cancel.load(Ordering::Relaxed), "已取消");
        ensure!(Instant::now() < deadline, "本机模型超时");
        let count = match stream.read(&mut buf) {
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                continue
            }
            Err(_) => bail!("本机模型连接中断"),
        };
        ensure!(raw.len() + count <= MAX, "本机模型响应过大");
        raw.extend_from_slice(&buf[..count]);
        if let Some(body) = decode(&raw, count == 0)? {
            return Ok(body);
        }
        ensure!(count > 0, "本机模型响应不完整");
    }
}

#[test]
fn no_redirects_or_ambiguous_lengths() {
    assert!(decode(
        b"HTTP/1.1 307 Redirect\r\nLocation: https://example.org\r\n\r\n",
        true
    )
    .is_err());
    assert!(decode(
        b"HTTP/1.1 200 OK\r\nContent-Length: 42\r\nTransfer-encoding: chunked\r\n\r\n",
        true
    )
    .is_err());
    assert_eq!(
        decode(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}\r\n0\r\n\r\n",
            false
        )
        .unwrap()
        .unwrap(),
        b"{}"
    );
    assert!(
        decode(b"HTTP/1.0 200 OK\r\nContent-Length: 20\r\n\r\n{}", true)
            .unwrap()
            .is_none()
    );
}
