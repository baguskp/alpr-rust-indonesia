import { useState, useEffect } from 'react';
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
import SnapshotImage from './SnapshotImage';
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
import { useCameras } from '@/lib/cameras';
import PlateCorrectDialog from './PlateCorrectDialog';
import PlateBadge from './PlateBadge';
import {
  type HistoryFleetCandidate,
  type HistoryFleetResponse,
} from '@/lib/history-reference-utils';
import { AXIOS_INSTANCE } from '@/lib/rust_api/custom-axios';
import { getErrorMessage } from '@/src/main';
import { resolveBulkVerification } from '@/lib/plate-review-utils';
import { visibleSimilarGroups, type SimilarGroupEntry } from '@/lib/similar-groups-utils';
import HistoryAnomalyTags, { type AnomalyCategory, type HistoryAnomalyCategory } from './HistoryAnomalyTags';
import AnomalyReportDialog from './AnomalyReportDialog';
import { Download, CheckCircle2, XCircle } from 'lucide-react';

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
  anomaly_categories?: HistoryAnomalyCategory[];
};

function displayedPlate(plate: PlateReadWithCamera): string {
  return plate.corrected_plate?.trim() || plate.plate;
}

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

function VerifyCell({
  plate,
  onDone,
  categories,
  categoriesLoading,
  cameraName,
  onFindSimilar,
  readOnly = false,
}: {
  plate: PlateReadWithCamera;
  onDone?: () => void;
  categories: AnomalyCategory[];
  categoriesLoading: boolean;
  cameraName?: (cameraId?: number | null) => string;
  onFindSimilar?: () => void;
  readOnly?: boolean;
}) {
  const verificationStatus = plate.verification_status?.toUpperCase();
  const verified = plate.is_correct !== null && plate.is_correct !== undefined;
  const corrected = verificationStatus === 'CORRECTED' || (
    verificationStatus == null &&
    plate.is_correct === false &&
    Boolean(plate.corrected_plate) &&
    !plate.corrected_plate?.includes('?')
  );
  const [correctOpen, setCorrectOpen] = useState(false);

  if (verified || verificationStatus === 'UNVERIFIABLE') {
    const status = verificationStatus === 'UNVERIFIABLE'
      ? {
          label: 'Tidak dapat diverifikasi',
          className: 'border-border bg-muted/50 text-muted-foreground',
          icon: <Archive size={14} />,
        }
      : corrected
        ? {
            label: `Dikoreksi${plate.corrected_plate ? ` · ${plate.corrected_plate}` : ''}`,
            className: 'border-sky-500/30 bg-sky-500/10 text-sky-700 dark:text-sky-300',
            icon: <CheckCircle2 size={14} />,
          }
        : plate.is_correct
          ? {
              label: 'Benar',
              className: 'border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300',
              icon: <CheckCircle2 size={14} />,
            }
          : {
              label: plate.corrected_plate ?? 'Salah',
              className: 'border-destructive/30 bg-destructive/10 text-destructive',
              icon: <XCircle size={14} />,
            };

    return (
      <div className="flex flex-col items-start gap-1.5">
        <span
          className={`inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-[11px] font-medium ${status.className}`}
          title={plate.corrected_plate ? `Seharusnya: ${plate.corrected_plate}` : undefined}
        >
          {status.icon}
          {status.label}
        </span>
        {!readOnly && (
          <>
            <div className="flex flex-wrap gap-1">
              <Button
                variant="outline"
                size="sm"
                className="h-7 px-2 text-[11px]"
                onClick={() => setCorrectOpen(true)}
              >
                Periksa ulang
              </Button>
              {onFindSimilar && (
                <Button
                  variant="ghost"
                  size="sm"
                  className="h-7 gap-1 px-2 text-[11px]"
                  onClick={onFindSimilar}
                >
                  <Search size={12} /> Cari mirip
                </Button>
              )}
            </div>
            <PlateCorrectDialog
              plate={plate}
              open={correctOpen}
              onOpenChange={setCorrectOpen}
              onDone={onDone}
              categories={categories}
              categoriesLoading={categoriesLoading}
              cameraName={cameraName}
            />
          </>
        )}
      </div>
    );
  }

  return (
    <>
      <div className="flex flex-col items-start gap-1.5">
        <span className="inline-flex items-center gap-1.5 rounded-full border border-amber-500/30 bg-amber-500/10 px-2 py-0.5 text-[11px] font-medium text-amber-700 dark:text-amber-300">
          <AlertCircle size={14} /> Belum diverifikasi
        </span>
        {!readOnly && (
          <div className="flex flex-wrap gap-1">
            <Button
              variant="outline"
              size="sm"
              className="h-7 px-2 text-[11px]"
              onClick={() => setCorrectOpen(true)}
            >
              Periksa
            </Button>
            {onFindSimilar && (
              <Button
                variant="ghost"
                size="sm"
                className="h-7 gap-1 px-2 text-[11px]"
                onClick={onFindSimilar}
              >
                <Search size={12} /> Cari mirip
              </Button>
            )}
          </div>
        )}
      </div>
      {!readOnly && (
        <PlateCorrectDialog
          plate={plate}
          open={correctOpen}
          onOpenChange={setCorrectOpen}
          onDone={onDone}
          categories={categories}
          categoriesLoading={categoriesLoading}
          cameraName={cameraName}
        />
      )}
    </>
  );
}

