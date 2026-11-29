-- Local development only. Requires all migrations through 20261009120000.
-- Adds isolated fixtures to Mathieu's account; never rewrites existing ACLs.
-- Run with psql -v ON_ERROR_STOP=1. Invalid emails/passwords prevent real sends/login.
BEGIN;
DO $$ BEGIN
    IF NOT EXISTS (SELECT 1 FROM __diesel_schema_migrations WHERE version='20261009120000') THEN
        RAISE EXCEPTION 'Apply the audience migration before running this seed';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM users WHERE id='f53c65c8-8724-486d-aafe-75e6acb06e57'
        AND handle='@mathieu_hourdin') THEN
        RAISE EXCEPTION 'This seed requires the expected local Mathieu account';
    END IF;
END $$;

INSERT INTO users(id,email,first_name,last_name,handle,password,updated_at)
VALUES
('aa090000-0000-0000-0000-000000000001','alice.audiences@test.invalid','Alice','Audience Test','@audience_test_alice','disabled-local-fixture',NOW()),
('aa090000-0000-0000-0000-000000000002','bob.audiences@test.invalid','Bob','Audience Test','@audience_test_bob','disabled-local-fixture',NOW()),
('aa090000-0000-0000-0000-000000000003','clara.audiences@test.invalid','Clara','Audience Test','@audience_test_clara','disabled-local-fixture',NOW())
ON CONFLICT(id) DO NOTHING;

INSERT INTO relationships(id,requester_user_id,target_user_id,relationship_type,status,accepted_at)
SELECT ('ab090000-0000-0000-0000-00000000000'||n)::uuid,
       ('aa090000-0000-0000-0000-00000000000'||n)::uuid,
       'f53c65c8-8724-486d-aafe-75e6acb06e57','FOLLOW','ACCEPTED',NOW()
FROM generate_series(1,3) n ON CONFLICT(id) DO NOTHING;

INSERT INTO journals(id,user_id,title,subtitle,content,journal_type,status)
VALUES('ac090000-0000-0000-0000-000000000001','f53c65c8-8724-486d-aafe-75e6acb06e57',
       '[Test] Audiences','Fixtures locales','Journal réservé aux tests des audiences.','USER_JOURNAL','ACTIVE')
ON CONFLICT(id) DO NOTHING;

INSERT INTO audiences(id,owner_user_id,name)
VALUES
('ad090000-0000-0000-0000-000000000001','f53c65c8-8724-486d-aafe-75e6acb06e57','[Test] Amis'),
('ad090000-0000-0000-0000-000000000002','f53c65c8-8724-486d-aafe-75e6acb06e57','[Test] Projet')
ON CONFLICT(id) DO NOTHING;

INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,interaction_date,
    trace_type,status,start_writing_at,finalized_at,sharing_sensitivity)
SELECT ('ae090000-0000-0000-0000-00000000000'||n)::uuid,
    'f53c65c8-8724-486d-aafe-75e6acb06e57','ac090000-0000-0000-0000-000000000001',title,'',content,
    NOW()-INTERVAL '2 days','USER_TRACE','FINALIZED',NOW()-INTERVAL '2 days',NOW()-INTERVAL '2 days',sensitivity
FROM (VALUES
    (1,'[Test] Une promenade','Une promenade au parc. Historique normal, déjà partagé à Alice par Amis.','NORMAL'),
    (2,'[Test] Une idée de projet','Créer un carnet collectif. Historique normal disponible pour la revue de Bob.','NORMAL'),
    (3,'[Test] Une réflexion privée','Contenu sensible fictif : à partager seulement après un choix explicite.','SENSITIVE'),
    (4,'[Test] Partage individuel','Grant individuel à Bob, sans origine audience : retirer Bob des audiences doit le préserver.','NORMAL')
) data(n,title,content,sensitivity)
ON CONFLICT(id) DO NOTHING;

INSERT INTO posts(id,user_id,source_trace_id,title,subtitle,content,interaction_type,
    post_type,status,publishing_date)
SELECT ('af090000-0000-0000-0000-00000000000'||n)::uuid,
    'f53c65c8-8724-486d-aafe-75e6acb06e57',('ae090000-0000-0000-0000-00000000000'||n)::uuid,
    '','','','OUTPUT','IDEA','PUBLISHED',NOW()-INTERVAL '2 days'
FROM generate_series(1,4) n ON CONFLICT(id) DO NOTHING;

INSERT INTO post_audiences(post_id,audience_id,created_at)
SELECT ('af090000-0000-0000-0000-00000000000'||n)::uuid,
       ('ad090000-0000-0000-0000-00000000000'||a)::uuid,NOW()-INTERVAL '2 days'
FROM generate_series(1,3) n CROSS JOIN generate_series(1,2) a
ON CONFLICT(post_id,audience_id) DO NOTHING;

INSERT INTO audience_members(id,audience_id,user_id,status,future_access_enabled,
    history_cutoff_at,history_review_state,history_decision,history_reviewed_at)
