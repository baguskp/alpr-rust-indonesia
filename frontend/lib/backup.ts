import { AXIOS_INSTANCE } from './rust_api/custom-axios';
import type { BackupType } from './backup-utils';
export type { BackupType } from './backup-utils';

export interface BackupArtifact {
  id: string;
  package_type: BackupType;
  bytes: number;
}

export interface BackupJob {
  id: string;
  package_type: BackupType;
  status: 'queued' | 'running' | 'completed' | 'failed' | string;
  artifact?: BackupArtifact | null;
  error?: string | null;
}

export interface BackupStatus {
  jobs: BackupJob[];
  safety_backups: BackupArtifact[];
}

export interface BackupSummary {
  package_type: BackupType;
  created_at: string;
  app_version: string;
  schema_version: string;
  included_sections: string[];
  file_count: number;
  total_bytes: number;
  has_env: boolean;
}

export interface RestoreResult {
  status: string;
  safety_backup?: BackupArtifact;
}

export function startBackupExport(type: BackupType): Promise<BackupJob> {
  return AXIOS_INSTANCE.post<BackupJob>('/api/backup/export', { type }).then((response) => response.data);
}

export function getBackupStatus(): Promise<BackupStatus> {
  return AXIOS_INSTANCE.get<BackupStatus>('/api/backup/status').then((response) => response.data);
}

export function validateBackup(file: File): Promise<BackupSummary> {
  const body = new FormData();
  body.append('file', file);
  return AXIOS_INSTANCE.post<BackupSummary>('/api/backup/validate', body).then((response) => response.data);
}

export function restoreConfiguration(file: File, confirmation: string): Promise<RestoreResult> {
  const body = new FormData();
  body.append('file', file);
  body.append('confirmation', confirmation);
  return AXIOS_INSTANCE
    .post<RestoreResult>('/api/backup/restore/configuration', body)
    .then((response) => response.data);
}

export async function waitForBackup(jobId: string): Promise<BackupJob> {
  for (;;) {
    const status = await getBackupStatus();
    const job = status.jobs.find((item) => item.id === jobId);
    if (job?.status === 'completed') return job;
    if (job?.status === 'failed') throw new Error(job.error || 'Backup export gagal');
    await new Promise((resolve) => window.setTimeout(resolve, 1000));
  }
}

export async function downloadBackup(id: string, filename: string): Promise<void> {
  const response = await AXIOS_INSTANCE.get<Blob>(`/api/backup/download/${encodeURIComponent(id)}`, {
    responseType: 'blob',
  });
  const url = URL.createObjectURL(response.data);
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = filename;
  anchor.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 0);
}

export async function exportBackup(type: BackupType, filename: string): Promise<BackupJob> {
  const started = await startBackupExport(type);
  const completed = await waitForBackup(started.id);
  await downloadBackup(completed.id, filename);
  return completed;
}
