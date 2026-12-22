import { useEffect, useRef, useState } from 'react';

export default function ZoomableImage({
  src,
  alt,
  maxHeightClass = 'max-h-64',
  maxZoom = 32,
}: {
  src: string;
  alt: string;
  maxHeightClass?: string;
  maxZoom?: number;
}) {
  const [zoom, setZoom] = useState(1);
  const containerRef = useRef<HTMLDivElement>(null);
  const imageRef = useRef<HTMLImageElement>(null);
  const dragRef = useRef<{ x: number; y: number; left: number; top: number } | null>(null);
  const movedRef = useRef(false);
  const pendingZoomFocus = useRef<{ fx: number; fy: number; vx: number; vy: number } | null>(null);

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;
    const pending = pendingZoomFocus.current;
    if (!pending || !imageRef.current) {
      if (zoom === 1) {
        container.scrollLeft = 0;
        container.scrollTop = 0;
      }
      return;
    }
    pendingZoomFocus.current = null;
    const img = imageRef.current;
    const rect = img.getBoundingClientRect();
    const containerRect = container.getBoundingClientRect();
    let contentW = rect.width;
    let contentH = rect.height;
    let left = rect.left;
    let top = rect.top;
    if (zoom === 1 && img.naturalWidth && img.naturalHeight) {
      const scale = Math.min(rect.width / img.naturalWidth, rect.height / img.naturalHeight);
      contentW = img.naturalWidth * scale;
      contentH = img.naturalHeight * scale;
      left += (rect.width - contentW) / 2;
      top += (rect.height - contentH) / 2;
    }
    const contentX = left - containerRect.left + container.scrollLeft + pending.fx * contentW;
    const contentY = top - containerRect.top + container.scrollTop + pending.fy * contentH;
    container.scrollLeft = contentX - pending.vx;
    container.scrollTop = contentY - pending.vy;
  }, [zoom]);

  return (
    <div className="space-y-1">
      <div className="flex items-center justify-end gap-1">
        <button
          type="button"
          className="rounded border px-2 py-0.5 text-xs disabled:opacity-40"
          onClick={() => setZoom((value) => Math.max(1, Number((value - 0.25).toFixed(2))))}
          disabled={zoom <= 1}
          aria-label="Zoom out"
        >
          −
        </button>
        <span className="min-w-12 text-center text-xs text-muted-foreground">{Math.round(zoom * 100)}%</span>
        <button
          type="button"
          className="rounded border px-2 py-0.5 text-xs disabled:opacity-40"
          onClick={() => setZoom((value) => Math.min(maxZoom, Number((value + 0.25).toFixed(2))))}
          disabled={zoom >= maxZoom}
          aria-label="Zoom in"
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
      <div ref={containerRef} className={`${maxHeightClass} min-h-24 overflow-auto rounded border bg-slate-950`}>
        <img
          ref={imageRef}
          src={src}
          alt={alt}
          className={`block mx-auto touch-none select-none ${zoom === 1 ? `${maxHeightClass} w-full object-contain` : 'max-w-none'} ${zoom > 1 ? 'cursor-grab active:cursor-grabbing' : zoom < maxZoom ? 'cursor-zoom-in' : 'cursor-default'}`}
          style={zoom === 1 ? undefined : { width: `${zoom * 100}%` }}
          draggable={false}
          onClick={(event) => {
            if (movedRef.current) {
              movedRef.current = false;
              return;
            }
            const img = event.currentTarget;
            const container = containerRef.current;
            if (!container) return;
            const rect = img.getBoundingClientRect();
            const scale = Math.min(rect.width / img.naturalWidth, rect.height / img.naturalHeight);
            const contentW = img.naturalWidth * scale;
            const contentH = img.naturalHeight * scale;
            const originLeft = rect.left + (rect.width - contentW) / 2;
            const originTop = rect.top + (rect.height - contentH) / 2;
            const fx = (event.clientX - originLeft) / contentW;
            const fy = (event.clientY - originTop) / contentH;
            if (fx < 0 || fx > 1 || fy < 0 || fy > 1) return;
            const nextZoom = event.shiftKey
              ? Math.max(1, zoom - 1)
              : Math.min(maxZoom, zoom < 4 ? zoom + 1 : zoom * 2);
            if (nextZoom === zoom) return;
            const containerRect = container.getBoundingClientRect();
            pendingZoomFocus.current = {
              fx,
              fy,
              vx: event.clientX - containerRect.left,
              vy: event.clientY - containerRect.top,
            };
            setZoom(nextZoom);
          }}
          onPointerDown={(event) => {
            movedRef.current = false;
            if (zoom <= 1) return;
            const container = containerRef.current;
            if (!container) return;
            event.currentTarget.setPointerCapture(event.pointerId);
            dragRef.current = {
              x: event.clientX,
              y: event.clientY,
              left: container.scrollLeft,
              top: container.scrollTop,
            };
          }}
          onPointerMove={(event) => {
            const drag = dragRef.current;
            const container = containerRef.current;
            if (!drag || !container) return;
            const dx = event.clientX - drag.x;
            const dy = event.clientY - drag.y;
            if (Math.abs(dx) > 3 || Math.abs(dy) > 3) movedRef.current = true;
            container.scrollLeft = drag.left - dx;
            container.scrollTop = drag.top - dy;
          }}
          onPointerUp={() => { dragRef.current = null; }}
          onPointerCancel={() => { dragRef.current = null; }}
        />
      </div>
    </div>
  );
}
