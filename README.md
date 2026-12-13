# pmAniW-rs

A native Linux music player in the classic 2.x style, written in Rust. It wears classic `.wsz` skins pixel for pixel and will play local files and music from a Plex server.

![The main window with the bundled Classic skin](docs/classic.png)

## Status

| Phase | What | State |
|---|---|---|
| 1 | Skin loader and renderer, main window: buttons, sliders, toggles, LCD font, time digits | done (simulated clock, no audio yet) |
| 2 | Local playback (symphonia + cpal) | next |
| 3 | Equalizer and playlist windows, docking | |
| 4 | Plex source | |
| 5 | Visualizer, MPRIS, packaging (.deb, AppImage) | |

## Build and run

```bash
cargo build --release
./target/release/pmaniw                     # bundled Classic skin, 2x size
./target/release/pmaniw path/to/skin.wsz    # any classic skin
./target/release/pmaniw --scale 3           # 1 to 8
./target/release/pmaniw --screenshot out.png   # render one frame without a display
cargo test
```

Drop a `.wsz` file on the window to wear it. Thousands of skins are at the Winamp Skin Museum (https://skins.webamp.org/).

**Keys:** `z` previous, `x` play, `c` pause, `v` stop, `b` next, ←/→ seek 5 s, ↑/↓ or mouse wheel volume, `Ctrl+D` double size (or click the D in the bar on the left). Click the time to show the time left. Drag the title bar to move the window.

## Notes

- It runs on X11, or through XWayland on Wayland desktops. The classic windows place and dock themselves, which Wayland doesn't allow.
- Needs `libxkbcommon-x11` and `libX11` at run time; audio (phase 2) will need `libasound2-dev` to build.

## Credits

The bundled `Classic.wsz` skin is MIT licensed, from Soranix: see `assets/skins/CREDITS.txt`.
