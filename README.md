# VI-Trim

**Fast, lossless Windows desktop video splitter built in pure Rust.**

VI-Trim splits large video files of any format into smaller chunks strictly under a target size limit (default **2 GB / 2,000 MB**)—without re-encoding, without losing quality, and without touching a command line.

[![Built with Rust](https://img.shields.io/badge/Built%20with-Rust-orange?logo=rust)](https://www.rust-lang.org/)
[![GUI: egui / eframe](https://img.shields.io/badge/GUI-eframe%20%2F%20egui-blue)](https://github.com/emilk/egui)
[![Platform: Windows](https://img.shields.io/badge/Platform-Windows%20x64-0078D6?logo=windows)](https://www.microsoft.com/windows)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)

---

## Why VI-Trim?

Uploading large screen recordings, raw camera footage, or long videos to platforms with strict file-size caps (such as Telegram, WhatsApp, Discord, or web portals) usually forces you to manually trim clips or wait through slow video re-encodes.

VI-Trim solves this in three clicks:
1. **Drag & drop** any video file onto the window (or pick one via the native file dialog).
2. **Choose your size cap** (`2 GB` default, `1 GB`, `500 MB`, or `50 MB`).
3. **Click Trim Video** — chunks appear right next to the original file (`video_part01.mp4`, `video_part02.mp4`, etc.).

---

## Key Features

- **Lossless Stream Copy (`-c copy`):** Copies raw video, audio, and subtitle streams directly without re-encoding. Splitting multi-gigabyte files takes seconds (limited mainly by disk speed) while preserving original video quality.
- **Broad Format Support:** Handles `.mp4`, `.mkv`, `.mov`, `.avi`, `.webm`, `.wmv`, `.flv`, `.m4v`, `.ts`, and any other container supported by FFmpeg.
- **Smart Size Enforcement:** Accounts for variable bitrate (VBR) fluctuations, keyframe alignment, and container headers using a proportional safety buffer so output parts stay below the configured cap.
- **Clean Playback on Every Part:** Resets timestamps (`-avoid_negative_ts make_zero`) on each segment so every chunk plays cleanly from `00:00` in standard media players.
- **Pre-Flight Safety Guards:**
  - Rejects non-video files (including audio files with embedded cover art).
  - Skips unnecessary work if the file is already under the size limit.
  - Verifies available free disk space in the target folder before writing.
- **Responsive UI & Instant Cancellation:** Runs probing and splitting on background worker threads with live progress tracking. Cancelling mid-split terminates the worker process and cleans up partial files.
- **Collision-Safe Output:** Automatically numbers chunks with zero-padding (`_part01`, `_part02`) and avoids overwriting existing files from earlier runs.

---

## How It Works Under the Hood

Because real-world videos use variable bitrates, slicing purely by equal time intervals can still produce oversized chunks during high-motion scenes. Instead, VI-Trim uses an iterative byte-capped loop:

1. **Probe (`ffprobe`):** Extracts container metadata, duration, and stream details via JSON output.
2. **Guard:** Confirms free space on the target volume and checks whether splitting is needed.
3. **Iterative Split (`ffmpeg`):** Seeks to the current timestamp (`-ss`), stream-copies up to the safe byte ceiling (`-fs`), and streams machine-readable progress (`-progress pipe:1`) to the UI.
4. **Advance:** Probes the newly written chunk to read its exact keyframe-aligned duration, advances the start offset, and repeats until the full video is processed.

---

## Project Architecture

```text
vitrim/
├── bin/                     # Local FFmpeg & FFprobe binaries (gitignored)
├── src/
│   ├── main.rs              # Application entry point & eframe window setup
│   ├── error.rs             # Typed domain errors via thiserror
│   ├── engine/
│   │   ├── mod.rs
│   │   ├── binary.rs        # Locates FFmpeg/FFprobe & spawns hidden processes
│   │   ├── probe.rs         # FFprobe JSON parser & video stream validator
│   │   ├── guard.rs         # Size-limit & free disk space pre-flight checks
│   │   └── splitter.rs      # Iterative stream-copy splitter & progress stream
│   └── ui/
│       ├── mod.rs
│       ├── state.rs         # Finite state machine & background mpsc worker
│       └── view.rs          # Drag-and-drop interface, controls & progress bar
├── Cargo.toml
└── README.md
```

---

## Getting Started (Development)

### Prerequisites

- **Rust toolchain** (stable, Windows x64) — [rustup.rs](https://rustup.rs/)
- **FFmpeg & FFprobe** (Windows x64 build — e.g., LGPL shared or essentials release from [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds/releases) or [gyan.dev](https://www.gyan.dev/ffmpeg/builds/))

### 1. Clone the Repository

```bash
git clone [https://github.com/](https://github.com/)<your-username>/vitrim.git
cd vitrim
```

### 2. Add FFmpeg Binaries

Create a `bin/` folder in the project root and copy `ffmpeg.exe` and `ffprobe.exe` (plus the `.dll` files if using a shared build) into it:

```bash
mkdir -p bin
# Copy ffmpeg.exe, ffprobe.exe (and any *.dll files) into ./bin/
```

### 3. Run in Development Mode

```bash
cargo run
```

When the app launches, check the bottom-left status indicator—it should display **`● FFmpeg Ready`**.

---

## Building a Release & Windows Installer

### Build the Standalone Release Binary

```bash
cargo build --release
```

The compiled executable will be generated at `target/release/vitrim.exe`.

### Build the Windows Setup Wizard (`NSIS`)

VI-Trim uses [`cargo-packager`](https://github.com/crabnebula-dev/cargo-packager) to bundle `vitrim.exe` alongside the FFmpeg binaries in `bin/` into a standard Windows installer:

```bash
cargo install cargo-packager --locked
cargo packager --release --formats nsis
```

The installer executable (`VI-Trim_0.1.0_x64-setup.exe`) will be output to `./installer/`.

---

## Roadmap

- [ ] Custom chunk size input (in MB / GB) alongside quick presets
- [ ] Embedded application `.ico` icon and Windows File Explorer context-menu integration (*"Trim with VI-Trim"*)
- [ ] Persistent file logging (`tracing`) to `%LOCALAPPDATA%\vitrim\logs` for troubleshooting
- [ ] Custom output directory option (defaulting to the source folder)
- [ ] Batch queue support for splitting multiple videos in one run

---

## Contributing

Contributions, bug reports, and feature ideas are welcome!

1. Fork the repository.
2. Create a feature branch (`git checkout -b feat/custom-size-input`).
3. Commit your changes (`git commit -m "feat: add custom chunk size input"`).
4. Push to your branch (`git push origin feat/custom-size-input`) and open a Pull Request.

Please ensure `cargo check` and `cargo clippy` pass with no warnings before submitting a PR.

---

## License

- **VI-Trim Source Code:** Licensed under the [MIT License](LICENSE).
- **Bundled FFmpeg Binaries:** Prebuilt Windows installers bundle unmodified LGPL builds of [FFmpeg](https://ffmpeg.org/legal.html), which remain licensed under the GNU Lesser General Public License (LGPL v2.1+).
