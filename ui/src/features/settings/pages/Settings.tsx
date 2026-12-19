import { useEffect, useRef, useState } from "react";
import { PageHeading } from "@/components/ui/PageHeading";
import { Switch } from "@/components/ui/Switch";
import { PyBridge } from "@/lib/api";
import { saveAutomix, useAutomix } from "@/lib/automix";
import { saveCrossfadeSeconds, useCrossfadeSeconds } from "@/lib/crossfade";
import { saveHorizontalNav, useHorizontalNav } from "@/lib/horizontalNav";
import { Dot } from "@/components/ui/Dot";
import { setSetting, useSettings } from "@/lib/settings";
import { ShortcutSheet } from "@/features/player/components/ShortcutSheet";
import type { DiscordPresenceStatus, UpdateStatus } from "@/lib/api/types";
import { useUpdateStatus } from "@/lib/updateStatus";
import { useSession } from "@/lib/session";
import { SettingsAction, SettingsChoice, SettingsRow, SettingsSection } from "../components/SettingsSection";
import { AccentPicker } from "../components/AccentPicker";
import { EqualizerSection } from "../components/EqualizerSection";
import { ChangelogDialog } from "../components/ChangelogDialog";

/** The lengths offered in Settings, in seconds. Zero leaves each song to end on its own. */
const CROSSFADE_CHOICES = [0, 3, 6, 9, 12].map((seconds) => ({ value: seconds, label: seconds === 0 ? "Off" : `${seconds}s` }));

const QUALITY_CHOICES = [
  { value: "high" as const, label: "High" },
  { value: "saver" as const, label: "Data saver" },
];

const notifyAuthChanged = () => {
  window.dispatchEvent(new Event("ytmusic-auth-changed"));
};

const updateDetail = (update: UpdateStatus | null, error: string | null, stage: "idle" | "installing" | "restarting") => {
  if (stage === "restarting") return "Restarting with the new version. The window reopens on its own.";
  if (stage === "installing") return "Downloading and checking the new build...";
  if (update?.error) return "Could not check for updates.";
  if (!update) return error ? "Could not check for updates." : "Checking for updates...";
  if (!update.available) return "Up to date.";
  if (!update.frozen) return `${update.latest} is available. Updates install in the packaged YTMusic.exe.`;
  return `${update.latest} is available. The window closes and reopens to finish.`;
};

const applyStatus = (
  status: DiscordPresenceStatus,
  setEnabled: (value: boolean) => void,
  setConnected: (value: boolean) => void,
  setPresenceState: (value: DiscordPresenceStatus["state"]) => void,
  setMessage: (value: string) => void
) => {
  setEnabled(status.enabled);
  setConnected(status.connected);
  setPresenceState(status.state);
  setMessage(status.message);
};

