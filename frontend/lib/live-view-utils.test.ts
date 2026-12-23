import assert from 'node:assert/strict';
import test from 'node:test';
import { activeDetectionPlate } from '../src/components/live-view-utils.ts';

test('hides the live plate badge when there is no active detection', () => {
  assert.equal(activeDetectionPlate(undefined), null);
  assert.equal(activeDetectionPlate(null), null);
  assert.equal(activeDetectionPlate({ plate: null }), null);
});

test('uses only the plate from the active detection', () => {
  assert.equal(activeDetectionPlate({ plate: 'L9173UG' }), 'L9173UG');
});
