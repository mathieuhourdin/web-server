-- Private BGE-M3 projections of drafts and published writing-thread summaries.
-- One row per source: it is both the durable work request (requested_*, due_at)
-- and the latest saved result (embedded_*, embedding). No history is kept.
-- Finalized traces stay in trace_embeddings; these vectors never enter the Atlas.

-- Draft scheduling policy. Kept together here so tuning is a one-line migration;
-- the Rust worker reads the cooldown through this function too.
CREATE FUNCTION atlas_draft_embedding_min_chars() RETURNS integer
    LANGUAGE sql IMMUTABLE AS $$ SELECT 500 $$;
CREATE FUNCTION atlas_draft_embedding_cooldown() RETURNS interval
    LANGUAGE sql IMMUTABLE AS $$ SELECT interval '10 minutes' $$;

-- Same AI gate as the Atlas read and job queries.
CREATE FUNCTION atlas_ai_user_eligible(target uuid) RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM users u WHERE u.id = target
            AND u.ai_features_enabled AND u.ai_features_enabled_by_admin
            AND u.principal_type = 'HUMAN' AND u.is_platform_user
    )
$$;

-- Same sampling as the finalized path (persist::missing), so a draft vector of
-- the final text is bit-for-bit the input a finalized embedding would use.
CREATE FUNCTION atlas_embedding_body(content text) RETURNS text LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE WHEN char_length(content) <= 20000 THEN content ELSE
        left(content, 8000) || chr(10) || chr(10)
        || substring(content from char_length(content) / 2 - 3000 for 6000)
        || chr(10) || chr(10) || right(content, 6000)
    END
$$;

-- Hash of the exact (title, body) pair sent to the model, plus a recipe tag.
-- Changing how inputs are built must change the tag.
CREATE FUNCTION atlas_embedding_input_hash(title text, body text) RETURNS text
    LANGUAGE sql IMMUTABLE AS $$
    SELECT encode(sha256(
        convert_to('atlas-embedding-input/v1', 'UTF8') || '\x00'::bytea
        || convert_to(title, 'UTF8') || '\x00'::bytea || convert_to(body, 'UTF8')
    ), 'hex')
$$;

-- Canonical model input of an eligible draft; no row when it is not eligible.
CREATE FUNCTION atlas_draft_embedding_input(target uuid)
RETURNS TABLE(user_id uuid, revision bigint, title text, body text, input_hash text)
LANGUAGE sql STABLE AS $$
    SELECT i.user_id, i.revision, i.title, i.body, atlas_embedding_input_hash(i.title, i.body)
    FROM (
        SELECT t.user_id, t.version_integer::bigint AS revision,
            left(coalesce(t.title, ''), 512) AS title, atlas_embedding_body(t.content) AS body
        FROM traces t
        WHERE t.id = target AND t.status = 'DRAFT' AND t.trace_type = 'USER_TRACE'
            AND NOT t.is_encrypted AND t.encryption_metadata IS NULL AND NOT t.is_blank
            AND char_length(btrim(t.content, E' \t\r\n')) >= atlas_draft_embedding_min_chars()
            AND NOT EXISTS (SELECT 1 FROM journals j WHERE j.id = t.journal_id AND j.is_encrypted)
            AND atlas_ai_user_eligible(t.user_id)
    ) i
$$;

-- Canonical model input of the last published thread summary. Only the summary
-- itself is embedded, never the member trace bodies.
CREATE FUNCTION atlas_thread_embedding_input(target uuid)
RETURNS TABLE(user_id uuid, revision bigint, title text, body text, input_hash text)
LANGUAGE sql STABLE AS $$
    SELECT i.user_id, i.revision, i.title, i.body, atlas_embedding_input_hash(i.title, i.body)
    FROM (
        SELECT w.user_id, w.compiled_revision AS revision, left(w.title, 512) AS title,
            CASE WHEN NULLIF(btrim(w.ongoing_question), '') IS NULL THEN w.journey_summary
                 ELSE btrim(w.ongoing_question) || chr(10) || chr(10) || w.journey_summary
            END AS body
        FROM writing_threads w
        WHERE w.id = target AND w.compiled_revision IS NOT NULL
            AND NULLIF(btrim(w.title), '') IS NOT NULL
            AND NULLIF(btrim(w.journey_summary), '') IS NOT NULL
            AND atlas_ai_user_eligible(w.user_id)
            AND NOT EXISTS (
                SELECT 1 FROM writing_thread_traces m JOIN traces t ON t.id = m.trace_id
                WHERE m.thread_id = w.id AND (
                    t.is_encrypted OR t.encryption_metadata IS NOT NULL OR t.user_id <> w.user_id
                    OR EXISTS (SELECT 1 FROM journals j WHERE j.id = t.journal_id AND j.is_encrypted)
                )
            )
    ) i
