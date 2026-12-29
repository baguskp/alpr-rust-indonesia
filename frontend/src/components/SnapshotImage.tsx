import { useEffect, useRef, useState } from 'react';
import { Loader2 } from 'lucide-react';

import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { useGetSnapshot } from '@/lib/rust_api/schema';
import PlateBadge from './PlateBadge';

function useSnapshot(snapshotImage: string) {
  const { data: image, isLoading } = useGetSnapshot(snapshotImage);
  return { image, isLoading };
}

export default function SnapshotImage({ snapshotImage, contain = false, compact = false, plate, sizeClass }: { snapshotImage?: string | null; contain?: boolean; compact?: boolean; plate?: string | null; sizeClass?: string }) {
  const { image, isLoading } = useSnapshot(snapshotImage ?? '');
  const [imageUrl, setImageUrl] = useState<string | null>(null);
  const [previewOpen, setPreviewOpen] = useState(false);
  const [previewZoom, setPreviewZoom] = useState(1);
  const previewContainerRef = useRef<HTMLDivElement>(null);
  const previewImageRef = useRef<HTMLImageElement>(null);
  const dragRef = useRef<{ x: number; y: number; left: number; top: number } | null>(null);
  const movedRef = useRef(false);
  const pendingZoomFocus = useRef<{ fx: number; fy: number; vx: number; vy: number } | null>(null);

  useEffect(() => {
    const container = previewContainerRef.current;
    if (!container || !previewOpen) return;
    const pending = pendingZoomFocus.current;
    if (!pending || !previewImageRef.current) {
      if (previewZoom === 1) {
        container.scrollLeft = 0;
        container.scrollTop = 0;
      }
      return;
    }
    pendingZoomFocus.current = null;
    const img = previewImageRef.current;
    const rect = img.getBoundingClientRect();
    const containerRect = container.getBoundingClientRect();
    let contentW = rect.width;
    let contentH = rect.height;
    let left = rect.left;
    let top = rect.top;
    if (previewZoom === 1 && img.naturalWidth && img.naturalHeight) {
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
  }, [previewZoom, previewOpen]);

  useEffect(() => {
    if (!image) {
      setImageUrl(null);
      return;
    }

    const url = URL.createObjectURL(image);
    setImageUrl(url);

    return () => {
      URL.revokeObjectURL(url);
    };
  }, [image]);

  const sizeClasses = sizeClass ?? (contain ? (compact ? 'h-20 w-32' : 'h-24 w-40 sm:h-28 sm:w-48') : 'h-16 w-24 sm:h-20 sm:w-36');
  const placeholderClasses =
    `${sizeClasses} bg-slate-100 rounded border flex items-center justify-center text-xs text-slate-400 shrink-0`;

  if (!snapshotImage) {
    return <div className={placeholderClasses}>No Image</div>;
  }

  if (isLoading) {
    return (
      <div className={placeholderClasses}>
        <Loader2 className="h-4 w-4 animate-spin text-slate-400" />
      </div>
    );
  }

  if (!imageUrl) {
    return <div className={placeholderClasses}>No Image</div>;
  }

  return (
    <>
      <button
        type="button"
        className={`group relative block shrink-0 overflow-hidden rounded border shadow-sm outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 ${sizeClasses}`}
        onClick={(e) => {
          e.stopPropagation();
          setPreviewZoom(1);
          setPreviewOpen(true);
        }}
        aria-label="Perbesar foto kendaraan"
      >
        <img
          src={imageUrl}
          alt="Car snapshot"
          loading="lazy"
          decoding="async"
          className={`h-full w-full ${contain ? 'object-contain bg-slate-100' : 'object-cover'} transition-transform duration-200 group-hover:scale-[1.03] group-focus-visible:scale-[1.03]`}
        />
        <span className="pointer-events-none absolute inset-x-1 bottom-1 rounded bg-black/65 px-1.5 py-0.5 text-[10px] font-medium text-white opacity-0 transition-opacity group-hover:opacity-100 group-focus-visible:opacity-100">
          Perbesar
        </span>
      </button>

      <Dialog open={previewOpen} onOpenChange={(open) => { setPreviewOpen(open); setPreviewZoom(1); }}>
        <DialogContent className="relative max-h-[calc(100vh-2rem)] max-w-[calc(100%-1rem)] gap-2 overflow-hidden border-white/10 bg-black/95 p-2 text-white sm:max-w-5xl sm:p-3">
          {plate && (
            <div className="pointer-events-none absolute right-3 top-12 z-10">
              <PlateBadge plate={plate} size="lg" />
            </div>
          )}
          <DialogHeader className="sr-only">
            <DialogTitle>Foto kendaraan</DialogTitle>
            <DialogDescription>Pratinjau foto kendaraan dari History.</DialogDescription>
          </DialogHeader>
          <div className="flex items-center justify-center gap-1">
            <button
              type="button"
              className="rounded border border-white/20 bg-white/10 px-2 py-0.5 text-xs text-white disabled:opacity-40"
              onClick={() => setPreviewZoom((value) => Math.max(1, Number((value - 0.25).toFixed(2))))}
              disabled={previewZoom <= 1}
              aria-label="Zoom out"
            >
              −
            </button>
            <span className="min-w-12 text-center text-xs">{Math.round(previewZoom * 100)}%</span>
            <button
              type="button"
              className="rounded border border-white/20 bg-white/10 px-2 py-0.5 text-xs text-white disabled:opacity-40"
              onClick={() => setPreviewZoom((value) => Math.min(4, Number((value + 0.25).toFixed(2))))}
              disabled={previewZoom >= 4}
              aria-label="Zoom in"
            >
              +
            </button>
            <button
              type="button"
              className="rounded border border-white/20 bg-white/10 px-2 py-0.5 text-xs text-white disabled:opacity-40"
              onClick={() => setPreviewZoom(1)}
              disabled={previewZoom === 1}
            >
              100%
            </button>
          </div>
          <div ref={previewContainerRef} className="max-h-[calc(100vh-6rem)] min-h-24 overflow-auto rounded-lg bg-black/40">
            <img
              ref={previewImageRef}
              src={imageUrl}
              alt="Foto kendaraan diperbesar"
              className={`block mx-auto touch-none select-none ${previewZoom === 1 ? 'max-h-[calc(100vh-6rem)] w-full object-contain' : 'max-w-none'} ${previewZoom > 1 ? 'cursor-grab active:cursor-grabbing' : previewZoom < 4 ? 'cursor-zoom-in' : 'cursor-default'}`}
              style={previewZoom === 1 ? undefined : { width: `${previewZoom * 100}%` }}
              draggable={false}
              onClick={(event) => {
                if (movedRef.current) {
                  movedRef.current = false;
                  return;
                }
                const img = event.currentTarget;
                const container = previewContainerRef.current;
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
                  ? Math.max(1, previewZoom - 1)
                  : Math.min(4, previewZoom + 1);
                if (nextZoom === previewZoom) return;
                const containerRect = container.getBoundingClientRect();
                pendingZoomFocus.current = {
                  fx,
                  fy,
                  vx: event.clientX - containerRect.left,
                  vy: event.clientY - containerRect.top,
                };
                setPreviewZoom(nextZoom);
              }}
              onPointerDown={(event) => {
                movedRef.current = false;
                if (previewZoom <= 1) return;
                const container = previewContainerRef.current;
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
                const container = previewContainerRef.current;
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
        </DialogContent>
      </Dialog>
    </>
  );
}
