# YTMusic

A Windows desktop client for [YouTube Music](https://music.youtube.com). Sign in with your account, browse home, playlists, albums, and artists, and play from a queue that stays in sync with the hardware media keys.

<p align="center">
  <img src="docs/screenshot.png" alt="YTMusic window with a playlist page open, the queue panel on the right showing what played, what is playing, and what is next" width="920">
</p>

<p align="center">
  <img src="docs/equalizer.png" alt="Settings with the equalizer open: ten faders, bass and treble shelves and a preamp, crossfade choices beside them, and the popout player on the right" width="920">
</p>

## Download

Get the latest version from the [Releases page](https://github.com/sndell/yt-music-app/releases). Each release is a single `YTMusic.exe` for Windows 10 or later. It needs the [WebView2 runtime](https://developer.microsoft.com/microsoft-edge/webview2/), which current Windows 11 already has.

Version 2 is a rebuild in Rust on [Tauri](https://tauri.app). It replaces the Python build with the same interface, a smaller exe (about 18 MB) and a faster start: the page is up in about half a second. An upgrade keeps your sign-in, settings and equalizer. The Python source is at tag [`v1.0.2`](https://github.com/sndell/yt-music-app/tree/v1.0.2).

## Features

- Home, Explore, Charts, Moods & genres and History, with shelves tinted from the cover art
- Playlist, album and artist pages, with your playlists in the sidebar
- Search across songs, albums, artists and playlists
- Your library: songs, albums and artists, in lists that stay fast at thousands of rows
- A queue of what played, what is playing and what is next. Drag to reorder it, or pick a style (All, Workout, Party, Focus, ...) to retune what comes next without stopping the song
- Lyrics that follow the song line by line, and a translation into the language you pick
- A Now Playing view: big cover art and lyrics, filling the window
- An equalizer: ten bands, bass and treble shelves and a manual preamp
- Beat matching: songs close in tempo are lined up bar on bar and blended in time, and songs that are not change over on a bar line
- Crossfade, volume levelling between songs, and a data-saver stream for slow connections
- A sleep timer that stops after a set time or at the end of the song
- Pick up where you left off: the last queue and position come back on the next start
- Keyboard shortcuts. Press `?` to see them all
- An always-on-top mini player with the queue, lyrics and related songs
- Like, dislike, save albums, and build and edit your own playlists, all written back to your account
- A choice of accent colour, compact lists, reduced motion, song-change notifications and closing to the tray
- Windows media keys and the media overlay, Discord Rich Presence, and in-app updates from GitHub releases

Pages open from a local cache at once and refresh behind the scenes. The next song's stream is fetched before it starts, and a page's data is fetched when you point at its link, so most clicks show content with no wait.

## Requirements for development

- Windows 10 or later with the WebView2 runtime
- [Rust](https://rustup.rs) (stable, with the MSVC toolchain)
- [Node.js](https://nodejs.org/) and [pnpm](https://pnpm.io/)

## Run in development

```powershell
.\desktop\dev.ps1
```

That installs the UI packages when they are missing, starts Vite on port 1420 and opens a debug build of the window against it. UI edits refresh in place; a Rust edit rebuilds and restarts the window. Sign-in, settings, the cache, the WebView2 profile and the log live in `desktop\.data` (or `-DataDir <path>`).

Sign in from **Settings**. The app opens YouTube Music in a window, waits until you are signed in, and keeps the cookies it needs.

`.\desktop\devctl.ps1` drives a running dev window: `health`, `call <method> '[args]'`, `eval "<js>"` and `logs`. The `ytm` binary runs any API method with no window at all:

```powershell
cargo run -q --manifest-path desktop\Cargo.toml -p ytm-core --bin ytm -- search "daft punk"
```

## Check and build

```powershell
.\check.ps1             # Rust tests, clippy, tsc and eslint, the same as CI
.\desktop\build.ps1     # the checks, then the release exe
```

The release build lands in `build\dist\<yyyy-MM-dd_HHmm>\YTMusic.exe`, with older builds left in their folders. The exe keeps its state in `%LOCALAPPDATA%\YTMusic`, the same folder the Python build used, and logs to `ytmusic.log` there.

## Layout

| Path | What it is |
| --- | --- |
| `desktop/core/` | `ytm-core`: the YouTube Music client, cache, audio streams, lyrics, settings and updates. No Tauri, so it is testable on its own |
| `desktop/app/` | The Tauri window: the bridge to the UI, sign-in, tray, media keys, Discord, the mini player and the dev control server |
| `desktop/*.ps1` | Run in dev, drive a running window, build a release |
| `ui/` | The React interface (Vite, TypeScript, Tailwind) |
| `docs/` | README images |

YTMusic is an independent client. It is not affiliated with YouTube or Google.

