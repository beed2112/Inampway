//! A seekable byte source over HTTP Range requests, so streamed songs (Plex) can be decoded and
//! seeked like files. It reads ahead in chunks and keeps the last one.

use anyhow::{anyhow, Result};
use std::io::{self, Read, Seek, SeekFrom};
use std::time::Duration;
use symphonia::core::io::MediaSource;

const CHUNK: u64 = 512 * 1024;

pub struct HttpSource {
    agent: ureq::Agent,
    url: String,
    len: Option<u64>,
    pos: u64,
    chunk_start: u64,
    chunk: Vec<u8>,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .build()
}

impl HttpSource {
    pub fn open(url: &str) -> Result<HttpSource> {
        let mut s = HttpSource { agent: agent(), url: url.to_string(), len: None, pos: 0, chunk_start: 0, chunk: Vec::new() };
        s.fetch(0).map_err(|e| anyhow!("{e}"))?;
        Ok(s)
    }

    pub fn len(&self) -> Option<u64> {
        self.len
    }

    fn fetch(&mut self, at: u64) -> io::Result<()> {
        let end = at + CHUNK - 1;
        let resp = self
            .agent
            .get(&self.url)
            .set("Range", &format!("bytes={at}-{end}"))
            .call()
            .map_err(|e| io::Error::other(redact(&e.to_string())))?;
        let ranged = resp.status() == 206;
        if let Some(total) = resp.header("Content-Range").and_then(|v| v.rsplit('/').next()).and_then(|v| v.parse().ok()) {
            self.len = Some(total);
        } else if !ranged {
            if let Some(l) = resp.header("Content-Length").and_then(|v| v.parse().ok()) {
                self.len = Some(l);
            }
        }
        let mut buf = Vec::with_capacity(CHUNK as usize);
        if ranged {
            resp.into_reader().take(CHUNK).read_to_end(&mut buf)?;
            self.chunk_start = at;
        } else {
            // a server without Range support: the whole file, once
            resp.into_reader().read_to_end(&mut buf)?;
            self.chunk_start = 0;
            self.len = Some(buf.len() as u64);
        }
        self.chunk = buf;
        Ok(())
    }
}

/// Error messages can carry the URL; keep the token out of logs.
pub fn redact(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("X-Plex-Token=") {
        out.push_str(&rest[..i + 13]);
        out.push_str("***");
        rest = &rest[i + 13..];
        let end = rest.find(|c: char| c == '&' || c.is_whitespace() || c == '"' || c == ')').unwrap_or(rest.len());
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

impl Read for HttpSource {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.len.is_some_and(|l| self.pos >= l) || out.is_empty() {
            return Ok(0);
        }
        let in_chunk = self.pos >= self.chunk_start && self.pos < self.chunk_start + self.chunk.len() as u64;
        if !in_chunk {
            self.fetch(self.pos)?;
            if self.pos < self.chunk_start || self.pos >= self.chunk_start + self.chunk.len() as u64 {
                return Ok(0);
            }
        }
        let off = (self.pos - self.chunk_start) as usize;
        let n = out.len().min(self.chunk.len() - off);
        out[..n].copy_from_slice(&self.chunk[off..off + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for HttpSource {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let p = match to {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::Current(d) => self.pos as i64 + d,
            SeekFrom::End(d) => self.len.ok_or_else(|| io::Error::other("unknown length"))? as i64 + d,
        };
        if p < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before start"));
        }
        self.pos = p as u64;
        Ok(self.pos)
    }
}

impl MediaSource for HttpSource {
    fn is_seekable(&self) -> bool {
        self.len.is_some()
    }
    fn byte_len(&self) -> Option<u64> {
        self.len
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn redacts_tokens() {
        let s = super::redact("GET http://h:32400/a?X-Plex-Token=abc123&download=1 failed");
        assert_eq!(s, "GET http://h:32400/a?X-Plex-Token=***&download=1 failed");
    }
}
