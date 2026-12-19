/**
 * A fake backend for looking at the UI in a plain browser tab.
 *
 * Dev only: `main.tsx` imports it behind `import.meta.env.DEV`, so a build
 * drops it, and it installs only when the URL carries `?mock`. Every method
 * answers with plausible data and no write reaches any account, because there
 * is none. Unknown methods answer null.
 */

import type { AppSettings, SavedSession, Thumbnail, Track, WatchTrack } from "@/lib/api/types";

const cover = (seed: number, label = ""): Thumbnail[] => {
  const hue = (seed * 47) % 360;
  const svg = `<svg xmlns='http://www.w3.org/2000/svg' width='544' height='544'><defs><linearGradient id='g' x1='0' y1='0' x2='1' y2='1'><stop offset='0' stop-color='hsl(${hue},70%,55%)'/><stop offset='1' stop-color='hsl(${(hue + 60) % 360},60%,22%)'/></linearGradient></defs><rect width='544' height='544' fill='url(#g)'/><circle cx='380' cy='170' r='120' fill='hsla(${(hue + 180) % 360},80%,70%,0.25)'/><text x='40' y='500' font-family='Segoe UI,sans-serif' font-size='54' font-weight='700' fill='rgba(255,255,255,0.85)'>${label}</text></svg>`;
  const url = `data:image/svg+xml,${encodeURIComponent(svg)}`;
  return [{ url, width: 544, height: 544 }];
};

const TITLES = [
  "Midnight Drive", "Glass Houses", "Paper Planes", "Slow Bloom", "Neon Rain", "Afterglow", "Northern Lights",
  "Harbor", "Golden Hour", "Static", "Echo Park", "Wildflower", "Satellite", "Low Tide", "Velvet", "Daydream",
  "Feather", "Monsoon", "Lanterns", "Polaroid", "Undertow", "Cinnamon", "Blue Hour", "Driftwood",
];
const ARTISTS = ["Nova Lane", "The Paper Kites", "Lumen", "Okra Sun", "Maya Rivers", "Kite Club", "Solace", "Juno Park"];

const track = (index: number): Track => ({
  videoId: `vid${index}`,
  title: TITLES[index % TITLES.length],
  artists: [{ name: ARTISTS[index % ARTISTS.length], id: `artist${index % ARTISTS.length}` }],
  album: { name: `${TITLES[(index + 5) % TITLES.length]} (Deluxe)`, id: `album${index % 6}` },
  likeStatus: index % 5 === 0 ? "LIKE" : "INDIFFERENT",
  inLibrary: false,
  thumbnails: cover(index),
  isAvailable: true,
  isExplicit: index % 7 === 3,
  videoType: "MUSIC_VIDEO_TYPE_ATV",
  views: null,
  duration: `${2 + (index % 3)}:${String((index * 13) % 60).padStart(2, "0")}`,
  durationSeconds: 120 + (index % 3) * 60 + ((index * 13) % 60),
  setVideoId: `set${index}`,
  addedAt: 1_760_000_000 - index * 86_400,
});

const watchTrack = (index: number): WatchTrack => {
  const source = track(index);
  return {
    videoId: source.videoId,
    title: source.title,
    length: source.duration,
    thumbnail: source.thumbnails,
    likeStatus: source.likeStatus,
    videoType: source.videoType,
    inLibrary: false,
    feedbackTokens: null,
    pinnedToListenAgain: null,
    listenAgainFeedbackTokens: null,
    artists: source.artists,
    album: source.album,
  };
};

const range = (count: number, from = 0) => Array.from({ length: count }, (_, index) => index + from);

const homeItem = (index: number, kind: "song" | "album" | "playlist" | "artist") => ({
  kind,
  title: kind === "artist" ? ARTISTS[index % ARTISTS.length] : TITLES[index % TITLES.length],
  subtitle: kind === "song" ? ARTISTS[index % ARTISTS.length] : kind === "album" ? `Album • ${ARTISTS[index % ARTISTS.length]}` : kind === "artist" ? "1.2M subscribers" : "Playlist • YouTube Music",
  artists: [{ name: ARTISTS[index % ARTISTS.length], id: `artist${index % ARTISTS.length}` }],
  thumbnails: cover(index + 30),
  videoId: kind === "song" ? `vid${index}` : null,
  playlistId: kind === "playlist" ? `PL${index}` : null,
  browseId: kind === "album" ? `album${index}` : kind === "artist" ? `artist${index}` : null,
  explicit: false,
  videoType: kind === "song" ? ("MUSIC_VIDEO_TYPE_ATV" as const) : null,
});

