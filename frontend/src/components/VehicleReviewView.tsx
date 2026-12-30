import { useMemo, useState } from 'react';
import { AlertCircle, CheckCircle2, Loader2, RefreshCw } from 'lucide-react';
import { useQueryClient } from '@tanstack/react-query';

import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import SnapshotImage from './SnapshotImage';
import VehicleReviewDialog from './VehicleReviewDialog';
import { useAuthStore } from '@/src/store/useAuthStore';
import { useCameras } from '@/lib/cameras';
import { useTrafficCrossings, type TrafficCrossing, type TrafficCrossingsParams } from '@/lib/traffic';
import { effectiveVehicleClass } from '@/lib/traffic-utils';

const today = () => new Date().toISOString().slice(0, 10);
const classLabel = (value: string) => ({
  motorcycle: 'Motor',
  car: 'Mobil',
  truck: 'Truk',
  bus: 'Bus',
}[value] ?? value);

type ReviewStatus = '' | 'unverified' | 'verified' | 'corrected' | 'unverifiable';

function reviewStatus(crossing: TrafficCrossing) {
  switch (crossing.verification_status?.toUpperCase()) {
    case 'VERIFIED':
      return { label: 'Benar', className: 'border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300', icon: <CheckCircle2 className="h-3.5 w-3.5" /> };
    case 'CORRECTED':
      return { label: `Dikoreksi · ${classLabel(crossing.effective_vehicle_class)}`, className: 'border-sky-500/30 bg-sky-500/10 text-sky-700 dark:text-sky-300', icon: <CheckCircle2 className="h-3.5 w-3.5" /> };
    case 'UNVERIFIABLE':
      return { label: 'Tidak dapat dinilai', className: 'border-border bg-muted/50 text-muted-foreground', icon: <AlertCircle className="h-3.5 w-3.5" /> };
    default:
      return { label: 'Belum diverifikasi', className: 'border-amber-500/30 bg-amber-500/10 text-amber-700 dark:text-amber-300', icon: <AlertCircle className="h-3.5 w-3.5" /> };
  }
}

