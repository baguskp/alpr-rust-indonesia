import type { CharacterAnnotationDetail, CharacterAnnotationQueueItem, CharacterBox } from './character-annotations.ts';

export const CHARACTER_CLASSES = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('');
export const MAX_ANNOTATION_ZOOM = 8;
export const ANNOTATION_STAGE_CLASS = 'relative inline-block overflow-visible rounded-md border bg-black/80 outline-none focus-visible:ring-2 focus-visible:ring-ring';

export function annotationBoxesEqual(left: CharacterBox[], right: CharacterBox[]): boolean {
  return left.length === right.length && left.every((box, index) => {
    const other = right[index];
    return other !== undefined
      && box.class_id === other.class_id
      && box.character === other.character
      && box.cx === other.cx
      && box.cy === other.cy
      && box.width === other.width
      && box.height === other.height
      && box.reviewed === other.reviewed
      && box.source === other.source;
  });
}

export function updateAnnotationQueueItem(
  items: CharacterAnnotationQueueItem[],
  detail: CharacterAnnotationDetail,
): CharacterAnnotationQueueItem[] {
  return items.map((item) => item.plate_read_id === detail.plate_read_id
    ? {
        ...item,
        label: detail.label,
        image_variant: detail.image_variant,
        source_filename: detail.source_filename,
        status: detail.status,
        version: detail.version,
      }
    : item);
}

export type PixelPoint = { x: number; y: number };

export type PixelBox = {
  x: number;
  y: number;
  width: number;
  height: number;
  class_id?: number;
  character?: string;
  reviewed?: boolean;
  source?: 'proposal' | 'manual';
};

export function clampPixelPoint(point: PixelPoint, width: number, height: number): PixelPoint {
  return {
    x: Math.max(0, Math.min(width, point.x)),
    y: Math.max(0, Math.min(height, point.y)),
  };
}

export function movePixelBox(box: PixelBox, start: PixelPoint, current: PixelPoint, stageWidth: number, stageHeight: number): PixelBox {
  const maxX = Math.max(0, stageWidth - box.width);
  const maxY = Math.max(0, stageHeight - box.height);
  return {
    ...box,
    x: Math.max(0, Math.min(maxX, box.x + current.x - start.x)),
    y: Math.max(0, Math.min(maxY, box.y + current.y - start.y)),
  };
}

export type ResizeCorner = 'nw' | 'ne' | 'sw' | 'se';

export function resizePixelBox(
  box: PixelBox,
  start: PixelPoint,
  current: PixelPoint,
  corner: ResizeCorner,
  stageWidth: number,
  stageHeight: number,
  minPixels: number,
): PixelBox {
  const dx = current.x - start.x;
  const dy = current.y - start.y;
  let left = box.x;
  let right = box.x + box.width;
  let top = box.y;
  let bottom = box.y + box.height;
  if (corner.includes('w')) left += dx;
  if (corner.includes('e')) right += dx;
  if (corner.includes('n')) top += dy;
  if (corner.includes('s')) bottom += dy;
  const minimumWidth = Math.min(minPixels, stageWidth);
  const minimumHeight = Math.min(minPixels, stageHeight);
  if (corner.includes('w')) left = Math.max(0, Math.min(left, right - minimumWidth));
  if (corner.includes('e')) right = Math.min(stageWidth, Math.max(right, left + minimumWidth));
  if (corner.includes('n')) top = Math.max(0, Math.min(top, bottom - minimumHeight));
  if (corner.includes('s')) bottom = Math.min(stageHeight, Math.max(bottom, top + minimumHeight));
  return { ...box, x: left, y: top, width: right - left, height: bottom - top };
}

export function findProjectionCuts(projection: number[], count: number): number[] {
  if (count <= 1 || projection.length < count) return [];
  const segment = projection.length / count;
  const searchRadius = Math.max(2, Math.floor(segment * 0.35));
  const cuts: number[] = [];
  let previous = 0;
  for (let index = 1; index < count; index += 1) {
    const expected = Math.round(index * segment);
    const start = Math.max(previous + 1, expected - searchRadius);
    const end = Math.min(projection.length - 1, expected + searchRadius);
    let best = start;
    for (let candidate = start + 1; candidate <= end; candidate += 1) {
      if (projection[candidate] < projection[best]) best = candidate;
    }
    if (best <= previous) return [];
    cuts.push(best);
    previous = best;
  }
  return cuts;
}

