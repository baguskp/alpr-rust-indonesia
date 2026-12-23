import { useEffect, useMemo, useState } from 'react';
import { Radio, RefreshCw, WifiOff } from 'lucide-react';
import { formatDisplayClock, getDisplayConnectionState } from './display-header-utils';
import { getDisplayEventLayout } from './display-event-utils';
import PlateBadge from './PlateBadge';

interface DisplayEvent {
  id?: number;
  preview_id?: string | null;
  display_status?: 'PROCESSING' | 'FINAL';
  plate: string | null;
  confidence: number;
  detection_status: string;
  camera_id?: number | null;
  camera_name?: string | null;
  crop_path?: string | null;
  snapshot_path?: string | null;
  plate_crop?: string | null;
  plate_crop_original?: string | null;
  snapshot_image?: string | null;
  second_opinions?: Array<{
    model: string;
    plate?: string | null;
    raw?: string | null;
    confidence?: number | null;
  }>;
  timestamp: string;
}

interface GroupInfo {
  name: string;
  slug: string;
}

type DisplaySocketMessage =
  | ({ type: 'display_preview'; preview_id: string; camera_id: number; crop_path: string; timestamp: string })
  | ({ type: 'display_result'; preview_id?: string | null; id: number; plate: string; confidence: number; detection_status: string; camera_id?: number | null; crop_path?: string | null; timestamp: string })
  | (DisplayEvent & { type?: undefined });

const eventKey = (event: DisplayEvent) => event.preview_id ? `preview:${event.preview_id}` : `read:${event.id}`;

const mergeDisplayEvents = (current: DisplayEvent[], incoming: DisplayEvent[]) => {
  const finalEvents = incoming.map((event) => ({ ...event, display_status: 'FINAL' as const }));
  const pending = current.filter((event) => event.display_status === 'PROCESSING' && !finalEvents.some((final) =>
    (final.preview_id && final.preview_id === event.preview_id) ||
    (final.crop_path && final.crop_path === event.crop_path),
  ));
  return [...finalEvents, ...pending].slice(0, 40);
};

const upsertDisplayEvent = (current: DisplayEvent[], incoming: DisplayEvent) => {
  const previewIndex = incoming.preview_id
    ? current.findIndex((event) => event.preview_id === incoming.preview_id)
    : -1;
  const idIndex = incoming.id == null ? -1 : current.findIndex((event) => event.id === incoming.id);
  const index = previewIndex >= 0 ? previewIndex : idIndex;
  const existing = index >= 0 ? current[index] : undefined;
  const merged = {
    ...existing,
    ...incoming,
    crop_path: incoming.crop_path ?? existing?.crop_path,
  };
  return [merged, ...current.filter((_, itemIndex) => itemIndex !== index)].slice(0, 40);
};

function CropFrame({
  image,
  imageUrl,
  compact = false,
}: {
  image: string;
  imageUrl: (filename: string) => string;
  compact?: boolean;
}) {
  const source = imageUrl(image.split('/').pop() ?? image);
  return (
    <div className={`relative overflow-hidden rounded-xl border border-slate-700 bg-black ${compact ? 'h-20 sm:h-24' : 'aspect-[3/1] min-h-32'}`}>
      <img src={source} aria-hidden className="absolute inset-0 h-full w-full scale-110 object-cover opacity-25 blur-xl" />
      <img
        className="relative z-10 h-full w-full object-contain"
        src={source}
        alt="Crop awal plat"
      />
      <span className="absolute bottom-1 left-1/2 z-20 -translate-x-1/2 rounded bg-black/65 px-2 py-0.5 text-[10px] uppercase tracking-wider text-slate-300">
        {compact ? 'Crop' : 'Crop awal'}
      </span>
    </div>
  );
}

function StatusPill({ event, processing }: { event: DisplayEvent; processing: boolean }) {
  return (
    <span className={`inline-flex rounded-full px-3 py-1 text-xs font-semibold ${processing ? 'bg-sky-500/20 text-sky-300' : event.detection_status === 'CONFIRMED' ? 'bg-emerald-500/20 text-emerald-300' : 'bg-amber-500/20 text-amber-300'}`}>
      {processing ? 'Sedang membaca…' : event.detection_status === 'CONFIRMED' ? 'Pembacaan sesuai' : 'Perlu dicek operator'}
    </span>
  );
}

