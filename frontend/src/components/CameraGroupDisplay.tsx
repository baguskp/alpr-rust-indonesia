import { useEffect, useMemo, useState } from 'react';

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

export default function CameraGroupDisplay() {
  const slug = window.location.pathname.split('/').filter(Boolean).at(-1) ?? '';
  const token = new URLSearchParams(window.location.search).get('token') ?? '';
  const [group, setGroup] = useState<GroupInfo | null>(null);
  const [events, setEvents] = useState<DisplayEvent[]>([]);
  const [connection, setConnection] = useState('connecting');
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  const imageUrl = useMemo(() => (filename: string) =>
    `/api/display/groups/${encodeURIComponent(slug)}/image/${encodeURIComponent(filename)}?token=${encodeURIComponent(token)}`,
    [slug, token]);
  const formatDateTime = (value: string) => new Intl.DateTimeFormat('id-ID', {
    dateStyle: 'long',
    timeStyle: 'medium',
  }).format(new Date(value));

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
        <header className="flex items-center justify-between border-b border-slate-800 pb-4">
          <div>
            <p className="text-xs uppercase tracking-widest text-slate-500">ALPR display</p>
            <h1 className="text-2xl font-bold">{group?.name ?? 'Camera group'}</h1>
          </div>
          <span className="rounded-full border border-slate-700 px-3 py-1 text-xs text-slate-400">
            {connection === 'connected' ? 'Terhubung' : connection === 'reconnecting' ? 'Menghubungkan ulang…' : connection}
          </span>
        </header>
        <section className="flex flex-col gap-3">
          {events.map((event) => {
            const image = event.crop_path;
            const processing = event.display_status === 'PROCESSING';
            return (
              <article key={eventKey(event)} className="flex flex-col gap-4 rounded-2xl border border-slate-800 bg-slate-900 p-4 shadow-lg sm:p-5">
                {image && (
                  <div className="w-full">
                    <img
                      className="h-44 w-full rounded-xl border border-slate-700 bg-black object-contain sm:h-52"
                      src={imageUrl(image.split('/').pop() ?? image)}
                      alt={`Crop awal plat ${event.plate ?? 'yang sedang dibaca'}`}
                    />
                    <div className="mt-1 text-center text-[10px] uppercase tracking-wider text-slate-500">Crop awal</div>
                  </div>
                )}
                <div className="min-w-0">
                  <div className="grid gap-3 sm:grid-cols-2">
                    <div className="rounded-xl border border-slate-700 bg-slate-950/50 p-3">
                      <div className="text-[10px] font-semibold uppercase tracking-wider text-slate-500">Bacaan saat ini</div>
                      <div className="mt-1 flex flex-wrap items-center gap-2">
                        <span className="text-3xl font-black tracking-widest text-white">{event.plate ?? 'Membaca…'}</span>
                        {event.plate && <button type="button" className="rounded border border-slate-600 px-2 py-1 text-xs text-slate-300 hover:bg-slate-800" onClick={() => { if (event.plate) void copyPlate(`current-${eventKey(event)}`, event.plate); }}>
                          {copiedKey === `current-${eventKey(event)}` ? 'Tersalin' : 'Salin'}
                        </button>}
                      </div>
                      <div className={`mt-2 inline-flex rounded-full px-3 py-1 text-xs font-semibold ${processing ? 'bg-sky-500/20 text-sky-300' : event.detection_status === 'CONFIRMED' ? 'bg-emerald-500/20 text-emerald-300' : 'bg-amber-500/20 text-amber-300'}`}>
                        {processing ? 'Sedang membaca…' : event.detection_status === 'CONFIRMED' ? 'Pembacaan sesuai' : 'Perlu dicek operator'}
                      </div>
                    </div>
                    {event.second_opinions?.length ? (
                      <div className="rounded-xl border border-sky-400/30 bg-sky-950/30 p-3">
                        <div className="text-[10px] font-semibold uppercase tracking-wider text-sky-300">Saran pembanding</div>
                        {event.second_opinions.slice(0, 3).map((suggestion, index) => (
                          <div key={`${suggestion.model}-${suggestion.plate}-${index}`} className="mt-1 flex flex-wrap items-baseline gap-x-3">
                            <span className="text-2xl font-black tracking-widest text-white">{suggestion.plate ?? suggestion.raw ?? '?'}</span>
                            <button type="button" className="rounded border border-sky-400/40 px-2 py-1 text-xs text-sky-200 hover:bg-sky-900/50" onClick={() => void copyPlate(`suggestion-${event.id}-${index}`, suggestion.plate ?? suggestion.raw ?? '?')}>
                              {copiedKey === `suggestion-${event.id}-${index}` ? 'Tersalin' : 'Salin'}
                            </button>
                            {suggestion.confidence != null && <span className="text-lg font-semibold text-sky-200">{(suggestion.confidence * 100).toLocaleString('id-ID', { maximumFractionDigits: 0 })}%</span>}
                          </div>
                        ))}
                      </div>
                    ) : null}
                  </div>
                  <div className="mt-3 grid gap-1 text-sm text-slate-300 sm:grid-cols-2">
                    <div>Kamera: <strong>{event.camera_name ?? `Kamera ${event.camera_id ?? '-'}`}</strong></div>
                    <div className="text-2xl font-bold text-slate-100 sm:text-right">{formatDateTime(event.timestamp)}</div>
                    <div className="text-sm text-slate-400 sm:col-span-2">Tingkat keyakinan pembacaan: <strong className="text-slate-200">{processing ? 'Menunggu OCR…' : `${(event.confidence * 100).toLocaleString('id-ID', { maximumFractionDigits: 1 })}%`}</strong></div>
                  </div>
                </div>
              </article>
            );
          })}
          {events.length === 0 && <div className="rounded-2xl border border-dashed border-slate-800 p-10 text-center text-slate-500">Belum ada transaksi.</div>}
        </section>
      </div>
    </main>
  );
}