function FleetCandidatesGrid({
  candidates,
  cameraName,
  onPick,
  compact = false,
}: {
  candidates: HistoryFleetCandidate[];
  cameraName: (cameraId?: number | null) => string;
  onPick: (candidate: HistoryFleetCandidate) => void;
  compact?: boolean;
}) {
  if (!candidates.length) return null;
  return (
    <div className={compact ? 'grid grid-cols-1 gap-2 sm:grid-cols-2' : 'grid gap-2 sm:grid-cols-2 lg:grid-cols-3'}>
      {candidates.map((candidate) => (
        <div key={candidate.plate} className="flex min-w-0 items-center gap-2 rounded-md border bg-background/80 p-2">
          {candidate.crop ? (
            <SnapshotImage
              snapshotImage={candidate.crop}
              contain
              plate={candidate.plate}
              sizeClass="h-14 w-20"
            />
          ) : (
            <div className="flex h-14 w-20 shrink-0 items-center justify-center rounded border bg-muted text-[10px] text-muted-foreground">
              No crop
            </div>
          )}
          <div className="min-w-0 flex-1 space-y-0.5">
            <div className="flex min-w-0 flex-wrap items-center gap-1.5">
              <PlateBadge plate={candidate.plate} size="sm" />
              <span className="text-[10px] text-muted-foreground">{candidate.count}×</span>
            </div>
            <p className="truncate text-[10px] text-muted-foreground">
              {candidate.verified_count} verified · {candidate.corrected_count} corrected
            </p>
            <p className="truncate text-[10px] text-muted-foreground">
              {candidate.camera_ids.map((id) => cameraName(id)).join(', ') || 'Kamera -'}
            </p>
            <p className="truncate text-[10px] text-muted-foreground">
              {new Date(candidate.last_seen).toLocaleString()}
            </p>
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="h-7 shrink-0 px-2 text-[11px]"
            onClick={() => onPick(candidate)}
          >
            {compact ? 'Pilih' : 'Tampilkan'}
          </Button>
        </div>
      ))}
    </div>
  );
}

function HistoryPagination({
  page,
  totalPages,
  total,
  perPage,
  isBusy,
  isError,
  onPageChange,
}: {
  page: number;
  totalPages: number;
  total: number;
  perPage: number;
  isBusy: boolean;
  isError: boolean;
  onPageChange: (page: number) => void;
}) {
  const showingStart = total === 0 ? 0 : (page - 1) * perPage + 1;
  const showingEnd = Math.min(page * perPage, total);
  const lastPage = Math.max(totalPages, 1);

  return (
    <div className="flex flex-col items-center justify-between gap-3 sm:flex-row">
      <div className="text-center text-xs text-muted-foreground sm:text-left">
        Showing {showingStart} to {showingEnd} of {total} entries
      </div>
      <div className="flex items-center space-x-1 sm:space-x-2">
        <Button
          variant="outline"
          size="sm"
          className="h-8 w-8 p-0 sm:h-9 sm:w-auto sm:px-3"
          onClick={() => onPageChange(1)}
          disabled={page <= 1 || isBusy || isError}
          title="First Page"
        >
          <ChevronsLeft className="h-4 w-4" />
        </Button>
        <Button
          variant="outline"
          size="sm"
          className="h-8 w-8 p-0 sm:h-9 sm:w-auto sm:px-3"
          onClick={() => onPageChange(page - 1)}
          disabled={page <= 1 || isBusy || isError}
          title="Previous Page"
        >
          <ChevronLeft className="h-4 w-4" />
        </Button>
        <span className="whitespace-nowrap px-1 text-xs font-medium sm:px-2 sm:text-sm">
          Page {page} of {lastPage}
        </span>
        <Button
          variant="outline"
          size="sm"
          className="h-8 w-8 p-0 sm:h-9 sm:w-auto sm:px-3"
          onClick={() => onPageChange(page + 1)}
          disabled={page >= lastPage || isBusy || isError}
          title="Next Page"
        >
          <ChevronRight className="h-4 w-4" />
        </Button>
        <Button
          variant="outline"
          size="sm"
          className="h-8 w-8 p-0 sm:h-9 sm:w-auto sm:px-3"
          onClick={() => onPageChange(lastPage)}
          disabled={page >= lastPage || isBusy || isError}
          title="Last Page"
        >
          <ChevronsRight className="h-4 w-4" />
        </Button>
      </div>
    </div>
  );
}

interface HistoryProps {
  cameraFilter?: string;
  onCameraFilterChange?: (value: string) => void;
  statusFilter?: string;
  onStatusFilterChange?: (value: string) => void;
  anomalyCategoryFilter?: string;
  onAnomalyCategoryFilterChange?: (value: string) => void;
  minConfidence?: string;
  onMinConfidenceChange?: (value: string) => void;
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
  isFetching?: boolean;
  isError?: boolean;
  onReload?: () => void;
  canOperate?: boolean;
}