function Suggestions({
  event,
  copiedKey,
  copyPlate,
  compact = false,
}: {
  event: DisplayEvent;
  copiedKey: string | null;
  copyPlate: (key: string, plate: string) => Promise<void>;
  compact?: boolean;
}) {
  if (!event.second_opinions?.length) return null;
  if (compact) {
    return (
      <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs">
        <span className="font-semibold text-sky-300">Saran:</span>
        {event.second_opinions.slice(0, 2).map((suggestion, index) => {
          const value = suggestion.plate ?? suggestion.raw ?? '?';
          const key = `suggestion-${event.id ?? event.preview_id ?? 'event'}-${index}`;
          return (
            <span key={`${suggestion.model}-${value}-${index}`} className="inline-flex items-center gap-1">
              <span className="font-mono font-bold text-sky-100">{value}</span>
              {suggestion.confidence != null && <span className="text-sky-300">{(suggestion.confidence * 100).toLocaleString('id-ID', { maximumFractionDigits: 0 })}%</span>}
              <button type="button" className="rounded border border-sky-400/40 px-1 py-0.5 text-[10px] text-sky-200 hover:bg-sky-900/50" onClick={() => void copyPlate(key, value)}>
                {copiedKey === key ? 'Tersalin' : 'Salin'}
              </button>
            </span>
          );
        })}
      </div>
    );
  }
  return (
    <div className="mt-4 rounded-xl border border-sky-400/30 bg-sky-950/30 p-3">
      <div className="text-[10px] font-semibold uppercase tracking-wider text-sky-300">Saran FastALPR</div>
      <div className="mt-1 flex flex-wrap items-center gap-x-2.5 gap-y-1">
        {event.second_opinions.slice(0, 3).map((suggestion, index) => {
          const value = suggestion.plate ?? suggestion.raw ?? '?';
          const key = `suggestion-${event.id ?? event.preview_id ?? 'event'}-${index}`;
          return (
            <div key={`${suggestion.model}-${value}-${index}`} className="flex items-center gap-1.5">
              <span className="text-lg font-black tracking-wider text-white">{value}</span>
              {suggestion.confidence != null && (
                <span className="text-xs font-semibold text-sky-200">{(suggestion.confidence * 100).toLocaleString('id-ID', { maximumFractionDigits: 0 })}%</span>
              )}
              <button
                type="button"
                className="rounded border border-sky-400/40 px-1.5 py-0.5 text-[10px] text-sky-200 hover:bg-sky-900/50"
                onClick={() => void copyPlate(key, value)}
              >
                {copiedKey === key ? 'Tersalin' : 'Salin'}
              </button>
            </div>
          );
        })}
      </div>
    </div>
  );
}

