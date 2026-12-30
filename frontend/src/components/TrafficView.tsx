import { useMemo, useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { AlertCircle, ArrowDownToLine, ArrowUpFromLine, Loader2, Plus, RefreshCw } from 'lucide-react';

import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Badge } from '@/components/ui/badge';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { useAuthStore } from '@/src/store/useAuthStore';
import { useCameras } from '@/lib/cameras';
import {
  trafficApi,
  useTrafficCrossings,
  useTrafficSummary,
  type TrafficAdjustmentPayload,
} from '@/lib/traffic';
import { canAdjustTraffic, effectiveVehicleClass, trafficDirectionLabel } from '@/lib/traffic-utils';
import { getErrorMessage } from '@/src/main';

const today = () => new Date().toISOString().slice(0, 10);
const formatNumber = (value: number) => new Intl.NumberFormat('id-ID').format(value);
const formatBalance = (value: number) => new Intl.NumberFormat('id-ID', { maximumFractionDigits: 2 }).format(value);
const formatDateTime = (value: string) => new Date(value).toLocaleString('id-ID');
const classLabel = (value: string) => ({
  motorcycle: 'Motor',
  car: 'Mobil',
  truck: 'Truk',
  bus: 'Bus',
}[value] ?? value);

export default function TrafficView() {
  const role = useAuthStore((state) => state.role);
  const isAdmin = canAdjustTraffic(role);
  const queryClient = useQueryClient();
  const { data: cameras } = useCameras();
  const [from, setFrom] = useState(today);
  const [to, setTo] = useState(today);
  const [cameraId, setCameraId] = useState('');
  const [adjustment, setAdjustment] = useState<TrafficAdjustmentPayload>({
    amount: 0,
    kind: 'correction',
    reason: '',
    effective_at: new Date().toISOString().slice(0, 16),
  });
  const [formError, setFormError] = useState<string | null>(null);

  const params = useMemo(() => ({
    from: from || undefined,
    to: to || undefined,
    camera_id: cameraId ? Number(cameraId) : undefined,
  }), [from, to, cameraId]);
  const crossingsParams = useMemo(() => ({ ...params, limit: 100 }), [params]);

  const summary = useTrafficSummary(params);
  const crossings = useTrafficCrossings(crossingsParams);
  const adjustmentMutation = useMutation({
    mutationFn: (payload: TrafficAdjustmentPayload) => trafficApi.adjust(payload),
    onSuccess: () => {
      setAdjustment((current) => ({ ...current, reason: '' }));
      queryClient.invalidateQueries({ queryKey: ['traffic'] });
    },
  });

  const submitAdjustment = (event: React.FormEvent) => {
    event.preventDefault();
    setFormError(null);
    const reason = adjustment.reason.trim();
    if (!reason) {
      setFormError('Alasan wajib diisi.');
      return;
    }
    if (!Number.isFinite(adjustment.amount)) {
      setFormError('Nilai penyesuaian tidak valid.');
      return;
    }
    const effectiveAt = new Date(adjustment.effective_at);
    if (Number.isNaN(effectiveAt.getTime())) {
      setFormError('Waktu efektif tidak valid.');
      return;
    }
    const payload = { ...adjustment, reason, effective_at: effectiveAt.toISOString() };
    if (!window.confirm(`Simpan ${adjustment.kind === 'opening_balance' ? 'saldo awal' : 'koreksi'} sebesar ${formatBalance(adjustment.amount)}?`)) return;
    adjustmentMutation.mutate(payload);
  };

  const refresh = () => {
    void summary.refetch();
    void crossings.refetch();
  };

  return (
    <div className="space-y-4">
      <Card>
        <CardHeader className="pb-3">
          <div className="flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between">
            <div>
              <CardTitle>Traffic</CardTitle>
              <CardDescription>Ringkasan crossing kendaraan dari kamera Count/Both.</CardDescription>
            </div>
            <Button type="button" variant="outline" size="sm" onClick={refresh} disabled={summary.isFetching || crossings.isFetching}>
              <RefreshCw className={summary.isFetching || crossings.isFetching ? 'animate-spin' : ''} />
              Muat ulang
            </Button>
          </div>
        </CardHeader>
        <CardContent className="grid grid-cols-1 gap-3 sm:grid-cols-3">
          <div className="space-y-1.5">
            <Label htmlFor="trafficFrom">Dari</Label>
            <Input id="trafficFrom" type="date" value={from} onChange={(event) => setFrom(event.target.value)} />
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="trafficTo">Sampai</Label>
            <Input id="trafficTo" type="date" value={to} onChange={(event) => setTo(event.target.value)} />
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="trafficCamera">Kamera</Label>
            <select
              id="trafficCamera"
              value={cameraId}
              onChange={(event) => setCameraId(event.target.value)}
              className="flex h-8 w-full rounded-lg border border-input bg-background px-2.5 text-sm"
            >
              <option value="">Semua kamera</option>
              {cameras?.map((camera) => <option key={camera.id} value={camera.id}>{camera.name}</option>)}
            </select>
          </div>
        </CardContent>
      </Card>

      {summary.isError && (
        <div className="flex items-center gap-2 rounded-md border border-destructive/50 bg-destructive/10 p-3 text-sm text-destructive">
          <AlertCircle className="h-4 w-4" /> Gagal memuat ringkasan traffic.
        </div>
      )}

      <div className="grid grid-cols-2 gap-3 lg:grid-cols-5">
        <MetricCard title="Saldo area saat ini" value={summary.data ? formatBalance(summary.data.current_balance) : '—'} />
        <MetricCard title="Masuk periode" value={summary.data ? formatNumber(summary.data.entries) : '—'} icon={<ArrowDownToLine className="h-4 w-4 text-emerald-600" />} />
        <MetricCard title="Keluar periode" value={summary.data ? formatNumber(summary.data.exits) : '—'} icon={<ArrowUpFromLine className="h-4 w-4 text-amber-600" />} />
        <MetricCard title="Saldo awal" value={summary.data ? formatBalance(summary.data.opening_balance) : '—'} />
        <MetricCard title="Koreksi" value={summary.data ? formatBalance(summary.data.corrections) : '—'} />
      </div>

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <Card>
          <CardHeader><CardTitle className="text-base">Per kamera</CardTitle></CardHeader>
          <CardContent>
            <Table>
              <TableHeader><TableRow><TableHead>Kamera</TableHead><TableHead>Masuk</TableHead><TableHead>Keluar</TableHead><TableHead>Total</TableHead></TableRow></TableHeader>
              <TableBody>
                {summary.data?.cameras.length ? summary.data.cameras.map((camera) => (
                  <TableRow key={camera.camera_id ?? 'deleted'}>
                    <TableCell>{camera.camera_name ?? 'Kamera dihapus'}</TableCell>
                    <TableCell>{formatNumber(camera.entries)}</TableCell>
                    <TableCell>{formatNumber(camera.exits)}</TableCell>
                    <TableCell>{formatNumber(camera.total)}</TableCell>
                  </TableRow>
                )) : <EmptyRow colSpan={4} text="Belum ada crossing pada periode ini." />}
              </TableBody>
            </Table>
          </CardContent>
        </Card>
        <Card>
          <CardHeader><CardTitle className="text-base">Jenis kendaraan</CardTitle></CardHeader>
          <CardContent>
            <Table>
              <TableHeader><TableRow><TableHead>Jenis</TableHead><TableHead>Masuk</TableHead><TableHead>Keluar</TableHead><TableHead>Total</TableHead></TableRow></TableHeader>
              <TableBody>
                {summary.data?.vehicle_classes.length ? summary.data.vehicle_classes.map((vehicle) => (
                  <TableRow key={vehicle.vehicle_class}><TableCell>{classLabel(vehicle.vehicle_class)}</TableCell><TableCell>{formatNumber(vehicle.entries)}</TableCell><TableCell>{formatNumber(vehicle.exits)}</TableCell><TableCell>{formatNumber(vehicle.total)}</TableCell></TableRow>
                )) : <EmptyRow colSpan={4} text="Belum ada data kendaraan." />}
              </TableBody>
            </Table>
          </CardContent>
        </Card>
      </div>

      {isAdmin && (
        <Card>
          <CardHeader><CardTitle className="text-base">Penyesuaian saldo (Admin)</CardTitle><CardDescription>Perubahan dicatat sebagai audit dan tidak mengubah crossing lama.</CardDescription></CardHeader>
          <CardContent>
            <form onSubmit={submitAdjustment} className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-5">
              <div className="space-y-1.5"><Label htmlFor="trafficAdjustmentKind">Jenis</Label><select id="trafficAdjustmentKind" value={adjustment.kind} onChange={(event) => setAdjustment({ ...adjustment, kind: event.target.value as TrafficAdjustmentPayload['kind'] })} className="flex h-8 w-full rounded-lg border border-input bg-background px-2.5 text-sm"><option value="correction">Koreksi</option><option value="opening_balance">Saldo awal</option></select></div>
              <div className="space-y-1.5"><Label htmlFor="trafficAdjustmentAmount">Nilai</Label><Input id="trafficAdjustmentAmount" type="number" step="any" value={adjustment.amount} onChange={(event) => setAdjustment({ ...adjustment, amount: Number(event.target.value) })} /></div>
              <div className="space-y-1.5"><Label htmlFor="trafficAdjustmentAt">Waktu efektif</Label><Input id="trafficAdjustmentAt" type="datetime-local" value={adjustment.effective_at} onChange={(event) => setAdjustment({ ...adjustment, effective_at: event.target.value })} /></div>
              <div className="space-y-1.5 sm:col-span-2"><Label htmlFor="trafficAdjustmentReason">Alasan</Label><Input id="trafficAdjustmentReason" maxLength={500} value={adjustment.reason} onChange={(event) => setAdjustment({ ...adjustment, reason: event.target.value })} placeholder="Rekonsiliasi hitungan awal" /></div>
              <div className="sm:col-span-2 lg:col-span-5">
                {formError && <p className="mb-2 text-xs text-destructive">{formError}</p>}
                {adjustmentMutation.isError && <p className="mb-2 text-xs text-destructive">{getErrorMessage(adjustmentMutation.error)}</p>}
                <Button type="submit" disabled={adjustmentMutation.isPending}><Plus /> Simpan penyesuaian</Button>
              </div>
            </form>
          </CardContent>
        </Card>
      )}

      <Card>
        <CardHeader><CardTitle className="text-base">Crossing terbaru</CardTitle><CardDescription>{crossings.data ? `${formatNumber(crossings.data.total)} baris pada periode terpilih` : 'Memuat…'}</CardDescription></CardHeader>
        <CardContent>
          {crossings.isError ? <p className="text-sm text-destructive">Gagal memuat riwayat crossing.</p> : (
            <Table>
              <TableHeader><TableRow><TableHead>Waktu</TableHead><TableHead>Kamera</TableHead><TableHead>Arah</TableHead><TableHead>Jenis</TableHead><TableHead>Plat</TableHead><TableHead>Keyakinan</TableHead></TableRow></TableHeader>
              <TableBody>
                {crossings.isLoading ? <TableRow><TableCell colSpan={6}><span className="inline-flex items-center gap-2 text-muted-foreground"><Loader2 className="h-4 w-4 animate-spin" /> Memuat…</span></TableCell></TableRow> : crossings.data?.items.length ? crossings.data.items.map((crossing) => (
                  <TableRow key={crossing.id}>
                    <TableCell>{formatDateTime(crossing.occurred_at)}</TableCell>
                    <TableCell>{crossing.camera_name ?? 'Kamera dihapus'}</TableCell>
                    <TableCell><Badge variant={crossing.direction === 'entry' ? 'default' : 'secondary'}>{trafficDirectionLabel(crossing.direction)}</Badge></TableCell>
                    <TableCell>
                      {classLabel(effectiveVehicleClass(crossing.vehicle_class, crossing.corrected_vehicle_class))}
                      {crossing.corrected_vehicle_class && (
                        <span className="ml-1 text-[10px] text-muted-foreground">(koreksi)</span>
                      )}
                    </TableCell>
                    <TableCell className="font-medium">{crossing.plate || 'Tanpa plat'}</TableCell>
                    <TableCell>{Math.round(crossing.detector_confidence * 100)}%</TableCell>
                  </TableRow>
                )) : <EmptyRow colSpan={6} text="Belum ada crossing pada periode ini." />}
              </TableBody>
            </Table>
          )}
        </CardContent>
      </Card>
    </div>
  );
}

function MetricCard({ title, value, icon }: { title: string; value: string; icon?: React.ReactNode }) {
  return <Card><CardContent className="space-y-1 p-4"><p className="flex items-center gap-1.5 text-xs text-muted-foreground">{icon}{title}</p><p className="text-xl font-semibold tracking-tight">{value}</p></CardContent></Card>;
}

function EmptyRow({ colSpan, text }: { colSpan: number; text: string }) {
  return <TableRow><TableCell colSpan={colSpan} className="py-6 text-center text-muted-foreground">{text}</TableCell></TableRow>;
}