export function proposeBoxesFromImage(image: HTMLImageElement, label: string): CharacterBox[] {
  const characters = label.trim().toUpperCase().replaceAll(' ', '').split('');
  if (!characters.length || !image.naturalWidth || !image.naturalHeight) return [];
  const classIds = characters.map((character) => CHARACTER_CLASSES.indexOf(character));
  if (classIds.some((classId) => classId < 0)) return [];

  const canvas = document.createElement('canvas');
  canvas.width = image.naturalWidth;
  canvas.height = image.naturalHeight;
  const context = canvas.getContext('2d');
  if (!context) return [];
  context.drawImage(image, 0, 0);
  const pixels = context.getImageData(0, 0, canvas.width, canvas.height).data;
  const startY = Math.floor(canvas.height * 0.12);
  const endY = Math.ceil(canvas.height * 0.88);
  const projection = Array.from({ length: canvas.width }, (_, x) => {
    if (x === 0) return 0;
    let total = 0;
    let samples = 0;
    for (let y = startY; y < endY; y += 1) {
      const currentOffset = (y * canvas.width + x) * 4;
      const previousOffset = currentOffset - 4;
      const current = (pixels[currentOffset] + pixels[currentOffset + 1] + pixels[currentOffset + 2]) / 3;
      const previous = (pixels[previousOffset] + pixels[previousOffset + 1] + pixels[previousOffset + 2]) / 3;
      total += Math.abs(current - previous);
      samples += 1;
    }
    return samples ? total / samples : 0;
  });
  const cuts = findProjectionCuts(projection, characters.length);
  if (cuts.length !== characters.length - 1) return [];
  const bounds = [0, ...cuts, canvas.width];
  return characters.map((character, index) => {
    const left = bounds[index];
    const right = bounds[index + 1];
    const width = right - left;
    return {
      class_id: classIds[index],
      character,
      cx: (left + width / 2) / canvas.width,
      cy: 0.5,
      width: width / canvas.width,
      height: 0.8,
      reviewed: false,
      source: 'proposal',
    };
  });
}

export function normalizedToPixels(box: CharacterBox, width: number, height: number): PixelBox {
  return {
    x: (box.cx - box.width / 2) * width,
    y: (box.cy - box.height / 2) * height,
    width: box.width * width,
    height: box.height * height,
    class_id: box.class_id,
    character: box.character,
    reviewed: box.reviewed,
    source: box.source,
  };
}

export function pixelsToNormalized(box: PixelBox, width: number, height: number): CharacterBox {
  return {
    class_id: box.class_id ?? 0,
    character: box.character ?? CHARACTER_CLASSES[0],
    cx: (box.x + box.width / 2) / width,
    cy: (box.y + box.height / 2) / height,
    width: box.width / width,
    height: box.height / height,
    reviewed: box.reviewed ?? false,
    source: box.source ?? 'manual',
  };
}

function geometryText(boxes: CharacterBox[]): string {
  const rows: CharacterBox[][] = [];
  const heights = boxes.map((box) => box.height).sort((left, right) => left - right);
  const tolerance = Math.max(0.02, (heights[Math.floor(heights.length / 2)] ?? 0) * 0.55);
  for (const box of [...boxes].sort((left, right) => left.cy - right.cy)) {
    const row = rows.find((candidate) => Math.abs(candidate.reduce((sum, item) => sum + item.cy, 0) / candidate.length - box.cy) <= tolerance);
    if (row) row.push(box);
    else rows.push([box]);
  }
  return rows
    .sort((left, right) => left[0].cy - right[0].cy)
    .map((row) => row.sort((left, right) => left.cx - right.cx).map((box) => box.character).join(''))
    .join('');
}

export function canVerify(boxes: CharacterBox[], label: string): boolean {
  return validateLocalBoxes(boxes, label, true).length === 0;
}

export function validateLocalBoxes(boxes: CharacterBox[], label: string, requireReviewed: boolean): string[] {
  const errors: string[] = [];
  const normalizedLabel = label.trim().toUpperCase().replaceAll(' ', '');
  if (requireReviewed && boxes.length !== normalizedLabel.length) {
    errors.push(`Jumlah box harus ${normalizedLabel.length}`);
  }
  boxes.forEach((box, index) => {
    const prefix = `Box ${index + 1}`;
    if (![box.cx, box.cy, box.width, box.height].every(Number.isFinite)) errors.push(`${prefix}: koordinat tidak valid`);
    if (!Number.isInteger(box.class_id) || box.class_id < 0 || box.class_id >= CHARACTER_CLASSES.length) {
      errors.push(`${prefix}: kelas tidak valid`);
    } else if (box.character !== CHARACTER_CLASSES[box.class_id]) {
      errors.push(`${prefix}: karakter tidak cocok dengan kelas`);
    }
    if (box.width <= 0 || box.height <= 0) errors.push(`${prefix}: ukuran harus positif`);
    if (box.cx - box.width / 2 < 0 || box.cy - box.height / 2 < 0 || box.cx + box.width / 2 > 1 || box.cy + box.height / 2 > 1) {
      errors.push(`${prefix}: box berada di luar gambar`);
    }
    if (requireReviewed && !box.reviewed) errors.push(`${prefix}: belum direview`);
  });
  if (requireReviewed && errors.length === 0 && geometryText(boxes) !== normalizedLabel) {
    errors.push('Urutan karakter box tidak sama dengan label History');
  }
  return errors;
}
