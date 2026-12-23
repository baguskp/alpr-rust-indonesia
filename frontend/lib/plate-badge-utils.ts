export function formatPlateBadge(value: string): string {
  const raw = (value ?? '').trim().toUpperCase();
  if (!raw) return '—';
  const compact = raw.replace(/\s+/g, '');
  if (raw !== compact) return raw;
  const match = compact.match(/^([A-Z?]{1,2})([0-9?]{1,4})([A-Z?]{1,3})$/);
  return match ? `${match[1]} ${match[2]} ${match[3]}` : raw;
}