VALUES
('b0090000-0000-0000-0000-000000000001','ad090000-0000-0000-0000-000000000001','aa090000-0000-0000-0000-000000000001','ACTIVE',TRUE,NOW(),'REVIEWED','ALL_NORMAL',NOW()),
('b0090000-0000-0000-0000-000000000002','ad090000-0000-0000-0000-000000000001','aa090000-0000-0000-0000-000000000002','ACTIVE',TRUE,NOW(),'UNREVIEWED',NULL,NULL),
('b0090000-0000-0000-0000-000000000003','ad090000-0000-0000-0000-000000000001','aa090000-0000-0000-0000-000000000003','ACTIVE',FALSE,NOW(),'REVIEWED','NONE',NOW()),
('b0090000-0000-0000-0000-000000000004','ad090000-0000-0000-0000-000000000002','aa090000-0000-0000-0000-000000000001','ACTIVE',TRUE,NOW(),'REVIEWED','ALL_NORMAL',NOW()),
('b0090000-0000-0000-0000-000000000005','ad090000-0000-0000-0000-000000000002','aa090000-0000-0000-0000-000000000003','ACTIVE',TRUE,NOW(),'UNREVIEWED',NULL,NULL)
ON CONFLICT(id) DO NOTHING;

-- Only insert missing grants; rerunning must not restore access the tester revoked.
INSERT INTO post_grants(id,post_id,owner_user_id,grantee_user_id,access_level,status,audience_id)
SELECT uuid_generate_v4(),('af090000-0000-0000-0000-00000000000'||n)::uuid,
    'f53c65c8-8724-486d-aafe-75e6acb06e57','aa090000-0000-0000-0000-000000000001',
    'READ','ACTIVE','ad090000-0000-0000-0000-000000000001'
FROM generate_series(1,2) n
ON CONFLICT(post_id,grantee_user_id) WHERE grantee_user_id IS NOT NULL DO NOTHING;

INSERT INTO post_grants(id,post_id,owner_user_id,grantee_user_id,access_level,status)
VALUES('b1090000-0000-0000-0000-000000000001','af090000-0000-0000-0000-000000000004',
    'f53c65c8-8724-486d-aafe-75e6acb06e57','aa090000-0000-0000-0000-000000000002','READ','ACTIVE')
ON CONFLICT(post_id,grantee_user_id) WHERE grantee_user_id IS NOT NULL DO NOTHING;

INSERT INTO journal_default_audiences(journal_id,audience_id)
SELECT 'ac090000-0000-0000-0000-000000000001',('ad090000-0000-0000-0000-00000000000'||n)::uuid
FROM generate_series(1,2) n ON CONFLICT(journal_id,audience_id) DO NOTHING;

-- New publication exercises materialization from both journal defaults.
INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,interaction_date,
    trace_type,status,start_writing_at,finalized_at)
VALUES('ae090000-0000-0000-0000-000000000005','f53c65c8-8724-486d-aafe-75e6acb06e57',
    'ac090000-0000-0000-0000-000000000001','[Test] Publication avec audiences par défaut','',
    'Alice est dans les deux audiences : un seul grant, origine Amis. Bob reçoit via Amis, Clara via Projet.',
    NOW(),'USER_TRACE','FINALIZED',NOW(),NOW()) ON CONFLICT(id) DO NOTHING;
INSERT INTO posts(id,user_id,source_trace_id,title,subtitle,content,interaction_type,
    post_type,status,publishing_date)
VALUES('af090000-0000-0000-0000-000000000005','f53c65c8-8724-486d-aafe-75e6acb06e57',
    'ae090000-0000-0000-0000-000000000005','','','','OUTPUT','IDEA','DRAFT',NULL)
ON CONFLICT(id) DO NOTHING;
-- Prepare grants explicitly; publishing does not resolve journal defaults.
INSERT INTO post_audiences(post_id,audience_id)
SELECT 'af090000-0000-0000-0000-000000000005'::uuid,id FROM audiences
WHERE id IN ('ad090000-0000-0000-0000-000000000001','ad090000-0000-0000-0000-000000000002')
ON CONFLICT DO NOTHING;
SELECT grant_audience_post(m.audience_id,'af090000-0000-0000-0000-000000000005',m.user_id,TRUE)
FROM audience_members m WHERE m.audience_id IN ('ad090000-0000-0000-0000-000000000001','ad090000-0000-0000-0000-000000000002')
AND m.status='ACTIVE' AND m.future_access_enabled ORDER BY m.audience_id,m.user_id;
UPDATE posts SET status='PUBLISHED',publishing_date=COALESCE(publishing_date,NOW())
WHERE id='af090000-0000-0000-0000-000000000005';

-- Journal creation through the API normally creates this draft. SQL fixtures
-- must establish the same invariant without replacing any user's existing draft.
INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,interaction_date,
    trace_type,status,start_writing_at,is_blank)
SELECT uuid_generate_v4(),'f53c65c8-8724-486d-aafe-75e6acb06e57',
    'ac090000-0000-0000-0000-000000000001','','','',NOW(),'USER_TRACE','DRAFT',NOW(),TRUE
WHERE NOT EXISTS (SELECT 1 FROM traces WHERE journal_id='ac090000-0000-0000-0000-000000000001'
    AND trace_type='USER_TRACE' AND status='DRAFT');
UPDATE journals j SET current_draft_id=t.id,updated_at=NOW()
FROM traces t WHERE j.id='ac090000-0000-0000-0000-000000000001'
    AND t.journal_id=j.id AND t.user_id=j.user_id
    AND t.trace_type='USER_TRACE' AND t.status='DRAFT'
    AND j.current_draft_id IS DISTINCT FROM t.id;
COMMIT;
