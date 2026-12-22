<div align="center">

<img src="static/brand-mark.svg" alt="" width="96" height="96" />

# GameReader

**Hear your game's subtitles.** GameReader picks up the dialogue, from the screen or from
the game itself, and plays a matching voice clip, so a game without voice acting in your language can be played by ear.

[![License: PolyForm Noncommercial](https://img.shields.io/badge/license-PolyForm%20Noncommercial%201.0.0-7c6cf0)](LICENSE)
![Windows 10 and 11](https://img.shields.io/badge/Windows-10%20%7C%2011-2b2d31)
![Linux: OCR only](https://img.shields.io/badge/Linux-Flatpak%20(OCR%20only)-2b2d31)
[![Discord](https://img.shields.io/badge/Discord-join-5865F2)](https://discord.gg/ht9dfanaRE)

[Download](#download) ·
[Getting started](#getting-started) ·
[Voice packs](#voice-packs) ·
[Build from source](#build-from-source) ·
[Website](https://gamereader.pl)

<img src="docs/images/session.png" alt="GameReader session screen with an installed voice pack" width="860" />

</div>

> [!NOTE]
> The application's interface is in **Polish**. Menu names below are written as they appear in the app.

## Features

- **Two ways to read subtitles**
  - **OCR** reads them from a monitor, a window or a capture card (Windows only), inside
    regions defined by the voice pack. Recognition runs locally and supports Polish and English text.
  - **HOOK** (Windows only) reads the text directly from the game process, using a plugin made
    for that game.
    Both 64-bit and 32-bit games can be supported.
- **Pre-recorded audio** — each line that matches a subtitle in the voice pack plays its clip.
- **Keeps up with the dialogue** — follow-up lines play faster, without changing the pitch,
  and you can skip the current line with a key.
- **Audio ducking** (Windows) — while a line plays, the captured game gets quieter, or all
  other applications when you capture a whole screen.
- **Optional overlay** on top of the game.
- **Voice pack library** — browse and install packs inside the app, or import a ZIP file.
- **Authoring tools** — build your own voice packs with a built-in step-by-step generator
  (developer mode).

## Download

Choose your download on the [Releases page](https://github.com/GameReader-pl/GameReader/releases).
See the [Polish changelog](CHANGELOG.md) for what changed.

- **Windows 10 and 11 (x64)** — download the file ending in `-setup.exe`.
  It installs for all users, so Windows asks for administrator permission.
  The unsigned MSIX is for Microsoft Store submission.
- **Linux (x86-64)** — download the `.flatpak` file and follow the [Linux instructions](#linux).

## Getting started

1. Start GameReader and accept the legal notice.
2. Open **Biblioteka**, choose the voice pack for your game and press **Pobierz**.
   Packs include audio and can take several gigabytes.
3. Open **Sesja** and select the pack. If it shows **Przed uruchomieniem sesji**, expand it
   and follow the notes (for example, a required subtitle size).
4. Start the game and turn its subtitles on. If the pack offers both **OCR** and **HOOK**,
   choose one next to **Uruchom sesję**.
5. Press **Uruchom sesję** and pick what to capture: the game window, or for OCR also a
   whole screen or a capture card. On Linux you choose the screen or window before this step.

While a session runs, these shortcuts work in the game and in GameReader. On Windows, other
programs keep the keys for themselves; if you capture a whole screen, the shortcuts work in every
window on it, and with a capture card they work everywhere. You can change them in
**Ustawienia → Skróty**.

| Key | Action |
| --- | --- |
| `End` | Skip the line that is playing |
| `Home` | Stop the session and open the session screen |

## Voice packs

A voice pack is a ZIP archive with the subtitles and audio clips for one game, plus an OCR
preset, a hook plugin or both. It can also carry recommended settings. Packs come from the built-in
**GameReader Official** repository, from other repositories added by HTTPS address, or from
a file on your disk. Only use sources you trust. A HOOK plugin runs code inside your game.

<div align="center">
<img src="docs/images/library.png" alt="GameReader voice pack library" width="860" />
</div>

To make your own, turn on developer mode in **Ustawienia → Programista**, then open the
**Programista** item that appears in the top bar and choose **Generator voicepacka**. To host a repository, see the
[index format](docs/schemas/README.md).

## Platform support

| | Windows 10 / 11 | Linux (Flatpak) |
| --- | :---: | :---: |
| OCR from a screen or window | ✅ | ✅ via the desktop portal |
| OCR from a capture card | ✅ | ❌ |
| Game hooks | ✅ | ❌ |
| Audio ducking | ✅ | ❌ |
| Global shortcuts | ✅ | ✅ X11, or a Wayland desktop with the GlobalShortcuts portal |
| Overlay | ✅ | ✅ X11 with a compositor, or Wayland through XWayland; monitor capture only |

### Linux

The Linux build supports OCR. With Flatpak installed, open a terminal in the download
folder and replace the example filename with the version you downloaded.

```sh
flatpak remote-add --if-not-exists --user flathub https://flathub.org/repo/flathub.flatpakrepo
flatpak install --user flathub org.gnome.Platform//51
flatpak install --user ./GameReader_2.1.0_x86_64.flatpak
flatpak run pl.gamereader.GameReader
```

Download each update manually. See [docs/linux.md](docs/linux.md) for supported
desktop sessions, limitations and build instructions.

## Before you use hooks

> [!WARNING]
> HOOK mode injects code into the game process. Anti-cheat systems may treat this as
> cheating and ban your account, and it may break a game's terms of service. Do not use it
> with online or anti-cheat protected games. You use GameReader at your own risk.

## Build from source

GameReader is a [Tauri 2](https://tauri.app) app with a Rust backend and a SvelteKit
frontend. On Windows you need Rust (via rustup), Visual Studio Build Tools with C++,
CMake, LLVM (for libclang) and [Bun](https://bun.sh).

```sh
git clone --recurse-submodules https://github.com/GameReader-pl/GameReader.git
cd GameReader
bun install
bun run hook:build     # Windows: needed before the first build
bun run tauri dev
```

The first build compiles the native libraries and takes a while. The
[development guide](docs/development.md) covers prerequisites, installers, tests and the
repository layout.

## Contributing and support

- Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.
- Report security issues [privately](SECURITY.md).
- Questions and bug reports: [Discord](https://discord.gg/ht9dfanaRE).
- Videos: [YouTube](https://www.youtube.com/@GameReader-Lektor) and
  [TikTok](https://www.tiktok.com/@gamereader.pl).
- Support the project: [buycoffee.to/gamereader](https://buycoffee.to/gamereader).

Created by [fifizkonopii](https://github.com/fifizkonopii) and
[vux1337](https://github.com/vux1337).

## License

The source is available under the [PolyForm Noncommercial License 1.0.0](LICENSE): you may
use, change and share it for noncommercial purposes, keeping the license and its
`Required Notice` line with any copy. Commercial use is not permitted.
Third-party components keep [their own licenses](docs/third-party.md).

GameReader is not affiliated with or endorsed by any game developer or publisher. Game
names and cover art belong to their owners.
