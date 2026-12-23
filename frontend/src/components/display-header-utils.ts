export type DisplayConnectionTone = 'live' | 'warning' | 'offline';

export const formatDisplayClock = (value: Date) => new Intl.DateTimeFormat('id-ID', {
  dateStyle: 'medium',
  timeStyle: 'medium',
}).format(value);

export const getDisplayConnectionState = (connection: string): {
  label: string;
  tone: DisplayConnectionTone;
} => {
  if (connection === 'connected') return { label: 'LIVE', tone: 'live' };
  if (connection === 'reconnecting') return { label: 'Menghubungkan ulang…', tone: 'warning' };
  if (connection === 'invalid URL') return { label: 'URL tidak valid', tone: 'offline' };
  return { label: 'Menghubungkan…', tone: 'warning' };
};
