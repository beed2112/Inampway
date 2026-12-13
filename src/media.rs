//! Media keys and the desktop's media controls (MPRIS over D-Bus, through souvlaki): the song's
//! title, artist and length are shown there, and play / pause / next / previous / seek / volume
//! from the desktop reach the player.

use crate::core::{Core, PlayState};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

pub struct Media {
    controls: Option<MediaControls>,
    rx: Receiver<MediaControlEvent>,
    shown: Option<(usize, String, PlayState, Option<u64>)>,
    last_pos: f64,
}

pub enum Request {
    None,
    Raise,
    Quit,
}

impl Media {
    pub fn new() -> Media {
        let (tx, rx) = channel();
        let cfg = PlatformConfig { dbus_name: "inampway", display_name: "Inampway", hwnd: None };
        let controls = MediaControls::new(cfg).ok().and_then(|mut c| {
            c.attach(move |e| {
                let _ = tx.send(e);
            })
            .ok()?;
            Some(c)
        });
        if controls.is_none() {
            eprintln!("media keys: no D-Bus session; desktop media controls are off");
        }
        Media { controls, rx, shown: None, last_pos: 0.0 }
    }

    /// Tells the desktop what's playing, when it changes (or the position jumps).
    pub fn update(&mut self, core: &Core) {
        let Some(c) = self.controls.as_mut() else { return };
        let title = core.current().map(|e| e.title.clone()).unwrap_or_default();
        let dur = core.duration().map(|d| d.round() as u64);
        let key = (core.cur, title.clone(), core.state, dur);
        let pos = core.position();
        let jumped = (pos - self.last_pos).abs() > 2.0;
        self.last_pos = pos;
        if self.shown.as_ref() == Some(&key) && !jumped {
            return;
        }
        if self.shown.as_ref().map(|s| (&s.0, &s.1, &s.3)) != Some((&key.0, &key.1, &key.3)) {
            let info = core.info.as_ref();
            let (artist, song) = match (info.and_then(|i| i.artist.clone()), info.and_then(|i| i.title.clone())) {
                (a, Some(t)) => (a, t),
                _ => match title.split_once(" - ") {
                    Some((a, t)) => (Some(a.to_string()), t.to_string()),
                    None => (None, title.clone()),
                },
            };
            let album = info.and_then(|i| i.album.clone());
            let _ = c.set_metadata(MediaMetadata {
                title: Some(&song),
                artist: artist.as_deref(),
                album: album.as_deref(),
                duration: dur.map(Duration::from_secs),
                cover_url: None,
            });
        }
        let progress = Some(MediaPosition(Duration::from_secs_f64(pos.max(0.0))));
        let _ = c.set_playback(match core.state {
            PlayState::Playing => MediaPlayback::Playing { progress },
            PlayState::Paused => MediaPlayback::Paused { progress },
            PlayState::Stopped => MediaPlayback::Stopped,
        });
        self.shown = Some(key);
    }

    /// Applies what the desktop asked for.
    pub fn poll(&mut self, core: &mut Core) -> (bool, Request) {
        let mut changed = false;
        let mut req = Request::None;
        while let Ok(e) = self.rx.try_recv() {
            changed = true;
            match e {
                MediaControlEvent::Play => {
                    if core.state != PlayState::Playing {
                        core.play()
                    }
                }
                MediaControlEvent::Pause => {
                    if core.state == PlayState::Playing {
                        core.pause()
                    }
                }
                MediaControlEvent::Toggle => match core.state {
                    PlayState::Stopped => core.play(),
                    _ => core.pause(),
                },
                MediaControlEvent::Next => core.next(),
                MediaControlEvent::Previous => core.prev(),
                MediaControlEvent::Stop => core.stop(),
                MediaControlEvent::Seek(d) => core.seek_by(if d == SeekDirection::Forward { 5.0 } else { -5.0 }),
                MediaControlEvent::SeekBy(d, t) => core.seek_by(if d == SeekDirection::Forward { t.as_secs_f64() } else { -t.as_secs_f64() }),
                MediaControlEvent::SetPosition(MediaPosition(t)) => core.seek(t.as_secs_f64()),
                MediaControlEvent::SetVolume(v) => core.set_volume(v * 100.0),
                MediaControlEvent::Raise => req = Request::Raise,
                MediaControlEvent::Quit => req = Request::Quit,
                MediaControlEvent::OpenUri(_) => {}
            }
        }
        (changed, req)
    }
}
