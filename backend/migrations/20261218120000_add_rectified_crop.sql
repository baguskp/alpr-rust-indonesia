-- Preserve the original crop while making the validated rectified crop the preferred one.
ALTER TABLE plate_reads ADD COLUMN plate_crop_original TEXT;