function DisplayEventCard({
  event,
  index,
  imageUrl,
  formatDateTime,
  copiedKey,
  copyPlate,
}: {
  event: DisplayEvent;
  index: number;
  imageUrl: (filename: string) => string;
  formatDateTime: (value: string) => string;
  copiedKey: string | null;
  copyPlate: (key: string, plate: string) => Promise<void>;
}) {
  const featured = getDisplayEventLayout(index) === 'featured';
  const processing = event.display_status === 'PROCESSING';
  const image = event.crop_path;
  const currentKey = `current-${eventKey(event)}`;
  const camera = event.camera_name ?? `Kamera ${event.camera_id ?? '-'}`;

  if (featured) {
    return (
      <article className="flex flex-col gap-3 rounded-2xl border border-sky-400/30 bg-slate-900 p-3 shadow-lg sm:p-4">
        <header className="flex items-start justify-between gap-3 border-b border-slate-800 pb-3">
          <div>
            <div className="text-[10px] font-semibold uppercase tracking-[0.18em] text-sky-300">Transaksi terbaru</div>
            <div className="mt-1 text-sm font-semibold text-slate-200">{camera}</div>
          </div>
          <time className="shrink-0 text-right text-xs text-slate-400">{formatDateTime(event.timestamp)}</time>
        </header>
        <div className="grid gap-3 md:grid-cols-[minmax(0,1.15fr)_minmax(250px,0.85fr)]">
          {image ? <CropFrame image={image} imageUrl={imageUrl} /> : <div className="flex min-h-32 items-center justify-center rounded-xl border border-dashed border-slate-700 text-sm text-slate-500">Crop belum tersedia</div>}
          <div className="flex min-w-0 flex-col rounded-xl border border-slate-700 bg-slate-950/60 p-3 sm:p-4">
            <div className="text-[10px] font-semibold uppercase tracking-[0.18em] text-slate-500">Bacaan utama</div>
            <div className="mt-2 flex min-h-16 flex-wrap items-center gap-2">
              {event.plate ? <PlateBadge plate={event.plate} size="lg" /> : <span className="text-2xl font-black tracking-widest text-slate-300">Membaca…</span>}
              {event.plate && (
                <button type="button" className="rounded border border-slate-600 px-2 py-1 text-xs text-slate-300 hover:bg-slate-800" onClick={() => void copyPlate(currentKey, event.plate!)}>
                  {copiedKey === currentKey ? 'Tersalin' : 'Salin'}
                </button>
              )}
            </div>
            <div className="mt-3"><StatusPill event={event} processing={processing} /></div>
            <div className="mt-2 text-sm text-slate-400">Keyakinan: <strong className="text-slate-200">{processing ? 'Menunggu OCR…' : `${(event.confidence * 100).toLocaleString('id-ID', { maximumFractionDigits: 1 })}%`}</strong></div>
            <Suggestions event={event} copiedKey={copiedKey} copyPlate={copyPlate} />
          </div>
        </div>
      </article>
    );
  }

  return (
    <article className="rounded-xl border border-slate-800 bg-slate-900/80 p-2.5 sm:p-3">
      <div className="grid items-center gap-3 sm:grid-cols-[150px_minmax(0,1fr)_auto]">
        {image ? <CropFrame image={image} imageUrl={imageUrl} compact /> : <div className="flex h-20 items-center justify-center rounded-xl border border-dashed border-slate-700 text-xs text-slate-600">Tanpa crop</div>}
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <span className="truncate font-mono text-xl font-black tracking-widest text-white">{event.plate ?? 'Membaca…'}</span>
            {event.plate && <button type="button" className="rounded border border-slate-700 px-1.5 py-0.5 text-[10px] text-slate-400 hover:bg-slate-800" onClick={() => void copyPlate(currentKey, event.plate!)}>{copiedKey === currentKey ? 'Tersalin' : 'Salin'}</button>}
            <StatusPill event={event} processing={processing} />
          </div>
          <div className="mt-1 text-xs text-slate-400">{camera} · {formatDateTime(event.timestamp)} · {processing ? 'Menunggu OCR…' : `${(event.confidence * 100).toLocaleString('id-ID', { maximumFractionDigits: 0 })}%`}</div>
          <Suggestions event={event} copiedKey={copiedKey} copyPlate={copyPlate} compact />
        </div>
        <div className="hidden text-right text-xs font-semibold uppercase tracking-wider text-slate-500 sm:block">Riwayat</div>
      </div>
    </article>
  );
}

