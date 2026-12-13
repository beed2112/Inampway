//! Audio engine: a decoder thread (symphonia) feeding a lock-free ring that the output callback
//! (cpal) drains. Output is always interleaved stereo f32. The UI talks to it through commands and
//! reads its state from atomics.

use crate::eq::EqProcessor;
use anyhow::{anyhow, bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ringbuf::traits::{Consumer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTagKey};
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

/// Where a song comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    File(PathBuf),
    /// an HTTP(S) URL that answers Range requests (Plex)
    Url { url: String, ext: String },
}

impl Source {
    fn open(&self) -> Result<(Box<dyn MediaSource>, Option<String>, Option<u64>)> {
        match self {
            Source::File(p) => {
                let f = std::fs::File::open(p).with_context(|| format!("opening {}", p.display()))?;
                let len = f.metadata().ok().map(|m| m.len());
                let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase());
                Ok((Box::new(f), ext, len))
            }
            Source::Url { url, ext } => {
                let s = crate::http_source::HttpSource::open(url)?;
                let len = s.len();
                Ok((Box::new(s), Some(ext.clone()), len))
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct TrackInfo {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration: Option<f64>,
    pub rate: u32,
    pub channels: u16,
    pub kbps: Option<u32>,
}

/// Number of samples kept for the visualizer (mono).
pub const SCOPE_LEN: usize = 1024;

pub struct Shared {
    paused: AtomicBool,
    frames: AtomicU64,
    base: Mutex<f64>,
    out_rate: AtomicU32,
    flush: AtomicBool,
    eof: AtomicBool,
    finished: AtomicBool,
    volume: AtomicU32,
    balance: AtomicU32,
    info: Mutex<Option<TrackInfo>>,
    error: Mutex<Option<String>>,
    /// the latest output, mono, newest last
    pub scope: Mutex<Vec<f32>>,
    pub eq: Mutex<EqProcessor>,
}

enum Cmd {
    Load(Source, bool),
    Pause(bool),
    Stop,
    Seek(f64),
}

pub struct Engine {
    tx: Sender<Cmd>,
    pub shared: Arc<Shared>,
}

impl Engine {
    pub fn new() -> Engine {
        let shared = Arc::new(Shared {
            paused: AtomicBool::new(true),
            frames: AtomicU64::new(0),
            base: Mutex::new(0.0),
            out_rate: AtomicU32::new(44100),
            flush: AtomicBool::new(false),
            eof: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            volume: AtomicU32::new(0.75f32.to_bits()),
            balance: AtomicU32::new(0f32.to_bits()),
            info: Mutex::new(None),
            error: Mutex::new(None),
            scope: Mutex::new(vec![0.0; SCOPE_LEN]),
            eq: Mutex::new(EqProcessor::new(44100.0)),
        });
        let (tx, rx) = channel();
        let sh = shared.clone();
        std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || Worker::new(sh, rx).run())
            .expect("audio thread");
        Engine { tx, shared }
    }

    pub fn load(&self, src: Source, play: bool) {
        *self.shared.info.lock().unwrap() = None;
        self.shared.finished.store(false, SeqCst);
        let _ = self.tx.send(Cmd::Load(src, play));
    }
    pub fn set_paused(&self, p: bool) {
        self.shared.paused.store(p, SeqCst);
        let _ = self.tx.send(Cmd::Pause(p));
    }
    pub fn stop(&self) {
        let _ = self.tx.send(Cmd::Stop);
    }
    pub fn seek(&self, secs: f64) {
        let secs = secs.max(0.0);
        // the clock jumps now, so quick repeated seeks add up; the worker corrects it to where
        // the decoder actually landed
        *self.shared.base.lock().unwrap() = secs;
        self.shared.frames.store(0, SeqCst);
        let _ = self.tx.send(Cmd::Seek(secs));
    }
    /// 0..=1
    pub fn set_volume(&self, v: f32) {
        self.shared.volume.store(v.clamp(0.0, 1.0).to_bits(), Relaxed);
    }
    /// -1 (left) ..= 1 (right)
    pub fn set_balance(&self, b: f32) {
        self.shared.balance.store(b.clamp(-1.0, 1.0).to_bits(), Relaxed);
    }
    pub fn position(&self) -> f64 {
        let s = &self.shared;
        *s.base.lock().unwrap() + s.frames.load(Relaxed) as f64 / s.out_rate.load(Relaxed).max(1) as f64
    }
    pub fn info(&self) -> Option<TrackInfo> {
        self.shared.info.lock().unwrap().clone()
    }
    /// true once, when the song has played to its end
    pub fn take_finished(&self) -> bool {
        self.shared.finished.swap(false, SeqCst)
    }
    pub fn take_error(&self) -> Option<String> {
        self.shared.error.lock().unwrap().take()
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------- decoding

struct Dec {
    format: Box<dyn FormatReader>,
    dec: Box<dyn Decoder>,
    track: u32,
    rate: u32,
    buf: Option<SampleBuffer<f32>>,
}

fn tags_into(rev: &MetadataRevision, info: &mut TrackInfo) {
    for t in rev.tags() {
        let v = t.value.to_string();
        if v.trim().is_empty() {
            continue;
        }
        match t.std_key {
            Some(StandardTagKey::TrackTitle) => info.title = Some(v),
            Some(StandardTagKey::Artist) => info.artist = Some(v),
            Some(StandardTagKey::AlbumArtist) if info.artist.is_none() => info.artist = Some(v),
            Some(StandardTagKey::Album) => info.album = Some(v),
            _ => {}
        }
    }
}

impl Dec {
    fn open(src: &Source) -> Result<(Dec, TrackInfo)> {
        let (ms, ext, len) = src.open()?;
        let mss = MediaSourceStream::new(ms, Default::default());
        let mut hint = Hint::new();
        if let Some(e) = &ext {
            hint.with_extension(e);
        }
        let fo = FormatOptions { enable_gapless: true, ..Default::default() };
        let mut probed = symphonia::default::get_probe()
            .format(&hint, mss, &fo, &MetadataOptions::default())
            .map_err(|e| anyhow!("unsupported file: {e}"))?;
        let mut info = TrackInfo::default();
        if let Some(m) = probed.metadata.get() {
            if let Some(rev) = m.current() {
                tags_into(rev, &mut info);
            }
        }
        let mut format = probed.format;
        if let Some(rev) = format.metadata().current() {
            tags_into(rev, &mut info);
        }
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| anyhow!("no audio in this file"))?;
        let cp = &track.codec_params;
        let dec = symphonia::default::get_codecs()
            .make(cp, &DecoderOptions::default())
            .map_err(|e| anyhow!("unsupported codec: {e}"))?;
        let rate = cp.sample_rate.unwrap_or(44100);
        info.rate = rate;
        info.channels = cp.channels.map(|c| c.count() as u16).unwrap_or(2);
        if let (Some(n), Some(tb)) = (cp.n_frames, cp.time_base) {
            let t = tb.calc_time(n);
            info.duration = Some(t.seconds as f64 + t.frac);
        } else if let Some(n) = cp.n_frames {
            info.duration = Some(n as f64 / rate as f64);
        }
        if let (Some(len), Some(d)) = (len, info.duration) {
            if d > 0.0 {
                info.kbps = Some((len as f64 * 8.0 / d / 1000.0).round() as u32);
            }
        }
        let track = track.id;
        Ok((Dec { format, dec, track, rate, buf: None }, info))
    }

    /// The next chunk as interleaved stereo; None at the end.
    fn next_stereo(&mut self) -> Result<Option<Vec<f32>>> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
                Err(SymError::ResetRequired) => return Ok(None),
                Err(e) => bail!("read error: {e}"),
            };
            if packet.track_id() != self.track {
                continue;
            }
            let decoded = match self.dec.decode(&packet) {
                Ok(d) => d,
                Err(SymError::DecodeError(_)) => continue, // a damaged frame: skip it
                Err(e) => bail!("decode error: {e}"),
            };
            let spec = *decoded.spec();
            let cap = decoded.capacity() as u64;
            if self.buf.as_ref().is_none_or(|b| b.capacity() < cap as usize) {
                self.buf = Some(SampleBuffer::new(cap, spec));
            }
            let sb = self.buf.as_mut().unwrap();
            sb.copy_interleaved_ref(decoded);
            let ch = spec.channels.count().max(1);
            let s = sb.samples();
            let mut out = Vec::with_capacity(s.len() / ch * 2);
            for f in s.chunks_exact(ch) {
                let (l, r) = if ch == 1 { (f[0], f[0]) } else { (f[0], f[1]) };
                out.push(l);
                out.push(r);
            }
            if !out.is_empty() {
                return Ok(Some(out));
            }
        }
    }

