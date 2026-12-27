# Agent notes

YTMusic is a Windows desktop client for YouTube Music. Version 2 is a Rust app on Tauri v2: the UI is Vite in `ui`, the window is `desktop/app`, and everything that talks to YouTube lives in `desktop/core` (the `ytm-core` crate), which has no Tauri in it. The page calls Rust through one Tauri command, `api`, which only exists inside the desktop window. A browser tab on the Vite port does not have it; open `http://localhost:1420/?mock` there for the dev mock backend instead.

The Python build (`app/`, `build/`, `start.ps1`) is no longer in the tree. Its last source is at tag `v1.0.2`: read a file with `git show v1.0.2:app/features/music_api.py`, or search it with `git grep <text> v1.0.2 -- app`. An older checkout can still have an ignored `app/` folder holding `browser.json` and a WebView2 profile, so do not delete it or force-add it. Much of the knowledge in **App notes** below was learned on it and still holds for the port, which uses the same method names.

These notes are good defaults, not hard rules. The developer's request wins over anything here. When a rule fights the task in front of you, say so instead of breaking it quietly.

## Glossary

- **window** is the Tauri process built from `desktop/app`, the `YTMusic.exe`.
- **core** is `desktop/core`: the InnerTube client, the cache, audio streams, lyrics, settings and updates. `Core::call(method, args)` in `core/src/api.rs` is the one entry point.
- **UI** is the React app in `ui`, loaded from Vite in dev and embedded in the exe in a release build.
- **bridge** is `ui/src/lib/api/transport.ts` plus `ui/src/lib/api/generated/bridge.ts`. The transport calls `invoke("api", { method, args })` and wraps the result in `{ success, data }`. It also installs a `window.pywebview.api` shim so old code and the dev surface can reach methods the way they used to.
- **API method** is a name `Core::dispatch` in `core/src/api.rs` (or `bridge::call` in `app/src/bridge.rs`, for window-only methods such as media controls, the popout and sign-in) answers. The UI's list is `ui/src/lib/api/generated/methods.ts`; despite the folder name it is maintained by hand now.
- **contract** is that list plus the payload shapes in `ui/src/lib/api/types.ts`. `desktop/core/tests/contract.rs` checks the list against both Rust match arms.
- **event** is a Rust-to-UI push through `ytm_core::events::dispatch(name, payload)`, emitted to the main window as the Tauri event `app-event`, which `ui/src/lib/pythonEvents.ts` hands to `window.pythonEvent`. Subscribe with `onPythonEvent` from that module.
- **data dir** is where state lives: `desktop/.data` in a debug build, `%LOCALAPPDATA%\YTMusic` in a release build, or `$env:YTM_DATA_DIR`. The cache is `<data dir>\cache-rs`, the log `<data dir>\ytmusic.log`, the WebView2 profile `<data dir>\webview-data`.
- **library** is the signed-in user's collection read back from YouTube Music.

## Never destroy what the user has

The signed-in YouTube Music account is the user's data. It is read-only unless this exact conversation asked for a change. Deleting is the one thing that cannot be undone, so it is a hard stop, not a judgement call:

- Never delete a playlist, a song in a playlist, a Like, a library item, an upload, or a history entry.
- Never delete anything you did not create in this same session.
- Never delete or overwrite a file in this repo that the task did not put in play. No `git clean`, no removing directories, no "tidying" files outside the change.
- Never change a playlist's title, description, visibility, or track order unless the task asked for that change.
- Never clear, empty, or reset the queue, the cache, or stored preferences to "fix" a problem.
- Any API method that writes to the account is a write, not an experiment: `create_playlist`, `delete_playlist`, `add_playlist_items`, `remove_playlist_items`, `edit_playlist`, `rate_playlist`, and `rate_song`.
- If a task looks like it needs any of this, stop and ask the user. Do not decide for them.
- Reading is always fine: `get_playlists`, `get_playlist_items`.

## Two-way doors swing freely

A **two-way door** is a decision you can walk back through: code, branches, pull requests, test data, dev instances. Walk through it and show the result afterward. Do not ask first.

A **one-way door** is one you cannot: writing to the signed-in account, deploying to users, force-pushing a shared branch, deleting what you did not make, killing a process, a message sent to another person. Stop at a one-way door and ask. Most of the ones here are in **Never destroy what the user has**.

A **rubber stamp** is a question whose only sensible answer is yes. Asking it costs a round trip and teaches nothing. When a command or a call can answer the question, run it instead. Save questions for the taste and product calls only the developer can make. Ask one at a time, with your recommendation, through the question tool in your harness. No is an acceptable answer.

Once the developer opens a one-way door, it stays open for that work, including for any subagent you hand it to, so quote the approval in the brief instead of letting the subagent stop at the same door. Come back only when the door turns out to be different from the one they opened: more at stake than they were told, a check failing, or something they did not know about.

The stub note in **Dev control surface** is how a write becomes a two-way door: stub the method in the page, run the real UI path, and the account sees nothing.

## The ways to hurt yourself here

1. **Killing by pattern.** Another window may be running on this machine, a release exe or a dev build from another checkout. Never `Get-Process` or `taskkill` a PID you found by matching a name or path. Close a dev window with `.\desktop\devctl.ps1 call quit_app`, or stop the `dev.ps1` shell you started.
2. **Fighting over port 1420.** `desktop/app/tauri.conf.json` starts Vite on 1420 with `--strictPort`, so only one dev window runs at a time on this machine. A second `dev.ps1` fails at Vite. Stop the first one rather than hunting for the process on the port.
3. **Writing to the account.** See **Never destroy what the user has**.

## Hit every surface

The most common defect here is a change that works on the one path you tried and is missing everywhere else. Before you call a change done, walk this list and name what applied:

- **A new API method.** It needs a match arm in `Core::dispatch` (`desktop/core/src/api.rs`), or in `bridge::call` (`desktop/app/src/bridge.rs`) when it needs the window, plus a name in `ui/src/lib/api/generated/methods.ts`, a wrapper in `ui/src/lib/api/generated/bridge.ts`, and its shapes in `ui/src/lib/api/types.ts`. `cargo test -p ytm-core` (the contract test) names whichever is missing.
- **A Rust-to-UI event.** It needs `events::dispatch("<name>", ...)` in Rust and the name in `APP_EVENTS` in `ui/src/features/player/lib/appEvents.ts`. The contract test compares the two.
- **Cached data.** Each payload kind is a `Family` in `desktop/core/src/cache.rs`, with a TTL, an optional `refresh_after` and a version. Bump the version when the stored shape changes, because nothing hashes it for you. Go through `Core::cached` or `core.store`; nothing else writes to `cache-rs`.
- **Cover URLs.** Responses rewrite every Google image URL to the loopback `/img/` route (`proxy.localize_images`), and string arguments coming back in are mapped home again (`proxy.original_url`). A new method that hands a URL to something outside the page (Discord, the Windows media overlay) must map it back first, as `bridge.rs` does.
- **The release build.** The packaged page runs without Vite and without `import.meta.env.DEV`, from an embedded asset protocol. A change that only works under Vite is not finished.
- **Reverse states.** Every way in needs a way out and a way to see it. Like needs unlike, add needs remove, open needs close.
- **The account.** A read that is fine in dev is still a read of the user's real library. A write needs the conversation to have asked for it.

## Where code lives

