# pmAniW-rs

A native Linux music player in the classic 2.x style, written in Rust. It wears classic `.wsz` skins pixel for pixel, plays your music files, and streams from your Plex server.

![Main, equalizer and playlist windows with the bundled Classic skin](docs/classic.png)

- **Skins:** any classic `.wsz` skin, drawn from its own sprite sheets at the original positions and scaled up in whole steps (2× by default), so it stays crisp. Thousands of skins are at the Winamp Skin Museum (https://skins.webamp.org/).
- **Windows:** main, equalizer, playlist and Plex library. They snap to each other and to the screen edges, and the main window pulls its docked stack along. Windowshade mode (double-click the title bar). Double size (Ctrl+D).
- **Playback:** MP3, FLAC, Ogg Vorbis, WAV, AAC/M4A, ALAC, AIFF (symphonia). Seek, shuffle, repeat, volume and balance.
- **Equalizer:** 10 bands and a preamp, with presets.
- **Visualizer:** a spectrum analyzer with falling peaks, or an oscilloscope, in the skin's colours. Click it to switch modes.
- **Playlist:** resizable. Select with Ctrl/Shift, double-click to play. The skin's ADD/REM/SEL/MISC/LIST menus. Load and save `.m3u`.
- **Plex:** Artists → Albums → Tracks, Albums, Playlists and Recently added, with type-to-filter. Songs stream straight from the server and can be seeked.
- **Desktop:** media keys and the desktop's media controls (MPRIS).
- **Memory:** it remembers the playlist, window places, equalizer and settings between runs.
- **Light:** about 25 MB of memory and a few percent of one CPU core while playing.

## Install

```bash
sudo apt install ./target/debian/pmaniw_<version>_amd64.deb   # after building it, below
```

It runs on X11, or through XWayland on Wayland desktops: the classic windows place and dock themselves, which Wayland doesn't allow. It needs `zenity` (or `kdialog`) for file dialogs.

## Build

```bash
sudo apt install libasound2-dev libdbus-1-dev pkg-config   # build dependencies
cargo build --release
cargo test
cargo deb            # the .deb (cargo install cargo-deb)
```

## Run

```bash
pmaniw                              # last time's playlist and settings
pmaniw ~/Music/Album  song.flac     # play these (folders are searched)
pmaniw skin.wsz                     # wear a skin (or drop one on a window)
pmaniw --library                    # open the Plex library too
pmaniw --scale 3                    # 1 to 8
pmaniw --screenshot out.png         # render the windows without a display
```

## Plex

Put your server's address and token in `~/.config/pmaniw/plex.env`:

```
PLEX_URL=http://your-server:32400
PLEX_TOKEN=your-token
```

You can also use the `PLEX_URL` and `PLEX_TOKEN` environment variables. To find your token, open any item in Plex Web and choose **⋯ → Get Info → View XML**; the token is the `X-Plex-Token=` value at the end of the address.

Open the library with **Alt+L**, by clicking the logo at the bottom right of the main window, or with `--library`.

| In the library | |
|---|---|
| Double-click, Enter | open a folder, or play a song (the list it's in becomes the playlist) |
| Shift+Enter | play a whole artist, album or playlist |
| Right-click, Insert | add to the playlist |
| Type | filter the list (Esc clears) |
| Backspace, click the header | back |

## Keys

| Key | |
|---|---|
| z x c v b | previous, play, pause, stop, next |
| Space | pause |
| ← → | seek 5 s |
| ↑ ↓, mouse wheel | volume |
| l, Shift+L | open files, open a folder |
| s, r | shuffle, repeat |
| Ctrl+D | double size |
| Alt+G, Alt+E, Alt+L | equalizer, playlist, Plex library |
| In the playlist: ↑ ↓ Enter Delete Ctrl+A | select, play, remove, select all |

Click the time to show the time left. Click the visualizer to switch modes. The options button (top left) loads a skin.

## Files

| | |
|---|---|
| `~/.config/pmaniw/plex.env` | Plex address and token |
| `~/.config/pmaniw/state` | settings and window places |
| `~/.config/pmaniw/playlist.tsv` | the playlist (private: Plex addresses carry the token) |

## Credits

The bundled `Classic.wsz` skin is MIT licensed, from Soranix, with its title lettering changed to read PMANIW: see `assets/skins/CREDITS.txt`. The app icon is original. Not affiliated with Winamp, Nullsoft or Plex.
