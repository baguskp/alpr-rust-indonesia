export interface HistoryReferenceCandidate {
  id: number;
  plate: string;
  confidence: number;
  camera_id?: number | null;
  timestamp: string;
  visual_distance: number;
  score: number;
  crop?: string | null;
  verification_status?: string | null;
  corrected_plate?: string | null;
  is_correct?: boolean | null;
}

export function referencePlate(candidate: HistoryReferenceCandidate): string {
  return candidate.corrected_plate?.trim() || candidate.plate;
}

function isTrusted(candidate: HistoryReferenceCandidate): boolean {
  const status = candidate.verification_status?.toUpperCase();
  return status === 'VERIFIED'
    || status === 'CORRECTED'
    || candidate.is_correct === true
    || (candidate.is_correct === false && Boolean(candidate.corrected_plate?.trim()));
}

export function selectReferenceSuggestion(
  candidates: HistoryReferenceCandidate[],
): HistoryReferenceCandidate | null {
  const trusted = candidates
    .filter((candidate) => isTrusted(candidate) && candidate.score >= 0.7)
    .sort((a, b) => b.score - a.score);
  if (trusted.length === 0) return null;

  const plates = new Set(trusted.map(referencePlate));
  return plates.size === 1 ? trusted[0] : null;
}
