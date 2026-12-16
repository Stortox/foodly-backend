-- When an image's bytes were last uploaded (Foodly-FE #554), for the orphan
-- cleanup's grace period. Re-uploading known bytes refreshes it, so an image
-- that is being attached again is never collected in between.
--
-- Rows that existed before this column get the time of the migration, i.e.
-- they are only collected one grace period after the deploy.

ALTER TABLE images ADD COLUMN IF NOT EXISTS uploaded_at TIMESTAMPTZ NOT NULL DEFAULT now();
