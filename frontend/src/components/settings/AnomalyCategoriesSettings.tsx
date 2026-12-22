import { useEffect, useState } from 'react';
import { Loader2, Plus, Save, Tags } from 'lucide-react';

import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { AXIOS_INSTANCE } from '@/lib/rust_api/custom-axios';
import { getErrorMessage } from '@/src/main';

interface AnomalyCategory {
  id: number;
  name: string;
  is_active: boolean;
}

function CategoryRow({
  category,
  busy,
  onSave,
  onDeactivate,
}: {
  category: AnomalyCategory;
  busy: boolean;
  onSave: (id: number, name: string) => void;
  onDeactivate: (id: number) => void;
}) {
  const [name, setName] = useState(category.name);

  useEffect(() => setName(category.name), [category.name]);

  return (
    <div className="flex flex-wrap items-center gap-2 rounded-md border p-2">
      <Input
        aria-label={`Nama kategori ${category.name}`}
        value={name}
        maxLength={80}
        onChange={(event) => setName(event.target.value)}
        className="min-w-40 flex-1"
      />
      <Badge variant={category.is_active ? 'default' : 'secondary'}>
        {category.is_active ? 'Aktif' : 'Nonaktif'}
      </Badge>
      <Button
        variant="outline"
        size="sm"
        disabled={busy || !name.trim() || name.trim() === category.name}
        onClick={() => onSave(category.id, name.trim())}
      >
        <Save className="mr-1 h-3.5 w-3.5" /> Simpan
      </Button>
      {category.is_active && (
        <Button
          variant="outline"
          size="sm"
          disabled={busy}
          onClick={() => onDeactivate(category.id)}
        >
          Nonaktifkan
        </Button>
      )}
    </div>
  );
}

export default function AnomalyCategoriesSettings() {
  const [categories, setCategories] = useState<AnomalyCategory[]>([]);
  const [name, setName] = useState('');
  const [loading, setLoading] = useState(true);
  const [busyId, setBusyId] = useState<number | 'create' | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    try {
      const response = await AXIOS_INSTANCE.get<AnomalyCategory[]>('/api/anomaly-categories');
      setCategories(response.data);
      setError(null);
    } catch (cause) {
      setError(getErrorMessage(cause));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void load();
  }, []);

  const create = async () => {
    setBusyId('create');
    setError(null);
    try {
      await AXIOS_INSTANCE.post('/api/anomaly-categories', { name: name.trim() });
      setName('');
      await load();
    } catch (cause) {
      setError(getErrorMessage(cause));
    } finally {
      setBusyId(null);
    }
  };

  const update = async (id: number, body: Partial<Pick<AnomalyCategory, 'name' | 'is_active'>>) => {
    setBusyId(id);
    setError(null);
    try {
      await AXIOS_INSTANCE.patch(`/api/anomaly-categories/${id}`, body);
      await load();
    } catch (cause) {
      setError(getErrorMessage(cause));
    } finally {
      setBusyId(null);
    }
  };

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <Tags className="h-4 w-4" /> Kategori Ketidaksesuaian
        </CardTitle>
        <CardDescription>
          Kelola kategori yang dapat dipasang pada catatan History. Menonaktifkan kategori tidak
          menghapus tanda yang sudah ada.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        <form
          className="flex flex-wrap gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            if (name.trim()) void create();
          }}
        >
          <Input
            aria-label="Nama kategori ketidaksesuaian baru"
            placeholder="Contoh: Lampu kendaraan mati"
            value={name}
            maxLength={80}
            onChange={(event) => setName(event.target.value)}
            className="min-w-48 flex-1"
          />
          <Button type="submit" disabled={busyId !== null || !name.trim()}>
            {busyId === 'create' ? <Loader2 className="mr-1 h-4 w-4 animate-spin" /> : <Plus className="mr-1 h-4 w-4" />}
            Tambah
          </Button>
        </form>
        {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
        {loading ? (
          <div className="flex items-center gap-2 text-sm text-muted-foreground">
            <Loader2 className="h-4 w-4 animate-spin" /> Memuat kategori…
          </div>
        ) : categories.length === 0 ? (
          <p className="rounded-md border border-dashed p-3 text-sm text-muted-foreground">
            Belum ada kategori ketidaksesuaian.
          </p>
        ) : (
          <div className="space-y-2">
            {categories.map((category) => (
              <CategoryRow
                key={category.id}
                category={category}
                busy={busyId === category.id}
                onSave={(id, categoryName) => void update(id, { name: categoryName })}
                onDeactivate={(id) => void update(id, { is_active: false })}
              />
            ))}
          </div>
        )}
      </CardContent>
    </Card>
  );
}
