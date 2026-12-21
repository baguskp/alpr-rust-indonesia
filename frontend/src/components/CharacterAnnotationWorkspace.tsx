import { useCallback, useEffect, useRef, useState } from 'react';
import type { MouseEvent as ReactMouseEvent } from 'react';
import { Check, Download, Loader2, RefreshCw, Save, Trash2, X } from 'lucide-react';

import PerspectiveCropEditor, { type PerspectivePoint } from './PerspectiveCropEditor';

import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card';
import {
  CHARACTER_CLASSES,
  downloadCharacterAnnotationExport,
  getCharacterAnnotation,
  getCharacterAnnotationQueue,
  rejectCharacterAnnotation,
  rectifyCharacterAnnotation,
  reopenCharacterAnnotation,
  saveCharacterAnnotation,
  verifyCharacterAnnotation,
  type CharacterAnnotationDetail,
  type CharacterAnnotationQueueItem,
  type CharacterBox,
} from '@/lib/character-annotations';
import { AXIOS_INSTANCE } from '@/lib/rust_api/custom-axios';
import {
  ANNOTATION_STAGE_CLASS,
  DEFAULT_ANNOTATION_ZOOM,
  MAX_ANNOTATION_ZOOM,
  annotationBoxesEqual,
  canVerify,
  clampPixelPoint,
  movePixelBox,
  normalizedToPixels,
  pixelsToNormalized,
  proposeBoxesFromImage,
  resizePixelBox,
  updateAnnotationQueueItem,
  type PixelBox,
  type PixelPoint,
  type ResizeCorner,
} from '@/lib/character-annotation-utils';
import { getErrorMessage } from '@/src/main';

const MIN_BOX_PIXELS = 5;

type Interaction =
  | { mode: 'draw'; start: PixelPoint; current: PixelPoint }
  | { mode: 'move'; index: number; start: PixelPoint; origin: PixelBox }
  | { mode: 'resize'; index: number; start: PixelPoint; origin: PixelBox; corner: ResizeCorner }
  | null;

function statusLabel(status: CharacterAnnotationQueueItem['status']): string {
  if (status === 'DRAFT') return 'Draft';
  if (status === 'VERIFIED') return 'Verified';
  if (status === 'REJECTED') return 'Rejected';
  return 'Pending';
}

function statusVariant(status: CharacterAnnotationQueueItem['status']): 'default' | 'outline' | 'destructive' {
  if (status === 'VERIFIED') return 'default';
  if (status === 'REJECTED') return 'destructive';
  return 'outline';
}

