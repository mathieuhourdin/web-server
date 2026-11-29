-- Run in hupo_audience_scenario_20261010 BEFORE the audience migration only.
BEGIN;
DO $$ BEGIN
    ASSERT current_database()='hupo_audience_scenario_20261010', 'Disposable scenario DB only';
    ASSERT to_regclass('public.audiences') IS NULL, 'Must use the old sharing model';
END $$;
INSERT INTO users(id,email,first_name,last_name,handle,password,updated_at)
SELECT ('c7100000-0000-0000-0000-'||lpad(n::text,12,'0'))::uuid,
    lower(name)||'.migration@test.invalid',name,'Migration Test','@migration_'||lower(name),
    'disabled-local-fixture',NOW()
FROM (VALUES (1,'Alice'),(2,'Bob'),(3,'Clara'),(4,'David'),(5,'Eve'),(6,'Felix'),(7,'Gina'),(8,'Iris')) r(n,name);
INSERT INTO relationships(requester_user_id,target_user_id,relationship_type,status,accepted_at)
SELECT id,'f53c65c8-8724-486d-aafe-75e6acb06e57','FOLLOW','ACCEPTED',NOW()
FROM users WHERE id::text LIKE 'c7100000-%';
INSERT INTO journals(id,user_id,title,subtitle,content,journal_type,status)
SELECT ('c7200000-0000-0000-0000-'||lpad(n::text,12,'0'))::uuid,
    'f53c65c8-8724-486d-aafe-75e6acb06e57','[Migration] '||title,'','Ancien modèle, puis migration réelle.','USER_JOURNAL','ACTIVE'
FROM (VALUES (1,'Amis'),(2,'Famille'),(3,'Projet'),(4,'Privé'),(5,'Sans politique'),(6,'Inactifs')) r(n,title);

INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,interaction_date,
    trace_type,status,start_writing_at,is_blank)
SELECT ('c7300000-0000-0000-0000-'||lpad((j*100)::text,12,'0'))::uuid,
    'f53c65c8-8724-486d-aafe-75e6acb06e57',('c7200000-0000-0000-0000-'||lpad(j::text,12,'0'))::uuid,
    '','','',NOW(),'USER_TRACE','DRAFT',NOW(),TRUE
FROM generate_series(1,6) j;
UPDATE journals j SET current_draft_id=t.id FROM traces t
WHERE j.id=t.journal_id AND j.id::text LIKE 'c7200000-%' AND t.status='DRAFT';

INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,interaction_date,
    trace_type,status,start_writing_at,finalized_at,sharing_sensitivity)
SELECT ('c7300000-0000-0000-0000-'||lpad((j*100+n)::text,12,'0'))::uuid,
    'f53c65c8-8724-486d-aafe-75e6acb06e57',('c7200000-0000-0000-0000-'||lpad(j::text,12,'0'))::uuid,
    CASE n WHEN 1 THEN 'Promenade et idées' WHEN 2 THEN 'Projet à explorer' ELSE 'Réflexion sensible' END,
    '',CASE n WHEN 1 THEN 'Contenu normal : souvenirs d’une promenade et idées pour la semaine.'
    WHEN 2 THEN 'Contenu normal : une idée de projet. Les accès individuels doivent être conservés.'
    ELSE 'Contenu sensible fictif. Une politique ne doit pas créer de nouveau partage pendant la migration.' END,
    NOW()-INTERVAL '7 days','USER_TRACE',CASE WHEN j=6 AND n=3 THEN 'ARCHIVED' ELSE 'FINALIZED' END,
    NOW()-INTERVAL '7 days',NOW()-INTERVAL '7 days',CASE WHEN n=3 THEN 'SENSITIVE' ELSE 'NORMAL' END
FROM generate_series(1,6) j CROSS JOIN generate_series(1,3) n;
INSERT INTO posts(id,user_id,source_trace_id,title,subtitle,content,interaction_type,
    post_type,status,audience_role,publishing_date)
SELECT ('c7400000-0000-0000-0000-'||lpad((j*100+n)::text,12,'0'))::uuid,
    'f53c65c8-8724-486d-aafe-75e6acb06e57',('c7300000-0000-0000-0000-'||lpad((j*100+n)::text,12,'0'))::uuid,
    '','','','OUTPUT','IDEA',CASE WHEN j=6 AND n=3 THEN 'ARCHIVED' WHEN j=3 AND n=2 THEN 'DRAFT' ELSE 'PUBLISHED' END,
    CASE WHEN j=4 THEN 'RESTRICTED' ELSE 'DEFAULT' END,
    CASE WHEN j=3 AND n=2 THEN NULL ELSE NOW()-INTERVAL '7 days' END
FROM generate_series(1,6) j CROSS JOIN generate_series(1,3) n;

INSERT INTO journal_sharing_policies(id,journal_id,owner_user_id,grantee_user_id,status,
    default_future_access_enabled,history_review_state,history_decision,history_reviewed_at,creation_origin)
SELECT ('c7500000-0000-0000-0000-'||lpad((j*100+u)::text,12,'0'))::uuid,
    ('c7200000-0000-0000-0000-'||lpad(j::text,12,'0'))::uuid,
    'f53c65c8-8724-486d-aafe-75e6acb06e57',('c7100000-0000-0000-0000-'||lpad(u::text,12,'0'))::uuid,
    status,future,state,decision,CASE WHEN state='REVIEWED' THEN NOW()-INTERVAL '3 days' END,origin
