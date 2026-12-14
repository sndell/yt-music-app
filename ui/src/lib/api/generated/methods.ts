// Hand-maintained. Mirrors the dispatcher in desktop/core/src/api.rs: a
// method added there needs its entry here and its wrapper in bridge.ts.

import type { AlbumDetails, AppSettings, ArtistDetails, ArtistRelease, AudioSample, AudioStream, Charts, DevLogEntry, DiscordPresenceStatus, EqualizerSettings, ExploreFeed, HomeFeed, LibraryAlbums, LibraryArtists, LibraryPlaylists, LibrarySongs, LikeStatus, Lyrics, MoodCategories, MoodPlaylists, PlaylistDetails, PlaylistItemRef, PlaylistPage, PlaylistPatch, PlaylistPrivacy, PopoutPrefs, QuickPicks, SavedSession, RelatedSection, SearchFilter, SearchResult, SearchScope, SearchSuggestion, SongTempo, Track, TranslatedLyrics, UpdateHistory, UpdateInstall, UpdateStatus, WatchPlaylist, WatchTunerChip } from "../types";

export interface ApiMethods {
  /** Vibrant cover color for the queue wash. */
  get_cover_color: { params: [imageUrl: string]; response: string | null };
  /** Return a data URL for a cover the webview cannot decode directly. */
  inline_thumbnail: { params: [imageUrl: string]; response: string | null };
  /** Fetch all playlists from the user's YouTube Music library. */
  get_playlists: { params: [forceRefresh?: boolean]; response: LibraryPlaylists };
  /** Fetch the albums saved to the user's YouTube Music library. */
  get_library_albums: { params: [limit?: number, forceRefresh?: boolean]; response: LibraryAlbums };
  /** Fetch the songs saved to the user's YouTube Music library. */
  get_library_songs: { params: [limit?: number, forceRefresh?: boolean]; response: LibrarySongs };
  /** Fetch the artists saved to the user's YouTube Music library. */
  get_library_artists: { params: [limit?: number, forceRefresh?: boolean]; response: LibraryArtists };
  /** Return the songs the account played recently, newest first. */
  get_history: { params: []; response: { songs: Track[] } };
  /** Return every shelf YouTube Music puts on the home feed. */
  get_home: { params: [forceRefresh?: boolean]; response: HomeFeed };
  /** Return the Quick picks shelf in the older title-and-tracks shape. */
  get_quick_picks: { params: []; response: QuickPicks };
  /** Return YouTube Music's Explore feed as the sections the page renders. */
  get_explore: { params: [forceRefresh?: boolean]; response: ExploreFeed };
  /** Return YouTube Music's mood and genre sections and their categories. */
  get_mood_categories: { params: [forceRefresh?: boolean]; response: MoodCategories };
  /** Return the playlists YouTube Music groups under one mood or genre. */
  get_mood_playlists: { params: [params: string, forceRefresh?: boolean]; response: MoodPlaylists };
  /** Return YouTube Music's charts for one country. */
  get_charts: { params: [country?: string, forceRefresh?: boolean]; response: Charts };
  /** Search YouTube Music. */
  search: { params: [query: string, filter?: SearchFilter | "", scope?: SearchScope | "", limit?: number]; response: SearchResult[] };
  /** YouTube Music's own completions for a partially typed query. */
  get_search_suggestions: { params: [query: string]; response: SearchSuggestion[] };
  /** Return the given track ids in a true-random order. */
  shuffle_tracks: { params: [videoIds: string[]]; response: string[] };
  /** Read a playlist's header and its first page of tracks. */
  get_playlist_items: { params: [playlistId: string, forceRefresh?: boolean]; response: PlaylistDetails };
  /** Read the page of playlist tracks after the one already loaded. */
  get_playlist_page: { params: [playlistId: string, pageToken: string]; response: PlaylistPage };
  /** Every track of a playlist, in order. */
  get_playlist_all_tracks: { params: [playlistId: string]; response: { tracks: Track[] } };
  /** Every track of a playlist, for a true shuffle. */
  get_playlist_shuffle_tracks: { params: [playlistId: string]; response: { tracks: Track[] } };
  /** YouTube's own shuffle of a playlist: a random opener and about fifty songs after it, from one request. */
  get_playlist_shuffle_opener: { params: [playlistId: string]; response: Pick<WatchPlaylist, "tracks"> };
  /** Fetch an album by browse id. */
  get_album: { params: [browseId: string, forceRefresh?: boolean]; response: AlbumDetails };
  /** Fetch an artist page: header plus songs, releases, videos, and related artists. */
  get_artist: { params: [channelId: string, forceRefresh?: boolean]; response: ArtistDetails };
  /** Fetch the rest of an artist release shelf. */
  get_artist_albums: { params: [channelId: string, params: string]; response: ArtistRelease[] };
  /** Get a watch playlist for a specific video or playlist. */
  get_watch_playlist: { params: [videoId?: string | null, playlistId?: string | null, radio?: boolean, shuffle?: boolean]; response: WatchPlaylist };
  /** Genre chips that retune the mix around one song. */
  get_queue_tuner: { params: [videoId: string]; response: WatchTunerChip[] };
  /** YouTube Music's Related tab for the song that started the queue. */
  get_song_related: { params: [relatedId: string]; response: RelatedSection[] };
  /** Lyrics for a song, with per-line timings when YouTube Music has them. */
  get_lyrics: { params: [videoId: string]; response: Lyrics };
  /** Lyrics for a song in another language, split like the original. */
  translate_lyrics: { params: [videoId: string, language?: string]; response: TranslatedLyrics };
  /** Direct audio URL for a song on the signed-in account. */
  get_audio_stream: { params: [videoId: string, refresh?: boolean]; response: AudioStream };
  /** The opening of a song's stream, for the page's tempo analysis. */
  get_audio_sample: { params: [videoId: string]; response: AudioSample };
  /** The beat estimate kept for a song, or null when it has never been measured. */
  get_song_tempo: { params: [videoId: string]; response: SongTempo | null };
  /** Keep an estimate measured in the page, so this song costs nothing next time. */
  store_song_tempo: { params: [videoId: string, bpm: number, offset: number]; response: SongTempo };
  /** Return the signed-in user's like status and the release year of a song. */
  get_song_info: { params: [videoId: string]; response: { likeStatus: LikeStatus; year: string | null } };
  /** Set the signed-in user's rating for a song. */
  rate_song: { params: [videoId: string, rating: LikeStatus]; response: { likeStatus: LikeStatus } };
  /** Register one played song in the account history. */
  add_song_to_history: { params: [videoId: string]; response: { added: boolean } };
  /** Open YouTube Music, follow the signed-in page, and store its API headers. */
  sign_in: { params: []; response: void };
  /** Whether a sign-in is saved, and whether YouTube stopped accepting it. */
  is_signed_in: { params: []; response: { signedIn: boolean; expired: boolean } };
  /** Remove saved headers and clear the WebView profile. */
  sign_out: { params: []; response: void };
  /** Move one playlist row with YouTube Music's edit_playlist action. */
  move_playlist_item: { params: [playlistId: string, setVideoId: string, beforeSetVideoId?: string]; response: { status: string } };
  /** Add songs to one of the user's playlists. */
  add_playlist_items: { params: [playlistId: string, videoIds: string[], duplicates?: boolean]; response: { status: string; /** New setVideoId per added video, for position-restoring undo. */ setVideoIds: Record<string, string>; /** True when YouTube rejected the edit because the songs were already there. */ duplicate?: boolean; } };
  /** Remove rows from one of the user's playlists. */
  remove_playlist_items: { params: [playlistId: string, items: PlaylistItemRef[]]; response: { status: string } };
  /** Remove one row per video id, for the picker's add/remove toggle. */
  remove_playlist_videos: { params: [playlistId: string, videoIds: string[], setVideoIds?: Record<string, string> | null]; response: { status: string; removed: number } };
  /** Apply any mix of title, description and privacy changes at once. */
  edit_playlist: { params: [playlistId: string, patch?: PlaylistPatch | null]; response: { status: string } };
  /** Delete one of the user's playlists and forget its usage score. */
  delete_playlist: { params: [playlistId: string]; response: { status: string } };
  /** Create a new playlist holding up to the given songs. */
  create_playlist: { params: [title: string, description?: string, privacy?: PlaylistPrivacy, videoIds?: string[] | null]; response: { playlistId: string } };
  /** Like, remove from library, or dislike a playlist. */
  rate_playlist: { params: [playlistId: string, rating: LikeStatus]; response: { status: string } };
  /** Playlist ids for the add-to-playlist flyout's recommended row, best first. */
  get_recommended_playlists: { params: [limit?: number]; response: { playlistIds: string[] } };
  /** Invalidate cache for specific playlist IDs. */
  invalidate_playlist_cache: { params: [playlistIds: string[]]; response: { invalidated: string[]; not_found: string[] } };
  /** Clear all cached data. */
  clear_all_cache: { params: []; response: { cleared: number } };
  /** Publish the current song, including its cover, to Windows media keys. */
  update_media_controls: { params: [title: string, artist: string, playing: boolean, hasNext: boolean, artwork?: string]; response: void };
  /** Whether Discord rich presence is on, and if the desktop app is connected. */
  get_discord_presence: { params: []; response: DiscordPresenceStatus };
  /** Turn Discord rich presence on or off. */
  set_discord_presence: { params: [enabled: boolean]; response: DiscordPresenceStatus };
  /** Show the current song on Discord, or clear it when nothing is playing. */
  update_discord_presence: { params: [title: string, artist: string, album: string, playing: boolean, elapsed: number, duration: number, artwork: string, videoId: string]; response: void };
  /** Saved player volume, 0-100 on the slider scale. */
  get_volume: { params: []; response: number };
  /** Whether the experimental horizontal icon nav is on. */
  get_horizontal_nav: { params: []; response: boolean };
  /** Save the horizontal icon nav choice and return the stored value. */
  set_horizontal_nav: { params: [enabled: boolean]; response: boolean };
  /** Save the player volume and return the stored value. */
  set_volume: { params: [volume: number]; response: number };
  /** The saved equalizer: on/off, preamp, bass, treble, and each band's gain. */
  get_equalizer: { params: []; response: EqualizerSettings };
  /** Save the equalizer settings and return the stored value. */
  set_equalizer: { params: [settings?: EqualizerSettings | null]; response: EqualizerSettings };
  /** How many seconds the next song fades in before this one ends. 0 is off. */
  get_crossfade_seconds: { params: []; response: number };
  /** Save the crossfade length and return the stored value. */
  set_crossfade_seconds: { params: [seconds: number]; response: number };
  /** Whether a blend waits for the beat of the song that is ending. */
  get_automix: { params: []; response: boolean };
  /** Save the beat-aligned blend choice and return the stored value. */
  set_automix: { params: [enabled: boolean]; response: boolean };
  /** Whether the always-on-top player is open, pinned or collapsed. */
  get_popout: { params: []; response: PopoutPrefs };
  /** Show the always-on-top player window, and keep it across launches. */
  open_popout: { params: []; response: PopoutPrefs };
  /** Hide the always-on-top player window, and keep that across launches. */
  close_popout: { params: []; response: PopoutPrefs };
  /** Keep the always-on-top player above other windows, or let it sit. */
  set_popout_pinned: { params: [pinned: boolean]; response: PopoutPrefs };
  /** Shrink the always-on-top player to its strip, or expand it again. */
  set_popout_collapsed: { params: [collapsed: boolean]; response: PopoutPrefs };
  /** Bring the main window forward, after a click in the popout. */
  focus_main: { params: []; response: void };
  /** The running version and the newest published release. */
  get_update_status: { params: []; response: UpdateStatus };
  /** Every published release, newest first, and what each change was. */
  get_update_history: { params: []; response: UpdateHistory };
  /** Download the newest release, replace this exe with it, and restart. */
  install_update: { params: []; response: UpdateInstall };
  /** Every app preference at once. */
  get_settings: { params: []; response: AppSettings };
  /** Store one preference and return the whole set. */
  set_setting: { params: [key: keyof AppSettings, value: AppSettings[keyof AppSettings]]; response: AppSettings };
  /** The queue and position saved when the app last ran, or null. */
  get_saved_session: { params: []; response: SavedSession | null };
  /** Keep the queue and position, so the next launch can resume there. */
  save_session: { params: [session: SavedSession]; response: void };
  /** Resolve a stream in the background, so a later get_audio_stream returns at once. */
  prefetch_audio_stream: { params: [videoId: string]; response: void };
  /** Count a playlist play, for the add-to-playlist recommendations. */
  record_playlist_play: { params: [playlistId: string]; response: void };
  /** Log a media error from the player's audio element. */
  report_playback_error: { params: [videoId: string, code: number, message?: string, retried?: boolean]; response: void };
}

export type ApiMethodName = keyof ApiMethods;
export type ApiParams<M extends ApiMethodName> = ApiMethods[M]["params"];
export type ApiResponse<M extends ApiMethodName> = ApiMethods[M]["response"];

/** Reachable from the page, deliberately outside the UI contract. */
export interface InternalMethods {
  dev_log: { params: [entry?: DevLogEntry | null]; response: void };
}
