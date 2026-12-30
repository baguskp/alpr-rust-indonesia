import { useCallback, useEffect, useMemo, useState } from 'react';
import { Activity, ArrowDownToLine, ArrowUpFromLine, Car, WifiOff } from 'lucide-react';

import { fetchTrafficDisplay, type TrafficDisplaySummary } from '@/lib/traffic-display';
import { trafficClassLabel, trafficDisplayWebSocketPath } from '@/lib/traffic-display-utils';
import { formatDisplayClock, getDisplayConnectionState } from './display-header-utils';

const formatNumber = (value: number) => new Intl.NumberFormat('id-ID', { maximumFractionDigits: 2 }).format(value);

export default function TrafficDisplay() {
  const slug = decodeURIComponent(window.location.pathname.split('/').filter(Boolean).at(-1) ?? '');
  const token = new URLSearchParams(window.location.search).get('token') ?? '';
  const [summary, setSummary] = useState<TrafficDisplaySummary | null>(null);
  const [connection, setConnection] = useState('connecting');
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState(() => new Date());

  const load = useCallback(async () => {
    if (!slug || !token) {
      setConnection('invalid URL');
      setError('URL display traffic tidak lengkap.');
      return;
    }
    try {
      const value = await fetchTrafficDisplay(slug, token);
      setSummary(value);
      setError(null);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Gagal memuat traffic.');
    }
  }, [slug, token]);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 5000);
    return () => window.clearInterval(timer);
  }, [load]);

  useEffect(() => {
    const timer = window.setInterval(() => setNow(new Date()), 1000);
    return () => window.clearInterval(timer);
  }, []);

  useEffect(() => {
    if (!slug || !token) return;
    let stopped = false;
    let socket: WebSocket | undefined;
    let retryTimer: number | undefined;
    let retryCount = 0;

    const scheduleReconnect = () => {
      if (stopped) return;
      setConnection('reconnecting');
      retryTimer = window.setTimeout(connect, Math.min(1000 * 2 ** retryCount, 10000));
      retryCount += 1;
    };
    const connect = () => {
      if (stopped) return;
      setConnection('connecting');
      const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
      socket = new WebSocket(`${protocol}//${window.location.host}${trafficDisplayWebSocketPath(slug, token)}`);
      socket.onopen = () => {
        if (stopped) return;
        retryCount = 0;
        setConnection('connected');
      };
      socket.onmessage = (event) => {
        try {
          const message = JSON.parse(event.data) as { type?: string };
          if (message.type === 'traffic_crossing') void load();
        } catch {
          // Polling remains authoritative if a malformed realtime message arrives.
        }
      };
      socket.onclose = scheduleReconnect;
      socket.onerror = () => setConnection('reconnecting');
    };

    connect();
    return () => {
      stopped = true;
      if (retryTimer) window.clearTimeout(retryTimer);
      socket?.close();
    };
  }, [load, slug, token]);

  const connectionState = getDisplayConnectionState(connection);
  const classRows = useMemo(
    () => [...(summary?.vehicle_classes ?? [])].sort((a, b) => b.total - a.total),
    [summary?.vehicle_classes],
  );

  if (!summary) {
    return (
      <main className="flex min-h-screen items-center justify-center bg-slate-950 p-6 text-slate-100">
        <section className="w-full max-w-md rounded-2xl border border-slate-800 bg-slate-900 p-6 text-center shadow-xl">
          <WifiOff className="mx-auto mb-3 h-8 w-8 text-amber-400" />
          <h1 className="text-xl font-bold">Display traffic</h1>
          <p className="mt-2 text-sm text-slate-400">{error ?? 'Memuat data traffic…'}</p>
        </section>
      </main>
    );
  }

  return (
    <main className="min-h-screen bg-slate-950 p-4 text-slate-100 sm:p-6 lg:p-8">
      <div className="mx-auto max-w-7xl space-y-5">
        <header className="flex flex-col gap-3 border-b border-slate-800 pb-5 sm:flex-row sm:items-end sm:justify-between">
          <div>
            <p className="text-xs font-semibold uppercase tracking-[0.2em] text-sky-400">Monitor traffic</p>
            <h1 className="mt-1 text-2xl font-black tracking-tight sm:text-4xl">{summary.group_name}</h1>
            <p className="mt-1 text-sm text-slate-400">Ringkasan kendaraan pada pintu ini · {formatDisplayClock(now)}</p>
          </div>
          <div className="inline-flex items-center gap-2 self-start rounded-full border border-slate-700 px-3 py-1.5 text-xs font-semibold sm:self-auto">
            {connectionState.tone === 'live' ? <Activity className="h-3.5 w-3.5 text-emerald-400" /> : <WifiOff className="h-3.5 w-3.5 text-amber-400" />}
            <span className={connectionState.tone === 'live' ? 'text-emerald-300' : 'text-amber-300'}>{connectionState.label}</span>
          </div>
        </header>

        {error && <p className="rounded-lg border border-amber-500/30 bg-amber-950/30 px-3 py-2 text-sm text-amber-200">{error} Polling akan mencoba lagi.</p>}

        <section className="grid gap-4 md:grid-cols-3">
          <MetricCard title="Kendaraan di dalam" value={formatNumber(summary.current_balance)} icon={<Car className="h-5 w-5" />} tone="sky" />
          <MetricCard title="Masuk hari ini" value={formatNumber(summary.entries)} icon={<ArrowDownToLine className="h-5 w-5" />} tone="emerald" />
          <MetricCard title="Keluar hari ini" value={formatNumber(summary.exits)} icon={<ArrowUpFromLine className="h-5 w-5" />} tone="amber" />
        </section>

        <section className="grid gap-4 lg:grid-cols-[1.1fr_0.9fr]">
          <DisplayCard title="Jenis kendaraan">
            {classRows.length ? (
              <div className="grid gap-2 sm:grid-cols-2">
                {classRows.map((row) => (
                  <div key={row.vehicle_class} className="rounded-xl border border-slate-800 bg-slate-950/60 p-3">
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-semibold">{trafficClassLabel(row.vehicle_class)}</span>
                      <span className="text-lg font-black">{formatNumber(row.total)}</span>
                    </div>
                    <div className="mt-2 flex justify-between text-xs text-slate-400">
                      <span>Masuk {formatNumber(row.entries)}</span>
                      <span>Keluar {formatNumber(row.exits)}</span>
                    </div>
                  </div>
                ))}
              </div>
            ) : <EmptyState text="Belum ada data kendaraan hari ini." />}
          </DisplayCard>

          <DisplayCard title="Per kamera">
            {summary.cameras.length ? (
              <div className="space-y-2">
                {summary.cameras.map((camera) => (
                  <div key={camera.camera_id ?? camera.camera_name} className="flex items-center justify-between gap-3 rounded-xl border border-slate-800 bg-slate-950/60 px-3 py-2.5">
                    <span className="min-w-0 truncate font-medium">{camera.camera_name ?? 'Kamera'}</span>
                    <span className="shrink-0 text-sm text-slate-300">{formatNumber(camera.total)} <span className="text-slate-500">({formatNumber(camera.entries)} / {formatNumber(camera.exits)})</span></span>
                  </div>
                ))}
              </div>
            ) : <EmptyState text="Belum ada crossing hari ini." />}
          </DisplayCard>
        </section>

        <footer className="flex flex-wrap items-center justify-between gap-2 text-xs text-slate-500">
          <span>Masuk +{formatNumber(summary.entries)} · Keluar −{formatNumber(summary.exits)} · Total {formatNumber(summary.total)}</span>
          <span>Data diperbarui otomatis</span>
        </footer>
      </div>
    </main>
  );
}

function MetricCard({ title, value, icon, tone }: { title: string; value: string; icon: React.ReactNode; tone: 'sky' | 'emerald' | 'amber' }) {
  const colors = { sky: 'border-sky-500/30 text-sky-300', emerald: 'border-emerald-500/30 text-emerald-300', amber: 'border-amber-500/30 text-amber-300' };
  return <div className={`rounded-2xl border bg-slate-900/80 p-5 shadow-lg ${colors[tone]}`}><div className="flex items-center gap-2 text-sm font-semibold">{icon}{title}</div><div className="mt-3 text-4xl font-black tracking-tight text-white">{value}</div></div>;
}

function DisplayCard({ title, children }: { title: string; children: React.ReactNode }) {
  return <section className="rounded-2xl border border-slate-800 bg-slate-900/80 p-4 shadow-lg sm:p-5"><h2 className="mb-3 text-lg font-bold">{title}</h2>{children}</section>;
}

function EmptyState({ text }: { text: string }) {
  return <div className="rounded-xl border border-dashed border-slate-700 px-3 py-8 text-center text-sm text-slate-500">{text}</div>;
}
