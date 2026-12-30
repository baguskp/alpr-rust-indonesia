import { useEffect, useRef, useState } from 'react';
import { Crosshair, Loader2 } from 'lucide-react';

import { Button } from '@/components/ui/button';
import { camerasApi } from '@/lib/cameras';
import {
  formatCountLine,
  parseCountLine,
  trafficDirectionLabel,
  type CountLine,
  type TrafficDirection,
} from '@/lib/traffic-utils';

interface CountLinePickerProps {
  cameraId: number;
  value: string;
  direction: TrafficDirection;
  onChange: (line: string) => void;
}

const DEFAULT_LINE: CountLine = [20, 50, 80, 50];

export default function CountLinePicker({ cameraId, value, direction, onChange }: CountLinePickerProps) {
  const [src, setSrc] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [draft, setDraft] = useState<CountLine | null>(null);
  const [activeEndpoint, setActiveEndpoint] = useState<0 | 1 | null>(null);
  const boxRef = useRef<HTMLDivElement>(null);

  const saved = parseCountLine(value);
  const line = draft ?? saved;

  const loadFrame = () => {
    setLoading(true);
    setError(null);
    camerasApi
      .frame(cameraId)
      .then((blob) => {
        const url = URL.createObjectURL(blob);
        setSrc((old) => {
          if (old) URL.revokeObjectURL(old);
          return url;
        });
      })
      .catch(() => setError('Frame kamera belum tersedia (stream mati?)'))
      .finally(() => setLoading(false));
  };

  useEffect(() => {
    loadFrame();
    return () => {
      setSrc((old) => {
        if (old) URL.revokeObjectURL(old);
        return null;
      });
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cameraId]);

  const position = (event: React.PointerEvent<HTMLDivElement>) => {
    const rect = boxRef.current?.getBoundingClientRect();
    if (!rect) return { x: 0, y: 0 };
    return {
      x: Math.min(100, Math.max(0, ((event.clientX - rect.left) / rect.width) * 100)),
      y: Math.min(100, Math.max(0, ((event.clientY - rect.top) / rect.height) * 100)),
    };
  };

  const onPointerDown = (endpoint: 0 | 1, event: React.PointerEvent<HTMLButtonElement>) => {
    if (!src) return;
    event.preventDefault();
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      // Pointer capture is unavailable in some synthetic/mobile events.
    }
    setDraft(line ?? DEFAULT_LINE);
    setActiveEndpoint(endpoint);
  };

  const onPointerMove = (event: React.PointerEvent<HTMLDivElement>) => {
    if (activeEndpoint === null || !line) return;
    const point = position(event);
    const next: CountLine = [...line] as CountLine;
    if (activeEndpoint === 0) {
      next[0] = point.x;
      next[1] = point.y;
    } else {
      next[2] = point.x;
      next[3] = point.y;
    }
    setDraft(next);
  };

  const finishDrag = () => {
    if (activeEndpoint === null || !draft) return;
    setActiveEndpoint(null);
    setDraft(null);
    onChange(formatCountLine(draft));
  };

  return (
    <div className="space-y-2">
      <div
        ref={boxRef}
        onPointerMove={onPointerMove}
        onPointerUp={finishDrag}
        onPointerCancel={finishDrag}
        className="relative w-full overflow-hidden rounded-md border bg-slate-900 select-none touch-none"
      >
        {src ? (
          <img src={src} alt="Frame kamera untuk garis hitung" className="block w-full" draggable={false} />
        ) : (
          <div className="flex aspect-video items-center justify-center gap-2 text-xs text-slate-400">
            {loading ? <Loader2 className="h-4 w-4 animate-spin" /> : <Crosshair className="h-4 w-4" />}
            {error ?? (loading ? 'Mengambil frame…' : 'Belum ada frame')}
          </div>
        )}

        {src && line && (
          <>
            <svg className="pointer-events-none absolute inset-0 h-full w-full" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
              <line
                x1={line[0]}
                y1={line[1]}
                x2={line[2]}
                y2={line[3]}
                stroke="rgb(250,204,21)"
                strokeWidth={2}
                vectorEffect="non-scaling-stroke"
                strokeDasharray="8 5"
              />
            </svg>
            {[0, 1].map((endpoint) => {
              const x = endpoint === 0 ? line[0] : line[2];
              const y = endpoint === 0 ? line[1] : line[3];
              return (
                <button
                  key={endpoint}
                  type="button"
                  aria-label={`Geser titik ${endpoint + 1} garis hitung`}
                  onPointerDown={(event) => onPointerDown(endpoint as 0 | 1, event)}
                  className="absolute h-5 w-5 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-yellow-200 bg-yellow-500 shadow focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-white"
                  style={{ left: `${x}%`, top: `${y}%` }}
                />
              );
            })}
            <span className="pointer-events-none absolute right-1 top-1 rounded bg-black/70 px-1.5 py-0.5 text-[10px] font-medium text-yellow-100">
              Arah: {trafficDirectionLabel(direction)}
            </span>
          </>
        )}
        {src && !line && (
          <span className="pointer-events-none absolute bottom-1 left-1 rounded bg-black/60 px-1.5 py-0.5 text-[10px] text-white">
            buat garis tengah, lalu geser kedua titik
          </span>
        )}
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <span className="font-mono text-xs text-muted-foreground">
          {saved ? formatCountLine(saved) : 'belum disetel'}
        </span>
        {!saved && (
          <Button type="button" variant="outline" size="sm" className="h-6 px-2 text-[11px]" onClick={() => onChange(formatCountLine(DEFAULT_LINE))}>
            Gunakan garis tengah
          </Button>
        )}
        <Button type="button" variant="outline" size="sm" className="h-6 px-2 text-[11px]" onClick={loadFrame}>
          Ambil frame baru
        </Button>
        {saved && (
          <Button type="button" variant="ghost" size="sm" className="h-6 px-2 text-[11px]" onClick={() => onChange('')}>
            Reset
          </Button>
        )}
      </div>
      <p className="text-xs text-muted-foreground">
        Geser tepat dua titik. Kendaraan dihitung saat titik bawah bbox melewati garis; arah tetap {trafficDirectionLabel(direction).toLowerCase()}.
      </p>
    </div>
  );
}
