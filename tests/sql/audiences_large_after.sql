DO $$ BEGIN
    ASSERT current_database()='hupo_audience_scenario_20261010';
    ASSERT (SELECT count(*)=5 FROM audiences WHERE source_journal_id::text LIKE 'c7200000-%');
    ASSERT (SELECT count(*)=16 FROM audience_members WHERE legacy_policy_id::text LIKE 'c7500000-%');
    ASSERT (SELECT count(*)=6 FROM audience_members WHERE legacy_policy_id::text LIKE 'c7500000-%'
      AND (status='SUGGESTED' OR (status='ACTIVE' AND history_review_state IN ('NOT_STARTED','UNREVIEWED')))),
      'Unfinished active history reviews were lost';
    ASSERT NOT EXISTS (
      SELECT 1 FROM audience_members m JOIN journal_sharing_policies s ON s.id=m.legacy_policy_id
      WHERE s.id::text LIKE 'c7500000-%' AND (m.status,m.future_access_enabled,m.history_review_state,m.history_decision,m.history_reviewed_at)
        IS DISTINCT FROM (s.status,s.default_future_access_enabled,s.history_review_state,s.history_decision,s.history_reviewed_at)
    ), 'Migration changed member settings';
    ASSERT NOT EXISTS (
      (SELECT id,post_id,owner_user_id,grantee_user_id,grantee_scope,access_level,status,source_grant_id FROM post_grants EXCEPT SELECT * FROM scenario_expected_grants)
      UNION ALL
      (SELECT * FROM scenario_expected_grants EXCEPT SELECT id,post_id,owner_user_id,grantee_user_id,grantee_scope,access_level,status,source_grant_id FROM post_grants)
    ), 'Migration changed grant rows or status';
    ASSERT NOT EXISTS (
      SELECT 1 FROM scenario_expected_access e WHERE e.readable IS DISTINCT FROM trace_publication_readable(e.post_id,e.reader_id)
    ), 'Migration changed effective read access';
    ASSERT NOT EXISTS (
      SELECT 1 FROM post_grants child JOIN post_grants parent ON parent.id=child.source_grant_id
      WHERE child.post_id='c7400000-0000-0000-0000-000000000199'
        AND (child.status,child.audience_id) IS DISTINCT FROM (parent.status,parent.audience_id)
    ), 'Complement inheritance changed';
    ASSERT NOT EXISTS (
      SELECT 1 FROM post_grants WHERE post_id::text LIKE 'c7400000-%'
      AND grantee_user_id='c7100000-0000-0000-0000-000000000008' AND audience_id IS NOT NULL
    ), 'Manual grants were incorrectly adopted';
    ASSERT (SELECT count(*)=5 FROM journal_default_audiences d JOIN journals j ON j.id=d.journal_id WHERE j.id::text LIKE 'c7200000-%');
    ASSERT (SELECT count(*)=15 FROM post_audiences d JOIN posts p ON p.id=d.post_id WHERE p.id::text LIKE 'c7400000-%');
    ASSERT (SELECT count=(SELECT count(*) FROM outbound_emails) FROM scenario_expected_email_count);
    RAISE NOTICE 'PASS: five migrated audiences, sixteen policies, unchanged grants/access, manual grants and complements preserved';
END $$;
