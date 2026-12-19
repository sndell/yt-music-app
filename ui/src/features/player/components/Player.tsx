import { useState, useRef, useCallback, useEffect, type AudioHTMLAttributes } from "react";
import { usePlayer } from "../context/PlayerContext";
import { playhead } from "../lib/playhead";
import { attachEqualizer, hasDeck, loadEqualizer, mixDeck } from "../lib/equalizer";
import { setActiveAudio } from "../lib/activeAudio";
import { analysisFor, requestAnalysis } from "../lib/automix/library";
import {
  MIN_CROSSFADE_SECONDS,
  planCrossfade,
  planRemaining,
  planTransition,
  type TransitionPlan,
} from "../lib/automix/plan";
import { startTransition, type Transition } from "../lib/automix/transition";
import { playback } from "../lib/playback";
import { rampVolumes, type Ramp } from "../lib/volumeRamp";
import { onPythonEvent } from "@/lib/pythonEvents";
import { useToast } from "@/components/ui/Toast";
import { useAutomix } from "@/lib/automix";
import { useCrossfadeSeconds } from "@/lib/crossfade";
import { PyBridge } from "@/lib/api";
import { closePopout, openPopout, usePopout } from "@/lib/popout";
import type { Thumbnail, Track } from "@/lib/api/types";
import { useSetting } from "@/lib/settings";
import { PlayerControls } from "./PlayerControls";
import { PlayerProgress } from "./PlayerProgress";
import { ShortcutSheet } from "./ShortcutSheet";
import { SLEEP_FADE_SECONDS, sleepTimer, useSleepTimer } from "../lib/sleepTimer";
import { saveSessionNow, scheduleSessionSave, takePendingResume } from "../lib/resume";
import { useKeyboardShortcuts } from "../hooks/useKeyboardShortcuts";

const RESTART_THRESHOLD_SECONDS = 3;
const PRESENCE_SEEK_SECONDS = 3;
/** Wait for the slider to settle before writing the volume to disk. */
const VOLUME_SAVE_DELAY_MS = 400;
/** How often the end of the song is looked for. The hand-over keeps its own, finer time once it is armed. */
const CROSSFADE_POLL_MS = 100;
/** How far ahead of its first move a hand-over is armed, so a late poll cannot make it late. */
const ARM_LEAD_SECONDS = 0.3;
/** Past this much of a plan's start, what is left of the ending is blended plainly instead. */
const MISSED_START_SECONDS = 0.1;
/** `readyState` at which a preloaded element can start without waiting for audio. */
const READY_TO_START = 2;
/** Normalizing never boosts a quiet song by more than this (+6 dB). */
const MAX_NORMALIZE_GAIN = 2;
/** Arrow-key seek and volume steps. */
const SEEK_STEP_SECONDS = 5;
const VOLUME_STEP = 5;

/**
 * The gain that brings a song to YouTube's loudness target. Positive loudness
 * means louder than the target, so it is turned down; a quiet song is turned
 * up, but only so far, because the boost multiplies the noise floor as well.
 */
const normalizeGain = (loudnessDb: number | null | undefined) =>
  typeof loudnessDb === "number" && Number.isFinite(loudnessDb)
    ? Math.min(MAX_NORMALIZE_GAIN, Math.pow(10, -loudnessDb / 20))
    : 1;

const largestThumbnail = (thumbnails: Thumbnail[] | undefined) => {
  let best = "";
  let width = -1;
  for (const thumb of thumbnails ?? []) {
    if (!thumb.url) continue;
    const size = thumb.width || 0;
    if (size >= width) {
      width = size;
      best = thumb.url;
    }
  }
  return best;
};

// Square curve so the middle of the slider is quieter than a linear 50%.
const sliderToGain = (slider: number) => {
  const t = Math.min(100, Math.max(0, slider)) / 100;
  if (t === 0) return 0;
  return Math.max(0.01, Math.round(t * t * 100) / 100);
};

