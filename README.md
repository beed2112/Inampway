# Inampway

A native Linux music player in the classic 2.x style, written in Rust. It wears classic `.wsz` skins pixel for pixel, plays your music files, and streams from your Plex server.

![Main, equalizer and playlist windows with the bundled Classic skin](docs/inampway.png)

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

## 1. Clone

```bash
git clone http://freewill:8080/root/Inampway.git
cd Inampway
```

## 2. Install

### What you need

- A Debian-based Linux (Debian, Ubuntu, Mint, Kali...) with an X11 desktop. Wayland desktops work through XWayland: the classic windows place and dock themselves, which Wayland doesn't allow apps to do.
- Rust, from https://rustup.rs:

  ```bash
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
  source ~/.cargo/env
  ```

- Build packages, and `zenity` for the file dialogs:

  ```bash
  sudo apt install build-essential pkg-config libasound2-dev libdbus-1-dev zenity
  ```

### Build and install the package

```bash
cargo install cargo-deb                 # once
cargo deb                               # builds and packages: target/debian/inampway_<version>_amd64.deb
sudo apt install ./target/debian/inampway_*_amd64.deb
```

This puts `inampway` in `/usr/bin` and **Inampway** in your app menu (Audio/Video).

The package needs the same or a newer C library as the machine it was built on, so build it on the oldest system you want it to install on.

**Update** after pulling new code: `git pull`, then run `cargo deb` and the `apt install` line again.
**Remove:** `sudo apt remove inampway`. Your settings in `~/.config/inampway` are kept.

### Or run it without installing

```bash
cargo build --release
./target/release/inampway
```

`cargo test` runs the tests.

## 3. Configure Plex

Local music works without any setup. To play from a Plex Media Server, the player needs the server's address and your Plex token.

**1. Find your token.** Sign in to Plex Web (https://app.plex.tv, or `http://<server>:32400/web`), open any song or album, and choose **⋯ → Get Info → View XML**. A new tab opens; its address ends in `X-Plex-Token=xxxxxxxxxxxx`. That value is your token.

**2. Save the address and token** in `~/.config/inampway/plex.env`, readable only by you:

```bash
mkdir -p ~/.config/inampway
cat > ~/.config/inampway/plex.env <<'EOF'
PLEX_URL=http://your-server:32400
PLEX_TOKEN=your-token
EOF
chmod 600 ~/.config/inampway/plex.env
```

`PLEX_URL` is the address you'd use for Plex Web, without `/web`: a host name or IP address and port 32400, or `https://...` for a secure connection. You can also set `PLEX_URL` and `PLEX_TOKEN` as environment variables; they win over the file.

**3. Check it.** Start the player and open the library (Alt+L). It should list Artists, Albums, Playlists and Recently added. If it says Plex isn't set up, the file is missing or one of the two lines is empty. If a list shows an error, check that the server is reachable from this machine (`curl http://your-server:32400/identity`) and that the token is current: signing out of all devices in Plex cancels it.

Keep the token private: it gives full access to your Plex account.

## 4. Using it

### First start

Run `inampway`, or pick **Inampway** from the app menu. The main window opens with the equalizer and playlist docked under it. From then on it starts with the playlist, settings and window places you had when you closed it.

### Playing your music files

- Click **Eject** (or press `l`) to open files, or press **Shift+L** to open a folder (subfolders are included).
- Or drop files or folders on a window: on the main window they replace the playlist, on the playlist they're added.
- Or name them when starting: `inampway ~/Music/Album song.flac playlist.m3u`.
- In the playlist, **ADD** adds files or a folder, **REM** removes, **SEL** selects, **MISC → SORT LIST** sorts, **LIST** starts a new list or loads and saves `.m3u` playlists. Press and drag up to pick from these menus, as in the original.

### Playing from Plex

Open the library with **Alt+L**, by clicking the logo at the bottom right of the main window, or start with `inampway --library`.

| In the library | |
|---|---|
| Double-click, Enter | open a folder, or play a song (the list it's in becomes the playlist) |
| Shift+Enter | play a whole artist, album or playlist |
| Right-click, Insert | add to the playlist |
| Type | filter the list (Esc clears) |
| Backspace, click the header | back |

Plex songs and local files can share one playlist, and it is saved with your settings.

### The windows

- Drag a window by its title bar. Windows snap to each other and to the screen edges; dragging the main window moves the windows docked to it.
- **EQ** and **PL** on the main window (or Alt+G, Alt+E) show and hide the equalizer and playlist.
- Double-click the main title bar for **windowshade**, a thin bar with mini controls.
- **Ctrl+D**, or the D in the strip on the left of the main window, doubles the size. `inampway --scale 3` starts at another size (1 to 8).
- Drag the bottom-right corner of the playlist or library to resize it.
- Click the time to show the time left. Click the visualizer to switch between spectrum, oscilloscope and off.
- **Equalizer:** ON turns it on, PRESETS steps through the presets, the sliders set the preamp and the 10 bands.

### Skins

Drop a `.wsz` file on any window, use the options button (top left of the main window), or start with `inampway skin.wsz`. The skin you wear is remembered. Thousands are at the Winamp Skin Museum (https://skins.webamp.org/).

### Keys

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

Media keys and the desktop's media controls work too.

### Command line

```bash
inampway                              # last time's playlist and settings
inampway ~/Music/Album  song.flac     # play these (folders are searched)
inampway skin.wsz                     # wear a skin
inampway --library                    # open the Plex library too
inampway --scale 3                    # 1 to 8
inampway --screenshot out.png         # render the windows without a display
```

## Files

| | |
|---|---|
| `~/.config/inampway/plex.env` | Plex address and token |
| `~/.config/inampway/state` | settings and window places |
| `~/.config/inampway/playlist.tsv` | the playlist (private: Plex addresses carry the token) |

## License

MIT: see [LICENSE](LICENSE).

## Credits

The bundled `Classic.wsz` skin is MIT licensed, from Soranix, with its title bars changed to read INAMPWAY: see `assets/skins/CREDITS.txt`. The app icon is original. Not affiliated with Winamp, Nullsoft or Plex.
