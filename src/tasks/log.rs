use std::{
    collections::VecDeque,
    io::Read,
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
};

pub(super) fn sensitive(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    [
        "password",
        "passwd",
        "token=",
        "token:",
        "--token",
        "token ",
        "token\"",
        "token'",
        "secret ",
        "secret\"",
        "--auth",
        "key:",
        "x-api-key",
        "--key",
        "-secret",
        "secret=",
        "secret:",
        "key=",
        "api_key",
        "api-key",
        "apikey",
        "authorization",
        "bearer ",
        "private key",
        " sk-",
        "access_key",
        "cookie:",
        "credential",
        "口令",
        "密码",
        "令牌",
        "密钥",
    ]
    .into_iter()
    .chain("ghp_ github_pat_ sk-proj-".split_ascii_whitespace())
    .any(|x| lower.contains(x))
        || lower.starts_with("sk-")
        || (lower.contains("://") && lower.contains('@'))
        || lower
            .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-')))
            .any(|t| t.len() >= 48 && t.bytes().any(|b| b.is_ascii_digit()))
}

fn sanitize(line: &[u8], secrets: &[String]) -> String {
    let mut clean = String::from_utf8_lossy(line)
        .trim_end_matches('\r')
        .to_string();
    if sensitive(&clean)
        || clean.chars().any(|c| {
            (c.is_control() && c != '\t')
                || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
    {
        return "[已遮盖]".into();
    }
    for s in secrets {
        if !s.is_empty() {
            clean = clean.replace(s, "[已遮盖]");
        }
    }
    clean
        .chars()
        .map(|c| if c == '\t' { ' ' } else { c })
        .take(1024)
        .collect()
}

fn pump(
    mut stream: impl Read + Send + 'static,
    prefix: &'static str,
    secrets: Vec<String>,
    tx: SyncSender<String>,
) {
    thread::spawn(move || {
        let mut line = Vec::with_capacity(256);
        let mut buffer = [0u8; 4096];
        while let Ok(n) = stream.read(&mut buffer) {
            for &byte in &buffer[..n] {
                if byte == b'\n' {
                    let shown = if line.len() > 4096 {
                        "[长行已省略]".into()
                    } else {
                        sanitize(&line, &secrets)
                    };
                    if tx.send(format!("{prefix}{shown}")).is_err() {
                        return;
                    }
                    line.clear();
                } else if line.len() <= 4096 {
                    line.push(byte)
                }
            }
            if n == 0 {
                if !line.is_empty() && line.len() <= 4096 {
                    let _ = tx.send(format!("{prefix}{}", sanitize(&line, &secrets)));
                }
                break;
            }
        }
    });
}

pub enum Tail {
    Off,
    On {
        rx: Receiver<String>,
        lines: VecDeque<(usize, String)>,
        total: usize,
    },
}
impl Tail {
    pub fn attach(child: &mut std::process::Child, secrets: Vec<String>) -> Self {
        let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
            return Self::Off;
        };
        let (tx, rx) = mpsc::sync_channel(256);
        pump(out, "", secrets.clone(), tx.clone());
        pump(err, "! ", secrets, tx);
        Tail::On {
            rx,
            lines: VecDeque::new(),
            total: 0,
        }
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Self::On { rx, lines, total } = self {
            for line in rx.try_iter().take(256) {
                if lines.len() >= 512 {
                    lines.pop_front();
                }
                *total += 1;
                lines.push_back((*total, line));
                changed = true;
            }
        }
        changed
    }
    pub fn lines(&self) -> impl DoubleEndedIterator<Item = &(usize, String)> {
        let list = match self {
            Self::On { lines, .. } => Some(lines),
            _ => None,
        };
        list.into_iter().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_secret_echo() {
        for s in [
            "--token=example",
            "Authorization: Bearer example",
            "\x1b[1mdo not render",
            "key=example",
            "id=ghp_example",
            "id=github_pat_example",
            "value:sk-proj-example",
        ] {
            assert_eq!(sanitize(s.as_bytes(), &[]), "[已遮盖]");
        }
        assert_eq!(
            sanitize(b"mixed localvalue", &["localvalue".into()]),
            "mixed [已遮盖]"
        );
    }
}
