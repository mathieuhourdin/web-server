DROP TRIGGER writing_atlas_initialize_eligible_account ON users;
DROP FUNCTION writing_atlas_initialize_eligible_account();

-- Preserve initialized Atlases and completed embeddings on rollback.
