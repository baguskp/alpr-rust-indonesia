import { useEffect, useMemo, useState } from 'react';
import { Loader2, Search } from 'lucide-react';

import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { AXIOS_INSTANCE } from '@/lib/rust_api/custom-axios';
import { getErrorMessage } from '@/src/main';

export interface AnomalyCategory {
  id: number;
  name: string;
  is_active: boolean;
}

export interface HistoryAnomalyCategory {
  id: number;
  name: string;
  is_active?: boolean;
}

export default function HistoryAnomalyTags({
  plateReadId,
  categories,
  current = [],
  loading = false,
  onSaved,
  readOnly = false,
}: {
  plateReadId: number;
  categories: AnomalyCategory[];
  current?: HistoryAnomalyCategory[];
  loading?: boolean;
  onSaved?: () => void;
  readOnly?: boolean;
}) {
  const currentIds = current.map((category) => category.id);
  const currentKey = [...currentIds].sort((a, b) => a - b).join(',');
  const [selectedIds, setSelectedIds] = useState<number[]>(currentIds);
  const [open, setOpen] = useState(false);
  const [search, setSearch] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setSelectedIds(currentIds);
  }, [plateReadId, currentKey]);

  const available = useMemo(() => {
    const needle = search.trim().toLocaleLowerCase();
    return categories
      .filter((category) => category.is_active || currentIds.includes(category.id))
      .filter((category) => !needle || category.name.toLocaleLowerCase().includes(needle));
  }, [categories, currentIds, search]);
  const dirty = [...selectedIds].sort((a, b) => a - b).join(',') !== currentKey;

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      await AXIOS_INSTANCE.put(`/api/history/${plateReadId}/anomalies`, {
        category_ids: [...new Set(selectedIds)].sort((a, b) => a - b),
      });
      setOpen(false);
      onSaved?.();
    } catch (cause) {
      setError(getErrorMessage(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex flex-wrap items-center gap-1.5 text-xs">
      <div className="flex flex-wrap gap-1">
        {current.length ? current.map((category) => (
          <Badge key={category.id} variant="outline" className="rounded-full px-1.5 py-0 text-[10px]">
            {category.name}{category.is_active === false ? ' · nonaktif' : ''}
          </Badge>
        )) : <span className="text-muted-foreground">—</span>}
      </div>
      {!readOnly && (
        <Dialog open={open} onOpenChange={setOpen}>
          <DialogTrigger>
            <Button variant="ghost" size="sm" className="h-7 px-1.5 text-[11px] text-primary">
              {current.length ? 'Ubah' : 'Tandai'}
            </Button>
          </DialogTrigger>
          <DialogContent className="sm:max-w-md">
            <DialogHeader>
              <DialogTitle>Ketidaksesuaian</DialogTitle>
              <DialogDescription>
                Pilih satu atau beberapa kategori untuk catatan History ini.
              </DialogDescription>
            </DialogHeader>
            <div className="relative">
              <Search className="pointer-events-none absolute left-2.5 top-2.5 h-4 w-4 text-muted-foreground" />
              <Input
                autoFocus
                value={search}
                onChange={(event) => setSearch(event.target.value)}
                placeholder="Cari kategori…"
                className="pl-9"
              />
            </div>
            <div className="max-h-64 space-y-1 overflow-y-auto rounded-md border p-2">
              {loading ? (
                <span className="flex items-center gap-1 p-2 text-sm text-muted-foreground">
                  <Loader2 className="h-4 w-4 animate-spin" /> Memuat kategori…
                </span>
              ) : available.length ? (
                available.map((category) => (
                  <label key={category.id} className="flex cursor-pointer items-start gap-2 rounded px-2 py-2 text-sm hover:bg-muted/60">
                    <input
                      type="checkbox"
                      checked={selectedIds.includes(category.id)}
                      onChange={(event) => setSelectedIds((previous) => event.target.checked
                        ? [...new Set([...previous, category.id])]
                        : previous.filter((id) => id !== category.id))}
                    />
                    <span>{category.name}{!category.is_active ? ' · nonaktif' : ''}</span>
                  </label>
                ))
              ) : (
                <p className="p-2 text-sm text-muted-foreground">
                  {categories.length ? 'Kategori tidak ditemukan.' : 'Belum ada kategori. Kelola di Settings.'}
                </p>
              )}
            </div>
            {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
            <DialogFooter>
              <Button variant="outline" onClick={() => setOpen(false)} disabled={busy}>Batal</Button>
              <Button disabled={loading || busy || !dirty} onClick={() => void save()}>
                {busy && <Loader2 className="mr-1 h-4 w-4 animate-spin" />}
                Simpan
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      )}
    </div>
  );
}