    fn seek(&mut self, secs: f64) -> Result<f64> {
        let to = SeekTo::Time { time: Time::new(secs.trunc() as u64, secs.fract()), track_id: Some(self.track) };
        let r = self.format.seek(SeekMode::Accurate, to).map_err(|e| anyhow!("seek: {e}"))?;
        self.dec.reset();
        Ok(r.actual_ts as f64 / self.rate as f64)
    }
}

/// Linear-interpolation resampler for stereo, used only when the device can't run at the file's rate.
struct Resampler {
    step: f64,
    pos: f64,
    last: [f32; 2],
}

impl Resampler {
    fn new(from: u32, to: u32) -> Self {
        Resampler { step: from as f64 / to as f64, pos: 0.0, last: [0.0; 2] }
    }
    fn process(&mut self, input: &[f32]) -> Vec<f32> {
        let n = input.len() / 2;
        let frame = |i: usize| if i == 0 { self.last } else { [input[(i - 1) * 2], input[(i - 1) * 2 + 1]] };
        let mut out = Vec::with_capacity((n as f64 / self.step) as usize * 2 + 4);
        while self.pos + 1.0 <= n as f64 {
            let i = self.pos as usize;
            let t = (self.pos - i as f64) as f32;
            let (a, b) = (frame(i), frame(i + 1));
            out.push(a[0] + (b[0] - a[0]) * t);
            out.push(a[1] + (b[1] - a[1]) * t);
            self.pos += self.step;
        }
        self.pos -= n as f64;
        if n > 0 {
            self.last = frame(n);
        }
        out
    }
}