export const Player = () => {
  const {
    currentSong,
    queueOpen,
    toggleQueue,
    playNext,
    playPrevious,
    hasNext,
    hasPrevious,
    queue,
    currentQueueIndex,
    shuffle,
    toggleShuffle,
    rateSong,
    ratingPending,
    currentVideoId,
    videoOpen,
    toggleVideo,
  } = usePlayer();
  const [isPlaying, setIsPlaying] = useState(false);
  const [loop, setLoop] = useState(false);
  const popout = usePopout();
  const [elapsedTime, setElapsedTime] = useState(0);
  const { showToast } = useToast();
  const [duration, setDuration] = useState(0);
  const elapsedRef = useRef(0);
  const historyVideoIdRef = useRef<string | null>(null);
  const [volume, setVolume] = useState(50);
  const playingRef = useRef(false);
  const ignorePauseRef = useRef(false);
  const requestRef = useRef(0);
  const failedRef = useRef<string | null>(null);
  const lastSeekTime = useRef(0);
  const gain = sliderToGain(volume);
  const gainRef = useRef(gain);
  const normalizeVolume = useSetting("normalizeVolume");
  const normalizeRef = useRef(normalizeVolume);
  normalizeRef.current = normalizeVolume;
  /** YouTube's loudness figure for the song each element holds. */
  const loudnessRef = useRef<[number | null, number | null]>([null, null]);
  /** The sleep timer's fade, 1 at full level and 0 at silence. */
  const sleepLevelRef = useRef(1);
  const sleepRampRef = useRef<Ramp | null>(null);
  /** The song the sleep timer stopped, so its own end does not start the next one. */
  const sleepStoppedRef = useRef<string | null>(null);
  const sleep = useSleepTimer();
  const sleepModeRef = useRef(sleep.mode);
  sleepModeRef.current = sleep.mode;
  const lastAudibleRef = useRef(50);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  // The stream read in flight for the element, so a play press during it waits
  // for that read instead of starting a second one.
  const pendingLoadRef = useRef<{ videoId: string; request: number } | null>(null);
  const crossfadeSeconds = useCrossfadeSeconds();
  const automix = useAutomix();
  // Two elements take turns holding the current song. The idle one buffers the
  // next track, and a hand-over brings it in while the busy one goes out.
  const audioRefs = useRef<Array<HTMLAudioElement | null>>([null, null]);
  const activeIndexRef = useRef(0);
  /** The hand-over in flight, from the next song starting silent to the old one being gone. */
  const transitionRef = useRef<Transition | null>(null);
  /** Each element's share of the mix, kept so a volume change lands on top of it. */
  const levelsRef = useRef<[number, number]>([1, 1]);
  /** The next song already buffered in the idle element, waiting for the hand-over to be committed. */
  const stagedRef = useRef<{ videoId: string; element: number } | null>(null);
  /** A hand-over is decided but the player state has not caught up with it yet. */
  const handingOverRef = useRef(false);
  /** Songs whose preloaded stream failed, so staging does not keep retrying the same URL. */
  const unwarmableRef = useRef<Set<string>>(new Set());
  const [stageRevision, setStageRevision] = useState(0);
  const nextVideoIdRef = useRef<string | null>(null);
  const songVideoIdRef = useRef<string | null>(null);
  const automixRef = useRef(automix);
  playingRef.current = isPlaying;
  elapsedRef.current = elapsedTime;
  gainRef.current = gain;
  automixRef.current = automix;
  nextVideoIdRef.current = hasNext ? (queue[currentQueueIndex + 1]?.videoId ?? null) : null;
  songVideoIdRef.current = currentSong?.videoId ?? null;

  const isCurrent = (node: EventTarget | null) => node === audioRefs.current[activeIndexRef.current];

  /**
   * The level one element plays at outside a blend: the user's volume, the
   * sleep fade, and the song's loudness correction, multiplied. The element's
   * volume tops out at 1, so a boost past it is capped there; a crossfade
   * multiplies its own curve onto this per element.
   */
  const levelFor = useCallback((index: number) => {
    const correction = normalizeRef.current ? normalizeGain(loudnessRef.current[index]) : 1;
    return Math.min(1, Math.max(0, gainRef.current * sleepLevelRef.current * correction));
  }, []);

  /**
   * The slider, sleep fade and loudness correction, on both elements. An
   * element with a deck has its share of the mix set in the graph, so its own
   * volume carries only these; one without has nothing else, and carries both.
   */
  const applyMasterVolume = useCallback(() => {
    audioRefs.current.forEach((node, index) => {
      if (!node) return;
      node.volume = Math.min(1, levelFor(index) * (hasDeck(node) ? 1 : levelsRef.current[index]));
      node.muted = gainRef.current === 0;
    });
  }, [levelFor]);

  /** Puts one element at a share of the mix, with `bassDb` of its low end taken out. */
  const setLevel = useCallback(
    (index: number, level: number, bassDb = 0, settle?: number) => {
      levelsRef.current[index] = level;
      const node = audioRefs.current[index];
      if (!node) return;
      const graphed = mixDeck(node, level, bassDb, settle);
      node.volume = Math.min(1, levelFor(index) * (graphed ? 1 : level));
      node.muted = gainRef.current === 0;
    },
    [levelFor],
  );

  /** Makes an element the one carrying the current song, for anything that syncs to it. */
  const activate = useCallback(
    (index: number) => {
      activeIndexRef.current = index;
      setActiveAudio(audioRefs.current[index]);
      // The elements mount with the first song, after the volume effect has run.
      applyMasterVolume();
    },
    [applyMasterVolume],
  );

  /** Silences and releases an element, so a finished song holds no buffer. */
  const releaseElement = useCallback(
    (index: number) => {
      const node = audioRefs.current[index];
      if (!node) return;
      node.volume = 0;
      node.pause();
      node.removeAttribute("src");
      node.load();
      node.dataset.videoId = "";
      node.playbackRate = 1;
      loudnessRef.current[index] = null;
      // Empty now, so its deck can go back to full for the song it holds next.
      setLevel(index, 1, 0, 0);
    },
    [setLevel],
  );

  /**
   * Drops a hand-over that is still running. Once the next song has been heard
   * the player is already on it, so the old one goes. Before that the old song
   * is still the current one, and the next goes back to waiting its turn.
   */
  const cancelTransition = useCallback(() => {
    const transition = transitionRef.current;
    if (!transition) return;
    transitionRef.current = null;
    transition.cancel();
    const outIndex = transition.out === audioRefs.current[0] ? 0 : 1;
    const intoIndex = 1 - outIndex;
    if (activeIndexRef.current === intoIndex) {
      releaseElement(outIndex);
      setLevel(intoIndex, 1, 0);
    } else {
      transition.into.pause();
      try {
        transition.into.currentTime = 0;
      } catch {
        // Nothing loaded to rewind.
      }
      setLevel(intoIndex, 1, 0, 0);
      setLevel(outIndex, 1, 0);
    }
    setStageRevision((revision) => revision + 1);
  }, [releaseElement, setLevel]);

  // The equalizer owns the audio graph per element, so it has to see the node
  // before the first stream is assigned to it.
  const bindAudio = (index: number) => (node: HTMLAudioElement | null) => {
    audioRefs.current[index] = node;
    if (!node) return;
    attachEqualizer(node);
    node.preservesPitch = !automixRef.current;
  };

  // Beat matching changes a song's speed, and the two ways Chromium can do that
  // are not equal. Keeping the pitch (its default) clicks every time the rate
  // leaves or returns to 1: measured on a sine, a discontinuity 70 to 275 times
  // the signal's own curvature at each of those moments. Letting pitch follow
  // speed runs everything through one resampler, which changed rate six times
  // in that test without a single one. So pitch follows speed while this is on,
  // and the planner keeps the speed change small enough not to be heard as one.
  useEffect(() => {
    for (const node of audioRefs.current) if (node) node.preservesPitch = !automix;
  }, [automix]);

  useEffect(() => {
    void loadEqualizer();
  }, []);

  const playAudio = useCallback((audio: HTMLAudioElement) => {
    void audio.play().then(() => {
      if (!playingRef.current) audio.pause();
    }).catch((error: unknown) => {
      if (error instanceof DOMException && error.name === "AbortError") return;
      if (!playingRef.current) return;
      setIsPlaying(false);
    });
  }, []);

  /** `startAt` puts the playhead there before the first frame, for a resume or a retry. */
  const loadStream = useCallback((videoId: string, refresh = false, startAt = 0) => {
    const request = ++requestRef.current;
    const audio = audioRefs.current[activeIndexRef.current];
    if (!audio) return;
    pendingLoadRef.current = { videoId, request };
    ignorePauseRef.current = true;
    audio.pause();
    audio.removeAttribute("src");
    audio.load();
    audio.dataset.videoId = videoId;
    void PyBridge.getAudioStream(videoId, refresh).then((result) => {
      if (request !== requestRef.current) return;
      const node = audioRefs.current[activeIndexRef.current];
      if (!node) return;
      if (!result.success) {
        ignorePauseRef.current = false;
        setIsPlaying(false);
        showToast(result.error.message || "Could not play this song", "error");
        return;
      }
      if (!result.data.url) {
        ignorePauseRef.current = false;
        setIsPlaying(false);
        showToast("Could not play this song", "error");
        return;
      }
      loudnessRef.current[activeIndexRef.current] = result.data.loudnessDb ?? null;
      node.volume = levelFor(activeIndexRef.current);
      node.muted = gainRef.current === 0;
      node.src = result.data.url;
      // Set before the metadata loads, this becomes the element's starting point.
      if (startAt > 0) node.currentTime = startAt;
      ignorePauseRef.current = false;
      if (playingRef.current) playAudio(node);
    }).finally(() => {
      if (pendingLoadRef.current?.request === request) pendingLoadRef.current = null;
    });
  }, [levelFor, playAudio, showToast]);

  /** The idle element, if it is holding the next track ready to start. */
  const stagedElement = useCallback((): number | null => {
    const nextId = nextVideoIdRef.current;
    // The same song twice in a row would leave the hand-over with nothing to
    // react to, since the player state would not change at all.
    if (!nextId || nextId === songVideoIdRef.current || transitionRef.current) return null;
    const element = 1 - activeIndexRef.current;
    const spare = audioRefs.current[element];
    if (!spare || spare.dataset.videoId !== nextId || spare.readyState < READY_TO_START) return null;
    return element;
  }, []);

  /**
   * Moves the player to the song a hand-over has just made audible.
   *
   * The song is committed to the player state, so every reader of
   * `currentSong` moves with the audio: the title, lyrics, history and the
   * media keys all switch where the next song comes in, the way they would if
   * it had simply started.
   */
  const commit = useCallback(
    (element: number) => {
      const nextId = nextVideoIdRef.current;
      if (!nextId || handingOverRef.current) return;
      handingOverRef.current = true;
      stagedRef.current = { videoId: nextId, element };
      void playNext().then((advanced) => {
        if (advanced) return;
        stagedRef.current = null;
        handingOverRef.current = false;
        cancelTransition();
      });
    },
    [cancelTransition, playNext],
  );

  /** Puts the sleep fade back to full level, for a timer that was cancelled mid-fade. */
  const cancelSleepFade = useCallback(() => {
    sleepRampRef.current?.cancel();
    sleepRampRef.current = null;
    if (sleepLevelRef.current === 1) return;
    sleepLevelRef.current = 1;
    applyMasterVolume();
  }, [applyMasterVolume]);

  /** The timer's end: pause, then restore the volume for the next press of play. */
  const finishSleep = useCallback(() => {
    sleepRampRef.current?.cancel();
    sleepRampRef.current = null;
    cancelTransition();
    playingRef.current = false;
    setIsPlaying(false);
    sleepStoppedRef.current = songVideoIdRef.current;
    audioRefs.current[activeIndexRef.current]?.pause();
    sleepLevelRef.current = 1;
    applyMasterVolume();
    sleepTimer.clear();
  }, [applyMasterVolume, cancelTransition]);

  /** Ramps the sleep level to silence over `seconds`, then stops playback. */
  const startSleepFade = useCallback(
    (seconds: number) => {
      if (sleepRampRef.current) return;
      if (!playingRef.current) {
        finishSleep();
        return;
      }
      const from = sleepLevelRef.current;
      sleepRampRef.current = rampVolumes({
        timer: true,
        lengthMs: Math.max(0, seconds) * 1000,
        onFrame: (progress) => {
          sleepLevelRef.current = from * (1 - progress);
          // A blend in flight reads the level on its own next frame.
          applyMasterVolume();
        },
        onComplete: () => {
          sleepRampRef.current = null;
          finishSleep();
        },
      });
    },
    [applyMasterVolume, finishSleep],
  );

  useEffect(() => {
    sleepTimer.setExpireHandler(() => startSleepFade(SLEEP_FADE_SECONDS));
    return () => sleepTimer.setExpireHandler(null);
  }, [startSleepFade]);

  // Turning the timer off mid-fade brings the volume straight back.
  useEffect(() => {
    if (sleep.mode === "off") cancelSleepFade();
  }, [cancelSleepFade, sleep.mode]);

  // "End of current song" fades over the song's own last seconds.
  useEffect(() => {
    if (sleep.mode !== "song" || !isPlaying) return;
    const timer = window.setInterval(() => {
      const audio = audioRefs.current[activeIndexRef.current];
      if (!audio || audio.paused || sleepRampRef.current) return;
      const total = audio.duration;
      if (!Number.isFinite(total) || total <= 0) return;
      const remaining = total - audio.currentTime;
      if (remaining <= SLEEP_FADE_SECONDS) startSleepFade(Math.max(0.25, remaining - 0.15));
    }, 250);
    return () => window.clearInterval(timer);
  }, [isPlaying, sleep.mode, startSleepFade]);

  // A pause during the fade is the same as the fade finishing.
  useEffect(() => {
    if (!isPlaying && sleepRampRef.current) finishSleep();
  }, [finishSleep, isPlaying]);

  /** Starts a planned hand-over into the idle element, which already holds the next song. */
  const beginTransition = useCallback(
    (plan: TransitionPlan, element: number) => {
      const from = activeIndexRef.current;
      const out = audioRefs.current[from];
      const into = audioRefs.current[element];
      if (!out || !into) return;
      const transition = startTransition(plan, out, into, {
        mix: (node, level, bassDb, settle) => setLevel(node === audioRefs.current[0] ? 0 : 1, level, bassDb, settle),
        onHeard: () => commit(element),
        onDone: () => {
          if (transitionRef.current !== transition) return;
          transitionRef.current = null;
          releaseElement(from);
          setLevel(element, 1, 0);
          setStageRevision((revision) => revision + 1);
        },
        onFailed: () => {
          if (transitionRef.current === transition) cancelTransition();
        },
      });
      transitionRef.current = transition;
      if (import.meta.env.DEV) (window as unknown as { __ytmusicTransition?: Transition }).__ytmusicTransition = transition;
    },
    [cancelTransition, commit, releaseElement, setLevel],
  );

  const handleSeek = useCallback((time: number) => {
    const now = Date.now();
    if (now - lastSeekTime.current < 100) return;
    lastSeekTime.current = now;

    // Seeking the new song while the old one is still fading out would leave
    // the blend running over a jump, so the tail goes now.
    cancelTransition();
    const audio = audioRefs.current[activeIndexRef.current];
    if (audio) audio.currentTime = time;
    playhead.set(time);
    scheduleSessionSave();
  }, [cancelTransition]);

  // The lyrics panel seeks through playhead, which routes back here.
  useEffect(() => {
    playhead.setSeeker(handleSeek);
  }, [handleSeek]);

  const restart = useCallback(() => {
    const audio = audioRefs.current[activeIndexRef.current];
    if (audio) audio.currentTime = 0;
    setElapsedTime(0);
    playhead.reset();
  }, []);

  const handlePrevious = useCallback(() => {
    if (elapsedRef.current > RESTART_THRESHOLD_SECONDS) {
      restart();
      return;
    }
    playPrevious();
  }, [playPrevious, restart]);

  const handleNext = useCallback(() => {
    playNext();
  }, [playNext]);

  const playingVideoId = currentSong?.videoId ?? null;

  const handlePlay = useCallback(() => {
    sleepStoppedRef.current = null;
    playingRef.current = true;
    setIsPlaying(true);
    const audio = audioRefs.current[activeIndexRef.current];
    const pending = pendingLoadRef.current;
    // A stream already on its way starts on its own when it lands. Asking
    // again here threw it away and began a second read, so the first song
    // of a session played only after the user pressed play twice.
    if (audio && !audio.getAttribute("src") && playingVideoId && pending?.videoId !== playingVideoId) {
      loadStream(playingVideoId, true);
    }
  }, [playingVideoId, loadStream]);

  const handlePause = useCallback(() => {
    playingRef.current = false;
    setIsPlaying(false);
  }, []);

  const toggleLoop = useCallback(() => {
    setLoop((on) => !on);
  }, []);

  // The popout sends play, seek and next through these, so it drives this
  // window's audio instead of starting a second player of its own.
  useEffect(() => {
    playback.setTransport({
      play: handlePlay,
      pause: handlePause,
      seek: handleSeek,
      next: handleNext,
      previous: handlePrevious,
      toggleLoop,
    });
    return () => playback.setTransport(null);
  }, [handleNext, handlePause, handlePlay, handlePrevious, handleSeek, toggleLoop]);

  useEffect(() => {
    playback.publish({ playing: isPlaying });
  }, [isPlaying]);

  useEffect(() => {
    playback.publish({ duration });
  }, [duration]);

  useEffect(() => {
    playback.publish({ loop });
  }, [loop]);

  const recordHistory = useCallback((song: Track) => {
    if (!song.videoId || song.videoType !== "MUSIC_VIDEO_TYPE_ATV") return;
    if (historyVideoIdRef.current === song.videoId) return;
    historyVideoIdRef.current = song.videoId;
    void PyBridge.addSongToHistory(song.videoId).then((result) => {
      if (!result.success && historyVideoIdRef.current === song.videoId) {
        historyVideoIdRef.current = null;
      }
    });
  }, []);

  const handleEnded = useCallback(() => {
    // The sleep timer can pause the song in the same instant it reaches its
    // end; the element still reports the end, and that must not start the next.
    if (sleepStoppedRef.current && sleepStoppedRef.current === songVideoIdRef.current) return;
    // "End of current song" stops here instead of moving on.
    if (sleepModeRef.current === "song") {
      finishSleep();
      return;
    }
    if (loop) {
      restart();
      playingRef.current = true;
      setIsPlaying(true);
      const audio = audioRefs.current[activeIndexRef.current];
      if (audio) playAudio(audio);
      return;
    }
    // A hand-over that has made the next song audible has already moved the
    // player on; this ending is the old song's, and nothing is owed to it.
    if (handingOverRef.current) return;
    // One that had not got that far (the song turned out shorter than planned)
    // is dropped, and the swap below takes its place.
    cancelTransition();
    // A preloaded next track swaps in on the same tick this one ends, so what
    // is left between songs is the player's start latency, not a network round
    // trip. Without one, the next stream is resolved as it always was.
    const element = stagedElement();
    const nextId = nextVideoIdRef.current;
    if (element !== null && nextId) {
      handingOverRef.current = true;
      stagedRef.current = { videoId: nextId, element };
    }
    void playNext().then((advanced) => {
      if (!advanced) {
        stagedRef.current = null;
        handingOverRef.current = false;
        playingRef.current = false;
        setIsPlaying(false);
      }
    });
  }, [cancelTransition, finishSleep, loop, playAudio, playNext, restart, stagedElement]);

  // A song change either lands in the idle element that is already buffering it
  // or loads into the active one. Either way the song before it stops here.
  useEffect(() => {
    const song = currentSong;
    if (!song?.videoId) return;
    const staged = stagedRef.current;
    stagedRef.current = null;
    handingOverRef.current = false;
    setDuration(Number(song.durationSeconds));
    failedRef.current = null;
    sleepStoppedRef.current = null;

    // A restored session loads its song paused where it was left; the first
    // play press carries on from there.
    const resume = takePendingResume(song.videoId);
    if (resume) {
      playingRef.current = false;
      setIsPlaying(false);
      setElapsedTime(resume.position);
      playhead.set(resume.position);
      cancelTransition();
      activate(activeIndexRef.current);
      loadStream(song.videoId, false, resume.position);
      return;
    }

    setElapsedTime(0);
    playhead.reset();
    playingRef.current = true;
    setIsPlaying(true);

    if (staged && staged.videoId === song.videoId && staged.element !== activeIndexRef.current) {
      const from = activeIndexRef.current;
      const into = audioRefs.current[staged.element];
      if (into) {
        // A load still in flight belongs to the element being retired.
        requestRef.current += 1;
        ignorePauseRef.current = false;
        activate(staged.element);
        if (transitionRef.current?.into !== into) {
          // No blend: the old song has ended, and this one starts in its place.
          cancelTransition();
          releaseElement(from);
          setLevel(staged.element, 1, 0, 0);
          playAudio(into);
        }
        // A hand-over starts the song before the player moves to it, so the
        // `playing` event that writes history has already gone by unheard.
        if (!into.paused && into.readyState >= 3) recordHistory(song);
        return;
      }
    }

    cancelTransition();
    activate(activeIndexRef.current);
    loadStream(song.videoId);
  }, [
    activate,
    cancelTransition,
    currentSong?.videoId,
    loadStream,
    playAudio,
    recordHistory,
    releaseElement,
    setLevel,
  ]);

  // The end of the song is watched for here, and the hand-over that fits the
  // two songs is armed a little ahead of its first move. The song ending under
  // a blend would otherwise be noticed twice, by this timer and by the
  // element, so only the timer starts one.
  useEffect(() => {
    if (!isPlaying) return;
    const timer = window.setInterval(() => {
      if (!playingRef.current || handingOverRef.current || transitionRef.current) return;
      if (crossfadeSeconds <= 0 || loop || sleepModeRef.current === "song") return;
      const audio = audioRefs.current[activeIndexRef.current];
      if (!audio || audio.paused) return;
      const total = audio.duration;
      if (!Number.isFinite(total) || total <= 0) return;
      // A blend starts only into a song that is already buffered: a fade that
      // opens a hole is worse than no fade.
      const element = stagedElement();
      if (element === null) return;
      const outgoing = { duration: total, analysis: automix ? (analysisFor(songVideoIdRef.current) ?? null) : null };
      const incoming = automix ? (analysisFor(nextVideoIdRef.current) ?? null) : null;
      const position = audio.currentTime;
      let plan = planTransition(outgoing, incoming, crossfadeSeconds, automix);
      // A seek past the start of a beat-matched plan leaves the plain blend to fall back on.
      // A cut thins the old song out before the new one starts, so a plan's
      // first move is whichever of the two comes first, and it is missed only
      // once both have gone by.
      const missed = (candidate: TransitionPlan) =>
        position > Math.max(candidate.from, candidate.launchAt) + MISSED_START_SECONDS;
      if (plan.kind !== "crossfade" && missed(plan)) plan = planCrossfade(outgoing, incoming, crossfadeSeconds);
      if (position < Math.min(plan.from, plan.launchAt) - ARM_LEAD_SECONDS) return;
      if (missed(plan)) {
        if (plan.to - position < MIN_CROSSFADE_SECONDS) return;
        plan = planRemaining(position, plan);
      }
      beginTransition(plan, element);
    }, CROSSFADE_POLL_MS);
    return () => window.clearInterval(timer);
  }, [automix, beginTransition, crossfadeSeconds, isPlaying, loop, stagedElement]);

  // Measure the playing song and the one after it, off the playback path: a
  // measured song costs one small cache call, a new one is downloaded and
  // decoded once, ever.
  useEffect(() => {
    if (!automix || crossfadeSeconds <= 0) return;
    void requestAnalysis(currentSong?.videoId);
    void requestAnalysis(nextVideoIdRef.current);
  }, [automix, crossfadeSeconds, currentQueueIndex, currentSong?.videoId, queue]);

  // Buffer the next track while this one plays. A blend in flight has both
  // elements in use, so staging waits for the revision bump that ends it.
  useEffect(() => {
    if (transitionRef.current) return;
    const nextId = nextVideoIdRef.current;
    if (!nextId || nextId === currentSong?.videoId) return;
    // A song whose preload failed is not staged again, but its stream can
    // still be resolved ahead, so the ordinary load later returns at once.
    if (unwarmableRef.current.has(nextId)) {
      void PyBridge.prefetchAudioStream(nextId);
      return;
    }
    const index = 1 - activeIndexRef.current;
    const spare = audioRefs.current[index];
    if (!spare || spare.dataset.videoId === nextId) return;
    let cancelled = false;
    void PyBridge.getAudioStream(nextId).then((result) => {
      const url = result.success ? result.data?.url : "";
      if (cancelled || !url) return;
      // The queue can move on while the URL is being resolved.
      if (nextVideoIdRef.current !== nextId) return;
      const node = audioRefs.current[index];
      if (!node || node.dataset.videoId === nextId) return;
      loudnessRef.current[index] = result.success ? (result.data.loudnessDb ?? null) : null;
      node.dataset.videoId = nextId;
      node.src = url;
      node.load();
    });
    return () => {
      cancelled = true;
    };
  }, [currentQueueIndex, currentSong?.videoId, queue, stageRevision]);

  useEffect(() => {
    setActiveAudio(audioRefs.current[activeIndexRef.current]);
    return () => {
      setActiveAudio(null);
      transitionRef.current?.cancel();
    };
  }, []);

  useEffect(() => {
    applyMasterVolume();
  }, [applyMasterVolume, gain, normalizeVolume]);

  useEffect(() => {
    if (volume > 0) lastAudibleRef.current = volume;
  }, [volume]);

  useEffect(() => {
    const audio = audioRefs.current[activeIndexRef.current];
    if (!audio?.getAttribute("src")) return;
    if (isPlaying) playAudio(audio);
    else audio.pause();
    scheduleSessionSave();
  }, [isPlaying, playAudio]);

  // Volume is saved by Python: the packaged page's localhost port changes per launch, so localStorage would not stick.
  const volumeLoadedRef = useRef(false);
  useEffect(() => {
    let cancelled = false;
    void PyBridge.getVolume().then((result) => {
      if (cancelled) return;
      if (result.success && typeof result.data === "number") setVolume(result.data);
      volumeLoadedRef.current = true;
    });
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    if (!volumeLoadedRef.current) return;
    const timer = window.setTimeout(() => void PyBridge.setVolume(volume), VOLUME_SAVE_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [volume]);

  useEffect(() => {
    const artist = currentSong?.artists.map((item) => item.name).join(", ") ?? "";
    const artwork = currentSong?.thumbnails?.[0]?.url ?? "";
    void PyBridge.updateMediaControls(
      currentSong?.title ?? "",
      artist,
      Boolean(currentSong) && isPlaying,
      hasNext,
      artwork
    );
  }, [currentSong, isPlaying, hasNext]);

  const presenceRef = useRef({
    songId: "",
    title: "",
    artist: "",
    album: "",
    artwork: "",
    playing: false,
    elapsed: 0,
    duration: 0,
    sentAt: 0,
  });

  // Discord draws its own progress bar from the timestamp. Resend when the song,
  // play state, or position jumps. Ordinary playback ticks stay on this page.
  useEffect(() => {
    const songId = currentSong?.videoId ?? "";
    const title = currentSong?.title ?? "";
    const artist = currentSong?.artists.map((item) => item.name).filter(Boolean).join(", ") ?? "";
    const album = currentSong?.album?.name ?? "";
    const artwork = largestThumbnail(currentSong?.thumbnails);
    const listed = Number(currentSong?.durationSeconds) || 0;
    const prev = presenceRef.current;
    const songChanged = prev.songId !== songId;
    const playing = songId ? (songChanged ? true : isPlaying) : false;
    const elapsed = songChanged ? 0 : elapsedTime;
    const length = songChanged || duration <= 0 ? listed : duration;
    const now = Date.now();
    const expected = prev.elapsed + (prev.playing ? (now - prev.sentAt) / 1000 : 0);
    const detailsChanged =
      prev.title !== title || prev.artist !== artist || prev.album !== album || prev.artwork !== artwork;
    const playChanged = prev.playing !== playing;
    const seeked = !songChanged && songId !== "" && Math.abs(elapsed - expected) > PRESENCE_SEEK_SECONDS;
    const durationChanged = !songChanged && songId !== "" && Math.abs(length - prev.duration) > 1;
    if (!songChanged && !detailsChanged && !playChanged && !seeked && !durationChanged) return;

    presenceRef.current = { songId, title, artist, album, artwork, playing, elapsed, duration: length, sentAt: now };
    void PyBridge.updateDiscordPresence(title, artist, album, playing, elapsed, length, artwork, songId);
  }, [currentSong, isPlaying, elapsedTime, duration]);

  useEffect(() => {
    const stops = [
      onPythonEvent("play", () => {
        playingRef.current = true;
        setIsPlaying(true);
      }),
      onPythonEvent("pause", () => {
        playingRef.current = false;
        setIsPlaying(false);
      }),
      onPythonEvent("next", () => handleNext()),
      onPythonEvent("previous", () => handlePrevious()),
    ];
    return () => {
      for (const stop of stops) stop();
    };
  }, [handleNext, handlePrevious]);

  // The position moves on its own while a song plays, so it is saved now and
  // then too; a window closed from the tray may never see beforeunload.
  useEffect(() => {
    if (!isPlaying) return;
    const timer = window.setInterval(saveSessionNow, 15_000);
    return () => window.clearInterval(timer);
  }, [isPlaying]);

  useKeyboardShortcuts({
    enabled: Boolean(currentSong),
    togglePlay: () => (playingRef.current ? handlePause() : handlePlay()),
    seekBy: (delta) => {
      const audio = audioRefs.current[activeIndexRef.current];
      if (!audio) return;
      const end = Number.isFinite(audio.duration) ? audio.duration : Infinity;
      handleSeek(Math.min(Math.max(0, audio.currentTime + delta * SEEK_STEP_SECONDS), Math.max(0, end - 0.5)));
    },
    next: handleNext,
    previous: handlePrevious,
    volumeBy: (delta) => setVolume((level) => Math.min(100, Math.max(0, level + delta * VOLUME_STEP))),
    toggleMute: () => setVolume((level) => (level === 0 ? lastAudibleRef.current || 50 : 0)),
    like: () => void rateSong("LIKE"),
    showShortcuts: () => setShortcutsOpen(true),
  });

  if (!currentSong) return shortcutsOpen ? <ShortcutSheet onClose={() => setShortcutsOpen(false)} /> : null;

  const audioEvents: AudioHTMLAttributes<HTMLAudioElement> = {
    onPlay: (event) => {
      if (!isCurrent(event.currentTarget)) return;
      playingRef.current = true;
      // The embed can resume the audio on its own, so follow it instead of
      // trusting only the app's own play button.
      setIsPlaying(true);
    },
    onPlaying: (event) => {
      // The play event fires before any byte has loaded, so a failed stream
      // would still be written to the account's history. Playing means
      // audio is actually flowing.
      if (!isCurrent(event.currentTarget)) return;
      if (currentSong) recordHistory(currentSong);
    },
    onPause: (event) => {
      if (!isCurrent(event.currentTarget)) return;
      if (ignorePauseRef.current) return;
      const audio = event.currentTarget;
      const length = audio.duration;
      const time = audio.currentTime;
      if (loop && length > 0 && time >= length - 0.25) return;
      // Pausing mid-blend takes the old song with it; resuming plays the new
      // one alone rather than reviving a half-faded tail.
      cancelTransition();
      playingRef.current = false;
      setIsPlaying(false);
    },
    onTimeUpdate: (event) => {
      if (!isCurrent(event.currentTarget)) return;
      const time = event.currentTarget.currentTime;
      setElapsedTime(time);
      playhead.set(time);
      playback.publish({ position: time });
    },
    onDurationChange: (event) => {
      if (!isCurrent(event.currentTarget)) return;
      setDuration(event.currentTarget.duration);
    },
    onEnded: (event) => {
      if (!isCurrent(event.currentTarget)) return;
      handleEnded();
    },
    onError: (event) => {
      const node = event.currentTarget;
      if (!isCurrent(node)) {
        // A tail is on its way out anyway. A preload that cannot be fetched is
        // dropped for this session, so that song is loaded the ordinary way
        // when it comes up instead of being fetched in a loop.
        if (transitionRef.current?.out === node) return;
        // The next song failing under a hand-over leaves the old one to play out.
        if (transitionRef.current?.into === node) cancelTransition();
        const failedId = node.dataset.videoId;
        if (failedId) unwarmableRef.current.add(failedId);
        node.dataset.videoId = "";
        setStageRevision((revision) => revision + 1);
        return;
      }
      const videoId = currentSong.videoId;
      if (!node.getAttribute("src") || !videoId) return;
      const retried = failedRef.current === videoId;
      void PyBridge.reportPlaybackError(videoId, node.error?.code ?? 0, node.error?.message ?? "", retried);
      if (retried) {
        setIsPlaying(false);
        showToast("Playback failed", "error");
        return;
      }
      failedRef.current = videoId;
      loadStream(videoId, true, node.currentTime);
    },
  };

  return (
    <>
      <div data-player-bar className="relative bg-primary px-2 pt-2.5 pb-2">
        <PlayerProgress currentTime={elapsedTime} duration={duration} onSeek={handleSeek} />
        <PlayerControls
          currentSong={currentSong}
          volume={volume}
          setVolume={setVolume}
          onPlay={handlePlay}
          onPause={handlePause}
          onNext={handleNext}
          onPrevious={handlePrevious}
          isPlaying={isPlaying}
          elapsed={elapsedTime}
          duration={duration}
          canNext={hasNext}
          canPrevious={hasPrevious || elapsedTime > RESTART_THRESHOLD_SECONDS}
          queueOpen={queueOpen}
          onToggleQueue={toggleQueue}
          hasVideo={Boolean(currentVideoId)}
          videoOpen={videoOpen}
          onToggleVideo={toggleVideo}
          popoutOpen={popout.open}
          onTogglePopout={() => void (popout.open ? closePopout() : openPopout())}
          shuffle={shuffle}
          onToggleShuffle={toggleShuffle}
          loop={loop}
          onToggleLoop={toggleLoop}
          ratingPending={ratingPending}
          onRate={rateSong}
        />
      </div>
      {shortcutsOpen && <ShortcutSheet onClose={() => setShortcutsOpen(false)} />}
      <audio
        ref={bindAudio(0)}
        crossOrigin="anonymous"
        preload="auto"
        {...audioEvents}
      />
      <audio
        ref={bindAudio(1)}
        crossOrigin="anonymous"
        preload="auto"
        {...audioEvents}
      />
    </>
  );
};
