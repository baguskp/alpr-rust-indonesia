# Sprint 1: correction provenance

Correction memory is now sourced only from `plate_correction_evidence`, not from legacy `plate_corrections.confirmations`.

- Each `plate_reads` row has a persisted `passage_id`.
- Each read can have only one current evidence row (`UNIQUE plate_read_id`); correcting the same read again updates it.
- Existing reads receive unique `legacy-read-{id}` passage IDs because their historical passage boundaries are unknown.
- Runtime memory requires at least three distinct passages and at least 90% agreement for the same raw/corrected pair.
- Conflicting labels remain visible and are not auto-applied.
- Fuzzy correction is disabled; only exact raw-to-corrected mappings are eligible.
- Unverifiable or corrected-to-current labels remove that read's correction evidence.

The operator verification endpoint updates the evidence and history row in one SQLite transaction. `plate_corrections` remains synchronized for compatibility with older tools, but is not trusted as learning evidence.
