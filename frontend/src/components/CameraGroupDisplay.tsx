import { useEffect, useMemo, useState } from 'react';

interface DisplayEvent {
  id: number;
  plate: string;
  confidence: number;
  detection_status: string;
  camera_id?: number | null;
  camera_name?: string | null;
  crop_path?: string | null;
  snapshot_path?: string | null;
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
      if (!stopped) {
        setEvents(await response.json());
        setGroup(await infoResponse.json());
      }
    };
    const connect = () => {
      if (stopped) return;
      setConnection('connecting');
      const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
      socket = new WebSocket(`${protocol}//${window.location.host}/api/ws?group=${encodeURIComponent(slug)}&group_token=${encodeURIComponent(token)}`);
      socket.onopen = () => setConnection('connected');
      socket.onmessage = (message) => {
        const raw = JSON.parse(message.data) as DisplayEvent & {
          plate_crop?: string | null;
          plate_crop_original?: string | null;
          snapshot_image?: string | null;
        };
        if (!raw.plate || !raw.timestamp) return;
        const event: DisplayEvent = {
          ...raw,
          id: raw.id ?? Date.now(),
          crop_path: raw.crop_path ?? raw.plate_crop_original ?? raw.plate_crop,
          snapshot_path: raw.snapshot_path ?? raw.snapshot_image,
        };
        setEvents((current) => current.some((item) => item.id === event.id)
          ? current
          : [event, ...current].slice(0, 40));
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
            return (
              <article key={event.id} className="flex flex-col gap-4 rounded-2xl border border-slate-800 bg-slate-900 p-4 shadow-lg sm:p-5">
                {image && (
                  <div className="w-full">
                    <img
                      className="h-44 w-full rounded-xl border border-slate-700 bg-black object-contain sm:h-52"
                      src={imageUrl(image.split('/').pop() ?? image)}
                      alt={`Crop awal plat ${event.plate}`}
                    />
                    <div className="mt-1 text-center text-[10px] uppercase tracking-wider text-slate-500">Crop awal</div>
                  </div>
                )}
                <div className="min-w-0">
                  <div className="grid gap-3 sm:grid-cols-2">
                    <div className="rounded-xl border border-slate-700 bg-slate-950/50 p-3">
                      <div className="text-[10px] font-semibold uppercase tracking-wider text-slate-500">Bacaan saat ini</div>
                      <div className="mt-1 flex flex-wrap items-center gap-2">
                        <span className="text-3xl font-black tracking-widest text-white">{event.plate}</span>
                        <button type="button" className="rounded border border-slate-600 px-2 py-1 text-xs text-slate-300 hover:bg-slate-800" onClick={() => void copyPlate(`current-${event.id}`, event.plate)}>
                          {copiedKey === `current-${event.id}` ? 'Tersalin' : 'Salin'}
                        </button>
                      </div>
                      <div className={`mt-2 inline-flex rounded-full px-3 py-1 text-xs font-semibold ${event.detection_status === 'CONFIRMED' ? 'bg-emerald-500/20 text-emerald-300' : 'bg-amber-500/20 text-amber-300'}`}>
                        {event.detection_status === 'CONFIRMED' ? 'Pembacaan sesuai' : 'Perlu dicek operator'}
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
                    <div className="text-sm text-slate-400 sm:col-span-2">Tingkat keyakinan pembacaan: <strong className="text-slate-200">{(event.confidence * 100).toLocaleString('id-ID', { maximumFractionDigits: 1 })}%</strong></div>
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
