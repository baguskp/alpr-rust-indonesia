import type { CharacterBox } from './character-annotations.ts';

export const CHARACTER_CLASSES = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('');
export const ANNOTATION_STAGE_CLASS = 'relative inline-block max-w-full overflow-visible rounded-md border bg-black/80 outline-none focus-visible:ring-2 focus-visible:ring-ring';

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
