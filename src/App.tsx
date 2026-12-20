import { useCallback, useEffect, useRef, useState } from "react";
import { arrayMove } from "@dnd-kit/sortable";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open, save } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  cancelConversion,
  convertImages,
  IMAGE_EXTENSIONS,
  inspectImages,
  isImagePath,
  type ConvertOptions,
  type ConvertResult,
  type Orientation,
  type Progress,
  type Quality,
} from "./lib/api";
import { dirname, formatBytes, plural, stem } from "./lib/format";
import { useStoredState } from "./lib/useStoredState";
import { Choice } from "./components/Choice";
import { PageGrid } from "./components/PageGrid";
import type { Item } from "./components/PageCard";
import "./App.css";

type OutputMode = "single" | "perImage";
type Status =
  | { kind: "idle" }
  | { kind: "working"; progress: Progress }
  | { kind: "done"; result: ConvertResult }
  | { kind: "error"; message: string };

const MARGINS: Record<string, number> = { none: 0, small: 10, large: 20 };

export default function App() {
  const [items, setItems] = useState<Item[]>([]);
  const [dropping, setDropping] = useState(false);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const [outputMode, setOutputMode] = useStoredState<OutputMode>("outputMode", "single");
  const [orientation, setOrientation] = useStoredState<Orientation>("orientation", "auto");
  const [margin, setMargin] = useStoredState<string>("margin", "small");
  const [quality, setQuality] = useStoredState<Quality>("quality", "original");

  const working = status.kind === "working";
  const marginMm = MARGINS[margin] ?? 10;
  const ready = items.filter((i) => i.meta && !i.meta.error);
  const failed = items.filter((i) => i.meta?.error).length;
  const loading = items.some((i) => !i.meta);

  const itemsRef = useRef(items);
  itemsRef.current = items;

  const addPaths = useCallback((paths: string[]) => {
    const known = new Set(itemsRef.current.map((i) => i.path));
    const fresh = [...new Set(paths.filter(isImagePath))].filter((p) => !known.has(p));
    if (!fresh.length) return;
    setItems((prev) => [...prev, ...fresh.map((path) => ({ path, meta: null }))]);
    setStatus((s) => (s.kind === "working" ? s : { kind: "idle" }));
    inspectImages(fresh, (meta) =>
      setItems((cur) => cur.map((i) => (i.path === meta.path ? { ...i, meta } : i))),
    );
  }, []);

  // Files dragged in from Explorer or Finder arrive as native paths via Tauri, not HTML5 drag events.
  useEffect(() => {
    const unlisten = getCurrentWebview().onDragDropEvent((e) => {
      const t = e.payload.type;
      if (t === "enter" || t === "over") setDropping(true);
      else if (t === "leave") setDropping(false);
      else if (t === "drop") {
        setDropping(false);
        addPaths(e.payload.paths);
      }
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, [addPaths]);

  async function pickImages() {
    const picked = await open({
      multiple: true,
      title: "Add images",
      filters: [{ name: "Images", extensions: IMAGE_EXTENSIONS }],
    });
    if (picked) addPaths(picked);
  }

  async function createPdf() {
    if (!ready.length) return;
    const paths = ready.map((i) => i.path);
    let output;
    if (outputMode === "single") {
      const first = paths[0];
      const suggested = paths.length === 1 ? `${stem(first)}.pdf` : "Images.pdf";
      const path = await save({
        title: "Save PDF",
        defaultPath: dirname(first) ? `${dirname(first)}${first.includes("\\") ? "\\" : "/"}${suggested}` : suggested,
        filters: [{ name: "PDF", extensions: ["pdf"] }],
      });
      if (!path) return;
      output = { mode: "single" as const, path: path.toLowerCase().endsWith(".pdf") ? path : `${path}.pdf` };
    } else {
      const dir = await open({ directory: true, title: "Choose a folder for the PDFs" });
      if (!dir) return;
      output = { mode: "perImage" as const, dir };
    }

    const options: ConvertOptions = { orientation, marginMm, quality };
    setStatus({ kind: "working", progress: { done: 0, total: paths.length } });
    try {
      const result = await convertImages(paths, output, options, (progress) =>
        setStatus({ kind: "working", progress }),
      );
      setStatus({ kind: "done", result });
    } catch (e) {
      const message = String(e);
      setStatus(message === "Cancelled" ? { kind: "idle" } : { kind: "error", message });
    }
  }

  function sortByName() {
    setItems((cur) =>
      [...cur].sort((a, b) =>
        (a.meta?.name ?? a.path).localeCompare(b.meta?.name ?? b.path, undefined, { numeric: true }),
      ),
    );
  }

  const createLabel =
    outputMode === "single"
      ? ready.length > 1
        ? `Create PDF with ${plural(ready.length, "page")}`
        : "Create PDF"
      : `Create ${plural(ready.length, "PDF")}`;

  return (
    <div className="app">
      <main className="desk" aria-busy={loading}>
        <header className="desk__bar">
          <h1 className="wordmark">Folia</h1>
          {items.length > 0 && (
            <div className="desk__actions">
              <span className="desk__count">
                {plural(ready.length, "page")}
                {failed > 0 && `, ${failed} can't be used`}
              </span>
              <button type="button" className="btn btn--quiet" onClick={sortByName} disabled={working}>
                Sort by name
              </button>
              <button type="button" className="btn btn--quiet" onClick={() => setItems([])} disabled={working}>
                Clear all
              </button>
              <button type="button" className="btn" onClick={pickImages} disabled={working}>
                Add images
              </button>
            </div>
          )}
        </header>

        {items.length === 0 ? (
          <div className="empty">
            <div className="empty__sheet" aria-hidden>
              <svg viewBox="0 0 48 48">
                <rect x="9" y="12" width="30" height="24" rx="2" />
                <circle cx="18" cy="21" r="3" />
                <path d="M9 32l9-8 7 6 5-4 9 7" />
              </svg>
            </div>
            <h2>Drop images here to make a PDF</h2>
            <p>JPEG, PNG, WebP, TIFF, BMP and GIF. Each image becomes one A4 page. Nothing leaves your computer.</p>
            <button type="button" className="btn btn--primary" onClick={pickImages}>
              Choose images
            </button>
          </div>
        ) : (
          <PageGrid
            items={items}
            orientation={orientation}
            marginMm={marginMm}
            onMove={(from, to) => setItems((cur) => arrayMove(cur, from, to))}
            onRemove={(path) => setItems((cur) => cur.filter((i) => i.path !== path))}
          />
        )}

        {dropping && (
          <div className="drop" aria-hidden>
            <p>Drop to add pages</p>
          </div>
        )}
      </main>

      <aside className="panel" aria-label="PDF settings">
        <Choice
          legend="Save as"
          name="output"
          value={outputMode}
          onChange={setOutputMode}
          disabled={working}
          options={[
            { value: "single", label: "One PDF", hint: "All images become pages of a single file." },
            { value: "perImage", label: "One per image", hint: "Each image gets its own PDF, named after the image." },
          ]}
        />
        <Choice
          legend="Page"
          name="orientation"
          value={orientation}
          onChange={setOrientation}
          disabled={working}
          options={[
            { value: "auto", label: "Auto", hint: "Wide images get landscape pages, tall ones portrait." },
            { value: "portrait", label: "Portrait" },
            { value: "landscape", label: "Landscape" },
          ]}
        />
        <Choice
          legend="Margin"
          name="margin"
          value={margin}
          onChange={setMargin}
          disabled={working}
          options={[
            { value: "none", label: "None", hint: "Images fill the page edge to edge." },
            { value: "small", label: "10 mm", hint: "Leaves room for printers that can't print to the edge." },
            { value: "large", label: "20 mm" },
          ]}
        />
        <Choice
          legend="Quality"
          name="quality"
          value={quality}
          onChange={setQuality}
          disabled={working}
          stacked
          options={[
            { value: "original", label: "Original", hint: "Your photos go in unchanged. No quality loss." },
            { value: "high", label: "High", hint: "Re-compressed at full resolution." },
            { value: "medium", label: "Print", hint: "Sharp when printed (300 dpi). Much smaller." },
            { value: "low", label: "Email", hint: "Smallest file, fine on screen (150 dpi)." },
          ]}
        />

        <div className="panel__footer">
          {status.kind === "working" ? (
            <>
              <div
                className="progress"
                role="progressbar"
                aria-valuemin={0}
                aria-valuemax={status.progress.total}
                aria-valuenow={status.progress.done}
              >
                <div
                  className="progress__fill"
                  style={{ width: `${(status.progress.done / Math.max(status.progress.total, 1)) * 100}%` }}
                />
              </div>
              <p className="status">
                Adding page {Math.min(status.progress.done + 1, status.progress.total)} of {status.progress.total}
              </p>
              <button type="button" className="btn btn--wide" onClick={() => cancelConversion()}>
                Cancel
              </button>
            </>
          ) : (
            <>
              {status.kind === "done" && (
                <div className="status status--done" role="status">
                  <p>
                    Saved {plural(status.result.files.length, "PDF")} ({formatBytes(status.result.bytes)})
                  </p>
                  <button
                    type="button"
                    className="link"
                    onClick={() => revealItemInDir(status.result.files[0])}
                  >
                    Show in folder
                  </button>
                </div>
              )}
              {status.kind === "error" && (
                <p className="status status--error" role="alert">
                  {status.message}
                </p>
              )}
              <button
                type="button"
                className="btn btn--primary btn--wide"
                onClick={createPdf}
                disabled={!ready.length || loading}
              >
                {loading ? "Reading images…" : createLabel}
              </button>
            </>
          )}
        </div>
      </aside>
    </div>
  );
}
