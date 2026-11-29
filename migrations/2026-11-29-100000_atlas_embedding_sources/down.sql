CREATE OR REPLACE FUNCTION writing_atlas_revoke_consent() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM writing_atlases WHERE user_id = NEW.id;
    RETURN NULL;
END $$;
DROP TRIGGER atlas_embedding_forget_encrypted_journal ON journals;
DROP FUNCTION atlas_embedding_forget_encrypted_journal();
DROP TRIGGER atlas_embedding_track_thread ON writing_threads;
DROP FUNCTION atlas_embedding_track_thread();
DROP TRIGGER atlas_embedding_track_draft ON traces;
DROP FUNCTION atlas_embedding_track_draft();
ALTER TABLE writing_atlases DROP COLUMN last_embedding_scan_at,
    DROP COLUMN embedding_retry_after;
DROP TABLE atlas_embedding_sources;
DROP FUNCTION atlas_thread_embedding_input(uuid);
DROP FUNCTION atlas_draft_embedding_input(uuid);
DROP FUNCTION atlas_embedding_input_hash(text, text);
DROP FUNCTION atlas_embedding_body(text);
DROP FUNCTION atlas_ai_user_eligible(uuid);
DROP FUNCTION atlas_draft_embedding_cooldown();
DROP FUNCTION atlas_draft_embedding_min_chars();