export default function CameraGroupDisplay() {
  const slug = window.location.pathname.split('/').filter(Boolean).at(-1) ?? '';
  const token = new URLSearchParams(window.location.search).get('token') ?? '';
  const [group, setGroup] = useState<GroupInfo | null>(null);
  const [events, setEvents] = useState<DisplayEvent[]>([]);
  const [connection, setConnection] = useState('connecting');
  const [now, setNow] = useState(() => new Date());
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  const imageUrl = useMemo(() => (filename: string) =>
    `/api/display/groups/${encodeURIComponent(slug)}/image/${encodeURIComponent(filename)}?token=${encodeURIComponent(token)}`,
    [slug, token]);
  const formatDateTime = (value: string) => new Intl.DateTimeFormat('id-ID', {
    dateStyle: 'long',
    timeStyle: 'medium',
  }).format(new Date(value));
  const connectionState = getDisplayConnectionState(connection);
  const ConnectionIcon = connectionState.tone === 'live'
    ? Radio
    : connectionState.tone === 'warning'
      ? RefreshCw
      : WifiOff;

  useEffect(() => {
    const timer = window.setInterval(() => setNow(new Date()), 1000);
    return () => window.clearInterval(timer);
  }, []);

  const copyPlate = async (key: string, plate: string) => {
    await navigator.clipboard.writeText(plate);
    setCopiedKey(key);
    window.setTimeout(() => setCopiedKey(null), 1500);
  };

  useEffect(() => {
    if (!slug || !token) {
      setConnection('invalid URL');
      return;
    }
    let stopped = false;
    let socket: WebSocket | undefined;
    let retry: number | undefined;
    const load = async () => {
      const base = `/api/display/groups/${encodeURIComponent(slug)}`;
      const response = await fetch(`${base}/events?token=${encodeURIComponent(token)}&limit=40`);
      if (!response.ok) throw new Error('URL display tidak valid');
      const infoResponse = await fetch(`${base}?token=${encodeURIComponent(token)}`);
      if (!infoResponse.ok) throw new Error('Grup tidak tersedia');
      const loadedEvents = await response.json() as DisplayEvent[];
      const loadedGroup = await infoResponse.json() as GroupInfo;
      if (!stopped) {
        setEvents((current) => mergeDisplayEvents(current, loadedEvents));
        setGroup(loadedGroup);
      }
    };
    const connect = () => {
      if (stopped) return;
      setConnection('connecting');
      const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
      socket = new WebSocket(`${protocol}//${window.location.host}/api/ws?group=${encodeURIComponent(slug)}&group_token=${encodeURIComponent(token)}`);
      socket.onopen = () => setConnection('connected');
      socket.onmessage = (message) => {
        const raw = JSON.parse(message.data) as DisplaySocketMessage;
        if (!raw.timestamp) return;
        if (raw.type === 'display_preview') {
          setEvents((current) => upsertDisplayEvent(current, {
            preview_id: raw.preview_id,
            display_status: 'PROCESSING',
            plate: null,
            confidence: 0,
            detection_status: 'PROCESSING',
            camera_id: raw.camera_id,
            crop_path: raw.crop_path,
            timestamp: raw.timestamp,
            second_opinions: [],
          }));
          return;
        }
        if (raw.type === 'display_result') {
          setEvents((current) => upsertDisplayEvent(current, {
            preview_id: raw.preview_id,
            id: raw.id,
            display_status: 'FINAL',
            plate: raw.plate,
            confidence: raw.confidence,
            detection_status: raw.detection_status,
            camera_id: raw.camera_id,
            crop_path: raw.crop_path,
            timestamp: raw.timestamp,
            second_opinions: [],
          }));
          return;
        }
        if (!raw.plate) return;
        setEvents((current) => upsertDisplayEvent(current, {
          ...raw,
          display_status: 'FINAL',
          crop_path: raw.crop_path ?? raw.plate_crop_original ?? raw.plate_crop,
          snapshot_path: raw.snapshot_path ?? raw.snapshot_image,
        }));
      };
      socket.onclose = () => {
        if (stopped) return;
        setConnection('reconnecting');
        retry = window.setTimeout(connect, 2000);
      };
      socket.onerror = () => socket?.close();
    };
    load().then(connect).catch(() => setConnection('invalid URL'));
    const refresh = window.setInterval(() => {
      void load().catch(() => setConnection('invalid URL'));
    }, 5000);
    return () => {
      stopped = true;
      window.clearInterval(refresh);
      if (retry) window.clearTimeout(retry);
      socket?.close();
    };
  }, [slug, token]);

  useEffect(() => {
    const timer = window.setInterval(() => {
      const cutoff = Date.now() - 60_000;
      setEvents((current) => current.filter((event) => event.display_status !== 'PROCESSING' || new Date(event.timestamp).getTime() >= cutoff));
    }, 5000);
    return () => window.clearInterval(timer);
  }, []);

  return (
    <main className="min-h-screen bg-slate-950 p-4 text-slate-100 sm:p-8">
      <div className="mx-auto flex max-w-4xl flex-col gap-4">
        <header className="flex items-center justify-between gap-4 border-b border-slate-800 pb-4">
          <div className="min-w-0">
            <p className="text-xs uppercase tracking-widest text-slate-500">ALPR display</p>
            <h1 className="truncate text-2xl font-bold">{group?.name ?? 'Camera group'}</h1>
          </div>
          <div className="flex shrink-0 flex-col items-end gap-2">
            <time dateTime={now.toISOString()} className="whitespace-nowrap text-xs font-medium text-slate-300">
              {formatDisplayClock(now)}
            </time>
            <span
              role="status"
              aria-live="polite"
              className={`inline-flex items-center gap-1.5 rounded-full border px-3 py-1 text-xs font-semibold ${
                connectionState.tone === 'live'
                  ? 'border-emerald-500/40 bg-emerald-500/15 text-emerald-300'
                  : connectionState.tone === 'warning'
                    ? 'border-amber-500/40 bg-amber-500/15 text-amber-300'
                    : 'border-red-500/40 bg-red-500/15 text-red-300'
              }`}
            >
              <ConnectionIcon size={14} className={connectionState.tone === 'warning' ? 'animate-spin' : undefined} />
              {connectionState.label}
            </span>
          </div>
        </header>
        <section className="flex flex-col gap-3">
          {events.map((event, index) => (
            <DisplayEventCard
              key={eventKey(event)}
              event={event}
              index={index}
              imageUrl={imageUrl}
              formatDateTime={formatDateTime}
              copiedKey={copiedKey}
              copyPlate={copyPlate}
            />
          ))}
          {events.length === 0 && <div className="rounded-2xl border border-dashed border-slate-800 p-10 text-center text-slate-500">Belum ada transaksi.</div>}
        </section>
      </div>
    </main>
  );
}
