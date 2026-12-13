//! File dialogs through zenity (or kdialog), run on their own thread so the player keeps going.

use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};

#[derive(Debug)]
pub enum Pick {
    /// files or folders to play, replacing the playlist
    Play(Vec<PathBuf>),
    /// files or folders to add to the end of the playlist
    Add(Vec<PathBuf>),
    Skin(PathBuf),
}

#[derive(Clone, Copy, Debug)]
pub enum Kind {
    PlayFiles,
    PlayFolder,
    AddFiles,
    AddFolder,
    Skin,
}

fn run(kind: Kind) -> Option<Vec<PathBuf>> {
    let audio = format!(
        "Audio files | {}",
        crate::audio::AUDIO_EXTS.iter().chain(["m3u", "m3u8"].iter()).map(|e| format!("*.{e} *.{}", e.to_uppercase())).collect::<Vec<_>>().join(" ")
    );
    let (title, folder, multi, filter) = match kind {
        Kind::PlayFiles => ("Open files", false, true, audio.as_str()),
        Kind::AddFiles => ("Add files", false, true, audio.as_str()),
        Kind::PlayFolder => ("Open folder", true, false, ""),
        Kind::AddFolder => ("Add folder", true, false, ""),
        Kind::Skin => ("Load a skin", false, false, "Skins | *.wsz *.WSZ *.zip"),
    };
    let mut z = Command::new("zenity");
    z.args(["--file-selection", "--title", title, "--separator", "\n"]);
    if folder {
        z.arg("--directory");
    }
    if multi {
        z.arg("--multiple");
    }
    if !filter.is_empty() {
        z.args(["--file-filter", filter, "--file-filter", "All files | *"]);
    }
    let out = match z.output() {
        Ok(o) => o,
        Err(_) => {
            // no zenity: try kdialog
            let mut k = Command::new("kdialog");
            if folder {
                k.args(["--getexistingdirectory", "."]);
            } else {
                k.args(["--getopenfilename", "."]);
                if multi {
                    k.args(["--multiple", "--separate-output"]);
                }
            }
            k.output().ok()?
        }
    };
    if !out.status.success() {
        return None;
    }
    let paths: Vec<PathBuf> = String::from_utf8_lossy(&out.stdout).lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect();
    (!paths.is_empty()).then_some(paths)
}

/// Opens a dialog; its answer arrives on the returned channel (nothing if cancelled).
pub fn open(kind: Kind) -> Receiver<Pick> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        if let Some(p) = run(kind) {
            let pick = match kind {
                Kind::PlayFiles | Kind::PlayFolder => Pick::Play(p),
                Kind::AddFiles | Kind::AddFolder => Pick::Add(p),
                Kind::Skin => Pick::Skin(p[0].clone()),
            };
            let _ = tx.send(pick);
        }
    });
    rx
}
