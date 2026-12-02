DROP TRIGGER writing_atlas_initialize_eligible_account ON users;
CREATE TRIGGER writing_atlas_initialize_eligible_account
    AFTER INSERT OR UPDATE OF ai_features_enabled, ai_features_enabled_by_admin, principal_type, is_platform_user
    ON users FOR EACH ROW WHEN (
        NEW.ai_features_enabled AND NEW.ai_features_enabled_by_admin
        AND NEW.principal_type = 'HUMAN' AND NEW.is_platform_user
    ) EXECUTE FUNCTION writing_atlas_initialize_eligible_account();

CREATE OR REPLACE FUNCTION writing_atlas_revoke_consent() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM writing_atlases WHERE user_id = NEW.id;
    DELETE FROM atlas_embedding_sources WHERE user_id = NEW.id;
    RETURN NULL;
END $$;

DROP TRIGGER writing_atlas_revoke_consent ON users;
CREATE TRIGGER writing_atlas_revoke_consent
    AFTER UPDATE OF ai_features_enabled, ai_features_enabled_by_admin, principal_type, is_platform_user
    ON users FOR EACH ROW WHEN (
        NOT NEW.ai_features_enabled OR NOT NEW.ai_features_enabled_by_admin
        OR NEW.principal_type <> 'HUMAN' OR NOT NEW.is_platform_user
    ) EXECUTE FUNCTION writing_atlas_revoke_consent();

DELETE FROM writing_atlases a WHERE NOT atlas_ai_user_eligible(a.user_id);
DROP FUNCTION atlas_local_user_eligible(uuid);
