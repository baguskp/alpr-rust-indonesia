import assert from 'node:assert/strict';
import test from 'node:test';
import {
  trafficClassLabel,
  trafficDisplayPath,
  trafficDisplayWebSocketPath,
} from './traffic-display-utils.ts';

test('builds a traffic display path without exposing group credentials in the path', () => {
  assert.equal(trafficDisplayPath('pintu-utama'), '/traffic-display/group/pintu-utama');
  assert.equal(trafficDisplayWebSocketPath('pintu-utama', 'token abc'), '/api/ws?traffic_group=pintu-utama&traffic_group_token=token%20abc');
});

test('labels vehicle classes for the public traffic display', () => {
  assert.equal(trafficClassLabel('motorcycle'), 'Motor');
  assert.equal(trafficClassLabel('car'), 'Mobil');
  assert.equal(trafficClassLabel('truck'), 'Truk');
  assert.equal(trafficClassLabel('bus'), 'Bus');
  assert.equal(trafficClassLabel('unknown'), 'unknown');
});