FROM (VALUES
    (1,1,'ACTIVE',TRUE,'REVIEWED','ALL_NORMAL','MANUAL'),
    (1,2,'ACTIVE',TRUE,'UNREVIEWED',NULL,'MANUAL'),
    (1,3,'ACTIVE',FALSE,'REVIEWED','USER_SELECTED','MANUAL'),
    (1,4,'DISABLED',FALSE,'REVIEWED','NONE','MANUAL'),
    (1,5,'SUGGESTED',TRUE,'UNREVIEWED',NULL,'NEW_FOLLOWER'),
    (1,6,'REVOKED',FALSE,'REVIEWED','NONE','MANUAL'),
    (1,7,'DISMISSED',FALSE,'NOT_STARTED',NULL,'JOURNAL_SHARING_MODE'),
    (2,1,'ACTIVE',FALSE,'REVIEWED','ALL_INCLUDING_SENSITIVE','MANUAL'),
    (2,2,'ACTIVE',TRUE,'REVIEWED','NONE','MANUAL'),
    (2,3,'ACTIVE',TRUE,'UNREVIEWED',NULL,'MANUAL'),
    (3,1,'ACTIVE',TRUE,'UNREVIEWED',NULL,'NEW_FOLLOWER'),
    (3,5,'SUGGESTED',TRUE,'UNREVIEWED',NULL,'JOURNAL_SHARING_MODE'),
    (4,3,'ACTIVE',FALSE,'REVIEWED','USER_SELECTED','MANUAL'),
    (4,6,'ACTIVE',FALSE,'NOT_STARTED',NULL,'MANUAL'),
    (6,4,'DISABLED',FALSE,'NOT_STARTED',NULL,'MANUAL'),
    (6,6,'REVOKED',FALSE,'REVIEWED','NONE','MANUAL')
) r(j,u,status,future,state,decision,origin);

INSERT INTO post_grants(id,post_id,owner_user_id,grantee_user_id,access_level,status)
SELECT ('c7600000-0000-0000-0000-'||lpad((j*10000+n*100+u)::text,12,'0'))::uuid,
    ('c7400000-0000-0000-0000-'||lpad((j*100+n)::text,12,'0'))::uuid,
    'f53c65c8-8724-486d-aafe-75e6acb06e57',('c7100000-0000-0000-0000-'||lpad(u::text,12,'0'))::uuid,'READ',status
FROM (VALUES
    (1,1,1,'ACTIVE'),(1,2,1,'ACTIVE'),(1,3,1,'REVOKED'),(1,1,3,'ACTIVE'),
    (1,1,2,'ACTIVE'),(1,1,4,'REVOKED'),(1,2,8,'ACTIVE'),
    (2,1,1,'ACTIVE'),(2,2,1,'ACTIVE'),(2,3,1,'ACTIVE'),(2,2,2,'REVOKED'),(2,3,8,'ACTIVE'),
    (3,1,1,'ACTIVE'),(3,3,8,'REVOKED'),(4,2,3,'ACTIVE'),(4,3,3,'ACTIVE'),
    (5,1,8,'ACTIVE'),(5,2,8,'REVOKED'),(6,1,4,'REVOKED'),(6,2,6,'REVOKED'),(6,3,8,'ACTIVE')
) r(j,n,u,status);

-- A complement with copied parent grants; migration must preserve inheritance.
INSERT INTO traces(id,user_id,parent_trace_id,complement_audience_mode,title,subtitle,content,
    interaction_date,trace_type,status,start_writing_at,finalized_at)
VALUES('c7300000-0000-0000-0000-000000000199','f53c65c8-8724-486d-aafe-75e6acb06e57',
    'c7300000-0000-0000-0000-000000000101','PARENT','Post-scriptum','','Complément fictif avec les accès du parent.',
    NOW()-INTERVAL '6 days','TRACE_COMPLEMENT','FINALIZED',NOW()-INTERVAL '6 days',NOW()-INTERVAL '6 days');
INSERT INTO posts(id,user_id,source_trace_id,title,subtitle,content,interaction_type,post_type,status,publishing_date)
VALUES('c7400000-0000-0000-0000-000000000199','f53c65c8-8724-486d-aafe-75e6acb06e57',
    'c7300000-0000-0000-0000-000000000199','','','','OUTPUT','IDEA','PUBLISHED',NOW()-INTERVAL '6 days');

CREATE TABLE scenario_expected_grants AS
SELECT id,post_id,owner_user_id,grantee_user_id,grantee_scope,access_level,status,source_grant_id FROM post_grants;
CREATE TABLE scenario_expected_access AS
SELECT p.id AS post_id,u.id AS reader_id,trace_publication_readable(p.id,u.id) AS readable
FROM posts p CROSS JOIN users u WHERE p.id::text LIKE 'c7400000-%' AND u.id::text LIKE 'c7100000-%';
CREATE TABLE scenario_expected_email_count AS SELECT count(*) AS count FROM outbound_emails;
COMMIT;
