-- Adaptive OCR memory only becomes active after repeated operator confirmation.
ALTER TABLE plate_corrections ADD COLUMN confirmations INTEGER NOT NULL DEFAULT 0;
UPDATE plate_corrections SET confirmations = 1 WHERE confirmations = 0;