| Path | What it is |
| --- | --- |
| `desktop/core/src/api.rs` | `Core`: the method table, argument helpers, the cache-then-refresh wrapper |
| `desktop/core/src/yt/` | The InnerTube client (`client.rs`), cookie auth and `SAPISIDHASH` (`auth.rs`), path helpers (`nav.rs`), and one parser per page kind under `parse/` |
| `desktop/core/src/methods/` | The method bodies: feeds, browse (album, artist), playlists and their writes, library, search, watch (queue, related), session |
| `desktop/core/src/stream.rs` | Audio stream resolution, verification, prefetch, tempo samples |
| `desktop/core/src/proxy.rs` | The loopback server: `/audio/<token>` for the equalizer's CORS and `/img/<encoded>` for covers |
| `desktop/core/src/{cache,prefs,lyrics,translate,updates,color}.rs` | The disk cache, `preferences.json`, lyrics, translation, the update check, cover colours |
| `desktop/core/src/bin/ytm.rs` | `ytm`, a headless CLI over the same method table |
| `desktop/core/tests/` | The contract test and parser fixtures |
| `desktop/app/src/` | The window: `shell.rs` (startup, windows, events), `bridge.rs`, `signin.rs`, `popout.rs`, `tray.rs`, `media.rs` (media keys and overlay), `discord.rs`, `devctl.rs` (dev control server), `logging.rs` |
| `desktop/{dev,devctl,build}.ps1` | Run in dev, drive a running dev window, build a release |
| `ui/src/features/<name>/` | One folder per feature: album, artist, discovery, library, player, playlist, popout, search, settings |
| `ui/src/components/ui/` | Shared UI pieces (menus, dialogs, rows, scroll) |
| `ui/src/pages/` | Home and Library |
| `ui/src/lib/api/` | The contract and the bridge |
| `ui/src/dev/mockBackend.ts` | A fake backend for a browser tab (`?mock`) |

## How it works

The window loads the UI, which calls `invoke("api", { method, args })`. `bridge::call` handles the window-only methods and passes the rest to `Core::call`, which runs the method and rewrites cover URLs to the loopback proxy. Rust owns the network, the cache and every write to YouTube Music; the UI renders what it gets. Rust pushes facts back with `events::dispatch`.

Reads go through `Core::cached(family, id, force, fetch)`: a memory LRU over disk JSON. A fresh hit returns at once; a stale one returns with `stale: true`, and the UI's `showCachedThenRefresh` paints it and asks again with `force`. Identical in-flight requests share one network call.

## Run

```powershell
.\desktop\dev.ps1                      # state in desktop\.data
.\desktop\dev.ps1 -DataDir C:\tmp\ytm  # a separate profile and sign-in
```

`dev.ps1` installs `ui\node_modules` when it is missing, and the Tauri CLI starts Vite on 1420 and a debug build that loads it. Vite edits refresh in place. Saving any file under `desktop/` rebuilds and restarts the window, which drops whatever is playing, so batch Rust edits while someone is listening.

A checkout that never signed in starts signed out. To reuse a sign-in, copy a `browser.json` into the data dir without opening it; the release build's copy is `%LOCALAPPDATA%\YTMusic\browser.json`. The app also adopts the WebView2 profile at `<data dir>\webview-data`, so a profile that is still signed in to Google re-mints cookies on the next sign-in without a password.

## Dev control surface

A debug window serves a small HTTP surface on a free loopback port and writes `<data dir>\dev.json` with its pid and port. `desktop\devctl.ps1` reads it:

```powershell
.\desktop\devctl.ps1 health
.\desktop\devctl.ps1 call get_volume
.\desktop\devctl.ps1 call search '["daft punk"]'
.\desktop\devctl.ps1 eval "document.title"
.\desktop\devctl.ps1 eval "innerHeight" -Window popout
.\desktop\devctl.ps1 logs -Limit 50
.\desktop\devctl.ps1 call quit_app
```

- `call` takes the arguments as one JSON array, written as-is, because Windows PowerShell's `ConvertTo-Json` mangles one-element arrays. A bare value is one argument. A numeric argument needs to be a JSON number (`call set_volume 40`).
- `call` reaches the same handler as the page, so a write method changes the signed-in account exactly like the app's own buttons.
- To drive a write path without touching the account, stub it in the page first: `eval "window.pywebview.api.remove_playlist_items = async () => ({ status: 'SUCCEEDED' })"`. The transport checks those stubs before it calls Rust (verified: a stubbed `get_album` ran and Rust saw no call). A reload drops them; `delete window.pywebview.api.<name>` restores one. Stub every write the flow can reach, not only the one under test.
- `eval` waits for the expression's value, promises included, for up to 10 s.
- The app routes with wouter's hash router: `location.hash = '#/album/<id>'` moves it. Search keeps its query in `location.search`, outside the hash: `history.pushState(null, '', '?q=daft%20punk#/search'); dispatchEvent(new HashChangeEvent('hashchange'))`. A `#/search?q=` URL shows an empty search.
- `devctl.ps1` decodes replies as UTF-8 itself. axum sends `application/json` with no charset, and `Invoke-RestMethod` in Windows PowerShell reads that as Latin-1, so `¿` printed as `Â¿` until it did.
- There is no screenshot route. To see the window, capture it with `PrintWindow` on the pid from `dev.json`. Do not drive the screen unless the user asked for it.

The `ytm` CLI runs any method with no window, against the same data dir:

```powershell
cargo run -q --manifest-path desktop\Cargo.toml -p ytm-core --bin ytm -- get_album MPREb_j4wEpVS4xzG
cargo run -q --manifest-path desktop\Cargo.toml -p ytm-core --bin ytm -- search "daft punk" songs
cargo run -q --manifest-path desktop\Cargo.toml -p ytm-core --bin ytm -- --raw browse FEmusic_home
```

Each argument after the method is one argument, parsed as JSON when it parses and taken as a string when it does not, so `40` is a number and `daft punk` a string. `devctl.ps1 call` is the other way round: one JSON array for the whole list. `--raw <endpoint> <browseId or body>` prints YouTube's unparsed response, which is the quickest way to see why a parser missed a field. Covers in its output stay as Google URLs, because no proxy runs.

## Build

```powershell
.\desktop\build.ps1
```

