-- Atlas initialization follows account eligibility, independently of API reads.
-- Leave the existing revocation trigger responsible for deleting derived data.
CREATE FUNCTION writing_atlas_initialize_eligible_account() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO writing_atlases (user_id, enrollment_id)
    VALUES (NEW.id, gen_random_uuid())
    ON CONFLICT (user_id) DO NOTHING;
    RETURN NULL;
END $$;

CREATE TRIGGER writing_atlas_initialize_eligible_account
    AFTER INSERT OR UPDATE OF ai_features_enabled, ai_features_enabled_by_admin, principal_type, is_platform_user
    ON users FOR EACH ROW WHEN (
        NEW.ai_features_enabled AND NEW.ai_features_enabled_by_admin
        AND NEW.principal_type = 'HUMAN' AND NEW.is_platform_user
    ) EXECUTE FUNCTION writing_atlas_initialize_eligible_account();

-- Keep all existing snapshots, enrollment IDs and saved vectors. Lock each
-- missing account while checking eligibility so a concurrent opt-out wins.
WITH eligible_missing AS MATERIALIZED (
    SELECT u.id FROM users u
    WHERE u.ai_features_enabled AND u.ai_features_enabled_by_admin
      AND u.principal_type = 'HUMAN' AND u.is_platform_user
      AND NOT EXISTS (SELECT 1 FROM writing_atlases a WHERE a.user_id = u.id)
    ORDER BY u.id
    FOR SHARE OF u
)
INSERT INTO writing_atlases (user_id, enrollment_id)
SELECT id, gen_random_uuid() FROM eligible_missing
ON CONFLICT (user_id) DO NOTHING;
