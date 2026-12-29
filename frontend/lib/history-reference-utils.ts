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

export interface HistoryFleetCandidate {
  sample_id: number;
  plate: string;
  count: number;
  verified_count: number;
  corrected_count: number;
  last_seen: string;
  timestamp: string;
  camera_id?: number | null;
  camera_ids: number[];
  crop?: string | null;
  confidence: number;
  verification_status?: string | null;
  is_correct?: boolean | null;
  visual_distance?: number | null;
  ocr_distance: number;
  score: number;
}

export interface HistoryFleetResponse {
  doubtful: boolean;
  min_confidence: number;
  suggested: string | null;
  candidates: HistoryFleetCandidate[];
}

export function fleetPrefillCandidate(
  response: HistoryFleetResponse | null,
): HistoryFleetCandidate | null {
  if (!response?.doubtful || !response.suggested) return null;
  return response.candidates.find((candidate) => candidate.plate === response.suggested)
    ?? response.candidates[0]
    ?? null;
}
