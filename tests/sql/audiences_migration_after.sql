DO $$
DECLARE aid UUID;
BEGIN
    SELECT id INTO aid FROM audiences WHERE source_journal_id='b0000000-0000-0000-0000-000000000001';
    ASSERT aid IS NOT NULL;
    ASSERT (SELECT COUNT(*)=1 FROM audiences WHERE source_journal_id='b0000000-0000-0000-0000-000000000001');
    ASSERT (SELECT COUNT(*)=2 FROM audience_members WHERE audience_id=aid);
    ASSERT (SELECT NOT future_access_enabled AND history_review_state='REVIEWED' AND history_decision='ALL_NORMAL'
        FROM audience_members WHERE legacy_policy_id='e0000000-0000-0000-0000-000000000001');
    ASSERT (SELECT future_access_enabled AND history_review_state='UNREVIEWED'
        FROM audience_members WHERE legacy_policy_id='e0000000-0000-0000-0000-000000000002');
    ASSERT NOT EXISTS (
        (SELECT id,post_id,owner_user_id,grantee_user_id,grantee_scope,access_level,status,source_grant_id FROM post_grants
            EXCEPT SELECT * FROM audience_migration_expected_grants)
        UNION ALL
        (SELECT * FROM audience_migration_expected_grants EXCEPT
            SELECT id,post_id,owner_user_id,grantee_user_id,grantee_scope,access_level,status,source_grant_id FROM post_grants)
    ), 'Migration changed effective grants';
    ASSERT (SELECT audience_id=aid FROM post_grants WHERE id='f0000000-0000-0000-0000-000000000001');
    ASSERT (SELECT COUNT(*)=0 FROM post_grants WHERE post_id='d0000000-0000-0000-0000-000000000002');
    ASSERT (SELECT count=(SELECT COUNT(*) FROM outbound_emails) FROM audience_migration_expected_email_count);
    ASSERT (SELECT COUNT(*)=1 FROM journal_default_audiences WHERE audience_id=aid);
    -- Both old and new configuration paths mirror state without creating grants.
    UPDATE audience_members SET future_access_enabled=TRUE WHERE legacy_policy_id='e0000000-0000-0000-0000-000000000001';
    ASSERT (SELECT default_future_access_enabled FROM journal_sharing_policies WHERE id='e0000000-0000-0000-0000-000000000001');
    UPDATE journal_sharing_policies SET default_future_access_enabled=FALSE WHERE id='e0000000-0000-0000-0000-000000000001';
    ASSERT (SELECT NOT future_access_enabled FROM audience_members WHERE legacy_policy_id='e0000000-0000-0000-0000-000000000001');
    DELETE FROM journal_default_audiences WHERE audience_id=aid;
    UPDATE journal_sharing_policies SET default_future_access_enabled=TRUE WHERE id='e0000000-0000-0000-0000-000000000001';
    ASSERT NOT EXISTS (SELECT 1 FROM journal_default_audiences WHERE audience_id=aid), 'Legacy writes restored removed journal defaults';
    RAISE NOTICE 'Audience migration preserved all access, per-member flags, reviews and detached defaults';
END;
$$;
