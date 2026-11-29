-- Disposable database only; run before the audience migration.
INSERT INTO users(id,email,first_name,last_name,handle,password,updated_at) VALUES
('a0000000-0000-0000-0000-000000000001','audience-owner@test.invalid','Owner','Test','@audience-owner','unused',NOW()),
('a0000000-0000-0000-0000-000000000002','audience-reader@test.invalid','Reader','Test','@audience-reader','unused',NOW()),
('a0000000-0000-0000-0000-000000000003','audience-other@test.invalid','Other','Test','@audience-other','unused',NOW());
INSERT INTO journals(id,user_id,title,subtitle,content,journal_type,status) VALUES
('b0000000-0000-0000-0000-000000000001','a0000000-0000-0000-0000-000000000001','Personal','','','USER_JOURNAL','ACTIVE');
INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,interaction_date,trace_type,status,start_writing_at,finalized_at) VALUES
('c0000000-0000-0000-0000-000000000001','a0000000-0000-0000-0000-000000000001','b0000000-0000-0000-0000-000000000001','Test','','Content',NOW(),'USER_TRACE','FINALIZED',NOW(),NOW());
INSERT INTO posts(id,user_id,source_trace_id,title,subtitle,content,interaction_type,post_type,status,publishing_date) VALUES
('d0000000-0000-0000-0000-000000000001','a0000000-0000-0000-0000-000000000001','c0000000-0000-0000-0000-000000000001','','','','OUTPUT','IDEA','PUBLISHED',NOW());
INSERT INTO journal_sharing_policies(id,journal_id,owner_user_id,grantee_user_id,status,default_future_access_enabled,history_review_state,history_decision,history_reviewed_at) VALUES
('e0000000-0000-0000-0000-000000000001','b0000000-0000-0000-0000-000000000001','a0000000-0000-0000-0000-000000000001','a0000000-0000-0000-0000-000000000002','ACTIVE',FALSE,'REVIEWED','ALL_NORMAL',NOW()),
('e0000000-0000-0000-0000-000000000002','b0000000-0000-0000-0000-000000000001','a0000000-0000-0000-0000-000000000001','a0000000-0000-0000-0000-000000000003','ACTIVE',TRUE,'UNREVIEWED',NULL,NULL);
INSERT INTO post_grants(id,post_id,owner_user_id,grantee_user_id,access_level,status) VALUES
('f0000000-0000-0000-0000-000000000001','d0000000-0000-0000-0000-000000000001','a0000000-0000-0000-0000-000000000001','a0000000-0000-0000-0000-000000000002','READ','ACTIVE'),
('f0000000-0000-0000-0000-000000000002','d0000000-0000-0000-0000-000000000001','a0000000-0000-0000-0000-000000000001','a0000000-0000-0000-0000-000000000003','READ','REVOKED');
-- Deliberately leave an inherited post without copied grants to ensure migration
-- does not "repair" access as a side effect of origin attribution.
INSERT INTO traces(id,user_id,parent_trace_id,complement_audience_mode,title,subtitle,content,interaction_date,trace_type,status,start_writing_at,finalized_at) VALUES
('c0000000-0000-0000-0000-000000000002','a0000000-0000-0000-0000-000000000001','c0000000-0000-0000-0000-000000000001','PARENT','PS','','PS',NOW(),'TRACE_COMPLEMENT','FINALIZED',NOW(),NOW());
INSERT INTO posts(id,user_id,source_trace_id,title,subtitle,content,interaction_type,post_type,status) VALUES
('d0000000-0000-0000-0000-000000000002','a0000000-0000-0000-0000-000000000001','c0000000-0000-0000-0000-000000000002','','','','OUTPUT','IDEA','PUBLISHED');
DELETE FROM post_grants WHERE post_id='d0000000-0000-0000-0000-000000000002';
CREATE TABLE audience_migration_expected_grants AS SELECT id,post_id,owner_user_id,grantee_user_id,grantee_scope,access_level,status,source_grant_id FROM post_grants;
CREATE TABLE audience_migration_expected_email_count AS SELECT COUNT(*)::bigint AS count FROM outbound_emails;
