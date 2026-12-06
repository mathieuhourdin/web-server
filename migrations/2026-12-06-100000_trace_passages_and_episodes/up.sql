-- Text index: every chunk ("passage") of a finalized trace's text as the
-- embedding worker embeds it, for episodes, search and highlights. The trace
-- vector in trace_embeddings keeps its recipe (token-weighted mean of at most
-- 8 of these chunks), so existing Atlas results stay valid; traces embedded
-- before this migration get their passages from a low-priority backfill.
--
-- A passage lives exactly as long as its trace vector: every rule that
-- removes a vector (deletion, ineligibility, encryption, admin disable) removes
-- its passages, and a re-embedded vector (new model) drops them until the
-- same transaction saves the new ones.
CREATE TABLE trace_passages (
    trace_id uuid NOT NULL REFERENCES trace_embeddings(trace_id) ON DELETE CASCADE,
    ordinal smallint NOT NULL CHECK (ordinal >= 0),
    user_id uuid NOT NULL,
    -- Characters of traces.content (end exclusive) at the vector's source_version.
    char_start integer NOT NULL CHECK (char_start >= 0),
    char_end integer NOT NULL CHECK (char_end >= char_start),
    token_count integer NOT NULL CHECK (token_count > 0),
    embedding real[] NOT NULL CHECK (
        array_ndims(embedding) = 1 AND cardinality(embedding) = 1024
        AND array_position(embedding, NULL) IS NULL
    ),
    PRIMARY KEY (trace_id, ordinal)
);
CREATE INDEX trace_passages_user_idx ON trace_passages(user_id);

CREATE FUNCTION trace_passages_forget_replaced() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM trace_passages WHERE trace_id = NEW.trace_id;
    RETURN NULL;
END $$;
CREATE TRIGGER trace_passages_forget_replaced
    AFTER UPDATE OF embedding, model_revision, source_version ON trace_embeddings
    FOR EACH ROW EXECUTE FUNCTION trace_passages_forget_replaced();

-- Episodes: passages close in meaning and in time (doc/writing_atlas.md).
-- Stored per episode, outside the Atlas snapshot, so that settled ("sealed")
-- episodes keep their identity and descriptions while recent ones are recomputed.
CREATE TABLE atlas_episode_state (
    user_id uuid PRIMARY KEY REFERENCES writing_atlases(user_id) ON DELETE CASCADE,
    -- Bumped whenever the user's passages change; episodes are computed from one revision.
    revision bigint NOT NULL DEFAULT 0,
    computed_revision bigint,
    params_version text,
    time_scale_days integer,
    status text NOT NULL DEFAULT 'PENDING' CHECK (status IN ('PENDING', 'READY', 'TOO_FEW_TRACES')),
    -- Passages written before this day are settled: their episodes are sealed and
    -- they are not clustered again unless the past changes (fingerprint).
    sealed_before date,
    sealed_fingerprint text,
    computed_at timestamptz
);

CREATE TABLE atlas_episodes (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES writing_atlases(user_id) ON DELETE CASCADE,
    params_version text NOT NULL,
    started_on date NOT NULL,
    ended_on date NOT NULL CHECK (ended_on >= started_on),
    sealed boolean NOT NULL,
    -- Distinct member traces, for the removal trigger below.
    trace_ids uuid[] NOT NULL CHECK (cardinality(trace_ids) >= 1),
    -- [{"trace_id","ordinal","day","centrality"}] in date order.
    members jsonb NOT NULL,
    -- [{"trace_id","ordinal"}]: the most central passages of distinct traces (at most 4).
    representatives jsonb NOT NULL,
    terms text[] NOT NULL DEFAULT '{}',
    fallback_title text,
    title text,
    summary text,
    description_retry_after timestamptz,
    centroid real[] NOT NULL CHECK (
        array_ndims(centroid) = 1 AND cardinality(centroid) = 1024
        AND array_position(centroid, NULL) IS NULL
    ),
    display_rank integer NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX atlas_episodes_user_idx ON atlas_episodes(user_id, display_rank);
CREATE INDEX atlas_episodes_trace_ids_idx ON atlas_episodes USING gin (trace_ids);

-- New passages make the user's episodes due.
CREATE FUNCTION atlas_episodes_passages_added() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO atlas_episode_state (user_id, revision)
    SELECT DISTINCT p.user_id, 1 FROM added_passages p
    WHERE EXISTS (SELECT 1 FROM writing_atlases a WHERE a.user_id = p.user_id)
    ON CONFLICT (user_id) DO UPDATE SET revision = atlas_episode_state.revision + 1;
    RETURN NULL;
END $$;
CREATE TRIGGER atlas_episodes_passages_added AFTER INSERT ON trace_passages
    REFERENCING NEW TABLE AS added_passages
    FOR EACH STATEMENT EXECUTE FUNCTION atlas_episodes_passages_added();

-- A removed passage hides every episode built on its trace at once (titles and
-- summaries were derived from it), and the next run recomputes from scratch.
CREATE FUNCTION atlas_episodes_passages_removed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM atlas_episodes e
    WHERE e.user_id IN (SELECT DISTINCT user_id FROM removed_passages)
      AND e.trace_ids && ARRAY(SELECT DISTINCT trace_id FROM removed_passages);
    UPDATE atlas_episode_state
    SET revision = revision + 1, sealed_before = NULL, sealed_fingerprint = NULL
    WHERE user_id IN (SELECT DISTINCT user_id FROM removed_passages);
    RETURN NULL;
END $$;
CREATE TRIGGER atlas_episodes_passages_removed AFTER DELETE ON trace_passages
    REFERENCING OLD TABLE AS removed_passages
    FOR EACH STATEMENT EXECUTE FUNCTION atlas_episodes_passages_removed();

-- Generated titles and summaries need AI agreement; local ones stay.
CREATE FUNCTION atlas_episodes_forget_descriptions() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE atlas_episodes SET title = NULL, summary = NULL, description_retry_after = NULL
    WHERE user_id = NEW.id;
    RETURN NULL;
END $$;
CREATE TRIGGER atlas_episodes_forget_descriptions
    AFTER UPDATE OF ai_features_enabled ON users
    FOR EACH ROW WHEN (OLD.ai_features_enabled AND NOT NEW.ai_features_enabled)
    EXECUTE FUNCTION atlas_episodes_forget_descriptions();
