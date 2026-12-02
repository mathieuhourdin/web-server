-- Local Atlas processing and generative AI have different eligibility.
-- Keep the existing admin stop switch; drafts and thread summaries continue
-- to use atlas_ai_user_eligible, as do all hosted descriptions.
CREATE FUNCTION atlas_local_user_eligible(target uuid) RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM users u WHERE u.id = target
            AND u.ai_features_enabled_by_admin AND u.principal_type = 'HUMAN' AND u.is_platform_user
    )
$$;

DROP TRIGGER writing_atlas_initialize_eligible_account ON users;
CREATE TRIGGER writing_atlas_initialize_eligible_account
    AFTER INSERT OR UPDATE OF ai_features_enabled_by_admin, principal_type, is_platform_user
    ON users FOR EACH ROW WHEN (
        NEW.ai_features_enabled_by_admin AND NEW.principal_type = 'HUMAN' AND NEW.is_platform_user
    ) EXECUTE FUNCTION writing_atlas_initialize_eligible_account();

CREATE OR REPLACE FUNCTION writing_atlas_revoke_consent() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM atlas_embedding_sources WHERE user_id = NEW.id;
    IF NOT NEW.ai_features_enabled_by_admin OR NEW.principal_type <> 'HUMAN'
        OR NOT NEW.is_platform_user THEN
        DELETE FROM writing_atlases WHERE user_id = NEW.id;
    ELSE
        -- Preserve the map and its local labels. Bump the revision even for a
        -- pending map so a description already in flight cannot be saved.
        UPDATE writing_atlases
        SET revision = revision + 1,
            snapshot = (snapshot - 'domain_description_retry_after') || jsonb_build_object(
                'groups', coalesce((
                    SELECT jsonb_agg(g.item - ARRAY['title', 'summary', 'description_retry_after'] ORDER BY g.position)
                    FROM jsonb_array_elements(snapshot->'groups') WITH ORDINALITY AS g(item, position)
                ), '[]'::jsonb),
                'domains', coalesce((
                    SELECT jsonb_agg(d.item - ARRAY['title', 'summary'] ORDER BY d.position)
                    FROM jsonb_array_elements(snapshot->'domains') WITH ORDINALITY AS d(item, position)
                ), '[]'::jsonb)
            )
        WHERE user_id = NEW.id;
    END IF;
    RETURN NULL;
END $$;

DROP TRIGGER writing_atlas_revoke_consent ON users;
CREATE TRIGGER writing_atlas_revoke_consent
    AFTER UPDATE OF ai_features_enabled, ai_features_enabled_by_admin, principal_type, is_platform_user
    ON users FOR EACH ROW WHEN (
        (OLD.ai_features_enabled AND NOT NEW.ai_features_enabled)
        OR NOT NEW.ai_features_enabled_by_admin OR NEW.principal_type <> 'HUMAN' OR NOT NEW.is_platform_user
    ) EXECUTE FUNCTION writing_atlas_revoke_consent();

-- Only initialize the queue. The bounded worker creates the missing vectors
-- and the scheduled grouping run publishes them, as for existing accounts.
WITH eligible_missing AS MATERIALIZED (
    SELECT u.id FROM users u
    WHERE u.ai_features_enabled_by_admin AND u.principal_type = 'HUMAN' AND u.is_platform_user
      AND NOT EXISTS (SELECT 1 FROM writing_atlases a WHERE a.user_id = u.id)
    ORDER BY u.id
    FOR SHARE OF u
)
INSERT INTO writing_atlases (user_id, enrollment_id)
SELECT id, gen_random_uuid() FROM eligible_missing
ON CONFLICT (user_id) DO NOTHING;