$$;

CREATE TABLE atlas_embedding_sources (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    draft_trace_id uuid REFERENCES traces(id) ON DELETE CASCADE,
    writing_thread_id uuid REFERENCES writing_threads(id) ON DELETE CASCADE,
    -- Desired input; due_at NULL means nothing is pending.
    requested_revision bigint NOT NULL,
    requested_hash text NOT NULL,
    due_at timestamptz,
    -- Cooldown anchor and restart-safe claim (new token per attempt).
    last_started_at timestamptz,
    claim_id uuid,
    lease_until timestamptz,
    -- Latest saved result and the exact input it represents.
    embedded_revision bigint,
    embedded_hash text,
    model_revision text,
    embedding real[] CHECK (
        embedding IS NULL OR (array_ndims(embedding) = 1 AND cardinality(embedding) = 1024
            AND array_position(embedding, NULL) IS NULL)
    ),
    embedded_at timestamptz,
    attempt_count integer NOT NULL DEFAULT 0,
    retry_after timestamptz,
    CHECK ((draft_trace_id IS NULL) <> (writing_thread_id IS NULL)),
    CHECK ((claim_id IS NULL) = (lease_until IS NULL)),
    CHECK ((embedding IS NULL) = (embedded_hash IS NULL)
        AND (embedding IS NULL) = (model_revision IS NULL))
);
CREATE UNIQUE INDEX atlas_embedding_sources_draft_idx
    ON atlas_embedding_sources(draft_trace_id) WHERE draft_trace_id IS NOT NULL;
CREATE UNIQUE INDEX atlas_embedding_sources_thread_idx
    ON atlas_embedding_sources(writing_thread_id) WHERE writing_thread_id IS NOT NULL;
CREATE INDEX atlas_embedding_sources_user_idx ON atlas_embedding_sources(user_id);
CREATE INDEX atlas_embedding_sources_due_idx
    ON atlas_embedding_sources(due_at) WHERE due_at IS NOT NULL AND claim_id IS NULL;
CREATE INDEX atlas_embedding_sources_lease_idx
    ON atlas_embedding_sources(lease_until) WHERE claim_id IS NOT NULL;
CREATE INDEX atlas_embedding_sources_model_idx
    ON atlas_embedding_sources(model_revision) WHERE embedding IS NOT NULL;

-- Rotation for the persistent worker's finalized gap scan, separate from the
-- grouping rotation (last_processed_at).
ALTER TABLE writing_atlases ADD COLUMN last_embedding_scan_at timestamptz,
    ADD COLUMN embedding_retry_after timestamptz;

-- Drafts: leading update, then at most one pass per cooldown. A later save only
-- replaces the pending input; it never pushes due_at back (no debounce).
CREATE FUNCTION atlas_embedding_track_draft() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE input record;
BEGIN
    IF TG_OP = 'UPDATE' AND OLD.user_id IS DISTINCT FROM NEW.user_id THEN
        -- A transferred source starts over under its new owner.
        DELETE FROM atlas_embedding_sources WHERE draft_trace_id = NEW.id;
    END IF;
    IF TG_OP = 'UPDATE' AND (NEW.is_encrypted OR NEW.encryption_metadata IS NOT NULL)
        AND NOT (OLD.is_encrypted OR OLD.encryption_metadata IS NOT NULL) THEN
        DELETE FROM atlas_embedding_sources s USING writing_thread_traces m
        WHERE m.trace_id = NEW.id AND s.writing_thread_id = m.thread_id;
    END IF;
    SELECT * INTO input FROM atlas_draft_embedding_input(NEW.id);
    IF NOT FOUND THEN
        DELETE FROM atlas_embedding_sources WHERE draft_trace_id = NEW.id;
        RETURN NULL;
    END IF;
    INSERT INTO atlas_embedding_sources AS s
        (user_id, draft_trace_id, requested_revision, requested_hash, due_at)
    VALUES (input.user_id, NEW.id, input.revision, input.input_hash, now())
    ON CONFLICT (draft_trace_id) WHERE draft_trace_id IS NOT NULL DO UPDATE SET
        requested_revision = EXCLUDED.requested_revision,
        requested_hash = EXCLUDED.requested_hash,
        due_at = CASE
            WHEN s.requested_hash = EXCLUDED.requested_hash THEN s.due_at
            WHEN s.embedded_hash = EXCLUDED.requested_hash THEN NULL
            WHEN s.due_at IS NOT NULL THEN s.due_at
            ELSE greatest(now(), coalesce(s.last_started_at + atlas_draft_embedding_cooldown(), now()))
        END,
        embedded_revision = CASE WHEN s.embedded_hash = EXCLUDED.requested_hash
            THEN EXCLUDED.requested_revision ELSE s.embedded_revision END,
        attempt_count = CASE WHEN s.requested_hash = EXCLUDED.requested_hash
            THEN s.attempt_count ELSE 0 END,
        retry_after = CASE WHEN s.requested_hash = EXCLUDED.requested_hash
            THEN s.retry_after ELSE NULL END;
    RETURN NULL;
