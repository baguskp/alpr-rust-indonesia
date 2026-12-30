export const navigationLabels = {
  live: 'Live View',
  history: 'History',
  traffic: 'Traffic',
  vehicleReview: 'Verifikasi Kendaraan',
  allowlist: 'Allowlist',
  character: 'Character Review',
  actions: 'Actions',
  diagnostics: 'Diagnostics',
  settings: 'Settings',
} as const;

export const adminNavigationItems = [
  { value: 'actions', label: navigationLabels.actions },
  { value: 'diagnostics', label: navigationLabels.diagnostics },
  { value: 'settings', label: navigationLabels.settings },
] as const;

export const accountMenuLabels = {
  password: 'Ganti password',
  logout: 'Logout',
} as const;
