export interface PlateReviewResult {
  status: 'verified' | 'corrected' | 'unverifiable';
  correctedPlate: string | null;
}

export function resolvePlateReview({
  unverifiable,
  original,
  edited,
  formatted,
}: {
  unverifiable: boolean;
  original: string;
  edited: string;
  formatted: string;
}): PlateReviewResult {
  if (unverifiable) {
    return { status: 'unverifiable', correctedPlate: null };
  }
  if (edited === original) {
    return { status: 'verified', correctedPlate: null };
  }
  return { status: 'corrected', correctedPlate: formatted };
}

export interface BulkVerificationPayload {
  correct: boolean;
  corrected_plate?: string;
}

export function resolveBulkVerification(
  current: string,
  target: string,
): BulkVerificationPayload {
  if (current === target) {
    return { correct: true };
  }
  return { correct: false, corrected_plate: target };
}