export default function CharacterAnnotationWorkspace() {
  const [queue, setQueue] = useState<CharacterAnnotationQueueItem[]>([]);
  const [queueStatus, setQueueStatus] = useState('pending');
  const [queuePage, setQueuePage] = useState(1);
  const [queueTotalPages, setQueueTotalPages] = useState(1);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [detail, setDetail] = useState<CharacterAnnotationDetail | null>(null);
  const [boxes, setBoxes] = useState<CharacterBox[]>([]);
  const [selectedBox, setSelectedBox] = useState<number | null>(null);
  const [imageUrl, setImageUrl] = useState<string | null>(null);
  const [nativeImageUrl, setNativeImageUrl] = useState<string | null>(null);
  const [rectifyOpen, setRectifyOpen] = useState(false);
  const [imageSize, setImageSize] = useState({ width: 0, height: 0 });
  const [zoom, setZoom] = useState(DEFAULT_ANNOTATION_ZOOM);
  const [stageSize, setStageSize] = useState({ width: 1, height: 1 });
  const [interaction, setInteraction] = useState<Interaction>(null);
  const [loading, setLoading] = useState(true);
  const [detailLoading, setDetailLoading] = useState(false);
  const [busy, setBusy] = useState<'save' | 'verify' | 'reject' | 'reopen' | 'rectify' | 'export' | null>(null);
  const [error, setError] = useState<string | null>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const imageRef = useRef<HTMLImageElement>(null);
  const pendingTightProposal = useRef(false);

  const loadQueue = useCallback(async () => {
    setLoading(true);
    try {
      const response = await getCharacterAnnotationQueue({ status: queueStatus, page: queuePage, per_page: 20 });
      setQueue(response.items);
      setQueueTotalPages(Math.max(1, response.total_pages));
      if (selectedId !== null && !response.items.some((item) => item.plate_read_id === selectedId)) {
        setSelectedId(response.items[0]?.plate_read_id ?? null);
      } else if (selectedId === null) {
        setSelectedId(response.items[0]?.plate_read_id ?? null);
      }
      setError(null);
    } catch (err) {
      setError(getErrorMessage(err) || 'Gagal memuat queue anotasi');
    } finally {
      setLoading(false);
    }
  }, [queuePage, queueStatus, selectedId]);

  useEffect(() => {
    void loadQueue();
  }, [loadQueue]);

  useEffect(() => {
    if (selectedId === null) {
      setDetail(null);
      setBoxes([]);
      setImageSize({ width: 0, height: 0 });
      setStageSize({ width: 1, height: 1 });
      setZoom(DEFAULT_ANNOTATION_ZOOM);
      setImageUrl(null);
      setRectifyOpen(false);
      setNativeImageUrl((previous) => {
        if (previous) URL.revokeObjectURL(previous);
        return null;
      });
      return;
    }
    let cancelled = false;
    setDetailLoading(true);
    setError(null);
    setRectifyOpen(false);
    setNativeImageUrl((previous) => {
      if (previous) URL.revokeObjectURL(previous);
      return null;
    });
    void getCharacterAnnotation(selectedId)
      .then(async (nextDetail) => {
        if (cancelled) return;
        setDetail(nextDetail);
        pendingTightProposal.current = nextDetail.boxes.length === 0;
        setBoxes(nextDetail.boxes.length > 0 ? nextDetail.boxes : nextDetail.proposal_boxes);
        setSelectedBox(null);
        const response = await AXIOS_INSTANCE.get<Blob>(
          `/api/snapshot/${encodeURIComponent(nextDetail.source_filename)}`,
          { responseType: 'blob' },
        );
        if (cancelled) return;
        const nextUrl = URL.createObjectURL(response.data);
        setImageSize({ width: 0, height: 0 });
        setStageSize({ width: 1, height: 1 });
        setZoom(DEFAULT_ANNOTATION_ZOOM);
        setImageUrl((previous) => {
          if (previous) URL.revokeObjectURL(previous);
          return nextUrl;
        });
      })
      .catch((err) => {
        if (!cancelled) setError(getErrorMessage(err) || 'Gagal memuat crop anotasi');
      })
      .finally(() => {
        if (!cancelled) setDetailLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedId]);

  useEffect(() => () => {
    if (imageUrl) URL.revokeObjectURL(imageUrl);
    if (nativeImageUrl) URL.revokeObjectURL(nativeImageUrl);
  }, [imageUrl, nativeImageUrl]);

  const pointFromEvent = (event: { clientX: number; clientY: number }): PixelPoint => {
    const rect = stageRef.current?.getBoundingClientRect();
    if (!rect) return { x: 0, y: 0 };
    return clampPixelPoint({ x: event.clientX - rect.left, y: event.clientY - rect.top }, rect.width, rect.height);
  };

  const updateBoxFromPixels = (index: number, pixels: { x: number; y: number; width: number; height: number }) => {
    setBoxes((previous) => previous.map((box, boxIndex) => {
      if (boxIndex !== index) return box;
      const normalized = pixelsToNormalized(pixels, stageSize.width, stageSize.height);
      return {
        ...normalized,
        class_id: box.class_id,
        character: box.character,
        reviewed: false,
        source: 'manual',
      };
    }));
  };

  const onStageMouseDown = (event: ReactMouseEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget || !detail || detail.status === 'VERIFIED') return;
    const point = pointFromEvent(event);
    setSelectedBox(null);
    setInteraction({ mode: 'draw', start: point, current: point });
  };

  const onStageMouseMove = (event: ReactMouseEvent<HTMLDivElement>) => {
    if (!interaction) return;
    const point = pointFromEvent(event);
    if (interaction.mode === 'draw') {
      setInteraction({ ...interaction, current: point });
      return;
    }
    if (interaction.mode === 'move') {
      updateBoxFromPixels(
        interaction.index,
        movePixelBox(interaction.origin, interaction.start, point, stageSize.width, stageSize.height),
      );
      return;
    }
    updateBoxFromPixels(
      interaction.index,
      resizePixelBox(
        interaction.origin,
        interaction.start,
        point,
        interaction.corner,
        stageSize.width,
        stageSize.height,
        MIN_BOX_PIXELS,
      ),
    );
  };

  const onStageKeyDown = (event: { key: string; shiftKey: boolean; preventDefault: () => void }) => {
    if (selectedBox === null || !detail || detail.status === 'VERIFIED') return;
    const step = event.shiftKey ? 5 : 1;
    const delta = {
      ArrowLeft: { x: -step, y: 0 },
      ArrowRight: { x: step, y: 0 },
      ArrowUp: { x: 0, y: -step },
      ArrowDown: { x: 0, y: step },
    }[event.key];
    if (!delta) return;
    event.preventDefault();
    const pixels = normalizedToPixels(boxes[selectedBox], stageSize.width, stageSize.height);
    updateBoxFromPixels(selectedBox, movePixelBox(pixels, { x: 0, y: 0 }, delta, stageSize.width, stageSize.height));
  };

  const onStageMouseUp = () => {
    if (!interaction) return;
    if (interaction.mode === 'draw') {
      const x = Math.min(interaction.start.x, interaction.current.x);
      const y = Math.min(interaction.start.y, interaction.current.y);
      const width = Math.abs(interaction.current.x - interaction.start.x);
      const height = Math.abs(interaction.current.y - interaction.start.y);
      if (width >= MIN_BOX_PIXELS && height >= MIN_BOX_PIXELS) {
        const normalized = pixelsToNormalized({ x, y, width, height }, stageSize.width, stageSize.height);
        setBoxes((previous) => [
          ...previous,
          { ...normalized, class_id: 0, character: CHARACTER_CLASSES[0], reviewed: false, source: 'manual' },
        ]);
        setSelectedBox(boxes.length);
      }
    }
    setInteraction(null);
  };

  useEffect(() => {
    if (imageSize.width > 0 && imageSize.height > 0) {
      setStageSize({ width: imageSize.width * zoom, height: imageSize.height * zoom });
    }
  }, [imageSize, zoom]);

  const keepQueueSelection = (next: CharacterAnnotationDetail) => {
    setQueue((previous) => updateAnnotationQueueItem(previous, next));
  };

  const tightProposal = (): CharacterBox[] | null => {
    if (!detail || !imageRef.current) return null;
    const proposed = proposeBoxesFromImage(imageRef.current, detail.label);
    return proposed.length ? proposed : null;
  };

  const autoArrange = () => {
    const proposed = tightProposal();
    if (!proposed || proposed.length !== boxes.length) {
      setError('Auto-susun tidak menemukan celah karakter yang cukup. Silakan atur manual.');
      return;
    }
    setBoxes(proposed);
    setSelectedBox(null);
    setError(null);
  };

  const resetProposal = () => {
    setBoxes(tightProposal() ?? detail?.proposal_boxes ?? []);
    setSelectedBox(null);
    setError(null);
  };

  const openRectify = async () => {
    if (!detail?.native_source_filename) {
      setError('Crop native tidak tersedia untuk mengatur perspektif.');
      return;
    }
    setBusy('rectify');
    try {
      const response = await AXIOS_INSTANCE.get<Blob>(
        `/api/snapshot/${encodeURIComponent(detail.native_source_filename)}`,
        { responseType: 'blob' },
      );
      const nextUrl = URL.createObjectURL(response.data);
      setNativeImageUrl((previous) => {
        if (previous) URL.revokeObjectURL(previous);
        return nextUrl;
      });
      setRectifyOpen(true);
      setError(null);
    } catch (err) {
      setError(getErrorMessage(err) || 'Gagal memuat crop native');
    } finally {
      setBusy(null);
    }
  };

  const applyRectify = async (points: PerspectivePoint[]) => {
    if (!detail) return;
    setBusy('rectify');
    try {
      const next = await rectifyCharacterAnnotation(detail.plate_read_id, points);
      const response = await AXIOS_INSTANCE.get<Blob>(
        `/api/snapshot/${encodeURIComponent(next.source_filename)}`,
        { responseType: 'blob' },
      );
      const nextUrl = URL.createObjectURL(response.data);
      setImageUrl((previous) => {
        if (previous) URL.revokeObjectURL(previous);
        return nextUrl;
      });
      setImageSize({ width: 0, height: 0 });
      setStageSize({ width: 1, height: 1 });
      setZoom(DEFAULT_ANNOTATION_ZOOM);
      pendingTightProposal.current = true;
      setDetail(next);
      setBoxes(next.boxes.length > 0 ? next.boxes : next.proposal_boxes);
      setSelectedBox(null);
      setRectifyOpen(false);
      setNativeImageUrl((previous) => {
        if (previous) URL.revokeObjectURL(previous);
        return null;
      });
      keepQueueSelection(next);
      setError(null);
    } catch (err) {
      setError(getErrorMessage(err) || 'Gagal mengatur perspektif');
    } finally {
      setBusy(null);
    }
  };

  const saveDraft = async () => {
    if (!detail) return;
    setBusy('save');
    try {
      const next = await saveCharacterAnnotation(detail.plate_read_id, {
        expected_version: detail.version,
        boxes,
      });
      setDetail(next);
      setBoxes(next.boxes);
      keepQueueSelection(next);
      setError(null);
    } catch (err) {
      setError(getErrorMessage(err) || 'Gagal menyimpan draft');
    } finally {
      setBusy(null);
    }
  };

  const verify = async () => {
    if (!detail) return;
    if (!canVerify(boxes, detail.label)) {
      setError('Semua box harus valid, direview, dan urutannya harus sama dengan label History.');
      return;
    }
    setBusy('verify');
    try {
      const needsSave = detail.status !== 'DRAFT' || !annotationBoxesEqual(boxes, detail.boxes);
      const draft = needsSave
        ? await saveCharacterAnnotation(detail.plate_read_id, {
            expected_version: detail.version,
            boxes,
          })
        : detail;
      if (needsSave) {
        setDetail(draft);
        setBoxes(draft.boxes);
        keepQueueSelection(draft);
      }
      await verifyCharacterAnnotation(draft.plate_read_id, draft.version);
      setError(null);
      await loadQueue();
    } catch (err) {
      const status = (err as { response?: { status?: number } }).response?.status;
      if (status === 409) {
        setError('Draft berubah di tab lain. Muat ulang item ini sebelum melanjutkan.');
      } else {
        setError(getErrorMessage(err) || 'Gagal memverifikasi anotasi');
      }
    } finally {
      setBusy(null);
    }
  };

  const reopen = async () => {
    if (!detail) return;
    setBusy('reopen');
    try {
      const next = await reopenCharacterAnnotation(detail.plate_read_id, detail.version);
      setDetail(next);
      setBoxes(next.boxes);
      keepQueueSelection(next);
      setError(null);
    } catch (err) {
      setError(getErrorMessage(err) || 'Gagal membuka versi baru');
    } finally {
      setBusy(null);
    }
  };

  const reject = async () => {
    if (!detail) return;
    const reason = window.prompt('Alasan reject anotasi:')?.trim();
    if (!reason) return;
    setBusy('reject');
    try {
      const next = await rejectCharacterAnnotation(detail.plate_read_id, detail.version, reason);
      setDetail(next);
      setBoxes(next.boxes);
      keepQueueSelection(next);
      setError(null);
    } catch (err) {
      setError(getErrorMessage(err) || 'Gagal menolak anotasi');
    } finally {
      setBusy(null);
    }
  };

  const exportVerified = async () => {
    setBusy('export');
    try {
      const blob = await downloadCharacterAnnotationExport();
      const url = URL.createObjectURL(blob);
      const link = document.createElement('a');
      link.href = url;
      link.download = 'character-annotations.zip';
      link.click();
      URL.revokeObjectURL(url);
    } catch (err) {
      setError(getErrorMessage(err) || 'Gagal mengunduh export anotasi');
    } finally {
      setBusy(null);
    }
  };

  const selected = selectedBox === null ? null : boxes[selectedBox];
  const interactionPixels = interaction?.mode === 'draw'
    ? {
        x: Math.min(interaction.start.x, interaction.current.x),
        y: Math.min(interaction.start.y, interaction.current.y),
        width: Math.abs(interaction.current.x - interaction.start.x),
        height: Math.abs(interaction.current.y - interaction.start.y),
      }
    : null;

  return (
    <div className="grid gap-4 xl:grid-cols-[20rem_minmax(0,1fr)]">
      <Card className="min-w-0">
        <CardHeader className="flex flex-row items-center justify-between gap-2">
          <CardTitle className="text-base">Queue Character OCR</CardTitle>
          <Button variant="outline" size="icon" onClick={() => void loadQueue()} disabled={loading} title="Muat ulang">
            <RefreshCw className={loading ? 'h-4 w-4 animate-spin' : 'h-4 w-4'} />
          </Button>
        </CardHeader>
        <CardContent className="space-y-3">
          <div className="flex gap-2">
            <select
              className="h-9 flex-1 rounded-md border bg-background px-2 text-sm"
              value={queueStatus}
              onChange={(event) => { setQueueStatus(event.target.value); setQueuePage(1); }}
            >
              <option value="pending">Pending</option>
              <option value="DRAFT">Draft</option>
              <option value="VERIFIED">Verified</option>
              <option value="REJECTED">Rejected</option>
            </select>
            <Button variant="outline" size="icon" onClick={() => void exportVerified()} disabled={busy !== null} title="Export verified">
              {busy === 'export' ? <Loader2 className="h-4 w-4 animate-spin" /> : <Download className="h-4 w-4" />}
            </Button>
          </div>
          <p className="text-xs text-muted-foreground">{queue.length} item di halaman ini</p>
          <div className="max-h-[calc(100vh-18rem)] space-y-1 overflow-y-auto pr-1">
            {loading && <div className="flex items-center gap-2 py-8 text-sm text-muted-foreground"><Loader2 className="h-4 w-4 animate-spin" />Memuat queue…</div>}
            {!loading && queue.length === 0 && <p className="py-8 text-center text-sm text-muted-foreground">Tidak ada anotasi.</p>}
            {queue.map((item) => (
              <button
                key={item.plate_read_id}
                type="button"
                onClick={() => setSelectedId(item.plate_read_id)}
                className={`w-full rounded-md border p-2 text-left transition-colors ${selectedId === item.plate_read_id ? 'border-primary bg-primary/10' : 'hover:bg-muted/60'}`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="font-mono text-sm font-semibold">{item.label}</span>
                  <Badge variant={statusVariant(item.status)}>{statusLabel(item.status)}</Badge>
                </div>
                <div className="mt-1 text-[11px] text-muted-foreground">
                  #{item.plate_read_id} · {item.image_variant} {item.version ? `· v${item.version}` : ''}
                </div>
              </button>
            ))}
          </div>
          <div className="flex items-center justify-between gap-2">
            <Button variant="outline" size="sm" disabled={queuePage <= 1} onClick={() => setQueuePage((page) => page - 1)}>Sebelumnya</Button>
            <span className="text-xs text-muted-foreground">{queuePage}/{queueTotalPages}</span>
            <Button variant="outline" size="sm" disabled={queuePage >= queueTotalPages} onClick={() => setQueuePage((page) => page + 1)}>Berikutnya</Button>
          </div>
        </CardContent>
      </Card>

      <Card className="min-w-0">
        <CardHeader className="flex flex-row items-start justify-between gap-3">
          <div>
            <CardTitle className="text-base">Anotasi karakter</CardTitle>
            {detail && <p className="mt-1 text-sm text-muted-foreground">Label operator: <b className="font-mono text-foreground">{detail.label}</b> · {detail.image_variant}</p>}
          </div>
          {detail && <Badge variant={statusVariant(detail.status)}>{statusLabel(detail.status)}</Badge>}
        </CardHeader>
        <CardContent className="space-y-4">
          {error && <div className="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive">{error}</div>}
          {detailLoading && <div className="flex items-center gap-2 py-16 text-sm text-muted-foreground"><Loader2 className="h-4 w-4 animate-spin" />Memuat crop…</div>}
          {!detailLoading && !detail && <p className="py-16 text-center text-sm text-muted-foreground">Pilih item dari queue.</p>}
          {!detailLoading && detail && (
            <>
              <div className="flex flex-wrap items-center gap-2">
                <Button
                  size="sm"
                  variant="outline"
                  onClick={autoArrange}
                  disabled={detail.status === 'VERIFIED' || !imageSize.width || busy !== null}
                >
                  Auto-susun proposal
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => void openRectify()}
                  disabled={!detail.native_source_filename || busy !== null}
                >
                  Atur perspektif
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={resetProposal}
                  disabled={detail.status === 'VERIFIED'}
                >
                  Reset proposal
                </Button>
                <span className="text-xs text-muted-foreground">Tetap periksa hasil sebelum review.</span>
                <div className="ml-auto flex items-center gap-1">
                  <Button size="sm" variant="outline" onClick={() => setZoom((value) => Math.max(0.75, Number((value - 0.25).toFixed(2))))} disabled={zoom <= 0.75}>−</Button>
                  <span className="min-w-12 text-center text-xs text-muted-foreground">{Math.round(zoom * 100)}%</span>
                  <Button size="sm" variant="outline" onClick={() => setZoom((value) => Math.min(MAX_ANNOTATION_ZOOM, Number((value + 0.25).toFixed(2))))} disabled={zoom >= MAX_ANNOTATION_ZOOM}>+</Button>
                  <Button size="sm" variant="ghost" onClick={() => setZoom(DEFAULT_ANNOTATION_ZOOM)} disabled={zoom === DEFAULT_ANNOTATION_ZOOM}>{Math.round(DEFAULT_ANNOTATION_ZOOM * 100)}%</Button>
                </div>
              </div>
              {rectifyOpen && nativeImageUrl && (
                <PerspectiveCropEditor
                  imageUrl={nativeImageUrl}
                  busy={busy === 'rectify'}
                  onApply={(points) => void applyRectify(points)}
                  onCancel={() => {
                    setRectifyOpen(false);
                    setNativeImageUrl((previous) => {
                      if (previous) URL.revokeObjectURL(previous);
                      return null;
                    });
                  }}
                />
              )}
              <div className="max-h-[65vh] max-w-full overflow-auto rounded-md border bg-black/80 p-2">
              <div
                ref={stageRef}
                tabIndex={0}
                className={ANNOTATION_STAGE_CLASS}
                onMouseDown={onStageMouseDown}
                onMouseMove={onStageMouseMove}
                onMouseUp={onStageMouseUp}
                onKeyDown={onStageKeyDown}
              >
                {imageUrl ? (
                  <img
                    ref={imageRef}
                    src={imageUrl}
                    alt={`Crop ${detail.label}`}
                    className={`block select-none object-contain ${imageSize.width ? '' : 'max-h-[60vh] max-w-full'}`}
                    style={imageSize.width ? { width: imageSize.width * zoom, height: imageSize.height * zoom, maxWidth: 'none', maxHeight: 'none' } : undefined}
                    draggable={false}
                    onLoad={(event) => {
                      const element = event.currentTarget;
                      const nextSize = { width: element.clientWidth, height: element.clientHeight };
                      setImageSize(nextSize);
                      setStageSize(nextSize);
                      if (pendingTightProposal.current) {
                        pendingTightProposal.current = false;
                        const proposed = tightProposal();
                        if (proposed) {
                          setBoxes(proposed);
                          setSelectedBox(null);
                        }
                      }
                    }}
                  />
                ) : <div className="flex h-64 w-[min(70vw,48rem)] items-center justify-center text-sm text-muted-foreground">Crop tidak tersedia</div>}
                <div className="pointer-events-none absolute inset-0">
                  {boxes.map((box, index) => {
                    const pixels = normalizedToPixels(box, stageSize.width, stageSize.height);
                    const active = selectedBox === index;
                    return (
                      <div
                        key={`${index}-${box.character}`}
                        className={`pointer-events-auto absolute cursor-pointer border-2 ${box.reviewed ? 'border-emerald-400' : 'border-amber-300'} ${active ? 'ring-2 ring-white' : ''}`}
                        style={{ left: pixels.x, top: pixels.y, width: pixels.width, height: pixels.height }}
                        onMouseDown={(event) => {
                          event.stopPropagation();
                          stageRef.current?.focus();
                          setSelectedBox(index);
                          if (detail.status !== 'VERIFIED') {
                            setInteraction({
                              mode: 'move',
                              index,
                              start: pointFromEvent(event),
                              origin: pixels,
                            });
                          }
                        }}
                      >
                        <span className="absolute -top-5 left-0 rounded bg-black/80 px-1 text-xs font-bold text-white">{box.character}</span>
                        {active && detail.status !== 'VERIFIED' && (['nw', 'ne', 'sw', 'se'] as const).map((corner) => {
                          const position = {
                            nw: '-left-1 -top-1 cursor-nwse-resize',
                            ne: '-right-1 -top-1 cursor-nesw-resize',
                            sw: '-bottom-1 -left-1 cursor-nesw-resize',
                            se: '-bottom-1 -right-1 cursor-nwse-resize',
                          }[corner];
                          return (
                            <span
                              key={corner}
                              className={`absolute h-3 w-3 rounded-sm bg-white shadow ${position}`}
                              onMouseDown={(event) => {
                                event.stopPropagation();
                                setInteraction({ mode: 'resize', index, start: pointFromEvent(event), origin: pixels, corner });
                              }}
                            />
                          );
                        })}
                      </div>
                    );
                  })}
                  {interactionPixels && <div className="absolute border-2 border-dashed border-sky-300" style={interactionPixels} />}
                </div>
              </div>
              </div>

              <div className="grid gap-3 lg:grid-cols-[minmax(0,1fr)_18rem]">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="text-xs text-muted-foreground">Kotak hijau = sudah direview · kuning = proposal/manual belum dikonfirmasi</span>
                  <Button size="sm" variant="outline" onClick={() => setBoxes((previous) => previous.map((box) => ({ ...box, reviewed: true })))} disabled={detail.status === 'VERIFIED'}>Konfirmasi semua box</Button>
                </div>
                <div className="rounded-md border p-3">
                  <div className="mb-2 flex items-center justify-between text-sm font-medium">
                    <span>{selected ? `Box ${selectedBox! + 1}` : 'Pilih box'}</span>
                    {selected && detail.status !== 'VERIFIED' && <Button variant="ghost" size="icon" className="h-7 w-7" onClick={() => { setBoxes((previous) => previous.filter((_, index) => index !== selectedBox)); setSelectedBox(null); }} title="Hapus box"><Trash2 className="h-4 w-4" /></Button>}
                  </div>
                  {selected && selectedBox !== null && (
                    <div className="space-y-2">
                      <select
                        className="h-9 w-full rounded-md border bg-background px-2 text-sm font-mono"
                        value={selected.class_id}
                        disabled={detail.status === 'VERIFIED'}
                        onChange={(event) => {
                          const classId = Number(event.target.value);
                          setBoxes((previous) => previous.map((box, index) => index === selectedBox ? { ...box, class_id: classId, character: CHARACTER_CLASSES[classId], reviewed: false, source: 'manual' } : box));
                        }}
                      >
                        {CHARACTER_CLASSES.map((character, index) => <option key={character} value={index}>{index}: {character}</option>)}
                      </select>
                      <label className="flex items-center gap-2 text-sm">
                        <input type="checkbox" checked={selected.reviewed} disabled={detail.status === 'VERIFIED'} onChange={(event) => setBoxes((previous) => previous.map((box, index) => index === selectedBox ? { ...box, reviewed: event.target.checked, source: 'manual' } : box))} />
                        Sudah direview
                      </label>
                    </div>
                  )}
                  {!selected && <p className="text-xs text-muted-foreground">Klik box untuk mengubah karakter, drag untuk memindahkan, atau gunakan handle untuk resize.</p>}
                </div>
              </div>

              <div className="flex flex-wrap items-center gap-2 border-t pt-3">
                {detail.status === 'VERIFIED' ? (
                  <Button onClick={() => void reopen()} disabled={busy !== null}><X className="mr-1 h-4 w-4" />Buka versi baru</Button>
                ) : (
                  <>
                    <Button variant="outline" onClick={() => void saveDraft()} disabled={busy !== null}><Save className="mr-1 h-4 w-4" />Simpan Draft</Button>
                    <Button onClick={() => void verify()} disabled={busy !== null || !canVerify(boxes, detail.label)}><Check className="mr-1 h-4 w-4" />Verifikasi & Lanjut</Button>
                    <Button variant="destructive" onClick={() => void reject()} disabled={busy !== null}><X className="mr-1 h-4 w-4" />Reject</Button>
                  </>
                )}
                {busy && <span className="text-xs text-muted-foreground"><Loader2 className="mr-1 inline h-3 w-3 animate-spin" />Memproses…</span>}
              </div>
            </>
          )}
        </CardContent>
      </Card>
    </div>
  );
}
