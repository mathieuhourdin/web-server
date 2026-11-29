-- Generates a transaction importing ONLY migrated scenario rows into postgres.
-- Execute on the verified scenario clone with psql -At -v ON_ERROR_STOP=1.
SELECT $script$BEGIN;
DO $$ BEGIN
 ASSERT current_database()='postgres', 'Local app database only';
 ASSERT EXISTS (SELECT 1 FROM users WHERE id='f53c65c8-8724-486d-aafe-75e6acb06e57' AND handle='@mathieu_hourdin');
 ASSERT NOT EXISTS (SELECT 1 FROM users WHERE id::text LIKE 'c7100000-%'), 'Scenario already present';
END $$;
CREATE TEMP TABLE scenario_existing_grants AS SELECT * FROM post_grants;
-- The local migration was already applied before NOT_STARTED coverage existed.
ALTER TABLE audience_members DROP CONSTRAINT audience_members_history_review_state_check;
ALTER TABLE audience_members ADD CONSTRAINT audience_members_history_review_state_check
 CHECK (history_review_state IN ('NOT_STARTED','UNREVIEWED','REVIEWED'));
-- Hold normal DDL locks for this transaction; avoid rematerializing already
-- migrated grants or creating different audience IDs while importing the snapshot.
ALTER TABLE journal_sharing_policies DISABLE TRIGGER mirror_journal_policy_audience;
ALTER TABLE posts DISABLE TRIGGER materialize_post_audiences;
ALTER TABLE posts DISABLE TRIGGER copy_complement_grants;
ALTER TABLE post_grants DISABLE TRIGGER sync_complement_grants;$script$;

SELECT format('INSERT INTO users SELECT * FROM json_populate_record(NULL::users,%L::json);',row_to_json(t)::text)
FROM users t WHERE id::text LIKE 'c7100000-%' ORDER BY id;
SELECT format('INSERT INTO relationships SELECT * FROM json_populate_record(NULL::relationships,%L::json);',row_to_json(t)::text)
FROM relationships t WHERE requester_user_id::text LIKE 'c7100000-%' ORDER BY id;
SELECT format('INSERT INTO journals SELECT * FROM json_populate_record(NULL::journals,%L::json);',jsonb_set(to_jsonb(t),'{current_draft_id}','null'::jsonb)::text)
FROM journals t WHERE id::text LIKE 'c7200000-%' ORDER BY id;
SELECT format('INSERT INTO traces SELECT * FROM json_populate_record(NULL::traces,%L::json);',row_to_json(t)::text)
FROM traces t WHERE id::text LIKE 'c7300000-%' ORDER BY parent_trace_id NULLS FIRST,id;
SELECT format('INSERT INTO audiences SELECT * FROM json_populate_record(NULL::audiences,%L::json);',row_to_json(t)::text)
FROM audiences t WHERE source_journal_id::text LIKE 'c7200000-%' ORDER BY id;
SELECT format('INSERT INTO journal_sharing_policies SELECT * FROM json_populate_record(NULL::journal_sharing_policies,%L::json);',row_to_json(t)::text)
FROM journal_sharing_policies t WHERE id::text LIKE 'c7500000-%' ORDER BY id;
SELECT format('INSERT INTO audience_members SELECT * FROM json_populate_record(NULL::audience_members,%L::json);',row_to_json(t)::text)
FROM audience_members t WHERE legacy_policy_id::text LIKE 'c7500000-%' ORDER BY id;
SELECT format('INSERT INTO posts SELECT * FROM json_populate_record(NULL::posts,%L::json);',row_to_json(t)::text)
FROM posts t WHERE id::text LIKE 'c7400000-%' ORDER BY audience_source_post_id NULLS FIRST,id;
SELECT format('INSERT INTO post_audiences SELECT * FROM json_populate_record(NULL::post_audiences,%L::json);',row_to_json(t)::text)
FROM post_audiences t WHERE post_id::text LIKE 'c7400000-%' ORDER BY post_id,audience_id;
SELECT format('INSERT INTO journal_default_audiences SELECT * FROM json_populate_record(NULL::journal_default_audiences,%L::json);',row_to_json(t)::text)
FROM journal_default_audiences t WHERE journal_id::text LIKE 'c7200000-%' ORDER BY journal_id;
SELECT format('INSERT INTO post_grants SELECT * FROM json_populate_record(NULL::post_grants,%L::json);',row_to_json(t)::text)
FROM post_grants t WHERE post_id::text LIKE 'c7400000-%' ORDER BY source_grant_id NULLS FIRST,id;
SELECT format('UPDATE journals SET current_draft_id=%L::uuid WHERE id=%L::uuid;',current_draft_id,id)
FROM journals WHERE id::text LIKE 'c7200000-%' ORDER BY id;

SELECT $script$ALTER TABLE journal_sharing_policies ENABLE TRIGGER mirror_journal_policy_audience;
ALTER TABLE posts ENABLE TRIGGER materialize_post_audiences;
ALTER TABLE posts ENABLE TRIGGER copy_complement_grants;
ALTER TABLE post_grants ENABLE TRIGGER sync_complement_grants;
DO $$ BEGIN
 ASSERT NOT EXISTS (
  (SELECT * FROM scenario_existing_grants EXCEPT SELECT g.* FROM post_grants g JOIN scenario_existing_grants e ON e.id=g.id)
  UNION ALL
  (SELECT g.* FROM post_grants g JOIN scenario_existing_grants e ON e.id=g.id EXCEPT SELECT * FROM scenario_existing_grants)
 ), 'Import changed existing grants';
 ASSERT (SELECT count(*)=25 FROM post_grants WHERE post_id::text LIKE 'c7400000-%');
 ASSERT (SELECT count(*)=6 FROM journals j JOIN traces t ON t.id=j.current_draft_id
   WHERE j.id::text LIKE 'c7200000-%' AND t.status='DRAFT' AND t.journal_id=j.id);
END $$;$script$;

SELECT format('DO $check$ BEGIN ASSERT (SELECT (status,audience_id,source_grant_id) IS NOT DISTINCT FROM (%L,%L::uuid,%L::uuid) FROM post_grants WHERE id=%L::uuid); END $check$;',status,audience_id,source_grant_id,id)
FROM post_grants WHERE post_id::text LIKE 'c7400000-%' ORDER BY id;
SELECT format('DO $check$ BEGIN ASSERT trace_publication_readable(%L::uuid,%L::uuid)=%L::boolean; END $check$;',post_id,reader_id,readable)
FROM scenario_expected_access ORDER BY post_id,reader_id;
SELECT 'COMMIT;';