/** A short silent WAV, so the player has something real to load and play. */
const silentWav = (() => {
  let url = "";
  return () => {
    if (url) return url;
    const rate = 8000;
    const seconds = 200;
    const samples = rate * seconds;
    const buffer = new ArrayBuffer(44 + samples);
    const view = new DataView(buffer);
    const text = (offset: number, value: string) => [...value].forEach((char, i) => view.setUint8(offset + i, char.charCodeAt(0)));
    text(0, "RIFF");
    view.setUint32(4, 36 + samples, true);
    text(8, "WAVE");
    text(12, "fmt ");
    view.setUint32(16, 16, true);
    view.setUint16(20, 1, true);
    view.setUint16(22, 1, true);
    view.setUint32(24, rate, true);
    view.setUint32(28, rate, true);
    view.setUint16(32, 1, true);
    view.setUint16(34, 8, true);
    text(36, "data");
    view.setUint32(40, samples, true);
    new Uint8Array(buffer, 44).fill(128);
    url = URL.createObjectURL(new Blob([buffer], { type: "audio/wav" }));
    return url;
  };
})();

let settings: AppSettings = {
  accent: "#e5484d",
  closeToTray: false,
  songNotifications: false,
  resumeSession: true,
  audioQuality: "high",
  normalizeVolume: false,
  compactLists: false,
  reduceMotion: false,
};

const SESSION_KEY = "ytmusic-mock-session";
const delay = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const slow = new URLSearchParams(location.search).has("slow");

const lyricLines = TITLES.slice(0, 16).map((title, index) => ({
  text: `${title.toLowerCase()} in the ${["morning", "evening", "quiet", "city"][index % 4]} light`,
  startMs: index * 6000,
  endMs: index * 6000 + 5800,
}));