END $$;
CREATE TRIGGER atlas_embedding_track_draft
    AFTER INSERT OR UPDATE OF user_id, title, content, status, trace_type, is_encrypted,
        encryption_metadata, is_blank, journal_id ON traces
    FOR EACH ROW EXECUTE FUNCTION atlas_embedding_track_draft();

-- Threads: an accepted summary (finish sets compiled_revision) queues at once.
-- The membership triggers wipe the summary on any member change; that removes
-- the vector until a new summary is accepted. No LLM call is triggered here.
CREATE FUNCTION atlas_embedding_track_thread() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE input record;
BEGIN
    SELECT * INTO input FROM atlas_thread_embedding_input(NEW.id);
    IF NOT FOUND THEN
        DELETE FROM atlas_embedding_sources WHERE writing_thread_id = NEW.id;
        RETURN NULL;
    END IF;
    INSERT INTO atlas_embedding_sources AS s
        (user_id, writing_thread_id, requested_revision, requested_hash, due_at)
    VALUES (input.user_id, NEW.id, input.revision, input.input_hash, now())
    ON CONFLICT (writing_thread_id) WHERE writing_thread_id IS NOT NULL DO UPDATE SET
        requested_revision = EXCLUDED.requested_revision,
        requested_hash = EXCLUDED.requested_hash,
        due_at = CASE
            WHEN s.requested_hash = EXCLUDED.requested_hash THEN s.due_at
            WHEN s.embedded_hash = EXCLUDED.requested_hash THEN NULL
            ELSE now()
        END,
        embedded_revision = CASE WHEN s.embedded_hash = EXCLUDED.requested_hash
            THEN EXCLUDED.requested_revision ELSE s.embedded_revision END,
        attempt_count = CASE WHEN s.requested_hash = EXCLUDED.requested_hash
            THEN s.attempt_count ELSE 0 END,
        retry_after = CASE WHEN s.requested_hash = EXCLUDED.requested_hash
            THEN s.retry_after ELSE NULL END;
    RETURN NULL;
END $$;
CREATE TRIGGER atlas_embedding_track_thread
    AFTER UPDATE OF user_id, compiled_revision, title, ongoing_question, journey_summary ON writing_threads
    FOR EACH ROW EXECUTE FUNCTION atlas_embedding_track_thread();

-- Journal encryption does not touch trace rows; forget derived vectors here.
CREATE FUNCTION atlas_embedding_forget_encrypted_journal() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM atlas_embedding_sources s USING traces t
    WHERE t.journal_id = NEW.id AND s.draft_trace_id = t.id;
    DELETE FROM atlas_embedding_sources s USING writing_thread_traces m, traces t
    WHERE t.journal_id = NEW.id AND m.trace_id = t.id AND s.writing_thread_id = m.thread_id;
    RETURN NULL;
END $$;
CREATE TRIGGER atlas_embedding_forget_encrypted_journal AFTER UPDATE OF is_encrypted ON journals
    FOR EACH ROW WHEN (NEW.is_encrypted AND NOT OLD.is_encrypted)
    EXECUTE FUNCTION atlas_embedding_forget_encrypted_journal();

-- AI revocation removes both new kinds of rows too (they need no Atlas row).
CREATE OR REPLACE FUNCTION writing_atlas_revoke_consent() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM writing_atlases WHERE user_id = NEW.id;
    DELETE FROM atlas_embedding_sources WHERE user_id = NEW.id;
    RETURN NULL;
END $$;

-- Queue the current state once; drafts and summaries already published count.
INSERT INTO atlas_embedding_sources (user_id, draft_trace_id, requested_revision, requested_hash, due_at)
SELECT i.user_id, t.id, i.revision, i.input_hash, now()
FROM traces t CROSS JOIN LATERAL atlas_draft_embedding_input(t.id) i
WHERE t.status = 'DRAFT';
INSERT INTO atlas_embedding_sources (user_id, writing_thread_id, requested_revision, requested_hash, due_at)
SELECT i.user_id, w.id, i.revision, i.input_hash, now()
FROM writing_threads w CROSS JOIN LATERAL atlas_thread_embedding_input(w.id) i
WHERE w.compiled_revision IS NOT NULL;
