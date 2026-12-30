import assert from 'node:assert/strict';
import test from 'node:test';
import {
  canAdjustTraffic,
  effectiveVehicleClass,
  formatCountLine,
  vehicleReviewPayload,
  parseCountLine,
  trafficModeNeedsLine,
} from './traffic-utils.ts';

test('parses valid count lines and rejects malformed or degenerate values', () => {
  assert.deepEqual(parseCountLine('10,20,90,80'), [10, 20, 90, 80]);
  assert.equal(parseCountLine(''), null);
  assert.equal(parseCountLine('10,20,10,20'), null);
  assert.equal(parseCountLine('-1,20,90,80'), null);
  assert.equal(parseCountLine('10,20,101,80'), null);
  assert.equal(parseCountLine('10,20,90'), null);
});

test('formats a count line for a stable API round trip', () => {
  const line = parseCountLine('10.4,20.6,90.1,80.9');
  assert.deepEqual(line, [10.4, 20.6, 90.1, 80.9]);
  assert.equal(formatCountLine(line!), '10.4,20.6,90.1,80.9');
});

test('only count and both modes require a line', () => {
  assert.equal(trafficModeNeedsLine('plate'), false);
  assert.equal(trafficModeNeedsLine('count'), true);
  assert.equal(trafficModeNeedsLine('both'), true);
});

test('traffic reads are visible to every dashboard role but adjustments are Admin-only', () => {
  assert.equal(canAdjustTraffic('viewer'), false);
  assert.equal(canAdjustTraffic('operator'), false);
  assert.equal(canAdjustTraffic('admin'), true);
});

test('corrected vehicle class is preferred over the detector class', () => {
  assert.equal(effectiveVehicleClass('car', 'truck'), 'truck');
  assert.equal(effectiveVehicleClass('car', null), 'car');
  assert.equal(effectiveVehicleClass('car', '  '), 'car');
});

test('vehicle review treats the detector class as correct and another class as a correction', () => {
  assert.deepEqual(vehicleReviewPayload('truck', 'truck'), { correct: true });
  assert.deepEqual(vehicleReviewPayload('truck', 'car'), {
    correct: false,
    corrected_vehicle_class: 'car',
  });
});
