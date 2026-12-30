import assert from 'node:assert/strict';
import test from 'node:test';

import { adminNavigationItems, navigationLabels } from './navigation-utils.ts';

test('keeps navigation labels readable and admin items grouped', () => {
  assert.equal(navigationLabels.vehicleReview, 'Verifikasi Kendaraan');
  assert.equal(navigationLabels.character, 'Character Review');
  assert.deepEqual(adminNavigationItems.map((item) => item.value), [
    'actions',
    'diagnostics',
    'settings',
  ]);
});
