import { useState, useEffect, useRef } from 'react';
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Button } from '@/components/ui/button';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Badge } from '@/components/ui/badge';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import {
  Archive,
  Search,
  Loader2,
  ChevronLeft,
  ChevronRight,
  ChevronsLeft,
  ChevronsRight,
  RotateCw,
  AlertCircle,
} from 'lucide-react';
import type { PlateRead } from '@/lib/rust_api/schema';
import { useGetSnapshot } from '@/lib/rust_api/schema';
import { useCameras } from '@/lib/cameras';
import PlateCorrectDialog from './PlateCorrectDialog';
import { AXIOS_INSTANCE } from '@/lib/rust_api/custom-axios';
import { getErrorMessage } from '@/src/main';
import { Check, X, Download, CheckCircle2, XCircle } from 'lucide-react';

type PlateReadWithCamera = PlateRead & {
  camera_id?: number | null;
  plate_raw?: string | null;
  plate_crop?: string | null;
  plate_crop_original?: string | null;
  plate_crop_enhanced?: string | null;
  is_correct?: boolean | null;
  corrected_plate?: string | null;
  verification_status?: string | null;
  raw_scores?: string | null;
};

/** Tampilkan teks OCR mentah; karakter dengan probabilitas rendah ditandai merah. */
function RawText({ raw, scoresJson }: { raw: string; scoresJson?: string | null }) {
  let scores: number[] = [];
  try {
    const parsed = JSON.parse(scoresJson ?? '[]');
    if (Array.isArray(parsed)) scores = parsed.map(Number);
  } catch {
    scores = [];
  }

  return (
    <span className="block font-sans text-[10px] font-normal text-muted-foreground">
      raw:{' '}
      {raw.split('').map((char, i) => {
        const score = scores[i];
        const doubtful = typeof score === 'number' && score < 0.7;
        return (
          <span
            key={`${char}-${i}`}
            className={doubtful ? 'font-semibold text-destructive' : undefined}
            title={typeof score === 'number' ? `${(score * 100).toFixed(0)}%` : undefined}
          >
            {char}
          </span>
        );
      })}
    </span>
  );
}

async function verifyPlate(id: number, correct: boolean, corrected?: string) {
  await AXIOS_INSTANCE.patch(`/api/history/${id}/verify`, {
    correct,
    corrected_plate: corrected ?? null,
  });
}

function useSnapshot(snapshotImage: string) {
  const { data: image, isLoading } = useGetSnapshot(snapshotImage);
  return { image, isLoading };
}

