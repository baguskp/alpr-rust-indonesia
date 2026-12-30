import { useEffect, useMemo, useState } from 'react';
import { AlertCircle, CheckCircle2, Loader2, RefreshCw } from 'lucide-react';
import { useQueryClient } from '@tanstack/react-query';

import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import SnapshotImage from './SnapshotImage';
import VehicleReviewDialog from './VehicleReviewDialog';
import PaginationControls from './PaginationControls';
import { getErrorMessage } from '@/src/main';
import { useAuthStore } from '@/src/store/useAuthStore';
import { useCameras } from '@/lib/cameras';
import { trafficApi, useTrafficCrossings, type TrafficCrossing, type TrafficCrossingsParams } from '@/lib/traffic';
import { effectiveVehicleClass, vehicleReviewPayload } from '@/lib/traffic-utils';

const VEHICLE_CLASSES = ['motorcycle', 'car', 'truck', 'bus'] as const;
type VehicleClass = (typeof VEHICLE_CLASSES)[number];
type BatchTarget = VehicleClass | 'unverifiable';
type ReviewStatus = '' | 'unverified' | 'verified' | 'corrected' | 'unverifiable';

const EMPTY_CROSSINGS: TrafficCrossing[] = [];
const today = () => new Date().toISOString().slice(0, 10);
const classLabel = (value: string) => ({
  motorcycle: 'Motor',
  car: 'Mobil',
  truck: 'Truk',
  bus: 'Bus',
}[value] ?? value);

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
  const [page, setPage] = useState(1);
  const [perPage, setPerPage] = useState(25);
  const [selected, setSelected] = useState<TrafficCrossing | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<number>>(() => new Set());
  const [batchTarget, setBatchTarget] = useState<BatchTarget | null>(null);
  const [batchBusy, setBatchBusy] = useState(false);
  const [batchFeedback, setBatchFeedback] = useState<{ kind: 'success' | 'error'; text: string } | null>(null);

  const params = useMemo<TrafficCrossingsParams>(() => ({
    from: from || undefined,
    to: to || undefined,
    camera_id: cameraId ? Number(cameraId) : undefined,
    vehicle_class: vehicleClass || undefined,
    status: status || undefined,
    limit: perPage,
    offset: (page - 1) * perPage,
  }), [from, to, cameraId, vehicleClass, status, page, perPage]);
  const crossings = useTrafficCrossings(params);
  const items = crossings.data?.items ?? EMPTY_CROSSINGS;
  const total = crossings.data?.total ?? 0;
  const totalPages = Math.max(1, Math.ceil(total / perPage));
  const visibleIds = useMemo(() => new Set(items.map((crossing) => crossing.id)), [items]);
  const selectedCrossings = useMemo(
    () => items.filter((crossing) => selectedIds.has(crossing.id)),
    [items, selectedIds],
  );
  const allVisibleSelected = items.length > 0 && items.every((crossing) => selectedIds.has(crossing.id));

  useEffect(() => {
    setSelectedIds((previous) => {
      const next = new Set([...previous].filter((id) => visibleIds.has(id)));
      return next.size === previous.size ? previous : next;
    });
  }, [visibleIds]);

  useEffect(() => {
    setPage(1);
    setSelectedIds(new Set());
    setBatchTarget(null);
  }, [from, to, cameraId, vehicleClass, status, perPage]);

  const clearBatchSelection = () => {
    setSelectedIds(new Set());
    setBatchTarget(null);
  };
  const changePage = (nextPage: number) => {
    clearBatchSelection();
    setPage(nextPage);
  };
  const changePerPage = (nextPerPage: number) => {
    clearBatchSelection();
    setPerPage(nextPerPage);
    setPage(1);
  };
  const refresh = () => void crossings.refetch();
  const onDone = () => {
    void queryClient.invalidateQueries({ queryKey: ['traffic'] });
  };

  const toggleSelected = (id: number, checked: boolean) => {
    setSelectedIds((previous) => {
      const next = new Set(previous);
      if (checked) next.add(id);
      else next.delete(id);
      return next;
    });
    setBatchFeedback(null);
  };

  const toggleAllVisible = () => {
    setSelectedIds((previous) => {
      const next = new Set(previous);
      if (allVisibleSelected) items.forEach((crossing) => next.delete(crossing.id));
      else items.forEach((crossing) => next.add(crossing.id));
      return next;
    });
    setBatchFeedback(null);
  };

  const batchPreview = useMemo(() => {
    if (!batchTarget) return null;
    if (batchTarget === 'unverifiable') {
      return `${selectedCrossings.length} crossing akan ditandai tidak dapat dinilai.`;
    }
    const correct = selectedCrossings.filter((crossing) => crossing.vehicle_class === batchTarget).length;
    const corrected = selectedCrossings.length - correct;
    return `${correct} benar · ${corrected} koreksi menjadi ${classLabel(batchTarget)}.`;
  }, [batchTarget, selectedCrossings]);

  const applyBatch = async () => {
    if (!batchTarget || selectedCrossings.length === 0) return;
    setBatchBusy(true);
    setBatchFeedback(null);

    try {
      const results = await Promise.allSettled(selectedCrossings.map((crossing) => {
        const payload = batchTarget === 'unverifiable'
          ? { correct: false as const, verification_status: 'unverifiable' as const }
          : vehicleReviewPayload(crossing.vehicle_class, batchTarget);
        return trafficApi.verifyCrossing(crossing.id, payload);
      }));
      const failedIds = results.flatMap((result, index) => result.status === 'rejected' ? [selectedCrossings[index].id] : []);
      const successCount = results.length - failedIds.length;
      await queryClient.invalidateQueries({ queryKey: ['traffic'] });

      if (failedIds.length === 0) {
        setSelectedIds(new Set());
        setBatchTarget(null);
        setBatchFeedback({ kind: 'success', text: `${successCount} crossing berhasil diperbarui.` });
      } else {
        const firstError = results.find((result) => result.status === 'rejected');
        const detail = firstError?.status === 'rejected' ? getErrorMessage(firstError.reason) : '';
        setSelectedIds(new Set(failedIds));
        setBatchFeedback({
          kind: 'error',
          text: `${successCount} berhasil, ${failedIds.length} gagal.${detail ? ` ${detail}` : ''} Item gagal tetap dipilih.`,
        });
      }
    } catch (cause) {
      setBatchFeedback({ kind: 'error', text: getErrorMessage(cause) || 'Batch review gagal disimpan.' });
    } finally {
      setBatchBusy(false);
    }
  };

  return (
    <div className="space-y-4">
      <Card>
        <CardHeader className="pb-3">
          <div className="flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between">
            <div>
              <CardTitle>Verifikasi Kendaraan</CardTitle>
              <CardDescription>Review satu per satu atau pilih beberapa crossing untuk batch review. Plat tetap terpisah.</CardDescription>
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

      {canReview && selectedCrossings.length > 0 && (
        <Card className="border-primary/30 bg-primary/5">
          <CardContent className="space-y-4 p-4">
            <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
              <div>
                <p className="font-semibold">Batch review · {selectedCrossings.length} dipilih</p>
                <p className="text-xs text-muted-foreground">Pilih satu kelas untuk diterapkan ke semua crossing terpilih.</p>
              </div>
              <Button type="button" variant="ghost" size="sm" onClick={clearBatchSelection} disabled={batchBusy}>
                Batalkan pilihan
              </Button>
            </div>

            <div className="flex flex-wrap gap-2" role="radiogroup" aria-label="Jenis kendaraan batch">
              {VEHICLE_CLASSES.map((value) => (
                <button
                  key={value}
                  type="button"
                  role="radio"
                  aria-checked={batchTarget === value}
                  onClick={() => setBatchTarget(value)}
                  disabled={batchBusy}
                  className={`min-h-10 rounded-full border px-4 text-sm font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 ${batchTarget === value
                    ? 'border-primary bg-primary text-primary-foreground shadow-sm'
                    : 'border-border bg-background hover:bg-muted'
                    }`}
                >
                  {classLabel(value)}
                </button>
              ))}
              <button
                type="button"
                role="radio"
                aria-checked={batchTarget === 'unverifiable'}
                onClick={() => setBatchTarget('unverifiable')}
                disabled={batchBusy}
                className={`min-h-10 rounded-full border px-4 text-sm font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 ${batchTarget === 'unverifiable'
                  ? 'border-primary bg-primary text-primary-foreground shadow-sm'
                  : 'border-border bg-background hover:bg-muted'
                  }`}
              >
                Evidence tidak cukup
              </button>
            </div>

            <div className="flex flex-col gap-3 rounded-lg border bg-background/70 p-3 sm:flex-row sm:items-center sm:justify-between">
              <p className="text-sm text-muted-foreground">{batchPreview ?? 'Pilih pill untuk melihat hasil batch.'}</p>
              <Button type="button" onClick={() => void applyBatch()} disabled={!batchTarget || batchBusy} className="sm:min-w-44">
                {batchBusy && <Loader2 className="animate-spin" />}
                Terapkan ke {selectedCrossings.length}
              </Button>
            </div>
          </CardContent>
        </Card>
      )}

      {batchFeedback && (
        <div className={`rounded-lg border px-4 py-3 text-sm ${batchFeedback.kind === 'success' ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300' : 'border-destructive/30 bg-destructive/10 text-destructive'}`} role="status">
          {batchFeedback.text}
        </div>
      )}

      <Card>
        <CardHeader><CardTitle className="text-base">Antrian review</CardTitle><CardDescription>{crossings.data ? `${crossings.data.total} crossing` : 'Memuat…'}</CardDescription></CardHeader>
        <CardContent>
          {crossings.isError ? <p className="text-sm text-destructive">Gagal memuat antrian verifikasi kendaraan.</p> : (
            <Table>
              <TableHeader><TableRow>
                {canReview && <TableHead className="w-10"><input type="checkbox" checked={allVisibleSelected} onChange={toggleAllVisible} disabled={items.length === 0} aria-label="Pilih semua crossing yang terlihat" className="h-4 w-4 rounded border-input accent-primary" /></TableHead>}
                <TableHead>Evidence</TableHead><TableHead>Waktu</TableHead><TableHead>Kamera</TableHead><TableHead>Plat</TableHead><TableHead>Detektor</TableHead><TableHead>Jenis dipakai</TableHead><TableHead>Status</TableHead><TableHead />
              </TableRow></TableHeader>
              <TableBody>
                {crossings.isLoading ? <TableRow><TableCell colSpan={canReview ? 9 : 8}><span className="inline-flex items-center gap-2 text-muted-foreground"><Loader2 className="h-4 w-4 animate-spin" /> Memuat…</span></TableCell></TableRow> : items.length ? items.map((crossing) => {
                  const statusInfo = reviewStatus(crossing);
                  const isSelected = selectedIds.has(crossing.id);
                  return (
                    <TableRow key={crossing.id} className={isSelected ? 'bg-primary/5' : undefined}>
                      {canReview && <TableCell><input type="checkbox" checked={isSelected} onChange={(event) => toggleSelected(crossing.id, event.target.checked)} aria-label={`Pilih crossing ${crossing.id}`} className="h-4 w-4 rounded border-input accent-primary" /></TableCell>}
                      <TableCell><SnapshotImage snapshotImage={crossing.evidence_path} contain plate={crossing.plate} sizeClass="h-24 w-40" /></TableCell>
                      <TableCell className="whitespace-nowrap text-xs">{new Date(crossing.occurred_at).toLocaleString('id-ID')}</TableCell>
                      <TableCell>{crossing.camera_name ?? 'Kamera dihapus'}</TableCell>
                      <TableCell className="font-mono text-xs">{crossing.plate || '—'}</TableCell>
                      <TableCell>{classLabel(crossing.vehicle_class)}</TableCell>
                      <TableCell className="font-medium">{classLabel(effectiveVehicleClass(crossing.vehicle_class, crossing.corrected_vehicle_class))}</TableCell>
                      <TableCell><span className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] font-medium ${statusInfo.className}`}>{statusInfo.icon}{statusInfo.label}</span></TableCell>
                      <TableCell>{canReview && <Button type="button" variant="outline" size="sm" onClick={() => setSelected(crossing)}>{crossing.verification_status ? 'Periksa ulang' : 'Periksa'}</Button>}</TableCell>
                    </TableRow>
                  );
                }) : <TableRow><TableCell colSpan={canReview ? 9 : 8} className="py-8 text-center text-muted-foreground">Tidak ada crossing sesuai filter.</TableCell></TableRow>}
              </TableBody>
            </Table>
          )}
          <PaginationControls
            page={page}
            total={total}
            totalPages={totalPages}
            perPage={perPage}
            isBusy={crossings.isLoading || crossings.isFetching}
            isError={crossings.isError}
            onPageChange={changePage}
            onPerPageChange={changePerPage}
          />
        </CardContent>
      </Card>

      {canReview && <VehicleReviewDialog crossing={selected} open={selected !== null} onOpenChange={(open) => { if (!open) setSelected(null); }} onDone={onDone} />}
    </div>
  );
}
