import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useRef, useState, type ChangeEvent } from 'react';
import { AlertTriangle, Archive, CheckCircle2, Download, Loader2, Upload } from 'lucide-react';

import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  exportBackup,
  getBackupStatus,
  restoreConfiguration,
  validateBackup,
  type BackupSummary,
  type BackupType,
} from '@/lib/backup';
import { formatBackupBytes, isRestoreConfirmationValid, safeBackupFilename } from '@/lib/backup-utils';
import { getErrorMessage } from '@/src/main';

const STATUS_KEY = ['backup-status'];

export default function BackupRestoreSettings() {
  const queryClient = useQueryClient();
  const inputRef = useRef<HTMLInputElement>(null);
  const { data: status } = useQuery({
    queryKey: STATUS_KEY,
    queryFn: getBackupStatus,
    staleTime: 30_000,
  });
  const [exporting, setExporting] = useState<BackupType | null>(null);
  const [selectedFile, setSelectedFile] = useState<File | null>(null);
  const [summary, setSummary] = useState<BackupSummary | null>(null);
  const [confirmation, setConfirmation] = useState('');
  const [validating, setValidating] = useState(false);
  const [restoring, setRestoring] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [success, setSuccess] = useState<string | null>(null);

  const handleExport = async (type: BackupType) => {
    setError(null);
    setSuccess(null);
    setExporting(type);
    try {
      await exportBackup(type, safeBackupFilename(type, new Date().toISOString()));
      setSuccess(`${type === 'configuration' ? 'Configuration' : 'Full'} backup berhasil diunduh.`);
      await queryClient.invalidateQueries({ queryKey: STATUS_KEY });
    } catch (cause) {
      setError(getErrorMessage(cause));
    } finally {
      setExporting(null);
    }
  };

  const handleFileChange = async (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0] ?? null;
    setSelectedFile(file);
    setSummary(null);
    setConfirmation('');
    setError(null);
    setSuccess(null);
    if (!file) return;

    setValidating(true);
    try {
      setSummary(await validateBackup(file));
    } catch (cause) {
      setError(getErrorMessage(cause));
    } finally {
      setValidating(false);
    }
  };

  const handleRestore = async () => {
    if (!selectedFile || summary?.package_type !== 'configuration') return;
    if (!isRestoreConfirmationValid(confirmation)) {
      setError('Ketik RESTORE persis untuk mengonfirmasi pemulihan.');
      return;
    }
    setError(null);
    setSuccess(null);
    setRestoring(true);
    try {
      await restoreConfiguration(selectedFile, confirmation);
      setSuccess('Configuration restore diterima. Backend akan restart dengan safety backup tersimpan.');
      await queryClient.invalidateQueries({ queryKey: STATUS_KEY });
    } catch (cause) {
      setError(getErrorMessage(cause));
    } finally {
      setRestoring(false);
    }
  };

  return (
    <Card className="w-full min-w-full">
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <Archive className="h-5 w-5" />
          Backup &amp; Restore
        </CardTitle>
        <CardDescription>
          Export konfigurasi untuk pindah instalasi ringan, atau full package untuk migrasi seluruh
          database dan evidence.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-5">
        <div className="flex items-start gap-2 rounded-md border border-amber-500/50 bg-amber-500/10 p-3 text-xs text-amber-800 dark:text-amber-200">
          <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
          <p>
            Archive berisi rahasia: <b>.env</b>, encryption keys, password hashes, dan material
            kredensial RTSP terenkripsi. Jangan unggah ke Git, chat, atau penyimpanan publik.
          </p>
        </div>

        {error && <p className="rounded-md bg-destructive/10 p-3 text-xs text-destructive">{error}</p>}
        {success && (
          <p className="flex items-center gap-2 rounded-md bg-emerald-500/10 p-3 text-xs text-emerald-700 dark:text-emerald-300">
            <CheckCircle2 className="h-4 w-4" /> {success}
          </p>
        )}

        <div className="grid gap-3 sm:grid-cols-2">
          {(['configuration', 'full'] as const).map((type) => (
            <div key={type} className="space-y-2 rounded-md border p-4">
              <p className="text-sm font-semibold">
                {type === 'configuration' ? 'Configuration package' : 'Full package'}
              </p>
              <p className="min-h-10 text-xs text-muted-foreground">
                {type === 'configuration'
                  ? 'Konfigurasi, keys, model, branding, dan .env; tanpa history/evidence.'
                  : 'Semua konfigurasi, database SQLite, dan snapshot/evidence.'}
              </p>
              <Button
                className="w-full gap-2"
                variant="outline"
                disabled={exporting !== null}
                onClick={() => void handleExport(type)}
              >
                {exporting === type ? <Loader2 className="h-4 w-4 animate-spin" /> : <Download className="h-4 w-4" />}
                Unduh {type === 'configuration' ? 'configuration' : 'full'} ZIP
              </Button>
            </div>
          ))}
        </div>

        <div className="space-y-3 rounded-md border p-4">
          <div>
            <Label htmlFor="backup-file">Validasi / restore configuration package</Label>
            <p className="mt-1 text-xs text-muted-foreground">
              Upload ZIP untuk memeriksa manifest dan checksum. Full package hanya dapat dipulihkan
              melalui CLI host.
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Input
              ref={inputRef}
              id="backup-file"
              type="file"
              accept=".zip,application/zip"
              disabled={validating || restoring}
              onChange={(event) => void handleFileChange(event)}
            />
            {validating && <Loader2 className="h-4 w-4 animate-spin text-muted-foreground" />}
          </div>

          {summary && (
            <div className="space-y-2 rounded-md bg-muted/50 p-3 text-xs">
              <p className="font-medium">Package tervalidasi: {summary.package_type}</p>
              <p>
                {summary.file_count} file · {formatBackupBytes(summary.total_bytes)} · schema{' '}
                {summary.schema_version} · app {summary.app_version}
              </p>
              <p>Section: {summary.included_sections.join(', ') || '—'}</p>
              <p>.env: {summary.has_env ? 'termasuk (tidak ditampilkan)' : 'tidak ada'}</p>
            </div>
          )}

          {summary?.package_type === 'configuration' && selectedFile && (
            <div className="space-y-3 border-t pt-3">
              <Label htmlFor="restore-confirmation">Ketik RESTORE untuk mengganti konfigurasi</Label>
              <Input
                id="restore-confirmation"
                value={confirmation}
                onChange={(event) => setConfirmation(event.target.value)}
                placeholder="RESTORE"
                autoComplete="off"
                disabled={restoring}
              />
              <Button
                className="gap-2"
                variant="destructive"
                disabled={restoring || !isRestoreConfirmationValid(confirmation)}
                onClick={() => void handleRestore()}
              >
                {restoring ? <Loader2 className="h-4 w-4 animate-spin" /> : <Upload className="h-4 w-4" />}
                Pulihkan konfigurasi
              </Button>
            </div>
          )}

          {summary?.package_type === 'full' && selectedFile && (
            <div className="rounded-md border border-blue-500/40 bg-blue-500/10 p-3 text-xs">
              Full restore mengganti Docker volumes dan <b>.env</b>. Jalankan di host:
              <code className="mt-2 block break-all rounded bg-background p-2">
                python tools/vista_backup.py restore {selectedFile.name} --project-dir . --confirm RESTORE
              </code>
            </div>
          )}
        </div>

        {(status?.safety_backups?.length ?? 0) > 0 && (
          <div className="rounded-md border p-3 text-xs text-muted-foreground">
            Safety backup terakhir tersedia: {status?.safety_backups[status.safety_backups.length - 1]?.id}
          </div>
        )}
      </CardContent>
    </Card>
  );
}
