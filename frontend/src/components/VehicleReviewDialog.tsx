import { useEffect, useState } from 'react';
import { AlertCircle, ArrowRight, Check, CheckCircle2, Loader2 } from 'lucide-react';

import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Button } from '@/components/ui/button';
import { Label } from '@/components/ui/label';
import SnapshotImage from './SnapshotImage';
import { getErrorMessage } from '@/src/main';
import {
  trafficApi,
  type TrafficCrossing,
} from '@/lib/traffic';
import { effectiveVehicleClass, vehicleReviewPayload } from '@/lib/traffic-utils';

const VEHICLE_CLASSES = ['motorcycle', 'car', 'truck', 'bus'] as const;
type VehicleClass = (typeof VEHICLE_CLASSES)[number];

const classLabel = (value: string) => ({
  motorcycle: 'Motor',
  car: 'Mobil',
  truck: 'Truk',
  bus: 'Bus',
}[value] ?? value);

export default function VehicleReviewDialog({
  crossing,
  open,
  onOpenChange,
  onDone,
}: {
  crossing: TrafficCrossing | null;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onDone?: () => void;
}) {
  const [selectedClass, setSelectedClass] = useState<VehicleClass | null>('car');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open || !crossing) return;
    setSelectedClass(
      crossing.verification_status?.toUpperCase() === 'UNVERIFIABLE'
        ? null
        : effectiveVehicleClass(
          crossing.vehicle_class,
          crossing.corrected_vehicle_class,
        ) as VehicleClass,
    );
    setError(null);
    setBusy(false);
  }, [open, crossing]);

  if (!crossing) return null;

  const detectorClass = crossing.vehicle_class as VehicleClass;
  const isUnverifiable = selectedClass === null;
  const isCorrect = !isUnverifiable && selectedClass === detectorClass;

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      await trafficApi.verifyCrossing(
        crossing.id,
        isUnverifiable
          ? { correct: false, verification_status: 'unverifiable' }
          : vehicleReviewPayload(detectorClass, selectedClass),
      );
      onDone?.();
      onOpenChange(false);
    } catch (cause) {
      setError(getErrorMessage(cause) || 'Gagal menyimpan verifikasi kendaraan.');
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={(value) => !busy && onOpenChange(value)}>
      <DialogContent className="flex h-[100dvh] max-h-[100dvh] min-h-0 w-full max-w-none flex-col gap-0 overflow-hidden rounded-none p-0 sm:h-[min(90vh,860px)] sm:max-h-[min(90vh,860px)] sm:w-full sm:max-w-5xl sm:rounded-xl">
        <DialogHeader className="shrink-0 border-b px-4 py-3 pr-12 sm:px-6">
          <DialogTitle>Verifikasi jenis kendaraan</DialogTitle>
          <DialogDescription className="text-xs sm:text-sm">
            Pilih jenis kendaraan yang terlihat pada evidence. Jika sama dengan detektor, hasilnya dianggap benar; jika berbeda, disimpan sebagai koreksi.
          </DialogDescription>
        </DialogHeader>

        <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden md:flex-row">
          <aside className="flex max-h-[42vh] min-h-0 shrink-0 flex-col gap-3 overflow-y-auto border-b bg-slate-950/95 p-3 md:max-h-none md:w-[56%] md:border-b-0 md:border-r md:p-4">
            <div className="flex items-center justify-between gap-2 text-xs text-slate-300">
              <span>Evidence kendaraan</span>
              <span className="rounded-full bg-white/10 px-2 py-1">Klik foto untuk memperbesar</span>
            </div>
            <div className="flex min-h-0 flex-1 items-center justify-center overflow-hidden rounded-lg border border-slate-800 bg-slate-900 p-1">
              <SnapshotImage
                snapshotImage={crossing.evidence_path}
                contain
                plate={crossing.plate}
                sizeClass="h-[min(34vh,380px)] w-full sm:h-[min(45vh,500px)] md:h-[min(58vh,540px)]"
              />
            </div>
            <div className="text-xs leading-relaxed text-slate-300">
              {new Date(crossing.occurred_at).toLocaleString('id-ID')} · {crossing.camera_name ?? 'Kamera dihapus'}
            </div>
          </aside>

          <section className="min-h-0 min-w-0 flex-1 overflow-y-auto p-4 sm:p-6">
            <div className="space-y-5">
              <div className="grid grid-cols-2 gap-3 rounded-xl border bg-muted/20 p-4 text-sm">
                <div>
                  <p className="text-xs text-muted-foreground">Jenis detektor</p>
                  <p className="mt-1 font-semibold">{classLabel(detectorClass)}</p>
                </div>
                <div>
                  <p className="text-xs text-muted-foreground">Confidence</p>
                  <p className="mt-1 font-semibold">{Math.round(crossing.detector_confidence * 100)}%</p>
                </div>
                <div className="col-span-2 border-t pt-3">
                  <p className="text-xs text-muted-foreground">Plat · review terpisah</p>
                  <p className="mt-1 font-mono font-medium">{crossing.plate || 'Tanpa plat'}</p>
                </div>
              </div>

              <div className="space-y-3">
                <div>
                  <Label>Pilih jenis kendaraan</Label>
                  <p className="mt-1 text-xs text-muted-foreground">Pilih sesuai evidence, bukan mengikuti hasil detektor secara otomatis.</p>
                </div>
                <div className="flex flex-wrap gap-2" role="radiogroup" aria-label="Jenis kendaraan yang benar">
                  {VEHICLE_CLASSES.map((value) => {
                    const selected = selectedClass === value;
                    const detector = detectorClass === value;
                    return (
                      <button
                        key={value}
                        type="button"
                        role="radio"
                        aria-checked={selected}
                        onClick={() => setSelectedClass(value)}
                        className={`inline-flex min-h-10 items-center gap-2 rounded-full border px-4 text-sm font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 ${selected
                          ? 'border-primary bg-primary text-primary-foreground shadow-sm'
                          : 'border-border bg-background hover:bg-muted'
                          }`}
                      >
                        {selected && <Check className="h-4 w-4" />}
                        <span>{classLabel(value)}</span>
                        {detector && (
                          <span className={`rounded-full px-1.5 py-0.5 text-[10px] font-normal ${selected ? 'bg-primary-foreground/20' : 'bg-muted text-muted-foreground'}`}>
                            Detektor
                          </span>
                        )}
                      </button>
                    );
                  })}
                </div>
                <Button
                  type="button"
                  variant={isUnverifiable ? 'secondary' : 'ghost'}
                  size="sm"
                  className="mt-3"
                  onClick={() => setSelectedClass(isUnverifiable ? detectorClass : null)}
                >
                  {isUnverifiable ? 'Kembali pilih jenis' : 'Evidence tidak cukup'}
                </Button>
              </div>

              <div className={`rounded-xl border p-4 ${isUnverifiable
                ? 'border-border bg-muted/50'
                : isCorrect
                  ? 'border-emerald-500/30 bg-emerald-500/10'
                  : 'border-sky-500/30 bg-sky-500/10'}`}>
                <div className="flex items-start gap-3">
                  {isUnverifiable
                    ? <AlertCircle className="mt-0.5 h-5 w-5 shrink-0 text-muted-foreground" />
                    : isCorrect
                      ? <CheckCircle2 className="mt-0.5 h-5 w-5 shrink-0 text-emerald-600" />
                      : <ArrowRight className="mt-0.5 h-5 w-5 shrink-0 text-sky-600" />}
                  <div>
                    <p className="font-semibold">
                      {isUnverifiable ? 'Hasil: tidak dapat dinilai' : isCorrect ? 'Hasil: benar' : 'Hasil: koreksi jenis'}
                    </p>
                    <p className="mt-1 text-sm text-muted-foreground">
                      {isUnverifiable
                        ? 'Evidence ini tidak cukup jelas dan tidak akan dipakai sebagai label training.'
                        : isCorrect
                          ? `Jenis ${classLabel(detectorClass)} dipertahankan sebagai label terverifikasi.`
                          : `Jenis akan diubah dari ${classLabel(detectorClass)} menjadi ${classLabel(selectedClass)} untuk laporan dan dataset.`}
                    </p>
                  </div>
                </div>
              </div>

              {error && <p className="text-sm text-destructive" role="alert">{error}</p>}
            </div>
          </section>
        </div>

        <div className="flex shrink-0 flex-col-reverse gap-2 border-t bg-muted/30 p-3 sm:flex-row sm:justify-end sm:p-4">
          <Button type="button" variant="outline" onClick={() => onOpenChange(false)} disabled={busy} className="sm:min-w-24">
            Batal
          </Button>
          <Button type="button" onClick={() => void save()} disabled={busy} className="sm:min-w-44">
            {busy && <Loader2 className="animate-spin" />}
            {isUnverifiable ? 'Simpan tidak dapat dinilai' : isCorrect ? 'Simpan sebagai benar' : 'Simpan koreksi'}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
