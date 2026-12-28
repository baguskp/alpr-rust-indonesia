import { useRef, useState } from 'react';
import { Button } from '@/components/ui/button';

export type PerspectivePoint = [number, number];

const MAX_ZOOM = 32;

export default function PerspectiveCropEditor({
  imageUrl,
  initialPoints = [[5, 8], [95, 8], [95, 92], [5, 92]],
  points,
  onPointsChange,
  busy = false,
  onApply,
  onCancel,
}: {
  imageUrl: string;
  initialPoints?: PerspectivePoint[];
  points?: PerspectivePoint[];
  onPointsChange?: (points: PerspectivePoint[]) => void;
  busy?: boolean;
  onApply?: (points: PerspectivePoint[]) => void;
  onCancel?: () => void;
}) {
  const [internalPoints, setInternalPoints] = useState<PerspectivePoint[]>(initialPoints);
  const controlled = points !== undefined && onPointsChange !== undefined;
  const currentPoints = controlled ? points : internalPoints;
  const updatePoints = (next: PerspectivePoint[]) => {
    if (onPointsChange) onPointsChange(next);
    else setInternalPoints(next);
  };
  const [dragging, setDragging] = useState<number | null>(null);
  const [zoom, setZoom] = useState(1);
  const imageRef = useRef<HTMLImageElement>(null);
  const panRef = useRef<{ x: number; y: number; left: number; top: number } | null>(null);

  const movePoint = (event: React.PointerEvent<HTMLDivElement>) => {
    if (dragging === null || !imageRef.current) return;
    const rect = imageRef.current.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const point: PerspectivePoint = [
      Math.max(0, Math.min(99.9, ((event.clientX - rect.left) / rect.width) * 100)),
      Math.max(0, Math.min(99.9, ((event.clientY - rect.top) / rect.height) * 100)),
    ];
    updatePoints(currentPoints.map((item, index) => (index === dragging ? point : item)));
  };

  const changeZoom = (factor: number) => {
    setZoom((previous) => {
      const next = Math.max(1, Math.min(MAX_ZOOM, previous * factor));
      return Number(next.toFixed(2));
    });
  };

  return (
    <div className={`gap-2 rounded-lg border border-cyan-500/40 bg-cyan-500/5 p-2 ${controlled ? 'flex min-h-0 flex-1 flex-col' : 'space-y-2'}`}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-[11px] text-muted-foreground">
          Atur 4 titik ke sudut plat: kiri atas, kanan atas, kanan bawah, kiri bawah. Zoom
          hingga {MAX_ZOOM * 100}% untuk plat kecil di full frame.
        </p>
        <div className="flex items-center gap-1">
          <button
            type="button"
            className="rounded border px-2 py-0.5 text-xs disabled:opacity-40"
            onClick={() => changeZoom(1 / 1.5)}
            disabled={zoom <= 1}
            aria-label="Zoom out crop editor"
          >
            −
          </button>
          <span className="min-w-16 text-center text-xs text-muted-foreground">
            {Math.round(zoom * 100)}%
          </span>
          <button
            type="button"
            className="rounded border px-2 py-0.5 text-xs disabled:opacity-40"
            onClick={() => changeZoom(1.5)}
            disabled={zoom >= MAX_ZOOM}
            aria-label="Zoom in crop editor"
          >
            +
          </button>
          <button
            type="button"
            className="rounded border px-2 py-0.5 text-xs disabled:opacity-40"
            onClick={() => setZoom(1)}
            disabled={zoom === 1}
          >
            100%
          </button>
        </div>
      </div>
      <div
        className={`w-full touch-none select-none overflow-auto rounded bg-slate-950 ${controlled ? 'min-h-[200px] max-h-[55vh] md:flex-1' : 'h-[420px] max-h-[60vh]'}`}
        onPointerMove={(event) => {
          if (panRef.current) {
            event.currentTarget.scrollLeft =
              panRef.current.left - (event.clientX - panRef.current.x);
            event.currentTarget.scrollTop =
              panRef.current.top - (event.clientY - panRef.current.y);
          }
          movePoint(event);
        }}
        onPointerUp={() => {
          setDragging(null);
          panRef.current = null;
        }}
        onPointerCancel={() => {
          setDragging(null);
          panRef.current = null;
        }}
        onPointerDown={(event) => {
          if (dragging !== null || zoom <= 1) return;
          if ((event.target as HTMLElement).dataset.cropHandle) return;
          event.currentTarget.setPointerCapture(event.pointerId);
          panRef.current = {
            x: event.clientX,
            y: event.clientY,
            left: event.currentTarget.scrollLeft,
            top: event.currentTarget.scrollTop,
          };
        }}
      >
        <div className="relative" style={{ width: `${zoom * 100}%` }}>
          <img
            ref={imageRef}
            src={imageUrl}
            alt="Atur sudut plat"
            className="block h-auto w-full select-none"
            draggable={false}
          />
          <svg
            className="pointer-events-none absolute inset-0 h-full w-full"
            viewBox="0 0 100 100"
            preserveAspectRatio="none"
          >
            <polygon
              points={currentPoints.map(([x, y]) => `${x},${y}`).join(' ')}
              fill="rgba(34,211,238,.16)"
              stroke="#22d3ee"
              strokeWidth="2"
              vectorEffect="non-scaling-stroke"
            />
          </svg>
          {currentPoints.map(([x, y], index) => (
            <button
              key={index}
              type="button"
              data-crop-handle="true"
              aria-label={`Titik sudut ${index + 1}`}
              className="absolute h-4 w-4 -translate-x-1/2 -translate-y-1/2 cursor-move rounded-full border-2 border-cyan-700 bg-white shadow"
              style={{ left: `${x}%`, top: `${y}%` }}
              onPointerDown={(event) => {
                event.stopPropagation();
                event.currentTarget.setPointerCapture(event.pointerId);
                setDragging(index);
              }}
            />
          ))}
        </div>
      </div>
      {onApply && (
        <div className="flex justify-end gap-2">
          <Button type="button" variant="ghost" size="sm" className="h-8 text-xs" onClick={onCancel} disabled={busy}>
            Batal
          </Button>
          <Button type="button" size="sm" className="h-8 text-xs" onClick={() => onApply(currentPoints)} disabled={busy}>
            {busy ? 'Memproses…' : 'Terapkan hasil'}
          </Button>
        </div>
      )}
    </div>
  );
}
