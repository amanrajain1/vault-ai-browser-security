import { useEffect } from "react";
import { closeReader, readerStore } from "../lib/reader";
import { useStore } from "../lib/store";

/* Reader mode (brief §5.4 #20): distraction-free reading of the active page's
 * extracted text. Same overlay pattern as the settings/audit views. */
export default function ReaderView() {
  const { open, loading, title, url, text } = useStore(readerStore);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && readerStore.get().open) {
        e.preventDefault();
        closeReader();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  if (!open) return null;

  return (
    <div className="fixed inset-0 z-40 overflow-y-auto bg-bg">
      <div className="sticky top-0 flex items-center justify-between border-b border-border bg-bg/95 px-8 py-3 backdrop-blur">
        <span className="text-xs uppercase tracking-wide text-text-dim">
          Reader
        </span>
        <button
          onClick={closeReader}
          className="rounded-md border border-border px-3 py-1.5 text-sm text-text-dim hover:bg-surface hover:text-text"
        >
          Done (Esc)
        </button>
      </div>
      <article className="mx-auto max-w-2xl px-8 py-10">
        {loading ? (
          <div className="mt-10 text-center text-sm text-text-dim">
            Extracting readable text…
          </div>
        ) : text.trim() ? (
          <>
            <h1 className="mb-1 text-2xl font-semibold text-text">
              {title || "Untitled"}
            </h1>
            {url && (
              <div className="mb-6 truncate text-xs text-text-dim">{url}</div>
            )}
            <div className="whitespace-pre-wrap text-[15px] leading-7 text-text">
              {text}
            </div>
          </>
        ) : (
          <div className="mt-10 text-center text-sm text-text-dim">
            Couldn't extract readable text from this page.
          </div>
        )}
      </article>
    </div>
  );
}
