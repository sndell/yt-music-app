// Hand-maintained. Mirrors the dispatcher in desktop/core/src/api.rs: one
// wrapper per method in methods.ts, with the defaults the backend applies.

import type { AppSettings, EqualizerSettings, LikeStatus, PlaylistItemRef, PlaylistPatch, PlaylistPrivacy, SavedSession, SearchFilter, SearchScope } from "../types";

import { callPython } from "../transport";

/** Type-safe access to every shipped Python API method. */
export const PyBridge = {
  /** Add songs to one of the user's playlists. */
  addPlaylistItems: (playlistId: string, videoIds: string[], duplicates: boolean = false) => callPython("add_playlist_items", playlistId, videoIds, duplicates),
  /** Register one played song in the account history. */
  addSongToHistory: (videoId: string) => callPython("add_song_to_history", videoId),
  /** Clear all cached data. */
  clearAllCache: () => callPython("clear_all_cache"),
  /** Hide the always-on-top player window, and keep that across launches. */
  closePopout: () => callPython("close_popout"),
  /** Create a new playlist holding up to the given songs. */
  createPlaylist: (title: string, description: string = "", privacy: PlaylistPrivacy = "PRIVATE", videoIds: string[] | null = null) => callPython("create_playlist", title, description, privacy, videoIds),
  /** Delete one of the user's playlists and forget its usage score. */
  deletePlaylist: (playlistId: string) => callPython("delete_playlist", playlistId),
  /** Apply any mix of title, description and privacy changes at once. */
  editPlaylist: (playlistId: string, patch: PlaylistPatch | null = null) => callPython("edit_playlist", playlistId, patch),
  /** Bring the main window forward, after a click in the popout. */
  focusMain: () => callPython("focus_main"),
  /** Fetch an album by browse id. */
  getAlbum: (browseId: string, forceRefresh: boolean = false) => callPython("get_album", browseId, forceRefresh),
  /** Fetch an artist page: header plus songs, releases, videos, and related artists. */
  getArtist: (channelId: string, forceRefresh: boolean = false) => callPython("get_artist", channelId, forceRefresh),
  /** Fetch the rest of an artist release shelf. */
  getArtistAlbums: (channelId: string, params: string) => callPython("get_artist_albums", channelId, params),
  /** The opening of a song's stream, for the page's tempo analysis. */
  getAudioSample: (videoId: string) => callPython("get_audio_sample", videoId),
  /** Direct audio URL for a song on the signed-in account. */
  getAudioStream: (videoId: string, refresh: boolean = false) => callPython("get_audio_stream", videoId, refresh),
  /** Whether a blend waits for the beat of the song that is ending. */
  getAutomix: () => callPython("get_automix"),
  /** Return YouTube Music's charts for one country. */
  getCharts: (country: string = "ZZ", forceRefresh: boolean = false) => callPython("get_charts", country, forceRefresh),
  /** Vibrant cover color for the queue wash. */
  getCoverColor: (imageUrl: string) => callPython("get_cover_color", imageUrl),
  /** How many seconds the next song fades in before this one ends. 0 is off. */
  getCrossfadeSeconds: () => callPython("get_crossfade_seconds"),
  /** Whether Discord rich presence is on, and if the desktop app is connected. */
  getDiscordPresence: () => callPython("get_discord_presence"),
  /** The saved equalizer: on/off, preamp, bass, treble, and each band's gain. */
  getEqualizer: () => callPython("get_equalizer"),
  /** Return YouTube Music's Explore feed as the sections the page renders. */
  getExplore: (forceRefresh: boolean = false) => callPython("get_explore", forceRefresh),
  /** Return the songs the account played recently, newest first. */
  getHistory: () => callPython("get_history"),
  /** Return every shelf YouTube Music puts on the home feed. */
  getHome: (forceRefresh: boolean = false) => callPython("get_home", forceRefresh),
  /** Whether the experimental horizontal icon nav is on. */
  getHorizontalNav: () => callPython("get_horizontal_nav"),
  /** Fetch the albums saved to the user's YouTube Music library. */
  getLibraryAlbums: (limit: number = 1000, forceRefresh: boolean = false) => callPython("get_library_albums", limit, forceRefresh),
  /** Fetch the artists saved to the user's YouTube Music library. */
  getLibraryArtists: (limit: number = 2000, forceRefresh: boolean = false) => callPython("get_library_artists", limit, forceRefresh),
  /** Fetch the songs saved to the user's YouTube Music library. */
  getLibrarySongs: (limit: number = 5000, forceRefresh: boolean = false) => callPython("get_library_songs", limit, forceRefresh),
  /** Lyrics for a song, with per-line timings when YouTube Music has them. */
  getLyrics: (videoId: string) => callPython("get_lyrics", videoId),
  /** Return YouTube Music's mood and genre sections and their categories. */
  getMoodCategories: (forceRefresh: boolean = false) => callPython("get_mood_categories", forceRefresh),
  /** Return the playlists YouTube Music groups under one mood or genre. */
  getMoodPlaylists: (params: string, forceRefresh: boolean = false) => callPython("get_mood_playlists", params, forceRefresh),
  /** Every track of a playlist, in order. */
  getPlaylistAllTracks: (playlistId: string) => callPython("get_playlist_all_tracks", playlistId),
  /** Read a playlist's header and its first page of tracks. */
  getPlaylistItems: (playlistId: string, forceRefresh: boolean = false) => callPython("get_playlist_items", playlistId, forceRefresh),
  /** Read the page of playlist tracks after the one already loaded. */
  getPlaylistPage: (playlistId: string, pageToken: string) => callPython("get_playlist_page", playlistId, pageToken),
  /** Every track of a playlist, for a true shuffle. */
  getPlaylistShuffleTracks: (playlistId: string) => callPython("get_playlist_shuffle_tracks", playlistId),
  getPlaylistShuffleOpener: (playlistId: string) => callPython("get_playlist_shuffle_opener", playlistId),
  /** Fetch all playlists from the user's YouTube Music library. */
  getPlaylists: (forceRefresh: boolean = false) => callPython("get_playlists", forceRefresh),
  /** Whether the always-on-top player is open, pinned or collapsed. */
  getPopout: () => callPython("get_popout"),
  /** Genre chips that retune the mix around one song. */
  getQueueTuner: (videoId: string) => callPython("get_queue_tuner", videoId),
  /** Return the Quick picks shelf in the older title-and-tracks shape. */
  getQuickPicks: () => callPython("get_quick_picks"),
  /** Playlist ids for the add-to-playlist flyout's recommended row, best first. */
  getRecommendedPlaylists: (limit: number = 4) => callPython("get_recommended_playlists", limit),
  /** YouTube Music's own completions for a partially typed query. */
  getSearchSuggestions: (query: string) => callPython("get_search_suggestions", query),
  /** Return the signed-in user's like status and the release year of a song. */
  getSongInfo: (videoId: string) => callPython("get_song_info", videoId),
  /** YouTube Music's Related tab for the song that started the queue. */
  getSongRelated: (relatedId: string) => callPython("get_song_related", relatedId),
  /** The beat estimate kept for a song, or null when it has never been measured. */
  getSongTempo: (videoId: string) => callPython("get_song_tempo", videoId),
  /** Every published release, newest first, and what each change was. */
  getUpdateHistory: () => callPython("get_update_history"),
  /** The running version and the newest published release. */
  getUpdateStatus: () => callPython("get_update_status"),
  /** Saved player volume, 0-100 on the slider scale. */
  getVolume: () => callPython("get_volume"),
  /** Get a watch playlist for a specific video or playlist. */
  getWatchPlaylist: (videoId: string | null = null, playlistId: string | null = null, radio: boolean = false, shuffle: boolean = false) => callPython("get_watch_playlist", videoId, playlistId, radio, shuffle),
  /** Return a data URL for a cover the webview cannot decode directly. */
  inlineThumbnail: (imageUrl: string) => callPython("inline_thumbnail", imageUrl),
  /** Download the newest release, replace this exe with it, and restart. */
  installUpdate: () => callPython("install_update"),
  /** Invalidate cache for specific playlist IDs. */
  invalidatePlaylistCache: (playlistIds: string[]) => callPython("invalidate_playlist_cache", playlistIds),
  /** Whether a sign-in is saved, and whether YouTube stopped accepting it. */
  isSignedIn: () => callPython("is_signed_in"),
  /** Move one playlist row with YouTube Music's edit_playlist action. */
  movePlaylistItem: (playlistId: string, setVideoId: string, beforeSetVideoId: string = "") => callPython("move_playlist_item", playlistId, setVideoId, beforeSetVideoId),
  /** Show the always-on-top player window, and keep it across launches. */
  openPopout: () => callPython("open_popout"),
  /** Like, remove from library, or dislike a playlist. */
  ratePlaylist: (playlistId: string, rating: LikeStatus) => callPython("rate_playlist", playlistId, rating),
  /** Set the signed-in user's rating for a song. */
  rateSong: (videoId: string, rating: LikeStatus) => callPython("rate_song", videoId, rating),
  /** Remove rows from one of the user's playlists. */
  removePlaylistItems: (playlistId: string, items: PlaylistItemRef[]) => callPython("remove_playlist_items", playlistId, items),
  /** Remove one row per video id, for the picker's add/remove toggle. */
  removePlaylistVideos: (playlistId: string, videoIds: string[], setVideoIds: Record<string, string> | null = null) => callPython("remove_playlist_videos", playlistId, videoIds, setVideoIds),
  /** Log a media error from the player's audio element. */
  reportPlaybackError: (videoId: string, code: number, message: string = "", retried: boolean = false) => callPython("report_playback_error", videoId, code, message, retried),
  /** Search YouTube Music. */
  search: (query: string, filter: SearchFilter | "" = "", scope: SearchScope | "" = "", limit: number = 30) => callPython("search", query, filter, scope, limit),
  /** Save the beat-aligned blend choice and return the stored value. */
  setAutomix: (enabled: boolean) => callPython("set_automix", enabled),
  /** Save the crossfade length and return the stored value. */
  setCrossfadeSeconds: (seconds: number) => callPython("set_crossfade_seconds", seconds),
  /** Turn Discord rich presence on or off. */
  setDiscordPresence: (enabled: boolean) => callPython("set_discord_presence", enabled),
  /** Save the equalizer settings and return the stored value. */
  setEqualizer: (settings: EqualizerSettings | null = null) => callPython("set_equalizer", settings),
  /** Save the horizontal icon nav choice and return the stored value. */
  setHorizontalNav: (enabled: boolean) => callPython("set_horizontal_nav", enabled),
  /** Shrink the always-on-top player to its strip, or expand it again. */
  setPopoutCollapsed: (collapsed: boolean) => callPython("set_popout_collapsed", collapsed),
  /** Keep the always-on-top player above other windows, or let it sit. */
  setPopoutPinned: (pinned: boolean) => callPython("set_popout_pinned", pinned),
  /** Save the player volume and return the stored value. */
  setVolume: (volume: number) => callPython("set_volume", volume),
  /** Return the given track ids in a true-random order. */
  shuffleTracks: (videoIds: string[]) => callPython("shuffle_tracks", videoIds),
  /** Open YouTube Music, follow the signed-in page, and store its API headers. */
  signIn: () => callPython("sign_in"),
  /** Remove saved headers and clear the WebView profile. */
  signOut: () => callPython("sign_out"),
  /** Keep an estimate measured in the page, so this song costs nothing next time. */
  storeSongTempo: (videoId: string, bpm: number, offset: number) => callPython("store_song_tempo", videoId, bpm, offset),
  /** Lyrics for a song in another language, split like the original. */
  translateLyrics: (videoId: string, language: string = "en") => callPython("translate_lyrics", videoId, language),
  /** Show the current song on Discord, or clear it when nothing is playing. */
  updateDiscordPresence: (title: string, artist: string, album: string, playing: boolean, elapsed: number, duration: number, artwork: string, videoId: string) => callPython("update_discord_presence", title, artist, album, playing, elapsed, duration, artwork, videoId),
  /** Publish the current song, including its cover, to Windows media keys. */
  updateMediaControls: (title: string, artist: string, playing: boolean, hasNext: boolean, artwork: string = "") => callPython("update_media_controls", title, artist, playing, hasNext, artwork),
  /** Every app preference at once. */
  getSettings: () => callPython("get_settings"),
  /** Store one preference and return the whole set. */
  setSetting: <K extends keyof AppSettings>(key: K, value: AppSettings[K]) => callPython("set_setting", key, value),
  /** The queue and position saved when the app last ran, or null. */
  getSavedSession: () => callPython("get_saved_session"),
  /** Keep the queue and position, so the next launch can resume there. */
  saveSession: (session: SavedSession) => callPython("save_session", session),
  /** Resolve a stream in the background, so a later get_audio_stream returns at once. */
  prefetchAudioStream: (videoId: string) => callPython("prefetch_audio_stream", videoId),
  /** Count a playlist play, for the add-to-playlist recommendations. */
  recordPlaylistPlay: (playlistId: string) => callPython("record_playlist_play", playlistId),
} as const;
