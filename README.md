<div align="center">

<img src="static/brand-mark.svg" alt="GameReader logo" width="96" height="96" />

# GameReader

**Hear your game's subtitles.**

GameReader brings voice-over to games that lack dubbing in your language.
It detects in-game dialogue using OCR or game-specific hooks and automatically plays matching pre-recorded voice clips.

Enjoy the story without having to read every subtitle.

[![Download](https://img.shields.io/badge/Download-GameReader-7c6cf0?style=for-the-badge)](https://github.com/GameReader-pl/GameReader/releases/latest)
[![Discord](https://img.shields.io/badge/Join-Discord-5865F2?style=for-the-badge&logo=discord&logoColor=white)](https://discord.gg/ht9dfanaRE)
[![Website](https://img.shields.io/badge/Visit-Website-2b2d31?style=for-the-badge)](https://gamereader.pl)

[![License](https://img.shields.io/badge/license-PolyForm%20Noncommercial%201.0.0-7c6cf0)](LICENSE)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-2b2d31)
![Linux](https://img.shields.io/badge/Linux-Flatpak%20(OCR%20only)-2b2d31)
![Release](https://img.shields.io/github/v/release/GameReader-pl/GameReader)
![Downloads](https://img.shields.io/github/downloads/GameReader-pl/GameReader/total)
![Stars](https://img.shields.io/github/stars/GameReader-pl/GameReader)


[Download](#download) · [Getting started](#getting-started) · [Voice packs](#voice-packs) · [Build from source](#build-from-source)

<img src="docs/images/session.png" alt="GameReader session screen with an installed voice pack" width="860" />

</div>

> [!NOTE]
> GameReader's interface is currently in **Polish**. Menu names in this guide match the application.

## How it works

```mermaid
flowchart TD
    A[In-game dialogue] --> B[OCR: screen recognition]
    A --> C[HOOK: direct text extraction]
    B --> D[Voice pack matching]
    C --> D
    D --> E[Voice playback]
```

GameReader does not generate speech in real time. It matches detected subtitles against an installed voice pack and plays the corresponding audio clips.

## Features

- **Dual subtitle detection** — OCR reads text from a screen, window or capture card (capture cards are Windows only), using regions defined by the voice pack. Recognition runs locally and supports Polish and English. HOOK mode (Windows only) reads text directly from the game process through game-specific plugins, with support for both 32-bit and 64-bit games.
- **Subtitle-matched voice playback** — plays pre-recorded audio for matching dialogue lines.
- **Adaptive playback speed** — speeds up follow-up lines without changing pitch; skip the current line with a shortcut.
- **Audio ducking (Windows)** — lowers the captured game's volume during playback, or other applications' volume when capturing an entire screen.
- **Optional in-game overlay**.
- **Voice pack library** — browse, download and install packs or import ZIP archives.
- **Built-in voice pack creator** — create your own packs using the step-by-step generator in developer mode.

## Download

Download the latest version from the [Releases page](https://github.com/GameReader-pl/GameReader/releases/latest). See the [Polish changelog](CHANGELOG.md) for release notes.

- **Windows 10 and 11 (x64)** — download the `-setup.exe` installer. Installation is system-wide and requires administrator permission. The unsigned MSIX is intended for Microsoft Store submission.
- **Linux (x86-64)** — download the `.flatpak` file and follow the [Linux instructions](#linux).

## Getting started

1. Start GameReader and accept the legal notice.
2. Open **Biblioteka**, choose your game's voice pack and click **Pobierz**. Packs include audio and may take several gigabytes.
3. Open **Sesja** and select the pack. If **Przed uruchomieniem sesji** appears, expand it and follow the instructions (such as the required subtitle size).
4. Start the game and enable subtitles. If both OCR and HOOK are available, choose a mode next to **Uruchom sesję**.
5. Click **Uruchom sesję** and select the game window, or for OCR, a screen or capture card where supported. On Linux, select the screen or window before starting the session.

### Keyboard shortcuts

| Key | Action |
| --- | --- |
| `End` | Skip the current voice line |
| `Home` | Stop the session and open the session screen |

Change shortcuts in **Ustawienia → Skróty**. During a session, shortcuts work in the game and GameReader. On Windows, other applications retain their keys; with whole-screen capture, shortcuts work in every window on that screen, and with capture-card input they work everywhere.

## Voice packs

A voice pack is a ZIP archive containing subtitles and audio clips for a game, together with an OCR preset, a hook plugin or both. It may also include recommended settings.

Install packs from the built-in **GameReader Official** repository, add other repositories by HTTPS address, or import a local ZIP archive. Only use trusted sources: HOOK plugins execute code inside your game.

<div align="center">
<img src="docs/images/library.png" alt="GameReader voice pack library" width="860" />
</div>

### Create your own voice pack

Enable developer mode in **Ustawienia → Programista**, then open **Programista** in the top bar and select **Generator voicepacka**. To host your own repository, see the [repository index format](docs/schemas/README.md).

## Platform support

| Feature | Windows 10 / 11 | Linux (Flatpak) |
| --- | :---: | :---: |
| OCR from a screen or window | Yes | Yes, via desktop portal |
| OCR from a capture card | Yes | No |
| Game hooks | Yes | No |
| Audio ducking | Yes | No |
| Global shortcuts | Yes | X11 or Wayland with GlobalShortcuts portal |
| Overlay | Yes | X11 with compositor or Wayland via XWayland; monitor capture only |

### Linux

With Flatpak installed, open a terminal in the download folder. Replace `<version>` with the version in your downloaded filename.

```sh
flatpak remote-add --if-not-exists --user flathub https://flathub.org/repo/flathub.flatpakrepo
flatpak install --user flathub org.gnome.Platform//51
flatpak install --user './GameReader_<version>_x86_64.flatpak'
flatpak run pl.gamereader.GameReader
```

Updates must be downloaded manually. See the [Linux guide](docs/linux.md) for supported desktop sessions, limitations and build instructions.

## HOOK mode safety

> [!WARNING]
> HOOK mode injects code into the game process. Anti-cheat systems may treat this as cheating and ban your account. It may also violate a game's terms of service. Do not use HOOK mode with online or anti-cheat protected games. You use GameReader at your own risk.

## Build from source

GameReader is built with [Tauri 2](https://tauri.app), a Rust backend and a SvelteKit frontend. On Windows, install Rust (via rustup), Visual Studio Build Tools with C++, CMake, LLVM (for libclang) and [Bun](https://bun.sh).

```sh
git clone --recurse-submodules https://github.com/GameReader-pl/GameReader.git
cd GameReader
bun install
bun run hook:build     # Windows: needed before the first build
bun run tauri dev
```

The first build compiles native libraries and may take a while. See the [development guide](docs/development.md) for prerequisites, installers, tests and repository layout.

## Contributing and support

- Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.
- Report security issues [privately](SECURITY.md).
- Questions and bug reports: [Discord](https://discord.gg/ht9dfanaRE).
- Videos: [YouTube](https://www.youtube.com/@GameReader-Lektor) and [TikTok](https://www.tiktok.com/@gamereader.pl).
- Support the project: [buycoffee.to/gamereader](https://buycoffee.to/gamereader).

Created by [fifizkonopii](https://github.com/fifizkonopii) and [vux1337](https://github.com/vux1337).

## License

GameReader is source-available under the [PolyForm Noncommercial License 1.0.0](LICENSE). You may use, modify and share it for noncommercial purposes, keeping the license and its `Required Notice` line with any copy. Commercial use is not permitted. Third-party components retain [their own licenses](docs/third-party.md).

GameReader is not affiliated with or endorsed by any game developer or publisher. Game names and cover art belong to their respective owners.