// ---------------------------------------------------------------- output

struct Out {
    _stream: cpal::Stream,
    prod: HeapProd<f32>,
    rate: u32,
}

fn open_output(shared: &Arc<Shared>, want_rate: u32) -> Result<Out> {
    let host = cpal::default_host();
    let dev = host.default_output_device().ok_or_else(|| anyhow!("no audio output device"))?;
    let fits = dev
        .supported_output_configs()
        .map(|cs| {
            cs.into_iter().any(|c| {
                c.channels() == 2
                    && c.sample_format() == cpal::SampleFormat::F32
                    && c.min_sample_rate().0 <= want_rate
                    && want_rate <= c.max_sample_rate().0
            })
        })
        .unwrap_or(false);
    let rate = if fits { want_rate } else { dev.default_output_config()?.sample_rate().0 };
    let cfg = cpal::StreamConfig { channels: 2, sample_rate: cpal::SampleRate(rate), buffer_size: cpal::BufferSize::Default };

    // about 0.3 s of sound queued between the decoder and the speakers
    let rb = HeapRb::<f32>::new((rate as usize * 2 * 3) / 10);
    let (prod, cons) = rb.split();
    let sh = shared.clone();
    sh.eq.lock().unwrap().set_rate(rate as f32);
    let stream = dev.build_output_stream(
        &cfg,
        callback(sh, cons),
        |e| eprintln!("audio output: {e}"),
        None,
    )?;
    stream.play()?;
    Ok(Out { _stream: stream, prod, rate })
}

