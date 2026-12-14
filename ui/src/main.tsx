import { useEffect } from "react";
import { createRoot } from "react-dom/client";
import { Route, Router, Switch } from "wouter";
import { useHashLocation } from "wouter/use-hash-location";
import { Home } from "./pages/Home";
import { Sidebar } from "./components/ui/Sidebar";
import { Library } from "./pages/Library";
import { History } from "./pages/History";
import { SessionNotice, Settings } from "./features/settings";
import "./styles/globals.css";
import { Playlist, PlaylistProvider } from "./features/playlist";
import { Album } from "./features/album";
import { Artist } from "./features/artist";
import { Search } from "./features/search";
import { MoodCategory, MoodsGenres, Explore, Charts } from "./features/discovery";
import { AppearanceSync, NowPlayingView, Player, PlayerProvider, QueuePanel, VideoOverlay } from "./features/player";
import { PopoutApp, PopoutBridge } from "./features/popout";
import { ToastProvider } from "./components/ui/Toast";
import { installRendererLog } from "./dev/rendererLog";
import { installHoverPrefetch } from "./lib/prefetch";

const App = () => {
  useEffect(() => {
    const blockBrowserMenu = (event: MouseEvent) => {
      event.preventDefault();
    };
    document.addEventListener("contextmenu", blockBrowserMenu, true);
    return () => document.removeEventListener("contextmenu", blockBrowserMenu, true);
  }, []);

  return (
    <Router hook={useHashLocation}>
      <ToastProvider>
        <PlayerProvider>
          <PlaylistProvider>
            <div className="flex flex-col h-screen overflow-hidden">
              <div className="flex flex-1 overflow-hidden">
                <div className="relative flex flex-1 overflow-hidden">
                  <Sidebar />
                  <div className="flex flex-col flex-1 overflow-hidden rounded-xl bg-primary m-1.5 ml-0">
                    <Switch>
                      <Route path="/" component={Home} />
                      <Route path="/explore" component={Explore} />
                      <Route path="/library" component={Library} />
                      <Route path="/history" component={History} />
                      <Route path="/settings" component={Settings} />
                      <Route path="/playlist/:id" component={Playlist} />
                      <Route path="/album/:id" component={Album} />
                      <Route path="/artist/:id" component={Artist} />
                      <Route path="/search" component={Search} />
                      <Route path="/moods" component={MoodsGenres} />
                      <Route path="/moods/:params" component={MoodCategory} />
                      <Route path="/charts" component={Charts} />
                      <Route path="/charts/:country" component={Charts} />
                    </Switch>
                  </div>
                  <NowPlayingView />
                  <VideoOverlay />
                </div>
                <QueuePanel />
              </div>
              <Player />
              <PopoutBridge />
              <AppearanceSync />
              <SessionNotice />
            </div>
          </PlaylistProvider>
        </PlayerProvider>
      </ToastProvider>
    </Router>
  );
};

// Reuse the root if this module runs again (HMR): calling createRoot twice on
// the same container is an error, re-rendering the existing root is not.
type RootContainer = HTMLElement & { __ytmusicRoot?: ReturnType<typeof createRoot> };
const container = document.getElementById("root") as RootContainer;
const root = container.__ytmusicRoot ?? createRoot(container);
container.__ytmusicRoot = root;

if (import.meta.env.DEV) installRendererLog();
// A browser tab has no backend; `?mock` gives it a fake one to look at the UI.
// The DEV guard is static, so a build drops the module entirely.
if (import.meta.env.DEV && location.search.includes("mock")) {
  void import("./dev/mockBackend").then(({ installMockBackend }) => installMockBackend());
}

// The popout loads this same page with `?popout=1` and mounts only its own
// surface. It must not mount PlayerProvider or the player bar: this window owns
// no audio, so a second one would play the song twice.
const isPopoutWindow = new URLSearchParams(window.location.search).has("popout");

if (!isPopoutWindow) installHoverPrefetch();

root.render(isPopoutWindow ? <PopoutApp /> : <App />);
