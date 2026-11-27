CREATE TABLE writing_atlases (
    user_id uuid PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    enrollment_id uuid NOT NULL,
    revision bigint NOT NULL DEFAULT 0,
    dirty boolean NOT NULL DEFAULT true,
    last_processed_at timestamptz,
    generated_at timestamptz,
    snapshot jsonb
);

CREATE TABLE trace_embeddings (
    trace_id uuid PRIMARY KEY REFERENCES traces(id) ON DELETE CASCADE,
    user_id uuid NOT NULL REFERENCES writing_atlases(user_id) ON DELETE CASCADE,
    source_version integer NOT NULL,
    model_revision text NOT NULL,
    embedding real[] NOT NULL CHECK (
        array_ndims(embedding) = 1 AND cardinality(embedding) = 1024
        AND array_position(embedding, NULL) IS NULL
    ),
    embedded_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX trace_embeddings_user_idx ON trace_embeddings(user_id);

CREATE VIEW writing_atlas_eligible_traces AS
SELECT t.id, t.user_id, t.title, t.content, t.finalized_at, t.version_integer
FROM traces t
WHERE t.status = 'FINALIZED' AND t.finalized_at IS NOT NULL
    AND NOT t.is_encrypted AND t.encryption_metadata IS NULL
    AND NOT t.is_blank AND NULLIF(btrim(t.content), '') IS NOT NULL
    AND NOT EXISTS (SELECT 1 FROM journals j WHERE j.id = t.journal_id AND j.is_encrypted);

-- A removal must hide the old snapshot immediately, including theme labels
-- derived from the removed trace. Apply once per affected user, even on a bulk delete.
CREATE FUNCTION writing_atlas_forget_removed_embeddings() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE writing_atlases
    SET snapshot = NULL, generated_at = NULL, revision = revision + 1, dirty = true
    WHERE user_id IN (SELECT DISTINCT user_id FROM removed_embeddings);
    RETURN NULL;
END $$;
CREATE TRIGGER writing_atlas_forget_removed_embeddings AFTER DELETE ON trace_embeddings
    REFERENCING OLD TABLE AS removed_embeddings
    FOR EACH STATEMENT EXECUTE FUNCTION writing_atlas_forget_removed_embeddings();

CREATE FUNCTION writing_atlas_forget_ineligible_trace() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF OLD.user_id IS DISTINCT FROM NEW.user_id
        OR NOT EXISTS (SELECT 1 FROM writing_atlas_eligible_traces WHERE id = NEW.id) THEN
        DELETE FROM trace_embeddings WHERE trace_id = NEW.id;
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER writing_atlas_forget_ineligible_trace
    AFTER UPDATE OF user_id, status, is_encrypted, encryption_metadata, is_blank, finalized_at, journal_id, content ON traces
    FOR EACH ROW WHEN (
        OLD.user_id IS DISTINCT FROM NEW.user_id OR OLD.status IS DISTINCT FROM NEW.status
        OR OLD.is_encrypted IS DISTINCT FROM NEW.is_encrypted
        OR OLD.encryption_metadata IS DISTINCT FROM NEW.encryption_metadata
        OR OLD.is_blank IS DISTINCT FROM NEW.is_blank OR OLD.finalized_at IS DISTINCT FROM NEW.finalized_at
        OR OLD.journal_id IS DISTINCT FROM NEW.journal_id OR NULLIF(btrim(NEW.content), '') IS NULL
    ) EXECUTE FUNCTION writing_atlas_forget_ineligible_trace();

CREATE FUNCTION writing_atlas_forget_encrypted_journal() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM trace_embeddings e USING traces t WHERE e.trace_id = t.id AND t.journal_id = NEW.id;
    RETURN NULL;
END $$;
CREATE TRIGGER writing_atlas_forget_encrypted_journal AFTER UPDATE OF is_encrypted ON journals
    FOR EACH ROW WHEN (NEW.is_encrypted AND NOT OLD.is_encrypted)
    EXECUTE FUNCTION writing_atlas_forget_encrypted_journal();

CREATE FUNCTION writing_atlas_revoke_consent() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM writing_atlases WHERE user_id = NEW.id;
    RETURN NULL;
END $$;
CREATE TRIGGER writing_atlas_revoke_consent
    AFTER UPDATE OF ai_features_enabled, ai_features_enabled_by_admin, principal_type, is_platform_user ON users
    FOR EACH ROW WHEN (
        NOT NEW.ai_features_enabled OR NOT NEW.ai_features_enabled_by_admin
        OR NEW.principal_type <> 'HUMAN' OR NOT NEW.is_platform_user
    ) EXECUTE FUNCTION writing_atlas_revoke_consent();