fn callback(sh: Arc<Shared>, mut cons: HeapCons<f32>) -> impl FnMut(&mut [f32], &cpal::OutputCallbackInfo) + Send + 'static {
    move |out: &mut [f32], _| {
        if sh.flush.load(Acquire) {
            cons.clear();
            sh.flush.store(false, Release);
        }
        if sh.paused.load(Relaxed) {
            out.fill(0.0);
            return;
        }
        let n = cons.pop_slice(out);
        out[n..].fill(0.0);
        sh.frames.fetch_add((n / 2) as u64, Relaxed);
        if n == 0 && sh.eof.load(Acquire) && !sh.finished.load(Relaxed) {
            sh.finished.store(true, Release);
            sh.eof.store(false, Release);
        }
        let played = &mut out[..n];
        if let Ok(mut eq) = sh.eq.try_lock() {
            eq.process(played);
        }
        // the visualizer sees the music before the volume, as the original's did
        if let Ok(mut sc) = sh.scope.try_lock() {
            let m = n / 2;
            let keep = SCOPE_LEN.saturating_sub(m);
            sc.copy_within(SCOPE_LEN - keep.., 0);
            let start = m.saturating_sub(SCOPE_LEN);
            for (i, f) in played.chunks_exact(2).skip(start).enumerate() {
                sc[keep + i] = (f[0] + f[1]) * 0.5;
            }
        }
        let v = f32::from_bits(sh.volume.load(Relaxed));
        let b = f32::from_bits(sh.balance.load(Relaxed));
        let g = v * v; // closer to how loud it sounds
        let (gl, gr) = (g * (1.0 - b.max(0.0)), g * (1.0 + b.min(0.0)));
        for f in played.chunks_exact_mut(2) {
            f[0] *= gl;
            f[1] *= gr;
        }
    }
}

// ---------------------------------------------------------------- worker thread

struct Worker {
    sh: Arc<Shared>,
    rx: Receiver<Cmd>,
    out: Option<Out>,
    dec: Option<Dec>,
    rs: Option<Resampler>,
    pending: Vec<f32>,
    at_end: bool,
}

impl Worker {
    fn new(sh: Arc<Shared>, rx: Receiver<Cmd>) -> Self {
        Worker { sh, rx, out: None, dec: None, rs: None, pending: Vec::new(), at_end: false }
    }

    fn fail(&mut self, e: anyhow::Error) {
        eprintln!("audio: {e:#}");
        *self.sh.error.lock().unwrap() = Some(format!("{e:#}"));
        self.stop();
    }

    /// Empties the queue, waiting for the callback to drop what it holds.
    fn flush(&mut self) {
        self.pending.clear();
        if self.out.is_none() {
            return;
        }
        self.sh.flush.store(true, Release);
        let until = Instant::now() + Duration::from_millis(300);
        while self.sh.flush.load(Acquire) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.sh.flush.store(false, Release);
    }

    fn reset_clock(&self, base: f64) {
        *self.sh.base.lock().unwrap() = base;
        self.sh.frames.store(0, SeqCst);
    }

    fn stop(&mut self) {
        self.dec = None;
        self.at_end = false;
        self.sh.paused.store(true, SeqCst);
        self.sh.eof.store(false, SeqCst);
        self.flush();
        self.reset_clock(0.0);
    }

