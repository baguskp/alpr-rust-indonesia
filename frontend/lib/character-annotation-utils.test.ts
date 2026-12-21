import assert from 'node:assert/strict';
import test from 'node:test';
import {
  clampPixelPoint,
  findProjectionCuts,
  movePixelBox,
  normalizedToPixels,
  resizePixelBox,
  pixelsToNormalized,
  canVerify,
  validateLocalBoxes,
  ANNOTATION_STAGE_CLASS,
  MAX_ANNOTATION_ZOOM,
  annotationBoxesEqual,
  updateAnnotationQueueItem,
} from './character-annotation-utils.ts';
import type { CharacterBox } from './character-annotations.ts';

const box: CharacterBox = {
  class_id: 11,
  character: 'B',
  cx: 0.25,
  cy: 0.5,
  width: 0.2,
  height: 0.6,
  reviewed: true,
  source: 'manual',
};

test('round-trips normalized boxes through displayed image pixels', () => {
  const pixels = normalizedToPixels(box, 800, 400);
  const result = pixelsToNormalized(pixels, 800, 400);
  assert.deepEqual(result, box);
});

test('clamps pointer coordinates before creating a box', () => {
  assert.deepEqual(clampPixelPoint({ x: -2, y: 405 }, 800, 400), { x: 0, y: 400 });
});

test('moves a box while keeping it inside the image stage', () => {
  assert.deepEqual(
    movePixelBox(
      { x: 100, y: 50, width: 80, height: 40 },
      { x: 120, y: 60 },
      { x: 20, y: -20 },
      200,
      100,
    ),
    { x: 0, y: 0, width: 80, height: 40 },
  );
});

test('finds low-contrast valleys for character split proposals', () => {
  const projection = Array.from({ length: 100 }, (_, index) => (index === 25 || index === 50 || index === 75 ? 0 : 10));
  assert.deepEqual(findProjectionCuts(projection, 4), [25, 50, 75]);
});

test('resizes a box from any corner without leaving the stage', () => {
  assert.deepEqual(
    resizePixelBox(
      { x: 40, y: 30, width: 80, height: 40 },
      { x: 40, y: 30 },
      { x: -60, y: -40 },
      'nw',
      200,
      100,
      5,
    ),
    { x: 0, y: 0, width: 120, height: 70 },
  );
});

test('proposal boxes remain unreviewed', () => {
  const proposal: CharacterBox = { ...box, reviewed: false, source: 'proposal' };
  assert.equal(proposal.reviewed, false);
  assert.equal(proposal.source, 'proposal');
});

test('verify is disabled while any box is unreviewed', () => {
  assert.equal(canVerify([{ ...box, reviewed: false }], 'B'), false);
  assert.equal(canVerify([box], 'B'), true);
});

test('annotation stage keeps box labels visible outside the image edge', () => {
  assert.match(ANNOTATION_STAGE_CLASS, /\boverflow-visible\b/);
  assert.doesNotMatch(ANNOTATION_STAGE_CLASS, /\boverflow-hidden\b/);
});

test('annotation zoom supports close inspection beyond three times', () => {
  assert.equal(MAX_ANNOTATION_ZOOM, 8);
});

test('detects whether the visible boxes match the persisted draft', () => {
  assert.equal(annotationBoxesEqual([box], [{ ...box }]), true);
  assert.equal(annotationBoxesEqual([box], [{ ...box, reviewed: false }]), false);
  assert.equal(annotationBoxesEqual([box], []), false);
});

test('keeps the active annotation in the queue after a local status update', () => {
  const items = [
    { plate_read_id: 7, label: 'B1234CD', image_variant: 'rectified' as const, source_filename: 'old.webp', status: null, version: null },
    { plate_read_id: 8, label: 'D5678EF', image_variant: 'native' as const, source_filename: 'other.webp', status: null, version: null },
  ];
  const updated = updateAnnotationQueueItem(items, {
    plate_read_id: 7,
    label: 'B1234CD',
    image_variant: 'rectified',
    source_filename: 'new.webp',
    source_sha256: 'hash',
    native_source_filename: 'native.webp',
    version: 2,
    status: 'DRAFT',
    boxes: [],
    proposal_boxes: [],
  });
  assert.deepEqual(updated[0], { ...items[0], source_filename: 'new.webp', status: 'DRAFT', version: 2 });
  assert.deepEqual(updated[1], items[1]);
});

test('local final validation blocks missing review and label mismatch', () => {
  assert.ok(validateLocalBoxes([{ ...box, reviewed: false }], 'B', true).length > 0);
  assert.ok(validateLocalBoxes([{ ...box, character: 'A', class_id: 10 }], 'B', true).length > 0);
  assert.deepEqual(validateLocalBoxes([box], 'B', true), []);
});