That runs `.\check.ps1`, `vite build --base ./` (the Tauri CLI's `beforeBuildCommand`), then a release build of `desktop/app` with the page embedded and no installer. The exe lands in `build\dist\<yyyy-MM-dd_HHmm>\YTMusic.exe`, about 18 MB; older builds stay in their folders. The release profile uses LTO, so a cold build takes minutes.

The exe has no console. It logs to `%LOCALAPPDATA%\YTMusic\ytmusic.log` and keeps all state in that folder, the same one the Python build used, so an upgrade keeps the sign-in, `preferences.json` and the WebView2 profile.

## Release

Releases are GitHub releases on this repo, tagged `vX.Y.Z`, each with a `YTMusic.exe` built by `desktop\build.ps1` and never marked a prerelease unless said.

1. Bump `version` under `[workspace.package]` in `desktop/Cargo.toml` with the tag, in the commit the exe is built from. Both crates inherit it, the update check compares it (`updates::VERSION` is `CARGO_PKG_VERSION`) with the newest release, and `tauri.conf.json` has no version of its own. Commit and push first, so the tag sits on that commit.
2. `git tag vX.Y.Z; git push origin vX.Y.Z`, then
   `gh release create vX.Y.Z build\dist\<stamp>\YTMusic.exe --title "YTMusic X.Y.Z" --notes-file <notes.md> --latest`.
   Write the notes as "What's new since <last tag>" with PR links, like the Alpha 2 notes.
3. To replace the exe in an already published release, upload again with `gh release upload vX.Y.Z <exe> --clobber`.

The icons are in `desktop/app/icons`. Moving a tag after a release exists is fine only before anyone has pulled it.

## Verify

There is no UI test suite, so the proof is the diff, `.\check.ps1`, the running window, and the dev control surface.

- Reason about the diff first. It is the cheapest check.
- `.\check.ps1` from the repo root runs `cargo test -p ytm-core`, `cargo clippy --workspace -- -D warnings`, `pnpm exec tsc -b` and `pnpm exec eslint . --quiet`. CI runs the same script. If it fails, fix the named problem rather than the check. A clippy suggestion can change behaviour: `fold` to `any` short-circuits, which matters when the closure has a side effect.
- Types alone, from `ui`: `pnpm exec tsc -b`. `tsconfig.json` there is a solution file with `files: []`, so `tsc --noEmit` compiles nothing and exits 0.
- A parser change: run the method through `ytm` and compare with what the Python build (tag `v1.0.2`) does with the same response, when that matters.
- Then run `.\desktop\dev.ps1` and drive the app through `devctl.ps1`: `health`, `call`, `eval` and `logs`. `Array.from(document.images).filter(i => i.complete && i.naturalWidth === 0).length` counts broken covers on a page.
- A dev window is a real window on the desktop, so someone at the machine can play a song while you work, and the history line in the log will look like yours. Stop the window when the run ends.
- Stop as soon as the evidence covers the change, and never re-run a check you already ran.

## Inspect the window

A debug build is created with DevTools enabled; the page's own context menu is turned off (`disable_browser_menu` in `shell.rs`), so open them with Ctrl+Shift+I. A release build has no DevTools.

## App notes

Most of what follows was learned on the Python build and carried into the port, so it names Python files, which are at tag `v1.0.2`. The Rust homes: `music_api.py` and `app/features/music/` are `desktop/core/src/methods/` and `yt/parse/`; `app/contract/cache.py` is `desktop/core/src/cache.rs` (a version number per family instead of a shape hash); `app/util/audio_proxy.py` is `desktop/core/src/proxy.rs`; the stream code is `desktop/core/src/stream.rs`; `preferences.py` is `prefs.rs`; `popout.py`, `discord_presence.py` and the media keys are `popout.rs`, `discord.rs` and `media.rs` in `desktop/app/src`; `updates.py` is `updates.rs`; `app/version.py` is `version` in `desktop/Cargo.toml`; `app/main.py` is `shell.rs` and `bridge.rs`; `cli.py` is `desktop\devctl.ps1`; `dispatch_event` is `events::dispatch`. The YouTube behaviour each note describes is the same. Where the port differs, the Rust notes at the top of this section say so.

### What the Rust port learned

- The anonymous stream clients need a visitor id, and an EU IP gets a consent redirect instead of one unless the page fetch carries `SOCS=CAI`. Without it every client answers "Sign in to confirm you're not a bot". `Client::bootstrap` sends the cookie and keeps the visitor id and player script URL in `<data dir>\visitor.json` for a day.
- YouTube refuses audio by visitor id. On 2026-12-21 two of ten new ids got HTTP 403 past the first megabyte or so on every song, eight played everything through VISIONOS, and ANDROID_VR was refused with all of them. Signing out does not change the id. `stream.rs` replaces a refused id (`Client::renew_visitor`) and asks again, up to five ids per song. To reproduce it, put a refused `visitor.json` in a scratch `YTM_DATA_DIR` and run `ytm get_audio_stream <id>`. Verification reads the end of the file, because the middle of a short song sits inside the part that still answers.
- `yt3.googleusercontent.com` answers 429 at random when a page asks for dozens of covers at once, which left blank squares in the sidebar and album headers. Every cover now goes through the loopback `/img/<base64url>` route, which caches the bytes under `cache-rs\img` (pruned to 300 MB at start), retries a 429 with backoff, and takes `?size=N` for a larger copy (`largeCover` in `ui/src/features/player/lib/cover.ts`). The port changes each launch, which is why cached payloads keep Google URLs and the rewrite happens per response.
- The stream clients run at once and the first success in preference order wins (VISIONOS, then ANDROID_VR), so a refused client no longer costs its full timeout before the next one starts. A warm stream resolves in about 1.1 s.
- `get_playlists` returns the whole sidebar list (43 playlists on the reference account where the Python default limit stopped at 25).
- Liked Music's header count includes liked YouTube videos that the list hides, so `trackCount` can sit far above the rows (3397 against 2427 on the reference account, every page parsed whole). That gap is YouTube's, not a parser miss.
- Songs that play while playlists and queues load forever point at the session check, not the network: audio is anonymous, and every account read waits in `session::require`. In 2.1.1 the silent refresh locked `Session::checked` a second time inside the check that already held it, and tokio's `Mutex` is not reentrant. The log showed `Refreshing the YouTube Music sign-in` with no outcome line after it. Every refresh now logs one within a minute, a failed refresh is tried again after 10 minutes, and `core.call` logs `<method> failed` and `<method> is still running after 30 s`. `desktop/core/tests/session.rs` runs the check against a local stand-in.
- Signed-out browse requests answer HTTP 200 with `logged_in` 0 and no rows, which parses as an empty library. Read the account's own pages through `session::browse`, which checks the flag before anything is cached.
- To see a dead sign-in in a window, start `dev.ps1 -DataDir <scratch>` with a `browser.json` of `{"cookie":"__Secure-3PAPISID=dead/dead","x-goog-authuser":"0"}`. An old real one is no use: cookies saved nine days earlier still signed in on 2026-12-27. The refresh succeeds only if the WebView profile in that folder is signed in to Google.
- A cover with no colourful pixels gets a near-white header colour. The Python build's magenta for such a cover (El Viaje) came from a ColorThief empty-box artifact, and the MMCQ port in `color.rs` reproduces ColorThief otherwise.


Where the data lives: opened playlists are cached on disk by Python (`diskcache` under `app/.cache`) through one payload family in `app/contract/cache.py`, keyed `playlist:<shape-hash>:<playlistId>` with a 7 day expiry, so the version is the hash of the shape that family declares. The payload's `id` field is `None` for a playlist the user does not own, such as `LM`; the id is only in the key. Each track carries `addedAt`, the Unix second it was added, from `playlistItemData.voteSortValue` in the browse response `get_playlist_items` already fetches. ytmusicapi drops it, so `_PlaylistDateCapture` records it during that call and `_apply_added_dates` joins it by `setVideoId`, or by `videoId` order for a playlist owned by someone else. Albums have no add time.

Release dates: YouTube Music publishes a year for a song and never a day, and no list payload carries it. The year is the last run of the song's byline in the playlist panel ("artist • album • year"), which comes back with the `next` request `get_song_info` already sends when a song starts, so the player bar's year costs no extra call. Music videos, uploads and mixes put views or likes in that run instead, so they have none. The one exact date available is `get_song`'s microformat `uploadDate`, and that is when the video was uploaded to YouTube rather than the album's release (Numb uploads 2007, album 2003).

Whether a saved sign-in still works comes from `responseContext` on the account menu: `logged_in` (GFEEDBACK) and `yt_li` (CSI) read `1` or `0`. On 2026-10-27 a session Google had ended came back with no `activeAccountHeaderRenderer`, so ytmusicapi's `get_account_info` raised a path error that looked like a parser break. The flag said `0`. `_is_authenticated` reads the flag, marks the session expired, and pushes `sessionExpired` once; the sign-in file stays on disk and the next sign-in replaces it. Search and its suggestions fall back to a signed-out client, so they work with no sign-in at all. Album, artist and playback still need one.

Browser auth has no refresh token: the saved file is a frozen copy of one request's cookies, Google stops accepting it after a few hours, and ytmusicapi recomputes the `SAPISIDHASH` per request so the `authorization` header is never the stale part (48-hour-old hashes still signed in). Only a page load in the signed-in WebView profile mints a fresh set, so on `0` the check calls `_refresh_session()`, which runs the sign-in flow hidden (`_sign_in(reveal_ok=False)`) and takes about 1.3 s; the expired banner appears only when that fails. A signed-out profile settles as "YouTube Music is signed out." without showing a window, and the attempt is not repeated until a sign-in resets it. The automatic path never falls back to `x-goog-authuser` 0, because the profile may hold a second Google account. `_auth_check_lock` serializes the check so one thread refreshes while the rest read the cached answer.

A cached read is served before the auth check. `_is_authenticated` asks YouTube for the account, so a disk hit used to wait on a network round trip before it could return; each read now checks the store first, and the auth answer is kept for a minute and reset on sign-in and sign-out. A warm launch makes no request at all. Measured on 2026-10-22 with a 14-shelf home, 5 Explore sections, 25 playlists, 542 songs, 8 albums and 1455 artists: cached reads took 3–55 ms, the same reads from the account 0.26–4.8 s.

Each store entry is `(fetched_at, payload)`, and a family may set `refresh_after` — a payload younger than that paints and stops, an older one paints and refreshes behind the page. Home is 30 minutes, Explore 6 hours, the library lists 30 minutes, the sidebar playlists 10 minutes; a family left at 0 keeps the always-refresh behaviour a playlist or album page wants. `fromCache` and `stale` are transport fields, stripped before the shape check. The sidebar's playlist list is a cache family too, and every playlist write drops it so a deleted or retitled row cannot paint from disk.

A freshly created playlist cannot be read back at once. YouTube serves a stub browse page with no header section while it prepares the playlist, so `get_playlist` raises `KeyError: contents`, `get_playlist_items` returns `{}`, and the playlist view sits on its loader. Two playlists created on 2026-10-16 read back 15 seconds and 3.5 minutes after creation. `create_playlist` caches the header it already knows (title, privacy, empty track list) when no songs were requested, so the view renders straight away. A create that includes songs cannot describe the track list and is left to the fetch.

Albums are rated through `rate_playlist` with the album's `audioPlaylistId`. ytmusicapi has no `rate_album`. Read the saved state from `get_library_albums` and match on `browseId` or `playlistId`. `get_album`'s `likeStatus` is always `INDIFFERENT`, even for a saved album, because ytmusicapi reads the header toggle's `defaultServiceEndpoint` and never looks at `isToggled`. The album heart is in `ui/src/features/album`, backed by `useAlbumLibrary`.

The saved library lists (`get_library_songs`, `get_library_albums`, `get_library_artists`) are cached whole on disk and return `{songs|albums|artists, fromCache}` so the Library page paints from the cache and refreshes behind it. YouTube Music has no offset for them, only a limit, and paging re-fetches from the top, so the page fetches one large page per category and virtualizes the songs. A library artist row carries that artist's library song count under ytmusicapi's `subscribers` key ("25 songs" → "25"), not the channel's subscriber total, which only `get_artist` reports; `get_library_artists` normalizes it to `songCount`.

The UI accent lives in `ui/src/styles/globals.css` as three literals: `--color-accent`, `--text-color-accent`, and `--background-color-accent`. Change all three together. It colors the playing ring, the player progress and volume bars, and the search library toggle. A separate `--color-success` group (also `--text-color-success` and `--background-color-success`) greens the added-to-playlist checkmarks and the toast success icon and action label. Red stays for errors, destructive actions, and the duplicate badge.

Icons are Iconify classes on spans (`icon-[solar--play-bold]`, `icon-[lucide--dices]`) sized by font-size, not width or height. `@iconify/tailwind4` renders them as 1em inline-blocks and sets no vertical-align, so an icon inside an inline wrapper rides the text baseline and sits about 2px above the label beside it. A base rule in `globals.css` sets `vertical-align: -0.125em` to line them up. Icons that are direct flex or grid children ignore vertical-align and centre through `items-center` and `place-items-center`.

`StickyCollectionBar` (Playlist, Album, Artist) is z-30, above the track rows' z-10 wrappers. The collection pages clear the scroll container's edge-fade mask (`useEdgeFade`) at the very bottom, which drops the container's stacking context, so a z-10 bar ties with the rows and loses to DOM order and the songs paint over it. Only scrolling fully to the bottom shows this.

Draggable rows keep the normal pointer cursor. Songs, sidebar playlists, queue entries, and the `SnapRow` card strips all reorder by drag, but hover shows `cursor-pointer`, not `cursor-grab`. `ui/src/components/ui/reorder.tsx` is the shared wrapper, so a `cursor-grab` added there comes back on every list at once. `SnapRow` still sets `grabbing` while a pointer drag is live, which is the only place that is wanted.

Add-to-playlist writes: the picker sends every add and remove through one queue in `usePlaylist` (`enqueue`, a promise chain), so several quick picks finish one at a time instead of racing the session. YouTube rejects an add whose songs are already in the playlist, because `add_playlist_items` sends no dedupe option. Python returns that as `duplicate: true`, and the toast offers "Add anyway" to send the same edit again with `duplicates=True`. Clicking an added row calls `remove_playlist_videos`, which removes one row per song, using the `setVideoId`s it was given or looking them up in the playlist.

A track row's context menu has no visible button; it opens on `contextmenu`. Dispatch `new MouseEvent("contextmenu", { bubbles: true, clientX, clientY })` on the button's parent to open it. The menu's `Add to playlist` item opens the picker whose rows are easy to compare side by side.

The app uses wouter's hash router, so setting `window.location.hash = "#/album/<browseId>"` moves the window to a route. Pushing a pathname does not, and a reload then drops back to Home.

A route param that must reach Python unchanged needs `decodeURIComponent` on read. wouter's `useLocation` runs `decodeURI`, which leaves reserved escapes (`%2B`, `%3D`, `%2F`) encoded, so a `params` token a tile wrote with `encodeURIComponent` arrives at `useParams` still encoded. `MoodCategory` pairs the two.

A `useCallback` that reads `ref.current` fails `react-hooks/preserve-manual-memoization` when the ref is a derived value such as `propRef ?? localRef`, because the compiler infers `ref.current` as a dependency. Move that function into the effect that uses it. A ref received as a prop does not trip it, which is why `useEdgeFade` passes lint.

A music video's thumbnail is drawn in a 16:9 frame only on Home, for the shelf cards and the quick picks rows, so the video shelves read as video. A shelf card holds the square card's height and takes the 16:9 width for that height (`CARD_WIDTH` in `ui/src/pages/home/HomeShelf.tsx`), so the titles share a baseline across a row. Every other list keeps square art in one column. `isVideoMedia` in `ui/src/components/ui/mediaFrame.ts` decides it and Home is its only caller.

Home shows every shelf `get_home` returns, in feed order. Quick picks is the one vertical list and every other shelf is a row. The shelf set is not stable: the same account returned "Shows for you", then "Live performances", then "IVAN VALEEV" within minutes, so the app cannot decide what to show from a shelf title. A shelf is dropped when none of its items map to a song, album, artist or playlist. Podcast shows are the case that matters, since `get_playlist` raises `KeyError: contents` on a show id (`MPSPPL…`) and the playlist route cannot open one. The payload is cached under the `home` family in `app/contract/cache.py`.

Playlists load a page at a time and cache as they go. `get_playlist(playlistId, limit=0)` returns the header plus the first page, about 99 tracks, and `get_playlist_items` returns that page with a `nextToken`. ytmusicapi drops the continuation token, so `_PlaylistDateCapture` reads it from the same browse response with `get_continuation_token`. `get_playlist_page` replays it as a `{"continuation": token}` browse request, takes the next token from `onResponseReceivedActions[0].appendContinuationItemsAction.continuationItems`, and appends the rows to the cached playlist. The view drives the rest itself: a cold open streams pages into the list as they arrive, and a warm open paints the whole cached list then swaps in a fresh read when it finishes, so the painted list never shrinks mid-refresh.

ytmusicapi's `limit` counts continuation items only and pages run about 96 to 99, so `limit=100` returns around 294 tracks. The header's `trackCount` is YouTube's own count and runs ahead of the rows that parse, because `parse_playlist_items` drops deleted entries (a 1747-song playlist parsed 1731). A generated mix that reports no track count is left at one page and no token. `RDAMPL…` and `RDAMVM…` ids never reach that point: `get_playlist` raises `KeyError` while it parses the header, at any limit, so the playlist route cannot open one. `RDCLAK5uy_…` mixes do parse and report a count, so they read whole like a sized list. That report can disagree with the library list: every owned playlist in one 25-playlist library matched its `get_playlists` count exactly, while a non-owned `RDCLAK5uy_…` mix read 111 there and 105 in its header. Only an owned playlist can be edited, so a count taken from one endpoint is safe to show for the other.

`get_playlist_all_tracks` reads every page, for the callers that cannot work from one: `queuePlaylist` in the player, the duplicate check in `add_playlist_items`, and the row lookup in `remove_playlist_videos`. It always reads from YouTube, because an add or a removal acts on the rows it is about to change.

ytmusicapi's `get_lyrics` reads from an `MPLYt…` browse id, which only a `get_watch_playlist` response carries; a queue track has none. `MusicApi.get_lyrics` therefore takes the playing song's video id, resolves the browse id through the watch playlist, and caches the result per video id, including a song that has no lyrics. The queue panel's Lyrics tab reads it for the current song and refetches when the song changes, and the tab only appears when the song has lyrics.

Timed lyrics come from YouTube's own mobile client, and that client refuses a request carrying both the web `cookie` and its `SAPISIDHASH` — HTTP 400 "invalid argument", whatever the client version, key, user agent or context fields. The same request unsigned returns `timedLyricsModel` with per-line millisecond cue ranges, so `_timed_lyrics` sends it from a second client that never signs in (`_signed_out_client`, held by `_lyrics_lock`). That also keeps `as_mobile()`'s in-place client swap off the client every other call shares, which otherwise 400s a concurrent request. Not every song has timings; then the panel shows the plain text with no highlight, and `lines` is what drives the highlight when they are there.

Lyrics translation (`translate_lyrics`) goes through Google's public translate endpoints (`translate_a/single`, `translate_a/t`) — no key, no client library. The panel's language menu picks the target; each language is its own cached payload under `lyrics:<lang>:v1:<videoId>` for 7 days, so switching is a cache hit after the first read. The whole lyric goes in as one joined block and Google echoes the original beside each translation, so `_translate_lyric_lines` checks the echoed split line for line and falls back to `translate_a/t` (one `q` per line, one entry per `q`, count always matches) when the block comes back split differently; that keeps the timed highlight on the matching words. The endpoints differ by method: `single` answers POST fine, but `t` answers a POST with a 302 and then refuses the GET urllib follows it with (looks like a 429), so `t` must be sent GET with its `q` fields in the query string — hence `_query_batches` measures the *encoded* query, since CJK lyrics encode to nine times their length. A failed request is left uncached so the next press retries, and "song already in the target language" (`language` equals the requested code) is cached because it will not change.

True random on a playlist needs the whole list, and reading it is one continuation page of about 100 songs at a time, in order: 1,742 songs took 9.9 s cold and Liked Music (2,427 rows) about 22 s. So `trueShufflePlaylist` sends two requests at once. `get_playlist_shuffle_tracks` answers from the playlist cache when it holds every page (`nextToken` is null), otherwise reads every page and stores the complete payload, so the next shuffle and the playlist view start from it. `get_playlist_shuffle_opener` is YouTube's own shuffle: one `next` request with the shuffle params, about 0.6 s, returning a random song from anywhere in the list (five draws on the 1,742-song list opened at positions 328 to 1303) and about 50 after it. A cache hit wins the race and the order is drawn whole as before (queue ready in 245 ms, sound at 1.0 s). Otherwise the opener plays at once (sound at 1.2 s on Liked Music, against 23.5 s when it waited) and, when the whole list lands, everything after the songs already played, and after anything the user queued meanwhile, is replaced with a `shuffle_tracks` permutation of the rest. The opener is YouTube's draw rather than ours, so it is only as uniform as YouTube's shuffle; the rest of the queue is a uniform permutation. A first-page opener is why a true shuffle once kept opening from the same ~99 songs, so do not draw it from a partial list. A generated mix never ends, so it stays at one page.

The single-instance lock (`tauri-plugin-single-instance`) is keyed by the app identifier, so it is on in release builds only. With it in a debug build, `dev.ps1` against a machine running the release exe printed the start line and exited with code 0, because it handed over to the release window.

The Related tab: `YTMusic.get_song_related` reads `contents.sectionListRenderer` with no fallback, so a song with nothing related raises `KeyError` even though YouTube answers a `messageRenderer` ("No extra content available"). `app/features/music/related.py` sends that browse request itself and parses a section at a time, so a missing tab is an empty list and a row shape ytmusicapi cannot map costs one section instead of the tab. The panel hides YouTube's own "You might also like" heading, because its "Related to <song>" heading above it already says the same thing.

Every menu component (TrackMenu, SongListMenu, PlaylistMenu, ShuffleMenu, AddToPlaylistPanel, the tuner and language menus) dismisses itself on a global-capture `scroll` event outside its own panel, so a scroll anywhere in the app closes any open menu. That reads app-initiated scrolls as user scrolls: the lyrics picture window follows the playing line, and the queue pins now-playing, and both closed every open menu while they ran — the reported "context menus close when lyrics switch". Their scroll paths call `suppressScrollDismiss(ms)` first and the menu guards skip those (`isProgrammaticScroll()` in `components/ui/menuDom.ts`). A scroll the user makes still closes the menus.

Settings is a column of `SettingsSection` groups from `ui/src/features/settings/components/SettingsSection.tsx`: a small label, a hairline, then `SettingsRow`s of a title, a short explanation, a right-hand control and an optional result line. A new option joins its category (Appearance for UI tweaks, Integrations for external services) instead of becoming another top-level block. Booleans use `components/ui/Switch`; a section's single action is the `SettingsAction` pill in the page. The rows carry no card fill, and explanations cap at 56ch so they stay a readable measure.

## The equalizer and the loopback audio proxy

Playback stays in the page's `<audio>` element, so the equalizer is a Web Audio graph in `ui/src/features/player/lib/equalizer.ts`: a preamp gain, ten peaking biquads at `EQUALIZER_BANDS`, a 150 Hz lowshelf and a 6 kHz highshelf, built once for the page with both player elements feeding it (each through its own deck, see **Beat matching**) and ramped with `setTargetAtTime` so a drag does not click. Off sets every gain to 0 dB instead of unwiring, because capturing a media element cannot be undone. The graph is built on the element's first `play`: a context created outside a gesture starts suspended, and a suspended context silences the media it captured. Settings live in `preferences.json` under `equalizer`, validated to ten bands within ±12 dB.

Vite has no hot-update boundary for that file, so editing it reloads the page; a React refresh can still re-attach the module to the element that is already playing, and capturing an element twice throws `InvalidStateError` and leaves the equalizer dead with the audio still flowing through the old graph. The graph is therefore stored on the element under `__ytmusicEqualizer`, and a second attach adopts it. Faders that do nothing after an edit are this, not the bridge.

`EqualizerSection`'s faders are drawn rails with the real `input[type=range]` hidden inside. A drag reads the rail's own rect, so the thumb lands exactly under the cursor, and it listens on `window` rather than capturing the pointer, so a drag that leaves the rail keeps steering. The wheel handler must be non-passive (React's `onWheel` is passive, so it cannot cancel the scroll) and must write through a ref: three notches dispatched inside one render all read the same stale value and moved a fader one step instead of three.

There is no automatic headroom, by request: the preamp is a manual slider, and a curve that boosts clips at the device above 0 dBFS. Do not add the cut back. An automatic version was built, shipped into a branch, and removed the same day, so treat it as a decided question rather than an unfinished one: the developer tunes the preamp, or turns the volume down until the distortion stops.

The element's own `volume` scales the signal before the graph, so an EQ that boosts 23 dB still reaches full scale with the volume at 8%: `volume` and the curve multiply. That is why a clipping threshold belongs to the pair, not to the EQ, and why turning the volume down until the distortion stops caps how loud the app can get.

That graph needs a CORS-clean element, and googlevideo will not give it one: a signed-in URL answers `Access-Control-Allow-Origin: https://www.youtube.com` and no header at all for a `localhost` origin (October 2026, on the web client and on both fallback clients). An element without CORS is tainted, and `createMediaElementSource` on it outputs silence. So `audio_stream` returns `http://127.0.0.1:<port>/audio/<token>` from `app/util/audio_proxy.py`, an in-process server that replays the request's `Range` at googlevideo and answers CORS itself. Only URLs Python resolved get a token, so the port is not an open proxy. The player's element carries `crossorigin="anonymous"` before its first `src` is assigned.

Measured in a dev window: preamp −12 dB took the tapped output RMS from 0.079 to 0.020 (4×, as it should), and bass +12 dB raised the 40–120 Hz to 800–2500 Hz ratio from 14 to 21. To tap the output yourself, wrap `AudioNode.prototype.connect` before the first play and insert an `AnalyserNode` where a node connects to `context.destination`; tapping the media source measures the signal before the filters. `cli.py eval` cannot grant user activation, so a click dispatched from `eval` is not a gesture — this WebView2 starts audio contexts running anyway, which is why the measurements work.

## Always-on-top player

The always-on-top player is a second window: frameless and `on_top`, 380x560, or 380x120 collapsed. It defaults off and has no Settings row: the player bar's popout button is the switch, `open_popout`/`close_popout` store the choice in `enabled`, and a launch reopens the window only when it was open (`popout.restore` reads it; `_close_popout` on quit closes without writing, so shutdown order does not reset the choice). `app/util/popout.py` owns it, `app/main.py` exposes `get_popout`, `open_popout`, `close_popout`, `set_popout_pinned`, `set_popout_collapsed` and `focus_main`, and the window loads the same page with `?popout=1`, which makes `main.tsx` mount `PopoutApp` instead of `App`. Pin/collapse/close are not a header band: the page has none, and `WindowButtons` (`ui/src/features/popout/components/WindowButtons.tsx`) floats at each surface's top-right corner. Geometry is saved on close and after a move, and a rectangle no monitor can reach falls back to the primary screen's top right.

The popout never plays audio. The main window owns the only `<audio>` element, so the popout mounts neither `PlayerProvider` nor `Player`; a second copy would play the song twice and write the account's history twice. `ui/src/features/player/lib/playback.ts` is the store `Player.tsx` publishes playing, position, duration and loop into, and `PopoutBridge` sends that plus the player context over a `BroadcastChannel` named `ytmusic-popout`: a `state` message when the song, queue or lyrics change, a `tick` about four times a second for the clock. Commands travel back the same way and run through the main window's real handlers, which is what keeps one queue, one like state and one history write. The popout answers a `hello` with a fresh snapshot, so it catches up after a restore or a reload.

Both windows are same-origin (the Vite origin, or the one `serve_ui` URL, whose server is a `ThreadingHTTPServer`), which is what makes the channel work. The collapsed layout comes from `window.innerHeight`, not from the saved preference: Python owns the size and a resize is the only truth, so a collapse from the dev surface cannot leave the page laid out for the wrong height.

A frameless window keeps the border it was created with, so the page came up 16x39 short of the requested size. `popout._create` calls `window.resize()` once after creation, which makes `Size` and `ClientSize` the same number; every later `resize` is exact. A surviving popout also keeps the WinForms loop alive after the main window is destroyed, so `main.py` closes it from the main window's `closing` event. Without that, `cli.py stop` reports success and leaves a process with no player, and the only way out is `call close_popout`.

`RelatedPanel` takes `currentVideoId`, `onPlay` and `onOpen` instead of reading `usePlayer` and `useLocation`, which is what lets both windows use it. The popout's `TrackMenu` omits `onNewPlaylist`, so creating a playlist stays a main-window action, and its queue rows have no drag reorder: a 380px drag target is fussy, so the row menu is the path there.

## Audio streams and the PO-token wall

YouTube gates the Google Video Server per account in rolling experiments (yt-dlp's PO Token Guide tracks which client is gated when): the player response still lists URLs, but fetching the bytes returns 403. The signature in the log is a successful resolve followed by instant failure, visible in Python as `Audio stream` lines with no playback and in the UI as a play icon that flips back within a second. Premium accounts are exempt, which is why one machine plays and another with the same exe does not; the reported free account got the wall on 2026-10-17 while the Premium developer account did not.

`audio_stream` therefore verifies every URL before the UI gets it: two 2 KB ranged reads, the head and the middle of the file. The middle read matters because some gated clients answer the head and 403 the rest. Its offset comes from the file's own length, read from the head response's `Content-Range`, because a fixed offset is past the end of any file under twice that size and googlevideo answers with HTTP 416, which reads exactly like a refusal in the toast: two 61-second songs (1.9 MB and 2.0 MB) failed on all three clients until the offset followed the length. A 416 carries `Content-Range: bytes */<total>`, so `_verify` retries at that file's middle instead of refusing it. When the signed-in web client's URL fails verification, the same call falls back to VISIONOS, then ANDROID_VR, requested anonymously on `www.youtube.com/youtubei/v1/player` with the captured session headers (visitor id passes the bot wall) but no cookies or authorization; those clients answer with plain URLs that need no solver. The success log names the client that served: `Audio stream <id> itag=… (VISIONOS, HTTP 206 audio/mp4)`. A `web attempt failed: HTTP 403` warning followed by a VISIONOS line is the wall; both fallbacks refusing means it moved further and PO tokens are the next step, for which `yt-dlp-ejs` (0.8.0) has no BotGuard solver, only signature and n-challenge.

History is written from the audio element's `playing` event, not `play`: `play` fires the moment `play()` is accepted, before any byte arrives, which added every refused song to the account's history (about 40 entries on the reported machine in a day). The player toast now carries the Python error message, so a remote user can report the reason from a screenshot.

A stream can pass that check and still fail in the player: the element reads it through the loopback proxy, and googlevideo can refuse that read. Two lines in `ytmusic.log` cover it. `Audio proxy: <id> upstream HTTP <status> for Range <range>` is what googlevideo answered the element, and `Playback error for <id>: MediaError <code>` is the element's own error, sent from `Player.tsx` through `report_playback_error`. A song that logs `Audio stream` twice a few seconds apart and never logs a history line is this case: the first read failed and the retry did too. The proxy remembers each upstream URL it was refused, and the player's retry (`refresh=true` from `onError`) then tries the other clients before the one that failed, logging `the player could not read the <client> stream; trying other clients first`. The fallback clients send no cookies, so they still work when the session has gone bad. To check it, resolve a song, request its proxy URL with `Range: bytes=999999999-` (googlevideo answers 416), then call `get_audio_stream` again with `--json "[\"<id>\", true]"`: the stream should come from VISIONOS.

The first song of a session is the slow one: until it asks, `_player_source` has to download the player script, and the qjs process has to parse it into its two challenge solvers. That work does not depend on the song, so `main.py` calls `audio_stream.warm` two seconds after the page loads and the arm happens while the user browses; a fresh launch goes click to sound in about 2.4 seconds instead of up to 8. A later song in the same session is about 0.4 seconds, because the solver is armed and the UI has preloaded it. Warming is best effort and skips silently when there is no `browser.json`.

A play press during a stream read must not start another one. `Player.tsx` marks the read in `pendingLoadRef`; while it matches the current song the press only sets the play intent, and the pending read starts playback when it lands. Restarting it (which `onPlay` used to do with `refresh=true`) threw the first read away and began a second, so the first song of a session played only after a pause and play.

A dev window is a real window on the desktop, so anyone can click a song in it while an agent works; that plays it and writes the history row, and the log line reads as if the agent did it. Verified once: a history entry appeared in a verifier's instance that no command in the record played. Stop every instance when a run ends, and read a history line with that in mind before blaming the run. The same window takes wheel events over the volume button, so a volume that changed under a run is usually someone at the machine, not the code.

## Crossfade and the two audio elements

`Player.tsx` owns two `<audio>` elements and alternates them: one carries the current song, the other preloads the next track. The idle one is what makes a hand-over cost no network — a crossfade starts on time, and a song change with the crossfade off swapped in 33 ms against a stream lookup when it is not staged.

- A hand-over commits `currentSong` at the start of the blend, so the title, lyrics, history and media keys switch where the audio does. Everything downstream reads `currentSong`; only the element on its way out still holds the previous song.
- A hand-over's levels are the deck gains in `lib/equalizer.ts` (`mixDeck`), equal power, set with `setTargetAtTime`. `element.volume` carries only the master volume, on both elements. `mixDeck` returns false until the graph exists (before the first `play`), and remembers the request for when it does.
- Anything that syncs to "the" audio must ask `activeAudio()` from `lib/activeAudio.ts`. `document.querySelector("audio")` returns whichever element comes first, so the video overlay gates its document-level play, pause and seeked listeners on the active element; without that the fading tail pauses the picture.
- A blend starts only when the idle element already holds the next id at `readyState >= 2`. Otherwise the song is left to end and the ordinary path runs, because a fade that opens a hole is worse than no fade.
- Pause, seek, next, previous and repeat-one each cancel a running blend, so a tail is never left playing alone. Repeat-one takes no crossfade.
- The elements only mount with the first song, so element state set on mount (the volume) misses them. Apply it where the song changes, which is what `activate()` does.
- The length is `get_crossfade_seconds` in `app/util/preferences.py`, capped at 12 s, default 6, and Settings writes it through `ui/src/lib/crossfade.ts`. The player measures the overlap from what the file has left, so a fade lands on the song's real end even when the listed duration is wrong.

## Beat matching

The Settings switch "Beat matching" (`get_automix`/`set_automix`, default on, needs a crossfade length above 0) makes a hand-over follow the two songs' beats. Three files in `ui/src/features/player/lib/automix/` carry it: `analysis.ts` measures a song, `plan.ts` picks the hand-over, `transition.ts` runs it. `Player.tsx` only arms a plan and commits the song change when the incoming song is first heard.

- A song is measured whole, once. The loopback proxy makes the stream readable, so `library.ts` fetches the file, decodes it at 11 kHz mono and measures it in a worker, then stores the result in the `track-analysis` family through `store_track_analysis`. Send `Range: bytes=0-` on that fetch: with no Range googlevideo sends the file at about playback speed and the fetch looks hung; with one, 9 MB arrives in about half a second. Decode took 1.5 s for a 7-minute song, measuring 0.25 to 1.3 s.
- `ANALYSIS_VERSION` in `analysis.ts` is checked on read. Bump it whenever the measuring changes: the diskcache is shared across instances, so a result stored by an earlier draft otherwise keeps steering the player, and a plan that disagrees with a fresh measurement by exactly one bar is that.
- A song gets two beat grids, one for its first 45 s and one for its last 45 s, each with a confidence. Confidence is 0 unless the beat keeps its phase across the whole span, which is what keeps rubato and beatless endings (several house tracks end that way) on the plain crossfade.
- `planTransition` answers one of three kinds. `beatmatch`: tempos within 6% after octave folding; the incoming song's first bar line is put on one of the outgoing song's, both speeds slide from the old tempo to the new one across the blend, and the bass changes hands on a bar line. `cut`: both grids trusted, tempos too far apart; the new song's first bar lands on the old song's last and the old one is gone a beat later. `crossfade`: anything else, with leading and trailing silence left out.
- A cut starts thinning the old song before the new one is started, so `launchAt` can be later than `from`. Arm on whichever comes first; treating `from` as the start made every cut look like a missed start and fall back to the crossfade.
- Speed changes use `preservesPitch = false` on both elements while the switch is on. Measured with a sine through an element: with pitch preserved, Chromium's time stretcher clicks whenever the rate leaves or returns to exactly 1.0; without it there were no clicks, and `currentTime` follows the rate. The price is up to a semitone of pitch at the far end of a 6% match, on the quieter song.
- The incoming song is held on its line by nudging `playbackRate` from the two `currentTime`s every 16 ms. Reported positions were checked against the audio at the graph (waveform match against the decoded file): the two decks differ by a steady 1.0 to 1.3 ms. A preloaded element starts about 3 ms after `play()`, not tens of milliseconds.
- To test a hand-over, play a row, read the plan from `window.__ytmusicTransition` (dev only), seek the song to a few seconds before `launchAt`, and read `.trace` afterwards: one row per tick with both positions, the error in seconds and both rates. Settle (Deluxe) by Disclosure, `#/album/MPREb_9YoIHCqSG8g`, has all three kinds in track order: rows 3 to 4 beatmatch (124 to 120 BPM), 12 to 13 cut (124 to 109), 4 to 5 crossfade.
- An `import()` of an app module from `devctl.ps1 eval` returns the instance from before the last hot update. Add `?t=<now>` for a pure module such as `analysis.ts`; a module with state (`library.ts`) cannot be reached that way after an edit, so reload first. Editing `analysis.ts` reloads the page, because the worker depends on it.

## Updates

`app/version.py` is the number the check compares with GitHub, so a release tag without a bump ships an exe that thinks it is the previous one. `app/features/updates.py` reads `/releases?per_page=30` and skips drafts, prereleases and tags that do not parse as `vX.Y.Z` (`alpha-1` and `alpha-2` do not), then verifies the asset's `size` and `digest` before anything can replace the exe.

Windows will not delete or overwrite a running image; a onefile exe runs as a bootloader plus the app process, so no single PID wait is safe. The swap is a generated `%LOCALAPPDATA%\YTMusic\update\install-update.cmd` that retries a rename (the only reliable "both processes let go" test), keeps `YTMusic.exe.old`, moves the download in and starts it. The next start deletes the `.old`, which is the proof the new build runs. The helper has no console, so `timeout` refuses its input and `ping` is the sleep. The exe's folder must be writable: Program Files fails before the download, naming the folder. A dev window checks but refuses to install, because its `sys.executable` is python.exe.

PyInstaller's onefile bootloader puts `_PYI_APPLICATION_HOME_DIR` and `_PYI_ARCHIVE_FILE` in the child's environment. A relaunched exe that inherits them looks for python3xx.dll in the extraction folder the old bootloader is deleting, and dies in "Failed to load Python DLL" before it extracts its own. `_spawn` strips every `_PYI_*` (and `_MEIPASS2`), and the helper clears the same names again because it is the process that hands its environment to the new exe.

Settings shows the version and, when frozen and newer, the button. The check is warmed at startup and cached in memory for six hours; a failed check is retried after a minute.

The same row opens "What's new", a modal over `updates.history()`. It reads the release list the check already fetched, so opening it costs no request. `_notes` reads each body into the release's opening sentence plus one entry per change, each with a title and the sentence under it, because a bare headline ("Cache-first feeds") says nothing to someone who has not read the code. Both shapes the repo has published still parse: a `### Heading` with a paragraph under it, and a bullet that leads with a bold title; bullets under "Also included" (or `## Also included`, which the oldest release used) become the smaller entries. It stops at the `## Install` section every release ends with. Credits go before links are flattened: the other order leaves "(#77, #78)" where the trailing `([#77](...))` was. The dialog shows the title, its explanation, the smaller items as a plain list and a "View on GitHub" link, which pywebview hands to the browser because `OPEN_EXTERNAL_LINKS_IN_BROWSER` is on by default. Rows fold, and the running release (or the newest one) opens by default.

## Music video overlay

The player bar's video button toggles a video overlay when the playing song has a music video. `currentVideoId` in `PlayerContext` decides this with `musicVideoId`: the row's own id when its `videoType` is `MUSIC_VIDEO_TYPE_OMV`, or the watch playlist's `counterpart` id when the counterpart is an OMV. Library songs are all `MUSIC_VIDEO_TYPE_ATV`, so the counterpart is the usual path.

`VideoOverlay` draws over the sidebar and the routed content on black. `main.tsx` wraps the sidebar and the content pane in a `relative` box and puts the overlay in it, so the black cover reaches the left bar while the queue and the player bar stay put. The overlay is inset and rounded like the other panels. It uses the YouTube IFrame Player API (`lib/youtube.ts` loads `iframe_api` once). The embed is muted and clickable, so the YouTube title and link work, but its control bar is off (`controls=0`), which drops volume, progress, and settings together. YouTube's `controls` is all or nothing, so the subtitle and fullscreen buttons go with the bar; there is no partial bar. Control still moves both ways: capture-phase `play`, `pause`, and `seeked` on the app's `<audio>` move the embed, and the embed's `onStateChange` pauses or plays the audio. The one-second poll keeps the picture on the audio only while both play (`getPlayerState()` is 1), so a pause is left alone instead of being forced back. Playback drift stays around 0.3s. The player bar's video button uses the `dense` icon scale, because the film-frame glyph fills its box and looks larger than the shuffle and repeat icons at the same scale.

## Discord rich presence

`app/util/discord_presence.py` publishes the playing song over Discord's local pipe. Discord takes five `SET_ACTIVITY` calls per user and app in twenty seconds and drops the rest with no error frame, so `_take_slot` is a token bucket and a skipped-through queue coalesces to the newest song instead of publishing every row. A republish every 20 s proves the pipe still lives; it keeps the same `started_at`, taken from the page's position, so the elapsed clock does not jump back on each keepalive. `pypresence` gives the handshake no deadline (it reads eight bytes with nothing to stop it waiting), so `_connect` runs it on a thread with `_CONNECT_TIMEOUT` and latches `_wedged`, which only `configure()` clears, rather than retrying a dead pipe every two seconds. A refused payload is retried after `_REJECT_BACKOFF`. The cover is a 256-character URL, so `_remember_image` keeps each image's working mode and stops probing every fallback on every tick. Presence is cleared while paused by design (commit `e45bc98`).

A patched desktop client (Vencord, OpenAsar) can expose no `discord-ipc-*` pipe at all, even with its processes running, and then `Presence.connect()` raises `DiscordNotFound` with nothing to connect to; check with `Test-Path \\.\pipe\discord-ipc-0`. Settings names that state from the worker, and the log line is `Discord rich presence is waiting:` followed by the exception's text.

## Taste

- Rust is the source of truth. Keep business rules, network calls, and YouTube's messy shapes in `desktop/core`. The UI calls one method and renders the result.
- Type it once. Add a method to `methods.ts` and `types.ts` and infer from them; do not redeclare the shape in the UI.
- Complexity belongs at the boundary. Parsing YouTube happens in `yt/parse/` so the UI sees clean objects.
- Every payload crosses the bridge as JSON. Watch what you send, and keep long lists virtualized (`@tanstack/react-virtual`).
- Comments say why: a constraint, an external quirk, or an invariant the code cannot show. Do not restate the name or narrate steps.
- The user runs this all day and notices a stale label and a wrong count. Prefer the honest empty state over a spinner that lies.

## Pull requests and work artifacts

- Never open a pull request unless the developer asks.
- One request is one pull request.
- Do not commit plans, research notes, or scratch files. Keep working material outside the repo.
- A merged pull request is the record. Do not keep a second checklist in the repo.

## Shell

The repo is Windows-only (Tauri on WebView2, PowerShell scripts). Run commands as PowerShell. Use `curl.exe`, not `curl` (an alias for `Invoke-WebRequest` in Windows PowerShell).

## Do what they meant

Treat a request as the intent behind it, not a literal script. When someone asks for X, work out what X implies and do the parts that are clearly the same change: a renamed method moves its callers, a new field reaches the type, the parser, the stored shape and the UI. Before you call it done, search for the other places the change touches.

Stay inside that intent. Do not redesign, reformat, or refactor what nobody asked about, and do not pile on improvements. When the implied work is large, risky, or genuinely ambiguous, do the safe part, say what you skipped, and why.

## Fan the work out

Orchestration is cheap here and usually wins. Split off anything that does not depend on what you are doing: ask an explore subagent "where does this live / how does it work", give a self-contained chunk to a general subagent, and run builds, installs, and long commands as background shells instead of blocking on them. Fire independent calls in the same block so they overlap, and keep the main thread for the decisions and the edits that need it.

Do not parallelize steps that depend on each other, and never let two workers edit the same file: one writer per file. When the pieces come back, check they actually fit together before you trust the result. Parallelism buys time, it does not lower the bar for being right.

## What enforces what

A rule that a check carries is not a rule an agent has to remember. This table pairs each one with the thing that fails when it is broken. A rule with no enforcement is a judgment call, not a check, and is kept only when the mistake is a product decision rather than a repo fact.

| Rule | Enforced by |
| --- | --- |
| A new API method reaches every side | `desktop/core/tests/contract.rs` compares `methods.ts` with the match arms in `api.rs` and `bridge.rs`, and checks each method has a wrapper in `generated/bridge.ts` |
| A Rust-to-UI event needs both sides | the same test compares every `dispatch("...")` literal with `APP_EVENTS` |
| Only the transport touches the native bridge | the same test names any file outside the allowlist that uses `window.pywebview`, `__TAURI_INTERNALS__` or `@tauri-apps/api` |
| Types are checked with `tsc -b`, not `tsc --noEmit` | `check.ps1` runs `tsc -b` with `eslint --quiet`; CI and `desktop\build.ps1` run `check.ps1` |
| Rust stays warning-free | `check.ps1` runs `cargo clippy --workspace -- -D warnings` |
| The release build is the same app | `desktop\build.ps1` runs `check.ps1` before the release build |
| The 16:9 frame is Home only | the `no-restricted-imports` block in `ui/eslint.config.js` |
| A changed cache shape gets a new version | judgment. Bump the family's version in `cache.rs`; a stale shape otherwise paints from disk until its TTL runs out |
| The account is read-only unless the conversation asked | judgment. The write methods are named in **Never destroy what the user has**; the dev `/call` path and the page-level stub are the two ways to drive them |
| The popout never owns audio | judgment. `main.tsx` branches on `?popout=1` before `PlayerProvider`, so the second window cannot mount `Player` or a second `<audio>` |
| The popout drags from its non-interactable surfaces | judgment. Each empty container carries `pywebview-drag-region`, which the transport mirrors to `data-tauri-drag-region`; that attribute only matches the mousedown target itself, so a button under a region does not drag |
| Never kill a process found by name or path | judgment |
| One request is one pull request | judgment |
| Do not commit plans, research notes or scratch files | judgment |
| Keep these notes current | judgment. The table is what keeps it honest: a new rule with no enforcement belongs in the table's last rows, not in prose that reads like a check |

## Keep these notes current

The app changes, so these notes change with it. While you work, watch for a better way to build, inspect, upgrade, or implement something in this repo. When you find one, add it to this file before you finish, so the next agent starts with it instead of rediscovering it.

Write it the way the rest of this file is written: what to run or check, when it helps, and the trap that wastes time. Short and specific, from a real run, not a guess. Do not rewrite or delete notes you have not verified.

Add only what running the repo taught you. No note about your own edit, no in-joke, no "do not delete this"; the next agent cannot use it.

## Apply unslop by default

Run the `unslop` skill (id `unslop`, installed in the global skills source) over all prose in this repo: chat replies, commits, PR text, UI copy, and edits to this file. It is hidden from the model's skill list, so load it yourself with `@unslop` or the skill tool before finalizing text. The existing notes in this file keep their wording; apply unslop to what you add.

## Don't

- Don't delete or alter anything in the signed-in account. See **Never destroy what the user has**.
- Don't ask a question a command could answer, or stop to ask at a two-way door. See **Two-way doors swing freely**.
- Don't kill a process you found by name or path. See **The ways to hurt yourself here**.
- Don't run `pnpm build` alone to produce a release. Use `.\desktop\build.ps1` (it sets `--base ./` and embeds the page).
- Don't read, print, or commit `browser.json` (in the data dir, or `app/browser.json` left over from the Python build). It holds the signed-in session.