export default function VehicleReviewView() {
  const canReview = useAuthStore((state) => state.isOperator);
  const queryClient = useQueryClient();
  const { data: cameras } = useCameras();
  const [from, setFrom] = useState(today);
  const [to, setTo] = useState(today);
  const [cameraId, setCameraId] = useState('');
  const [vehicleClass, setVehicleClass] = useState('');
  const [status, setStatus] = useState<ReviewStatus>('unverified');
  const [selected, setSelected] = useState<TrafficCrossing | null>(null);

  const params = useMemo<TrafficCrossingsParams>(() => ({
    from: from || undefined,
    to: to || undefined,
    camera_id: cameraId ? Number(cameraId) : undefined,
    vehicle_class: vehicleClass || undefined,
    status: status || undefined,
    limit: 100,
  }), [from, to, cameraId, vehicleClass, status]);
  const crossings = useTrafficCrossings(params);
  const refresh = () => void crossings.refetch();
  const onDone = () => {
    void queryClient.invalidateQueries({ queryKey: ['traffic'] });
  };

  return (
    <div className="space-y-4">
      <Card>
        <CardHeader className="pb-3">
          <div className="flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between">
            <div>
              <CardTitle>Verifikasi Kendaraan</CardTitle>
              <CardDescription>Review jenis kendaraan untuk laporan dan bahan training. Plat tetap terpisah.</CardDescription>
            </div>
            <Button type="button" variant="outline" size="sm" onClick={refresh} disabled={crossings.isFetching}>
              <RefreshCw className={crossings.isFetching ? 'animate-spin' : ''} /> Muat ulang
            </Button>
          </div>
        </CardHeader>
        <CardContent className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-5">
          <div className="space-y-1.5"><Label htmlFor="vehicleReviewFrom">Dari</Label><Input id="vehicleReviewFrom" type="date" value={from} onChange={(event) => setFrom(event.target.value)} /></div>
          <div className="space-y-1.5"><Label htmlFor="vehicleReviewTo">Sampai</Label><Input id="vehicleReviewTo" type="date" value={to} onChange={(event) => setTo(event.target.value)} /></div>
          <div className="space-y-1.5"><Label htmlFor="vehicleReviewCamera">Kamera</Label><select id="vehicleReviewCamera" value={cameraId} onChange={(event) => setCameraId(event.target.value)} className="flex h-8 w-full rounded-lg border border-input bg-background px-2.5 text-sm"><option value="">Semua kamera</option>{cameras?.map((camera) => <option key={camera.id} value={camera.id}>{camera.name}</option>)}</select></div>
          <div className="space-y-1.5"><Label htmlFor="vehicleReviewClass">Jenis efektif</Label><select id="vehicleReviewClass" value={vehicleClass} onChange={(event) => setVehicleClass(event.target.value)} className="flex h-8 w-full rounded-lg border border-input bg-background px-2.5 text-sm"><option value="">Semua jenis</option><option value="motorcycle">Motor</option><option value="car">Mobil</option><option value="truck">Truk</option><option value="bus">Bus</option></select></div>
          <div className="space-y-1.5"><Label htmlFor="vehicleReviewStatus">Status</Label><select id="vehicleReviewStatus" value={status} onChange={(event) => setStatus(event.target.value as ReviewStatus)} className="flex h-8 w-full rounded-lg border border-input bg-background px-2.5 text-sm"><option value="">Semua status</option><option value="unverified">Belum diverifikasi</option><option value="verified">Sudah benar</option><option value="corrected">Sudah dikoreksi</option><option value="unverifiable">Tidak dapat dinilai</option></select></div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader><CardTitle className="text-base">Antrian review</CardTitle><CardDescription>{crossings.data ? `${crossings.data.total} crossing` : 'Memuat…'}</CardDescription></CardHeader>
        <CardContent>
          {crossings.isError ? <p className="text-sm text-destructive">Gagal memuat antrian verifikasi kendaraan.</p> : (
            <Table>
              <TableHeader><TableRow><TableHead>Evidence</TableHead><TableHead>Waktu</TableHead><TableHead>Kamera</TableHead><TableHead>Plat</TableHead><TableHead>Detektor</TableHead><TableHead>Jenis dipakai</TableHead><TableHead>Status</TableHead><TableHead /></TableRow></TableHeader>
              <TableBody>
                {crossings.isLoading ? <TableRow><TableCell colSpan={8}><span className="inline-flex items-center gap-2 text-muted-foreground"><Loader2 className="h-4 w-4 animate-spin" /> Memuat…</span></TableCell></TableRow> : crossings.data?.items.length ? crossings.data.items.map((crossing) => {
                  const statusInfo = reviewStatus(crossing);
                  return (
                    <TableRow key={crossing.id}>
                      <TableCell><SnapshotImage snapshotImage={crossing.evidence_path} contain plate={crossing.plate} sizeClass="h-14 w-20" /></TableCell>
                      <TableCell className="whitespace-nowrap text-xs">{new Date(crossing.occurred_at).toLocaleString('id-ID')}</TableCell>
                      <TableCell>{crossing.camera_name ?? 'Kamera dihapus'}</TableCell>
                      <TableCell className="font-mono text-xs">{crossing.plate || '—'}</TableCell>
                      <TableCell>{classLabel(crossing.vehicle_class)}</TableCell>
                      <TableCell className="font-medium">{classLabel(effectiveVehicleClass(crossing.vehicle_class, crossing.corrected_vehicle_class))}</TableCell>
                      <TableCell><span className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] font-medium ${statusInfo.className}`}>{statusInfo.icon}{statusInfo.label}</span></TableCell>
                      <TableCell>{canReview && <Button type="button" variant="outline" size="sm" onClick={() => setSelected(crossing)}>{crossing.verification_status ? 'Periksa ulang' : 'Periksa'}</Button>}</TableCell>
                    </TableRow>
                  );
                }) : <TableRow><TableCell colSpan={8} className="py-8 text-center text-muted-foreground">Tidak ada crossing sesuai filter.</TableCell></TableRow>}
              </TableBody>
            </Table>
          )}
        </CardContent>
      </Card>

      {canReview && <VehicleReviewDialog crossing={selected} open={selected !== null} onOpenChange={(open) => { if (!open) setSelected(null); }} onDone={onDone} />}
    </div>
  );
}
