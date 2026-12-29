import { useEffect, useMemo, useRef, useState } from 'react';
import { Loader2, Eye, Save, PencilLine, RotateCcw, Bot, WandSparkles } from 'lucide-react';

import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Button } from '@/components/ui/button';
import { Badge } from '@/components/ui/badge';
import { Input } from '@/components/ui/input';
import { useGetSnapshot } from '@/lib/rust_api/schema';
import { AXIOS_INSTANCE } from '@/lib/rust_api/custom-axios';
import { getErrorMessage } from '@/src/main';
import { replaceCorrectionChar } from '@/lib/plate-correction-utils';
import { resolvePlateReview, type PlateReviewResult } from '@/lib/plate-review-utils';
import PerspectiveCropEditor, { type PerspectivePoint } from './PerspectiveCropEditor';
import ZoomableImage from './ZoomableImage';
import SnapshotImage from './SnapshotImage';
import { clampRectifyPoints } from './perspective-rectify-utils';
import { hasTextEntryFocus, isKeyboardViewportOpen } from '@/lib/keyboard-visibility-utils';
import {
  fleetPrefillCandidate,
  referencePlate,
  selectReferenceSuggestion,
  type HistoryFleetCandidate,
  type HistoryFleetResponse,
  type HistoryReferenceCandidate,
} from '@/lib/history-reference-utils';
import type { AnomalyCategory, HistoryAnomalyCategory } from './HistoryAnomalyTags';
import PlateBadge from './PlateBadge';

export interface CorrectablePlate {
  id?: number | null;
  plate: string;
  confidence?: number;
  plate_raw?: string | null;
  raw_scores?: string | null;
  plate_crop?: string | null;
  plate_crop_original?: string | null;
  snapshot_image?: string | null;
  is_correct?: boolean | null;
  corrected_plate?: string | null;
  anomaly_categories?: HistoryAnomalyCategory[];
}

/** Split layout RI (prefix huruf, blok angka, suffix huruf) — sama dengan backend. */
function layoutOf(text: string): { p: number; d: number; s: number } | null {
  for (let p = 1; p <= 2; p++) {
    for (let d = 1; d <= 4; d++) {
      const s = text.length - p - d;
      if (s < 1 || s > 3) continue;
      let ok = true;
      for (let i = 0; i < text.length; i++) {
        const c = text[i];
        if (c === '?') continue;
        const isLetter = i < p || i >= p + d;
        if (!isLetter && i === p && c === '0') {
          ok = false; // angka tengah tidak boleh diawali 0
          break;
        }
        if (isLetter ? !/[A-Z]/.test(c) : !/[0-9]/.test(c)) {
          ok = false;
          break;
        }
      }
      if (ok) return { p, d, s };
    }
  }
  return null;
}

function defaultCropPoints(source: 'original' | 'full_frame'): PerspectivePoint[] {
  return source === 'full_frame'
    ? [[38, 32], [62, 32], [62, 58], [38, 58]]
    : [[5, 8], [95, 8], [95, 92], [5, 92]];
}

function formatSpaced(chars: string[]): { text: string; layout: ReturnType<typeof layoutOf> } {
  const joined = chars.join('');
  const layout = layoutOf(joined);
  if (!layout) return { text: joined, layout: null };
  const { p, d, s } = layout;
  return {
    text: `${joined.slice(0, p)} ${joined.slice(p, p + d)} ${joined.slice(p + d, p + d + s)}`,
    layout,
  };
}

/** Ambil skor per karakter dari raw_scores (selaras dengan plate_raw alfanumerik). */
function parseRawScores(plate: CorrectablePlate): number[] {
  let scores: number[] = [];
  try {
    const parsed = JSON.parse(plate.raw_scores ?? '[]');
    if (Array.isArray(parsed)) scores = parsed.map(Number);
  } catch {
    scores = [];
  }
  const rawChars = (plate.plate_raw ?? '')
    .split('')
    .filter((c) => /[A-Za-z0-9]/.test(c));
  if (rawChars.length !== scores.length) return [];
  const norm = plate.plate.split('');
  if (rawChars.length !== norm.length) return [];
  if (rawChars.some((c, i) => c.toUpperCase() !== norm[i])) return [];
  return scores;
}

