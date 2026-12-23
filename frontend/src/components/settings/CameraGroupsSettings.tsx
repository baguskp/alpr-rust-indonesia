import { useEffect, useState } from 'react';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { useAuthStore } from '@/src/store/useAuthStore';

type Group = { id: number; name: string; slug: string; enabled: boolean; display_url?: string | null };
type Camera = { id: number; name: string };

export default function CameraGroupsSettings() {
  const { token } = useAuthStore();
  const [groups, setGroups] = useState<Group[]>([]);
  const [cameras, setCameras] = useState<Camera[]>([]);
  const [members, setMembers] = useState<Record<number, number[]>>({});
  const [name, setName] = useState('');
  const [slug, setSlug] = useState('');
  const [url, setUrl] = useState('');
  const [copied, setCopied] = useState<string | null>(null);

  const headers = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' };
  const load = async () => {
    const [groupsResponse, camerasResponse] = await Promise.all([
      fetch('/api/camera-groups', { headers }),
      fetch('/api/cameras', { headers }),
    ]);
    if (groupsResponse.ok) {
      const values: Group[] = await groupsResponse.json();
      setGroups(values);
      const entries = await Promise.all(values.map(async (group) => {
        const response = await fetch(`/api/camera-groups/${group.id}/cameras`, { headers });
        const assigned: Camera[] = response.ok ? await response.json() : [];
        return [group.id, assigned.map((camera) => camera.id)] as const;
      }));
      setMembers(Object.fromEntries(entries));
    }
    if (camerasResponse.ok) {
      const values: Camera[] = await camerasResponse.json();
      setCameras(values);
    }
  };
  useEffect(() => { void load(); }, []);

  const create = async () => {
    const response = await fetch('/api/camera-groups', {
      method: 'POST', headers, body: JSON.stringify({ name, slug, enabled: true }),
    });
    if (!response.ok) return;
    const result = await response.json();
    setUrl(`${window.location.origin}${result.display_url}`);
    setName(''); setSlug(''); await load();
  };

  const copyUrl = async (value: string) => {
    await navigator.clipboard.writeText(value);
    setCopied(value);
    window.setTimeout(() => setCopied(null), 1500);
  };

  const regenerate = async (groupId: number) => {
    const response = await fetch(`/api/camera-groups/${groupId}/regenerate-token`, {
      method: 'POST', headers,
    });
    if (!response.ok) return;
    const result = await response.json();
    setUrl(`${window.location.origin}${result.display_url}`);
    setCopied(null);
    await load();
  };

  const toggleCamera = async (groupId: number, cameraId: number) => {
    const assigned = members[groupId]?.includes(cameraId) ?? false;
    await fetch(`/api/camera-groups/${groupId}/cameras/${cameraId}`, {
      method: assigned ? 'DELETE' : 'POST', headers,
    });
    setMembers((current) => ({
      ...current,
      [groupId]: assigned
        ? (current[groupId] ?? []).filter((id) => id !== cameraId)
        : [...(current[groupId] ?? []), cameraId],
    }));
  };

  return (
    <section className="space-y-4 rounded-xl border p-4">
      <div>
        <h2 className="text-lg font-semibold">Grup kamera display</h2>
        <p className="text-sm text-muted-foreground">URL display bersifat publik dan read-only.</p>
      </div>
      <div className="grid gap-2 md:grid-cols-[1fr_1fr_auto]">
        <Input placeholder="Nama, mis. Timbangan 1" value={name} onChange={(event) => setName(event.target.value)} />
        <Input placeholder="Slug, mis. timbangan-1" value={slug} onChange={(event) => setSlug(event.target.value)} />
        <Button onClick={() => void create()} disabled={!name.trim() || !slug.trim()}>Buat grup</Button>
      </div>
      {url && (
        <div className="flex flex-wrap items-center gap-2 rounded bg-muted p-2 text-sm">
          <span className="min-w-0 flex-1 break-all">URL display: {url}</span>
          <Button size="sm" variant="outline" onClick={() => void copyUrl(url)}>
            {copied === url ? 'Tersalin' : 'Salin URL'}
          </Button>
        </div>
      )}
      <div className="space-y-3">
        {groups.map((group) => (
          <div key={group.id} className="rounded-lg border p-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="font-medium">{group.name} <span className="text-muted-foreground">/{group.slug}</span></div>
              <Button size="sm" variant="outline" onClick={() => void regenerate(group.id)}>
                Buat ulang URL
              </Button>
            </div>
            {group.display_url ? (
              <div className="mt-2 flex flex-wrap items-center gap-2 rounded bg-muted p-2 text-sm">
                <span className="min-w-0 flex-1 break-all">URL display: {window.location.origin}{group.display_url}</span>
                <Button size="sm" variant="outline" onClick={() => void copyUrl(`${window.location.origin}${group.display_url}`)}>
                  {copied === `${window.location.origin}${group.display_url}` ? 'Tersalin' : 'Salin URL'}
                </Button>
              </div>
            ) : (
              <p className="mt-2 text-xs text-muted-foreground">URL lama tetap valid, tetapi token lama tidak dapat ditampilkan kembali. Buat ulang URL sekali untuk menyimpannya di UI.</p>
            )}
            <div className="mt-2 flex flex-wrap gap-2">
              {cameras.map((camera) => {
                const assigned = members[group.id]?.includes(camera.id) ?? false;
                return (
                  <Button key={camera.id} size="sm" variant={assigned ? 'default' : 'outline'} onClick={() => void toggleCamera(group.id, camera.id)}>
                    {assigned ? '✓ ' : ''}{camera.name}
                  </Button>
                );
              })}
            </div>
          </div>
        ))}
      </div>
    </section>
  );
}
