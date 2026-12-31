import { useEffect, useRef } from "react";
import "./App.css";
import AddressBar from "./components/AddressBar";
import AuditViewer from "./components/AuditViewer";
import CommandPalette from "./components/CommandPalette";
import Library from "./components/Library";
import Onboarding from "./components/Onboarding";
import ReaderView from "./components/ReaderView";
import ResearchPanel from "./components/ResearchPanel";
import SettingsPanel from "./components/SettingsPanel";
import Sidebar from "./components/Sidebar";
import TabStrip from "./components/TabStrip";
import { toggleAuditViewer } from "./lib/auditViewer";
import { initFirewall } from "./lib/firewall";
import { closePalette, paletteStore, togglePalette } from "./lib/palette";
import { maybeStartTour } from "./lib/onboarding";
import { openLibrary } from "./lib/library";
import { initQuickActions } from "./lib/quickAction";
import { toggleSidebar } from "./lib/sidebar";
import {
  activateTab,
  closeTab,
  createTab,
  initBrowser,
  onShortcut,
  reloadTab,
  tabsStore,
  type ShortcutAction,
} from "./lib/browser";

export default function App() {
  const barRef = useRef<HTMLDivElement>(null);
  const addressRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (barRef.current) void initBrowser(barRef.current);
    void initQuickActions();
    void initFirewall();
    // First launch after install shows the welcome tour (once).
    maybeStartTour();

    const dispatch = (action: ShortcutAction) => {
      const { tabs, active } = tabsStore.get();
      const idx = tabs.findIndex((t) => t.id === active);
      switch (action) {
        case "new-tab":
          void createTab().then(() => addressRef.current?.focus());
          break;
        case "close-tab":
          if (active) void closeTab(active);
          break;
        case "next-tab":
        case "prev-tab": {
          if (tabs.length < 2) break;
          const step = action === "next-tab" ? 1 : -1;
          const next = tabs[(idx + step + tabs.length) % tabs.length];
          void activateTab(next.id);
          break;
        }
        case "reload":
          if (active) void reloadTab(active);
          break;
        case "address":
          closePalette();
          addressRef.current?.focus();
          break;
        case "palette":
          togglePalette();
          break;
        case "sidebar":
          toggleSidebar();
          break;
        case "audit":
          toggleAuditViewer();
          break;
        case "library":
          openLibrary("history");
          break;
      }
    };

    onShortcut(dispatch);

    const onKeyDown = (e: KeyboardEvent) => {
      const key = e.key.toLowerCase();
      // Escape always closes the palette, regardless of focused element.
      if (key === "escape" && paletteStore.get().open) {
        e.preventDefault();
        closePalette();
        return;
      }
      let action: ShortcutAction | null = null;
      if (e.ctrlKey && key === "t" && !e.shiftKey) action = "new-tab";
      else if (e.ctrlKey && key === "w" && !e.shiftKey) action = "close-tab";
      else if (e.ctrlKey && key === "tab")
        action = e.shiftKey ? "prev-tab" : "next-tab";
      else if (e.ctrlKey && key === "k" && !e.shiftKey) action = "palette";
      else if (e.ctrlKey && key === "l" && !e.shiftKey) action = "address";
      else if (e.ctrlKey && key === "/") action = "sidebar";
      else if (e.ctrlKey && e.shiftKey && key === "a") action = "audit";
      else if (e.ctrlKey && key === "h" && !e.shiftKey) action = "library";
      else if (key === "f5" || (e.ctrlKey && key === "r")) action = "reload";
      if (action) {
        e.preventDefault();
        dispatch(action);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  return (
    /* The chrome webview is sized to exactly this bar; tab webviews render
       below it as separate native views (no overlap — see tabs::layout_all). */
    <div ref={barRef}>
      <TabStrip />
      <AddressBar ref={addressRef} />
      <CommandPalette />
      <SettingsPanel />
      <AuditViewer />
      <ReaderView />
      <Sidebar />
      <Library />
      <ResearchPanel />
      <Onboarding />
    </div>
  );
}