    fn load(&mut self, src: Source, play: bool) -> Result<()> {
        self.stop();
        let (dec, info) = Dec::open(&src)?;
        if self.out.as_ref().is_none_or(|o| o.rate != dec.rate) {
            self.out = None; // close the old stream first
            self.out = Some(open_output(&self.sh, dec.rate)?);
        }
        let out_rate = self.out.as_ref().unwrap().rate;
        self.rs = (out_rate != dec.rate).then(|| Resampler::new(dec.rate, out_rate));
        self.sh.out_rate.store(out_rate, SeqCst);
        self.sh.eq.lock().unwrap().reset();
        self.dec = Some(dec);
        self.flush();
        self.reset_clock(0.0);
        self.sh.finished.store(false, SeqCst);
        *self.sh.info.lock().unwrap() = Some(info);
        self.sh.paused.store(!play, SeqCst);
        Ok(())
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Load(src, play) => {
                if let Err(e) = self.load(src, play) {
                    self.fail(e);
                }
            }
            Cmd::Pause(p) => self.sh.paused.store(p, SeqCst),
            Cmd::Stop => self.stop(),
            Cmd::Seek(t) => {
                let Some(d) = self.dec.as_mut() else { return };
                match d.seek(t) {
                    Ok(actual) => {
                        self.at_end = false;
                        self.sh.eof.store(false, SeqCst);
                        self.sh.finished.store(false, SeqCst);
                        self.flush();
                        self.reset_clock(actual);
                        if let Some(rs) = self.rs.as_mut() {
                            rs.pos = 0.0;
                        }
                    }
                    Err(e) => eprintln!("audio: {e:#}"),
                }
            }
        }
    }

    fn run(mut self) {
        loop {
            let feeding = self.dec.is_some() && !self.at_end && !self.sh.paused.load(Relaxed);
            let cmd = if feeding {
                self.rx.try_recv().map_err(|e| match e {
                    std::sync::mpsc::TryRecvError::Empty => RecvTimeoutError::Timeout,
                    std::sync::mpsc::TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
                })
            } else {
                self.rx.recv_timeout(Duration::from_millis(50))
            };
            match cmd {
                Ok(c) => {
                    self.handle(c);
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if !feeding {
                continue;
            }
            if self.pending.is_empty() {
                match self.dec.as_mut().unwrap().next_stereo() {
                    Ok(Some(chunk)) => {
                        self.pending = match self.rs.as_mut() {
                            Some(rs) => rs.process(&chunk),
                            None => chunk,
                        }
                    }
                    Ok(None) => {
                        self.at_end = true;
                        self.sh.eof.store(true, Release);
                        continue;
                    }
                    Err(e) => {
                        // a broken stream mid-song: end the song here
                        eprintln!("audio: {e:#}");
                        self.at_end = true;
                        self.sh.eof.store(true, Release);
                        continue;
                    }
                }
            }
            let Some(out) = self.out.as_mut() else { continue };
            let n = out.prod.push_slice(&self.pending);
            self.pending.drain(..n);
            if !self.pending.is_empty() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

/// Reads a song's tags and length without playing it.
pub fn probe(src: &Source) -> Result<TrackInfo> {
    let (mut d, mut info) = Dec::open(src)?;
    if info.duration.is_none() {
        // no length in the header (some MP3s): count the packets
        let mut frames = 0u64;
        while let Ok(p) = d.format.next_packet() {
            if p.track_id() == d.track {
                frames += p.dur;
            }
        }
        if frames > 0 {
            info.duration = Some(frames as f64 / d.rate as f64);
        }
    }
    Ok(info)
}

/// File extensions the decoder handles.
pub const AUDIO_EXTS: &[&str] = &["mp3", "flac", "ogg", "oga", "wav", "m4a", "mp4", "aac", "alac", "aiff", "aif", "caf", "mka", "webm"];

pub fn is_audio(p: &std::path::Path) -> bool {
    p.extension().map(|e| AUDIO_EXTS.contains(&e.to_string_lossy().to_lowercase().as_str())).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_keeps_length_ratio() {
        let mut r = Resampler::new(44100, 48000);
        let input = vec![0.5f32; 44100 * 2];
        let out = r.process(&input);
        let frames = out.len() / 2;
        assert!((frames as i64 - 48000).abs() <= 2, "{frames}");
    }

    #[test]
    fn decodes_a_wav() {
        // 0.5 s of a 440 Hz tone, 22050 Hz mono, 16-bit
        let rate = 22050u32;
        let n = rate / 2;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + n * 2).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        wav.extend_from_slice(&(rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(n * 2).to_le_bytes());
        for i in 0..n {
            let s = ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 12000.0) as i16;
            wav.extend_from_slice(&s.to_le_bytes());
        }
        let dir = std::env::temp_dir().join(format!("inampway-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("tone.wav");
        std::fs::write(&p, &wav).unwrap();
        let (mut d, info) = Dec::open(&Source::File(p.clone())).unwrap();
        assert_eq!(info.rate, rate);
        assert_eq!(info.channels, 1);
        assert!((info.duration.unwrap() - 0.5).abs() < 0.01);
        let mut total = 0;
        while let Some(c) = d.next_stereo().unwrap() {
            total += c.len() / 2;
        }
        assert_eq!(total, n as usize);
        std::fs::remove_dir_all(&dir).ok();
    }
}