export const Settings = () => {
  const [signInStatus, setSignInStatus] = useState<"idle" | "working" | "error">("idle");
  const [signInError, setSignInError] = useState<string | null>(null);
  const session = useSession();
  const signedIn = session?.signedIn ?? null;
  const expired = session?.expired ?? false;
  const [discordReady, setDiscordReady] = useState(false);
  const [discordWorking, setDiscordWorking] = useState(false);
  const [discordEnabled, setDiscordEnabled] = useState(false);
  const [discordConnected, setDiscordConnected] = useState(false);
  const [discordState, setDiscordState] = useState<DiscordPresenceStatus["state"]>("off");
  const [discordMessage, setDiscordMessage] = useState("");
  const holdLocalStatus = useRef(false);
  // Shared with the sidebar badge, so both read the same one check.
  const { status: update, error: updateError } = useUpdateStatus();
  const [updateStage, setUpdateStage] = useState<"idle" | "installing" | "restarting">("idle");
  const [installError, setInstallError] = useState<string | null>(null);
  const [changelogOpen, setChangelogOpen] = useState(false);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const settings = useSettings();

  const installUpdate = async () => {
    setInstallError(null);
    setUpdateStage("installing");
    const result = await PyBridge.installUpdate();
    if (!result.success) {
      setUpdateStage("idle");
      setInstallError(result.error.message);
      return;
    }
    setUpdateStage("restarting");
  };

  useEffect(() => {
    let cancelled = false;

    const load = async () => {
      const result = await PyBridge.getDiscordPresence();
      if (cancelled || !result.success || holdLocalStatus.current) return;
      applyStatus(result.data, setDiscordEnabled, setDiscordConnected, setDiscordState, setDiscordMessage);
      setDiscordReady(true);
    };

    void load();
    const waiting = discordEnabled && !discordConnected && (discordState === "connecting" || discordState === "waiting");
    if (!waiting) {
      return () => {
        cancelled = true;
      };
    }
    const timer = window.setInterval(() => {
      void load();
    }, 2000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [discordEnabled, discordConnected, discordState]);

  const saveDiscord = async (enabled: boolean) => {
    holdLocalStatus.current = false;
    setDiscordWorking(true);
    const result = await PyBridge.setDiscordPresence(enabled);
    setDiscordWorking(false);
    if (!result.success) {
      holdLocalStatus.current = true;
      setDiscordState("error");
      setDiscordMessage(result.error.message);
      return;
    }
    applyStatus(result.data, setDiscordEnabled, setDiscordConnected, setDiscordState, setDiscordMessage);
  };

  const handleSignIn = async () => {
    setSignInStatus("working");
    setSignInError(null);

    const result = await PyBridge.signIn();

    if (result.success) {
      setSignInStatus("idle");
      notifyAuthChanged();
    } else {
      setSignInStatus("error");
      setSignInError(result.error.message);
    }
  };

  const handleSignOut = async () => {
    setSignInStatus("working");
    setSignInError(null);

    const result = await PyBridge.signOut();

    if (result.success) {
      setSignInStatus("idle");
      notifyAuthChanged();
    } else {
      setSignInStatus("error");
      setSignInError(result.error.message);
    }
  };

  const horizontalNav = useHorizontalNav();
  const [navWorking, setNavWorking] = useState(false);
  const crossfade = useCrossfadeSeconds();
  const [crossfadeWorking, setCrossfadeWorking] = useState(false);
  const automix = useAutomix();
  const [automixWorking, setAutomixWorking] = useState(false);

  const saveBeatMatching = async (enabled: boolean) => {
    setAutomixWorking(true);
    await saveAutomix(enabled);
    setAutomixWorking(false);
  };

  const saveNav = async (enabled: boolean) => {
    setNavWorking(true);
    await saveHorizontalNav(enabled);
    setNavWorking(false);
  };

  const signedInDescription = signedIn
    ? "Signed in to YouTube Music."
    : expired
      ? "YouTube Music no longer accepts the saved sign-in, so your library and playlists cannot load. Search still works. Sign in again to get them back."
      : "Opens YouTube Music to capture the signed-in API request. Log in there if asked; the window closes when the headers are read.";

  const saveCrossfade = async (seconds: number) => {
    setCrossfadeWorking(true);
    await saveCrossfadeSeconds(seconds);
    setCrossfadeWorking(false);
  };

  return (
    <div className="flex flex-1 flex-col overflow-hidden">
      <div className="scrollbar flex-1 overflow-y-auto p-4 sm:p-6">
        <div className="mx-auto w-full max-w-2xl">
          <PageHeading>Settings</PageHeading>
          <div className="space-y-8">
            <SettingsSection title="Account">
              <SettingsRow
                title="YouTube Music"
                description={signedInDescription}
                detail={signInStatus === "error" ? signInError : expired ? "Session expired." : null}
                detailTone="error"
                control={
                  <SettingsAction
                    onClick={() => void (signedIn ? handleSignOut() : handleSignIn())}
                    disabled={signInStatus === "working" || signedIn == null}
                  >
                    {signInStatus === "working"
                      ? "Working..."
                      : signedIn == null
                        ? "..."
                        : signedIn
                          ? "Sign out"
                          : "Sign in"}
                  </SettingsAction>
                }
              />
            </SettingsSection>

            <SettingsSection title="Appearance">
              <SettingsRow
                title="Accent colour"
                description="Colours the progress bar, switches and the playing song. Match cover art follows the song that is playing."
                below={<AccentPicker value={settings.accent} onChange={(accent) => void setSetting("accent", accent)} />}
              />
              <SettingsRow
                title="Compact lists"
                description="Shorter rows and smaller covers, so more songs fit on screen."
                control={
                  <Switch
                    checked={settings.compactLists}
                    onChange={(on) => void setSetting("compactLists", on)}
                    label="Compact lists"
                  />
                }
              />
              <SettingsRow
                title="Reduce motion"
                description="Turns off animations and transitions. Changes still show at once."
                control={
                  <Switch
                    checked={settings.reduceMotion}
                    onChange={(on) => void setSetting("reduceMotion", on)}
                    label="Reduce motion"
                  />
                }
              />
              <SettingsRow
                title="Horizontal navigation"
                description="Icon-only row at the top of the sidebar, so more playlists fit. Needs a window wide enough for the five icons."
                control={
                  <Switch
                    checked={horizontalNav}
                    onChange={(enabled) => void saveNav(enabled)}
                    disabled={navWorking}
                    label="Horizontal navigation"
                  />
                }
              />
            </SettingsSection>

            <SettingsSection title="Playback">
              <SettingsRow
                title="Audio quality"
                description="Data saver streams a smaller file. Worth it on a metered or slow connection."
                control={
                  <SettingsChoice
                    label="Audio quality"
                    value={settings.audioQuality}
                    options={QUALITY_CHOICES}
                    onChange={(quality) => void setSetting("audioQuality", quality)}
                  />
                }
              />
              <SettingsRow
                title="Normalize volume"
                description="Plays every song at about the same loudness, so a loud track does not jump out after a quiet one."
                control={
                  <Switch
                    checked={settings.normalizeVolume}
                    onChange={(on) => void setSetting("normalizeVolume", on)}
                    label="Normalize volume"
                  />
                }
              />
              <SettingsRow
                title="Resume where you left off"
                description="Opens with your last queue and song, paused at the same spot. Press play to carry on."
                control={
                  <Switch
                    checked={settings.resumeSession}
                    onChange={(on) => void setSetting("resumeSession", on)}
                    label="Resume where you left off"
                  />
                }
              />
              <SettingsRow
                title="Crossfade"
                description="Blends the end of one song into the start of the next. Off plays every song to its end, with the next one loaded early so the gap stays short."
                control={
                  <SettingsChoice
                    label="Crossfade length"
                    value={crossfade}
                    options={CROSSFADE_CHOICES}
                    disabled={crossfadeWorking}
                    onChange={(seconds) => void saveCrossfade(seconds)}
                  />
                }
              />
              <SettingsRow
                title="Beat matching"
                description="Keeps the two songs on one beat through the crossfade and hands the bass over on a bar line. Songs too far apart in tempo change over on a single bar, and songs with no steady beat keep the plain crossfade. Each song is downloaded once more, to be measured."
                detail={crossfade === 0 ? "Needs crossfade on." : null}
                control={
                  <Switch
                    checked={automix && crossfade > 0}
                    onChange={(enabled) => void saveBeatMatching(enabled)}
                    disabled={automixWorking || crossfade === 0}
                    label="Beat matching"
                  />
                }
              />
              <EqualizerSection />
              <SettingsRow
                title="Keyboard shortcuts"
                description="Space, the arrow keys and a few letters control playback. Press ? anywhere to see them."
                control={<SettingsAction onClick={() => setShortcutsOpen(true)}>Show</SettingsAction>}
              />
            </SettingsSection>

            <SettingsSection title="Integrations">
              <SettingsRow
                title="Close to tray"
                description="Closing the window keeps the music playing from the system tray. Quit from the tray icon."
                control={
                  <Switch
                    checked={settings.closeToTray}
                    onChange={(on) => void setSetting("closeToTray", on)}
                    label="Close to tray"
                  />
                }
              />
              <SettingsRow
                title="Song notifications"
                description="A small Windows notification with the title and artist when a new song starts."
                control={
                  <Switch
                    checked={settings.songNotifications}
                    onChange={(on) => void setSetting("songNotifications", on)}
                    label="Song notifications"
                  />
                }
              />
              <SettingsRow
                title="Discord"
                description="Shows the current song on your Discord profile. The Discord desktop app has to be open."
                control={
                  <Switch
                    checked={discordEnabled}
                    onChange={(enabled) => void saveDiscord(enabled)}
                    disabled={!discordReady || discordWorking}
                    label="Discord rich presence"
                  />
                }
                detail={discordMessage}
                detailTone={discordState === "error" ? "error" : "quiet"}
              />
            </SettingsSection>

            <SettingsSection title="About" badge={update?.available ? <Dot /> : undefined}>
              <SettingsRow
                title="Version"
                description={updateDetail(update, updateError, updateStage)}
                detail={installError ?? updateError}
                detailTone="error"
                control={
                  <div className="flex items-center gap-2">
                    <span className="text-sm tabular-nums text-primary-dark">{update?.current ?? "..."}</span>
                    <SettingsAction onClick={() => setChangelogOpen(true)}>What&apos;s new</SettingsAction>
                    {update?.available && update.frozen && (
                      <SettingsAction primary onClick={() => void installUpdate()} disabled={updateStage !== "idle"}>
                        {updateStage === "installing"
                          ? "Downloading..."
                          : updateStage === "restarting"
                            ? "Restarting..."
                            : "Update"}
                      </SettingsAction>
                    )}
                  </div>
                }
              />
            </SettingsSection>
          </div>
        </div>
      </div>
      {shortcutsOpen && <ShortcutSheet onClose={() => setShortcutsOpen(false)} />}
      {changelogOpen && (
        <ChangelogDialog current={update?.current ?? ""} onClose={() => setChangelogOpen(false)} />
      )}
    </div>
  );
};

