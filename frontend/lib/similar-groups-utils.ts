export interface SimilarGroupEntry {
  id: number;
  plate: string;
  confidence: number;
  camera_id?: number | null;
  timestamp: string;
  score?: number;
  verification_status?: string | null;
}

export interface SimilarGroup<T extends SimilarGroupEntry = SimilarGroupEntry> {
  items: T[];
}

export function visibleSimilarGroups<T extends SimilarGroup>(
  groups: T[],
  statusFilter: string,
): T[] {
  if (statusFilter.trim()) {
    return groups;
  }
  return groups
    .map((group) => ({
      ...group,
      items: group.items.filter(
        (item) =>
          item.verification_status !== 'VERIFIED' && item.verification_status !== 'CORRECTED',
      ),
    }))
    .filter((group) => group.items.length > 1);
}
