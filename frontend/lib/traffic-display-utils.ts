export const trafficDisplayPath = (slug: string) => `/traffic-display/group/${encodeURIComponent(slug)}`;

export const trafficDisplayWebSocketPath = (slug: string, token: string) =>
  `/api/ws?traffic_group=${encodeURIComponent(slug)}&traffic_group_token=${encodeURIComponent(token)}`;

export const trafficClassLabel = (value: string) => ({
  motorcycle: 'Motor',
  car: 'Mobil',
  truck: 'Truk',
  bus: 'Bus',
}[value] ?? value);