function VerifyCell({
  plate,
  onDone,
}: {
  plate: PlateReadWithCamera;
  onDone?: () => void;
}) {
  const verified = plate.is_correct !== null && plate.is_correct !== undefined;
  const [busy, setBusy] = useState(false);
  const [correctOpen, setCorrectOpen] = useState(false);

  if (verified || plate.verification_status?.toUpperCase() === 'UNVERIFIABLE') {
    return (
      <div className="flex flex-wrap items-center gap-2">
        <span
          className={`flex items-center gap-1.5 text-xs font-medium ${
            plate.verification_status?.toUpperCase() === 'UNVERIFIABLE'
              ? 'text-muted-foreground'
              : plate.is_correct
                ? 'text-emerald-600 dark:text-emerald-400'
                : 'text-destructive'
          }`}
          title={plate.corrected_plate ? `Seharusnya: ${plate.corrected_plate}` : undefined}
        >
          {plate.verification_status?.toUpperCase() === 'UNVERIFIABLE' ? (
            <Archive size={14} />
          ) : plate.is_correct ? (
            <CheckCircle2 size={14} />
          ) : (
            <XCircle size={14} />
          )}
          {plate.verification_status?.toUpperCase() === 'UNVERIFIABLE'
            ? 'Tidak dapat diverifikasi'
            : plate.is_correct
              ? 'benar'
              : plate.corrected_plate ?? 'salah'}
        </span>
        <Button
          variant="outline"
          size="sm"
          className="h-8 px-2 text-[11px]"
          onClick={() => setCorrectOpen(true)}
        >
          Koreksi ulang
        </Button>
        <PlateCorrectDialog
          plate={plate}
          open={correctOpen}
          onOpenChange={setCorrectOpen}
          onDone={onDone}
        />
      </div>
    );
  }

  const markCorrect = async () => {
    setBusy(true);
    try {
      await verifyPlate(plate.id as number, true);
      onDone?.();
    } finally {
      setBusy(false);
    }
  };

  const markUnverifiable = async () => {
    setBusy(true);
    try {
      await AXIOS_INSTANCE.patch(`/api/history/${plate.id}/verify`, {
        correct: false,
        corrected_plate: null,
        verification_status: 'unverifiable',
      });
      onDone?.();
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <div className="flex items-center gap-1">
        <Button
          variant="outline"
          size="sm"
          className="h-7 gap-1 px-2 text-[11px] text-emerald-600"
          disabled={busy}
          onClick={markCorrect}
        >
          <Check size={12} /> Benar
        </Button>
        <Button
          variant="outline"
          size="sm"
          className="h-7 gap-1 px-2 text-[11px] text-destructive"
          disabled={busy}
          onClick={() => setCorrectOpen(true)}
        >
          <X size={12} /> Koreksi
        </Button>
        <Button
          variant="outline"
          size="sm"
          className="h-7 gap-1 px-2 text-[11px] text-muted-foreground"
          disabled={busy}
          onClick={markUnverifiable}
          title="Simpan, tetapi keluarkan dari daftar yang menunggu verifikasi"
        >
          <Archive size={12} /> Tidak dapat diverifikasi
        </Button>
      </div>
      <PlateCorrectDialog
        plate={plate}
        open={correctOpen}
        onOpenChange={setCorrectOpen}
        onDone={onDone}
      />
    </>
  );
}

function SnapshotImage({ snapshotImage, contain = false, compact = false }: { snapshotImage?: string | null; contain?: boolean; compact?: boolean }) {
  const { image, isLoading } = useSnapshot(snapshotImage ?? '');
  const [imageUrl, setImageUrl] = useState<string | null>(null);
  const [previewOpen, setPreviewOpen] = useState(false);
  const [previewZoom, setPreviewZoom] = useState(1);
  const previewContainerRef = useRef<HTMLDivElement>(null);
  const previewImageRef = useRef<HTMLImageElement>(null);
  const dragRef = useRef<{ x: number; y: number; left: number; top: number } | null>(null);
  const movedRef = useRef(false);
  const pendingZoomFocus = useRef<{ fx: number; fy: number; vx: number; vy: number } | null>(null);

  useEffect(() => {
    const container = previewContainerRef.current;
    if (!container || !previewOpen) return;
    const pending = pendingZoomFocus.current;
    if (!pending || !previewImageRef.current) {
      if (previewZoom === 1) {
        container.scrollLeft = 0;
        container.scrollTop = 0;
      }
      return;
    }
    pendingZoomFocus.current = null;
    const img = previewImageRef.current;
    const rect = img.getBoundingClientRect();
    const containerRect = container.getBoundingClientRect();
    let contentW = rect.width;
    let contentH = rect.height;
    let left = rect.left;
    let top = rect.top;
    if (previewZoom === 1 && img.naturalWidth && img.naturalHeight) {
      const scale = Math.min(rect.width / img.naturalWidth, rect.height / img.naturalHeight);
      contentW = img.naturalWidth * scale;
      contentH = img.naturalHeight * scale;
      left += (rect.width - contentW) / 2;
      top += (rect.height - contentH) / 2;
    }
    const contentX = left - containerRect.left + container.scrollLeft + pending.fx * contentW;
    const contentY = top - containerRect.top + container.scrollTop + pending.fy * contentH;
    container.scrollLeft = contentX - pending.vx;
    container.scrollTop = contentY - pending.vy;
  }, [previewZoom, previewOpen]);

  useEffect(() => {
    if (!image) {
      setImageUrl(null);
      return;
    }

    const url = URL.createObjectURL(image);
    setImageUrl(url);

    return () => {
      URL.revokeObjectURL(url);
    };
  }, [image]);

  const placeholderClasses =
    'h-16 w-24 sm:h-20 sm:w-36 bg-slate-100 rounded border flex items-center justify-center text-xs text-slate-400 shrink-0';

  if (!snapshotImage) {
    return <div className={placeholderClasses}>No Image</div>;
  }

  if (isLoading) {
    return (
      <div className={placeholderClasses}>
        <Loader2 className="h-4 w-4 animate-spin text-slate-400" />
      </div>
    );
  }

  if (!imageUrl) {
    return <div className={placeholderClasses}>No Image</div>;
  }

  return (
    <>
      <button
        type="button"
        className={`group relative block shrink-0 overflow-hidden rounded border shadow-sm outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 ${contain ? (compact ? 'h-20 w-32' : 'h-24 w-40 sm:h-28 sm:w-48') : 'h-16 w-24 sm:h-20 sm:w-36'}`}
        onClick={(e) => {
          e.stopPropagation();
          setPreviewZoom(1);
          setPreviewOpen(true);
        }}
        aria-label="Perbesar foto kendaraan"
      >
        <img
          src={imageUrl}
          alt="Car snapshot"
          className={`h-full w-full ${contain ? 'object-contain bg-slate-100' : 'object-cover'} transition-transform duration-200 group-hover:scale-[1.03] group-focus-visible:scale-[1.03]`}
        />
        <span className="pointer-events-none absolute inset-x-1 bottom-1 rounded bg-black/65 px-1.5 py-0.5 text-[10px] font-medium text-white opacity-0 transition-opacity group-hover:opacity-100 group-focus-visible:opacity-100">
          Perbesar
        </span>
      </button>

      <Dialog open={previewOpen} onOpenChange={(open) => { setPreviewOpen(open); setPreviewZoom(1); }}>
        <DialogContent className="max-h-[calc(100vh-2rem)] max-w-[calc(100%-1rem)] gap-2 overflow-hidden border-white/10 bg-black/95 p-2 text-white sm:max-w-5xl sm:p-3">
          <DialogHeader className="sr-only">
            <DialogTitle>Foto kendaraan</DialogTitle>
            <DialogDescription>Pratinjau foto kendaraan dari History.</DialogDescription>
          </DialogHeader>
          <div className="flex items-center justify-center gap-1">
            <button
              type="button"
              className="rounded border border-white/20 bg-white/10 px-2 py-0.5 text-xs text-white disabled:opacity-40"
              onClick={() => setPreviewZoom((value) => Math.max(1, Number((value - 0.25).toFixed(2))))}
              disabled={previewZoom <= 1}
              aria-label="Zoom out"
            >
              −
            </button>
            <span className="min-w-12 text-center text-xs">{Math.round(previewZoom * 100)}%</span>
            <button
              type="button"
              className="rounded border border-white/20 bg-white/10 px-2 py-0.5 text-xs text-white disabled:opacity-40"
              onClick={() => setPreviewZoom((value) => Math.min(4, Number((value + 0.25).toFixed(2))))}
              disabled={previewZoom >= 4}
              aria-label="Zoom in"
            >
              +
            </button>
            <button
              type="button"
              className="rounded border border-white/20 bg-white/10 px-2 py-0.5 text-xs text-white disabled:opacity-40"
              onClick={() => setPreviewZoom(1)}
              disabled={previewZoom === 1}
            >
              100%
            </button>
          </div>
          <div ref={previewContainerRef} className="max-h-[calc(100vh-6rem)] min-h-24 overflow-auto rounded-lg bg-black/40">
            <img
              ref={previewImageRef}
              src={imageUrl}
              alt="Foto kendaraan diperbesar"
              className={`block mx-auto touch-none select-none ${previewZoom === 1 ? 'max-h-[calc(100vh-6rem)] w-full object-contain' : 'max-w-none'} ${previewZoom > 1 ? 'cursor-grab active:cursor-grabbing' : previewZoom < 4 ? 'cursor-zoom-in' : 'cursor-default'}`}
              style={previewZoom === 1 ? undefined : { width: `${previewZoom * 100}%` }}
              draggable={false}
              onClick={(event) => {
                if (movedRef.current) {
                  movedRef.current = false;
                  return;
                }
                const img = event.currentTarget;
                const container = previewContainerRef.current;
                if (!container) return;
                const rect = img.getBoundingClientRect();
                const scale = Math.min(rect.width / img.naturalWidth, rect.height / img.naturalHeight);
                const contentW = img.naturalWidth * scale;
                const contentH = img.naturalHeight * scale;
                const originLeft = rect.left + (rect.width - contentW) / 2;
                const originTop = rect.top + (rect.height - contentH) / 2;
                const fx = (event.clientX - originLeft) / contentW;
                const fy = (event.clientY - originTop) / contentH;
                if (fx < 0 || fx > 1 || fy < 0 || fy > 1) return;
                const nextZoom = event.shiftKey
                  ? Math.max(1, previewZoom - 1)
                  : Math.min(4, previewZoom + 1);
                if (nextZoom === previewZoom) return;
                const containerRect = container.getBoundingClientRect();
                pendingZoomFocus.current = {
                  fx,
                  fy,
                  vx: event.clientX - containerRect.left,
                  vy: event.clientY - containerRect.top,
                };
                setPreviewZoom(nextZoom);
              }}
              onPointerDown={(event) => {
                movedRef.current = false;
                if (previewZoom <= 1) return;
                const container = previewContainerRef.current;
                if (!container) return;
                event.currentTarget.setPointerCapture(event.pointerId);
                dragRef.current = {
                  x: event.clientX,
                  y: event.clientY,
                  left: container.scrollLeft,
                  top: container.scrollTop,
                };
              }}
              onPointerMove={(event) => {
                const drag = dragRef.current;
                const container = previewContainerRef.current;
                if (!drag || !container) return;
                const dx = event.clientX - drag.x;
                const dy = event.clientY - drag.y;
                if (Math.abs(dx) > 3 || Math.abs(dy) > 3) movedRef.current = true;
                container.scrollLeft = drag.left - dx;
                container.scrollTop = drag.top - dy;
              }}
              onPointerUp={() => { dragRef.current = null; }}
              onPointerCancel={() => { dragRef.current = null; }}
            />
          </div>
        </DialogContent>
      </Dialog>
    </>
  );
}

interface HistoryProps {
  cameraFilter?: string;
  onCameraFilterChange?: (value: string) => void;
  statusFilter?: string;
  onStatusFilterChange?: (value: string) => void;
  maxConfidence?: string;
  onMaxConfidenceChange?: (value: string) => void;
  dateFrom?: string;
  dateTo?: string;
  onDateFromChange?: (value: string) => void;
  onDateToChange?: (value: string) => void;
  sort?: string;
  onSortChange?: (value: string) => void;
  plates: PlateRead[];
  page: number;
  totalPages: number;
  total: number;
  perPage: number;
  search: string;
  onSearchChange: (newSearch: string) => void;
  onPageChange: (newPage: number) => void;
  isLoading?: boolean;
  isError?: boolean;
  onReload?: () => void;
}

export default function History({
  cameraFilter = '',
  onCameraFilterChange,
  statusFilter = '',
  onStatusFilterChange,
  maxConfidence = '',
  onMaxConfidenceChange,
  dateFrom = '',
  dateTo = '',
  onDateFromChange,
  onDateToChange,
  sort = 'time_desc',
  onSortChange,
  plates,
  page,
  totalPages,
  total,
  perPage,
  search,
  onSearchChange,
  onPageChange,
  isLoading = false,
  isError = false,
  onReload,
}: HistoryProps) {
  const [searchInput, setSearchInput] = useState(search);
  const [zipBusy, setZipBusy] = useState(false);
  const [zipError, setZipError] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<number>>(new Set());
  const [bulkOpen, setBulkOpen] = useState(false);
  const [bulkPlate, setBulkPlate] = useState('');
  const [bulkBusy, setBulkBusy] = useState(false);
  const [bulkError, setBulkError] = useState<string | null>(null);
  const [bulkOpinions, setBulkOpinions] = useState<Record<number, Array<{ plate: string; confidence: number }>>>({});
  const [bulkSimilar, setBulkSimilar] = useState<Record<number, Array<{ id: number; plate: string; confidence: number; camera_id?: number | null; timestamp: string; score: number }>>>({});
  const [groupOpen, setGroupOpen] = useState(false);
  const [groupsBusy, setGroupsBusy] = useState(false);
  const [groupsError, setGroupsError] = useState<string | null>(null);
  const [similarGroups, setSimilarGroups] = useState<Array<{ items: Array<{ id: number; plate: string; confidence: number; camera_id?: number | null; timestamp: string; crop: string }> }>>([]);
  const [groupPlate, setGroupPlate] = useState('');
  const [groupOpinions, setGroupOpinions] = useState<Record<number, Array<{ plate: string; confidence: number }>>>({});
  const [groupOpinionsBusy, setGroupOpinionsBusy] = useState(false);

  useEffect(() => {
    if (!groupOpen || similarGroups.length === 0) return;
    const ids = similarGroups.flatMap((group) => group.items.map((item) => item.id));
    let cancelled = false;
    setGroupOpinionsBusy(true);
    void Promise.all(ids.map(async (id) => {
      try {
        const response = await AXIOS_INSTANCE.post<{ suggestions: Array<{ plate: string; confidence: number }> }>(`/api/history/${id}/second-opinion`);
        return [id, response.data.suggestions ?? []] as const;
      } catch {
        return [id, []] as const;
      }
    })).then((entries) => {
      if (!cancelled) setGroupOpinions(Object.fromEntries(entries));
    }).finally(() => {
      if (!cancelled) setGroupOpinionsBusy(false);
    });
    return () => { cancelled = true; };
  }, [groupOpen, similarGroups]);

  const findSimilarGroups = async () => {
    setGroupOpen(true);
    setGroupsBusy(true);
    setGroupsError(null);
    try {
      const params = new URLSearchParams();
      if (cameraFilter) params.set('camera_id', cameraFilter);
      if (dateFrom) params.set('from', dateFrom);
      if (dateTo) params.set('to', dateTo);
      if (search) params.set('plate', search);
      if (statusFilter) params.set('status', statusFilter);
      if (maxConfidence !== '' && !Number.isNaN(Number(maxConfidence))) {
        params.set('max_confidence', String(Number(maxConfidence) / 100));
      }
      const response = await AXIOS_INSTANCE.get<typeof similarGroups>(`/api/history/similar-groups?${params.toString()}`);
      setSimilarGroups(response.data);
    } catch (error) {
      setGroupsError(getErrorMessage(error) || 'Gagal mencari kelompok mirip');
    } finally {
      setGroupsBusy(false);
    }
  };

  const applyGroupCorrection = async () => {
    if (!groupPlate.trim() || selectedIds.size === 0) return;
    setGroupsBusy(true);
    try {
      for (const id of selectedIds) {
        await AXIOS_INSTANCE.patch(`/api/history/${id}/verify`, { correct: false, corrected_plate: groupPlate.trim() });
      }
      setSelectedIds(new Set());
      setGroupPlate('');
      setGroupOpen(false);
      onReload?.();
    } catch (error) {
      setGroupsError(getErrorMessage(error) || 'Gagal menyimpan koreksi kelompok');
    } finally {
      setGroupsBusy(false);
    }
  };

  const toggleSelected = (id: number) => {
    setSelectedIds((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id); else next.add(id);
      return next;
    });
  };

  useEffect(() => {
    if (!bulkOpen || selectedIds.size === 0) return;
    let cancelled = false;
    const loadOpinions = async () => {
      const entries = await Promise.all([...selectedIds].map(async (id) => {
        try {
          const response = await AXIOS_INSTANCE.post<{ suggestions: Array<{ plate: string; confidence: number }> }>(`/api/history/${id}/second-opinion`);
          return [id, response.data.suggestions ?? []] as const;
        } catch {
          return [id, []] as const;
        }
      }));
      if (!cancelled) setBulkOpinions(Object.fromEntries(entries));
    };
    void loadOpinions();
    return () => { cancelled = true; };
  }, [bulkOpen, selectedIds]);

  useEffect(() => {
    if (!bulkOpen || selectedIds.size === 0) return;
    let cancelled = false;
    const loadSimilar = async () => {
      const entries = await Promise.all([...selectedIds].map(async (id) => {
        try {
          const response = await AXIOS_INSTANCE.get<Array<{ id: number; plate: string; confidence: number; camera_id?: number | null; timestamp: string; score: number }>>(`/api/history/${id}/similar`);
          return [id, response.data] as const;
        } catch {
          return [id, []] as const;
        }
      }));
      if (!cancelled) setBulkSimilar(Object.fromEntries(entries));
    };
    void loadSimilar();
    return () => { cancelled = true; };
  }, [bulkOpen, selectedIds]);

  const applyBulkCorrection = async () => {
    if (!bulkPlate.trim() || selectedIds.size === 0) return;
    setBulkBusy(true);
    setBulkError(null);
    try {
      for (const id of selectedIds) {
        await AXIOS_INSTANCE.patch(`/api/history/${id}/verify`, {
          correct: false,
          corrected_plate: bulkPlate.trim(),
        });
      }
      setSelectedIds(new Set());
      setBulkOpen(false);
      setBulkPlate('');
      onReload?.();
    } catch (err: any) {
      setBulkError(getErrorMessage(err) || 'Gagal menyimpan koreksi beberapa data');
    } finally {
      setBulkBusy(false);
    }
  };

  const exportZip = async () => {
    setZipBusy(true);
    setZipError(null);
    try {
      const params = new URLSearchParams();
      if (cameraFilter) params.set('camera_id', cameraFilter);
      if (dateFrom) params.set('from', dateFrom);
      if (dateTo) params.set('to', dateTo);
      if (search) params.set('plate', search);
      if (statusFilter) params.set('status', statusFilter);
      if (maxConfidence !== '' && !Number.isNaN(Number(maxConfidence))) {
        params.set('max_confidence', String(Number(maxConfidence) / 100));
      }
      const token = localStorage.getItem('token');
      const r = await fetch(`/api/history/dataset-zip?${params.toString()}`, {
        headers: token ? { Authorization: `Bearer ${token}` } : {},
      });
      if (!r.ok) throw new Error(`HTTP ${r.status}`);
      const blob = await r.blob();
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = 'plate-dataset.zip';
      a.click();
      URL.revokeObjectURL(url);
    } catch (e) {
      setZipError(e instanceof Error ? e.message : 'Gagal export ZIP');
    } finally {
      setZipBusy(false);
    }
  };
  const { data: cameras } = useCameras();
  const cameraName = (cameraId?: number | null) =>
    cameras?.find((c) => c.id === cameraId)?.name ?? '-';

  useEffect(() => {
    const timer = setTimeout(() => {
      if (searchInput !== search) {
        onSearchChange(searchInput);
      }
    }, 300);

    return () => clearTimeout(timer);
  }, [searchInput, search, onSearchChange]);

  const showingStart = total === 0 ? 0 : (page - 1) * perPage + 1;
  const showingEnd = Math.min(page * perPage, total);

  const similarSuggestions = [...new Map(
    Object.values(bulkSimilar).flat().map((item) => [item.id, item]),
  ).values()].filter((item) => !selectedIds.has(item.id));

  return (
    <Card>
      <CardHeader className="flex flex-col sm:flex-row sm:items-center justify-between gap-4 pb-6 space-y-0">
        <CardTitle>Scan History</CardTitle>
        <div className="flex w-full flex-col gap-2 sm:w-auto sm:flex-row sm:flex-wrap sm:items-center sm:justify-end">
          <Button
            variant="outline"
            size="sm"
            className="gap-2"
            onClick={() => void findSimilarGroups()}
          >
            <Search className="h-4 w-4" />
            Cari kelompok mirip
          </Button>
          <Button
            variant="outline"
            size="sm"
            className="gap-2"
            onClick={() => {
              const token = localStorage.getItem('token');
              fetch('/api/history/dataset', {
                headers: token ? { Authorization: `Bearer ${token}` } : {},
              })
                .then((r) => r.blob())
                .then((blob) => {
                  const url = URL.createObjectURL(blob);
                  const a = document.createElement('a');
                  a.href = url;
                  a.download = 'plate-dataset.csv';
                  a.click();
                  URL.revokeObjectURL(url);
                });
            }}
          >
            <Download className="h-4 w-4" />
            Export CSV
          </Button>
          <Button
            variant="outline"
            size="sm"
            className="gap-2"
            disabled={zipBusy}
            onClick={exportZip}
            title="ZIP: CSV + semua gambar crop, mengikuti filter yang aktif"
          >
            {zipBusy ? <Loader2 className="h-4 w-4 animate-spin" /> : <Download className="h-4 w-4" />}
            Export ZIP (CSV+gambar)
          </Button>
          <select
            value={sort}
            onChange={(e) => onSortChange?.(e.target.value)}
            className="h-9 rounded-md border border-input bg-transparent px-2 text-sm"
            title="Urutan history"
          >
            <option value="time_desc">Terbaru</option>
            <option value="time_asc">Terlama</option>
            <option value="confidence_desc">Confidence tertinggi</option>
            <option value="confidence_asc">Confidence terendah</option>
          </select>
          <select
            value={cameraFilter}
            onChange={(e) => onCameraFilterChange?.(e.target.value)}
            className="h-9 rounded-md border border-input bg-transparent px-2 text-sm"
          >
            <option value="">Semua kamera</option>
            {(cameras ?? []).map((c) => (
              <option key={c.id} value={String(c.id)}>
                {c.name}
              </option>
            ))}
          </select>
          <select
            value={statusFilter}
            onChange={(e) => onStatusFilterChange?.(e.target.value)}
            className="h-9 rounded-md border border-input bg-transparent px-2 text-sm"
            title="Filter status verifikasi"
          >
            <option value="">Semua status</option>
            <option value="unverified">Belum diverifikasi</option>
            <option value="verified">Sudah benar</option>
            <option value="corrected">Sudah dikoreksi</option>
            <option value="uncertain">Masih ragu (?)</option>
            <option value="unverifiable">Tidak dapat diverifikasi</option>
          </select>
          <div className="relative">
            <Input
              type="number"
              min={0}
              max={100}
              step={5}
              value={maxConfidence}
              onChange={(e) => onMaxConfidenceChange?.(e.target.value)}
              placeholder="Conf < %"
              className="h-9 w-32"
              title="Tampilkan yang confidence-nya di bawah angka ini (%)"
            />
            <span className="pointer-events-none absolute right-2 top-2.5 text-xs text-muted-foreground">
              %
            </span>
          </div>
          <Input
            type="date"
            value={dateFrom}
            onChange={(e) => onDateFromChange?.(e.target.value)}
            className="w-full sm:w-36"
            title="Dari tanggal"
          />
          <Input
            type="date"
            value={dateTo}
            onChange={(e) => onDateToChange?.(e.target.value)}
            className="w-full sm:w-36"
            title="Sampai tanggal"
          />
          <div className="relative w-full sm:w-56">
          <Search className="absolute left-2.5 top-2.5 h-4 w-4 text-muted-foreground" />
          <Input
            placeholder="Search license plate..."
            className="pl-9"
            value={searchInput}
            onChange={(e) => setSearchInput(e.target.value)}
          />
          </div>
        </div>
      </CardHeader>
      <CardContent className="space-y-4">
        {zipError && <p className="text-xs text-destructive">Export ZIP gagal: {zipError}</p>}
        {selectedIds.size > 0 && (
          <div className="flex flex-wrap items-center gap-2 rounded-md border bg-muted/40 p-2">
            <span className="text-sm">{selectedIds.size} data dipilih</span>
            <Button size="sm" onClick={() => { setBulkPlate(''); setBulkError(null); setBulkOpen(true); }}>
              Koreksi beberapa
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setSelectedIds(new Set())}>Batal pilih</Button>
          </div>
        )}
        {/* Mobile View: Stacked List */}
        <div className="space-y-3 md:hidden">
          {isError ? (
            <div className="text-center p-6 border rounded-lg text-muted-foreground">
              <div className="flex flex-col items-center justify-center gap-2">
                <div className="flex items-center gap-2 text-destructive font-medium">
                  <AlertCircle className="h-5 w-5" />
                  <span>Failed to load history data.</span>
                </div>
                {onReload && (
                  <Button variant="outline" size="sm" onClick={() => onReload()} className="gap-2 mt-1">
                    <RotateCw className="h-4 w-4" />
                    Reload
                  </Button>
                )}
              </div>
            </div>
          ) : isLoading ? (
            <div className="text-center p-6 border rounded-lg text-muted-foreground flex items-center justify-center gap-2">
              <Loader2 className="h-4 w-4 animate-spin text-primary" />
              Loading page data...
            </div>
          ) : plates.length > 0 ? (
            plates.map((p) => (
              <div key={p.id} className="flex flex-col items-stretch gap-3 rounded-lg border bg-card p-3 shadow-sm sm:flex-row sm:items-center">
                <label className="flex items-center gap-2 text-xs text-muted-foreground">
                  <input type="checkbox" checked={selectedIds.has(p.id as number)} onChange={() => toggleSelected(p.id as number)} />
                  Pilih
                </label>
                <SnapshotImage
                  snapshotImage={
                    (p as PlateReadWithCamera).plate_crop_original ??
                    (p as PlateReadWithCamera).plate_crop ??
                    (p as PlateReadWithCamera).plate_crop_enhanced ??
                    p.snapshot_image
                  }
                />
                {p.snapshot_image && p.snapshot_image !== ((p as PlateReadWithCamera).plate_crop_original ?? (p as PlateReadWithCamera).plate_crop ?? (p as PlateReadWithCamera).plate_crop_enhanced) && (
                  <div className="flex shrink-0 flex-col items-center gap-1">
                    <SnapshotImage snapshotImage={p.snapshot_image} contain compact />
                    <span className="text-[10px] text-muted-foreground">Full frame</span>
                  </div>
                )}
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="flex items-start justify-between gap-2">
                    <span className="truncate font-mono text-base font-bold">{p.plate}</span>
                    <Badge variant={p.confidence >= 0.9 ? 'default' : 'secondary'} className="shrink-0 text-xs">
                      {(p.confidence * 100).toFixed(1)}%
                    </Badge>
                  </div>
                  <p className="text-xs text-muted-foreground">
                    {(p as PlateReadWithCamera).camera_id
                      ? `${cameraName((p as PlateReadWithCamera).camera_id)} · `
                      : ''}
                    {new Date(p.timestamp).toLocaleString()}
                  </p>
                  <div className="pt-1">
                    <VerifyCell plate={p as PlateReadWithCamera} onDone={onReload} />
                  </div>
                </div>
              </div>
            ))
          ) : (
            <div className="text-center p-6 border rounded-lg text-muted-foreground text-sm">
              No results found.
            </div>
          )}
        </div>

        {/* Desktop View: Table */}
        <div className="hidden md:block rounded-md border overflow-x-auto">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead className="w-10">Pilih</TableHead>
              <TableHead>Snapshot</TableHead>
                <TableHead>Plate Number</TableHead>
                <TableHead>Camera</TableHead>
                <TableHead>Confidence</TableHead>
                <TableHead>Timestamp</TableHead>
                <TableHead>Verifikasi</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {isError ? (
                <TableRow>
                  <TableCell colSpan={7} className="text-center h-32 text-muted-foreground">
                    <div className="flex flex-col items-center justify-center gap-2">
                      <div className="flex items-center gap-2 text-destructive font-medium">
                        <AlertCircle className="h-5 w-5" />
                        <span>Failed to load history data.</span>
                      </div>
                      {onReload && (
                        <Button variant="outline" size="sm" onClick={() => onReload()} className="gap-2 mt-1">
                          <RotateCw className="h-4 w-4" />
                          Reload
                        </Button>
                      )}
                    </div>
                  </TableCell>
                </TableRow>
              ) : isLoading ? (
                <TableRow>
                  <TableCell colSpan={7} className="text-center h-24 text-muted-foreground">
                    <div className="flex items-center justify-center gap-2">
                      <Loader2 className="h-4 w-4 animate-spin text-primary" />
                      Loading page data...
                    </div>
                  </TableCell>
                </TableRow>
              ) : plates.length > 0 ? (
                plates.map((p) => (
                  <TableRow key={p.id}>
                    <TableCell>
                      <input type="checkbox" checked={selectedIds.has(p.id as number)} onChange={() => toggleSelected(p.id as number)} aria-label={`Pilih ${p.plate}`} />
                    </TableCell>
                    <TableCell>
                      <div className="flex items-center gap-2">
                        <SnapshotImage
                          snapshotImage={
                            (p as PlateReadWithCamera).plate_crop_original ??
                            (p as PlateReadWithCamera).plate_crop ??
                            (p as PlateReadWithCamera).plate_crop_enhanced ??
                            p.snapshot_image
                          }
                        />
                        {p.snapshot_image && p.snapshot_image !== ((p as PlateReadWithCamera).plate_crop_original ?? (p as PlateReadWithCamera).plate_crop ?? (p as PlateReadWithCamera).plate_crop_enhanced) && (
                          <div className="flex shrink-0 flex-col items-center gap-1">
                            <SnapshotImage snapshotImage={p.snapshot_image} contain compact />
                            <span className="text-[10px] text-muted-foreground">Full frame</span>
                          </div>
                        )}
                      </div>
                    </TableCell>
                    <TableCell
                      className="font-mono text-lg font-bold"
                      title={
                        (p as PlateReadWithCamera).plate_raw &&
                        (p as PlateReadWithCamera).plate_raw !== p.plate
                          ? `OCR mentah: ${(p as PlateReadWithCamera).plate_raw}`
                          : undefined
                      }
                    >
                      {p.plate}
                      {(p as PlateReadWithCamera).plate_raw &&
                        (p as PlateReadWithCamera).plate_raw !== p.plate && (
                          <RawText
                            raw={(p as PlateReadWithCamera).plate_raw as string}
                            scoresJson={(p as PlateReadWithCamera).raw_scores}
                          />
                        )}
                    </TableCell>
                    <TableCell className="text-muted-foreground">
                      {cameraName((p as PlateReadWithCamera).camera_id)}
                    </TableCell>
                    <TableCell>
                      <Badge variant={p.confidence >= 0.9 ? 'default' : 'secondary'}>
                        {(p.confidence * 100).toFixed(1)}%
                      </Badge>
                    </TableCell>
                    <TableCell className="text-muted-foreground">
                      {new Date(p.timestamp).toLocaleString()}
                    </TableCell>
                    <TableCell>
                      <VerifyCell plate={p as PlateReadWithCamera} onDone={onReload} />
                    </TableCell>
                  </TableRow>
                ))
              ) : (
                <TableRow>
                  <TableCell colSpan={7} className="text-center h-24 text-muted-foreground">
                    No results found.
                  </TableCell>
                </TableRow>
              )}
            </TableBody>
          </Table>
        </div>

        <Dialog open={bulkOpen} onOpenChange={setBulkOpen}>
          <DialogContent className="sm:max-w-4xl max-h-[92vh] overflow-y-auto">
            <DialogHeader>
              <DialogTitle>Koreksi beberapa pembacaan</DialogTitle>
              <DialogDescription>
                {selectedIds.size} potongan dipilih. Masukkan plat yang benar untuk semuanya.
              </DialogDescription>
            </DialogHeader>
            {similarSuggestions.length > 0 && (
              <div className="rounded-lg border border-amber-500/40 bg-amber-500/5 p-2">
                <p className="text-xs font-semibold text-amber-700 dark:text-amber-300">Saran kelompok berdasarkan gambar dan konteks</p>
                <p className="mb-1 text-[11px] text-muted-foreground">Centang hasil yang tampak berasal dari kendaraan yang sama.</p>
                <div className="grid gap-1 sm:grid-cols-2">
                  {similarSuggestions.slice(0, 12).map((item) => (
                    <label key={item.id} className="flex cursor-pointer items-center gap-2 rounded border bg-background/70 px-2 py-1.5 text-xs">
                      <input type="checkbox" checked={false} onChange={() => toggleSelected(item.id)} />
                      <span className="font-mono font-bold">{item.plate}</span>
                      <span className="text-muted-foreground">{(item.score * 100).toFixed(0)}% · {new Date(item.timestamp).toLocaleTimeString()}</span>
                    </label>
                  ))}
                </div>
              </div>
            )}
            <div className="space-y-3">
              <div className="max-h-[28rem] space-y-3 overflow-auto">
                {plates.filter((p) => selectedIds.has(p.id as number)).map((p) => {
                  const opinions = bulkOpinions[p.id as number] ?? [];
                  return (
                    <div key={p.id} className="rounded-lg border bg-muted/20 p-2">
                      <div className="flex gap-3">
                        <div className="grid shrink-0 grid-cols-2 gap-2">
                          <div>
                            <span className="text-[10px] text-muted-foreground">Asli</span>
                            <SnapshotImage
                              snapshotImage={(p as PlateReadWithCamera).plate_crop_original ?? p.snapshot_image}
                              contain
                              compact
                            />
                          </div>
                          {(p as PlateReadWithCamera).plate_crop && (p as PlateReadWithCamera).plate_crop !== (p as PlateReadWithCamera).plate_crop_original && (
                            <div>
                              <span className="text-[10px] text-muted-foreground">Rectified</span>
                              <SnapshotImage snapshotImage={(p as PlateReadWithCamera).plate_crop} contain compact />
                            </div>
                          )}
                        </div>
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center justify-between gap-2">
                            <span className="font-mono text-lg font-bold">{p.plate}</span>
                            <span className="text-xs text-muted-foreground">{(p.confidence * 100).toFixed(0)}%</span>
                          </div>
                          <p className="text-[11px] text-muted-foreground">{new Date(p.timestamp).toLocaleString()}</p>
                          <div className="mt-1 rounded border border-cyan-500/30 bg-cyan-500/5 p-1.5">
                            <p className="text-[11px] font-semibold text-cyan-700 dark:text-cyan-300">Saran pembanding</p>
                            {opinions.length ? opinions.slice(0, 2).map((opinion) => (
                              <button
                                key={opinion.plate}
                                type="button"
                                className="mr-2 mt-1 rounded border bg-background px-2 py-1 font-mono text-sm font-bold hover:bg-muted"
                                onClick={() => setBulkPlate(opinion.plate)}
                              >
                                {opinion.plate} ({(opinion.confidence * 100).toFixed(0)}%)
                              </button>
                            )) : <p className="mt-1 text-[11px] text-muted-foreground">Saran belum tersedia</p>}
                          </div>
                        </div>
                      </div>
                    </div>
                  );
                })}
              </div>
              <div className="rounded-lg border bg-muted/30 p-3">
                <p className="mb-1 text-xs font-medium text-muted-foreground">Plat benar untuk semua potongan</p>
                <Input
                  autoFocus
                  value={bulkPlate}
                  onChange={(event) => setBulkPlate(event.target.value.toUpperCase())}
                  placeholder="Mis. B1234CD"
                  className="font-mono uppercase"
                />
              </div>
              {bulkError && <p className="text-sm text-destructive">{bulkError}</p>}
              <div className="flex justify-end gap-2">
                <Button variant="outline" onClick={() => setBulkOpen(false)} disabled={bulkBusy}>Batal</Button>
                <Button onClick={() => void applyBulkCorrection()} disabled={bulkBusy || !bulkPlate.trim()}>
                  {bulkBusy ? 'Menyimpan…' : 'Simpan koreksi'}
                </Button>
              </div>
            </div>
          </DialogContent>
        </Dialog>

        <Dialog open={groupOpen} onOpenChange={setGroupOpen}>
          <DialogContent className="max-h-[92vh] sm:max-w-5xl">
            <DialogHeader>
              <DialogTitle>Kelompok mirip global</DialogTitle>
              <DialogDescription>
                Kandidat dicari lintas kamera dan seluruh tanggal. Waktu hanya membantu urutan, bukan membatasi hasil.
              </DialogDescription>
            </DialogHeader>
            {groupsBusy && <div className="flex items-center gap-2 text-sm text-muted-foreground"><Loader2 className="h-4 w-4 animate-spin" /> Mencari seluruh History…</div>}
            {groupsError && <p className="text-sm text-destructive">{groupsError}</p>}
            {!groupsBusy && !groupsError && similarGroups.length === 0 && (
              <p className="text-sm text-muted-foreground">Belum ditemukan kelompok mirip.</p>
            )}
            <div className="max-h-[60vh] space-y-3 overflow-y-auto">
              {similarGroups.map((group, groupIndex) => (
                <div key={groupIndex} className="rounded-lg border p-2">
                  <p className="mb-2 text-xs font-semibold text-muted-foreground">Kelompok {groupIndex + 1} · {group.items.length} data</p>
                  <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
                    {group.items.map((item) => (
                      <label key={item.id} className="flex cursor-pointer items-center gap-2 rounded border bg-muted/20 p-2">
                        <input type="checkbox" checked={selectedIds.has(item.id)} onChange={() => toggleSelected(item.id)} />
                        <SnapshotImage snapshotImage={item.crop} contain compact />
                        <span className="min-w-0">
                          <span className="block truncate font-mono text-sm font-bold">{item.plate}</span>
                          <span className="block text-[10px] text-muted-foreground">{(item.confidence * 100).toFixed(0)}% · {new Date(item.timestamp).toLocaleDateString()}</span>
                          <span className="mt-1 block text-[10px] text-cyan-700 dark:text-cyan-300">
                            {groupOpinionsBusy && !groupOpinions[item.id] ? 'Meminta saran engine…' : 'Engine lain:'}
                          </span>
                          {(groupOpinions[item.id] ?? []).slice(0, 2).map((opinion) => (
                            <button
                              key={`${item.id}-${opinion.plate}`}
                              type="button"
                              className="mr-1 mt-1 rounded border bg-background px-1.5 py-0.5 font-mono text-[11px] font-bold hover:bg-muted"
                              onClick={() => setGroupPlate(opinion.plate)}
                            >
                              {opinion.plate} ({(opinion.confidence * 100).toFixed(0)}%)
                            </button>
                          ))}
                        </span>
                      </label>
                    ))}
                  </div>
                </div>
              ))}
            </div>
            <div className="flex items-center gap-2 border-t pt-3">
              <Input value={groupPlate} onChange={(event) => setGroupPlate(event.target.value.toUpperCase())} placeholder="Plat benar untuk data terpilih" className="font-mono uppercase" />
              <Button onClick={() => void applyGroupCorrection()} disabled={groupsBusy || selectedIds.size === 0 || !groupPlate.trim()}>
                Koreksi {selectedIds.size || ''} data
              </Button>
            </div>
          </DialogContent>
        </Dialog>

        {/* Pagination Controls */}
        <div className="flex flex-col sm:flex-row items-center justify-between gap-3 pt-2">
          <div className="text-xs sm:text-sm text-muted-foreground text-center sm:text-left">
            Showing {showingStart} to {showingEnd} of {total} entries
          </div>
          <div className="flex items-center space-x-1 sm:space-x-2">
            <Button
              variant="outline"
              size="sm"
              className="h-8 w-8 p-0 sm:h-9 sm:w-auto sm:px-3"
              onClick={() => onPageChange(1)}
              disabled={page <= 1 || isLoading || isError}
              title="First Page"
            >
              <ChevronsLeft className="h-4 w-4" />
            </Button>
            <Button
              variant="outline"
              size="sm"
              className="h-8 w-8 p-0 sm:h-9 sm:w-auto sm:px-3"
              onClick={() => onPageChange(page - 1)}
              disabled={page <= 1 || isLoading || isError}
              title="Previous Page"
            >
              <ChevronLeft className="h-4 w-4" />
            </Button>
            <span className="text-xs sm:text-sm font-medium px-1 sm:px-2 whitespace-nowrap">
              Page {page} of {totalPages || 1}
            </span>
            <Button
              variant="outline"
              size="sm"
              className="h-8 w-8 p-0 sm:h-9 sm:w-auto sm:px-3"
              onClick={() => onPageChange(page + 1)}
              disabled={page >= totalPages || isLoading || isError}
              title="Next Page"
            >
              <ChevronRight className="h-4 w-4" />
            </Button>
            <Button
              variant="outline"
              size="sm"
              className="h-8 w-8 p-0 sm:h-9 sm:w-auto sm:px-3"
              onClick={() => onPageChange(totalPages)}
              disabled={page >= totalPages || isLoading || isError}
              title="Last Page"
            >
              <ChevronsRight className="h-4 w-4" />
            </Button>
          </div>
        </div>
      </CardContent>
    </Card>
  );
}
