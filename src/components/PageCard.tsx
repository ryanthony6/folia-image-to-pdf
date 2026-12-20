import { useSortable } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import type { ImageMeta, Orientation } from "../lib/api";
import { formatBytes } from "../lib/format";

export type Item = { path: string; meta: ImageMeta | null };

type Props = {
  item: Item;
  pageNumber: number | null;
  orientation: Orientation;
  marginMm: number;
  onRemove: () => void;
};

const A4 = { short: 210, long: 297 };

/** One A4 sheet, drawn to scale with the chosen orientation and margin. */
export function PageCard({ item, pageNumber, orientation, marginMm, onRemove }: Props) {
  const { attributes, listeners, setNodeRef, transform, transition, isDragging } = useSortable({
    id: item.path,
  });
  const meta = item.meta;
  const name = meta?.name ?? item.path.split(/[\\/]/).pop();

  const landscape =
    orientation === "landscape" || (orientation === "auto" && !!meta && meta.width > meta.height);
  const pageWidthMm = landscape ? A4.long : A4.short;
  // Percent padding is relative to the sheet's width, so this matches the PDF exactly.
  const pad = `${(marginMm / pageWidthMm) * 100}%`;

  return (
    <li
      ref={setNodeRef}
      className={`page${isDragging ? " page--dragging" : ""}`}
      style={{ transform: CSS.Transform.toString(transform), transition }}
    >
      <div
        className={`sheet${landscape ? " sheet--landscape" : ""}${meta?.error ? " sheet--error" : ""}`}
        style={{ padding: pad }}
        {...attributes}
        {...listeners}
        aria-label={`${name}${pageNumber ? `, page ${pageNumber}` : ""}. Drag to reorder.`}
      >
        {!meta && <div className="sheet__loading" aria-hidden />}
        {meta?.thumb && <img src={meta.thumb} alt="" draggable={false} />}
        {meta?.error && <p className="sheet__message">{meta.error}</p>}
      </div>
      <div className="page__caption">
        <span className="page__number">{pageNumber ?? "–"}</span>
        <span className="page__name" title={item.path}>
          {name}
        </span>
        <button type="button" className="page__remove" onClick={onRemove} aria-label={`Remove ${name}`}>
          <svg viewBox="0 0 16 16" aria-hidden>
            <path d="M4 4l8 8M12 4l-8 8" />
          </svg>
        </button>
      </div>
      {meta && !meta.error && (
        <div className="page__meta">
          {meta.format}, {meta.width}×{meta.height}, {formatBytes(meta.bytes)}
        </div>
      )}
    </li>
  );
}
