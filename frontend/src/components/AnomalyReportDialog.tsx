import { useEffect, useState } from 'react';
import { Download, Loader2 } from 'lucide-react';

import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { AXIOS_INSTANCE } from '@/lib/rust_api/custom-axios';
import { getErrorMessage } from '@/src/main';

interface ReportFilters {
  from?: string;
  to?: string;
  camera_id?: number;
  category_id?: number;
  plate?: string;
}

async function reportErrorMessage(error: unknown): Promise<string> {
  const data = (error as { response?: { data?: unknown } }).response?.data;
  if (data instanceof Blob) {
    try {
      const payload = JSON.parse(await data.text()) as { error?: string };
      if (payload.error) return payload.error;
    } catch {
      // Fall back to the normal Axios message for non-JSON responses.
    }
  }
  return getErrorMessage(error);
}

export default function AnomalyReportDialog({
  open,
  onOpenChange,
  from,
  to,
  cameraId,
  categoryId,
  plate,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  from?: string;
  to?: string;
  cameraId?: number;
  categoryId?: number;
  plate?: string;
}) {
  const [count, setCount] = useState<number | null>(null);
  const [loading, setLoading] = useState(false);
  const [downloading, setDownloading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const filters: ReportFilters = {
    from: from || undefined,
    to: to || undefined,
    camera_id: cameraId,
    category_id: categoryId,
    plate: plate?.trim() || undefined,
  };

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setLoading(true);
    setCount(null);
    setError(null);
    AXIOS_INSTANCE.get<{ count: number }>('/api/history/anomaly-report/summary', { params: filters })
      .then((response) => {
        if (!cancelled) setCount(response.data.count);
      })
      .catch(async (cause) => {
        if (!cancelled) setError(await reportErrorMessage(cause));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => { cancelled = true; };
  }, [open, from, to, cameraId, categoryId, plate]);

  const download = async () => {
    setDownloading(true);
    setError(null);
    try {
      const response = await AXIOS_INSTANCE.get<Blob>('/api/history/anomaly-report', {
        params: filters,
        responseType: 'blob',
      });
      const url = URL.createObjectURL(response.data);
      const anchor = document.createElement('a');
      anchor.href = url;
      anchor.download = 'ehss-anomaly-report.html';
      document.body.appendChild(anchor);
      anchor.click();
      anchor.remove();
      window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    } catch (cause) {
      setError(await reportErrorMessage(cause));
    } finally {
      setDownloading(false);
    }
  };

  const scope = [
    from && `Dari ${from}`,
    to && `sampai ${to}`,
    cameraId && `kamera #${cameraId}`,
    categoryId && `kategori #${categoryId}`,
    plate?.trim() && `plat memuat “${plate.trim()}”`,
  ].filter(Boolean).join(' · ') || 'Semua periode, kamera, kategori, dan plat';

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Laporan Ketidaksesuaian</DialogTitle>
          <DialogDescription>
            Laporan HTML mandiri menyertakan foto kendaraan dan crop plat, lalu dapat dibuka offline atau dicetak ke PDF.
          </DialogDescription>
        </DialogHeader>
        <div className="space-y-2 rounded-md border bg-muted/30 p-3 text-sm">
          <p className="text-muted-foreground">Filter laporan</p>
          <p>{scope}</p>
          <p className="font-medium">
            {loading ? 'Menghitung record…' : count === null ? 'Jumlah belum tersedia' : `${count} record bertanda ketidaksesuaian`}
          </p>
          <p className="text-xs text-amber-700 dark:text-amber-300">
            File memuat plat dan foto kendaraan; bagikan hanya melalui kanal EHSS yang disetujui.
          </p>
        </div>
        {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)} disabled={downloading}>
            Batal
          </Button>
          <Button onClick={() => void download()} disabled={loading || downloading || count === null || count === 0}>
            {downloading ? <Loader2 className="mr-2 h-4 w-4 animate-spin" /> : <Download className="mr-2 h-4 w-4" />}
            {downloading ? 'Menyiapkan…' : 'Unduh HTML'}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