const handlers: Record<string, (...args: never[]) => unknown> = {
  get_settings: () => settings,
  set_setting: (key: keyof AppSettings, value: never) => {
    settings = { ...settings, [key]: value };
    return settings;
  },
  get_saved_session: () => {
    const raw = localStorage.getItem(SESSION_KEY);
    return raw ? (JSON.parse(raw) as SavedSession) : null;
  },
  save_session: (session: SavedSession) => {
    localStorage.setItem(SESSION_KEY, JSON.stringify(session));
  },
  is_signed_in: () => ({ signedIn: true, expired: false }),
  get_volume: () => 60,
  get_crossfade_seconds: () => 6,
  get_horizontal_nav: () => false,
  get_equalizer: () => ({ enabled: false, preamp: 0, bass: 0, treble: 0, bands: range(10).map(() => 0) }),
  get_discord_presence: () => ({ enabled: false, connected: false, state: "off", message: "" }),
  get_popout: () => ({ open: false, pinned: true, collapsed: false }),
  get_update_status: () => ({ current: "2.0.0", latest: "2.0.0", available: false, frozen: false, url: "", error: "" }),
  get_cover_color: () => "#3e7bfa",
  get_playlists: () => ({
    playlists: range(14).map((index) => ({
      title: ["Liked Music", "Late night", "Focus", "Running", "Sunday morning", "Road trip", "Discover Mix"][index % 7] + (index >= 7 ? " II" : ""),
      playlistId: index === 0 ? "LM" : `PL${index}`,
      thumbnails: cover(index + 60),
      description: "",
      count: `${20 + index * 7}`,
      owned: index !== 0,
    })),
  }),
  get_home: () => ({
    shelves: [
      { title: "Quick picks", layout: "list", items: range(16).map((index) => homeItem(index, "song")) },
      { title: "Listen again", layout: "row", items: range(10).map((index) => homeItem(index + 3, index % 2 ? "album" : "playlist")) },
      { title: "Recommended artists", layout: "row", items: range(8).map((index) => homeItem(index, "artist")) },
      { title: "New releases", layout: "row", items: range(10).map((index) => homeItem(index + 9, "album")) },
    ],
  }),
  get_playlist_items: (playlistId: string) => ({
    owned: true,
    id: playlistId,
    privacy: "PRIVATE",
    description: "Slow songs for the drive home, and a few for the morning after.",
    views: 0,
    duration: "1 hour, 12 minutes",
    trackCount: 24,
    title: "Late night",
    thumbnails: cover(61),
    author: { name: "You", id: "me" },
    year: "2026",
    tracks: range(24).map(track),
    durationSeconds: 4320,
    dominantColor: "#2a3d7a",
    nextToken: null,
  }),
  get_album: (browseId: string) => ({
    browseId,
    title: "Golden Hour (Deluxe)",
    type: "Album",
    description: null,
    artists: [{ name: "Nova Lane", id: "artist0" }],
    year: "2025",
    trackCount: 12,
    duration: "44 minutes",
    durationSeconds: 2640,
    audioPlaylistId: "OLAK5uy_mock",
    thumbnails: cover(8),
    dominantColor: "#7a3d2a",
    tracks: range(12).map(track),
    otherVersions: [],
  }),
  get_artist: (channelId: string) => ({
    channelId,
    name: "Nova Lane",
    description: "Nova Lane writes quiet songs for loud cities.",
    views: null,
    subscribers: "1.2M",
    monthlyListeners: "3.4M",
    thumbnails: cover(4),
    dominantColor: "#3d2a7a",
    shuffleId: null,
    radioId: null,
    songs: { browseId: null, params: null, items: range(5).map(track) },
    albums: { browseId: null, params: null, items: range(6).map((index) => ({ title: TITLES[index], year: "2024", type: "Album", browseId: `album${index}`, thumbnails: cover(index + 10), explicit: false })) },
    singles: null,
    shows: null,
    videos: null,
    related: range(6).map((index) => ({ title: ARTISTS[index], browseId: `artist${index}`, subscribers: "400K", thumbnails: cover(index + 20) })),
  }),
  get_library_songs: () => ({ songs: range(40).map(track) }),
  get_library_albums: () => ({ albums: range(12).map((index) => ({ browseId: `album${index}`, playlistId: null, title: TITLES[index], type: "Album", thumbnails: cover(index + 40), artists: [{ name: ARTISTS[index % 8], id: `artist${index % 8}` }], year: "2024" })) }),
  get_library_artists: () => ({ artists: range(8).map((index) => ({ browseId: `artist${index}`, name: ARTISTS[index], songCount: 5 + index, thumbnails: cover(index + 20) })) }),
  get_watch_playlist: (videoId: string | null) => {
    const start = Number((videoId ?? "vid0").replace("vid", "")) || 0;
    return { tracks: range(20, start).map(watchTrack), playlistId: "RDmock", lyrics: "MPLYt_mock", related: null };
  },
  get_queue_tuner: () => [],
  get_song_info: () => ({ likeStatus: "INDIFFERENT", year: "2025" }),
  get_lyrics: () => ({ lyrics: lyricLines.map((line) => line.text).join("\n"), source: "Source: Mock", hasTimestamps: true, lines: lyricLines }),
  get_audio_stream: () => ({ url: silentWav(), mimeType: "audio/wav", bitrate: 64, itag: 0, audioQuality: "AUDIO_QUALITY_MEDIUM", expiresInSeconds: 21_600, loudnessDb: 3.2, durationSeconds: 200 }),
  get_recommended_playlists: () => ({ playlistIds: ["PL1", "PL2"] }),
  get_search_suggestions: () => [],
  get_track_analysis: () => null,
};

const click = (match: (element: HTMLElement) => boolean) =>
  [...document.querySelectorAll<HTMLElement>("button, [role=button]")].find(match)?.click();

/**
 * `&scene=<name>` drives the page into one state after load, so a headless
 * browser can screenshot it: `msedge --headless --screenshot --virtual-time-budget=9000`.
 */
const runScene = async (scene: string) => {
  // Headless virtual time does not finish CSS transitions, so a shot would
  // catch every entrance half-faded.
  document.documentElement.dataset.motion = "reduce";
  await delay(1200);
  click((element) => element.textContent?.trim() === "Play all");
  await delay(900);
  const route: Record<string, string> = { playlist: "#/playlist/PL1", settings: "#/settings", album: "#/album/album1" };
  if (route[scene]) window.location.hash = route[scene];
  await delay(700);
  if (scene === "nowplaying") click((element) => element.getAttribute("aria-label") === "Open Now Playing");
  if (scene === "sleep") click((element) => element.getAttribute("aria-label") === "Sleep timer");
  if (scene === "shortcuts") window.dispatchEvent(new KeyboardEvent("keydown", { key: "?" }));
};

export const installMockBackend = () => {
  const api = new Proxy(
    {},
    {
      get: (_target, name: string) => async (...args: never[]) => {
        await delay(slow ? 1500 : 60);
        const handler = handlers[name];
        if (!handler) {
          console.info(`[mock] ${name} has no mock; answering null`, args);
          return null;
        }
        return handler(...args);
      },
    },
  );
  (window as unknown as { pywebview: { api: unknown } }).pywebview = { api };
  const scene = new URLSearchParams(location.search).get("scene");
  if (scene) void runScene(scene);
};
