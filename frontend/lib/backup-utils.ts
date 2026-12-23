export type BackupType = 'configuration' | 'full';

export function isRestoreConfirmationValid(value: string): boolean {
  return value === 'RESTORE';
}

export function safeBackupFilename(type: BackupType, createdAt: string): string {
  const date = new Date(createdAt);
  const stamp = Number.isNaN(date.getTime())
    ? 'unknown'
    : `${date.toISOString().slice(0, 10).replace(/-/g, '')}-${date
        .toISOString()
        .slice(11, 19)
        .replace(/:/g, '')}`;
  return `vista-${type}-${stamp}.zip`;
}

export function formatBackupBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 ** 2) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 ** 3) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
}