export default function History({
  cameraFilter = '',
  onCameraFilterChange,
  statusFilter = '',
  onStatusFilterChange,
  anomalyCategoryFilter = '',
  onAnomalyCategoryFilterChange,
  minConfidence = '',
  onMinConfidenceChange,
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
  isFetching = false,
  isError = false,
  onReload,
  canOperate = true,
}: HistoryProps) {
  const [searchInput, setSearchInput] = useState(search);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [zipBusy, setZipBusy] = useState(false);
  const [zipError, setZipError] = useState<string | null>(null);
  const [cropExportBusy, setCropExportBusy] = useState(false);
  const [cropExportError, setCropExportError] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<number>>(new Set());
  const [bulkOpen, setBulkOpen] = useState(false);
  const [bulkPlate, setBulkPlate] = useState('');
  const [bulkBusy, setBulkBusy] = useState(false);
  const [bulkError, setBulkError] = useState<string | null>(null);
  const [bulkConfirmOpen, setBulkConfirmOpen] = useState(false);
  const [groupConfirmOpen, setGroupConfirmOpen] = useState(false);
  const [bulkUnverifiableOpen, setBulkUnverifiableOpen] = useState(false);
  const [bulkUnverifiableBusy, setBulkUnverifiableBusy] = useState(false);
  const [bulkUnverifiableError, setBulkUnverifiableError] = useState<string | null>(null);
  const [bulkOpinions, setBulkOpinions] = useState<Record<number, Array<{ plate: string; confidence: number }>>>({});
  const [bulkSimilar, setBulkSimilar] = useState<Record<number, Array<{ id: number; plate: string; confidence: number; camera_id?: number | null; timestamp: string; score: number }>>>({});
  const [groupOpen, setGroupOpen] = useState(false);
  const [groupsBusy, setGroupsBusy] = useState(false);
  const [groupsError, setGroupsError] = useState<string | null>(null);
  const [similarGroups, setSimilarGroups] = useState<Array<{ items: Array<SimilarGroupEntry & { crop: string }> }>>([]);
  const [groupPlate, setGroupPlate] = useState('');
  const [groupOpinions, setGroupOpinions] = useState<Record<number, Array<{ plate: string; confidence: number }>>>({});
  const [groupOpinionsBusy, setGroupOpinionsBusy] = useState(false);
  const [reportOpen, setReportOpen] = useState(false);
  const [anomalyCategories, setAnomalyCategories] = useState<AnomalyCategory[]>([]);
  const [anomalyCategoriesLoading, setAnomalyCategoriesLoading] = useState(true);
  const [anomalyCategoriesError, setAnomalyCategoriesError] = useState<string | null>(null);
  const [fleetSearchCandidates, setFleetSearchCandidates] = useState<HistoryFleetCandidate[]>([]);
  const [fleetSearchLoading, setFleetSearchLoading] = useState(false);
  const [fleetSearchError, setFleetSearchError] = useState<string | null>(null);
  const [fleetSearchOpen, setFleetSearchOpen] = useState(false);
  const [fleetSearchHiddenFor, setFleetSearchHiddenFor] = useState<string | null>(null);
  const [fleetModalOpen, setFleetModalOpen] = useState(false);
  const [fleetModalPlate, setFleetModalPlate] = useState('');
  const [fleetModalLoading, setFleetModalLoading] = useState(false);
  const [fleetModalError, setFleetModalError] = useState<string | null>(null);
  const [fleetModalCandidates, setFleetModalCandidates] = useState<HistoryFleetCandidate[]>([]);

  useEffect(() => {
    let cancelled = false;
    AXIOS_INSTANCE.get<AnomalyCategory[]>('/api/anomaly-categories')
      .then((response) => {
        if (!cancelled) setAnomalyCategories(response.data);
      })
      .catch((cause) => {
        if (!cancelled) setAnomalyCategoriesError(getErrorMessage(cause));
      })
      .finally(() => {
        if (!cancelled) setAnomalyCategoriesLoading(false);
      });
    return () => { cancelled = true; };
  }, []);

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

  const loadSimilarGroups = async () => {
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
    setSimilarGroups(visibleSimilarGroups(response.data, statusFilter));
  };

  const findSimilarGroups = async () => {
    setGroupOpen(true);
    setGroupsBusy(true);
    setGroupsError(null);
    try {
      await loadSimilarGroups();
    } catch (error) {
      setGroupsError(getErrorMessage(error) || 'Gagal mencari kelompok mirip');
    } finally {
      setGroupsBusy(false);
    }
  };

  const applyGroupCorrection = async () => {
    const target = groupPlate.trim();
    if (!target || selectedIds.size === 0) return;
    setGroupsBusy(true);
    setGroupsError(null);
    const currentPlate = new Map<number, string>();
    for (const group of similarGroups) {
      for (const item of group.items) currentPlate.set(item.id, item.plate);
    }
    const failed: number[] = [];
    for (const id of selectedIds) {
      try {
        await AXIOS_INSTANCE.patch(
          `/api/history/${id}/verify`,
          resolveBulkVerification(currentPlate.get(id) ?? '', target),
        );
      } catch {
        failed.push(id);
      }
    }
    setGroupConfirmOpen(false);
    if (failed.length > 0) {
      setGroupsError(`${failed.length} data gagal disimpan (ID: ${failed.join(', ')})`);
      setSelectedIds(new Set(failed));
    } else {
      setSelectedIds(new Set());
      setGroupPlate('');
      try {
        await loadSimilarGroups();
      } catch (error) {
        setGroupsError(getErrorMessage(error) || 'Gagal memuat ulang kelompok mirip');
      }
    }
    setGroupsBusy(false);
    onReload?.();
  };

  const toggleSelected = (id: number) => {
    if (!canOperate) return;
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
    const target = bulkPlate.trim();
    if (!target || selectedIds.size === 0) return;
    setBulkBusy(true);
    setBulkError(null);
    const failed: number[] = [];
    for (const id of selectedIds) {
      const current = plates.find((item) => item.id === id)?.plate ?? '';
      try {
        await AXIOS_INSTANCE.patch(
          `/api/history/${id}/verify`,
          resolveBulkVerification(current, target),
        );
      } catch {
        failed.push(id);
      }
    }
    setBulkConfirmOpen(false);
    setBulkBusy(false);
    if (failed.length > 0) {
      setBulkError(`${failed.length} data gagal disimpan (ID: ${failed.join(', ')})`);
      setSelectedIds(new Set(failed));
    } else {
      setSelectedIds(new Set());
      setBulkPlate('');
    }
    onReload?.();
  };

  const applyBulkUnverifiable = async () => {
    if (selectedIds.size === 0) return;
    setBulkUnverifiableBusy(true);
    setBulkUnverifiableError(null);
    const failed: number[] = [];
    for (const id of selectedIds) {
      try {
        await AXIOS_INSTANCE.patch(`/api/history/${id}/verify`, {
          correct: false,
          corrected_plate: null,
          verification_status: 'unverifiable',
        });
      } catch {
        failed.push(id);
      }
    }
    setBulkUnverifiableOpen(false);
    setBulkUnverifiableBusy(false);
    if (failed.length > 0) {
      setBulkUnverifiableError(`${failed.length} data gagal ditandai (ID: ${failed.join(', ')})`);
      setSelectedIds(new Set(failed));
    } else {
      setSelectedIds(new Set());
    }
    onReload?.();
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
  const exportDatasetCsv = () => {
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
  };
  const exportCropCorrections = async () => {
    setCropExportBusy(true);
    setCropExportError(null);
    try {
      const response = await AXIOS_INSTANCE.get<Blob>('/api/history/crop-corrections/export', {
        responseType: 'blob',
      });
      const url = URL.createObjectURL(response.data);
      const a = document.createElement('a');
      a.href = url;
      a.download = 'crop-corrections.zip';
      a.click();
      window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    } catch (e) {
      setCropExportError(getErrorMessage(e) || 'Gagal export koreksi crop');
    } finally {
      setCropExportBusy(false);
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

  useEffect(() => {
    const query = searchInput.trim().toUpperCase();
    if (query.length < 3 || fleetSearchHiddenFor === query) {
      setFleetSearchCandidates([]);
      setFleetSearchLoading(false);
      setFleetSearchError(null);
      setFleetSearchOpen(false);
      return;
    }

    let cancelled = false;
    setFleetSearchLoading(true);
    setFleetSearchError(null);
    const timer = window.setTimeout(() => {
      AXIOS_INSTANCE.get<{ query: string; candidates: HistoryFleetCandidate[] }>(
        `/api/history/fleet-search?q=${encodeURIComponent(query)}`,
      )
        .then((response) => {
          if (cancelled) return;
          setFleetSearchCandidates(response.data.candidates ?? []);
          setFleetSearchOpen(true);
        })
        .catch((cause) => {
          if (cancelled) return;
          setFleetSearchCandidates([]);
          setFleetSearchError(getErrorMessage(cause) || 'Kandidat history tidak tersedia');
          setFleetSearchOpen(true);
        })
        .finally(() => {
          if (!cancelled) setFleetSearchLoading(false);
        });
    }, 250);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [searchInput, fleetSearchHiddenFor]);

  const confidenceRangeInvalid = minConfidence !== '' && maxConfidence !== ''
    && Number(minConfidence) > Number(maxConfidence);

  const activeFilters: { key: string; label: string; clear: () => void }[] = [];
  if (search) {
    activeFilters.push({
      key: 'search',
      label: `Plat: ${search}`,
      clear: () => {
        setSearchInput('');
        onSearchChange('');
      },
    });
  }
  if (cameraFilter) {
    activeFilters.push({
      key: 'camera',
      label: `Kamera: ${cameraName(Number(cameraFilter))}`,
      clear: () => onCameraFilterChange?.(''),
    });
  }
  if (statusFilter) {
    const statusLabels: Record<string, string> = {
      unverified: 'Belum diverifikasi',
      verified: 'Sudah benar',
      corrected: 'Sudah dikoreksi',
      uncertain: 'Masih ragu (?)',
      unverifiable: 'Tidak dapat diverifikasi',
    };
    activeFilters.push({
      key: 'status',
      label: `Status: ${statusLabels[statusFilter] ?? statusFilter}`,
      clear: () => onStatusFilterChange?.(''),
    });
  }
  if (anomalyCategoryFilter) {
    const categoryLabel = anomalyCategoryFilter === 'all'
      ? 'Semua ketidaksesuaian'
      : anomalyCategories.find((category) => String(category.id) === anomalyCategoryFilter)?.name ?? `Kategori #${anomalyCategoryFilter}`;
    activeFilters.push({
      key: 'anomaly',
      label: `Ketidaksesuaian: ${categoryLabel}`,
      clear: () => onAnomalyCategoryFilterChange?.(''),
    });
  }
  if (minConfidence !== '' || maxConfidence !== '') {
    activeFilters.push({
      key: 'confidence',
      label: `Confidence: ${minConfidence || '0'}–${maxConfidence || '100'}%`,
      clear: () => {
        onMinConfidenceChange?.('');
        onMaxConfidenceChange?.('');
      },
    });
  }
  if (dateFrom || dateTo) {
    activeFilters.push({
      key: 'date',
      label: `Tanggal: ${dateFrom || '…'} s.d. ${dateTo || '…'}`,
      clear: () => {
        onDateFromChange?.('');
        onDateToChange?.('');
      },
    });
  }

  const pickFleetCandidate = (candidate: HistoryFleetCandidate) => {
    setFleetSearchHiddenFor(candidate.plate);
    setFleetSearchOpen(false);
    setSearchInput(candidate.plate);
    onSearchChange(candidate.plate);
    setFleetModalOpen(false);
  };

  const openFleetSimilar = async (plate: PlateReadWithCamera) => {
    if (!plate.id) return;
    setFleetModalPlate(displayedPlate(plate));
    setFleetModalOpen(true);
    setFleetModalLoading(true);
    setFleetModalError(null);
    setFleetModalCandidates([]);
    try {
      const response = await AXIOS_INSTANCE.get<HistoryFleetResponse>(
        `/api/history/${plate.id}/history-candidates?force=true`,
      );
      setFleetModalCandidates(response.data.candidates ?? []);
    } catch (cause) {
      setFleetModalError(getErrorMessage(cause) || 'Gagal mencari kandidat history');
    } finally {
      setFleetModalLoading(false);
    }
  };

  const resetFilters = () => {
    setSearchInput('');
    onSearchChange('');
    onCameraFilterChange?.('');
    onStatusFilterChange?.('');
    onAnomalyCategoryFilterChange?.('');
    onMinConfidenceChange?.('');
    onMaxConfidenceChange?.('');
    onDateFromChange?.('');
    onDateToChange?.('');
    onSortChange?.('time_desc');
    setFiltersOpen(false);
  };

  const similarSuggestions = [...new Map(
    Object.values(bulkSimilar).flat().map((item) => [item.id, item]),
  ).values()].filter((item) => !selectedIds.has(item.id));

  return (
    <Card>
      <CardHeader className="flex flex-col gap-4 pb-4 sm:flex-row sm:items-center sm:justify-between">
        <CardTitle className="flex items-center gap-2">
          Scan History
          {isFetching && <Loader2 className="h-4 w-4 animate-spin text-muted-foreground" aria-label="Memuat halaman" />}
        </CardTitle>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            className="gap-2"
            onClick={() => setReportOpen(true)}
          >
            <Download className="h-4 w-4" />
            Buat laporan ketidaksesuaian
          </Button>
          {canOperate && (
            <Button
              variant="outline"
              size="sm"
              className="gap-2"
              onClick={() => void findSimilarGroups()}
            >
              <Search className="h-4 w-4" />
              Cari kelompok mirip
            </Button>
          )}
          {canOperate && <details className="relative">
            <summary className="inline-flex h-9 cursor-pointer items-center gap-2 rounded-md border border-input px-3 text-sm font-medium hover:bg-accent">
              <Download className="h-4 w-4" /> Export ▾
            </summary>
            <div className="absolute right-0 z-20 mt-1 w-64 rounded-md border bg-background p-1 shadow-md">
              <button type="button" className="flex w-full items-center gap-2 rounded px-2 py-2 text-left text-xs hover:bg-muted" onClick={exportDatasetCsv}>
                <Download className="h-4 w-4" /> Export CSV
              </button>
              <button type="button" className="flex w-full items-center gap-2 rounded px-2 py-2 text-left text-xs hover:bg-muted" disabled={zipBusy} onClick={() => void exportZip()} title="ZIP: CSV + semua gambar crop, mengikuti filter yang aktif">
                {zipBusy ? <Loader2 className="h-4 w-4 animate-spin" /> : <Download className="h-4 w-4" />}
                Export ZIP (CSV+gambar)
              </button>
              <button type="button" className="flex w-full items-center gap-2 rounded px-2 py-2 text-left text-xs hover:bg-muted" disabled={cropExportBusy} onClick={() => void exportCropCorrections()} title="ZIP provenance koreksi crop + full frame untuk data belajar crop">
                {cropExportBusy ? <Loader2 className="h-4 w-4 animate-spin" /> : <Download className="h-4 w-4" />}
                Export koreksi crop
              </button>
            </div>
          </details>}
        </div>
      </CardHeader>
      <CardContent className="space-y-4">
        <div className="rounded-lg border bg-muted/20 p-3">
          <div className="grid gap-3 md:grid-cols-[minmax(0,2fr)_repeat(3,minmax(0,1fr))_auto] md:items-end">
            <div className="space-y-1 text-[11px] font-medium text-muted-foreground">
              <span>Cari plat</span>
              <div className="relative">
                <Search className="absolute left-2.5 top-2.5 h-4 w-4 text-muted-foreground" />
                <Input
                  placeholder="Cari plat... (boleh pakai ?)"
                  className="h-9 pl-9"
                  value={searchInput}
                  onChange={(e) => {
                    setSearchInput(e.target.value);
                    setFleetSearchHiddenFor(null);
                  }}
                />
              </div>
            </div>
            <label className="space-y-1 text-[11px] font-medium text-muted-foreground">
              Kamera
              <select
                value={cameraFilter}
                onChange={(e) => onCameraFilterChange?.(e.target.value)}
                className="h-9 w-full rounded-md border border-input bg-background px-2 text-sm font-normal text-foreground"
              >
                <option value="">Semua kamera</option>
                {(cameras ?? []).map((c) => (
                  <option key={c.id} value={String(c.id)}>
                    {c.name}
                  </option>
                ))}
              </select>
            </label>
            <label className="space-y-1 text-[11px] font-medium text-muted-foreground">
              Status verifikasi
              <select
                value={statusFilter}
                onChange={(e) => onStatusFilterChange?.(e.target.value)}
                className="h-9 w-full rounded-md border border-input bg-background px-2 text-sm font-normal text-foreground"
              >
                <option value="">Semua status</option>
                <option value="unverified">Belum diverifikasi</option>
                <option value="verified">Sudah benar</option>
                <option value="corrected">Sudah dikoreksi</option>
                <option value="uncertain">Masih ragu (?)</option>
                <option value="unverifiable">Tidak dapat diverifikasi</option>
              </select>
            </label>
            <label className="space-y-1 text-[11px] font-medium text-muted-foreground">
              Ketidaksesuaian
              <select
                value={anomalyCategoryFilter}
                onChange={(e) => onAnomalyCategoryFilterChange?.(e.target.value)}
                className="h-9 w-full rounded-md border border-input bg-background px-2 text-sm font-normal text-foreground"
              >
                <option value="">Semua data</option>
                <option value="all">Semua ketidaksesuaian</option>
                {anomalyCategories.map((category) => (
                  <option key={category.id} value={String(category.id)}>
                    {category.name}{category.is_active ? '' : ' (nonaktif)'}
                  </option>
                ))}
              </select>
            </label>
            <Button
              type="button"
              variant="outline"
              className="h-9 gap-1 md:hidden"
              onClick={() => setFiltersOpen((value) => !value)}
            >
              {filtersOpen ? 'Tutup filter' : `Filter${activeFilters.length ? ` (${activeFilters.length})` : ''}`}
            </Button>
          </div>
          <div className={`${filtersOpen ? 'grid' : 'hidden'} mt-3 gap-3 md:grid md:grid-cols-4 md:items-end`}>
            <div className="space-y-1 text-[11px] font-medium text-muted-foreground">
              Confidence (%)
              <div className="flex items-center gap-1">
                <Input
                  type="number"
                  min={0}
                  max={100}
                  step={5}
                  value={minConfidence}
                  onChange={(e) => onMinConfidenceChange?.(e.target.value)}
                  placeholder="Min"
                  aria-label="Confidence minimum persen"
                  className="h-9 w-full"
                />
                <span className="text-xs">–</span>
                <Input
                  type="number"
                  min={0}
                  max={100}
                  step={5}
                  value={maxConfidence}
                  onChange={(e) => onMaxConfidenceChange?.(e.target.value)}
                  placeholder="Max"
                  aria-label="Confidence maksimum persen"
                  className="h-9 w-full"
                />
              </div>
            </div>
            <label className="space-y-1 text-[11px] font-medium text-muted-foreground">
              Dari tanggal
              <Input
                type="date"
                value={dateFrom}
                onChange={(e) => onDateFromChange?.(e.target.value)}
                className="h-9 w-full"
              />
            </label>
            <label className="space-y-1 text-[11px] font-medium text-muted-foreground">
              Sampai tanggal
              <Input
                type="date"
                value={dateTo}
                onChange={(e) => onDateToChange?.(e.target.value)}
                className="h-9 w-full"
              />
            </label>
            <label className="space-y-1 text-[11px] font-medium text-muted-foreground">
              Urutkan
              <select
                value={sort}
                onChange={(e) => onSortChange?.(e.target.value)}
                className="h-9 w-full rounded-md border border-input bg-background px-2 text-sm font-normal text-foreground"
              >
                <option value="time_desc">Terbaru</option>
                <option value="time_asc">Terlama</option>
                <option value="confidence_desc">Confidence tertinggi</option>
                <option value="confidence_asc">Confidence terendah</option>
              </select>
            </label>
          </div>
          {fleetSearchOpen && (fleetSearchLoading || fleetSearchError || fleetSearchCandidates.length > 0) && (
            <div className="mt-3 space-y-2 rounded-md border bg-background p-2.5">
              <div className="flex items-center justify-between gap-2">
                <p className="text-xs font-semibold">
                  Kandidat history
                  <span className="font-normal text-muted-foreground"> untuk “{searchInput.trim()}”</span>
                </p>
                <div className="flex items-center gap-2">
                  {fleetSearchLoading && <Loader2 className="h-3.5 w-3.5 animate-spin text-muted-foreground" />}
                  <button
                    type="button"
                    className="text-xs text-muted-foreground hover:text-foreground"
                    onClick={() => setFleetSearchOpen(false)}
                    aria-label="Tutup kandidat history"
                  >
                    ✕
                  </button>
                </div>
              </div>
              {fleetSearchError ? (
                <p className="text-[11px] text-muted-foreground">{fleetSearchError}</p>
              ) : fleetSearchCandidates.length ? (
                <>
                  <FleetCandidatesGrid
                    candidates={fleetSearchCandidates.slice(0, 8)}
                    cameraName={cameraName}
                    onPick={pickFleetCandidate}
                    compact
                  />
                  {fleetSearchCandidates.length > 8 && (
                    <p className="text-[10px] text-muted-foreground">
                      Menampilkan 8 dari {fleetSearchCandidates.length} kandidat — persempit pencarian untuk melihat yang lain.
                    </p>
                  )}
                </>
              ) : (
                <p className="text-[11px] text-muted-foreground">Tidak ada kandidat plat yang cocok.</p>
              )}
            </div>
          )}
          {activeFilters.length > 0 && (
            <div className="mt-3 flex flex-wrap items-center gap-1.5 border-t pt-3">
              <span className="text-[11px] font-medium text-muted-foreground">Filter aktif:</span>
              {activeFilters.map((filter) => (
                <button
                  key={filter.key}
                  type="button"
                  onClick={filter.clear}
                  className="inline-flex items-center gap-1 rounded-full border bg-background px-2 py-0.5 text-[11px] hover:bg-muted"
                  title={`Hapus filter ${filter.key}`}
                >
                  {filter.label} <span aria-hidden="true">×</span>
                </button>
              ))}
              <Button
                type="button"
                variant="ghost"
                size="sm"
                className="h-7 px-2 text-[11px]"
                onClick={resetFilters}
              >
                Reset semua
              </Button>
            </div>
          )}
        </div>
        {confidenceRangeInvalid && <p role="alert" className="text-xs text-destructive">Confidence minimum tidak boleh lebih besar dari maksimum.</p>}
        {anomalyCategoriesError && <p role="alert" className="text-xs text-destructive">Kategori ketidaksesuaian gagal dimuat: {anomalyCategoriesError}</p>}
        {zipError && <p className="text-xs text-destructive">Export ZIP gagal: {zipError}</p>}
        {cropExportError && <p className="text-xs text-destructive">Export koreksi crop gagal: {cropExportError}</p>}
        {bulkUnverifiableError && <p role="alert" className="text-xs text-destructive">{bulkUnverifiableError}</p>}
        {canOperate && selectedIds.size > 0 && (
          <div className="flex flex-wrap items-center gap-2 rounded-md border bg-muted/40 p-2">
            <span className="text-sm">{selectedIds.size} data dipilih</span>
            <Button size="sm" onClick={() => { setBulkPlate(''); setBulkError(null); setBulkOpen(true); }}>
              Koreksi beberapa
            </Button>
            <Button
              size="sm"
              variant="outline"
              onClick={() => { setBulkUnverifiableError(null); setBulkUnverifiableOpen(true); }}
            >
              Tandai tidak dapat diverifikasi
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setSelectedIds(new Set())}>Batal pilih</Button>
          </div>
        )}
        <HistoryPagination
          page={page}
          totalPages={totalPages}
          total={total}
          perPage={perPage}
          isBusy={isLoading || isFetching}
          isError={isError}
          onPageChange={onPageChange}
        />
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
                {canOperate && (
                  <label className="flex items-center gap-2 text-xs text-muted-foreground">
                    <input type="checkbox" checked={selectedIds.has(p.id as number)} onChange={() => toggleSelected(p.id as number)} />
                    Pilih
                  </label>
                )}
                <SnapshotImage
                  snapshotImage={
                    (p as PlateReadWithCamera).plate_crop_original ??
                    (p as PlateReadWithCamera).plate_crop ??
                    (p as PlateReadWithCamera).plate_crop_enhanced ??
                    p.snapshot_image
                  }
                  plate={displayedPlate(p as PlateReadWithCamera)}
                />
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="flex items-start justify-between gap-2">
                    <span className="truncate font-mono text-base font-bold">{displayedPlate(p as PlateReadWithCamera)}</span>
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
                    <VerifyCell
                      plate={p as PlateReadWithCamera}
                      onDone={onReload}
                      categories={anomalyCategories}
                      categoriesLoading={anomalyCategoriesLoading}
                      cameraName={cameraName}
                      onFindSimilar={canOperate ? () => void openFleetSimilar(p as PlateReadWithCamera) : undefined}
                      readOnly={!canOperate}
                    />
                  </div>
                  <HistoryAnomalyTags
                    plateReadId={p.id as number}
                    categories={anomalyCategories}
                    current={(p as PlateReadWithCamera).anomaly_categories}
                    loading={anomalyCategoriesLoading}
                    onSaved={onReload}
                    readOnly={!canOperate}
                  />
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
                <TableHead>Ketidaksesuaian</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {isError ? (
                <TableRow>
                  <TableCell colSpan={8} className="text-center h-32 text-muted-foreground">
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
                  <TableCell colSpan={8} className="text-center h-24 text-muted-foreground">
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
                      {canOperate && (
                        <input type="checkbox" checked={selectedIds.has(p.id as number)} onChange={() => toggleSelected(p.id as number)} aria-label={`Pilih ${displayedPlate(p as PlateReadWithCamera)}`} />
                      )}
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
                          plate={displayedPlate(p as PlateReadWithCamera)}
                        />
                      </div>
                    </TableCell>
                    <TableCell
                      className="font-mono text-lg font-bold"
                      title={
                        (p as PlateReadWithCamera).plate_raw &&
                        (p as PlateReadWithCamera).plate_raw !== displayedPlate(p as PlateReadWithCamera)
                          ? `OCR mentah: ${(p as PlateReadWithCamera).plate_raw}`
                          : undefined
                      }
                    >
                      {displayedPlate(p as PlateReadWithCamera)}
                      {(p as PlateReadWithCamera).plate_raw &&
                        (p as PlateReadWithCamera).plate_raw !== displayedPlate(p as PlateReadWithCamera) && (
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
                      <VerifyCell
                        plate={p as PlateReadWithCamera}
                        onDone={onReload}
                        categories={anomalyCategories}
                        categoriesLoading={anomalyCategoriesLoading}
                        cameraName={cameraName}
                        onFindSimilar={canOperate ? () => void openFleetSimilar(p as PlateReadWithCamera) : undefined}
                        readOnly={!canOperate}
                      />
                    </TableCell>
                    <TableCell>
                      <HistoryAnomalyTags
                        plateReadId={p.id as number}
                        categories={anomalyCategories}
                        current={(p as PlateReadWithCamera).anomaly_categories}
                        loading={anomalyCategoriesLoading}
                        onSaved={onReload}
                        readOnly={!canOperate}
                      />
                    </TableCell>
                  </TableRow>
                ))
              ) : (
                <TableRow>
                  <TableCell colSpan={8} className="text-center h-24 text-muted-foreground">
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
                              plate={displayedPlate(p as PlateReadWithCamera)}
                            />
                          </div>
                          {(p as PlateReadWithCamera).plate_crop && (p as PlateReadWithCamera).plate_crop !== (p as PlateReadWithCamera).plate_crop_original && (
                            <div>
                              <span className="text-[10px] text-muted-foreground">Rectified</span>
                              <SnapshotImage snapshotImage={(p as PlateReadWithCamera).plate_crop} contain compact plate={displayedPlate(p as PlateReadWithCamera)} />
                            </div>
                          )}
                        </div>
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center justify-between gap-2">
                            <span className="font-mono text-lg font-bold">{displayedPlate(p as PlateReadWithCamera)}</span>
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
                <Button onClick={() => setBulkConfirmOpen(true)} disabled={bulkBusy || !bulkPlate.trim()}>
                  Periksa &amp; simpan koreksi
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
                        {canOperate && <input type="checkbox" checked={selectedIds.has(item.id)} onChange={() => toggleSelected(item.id)} />}
                        <SnapshotImage snapshotImage={item.crop} contain compact plate={item.plate} />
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
              <Button onClick={() => setGroupConfirmOpen(true)} disabled={groupsBusy || selectedIds.size === 0 || !groupPlate.trim()}>
                Periksa &amp; koreksi {selectedIds.size || ''} data
              </Button>
            </div>
          </DialogContent>
        </Dialog>

        <Dialog open={bulkConfirmOpen} onOpenChange={setBulkConfirmOpen}>
          <DialogContent className="max-h-[92vh] sm:max-w-3xl">
            <DialogHeader>
              <DialogTitle>Konfirmasi koreksi</DialogTitle>
              <DialogDescription>
                {selectedIds.size} data akan disimpan. Bacaan yang sudah sama dengan plat tujuan ditandai benar.
              </DialogDescription>
            </DialogHeader>
            <div className="flex items-center gap-2 rounded border bg-muted/30 p-2 text-sm">
              <span>Plat tujuan:</span>
              <span className="font-mono text-lg font-bold">{bulkPlate.trim()}</span>
            </div>
            <div className="max-h-[55vh] space-y-2 overflow-y-auto">
              {plates.filter((p) => selectedIds.has(p.id as number)).map((p) => (
                <div key={p.id} className="flex items-center gap-3 rounded border bg-muted/20 p-2">
                  <SnapshotImage
                    snapshotImage={
                      (p as PlateReadWithCamera).plate_crop_original ??
                      (p as PlateReadWithCamera).plate_crop ??
                      p.snapshot_image
                    }
                    contain
                    compact
                    plate={displayedPlate(p as PlateReadWithCamera)}
                  />
                  <span className="font-mono text-sm font-bold">{displayedPlate(p as PlateReadWithCamera)}</span>
                  <span className="text-muted-foreground">→</span>
                  <span className="font-mono text-sm font-bold">{bulkPlate.trim()}</span>
                  <span className="ml-auto text-xs text-muted-foreground">
                    {displayedPlate(p as PlateReadWithCamera) === bulkPlate.trim() ? 'Benar' : 'Dikoreksi'}
                  </span>
                </div>
              ))}
            </div>
            <div className="flex justify-end gap-2">
              <Button variant="outline" onClick={() => setBulkConfirmOpen(false)} disabled={bulkBusy}>Kembali</Button>
              <Button onClick={() => void applyBulkCorrection()} disabled={bulkBusy}>
                {bulkBusy ? 'Menyimpan…' : 'Simpan'}
              </Button>
            </div>
          </DialogContent>
        </Dialog>

        <Dialog open={groupConfirmOpen} onOpenChange={setGroupConfirmOpen}>
          <DialogContent className="max-h-[92vh] sm:max-w-3xl">
            <DialogHeader>
              <DialogTitle>Konfirmasi koreksi kelompok</DialogTitle>
              <DialogDescription>
                {selectedIds.size} data akan disimpan. Bacaan yang sudah sama dengan plat tujuan ditandai benar.
              </DialogDescription>
            </DialogHeader>
            <div className="flex items-center gap-2 rounded border bg-muted/30 p-2 text-sm">
              <span>Plat tujuan:</span>
              <span className="font-mono text-lg font-bold">{groupPlate.trim()}</span>
            </div>
            <div className="max-h-[55vh] space-y-2 overflow-y-auto">
              {similarGroups.flatMap((group) => group.items).filter((item) => selectedIds.has(item.id)).map((item) => (
                <div key={item.id} className="flex items-center gap-3 rounded border bg-muted/20 p-2">
                  <SnapshotImage snapshotImage={item.crop} contain compact plate={item.plate} />
                  <span className="font-mono text-sm font-bold">{item.plate}</span>
                  <span className="text-muted-foreground">→</span>
                  <span className="font-mono text-sm font-bold">{groupPlate.trim()}</span>
                  <span className="ml-auto text-xs text-muted-foreground">
                    {item.plate === groupPlate.trim() ? 'Benar' : 'Dikoreksi'}
                  </span>
                </div>
              ))}
            </div>
            <div className="flex justify-end gap-2">
              <Button variant="outline" onClick={() => setGroupConfirmOpen(false)} disabled={groupsBusy}>Kembali</Button>
              <Button onClick={() => void applyGroupCorrection()} disabled={groupsBusy}>
                {groupsBusy ? 'Menyimpan…' : 'Simpan'}
              </Button>
            </div>
          </DialogContent>
        </Dialog>

        <Dialog open={bulkUnverifiableOpen} onOpenChange={setBulkUnverifiableOpen}>
          <DialogContent className="max-h-[92vh] sm:max-w-3xl">
            <DialogHeader>
              <DialogTitle>Konfirmasi tidak dapat diverifikasi</DialogTitle>
              <DialogDescription>
                {selectedIds.size} data akan ditandai "Tidak dapat diverifikasi". Plat tidak dianggap benar
                maupun dikoreksi; tanda ketidaksesuaian yang sudah ada tetap dipertahankan.
              </DialogDescription>
            </DialogHeader>
            <div className="max-h-[55vh] space-y-2 overflow-y-auto">
              {plates.filter((p) => selectedIds.has(p.id as number)).map((p) => (
                <div key={p.id} className="flex items-center gap-3 rounded border bg-muted/20 p-2">
                  <SnapshotImage
                    snapshotImage={
                      (p as PlateReadWithCamera).plate_crop_original ??
                      (p as PlateReadWithCamera).plate_crop ??
                      p.snapshot_image
                    }
                    contain
                    compact
                    plate={displayedPlate(p as PlateReadWithCamera)}
                  />
                  <span className="font-mono text-sm font-bold">{displayedPlate(p as PlateReadWithCamera)}</span>
                </div>
              ))}
            </div>
            <div className="flex justify-end gap-2">
              <Button variant="outline" onClick={() => setBulkUnverifiableOpen(false)} disabled={bulkUnverifiableBusy}>
                Kembali
              </Button>
              <Button onClick={() => void applyBulkUnverifiable()} disabled={bulkUnverifiableBusy}>
                {bulkUnverifiableBusy ? 'Menyimpan…' : 'Tandai'}
              </Button>
            </div>
          </DialogContent>
        </Dialog>

        <Dialog open={fleetModalOpen} onOpenChange={setFleetModalOpen}>
          <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-4xl">
            <DialogHeader>
              <DialogTitle>Cari mirip: {fleetModalPlate}</DialogTitle>
              <DialogDescription>
                Kandidat plat dari seluruh history VERIFIED/CORRECTED lintas kamera berdasarkan kemiripan visual dan OCR.
              </DialogDescription>
            </DialogHeader>
            {fleetModalLoading ? (
              <div className="flex items-center justify-center gap-2 py-8 text-sm text-muted-foreground">
                <Loader2 className="h-4 w-4 animate-spin" /> Mencari kandidat…
              </div>
            ) : fleetModalError ? (
              <p className="text-sm text-destructive">{fleetModalError}</p>
            ) : fleetModalCandidates.length ? (
              <FleetCandidatesGrid
                candidates={fleetModalCandidates}
                cameraName={cameraName}
                onPick={pickFleetCandidate}
              />
            ) : (
              <p className="py-6 text-center text-sm text-muted-foreground">
                Tidak ada kandidat history yang mirip dengan plat ini.
              </p>
            )}
            <div className="flex justify-end">
              <Button variant="outline" onClick={() => setFleetModalOpen(false)}>Tutup</Button>
            </div>
          </DialogContent>
        </Dialog>

        <AnomalyReportDialog
          open={reportOpen}
          onOpenChange={setReportOpen}
          from={dateFrom || undefined}
          to={dateTo || undefined}
          cameraId={cameraFilter ? Number(cameraFilter) : undefined}
          categoryId={
            anomalyCategoryFilter && anomalyCategoryFilter !== 'all'
              ? Number(anomalyCategoryFilter)
              : undefined
          }
          plate={search}
        />

        <HistoryPagination
          page={page}
          totalPages={totalPages}
          total={total}
          perPage={perPage}
          isBusy={isLoading || isFetching}
          isError={isError}
          onPageChange={onPageChange}
        />
      </CardContent>
    </Card>
  );
}
