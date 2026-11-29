-- Local development repair: preserve valid current drafts, reuse orphaned
-- drafts, and create blank drafts only for active user journals without one.
BEGIN;
WITH missing AS MATERIALIZED (
    SELECT j.id, j.user_id
    FROM journals j
    WHERE j.status='ACTIVE' AND j.journal_type='USER_JOURNAL'
      AND NOT EXISTS (
          SELECT 1 FROM traces t WHERE t.id=j.current_draft_id
            AND t.journal_id=j.id AND t.user_id=j.user_id
            AND t.status='DRAFT' AND t.trace_type='USER_TRACE'
      )
    FOR UPDATE OF j
), existing AS (
    SELECT t.journal_id, t.id
    FROM traces t JOIN missing j ON j.id=t.journal_id
    WHERE t.status='DRAFT' AND t.trace_type='USER_TRACE' AND t.user_id=j.user_id
), inserted AS (
    INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,
        interaction_date,trace_type,status,start_writing_at,is_blank)
    SELECT uuid_generate_v4(),j.user_id,j.id,'','','',NOW(),'USER_TRACE','DRAFT',NOW(),TRUE
    FROM missing j WHERE NOT EXISTS (SELECT 1 FROM existing e WHERE e.journal_id=j.id)
    RETURNING id,journal_id
), available AS (
    SELECT id,journal_id FROM existing UNION ALL SELECT id,journal_id FROM inserted
)
UPDATE journals j SET current_draft_id=d.id,updated_at=NOW()
FROM available d WHERE j.id=d.journal_id
RETURNING j.id,j.title,j.current_draft_id;
COMMIT;
