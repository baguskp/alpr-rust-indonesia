import assert from 'node:assert/strict';
import test from 'node:test';
import { mergeRealtimePlateEvents, type RealtimePlateEvent } from '../src/hooks/live-overlay-utils.ts';

const event = (id: number, plate: string): RealtimePlateEvent => ({
  id,
  plate,
  confidence: 0.9,
  was_allowed: false,
  camera_id: 1,
  timestamp: `2026-12-22T00:00:0${id}Z`,
});

test('prepends a realtime plate and replaces its history copy', () => {
  const current = [event(1, 'B1234CD')];
  const incoming = [event(2, 'B5678EF'), event(1, 'B1234CD')];

  assert.deepEqual(mergeRealtimePlateEvents(current, incoming).map((item) => item.id), [2, 1]);
});

test('keeps the realtime plate list bounded', () => {
  const current = [event(1, 'B1234CD'), event(2, 'B5678EF')];

  assert.deepEqual(mergeRealtimePlateEvents(current, [event(3, 'B9012GH')], 2).map((item) => item.id), [3, 2]);
});

test('removes a history event after it is corrected', () => {
  const current = [event(1, 'B1234CD')];
  const corrected = { ...event(1, 'B1234CD'), verification_status: 'CORRECTED' };

  assert.deepEqual(mergeRealtimePlateEvents(current, [corrected]), []);
  assert.deepEqual(mergeRealtimePlateEvents([corrected], current), []);
});