export default function PlateCorrectDialog({
  plate,
  open,
  onOpenChange,
  onDone,
  categories = [],
  categoriesLoading = false,
  cameraName,
}: {
  plate: CorrectablePlate | null;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onDone?: () => void;
  categories?: AnomalyCategory[];
  categoriesLoading?: boolean;
  cameraName?: (cameraId?: number | null) => string;
}) {
  const [chars, setChars] = useState<string[]>([]);
  const [busy, setBusy] = useState<'save' | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [selectedAnomalyIds, setSelectedAnomalyIds] = useState<number[]>([]);
  const [decision, setDecision] = useState<'correct' | 'revise' | 'unverifiable' | null>(null);
  const [review, setReview] = useState<PlateReviewResult | null>(null);
  const [secondOpinion, setSecondOpinion] = useState<{
    model: string;
    suggestions: { plate: string; raw: string; confidence: number }[];
  } | null>(null);
  const [secondOpinionLoading, setSecondOpinionLoading] = useState(false);
  const [secondOpinionError, setSecondOpinionError] = useState<string | null>(null);
  const [referenceCandidates, setReferenceCandidates] = useState<HistoryReferenceCandidate[]>([]);
  const [referenceLoading, setReferenceLoading] = useState(false);
  const [referenceError, setReferenceError] = useState<string | null>(null);
  const [fleetCandidates, setFleetCandidates] = useState<HistoryFleetCandidate[]>([]);
  const [fleetLoading, setFleetLoading] = useState(false);
  const [fleetError, setFleetError] = useState<string | null>(null);
  const [fleetPrefillPlate, setFleetPrefillPlate] = useState<string | null>(null);
  const interactionRef = useRef(0);
  const revisionRef = useRef<HTMLDivElement | null>(null);

  const scrollToRevision = () => {
    window.setTimeout(() => {
      revisionRef.current?.scrollIntoView({ behavior: 'smooth', block: 'center' });
    }, 80);
  };
  const [derivedImage, setDerivedImage] = useState<{
    mode: 'gray' | 'rectify' | 'esrgan';
    url: string;
    method?: string;
    score?: number;
    points?: [number, number][];
    saved: boolean;
  } | null>(null);
  const [derivedBusy, setDerivedBusy] = useState<'gray' | 'rectify' | 'esrgan' | null>(null);
  const [manualEditor, setManualEditor] = useState(false);
  const [manualSource, setManualSource] = useState<'original' | 'full_frame'>('original');
  const [manualPoints, setManualPoints] = useState<PerspectivePoint[]>(defaultCropPoints('original'));
  const [localRectifiedName, setLocalRectifiedName] = useState<string | null>(null);
  const [showRectifyPoints, setShowRectifyPoints] = useState(false);
  const [imageSize, setImageSize] = useState<{ width: number; height: number } | null>(null);

  useEffect(() => {
    if (!open || !plate) return;
    const initial = (plate.plate || '')
      .toUpperCase()
      .replace(/[^A-Z0-9?]/g, '')
      .split('');
    setChars(initial);
    setSelectedAnomalyIds((plate.anomaly_categories ?? []).map((category) => category.id));
    setDecision(plate.is_correct === false && plate.corrected_plate ? 'revise' : null);
    interactionRef.current = 0;
    setFleetCandidates([]);
    setFleetLoading(false);
    setFleetError(null);
    setFleetPrefillPlate(null);
    setReview(null);
    setError(null);
    setBusy(null);
    setDerivedBusy(null);
    setManualEditor(false);
    setManualSource('original');
    setManualPoints(defaultCropPoints('original'));
    setLocalRectifiedName(null);
    setShowRectifyPoints(false);
    setImageSize(null);
    setDerivedImage((previous) => {
      if (previous) URL.revokeObjectURL(previous.url);
      return null;
    });
  }, [open, plate?.id, plate?.plate]);

  const generateDerivedImage = async (
    mode: 'gray' | 'rectify' | 'esrgan',
    points?: PerspectivePoint[],
    source?: 'original' | 'full_frame',
  ): Promise<boolean> => {
    if (!plate?.id) return false;
    setDerivedBusy(mode);
    setError(null);
    let saved = false;
    try {
      const result = await AXIOS_INSTANCE.post<{
        filename: string;
        method?: string;
        score?: number;
        points?: [number, number][];
      }>(`/api/history/${plate.id}/enhance/${mode}`, {
        points: points?.length === 4 ? points : undefined,
        source: source,
      });
      saved = mode === 'rectify' && points?.length === 4;
      if (saved) {
        setLocalRectifiedName(result.data.filename);
        onDone?.();
      }
      const image = await AXIOS_INSTANCE.get<Blob>(
        `/api/snapshot/${encodeURIComponent(result.data.filename)}`,
        { responseType: 'blob' },
      );
      const url = URL.createObjectURL(image.data);
      setDerivedImage((previous) => {
        if (previous) URL.revokeObjectURL(previous.url);
        return {
          mode,
          url,
          method: result.data.method,
          score: result.data.score,
          points: result.data.points,
          saved,
        };
      });
      setShowRectifyPoints(false);
      return true;
    } catch (err) {
      const status = (err as { response?: { status?: number } })?.response?.status;
      if (saved) {
        setError('Crop sudah tersimpan, tetapi preview gagal dimuat.');
      } else if (mode === 'rectify' && status === 422) {
        setDerivedImage((previous) => {
          if (previous) URL.revokeObjectURL(previous.url);
          return null;
        });
        setShowRectifyPoints(false);
        setError('Sudut plat belum terdeteksi dengan yakin. Gunakan Atur 4 titik.');
      } else if (mode === 'rectify') {
        setError(points?.length === 4
          ? 'Gagal menyimpan hasil koreksi perspektif.'
          : 'Layanan koreksi perspektif sedang tidak tersedia.');
      } else {
        setError(getErrorMessage(err) || 'Gagal membuat gambar bantuan');
      }
      return false;
    } finally {
      setDerivedBusy(null);
    }
  };

  useEffect(() => {
    if (!open || !plate?.id || !plate.plate_crop) {
      setSecondOpinion(null);
      setSecondOpinionError(null);
      return;
    }

    let cancelled = false;
    setSecondOpinion(null);
    setSecondOpinionError(null);
    setSecondOpinionLoading(true);
    AXIOS_INSTANCE.post<{
      model: string;
      suggestions: { plate: string; raw: string; confidence: number }[];
    }>(`/api/history/${plate.id}/second-opinion`)
      .then((response) => {
        if (!cancelled) setSecondOpinion(response.data);
      })
      .catch((err) => {
        if (!cancelled) setSecondOpinionError(getErrorMessage(err) || 'Saran model tidak tersedia');
      })
      .finally(() => {
        if (!cancelled) setSecondOpinionLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [open, plate?.id, plate?.plate_crop]);

  useEffect(() => {
    if (!open || !plate?.id) {
      setReferenceCandidates([]);
      setReferenceError(null);
      return;
    }

    let cancelled = false;
    setReferenceCandidates([]);
    setReferenceError(null);
    setReferenceLoading(true);
    AXIOS_INSTANCE.get<HistoryReferenceCandidate[]>(`/api/history/${plate.id}/similar`)
      .then((response) => {
        if (!cancelled) setReferenceCandidates(response.data ?? []);
      })
      .catch((err) => {
        if (!cancelled) setReferenceError(getErrorMessage(err) || 'Pembanding history tidak tersedia');
      })
      .finally(() => {
        if (!cancelled) setReferenceLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [open, plate?.id]);

  useEffect(() => {
    if (!open || !plate?.id) {
      setFleetCandidates([]);
      setFleetError(null);
      setFleetLoading(false);
      setFleetPrefillPlate(null);
      return;
    }

    let cancelled = false;
    const interactionAtStart = interactionRef.current;
    setFleetCandidates([]);
    setFleetError(null);
    setFleetPrefillPlate(null);
    setFleetLoading(true);
    AXIOS_INSTANCE.get<HistoryFleetResponse>(`/api/history/${plate.id}/history-candidates`)
      .then((response) => {
        if (cancelled) return;
        const data = response.data;
        setFleetCandidates(data?.doubtful ? data.candidates ?? [] : []);
        const candidate = fleetPrefillCandidate(data);
        if (candidate && interactionRef.current === interactionAtStart) {
          // Siapkan kandidat di buffer revisi tanpa memilih Revisi/mengubah keputusan;
          // operator tetap memilih sendiri apakah OCR sudah benar atau perlu revisi.
          setChars(candidate.plate.split(''));
          setReview(null);
          setError(null);
          setFleetPrefillPlate(candidate.plate);
        }
      })
      .catch((err) => {
        if (!cancelled) setFleetError(getErrorMessage(err) || 'Kandidat history tidak tersedia');
      })
      .finally(() => {
        if (!cancelled) setFleetLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [open, plate?.id]);

  const originalName = plate?.plate_crop_original || plate?.snapshot_image || '';
  const rectifiedName = localRectifiedName || plate?.plate_crop || '';
  const fullFrameName = plate?.snapshot_image || '';
  const { data: originalImage, isLoading: originalLoading } = useGetSnapshot(originalName);
  const { data: rectifiedImage } = useGetSnapshot(rectifiedName);
  const { data: fullFrameImage } = useGetSnapshot(fullFrameName);
  const [imageUrl, setImageUrl] = useState<string | null>(null);
  const [rectifiedUrl, setRectifiedUrl] = useState<string | null>(null);
  const [fullFrameUrl, setFullFrameUrl] = useState<string | null>(null);
  useEffect(() => {
    if (!fullFrameImage) {
      setFullFrameUrl(null);
      return;
    }
    const url = URL.createObjectURL(fullFrameImage);
    setFullFrameUrl(url);
    return () => URL.revokeObjectURL(url);
  }, [fullFrameImage]);
  useEffect(() => {
    if (!originalImage) {
      setImageUrl(null);
      return;
    }
    const url = URL.createObjectURL(originalImage);
    setImageUrl(url);
    return () => URL.revokeObjectURL(url);
  }, [originalImage]);
  useEffect(() => {
    if (!rectifiedImage) {
      setRectifiedUrl(null);
      return;
    }
    const url = URL.createObjectURL(rectifiedImage);
    setRectifiedUrl(url);
    return () => URL.revokeObjectURL(url);
  }, [rectifiedImage]);
  const snapshotName = originalName;

  const scores = useMemo(() => (plate ? parseRawScores(plate) : []), [plate]);
  const original = useMemo(
    () =>
      (plate?.plate ?? '')
        .toUpperCase()
        .replace(/[^A-Z0-9?]/g, '')
        .split(''),
    [plate],
  );

  const { text: spaced, layout } = useMemo(() => formatSpaced(chars), [chars]);
  const valid = Boolean(layout) && chars.some((c) => c !== '?');
  const editing = decision === 'revise';
  const unverifiable = decision === 'unverifiable';
  const [keyboardOpen, setKeyboardOpen] = useState(false);

  useEffect(() => {
    if (!open || !editing || manualEditor || typeof window === 'undefined') {
      setKeyboardOpen(false);
      return;
    }
    const viewport = window.visualViewport;
    if (!viewport) return;

    const updateKeyboardState = () => {
      const active = document.activeElement;
      const textEntryFocused = hasTextEntryFocus({
        tagName: active?.tagName,
        contentEditable: active?.getAttribute('contenteditable'),
      });
      setKeyboardOpen(
        isKeyboardViewportOpen({
          viewportHeight: viewport.height,
          layoutHeight: window.innerHeight,
          textEntryFocused,
        }),
      );
    };

    viewport.addEventListener('resize', updateKeyboardState);
    viewport.addEventListener('scroll', updateKeyboardState);
    return () => {
      viewport.removeEventListener('resize', updateKeyboardState);
      viewport.removeEventListener('scroll', updateKeyboardState);
    };
  }, [editing, manualEditor, open]);

  const focusRevisionField = (input: HTMLInputElement) => {
    setKeyboardOpen(true);
    window.setTimeout(() => {
      if (input.isConnected) input.scrollIntoView({ block: 'center', inline: 'nearest' });
    }, 250);
  };
  const keyboardCompact = keyboardOpen && editing && !manualEditor;

  const chooseDecision = (next: 'correct' | 'revise' | 'unverifiable') => {
    interactionRef.current += 1;
    setReview(null);
    setError(null);
    setDecision(next);
    if (next === 'correct') setChars(original);
    if (next === 'revise') scrollToRevision();
  };

  const setCharAt = (i: number, value: string) => {
    interactionRef.current += 1;
    setReview(null);
    setChars((prev) => replaceCorrectionChar(prev, i, value));
  };

  const onTextChange = (value: string) => {
    interactionRef.current += 1;
    setReview(null);
    setChars(value.toUpperCase().replace(/[^A-Z0-9?]/g, '').split(''));
  };

  const referenceSuggestion = useMemo(
    () => selectReferenceSuggestion(referenceCandidates),
    [referenceCandidates],
  );

  const applyReference = (candidate: HistoryReferenceCandidate) => {
    setDecision('revise');
    onTextChange(referencePlate(candidate));
    scrollToRevision();
  };

  const applyFleetCandidate = (candidate: HistoryFleetCandidate) => {
    setDecision('revise');
    onTextChange(candidate.plate);
    setFleetPrefillPlate(candidate.plate);
    scrollToRevision();
  };

  const reviewChanges = () => {
    if (!decision) {
      setError('Pilih hasil pemeriksaan terlebih dahulu');
      return;
    }
    if (decision === 'revise' && !valid) {
      setError(
        "Plat harus berbentuk: 1–2 huruf + 1–4 angka + 1–3 huruf (boleh '?' untuk yang tidak yakin)",
      );
      return;
    }
    setError(null);
    setReview(resolvePlateReview({
      unverifiable,
      original: original.join(''),
      edited: decision === 'correct' ? original.join('') : chars.join(''),
      formatted: spaced,
    }));
  };

  const save = async () => {
    if (!plate?.id || !review) return;
    setBusy('save');
    setError(null);
    try {
      await AXIOS_INSTANCE.patch(`/api/history/${plate.id}/verify`, {
        correct: review.status === 'verified',
        corrected_plate: review.correctedPlate,
        verification_status: review.status === 'unverifiable' ? 'unverifiable' : null,
        anomaly_category_ids: [...new Set(selectedAnomalyIds)].sort((a, b) => a - b),
      });
      onDone?.();
      onOpenChange(false);
    } catch (err) {
      setError(getErrorMessage(err) || 'Gagal menyimpan review');
    } finally {
      setBusy(null);
    }
  };

  const tileClass = (i: number) => {
    const edited = chars[i] !== original[i] || chars.length !== original.length;
    if (edited) return 'border-amber-500 bg-amber-500/10';
    const sc = scores[i];
    if (typeof sc === 'number' && sc < 0.7) return 'border-red-400/80 bg-red-500/10';
    if (typeof sc === 'number' && sc < 0.85) return 'border-orange-400/60 bg-orange-500/5';
    return 'border-border';
  };

  const tile = (i: number) => (
    <div key={`tile-${i}`} className="flex flex-col items-center gap-0.5">
      <Input
        value={chars[i] ?? ''}
        onChange={(e) => setCharAt(i, e.target.value)}
        onFocus={(event) => focusRevisionField(event.currentTarget)}
        onBlur={() => setKeyboardOpen(false)}
        maxLength={1}
        disabled={busy !== null}
        aria-label={`Karakter ke-${i + 1}`}
        title={
          typeof scores[i] === 'number'
            ? `OCR yakin ${(scores[i] * 100).toFixed(0)}%`
            : undefined
        }
        className={`h-12 w-9 px-0 text-center font-mono text-2xl font-bold uppercase ${tileClass(i)}`}
      />
      {typeof scores[i] === 'number' && (
        <span
          className={`text-[9px] leading-none ${
            scores[i] < 0.7 ? 'text-destructive' : 'text-muted-foreground'
          }`}
        >
          {(scores[i] * 100).toFixed(0)}%
        </span>
      )}
    </div>
  );

  const group = (from: number, to: number) => (
    <div className="flex items-end gap-1" key={`grp-${from}-${to}`}>
      {chars.slice(from, to).map((_, k) => tile(from + k))}
    </div>
  );

  const tiles = layout
    ? [
        group(0, layout.p),
        group(layout.p, layout.p + layout.d),
        group(layout.p + layout.d, chars.length),
      ]
    : [group(0, chars.length)];

  const badgePlate = plate?.corrected_plate?.trim() || plate?.plate || '';
  const fastAlprSuggestions = (secondOpinion?.suggestions ?? []).filter(
    (suggestion) => suggestion.plate !== original.join(''),
  );
  const selectedAnomalyNames = categories
    .filter((category) => selectedAnomalyIds.includes(category.id))
    .map((category) => category.name);
  const reviewTitle =
    review?.status === 'verified'
      ? 'Benar'
      : review?.status === 'corrected'
        ? 'Revisi'
        : 'Tidak dapat diverifikasi';

  return (
    <Dialog open={open} onOpenChange={(v) => !busy && onOpenChange(v)}>
      <DialogContent className="flex h-[100dvh] max-h-[100dvh] min-h-0 w-full max-w-none flex-col gap-0 overflow-hidden rounded-none p-0 sm:h-[min(90vh,860px)] sm:max-h-[min(90vh,860px)] sm:w-full sm:max-w-5xl sm:rounded-xl">
        <DialogHeader className="shrink-0 border-b px-4 py-3 pr-10">
          <DialogTitle className="flex items-center gap-2">
            <PencilLine className="h-4 w-4" /> Verifikasi plat
          </DialogTitle>
          <DialogDescription className="hidden text-xs sm:block">
            Tentukan hasil pemeriksaan, perbaiki teks bila perlu, lalu periksa sebelum menyimpan.
            Perubahan plat juga dipakai untuk belajar OCR berikutnya.
          </DialogDescription>
        </DialogHeader>

        <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden md:flex-row">
          {(plate?.snapshot_image || plate?.plate_crop_original || plate?.plate_crop) && (
            <aside className={`relative z-0 flex max-h-[40vh] min-h-0 shrink-0 flex-col gap-2 overflow-y-auto border-b bg-slate-950/95 p-2 md:max-h-none md:w-[42%] md:border-b-0 md:border-r md:p-3 ${keyboardCompact ? 'hidden md:flex' : ''}`}>
              {plate?.snapshot_image && (
                <div className="flex shrink-0 flex-col overflow-hidden rounded-lg border border-slate-800 bg-slate-950 p-1.5">
                  <div className="mb-1 flex items-center justify-between gap-2">
                    <p className="text-[11px] text-slate-400">Full frame</p>
                    {badgePlate && <PlateBadge plate={badgePlate} size="md" />}
                  </div>
                  {fullFrameUrl ? (
                    <ZoomableImage src={fullFrameUrl} alt="Foto full frame" maxHeightClass="h-[18vh] md:h-[34vh]" />
                  ) : (
                    <div className="flex min-h-24 items-center justify-center text-xs text-slate-500">Memuat gambar…</div>
                  )}
                </div>
              )}

              <div className="grid shrink-0 grid-cols-2 gap-2">
                <div className="rounded-lg border bg-slate-950 p-2">
                  <p className="mb-1 text-[11px] text-slate-400">Crop asli Rust</p>
                  <div className="flex min-h-16 items-center justify-center overflow-hidden">
                    {imageUrl ? (
                      <div className="relative inline-block max-w-full">
                        <img
                          src={imageUrl}
                          alt="Crop plat asli Rust"
                          className="block max-h-20 w-auto max-w-full rounded object-contain sm:max-h-24"
                          onLoad={(event) => setImageSize({ width: event.currentTarget.naturalWidth, height: event.currentTarget.naturalHeight })}
                        />
                        {showRectifyPoints && derivedImage?.points?.length === 4 && imageSize && (
                          <svg className="pointer-events-none absolute inset-0 h-full w-full" viewBox={`0 0 ${imageSize.width} ${imageSize.height}`} preserveAspectRatio="none">
                            <polygon points={clampRectifyPoints(derivedImage.points, imageSize.width, imageSize.height).map(([x, y]) => `${x},${y}`).join(' ')} fill="rgba(34,211,238,.16)" stroke="#22d3ee" strokeWidth={Math.max(1, imageSize.width / 240)} />
                          </svg>
                        )}
                      </div>
                    ) : <span className="text-xs text-slate-500">{originalLoading || snapshotName ? 'Memuat gambar…' : 'Tidak ada crop asli'}</span>}
                  </div>
                </div>
                <div className="rounded-lg border bg-slate-950 p-2">
                  <p className="mb-1 text-[11px] text-slate-400">Crop rectified</p>
                  <div className="flex min-h-16 items-center justify-center overflow-hidden">
                    {rectifiedUrl ? <img src={rectifiedUrl} alt="Crop plat rectified" className="block max-h-20 w-auto max-w-full rounded object-contain sm:max-h-24" /> : <span className="text-xs text-slate-500">Belum tersedia</span>}
                  </div>
                </div>
              </div>

              <details className="shrink-0 rounded-md border bg-muted/20 p-2">
                <summary className="cursor-pointer select-none text-[11px] font-medium text-muted-foreground">Perbaiki crop</summary>
                <div className="mt-2 flex flex-wrap gap-1.5">
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    className="h-8 gap-1 text-xs"
                    disabled={!plate?.id || derivedBusy !== null}
                    onClick={() => generateDerivedImage('gray')}
                  >
                    {derivedBusy === 'gray' ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <WandSparkles className="h-3.5 w-3.5" />}
                    Gray / bersihkan
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    className="h-8 gap-1 text-xs"
                    disabled={!plate?.id || derivedBusy !== null}
                    onClick={() => generateDerivedImage('esrgan')}
                  >
                    {derivedBusy === 'esrgan' ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <WandSparkles className="h-3.5 w-3.5" />}
                    ESRGAN / perjelas
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    className="h-8 gap-1 text-xs"
                    disabled={!plate?.id || derivedBusy !== null}
                    onClick={() => generateDerivedImage('rectify')}
                  >
                    {derivedBusy === 'rectify' && !manualEditor ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <WandSparkles className="h-3.5 w-3.5" />}
                    Otomatis flatkan
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    className="h-8 gap-1 text-xs"
                    disabled={!plate?.id || derivedBusy !== null}
                    onClick={() => {
                      setManualPoints(defaultCropPoints(manualSource));
                      setManualEditor(true);
                    }}
                  >
                    <WandSparkles className="h-3.5 w-3.5" />
                    Atur 4 titik
                  </Button>
                </div>
                {derivedImage?.points?.length === 4 && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    className="mt-1 h-7 px-2 text-[11px]"
                    onClick={() => setShowRectifyPoints((value) => !value)}
                  >
                    {showRectifyPoints ? 'Sembunyikan sudut' : 'Tampilkan sudut'}
                  </Button>
                )}
              </details>

              {derivedImage && (
                <div className="shrink-0 rounded-lg border border-cyan-500/30 bg-cyan-500/5 p-2">
                  <p className="mb-1 text-[11px] text-muted-foreground">
                    {derivedImage.saved
                      ? 'Tersimpan sebagai crop pilihan — crop asli tetap tersedia'
                      : 'Preview bantuan — gambar asli tetap di atas'}
                    {derivedImage.method && ` · metode ${derivedImage.method}`}
                    {typeof derivedImage.score === 'number' && ` · skor ${(derivedImage.score * 100).toFixed(0)}%`}
                  </p>
                  <img
                    src={derivedImage.url}
                    alt={
                      derivedImage.mode === 'gray'
                        ? 'Crop gray bersih'
                        : derivedImage.mode === 'rectify'
                          ? 'Crop perspektif diluruskan'
                          : 'Crop ESRGAN'
                    }
                    className="max-h-36 w-auto max-w-full rounded object-contain"
                  />
                </div>
              )}
            </aside>
          )}
          <div className="min-h-0 min-w-0 flex-1 overflow-x-hidden overflow-y-auto overscroll-contain p-3 pb-8 sm:p-4">
          {manualEditor ? (
            <div className="flex min-h-0 flex-col gap-2 md:h-full">
              <div className="flex flex-wrap items-center gap-3 rounded-md border bg-muted/30 p-2 text-[11px]">
                <span className="text-muted-foreground">Sumber 4 titik:</span>
                <label className="flex cursor-pointer items-center gap-1.5">
                  <input
                    type="radio"
                    name="manual-crop-source"
                    checked={manualSource === 'original'}
                    onChange={() => {
                      setManualSource('original');
                      setManualPoints(defaultCropPoints('original'));
                    }}
                  />
                  Crop asli Rust
                </label>
                <label className={`flex items-center gap-1.5 ${fullFrameUrl ? 'cursor-pointer' : 'opacity-50'}`}>
                  <input
                    type="radio"
                    name="manual-crop-source"
                    checked={manualSource === 'full_frame'}
                    disabled={!fullFrameUrl}
                    onChange={() => {
                      setManualSource('full_frame');
                      setManualPoints(defaultCropPoints('full_frame'));
                    }}
                  />
                  Full frame (bisa untuk crop yang terpotong)
                </label>
                {badgePlate && <PlateBadge plate={badgePlate} size="sm" className="ml-auto" />}
              </div>
              {(manualSource === 'full_frame' ? fullFrameUrl : imageUrl) ? (
                <PerspectiveCropEditor
                  key={manualSource}
                  imageUrl={(manualSource === 'full_frame' ? fullFrameUrl : imageUrl) as string}
                  points={manualPoints}
                  onPointsChange={setManualPoints}
                />
              ) : (
                <p className="text-xs text-muted-foreground">Sumber gambar belum tersedia.</p>
              )}
            </div>
          ) : (
          <div className="space-y-3">
          {editing && (imageUrl || rectifiedUrl) && (
            <div className="sticky top-0 z-20 -mx-3 border-b border-border/80 bg-background/95 px-3 py-2 shadow-sm backdrop-blur sm:hidden">
              <div className="flex items-center gap-2">
                <p className="shrink-0 text-[11px] font-medium text-muted-foreground">Referensi</p>
                <div className="flex min-w-0 flex-1 gap-2">
                  {imageUrl && (
                    <div className="flex min-w-0 flex-1 items-center gap-1.5 rounded-md border bg-slate-950 p-1">
                      <img src={imageUrl} alt="Referensi crop asli Rust" className="h-12 min-w-0 flex-1 rounded object-contain" />
                      <span className="shrink-0 text-[10px] text-slate-300">Rust</span>
                    </div>
                  )}
                  {rectifiedUrl && (
                    <div className="flex min-w-0 flex-1 items-center gap-1.5 rounded-md border bg-slate-950 p-1">
                      <img src={rectifiedUrl} alt="Referensi crop rectified" className="h-12 min-w-0 flex-1 rounded object-contain" />
                      <span className="shrink-0 text-[10px] text-slate-300">Rectified</span>
                    </div>
                  )}
                </div>
              </div>
            </div>
          )}
          <div className="rounded-lg border bg-muted/20 p-2.5 sm:p-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <p className="text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
                Bacaan OCR
              </p>
              {typeof plate?.confidence === 'number' && (
                <Badge variant="secondary" className="text-xs">
                  yakin {(plate.confidence * 100).toFixed(0)}%
                </Badge>
              )}
            </div>
            <p className="mt-1 font-mono text-2xl font-bold tracking-wider sm:text-3xl">
              {formatSpaced(original).text || plate?.plate || '—'}
            </p>
            {plate?.plate_raw && plate.plate_raw.replace(/\s+/g, '').toUpperCase() !== original.join('') && (
              <p className="mt-1 font-mono text-[11px] text-muted-foreground">
                raw: {plate.plate_raw}
              </p>
            )}
          </div>

          <div>
            <p className="mb-1.5 text-xs font-semibold">Hasil pemeriksaan</p>
            <div className="grid grid-cols-3 gap-2">
              {([
                ['correct', 'Benar', 'Bacaan sesuai gambar'],
                ['revise', 'Revisi', 'Ubah teks plat'],
                ['unverifiable', 'Tidak dapat diverifikasi', 'Gambar tidak cukup jelas'],
              ] as const).map(([value, title, hint]) => (
                <button
                  key={value}
                  type="button"
                  aria-pressed={decision === value}
                  disabled={busy !== null}
                  onClick={() => chooseDecision(value)}
                  className={`rounded-lg border p-2 text-left transition-colors sm:p-2.5 ${
                    decision === value
                      ? value === 'correct'
                        ? 'border-emerald-500 bg-emerald-500/10'
                        : value === 'revise'
                          ? 'border-sky-500 bg-sky-500/10'
                          : 'border-muted-foreground/50 bg-muted/50'
                      : 'border-border bg-muted/20 hover:bg-muted/40'
                  }`}
                >
                  <span className="block text-[11px] font-semibold sm:text-xs">{title}</span>
                  <span className="mt-0.5 hidden text-[11px] text-muted-foreground sm:block">{hint}</span>
                </button>
              ))}
            </div>
          </div>

          {(fleetLoading || fleetError || fleetCandidates.length > 0) && (
            <div className="space-y-2 rounded-lg border border-amber-500/30 bg-amber-500/5 p-2.5 sm:p-3">
              <div className="flex items-start justify-between gap-2">
                <div>
                  <p className="text-xs font-semibold text-amber-700 dark:text-amber-300">Kandidat history (armada)</p>
                  <p className="text-[11px] text-muted-foreground">
                    History VERIFIED/CORRECTED lintas kamera; kandidat terkuat diisikan bila ragu.
                  </p>
                </div>
                {fleetLoading && <Loader2 className="h-4 w-4 shrink-0 animate-spin text-amber-600" />}
              </div>
              {fleetError ? (
                <p className="text-[11px] text-muted-foreground">{fleetError}</p>
              ) : (
                <>
                  {fleetPrefillPlate && chars.join('') === fleetPrefillPlate && (
                    <p className="rounded-md border border-amber-500/40 bg-background/70 p-2 text-[11px]">
                      Kandidat history <span className="font-mono font-semibold">{fleetPrefillPlate}</span> sudah disiapkan. Pilih <strong>Revisi</strong> bila kandidat ini sesuai, atau <strong>Benar</strong> bila bacaan OCR sudah tepat.
                    </p>
                  )}
                  <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
                    {fleetCandidates.map((candidate) => (
                      <div
                        key={candidate.plate}
                        className={`flex min-w-0 flex-col gap-2 rounded-md border bg-background/60 p-2 ${
                          fleetPrefillPlate === candidate.plate ? 'border-amber-500/70 ring-1 ring-amber-500/40' : ''
                        }`}
                      >
                        {candidate.crop && (
                          <SnapshotImage
                            snapshotImage={candidate.crop}
                            contain
                            compact
                            plate={candidate.plate}
                          />
                        )}
                        <div className="min-w-0 space-y-1">
                          <PlateBadge plate={candidate.plate} size="sm" />
                          <p className="text-[10px] text-muted-foreground">
                            {candidate.count}× terlihat · {candidate.verified_count} verified / {candidate.corrected_count} corrected
                          </p>
                          <p className="truncate text-[10px] text-muted-foreground">
                            {candidate.camera_ids.map((id) => cameraName?.(id) ?? `Kamera ${id}`).join(', ') || 'Kamera -'}
                          </p>
                          <p className="truncate text-[10px] text-muted-foreground">
                            Terakhir: {new Date(candidate.last_seen).toLocaleString()}
                          </p>
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            className="mt-1 h-auto min-h-7 w-full whitespace-normal px-2 py-1 text-[11px] leading-tight"
                            onClick={() => applyFleetCandidate(candidate)}
                            disabled={busy !== null}
                          >
                            Gunakan plat ini
                          </Button>
                        </div>
                      </div>
                    ))}
                  </div>
                </>
              )}
            </div>
          )}

          {(secondOpinionLoading || secondOpinionError || fastAlprSuggestions.length > 0) && (
            <div className="flex flex-wrap items-center gap-2 rounded-md border bg-muted/20 px-2.5 py-2 text-[11px]">
              <Bot className="h-3.5 w-3.5 text-cyan-700 dark:text-cyan-300" />
              {secondOpinionLoading ? (
                <span className="flex items-center gap-1.5 text-muted-foreground">
                  <Loader2 className="h-3.5 w-3.5 animate-spin" /> Memeriksa saran model…
                </span>
              ) : secondOpinionError ? (
                <span className="text-muted-foreground">{secondOpinionError}</span>
              ) : fastAlprSuggestions.length > 0 ? (
                <>
                  <span className="font-medium text-muted-foreground">Saran FastALPR:</span>
                  {fastAlprSuggestions.slice(0, 2).map((suggestion, index) => (
                    <div key={`${suggestion.plate}-${index}`} className="flex items-center gap-1.5">
                      <button
                        type="button"
                        className="rounded-lg transition-transform hover:scale-[1.03] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-cyan-400"
                        title={`Gunakan saran ${suggestion.plate} dan buka editor revisi`}
                        aria-label={`Gunakan saran ${suggestion.plate}`}
                        onClick={() => {
                          setDecision('revise');
                          onTextChange(suggestion.plate);
                          scrollToRevision();
                        }}
                      >
                        <PlateBadge plate={suggestion.plate} size="sm" />
                      </button>
                      <span className="rounded-full bg-background px-1.5 py-0.5 text-[11px] font-semibold text-muted-foreground">
                        {(suggestion.confidence * 100).toFixed(0)}%
                      </span>
                    </div>
                  ))}
                </>
              ) : null}
            </div>
          )}

          {(referenceLoading || referenceError || referenceCandidates.length > 0) && (
            <details className="rounded-md border border-violet-500/30 bg-violet-500/5 p-2.5">
              <summary className="flex cursor-pointer select-none items-center justify-between gap-2 text-xs font-semibold text-violet-700 dark:text-violet-300">
                <span>History sekitar waktu ini{referenceCandidates.length ? ` · ${referenceCandidates.length}` : ''}</span>
                {referenceLoading && <Loader2 className="h-4 w-4 shrink-0 animate-spin text-violet-600" />}
              </summary>
              <div className="mt-2 space-y-2">
                {referenceError ? (
                  <p className="text-[11px] text-muted-foreground">{referenceError}</p>
                ) : (
                  <>
                    {referenceSuggestion && (
                      <div className="flex flex-col gap-2 rounded-md border border-violet-500/40 bg-background/70 p-2 sm:flex-row sm:items-center sm:justify-between">
                        <div className="flex min-w-0 items-center gap-2">
                          <span className="text-[11px] font-medium text-muted-foreground">Saran plat:</span>
                          <PlateBadge plate={referencePlate(referenceSuggestion)} size="sm" />
                        </div>
                        <Button
                          type="button"
                          size="sm"
                          className="h-8 w-full sm:w-auto"
                          onClick={() => applyReference(referenceSuggestion)}
                          disabled={busy !== null}
                        >
                          Pakai
                        </Button>
                      </div>
                    )}
                    <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
                      {referenceCandidates.map((candidate) => (
                        <div key={candidate.id} className="flex min-w-0 flex-col gap-2 rounded-md border bg-background/60 p-2">
                          {candidate.crop && (
                            <SnapshotImage
                              snapshotImage={candidate.crop}
                              contain
                              compact
                              plate={referencePlate(candidate)}
                            />
                          )}
                          <div className="min-w-0 space-y-1">
                            <PlateBadge plate={referencePlate(candidate)} size="sm" />
                            <p className="truncate text-[10px] text-muted-foreground">
                              {cameraName?.(candidate.camera_id) ?? `Kamera ${candidate.camera_id ?? '-'}`}
                            </p>
                            <p className="truncate text-[10px] text-muted-foreground">
                              {new Date(candidate.timestamp).toLocaleString()}
                            </p>
                            <Button
                              type="button"
                              variant="outline"
                              size="sm"
                              className="mt-1 h-auto min-h-7 w-full whitespace-normal px-2 py-1 text-[11px] leading-tight"
                              onClick={() => applyReference(candidate)}
                              disabled={busy !== null}
                            >
                              Pakai
                            </Button>
                          </div>
                        </div>
                      ))}
                    </div>
                  </>
                )}
              </div>
            </details>
          )}

          {editing ? (
            <div ref={revisionRef} className="space-y-3">
              <div className="space-y-1.5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <p className="text-xs font-medium text-muted-foreground">Per bagian (klik & ubah)</p>
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    className="h-8 gap-1 px-2 text-xs"
                    onClick={() => {
                      setReview(null);
                      setChars(original);
                    }}
                    disabled={busy !== null}
                    title="Kembalikan hasil OCR awal"
                  >
                    <RotateCcw className="h-3.5 w-3.5" /> Kembalikan OCR
                  </Button>
                </div>
                <div className="flex flex-wrap items-end gap-3 rounded-lg border bg-muted/30 p-3">
                  {chars.length === 0 ? (
                    <span className="text-xs text-muted-foreground">(kosong)</span>
                  ) : (
                    tiles
                  )}
                </div>
              </div>

              <div className="space-y-1.5">
                <p className="text-xs font-medium text-muted-foreground">
                  Teks lengkap (bisa juga diketik / untuk menambah–menghapus karakter)
                </p>
                <Input
                  value={chars.join('')}
                  onChange={(e) => onTextChange(e.target.value)}
                  onFocus={(event) => focusRevisionField(event.currentTarget)}
                  onBlur={() => setKeyboardOpen(false)}
                  placeholder="mis. B1234XYZ atau B299?SGW"
                  className="font-mono uppercase"
                  disabled={busy !== null}
                  autoComplete="off"
                  spellCheck={false}
                />
                <p className="text-[11px] text-muted-foreground">
                  Kosongkan kotak = <code className="rounded bg-muted px-1">?</code>. Gunakan Teks lengkap untuk menambah/menghapus karakter.
                </p>
              </div>
              {!valid && chars.length > 0 && (
                <p className="text-xs text-destructive">
                  Harus berbentuk 1–2 huruf + 1–4 angka + 1–3 huruf (angka tengah tidak diawali
                  0; boleh '?' untuk yang tidak yakin)
                </p>
              )}
            </div>
          ) : (
            <p className="text-xs text-muted-foreground">
              {decision === null
                ? 'Pilih hasil pemeriksaan di atas untuk melanjutkan.'
                : unverifiable
                  ? 'Teks plat tidak diubah dan tidak dipakai untuk menentukan benar/revisi.'
                  : 'Bacaan OCR dianggap benar. Pilih Revisi bila ada teks yang perlu diperbaiki.'}
            </p>
          )}

          <details className="rounded-lg border bg-muted/20 p-2.5 sm:p-3">
            <summary className="cursor-pointer select-none text-xs font-semibold">
              Ketidaksesuaian (opsional){selectedAnomalyIds.length ? ` · ${selectedAnomalyIds.length} dipilih` : ''}
            </summary>
            <div className="mt-2 space-y-1.5">
            {categoriesLoading ? (
              <p className="text-[11px] text-muted-foreground">Memuat kategori…</p>
            ) : categories.length ? (
              <div className="flex flex-wrap gap-1.5">
                {categories
                  .filter((category) => category.is_active || selectedAnomalyIds.includes(category.id))
                  .map((category) => (
                    <label
                      key={category.id}
                      className={`inline-flex cursor-pointer items-center gap-1.5 rounded-full border px-2 py-1 text-[11px] ${
                        selectedAnomalyIds.includes(category.id)
                          ? 'border-primary bg-primary/10 font-medium'
                          : 'bg-background hover:bg-muted/60'
                      }`}
                    >
                      <input
                        type="checkbox"
                        className="h-3.5 w-3.5"
                        checked={selectedAnomalyIds.includes(category.id)}
                        onChange={(event) => {
                          setReview(null);
                          setSelectedAnomalyIds((previous) => event.target.checked
                            ? [...new Set([...previous, category.id])]
                            : previous.filter((id) => id !== category.id));
                        }}
                        disabled={busy !== null}
                      />
                      {category.name}{!category.is_active ? ' · nonaktif' : ''}
                    </label>
                  ))}
              </div>
            ) : (
              <p className="text-[11px] text-muted-foreground">Belum ada kategori.</p>
            )}
            </div>
          </details>

          {error && <p className="text-xs text-destructive">{error}</p>}
          </div>
          )}
          </div>
        </div>

        <div className={`flex shrink-0 flex-col gap-1.5 border-t bg-muted/50 p-2 pb-[calc(0.5rem+env(safe-area-inset-bottom))] sm:flex-row sm:items-center sm:justify-between sm:gap-2 sm:p-3 ${keyboardCompact ? 'hidden sm:flex' : ''}`}>
          <div className="min-w-0 flex-1 text-xs">
            {manualEditor ? (
              <>
                <p className="font-medium">Atur 4 titik</p>
                <p className="text-[11px] text-muted-foreground">
                  Geser keempat titik ke sudut plat, lalu klik Terapkan hasil.
                </p>
              </>
            ) : review ? (
              <>
                <p className="truncate font-semibold">
                  Akan disimpan: {reviewTitle}
                  {review.status === 'corrected' && review.correctedPlate ? (
                    <span className="ml-1 font-mono">{review.correctedPlate}</span>
                  ) : null}
                </p>
                <p className="truncate text-[11px] text-muted-foreground">
                  Ketidaksesuaian: {selectedAnomalyNames.length ? selectedAnomalyNames.join(', ') : 'tidak ada'}
                </p>
              </>
            ) : decision === null ? (
              <>
                <p className="font-medium">Belum dipilih</p>
                <p className="text-[11px] text-muted-foreground">Pilih hasil pemeriksaan di atas.</p>
              </>
            ) : (
              <>
                <p className="font-medium">Belum diperiksa</p>
                <p className="text-[11px] text-muted-foreground">
                  Pilihan: {decision === 'correct' ? 'Benar' : decision === 'revise' ? 'Revisi' : 'Tidak dapat diverifikasi'} · klik Periksa.
                </p>
              </>
            )}
          </div>
          <div className="flex shrink-0 flex-wrap items-center justify-end gap-2">
            {manualEditor ? (
              <>
                <Button
                  type="button"
                  variant="ghost"
                  disabled={derivedBusy === 'rectify'}
                  onClick={() => setManualEditor(false)}
                >
                  Batal
                </Button>
                <Button
                  type="button"
                  className="gap-1"
                  disabled={derivedBusy === 'rectify' || !(manualSource === 'full_frame' ? fullFrameUrl : imageUrl)}
                  onClick={() => {
                    generateDerivedImage('rectify', manualPoints, manualSource).then((success) => {
                      if (success) setManualEditor(false);
                    });
                  }}
                >
                  {derivedBusy === 'rectify' ? <Loader2 className="h-4 w-4 animate-spin" /> : <WandSparkles className="h-4 w-4" />}
                  Terapkan hasil
                </Button>
              </>
            ) : (
              <>
                <Button
                  type="button"
                  variant="ghost"
                  disabled={busy !== null}
                  onClick={() => onOpenChange(false)}
                >
                  Batal
                </Button>
                {review ? (
                  <>
                    <Button
                      type="button"
                      variant="outline"
                      disabled={busy !== null}
                      onClick={() => setReview(null)}
                    >
                      Ubah
                    </Button>
                    <Button type="button" className="gap-1" disabled={busy !== null} onClick={() => void save()}>
                      {busy === 'save' ? <Loader2 className="h-4 w-4 animate-spin" /> : <Save className="h-4 w-4" />}
                      Simpan
                    </Button>
                  </>
                ) : (
                  <Button
                    type="button"
                    className="gap-1"
                    disabled={busy !== null || decision === null || (editing && !valid)}
                    onClick={reviewChanges}
                  >
                    <Eye className="h-4 w-4" /> Periksa
                  </Button>
                )}
              </>
            )}
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
