-- Grace period for the orphaned-image cleanup (Foodly-FE #554).
--
-- `last_used_at` is when an image's bytes were last uploaded or a recipe last
-- dropped it (removed from the gallery or as main image, recipe deleted). The
-- cleanup only deletes unreferenced images whose `last_used_at` is older than
-- the grace period, so an edit still in progress elsewhere (another device, the
-- offline queue) can re-attach an image that was just removed.
--
-- Rows that existed before this column get the time of the migration, i.e.
-- they are only collected one grace period after the deploy.

ALTER TABLE images ADD COLUMN IF NOT EXISTS last_used_at TIMESTAMPTZ NOT NULL DEFAULT now();

-- The cleanup's reference checks look images up from these sides.
CREATE INDEX IF NOT EXISTS idx_recipe_images_image ON recipe_images(image_id);
CREATE INDEX IF NOT EXISTS idx_recipes_main_image ON recipes(main_image_id);
CREATE INDEX IF NOT EXISTS idx_users_profile_picture ON users(profile_picture);

-- Locks the rows in id order so concurrent saves of recipes sharing images
-- cannot deadlock on them. A no-key update does not conflict with the
-- key-share locks of foreign-key checks.
CREATE OR REPLACE FUNCTION images_touch(ids BIGINT[]) RETURNS void AS $$
BEGIN
    UPDATE images SET last_used_at = now()
    WHERE id IN (
        SELECT id FROM images WHERE id = ANY(ids) ORDER BY id FOR NO KEY UPDATE
    );
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE FUNCTION recipe_images_touch_released() RETURNS trigger AS $$
BEGIN
    PERFORM images_touch(ARRAY(SELECT image_id FROM released));
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER recipe_images_touch_released
    AFTER DELETE ON recipe_images
    REFERENCING OLD TABLE AS released
    FOR EACH STATEMENT EXECUTE FUNCTION recipe_images_touch_released();

CREATE OR REPLACE FUNCTION recipes_touch_released_main_image() RETURNS trigger AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM images_touch(ARRAY(
            SELECT main_image_id FROM old_recipes WHERE main_image_id IS NOT NULL
        ));
    ELSE
        PERFORM images_touch(ARRAY(
            SELECT o.main_image_id
            FROM old_recipes o JOIN new_recipes n USING (id)
            WHERE o.main_image_id IS NOT NULL
              AND o.main_image_id IS DISTINCT FROM n.main_image_id
        ));
    END IF;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER recipes_touch_released_main_image_update
    AFTER UPDATE ON recipes
    REFERENCING OLD TABLE AS old_recipes NEW TABLE AS new_recipes
    FOR EACH STATEMENT EXECUTE FUNCTION recipes_touch_released_main_image();

CREATE OR REPLACE TRIGGER recipes_touch_released_main_image_delete
    AFTER DELETE ON recipes
    REFERENCING OLD TABLE AS old_recipes
    FOR EACH STATEMENT EXECUTE FUNCTION recipes_touch_released_main_image();
