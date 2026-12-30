import assert from 'node:assert/strict';
import test from 'node:test';

import { adminNavigationItems, accountMenuLabels, navigationLabels } from './navigation-utils.ts';

test('keeps navigation labels readable and admin items grouped', () => {
  assert.equal(navigationLabels.vehicleReview, 'Verifikasi Kendaraan');
  assert.equal(navigationLabels.character, 'Character Review');
  assert.equal(accountMenuLabels.password, 'Ganti password');
  assert.equal(accountMenuLabels.logout, 'Logout');
  assert.deepEqual(adminNavigationItems.map((item) => item.value), [
    'actions',
    'diagnostics',
    'settings',
  ]);
});
