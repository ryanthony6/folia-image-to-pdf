import {
  closestCenter,
  DndContext,
  type DragEndEvent,
  KeyboardSensor,
  PointerSensor,
  useSensor,
  useSensors,
} from "@dnd-kit/core";
import { rectSortingStrategy, SortableContext, sortableKeyboardCoordinates } from "@dnd-kit/sortable";
import type { Orientation } from "../lib/api";
import { type Item, PageCard } from "./PageCard";

type Props = {
  items: Item[];
  orientation: Orientation;
  marginMm: number;
  onMove: (from: number, to: number) => void;
  onRemove: (path: string) => void;
};

export function PageGrid({ items, orientation, marginMm, onMove, onRemove }: Props) {
  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 4 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );

  function handleDragEnd(e: DragEndEvent) {
    if (!e.over || e.active.id === e.over.id) return;
    const from = items.findIndex((i) => i.path === e.active.id);
    const to = items.findIndex((i) => i.path === e.over!.id);
    onMove(from, to);
  }

  // Images that failed to load get no page number: they won't be in the PDF.
  let page = 0;
  return (
    <DndContext sensors={sensors} collisionDetection={closestCenter} onDragEnd={handleDragEnd}>
      <SortableContext items={items.map((i) => i.path)} strategy={rectSortingStrategy}>
        <ol className="grid">
          {items.map((item) => (
            <PageCard
              key={item.path}
              item={item}
              pageNumber={item.meta && !item.meta.error ? ++page : null}
              orientation={orientation}
              marginMm={marginMm}
              onRemove={() => onRemove(item.path)}
            />
          ))}
        </ol>
      </SortableContext>
    </DndContext>
  );
}
