import { useEffect, useState } from 'react';
import { Loader2 } from 'lucide-react';

import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Button } from '@/components/ui/button';
import { Label } from '@/components/ui/label';
import { Badge } from '@/components/ui/badge';
import SnapshotImage from './SnapshotImage';
import { getErrorMessage } from '@/src/main';
import {
  trafficApi,
  type TrafficCrossing,
  type VerifyTrafficCrossingPayload,
} from '@/lib/traffic';
import { effectiveVehicleClass } from '@/lib/traffic-utils';

const VEHICLE_CLASSES = ['motorcycle', 'car', 'truck', 'bus'] as const;
type VehicleClass = (typeof VEHICLE_CLASSES)[number];
type Decision = 'correct' | 'corrected' | 'unverifiable';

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
  const [decision, setDecision] = useState<Decision>('correct');
  const [correctedClass, setCorrectedClass] = useState<VehicleClass>('car');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open || !crossing) return;
    const existingStatus = crossing.verification_status?.toUpperCase();
    setDecision(existingStatus === 'UNVERIFIABLE'
      ? 'unverifiable'
      : existingStatus === 'CORRECTED'
        ? 'corrected'
        : 'correct');
    setCorrectedClass((crossing.corrected_vehicle_class || crossing.effective_vehicle_class || crossing.vehicle_class) as VehicleClass);
    setError(null);
    setBusy(false);
  }, [open, crossing]);

  if (!crossing) return null;

  const save = async () => {
    setBusy(true);
    setError(null);
    const payload: VerifyTrafficCrossingPayload = decision === 'unverifiable'
      ? { correct: false, verification_status: 'unverifiable' }
      : decision === 'correct'
        ? { correct: true }
        : { correct: false, corrected_vehicle_class: correctedClass };
    try {
      await trafficApi.verifyCrossing(crossing.id, payload);
      onDone?.();
      onOpenChange(false);
    } catch (cause) {
      setError(getErrorMessage(cause) || 'Gagal menyimpan verifikasi kendaraan.');
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[calc(100vh-2rem)] max-w-2xl overflow-y-auto">
        <DialogHeader>
          <DialogTitle>Verifikasi jenis kendaraan</DialogTitle>
          <DialogDescription>
            Kelas detektor asli tetap disimpan. Koreksi hanya menentukan kelas yang dipakai laporan dan dataset.
          </DialogDescription>
        </DialogHeader>

        <div className="grid gap-4 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]">
          <div className="space-y-2">
            <SnapshotImage snapshotImage={crossing.evidence_path} contain plate={crossing.plate} sizeClass="h-48 w-full" />
            <div className="text-xs text-muted-foreground">
              {new Date(crossing.occurred_at).toLocaleString('id-ID')} · {crossing.camera_name ?? 'Kamera dihapus'}
            </div>
          </div>
          <div className="space-y-3 rounded-md border p-3 text-sm">
            <div className="flex items-center justify-between gap-2">
              <span className="text-muted-foreground">Jenis detektor</span>
              <Badge variant="outline">{classLabel(crossing.vehicle_class)}</Badge>
            </div>
            <div className="flex items-center justify-between gap-2">
              <span className="text-muted-foreground">Jenis dipakai</span>
              <span className="font-medium">{classLabel(effectiveVehicleClass(crossing.vehicle_class, crossing.corrected_vehicle_class))}</span>
            </div>
            <div className="flex items-center justify-between gap-2">
              <span className="text-muted-foreground">Plat (terpisah)</span>
              <span className="font-mono">{crossing.plate || 'Tanpa plat'}</span>
            </div>
            <div className="flex items-center justify-between gap-2">
              <span className="text-muted-foreground">Confidence</span>
              <span>{Math.round(crossing.detector_confidence * 100)}%</span>
            </div>
          </div>
        </div>

        <div className="space-y-3">
          <Label>Hasil review</Label>
          <div className="grid gap-2 sm:grid-cols-3">
            <Button type="button" variant={decision === 'correct' ? 'default' : 'outline'} onClick={() => setDecision('correct')}>
              Benar
            </Button>
            <Button type="button" variant={decision === 'corrected' ? 'default' : 'outline'} onClick={() => setDecision('corrected')}>
              Koreksi jenis
            </Button>
            <Button type="button" variant={decision === 'unverifiable' ? 'default' : 'outline'} onClick={() => setDecision('unverifiable')}>
              Tidak dapat dinilai
            </Button>
          </div>
          {decision === 'corrected' && (
            <select
              value={correctedClass}
              onChange={(event) => setCorrectedClass(event.target.value as VehicleClass)}
              className="flex h-9 w-full rounded-md border border-input bg-background px-3 text-sm"
              aria-label="Jenis kendaraan yang benar"
            >
              {VEHICLE_CLASSES.map((value) => <option key={value} value={value}>{classLabel(value)}</option>)}
            </select>
          )}
        </div>

        {error && <p className="text-sm text-destructive">{error}</p>}
        <div className="flex justify-end gap-2">
          <Button type="button" variant="outline" onClick={() => onOpenChange(false)} disabled={busy}>Batal</Button>
          <Button type="button" onClick={() => void save()} disabled={busy}>
            {busy && <Loader2 className="animate-spin" />}
            Simpan review
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
