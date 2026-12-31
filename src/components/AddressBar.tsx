import { forwardRef, useEffect, useRef, useState } from "react";
import {
  goBack,
  goForward,
  navigate,
  reloadTab,
  tabsStore,
} from "../lib/browser";
import { toggleSidebar } from "../lib/sidebar";
import {
  bookmarkStore,
  refreshBookmarkState,
  toggleActiveBookmark,
} from "../lib/bookmarks";
import { useStore } from "../lib/store";

function NavButton(props: {
  label: string;
  title: string;
  onClick: () => void;
}) {
  return (
    <button
      onClick={props.onClick}
      title={props.title}
      className="flex size-7 shrink-0 items-center justify-center rounded-md text-text-dim hover:bg-surface-2 hover:text-text"
    >
      {props.label}
    </button>
  );
}

const AddressBar = forwardRef<HTMLInputElement>(function AddressBar(_, ref) {
  const { tabs, active } = useStore(tabsStore);
  const activeTab = tabs.find((t) => t.id === active) ?? null;
  const { bookmarked } = useStore(bookmarkStore);
  const [draft, setDraft] = useState<string | null>(null);
  const innerRef = useRef<HTMLInputElement | null>(null);

  // Show live URL unless the user is editing.
  const shown =
    draft ?? (activeTab && activeTab.url !== "about:blank" ? activeTab.url : "");

  useEffect(() => setDraft(null), [active]);
  // Re-check the star whenever the active tab or its URL changes.
  useEffect(() => {
    void refreshBookmarkState();
  }, [active, activeTab?.url]);

  const commit = () => {
    if (activeTab && draft && draft.trim()) {
      void navigate(activeTab.id, draft);
    }
    setDraft(null);
    innerRef.current?.blur();
  };

  return (
    <div className="flex h-11 items-center gap-1.5 border-b border-border bg-bg px-2">
      <NavButton
        label="←"
        title="Back"
        onClick={() => activeTab && void goBack(activeTab.id)}
      />
      <NavButton
        label="→"
        title="Forward"
        onClick={() => activeTab && void goForward(activeTab.id)}
      />
      <NavButton
        label={activeTab?.loading ? "…" : "⟳"}
        title="Reload (F5)"
        onClick={() => activeTab && void reloadTab(activeTab.id)}
      />
      <input
        ref={(el) => {
          innerRef.current = el;
          if (typeof ref === "function") ref(el);
          else if (ref) ref.current = el;
        }}
        value={shown}
        spellCheck={false}
        placeholder="Search or enter address (Ctrl+L)"
        onChange={(e) => setDraft(e.target.value)}
        onFocus={(e) => e.target.select()}
        onBlur={() => setDraft(null)}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit();
          if (e.key === "Escape") {
            setDraft(null);
            innerRef.current?.blur();
          }
        }}
        className="h-8 min-w-0 flex-1 select-text rounded-md border border-border bg-surface px-3 text-sm text-text outline-none placeholder:text-text-dim focus:border-accent"
      />
      <button
        onClick={() => void toggleActiveBookmark()}
        disabled={!activeTab || activeTab.url === "about:blank"}
        title={bookmarked ? "Remove bookmark" : "Bookmark this page"}
        aria-label="Bookmark this page"
        className={`flex size-7 shrink-0 items-center justify-center rounded-md hover:bg-surface-2 disabled:opacity-30 ${
          bookmarked ? "text-accent" : "text-text-dim hover:text-text"
        }`}
      >
        <svg
          viewBox="0 0 24 24"
          fill={bookmarked ? "currentColor" : "none"}
          stroke="currentColor"
          strokeWidth="2"
          strokeLinecap="round"
          strokeLinejoin="round"
          className="size-4"
        >
          <path d="M12 17.3l-6.2 3.7 1.6-7L2 9.2l7.1-.6L12 2l2.9 6.6 7.1.6-5.4 4.8 1.6 7z" />
        </svg>
      </button>
      <button
        onClick={() => toggleSidebar()}
        title="Assistant (Ctrl+/)"
        aria-label="Toggle AI assistant"
        className="flex size-7 shrink-0 items-center justify-center rounded-md text-accent hover:bg-surface-2"
      >
        <svg
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="2"
          strokeLinecap="round"
          strokeLinejoin="round"
          className="size-4"
        >
          <path d="M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8v.5z" />
        </svg>
      </button>
    </div>
  );
});

export default AddressBar;
