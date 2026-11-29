-- Run against a disposable database with all migrations applied. No fixture persists.
BEGIN;
DO $$
DECLARE
    author UUID := uuid_generate_v4(); sharer UUID := uuid_generate_v4();
    reader UUID := uuid_generate_v4(); other_reader UUID := uuid_generate_v4();
    journal UUID := uuid_generate_v4(); source UUID := uuid_generate_v4();
    child UUID := uuid_generate_v4(); owner_post UUID := uuid_generate_v4();
    shared_post UUID := uuid_generate_v4(); child_post UUID := uuid_generate_v4();
    grant_id UUID := uuid_generate_v4(); selected UUID; n BIGINT;
BEGIN
    INSERT INTO users(id,email,first_name,last_name,handle,password,updated_at)
    SELECT id, id::text || '@test.invalid', 'Test', 'User', id::text, 'unused', NOW()
    FROM unnest(ARRAY[author,sharer,reader,other_reader]) AS id;
    INSERT INTO journals(id,user_id,title,subtitle,content,journal_type,status)
    VALUES(journal,author,'Test','','','USER_JOURNAL','ACTIVE');
    INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,interaction_date,
        trace_type,status,start_writing_at,finalized_at)
    VALUES(source,author,journal,'Test','','Private source',NOW(),'USER_TRACE','FINALIZED',NOW(),NOW());
    INSERT INTO posts(id,user_id,source_trace_id,title,subtitle,content,interaction_type,post_type,status,publishing_date)
    VALUES(owner_post,author,source,'','','','OUTPUT','IDEA','PUBLISHED',NOW());

    -- Reading and publishing are different permissions.
    INSERT INTO trace_mentions(trace_id,mentioned_user_id,allows_reshare) VALUES(source,sharer,FALSE);
    BEGIN
        INSERT INTO posts(id,user_id,source_trace_id,title,subtitle,content,interaction_type,post_type,status)
        VALUES(shared_post,sharer,source,'','','','OUTPUT','IDEA','PUBLISHED');
        RAISE EXCEPTION 'Missing publication permission was accepted';
    EXCEPTION WHEN check_violation THEN NULL; END;
    UPDATE trace_mentions SET allows_reshare=TRUE WHERE trace_id=source AND mentioned_user_id=sharer;
    INSERT INTO posts(id,user_id,source_trace_id,title,subtitle,content,interaction_type,post_type,status,publishing_date)
    VALUES(shared_post,sharer,source,'','','','OUTPUT','IDEA','PUBLISHED',NOW()+INTERVAL '1 minute');
    BEGIN
        INSERT INTO posts(user_id,source_trace_id,title,subtitle,content,interaction_type,post_type,status)
        VALUES(sharer,source,'','','','OUTPUT','IDEA','DRAFT');
        RAISE EXCEPTION 'Duplicate publisher was accepted';
    EXCEPTION WHEN unique_violation THEN NULL; END;
    INSERT INTO post_grants(id,post_id,owner_user_id,grantee_user_id,access_level,status)
    VALUES(grant_id,owner_post,author,reader,'READ','ACTIVE'),
        (uuid_generate_v4(),shared_post,sharer,reader,'READ','ACTIVE'),
        (uuid_generate_v4(),shared_post,sharer,other_reader,'READ','ACTIVE');
    ASSERT trace_publication_readable(owner_post,reader);
    ASSERT trace_publication_readable(shared_post,reader);
    ASSERT NOT trace_publication_readable(owner_post,other_reader);
    ASSERT trace_publication_readable(shared_post,other_reader);
    SELECT p.id INTO selected FROM posts p JOIN traces t ON t.id=p.source_trace_id
    WHERE t.id=source AND trace_publication_readable(p.id,reader)
    ORDER BY (p.user_id=t.user_id) DESC, p.publishing_date DESC NULLS LAST, p.created_at DESC, p.id DESC LIMIT 1;
    ASSERT selected=owner_post, 'Author publication must outrank newer secondary post';
    ASSERT (SELECT COUNT(*)=1 FROM posts p JOIN traces t ON t.id=p.source_trace_id
        WHERE t.id=source AND p.user_id=t.user_id AND p.status='PUBLISHED'),
        'Public journal links must not include another publisher';
    SELECT COUNT(*) INTO n FROM traces t WHERE t.id=source AND EXISTS (
        SELECT 1 FROM posts p WHERE p.source_trace_id=t.id AND trace_publication_readable(p.id,reader));
    ASSERT n=1, 'A trace must not be counted twice';

    -- The parent author approves a contributor's complement. Secondary readers
    -- cannot see it through the secondary publication's audience.
    INSERT INTO traces(id,user_id,journal_id,parent_trace_id,complement_audience_mode,
        title,subtitle,content,interaction_date,trace_type,status,start_writing_at,finalized_at)
    VALUES(child,sharer,NULL,source,'PARENT','PS','','Private complement',NOW(),'TRACE_COMPLEMENT','FINALIZED',NOW(),NOW());
    BEGIN
        INSERT INTO posts(user_id,source_trace_id,title,subtitle,content,interaction_type,post_type,status)
        VALUES(sharer,child,'','','','OUTPUT','IDEA','PUBLISHED');
        RAISE EXCEPTION 'Contributor self-publication was accepted';
    EXCEPTION WHEN check_violation THEN NULL; END;
    INSERT INTO posts(id,user_id,source_trace_id,title,subtitle,content,interaction_type,post_type,status)
    VALUES(child_post,author,child,'','','','OUTPUT','IDEA','PUBLISHED');
    ASSERT (SELECT audience_source_post_id=owner_post FROM posts WHERE id=child_post);
    ASSERT (SELECT COUNT(*)=1 FROM post_grants WHERE post_id=child_post AND source_grant_id=grant_id);
    ASSERT trace_publication_readable(child_post,reader);
    ASSERT NOT trace_publication_readable(child_post,other_reader), 'Complement leaked to secondary audience';
    INSERT INTO post_grants(id,post_id,owner_user_id,grantee_scope,access_level,status)
    VALUES(uuid_generate_v4(),owner_post,author,'ALL_PLATFORM_USERS','READ','ACTIVE');
    ASSERT trace_publication_readable(child_post,other_reader), 'Platform scope did not propagate';
    UPDATE post_grants SET status='REVOKED' WHERE post_id=owner_post AND grantee_scope='ALL_PLATFORM_USERS';
    ASSERT NOT trace_publication_readable(child_post,other_reader), 'Scope revocation did not propagate';
    UPDATE post_grants SET status='REVOKED' WHERE id=grant_id;
    ASSERT NOT trace_publication_readable(child_post,reader), 'Parent revocation did not propagate';
    UPDATE post_grants SET status='ACTIVE' WHERE id=grant_id;
    ASSERT trace_publication_readable(child_post,reader);
    DELETE FROM post_grants WHERE id=grant_id;
    ASSERT NOT EXISTS (SELECT 1 FROM post_grants WHERE post_id=child_post AND source_grant_id=grant_id);
    INSERT INTO post_grants(id,post_id,owner_user_id,grantee_user_id,access_level,status)
    VALUES(grant_id,owner_post,author,reader,'READ','ACTIVE');
    ASSERT trace_publication_readable(child_post,reader), 'New parent grant did not propagate';

    -- Reader information remains specific to each publication.
    INSERT INTO user_post_states(user_id,post_id,first_seen_at,last_seen_at)
    VALUES(reader,owner_post,NOW(),NOW()),(other_reader,shared_post,NOW(),NOW());
    ASSERT (SELECT COUNT(*)=1 FROM user_post_states s JOIN posts p ON p.id=s.post_id
        WHERE p.user_id=author AND p.source_trace_id=source);
    ASSERT (SELECT COUNT(*)=1 FROM user_post_states s JOIN posts p ON p.id=s.post_id
        WHERE p.user_id=sharer AND p.source_trace_id=source);
    UPDATE trace_mentions SET allows_reshare=FALSE WHERE trace_id=source AND mentioned_user_id=sharer;
    ASSERT NOT trace_publication_readable(shared_post,other_reader);
    ASSERT (SELECT status='ARCHIVED' FROM posts WHERE id=shared_post);
    ASSERT trace_publication_readable(child_post,reader), 'Publishing revocation should not retract approved authored contribution';
    UPDATE trace_mentions SET allows_reshare=TRUE WHERE trace_id=source AND mentioned_user_id=sharer;
    ASSERT NOT trace_publication_readable(shared_post,other_reader), 'Restored permission auto-published old post';
    UPDATE posts SET status='PUBLISHED' WHERE id=shared_post;
    INSERT INTO user_blocks(blocker_user_id,blocked_user_id) VALUES(author,other_reader);
    ASSERT NOT trace_publication_readable(shared_post,other_reader), 'Source-author block ignored';
    DELETE FROM user_blocks WHERE blocker_user_id=author AND blocked_user_id=other_reader;
    UPDATE posts SET status='ARCHIVED' WHERE id=owner_post;
    ASSERT NOT trace_publication_readable(child_post,reader), 'Complement outlived parent publication';
    ASSERT trace_publication_readable(shared_post,other_reader);
    UPDATE posts SET status='PUBLISHED' WHERE id=owner_post;
    UPDATE traces SET status='ARCHIVED' WHERE id=source;
    ASSERT NOT trace_publication_readable(shared_post,other_reader);
    ASSERT NOT trace_publication_readable(child_post,reader);
    ASSERT NOT EXISTS (SELECT 1 FROM posts WHERE id IN(owner_post,shared_post,child_post) AND status='PUBLISHED');
    UPDATE traces SET status='FINALIZED' WHERE id=source;
    ASSERT NOT trace_publication_readable(shared_post,other_reader), 'Unarchival silently re-published content';
    UPDATE posts SET status='PUBLISHED' WHERE id IN(owner_post,shared_post,child_post);
    UPDATE traces SET is_encrypted=TRUE WHERE id=source;
    ASSERT NOT trace_publication_readable(shared_post,other_reader), 'Encryption did not retract publication';
    UPDATE traces SET is_encrypted=FALSE WHERE id=source;
    UPDATE posts SET status='PUBLISHED' WHERE id IN(owner_post,shared_post,child_post);
    DELETE FROM traces WHERE id=source;
    ASSERT NOT EXISTS (SELECT 1 FROM posts WHERE id IN(owner_post,shared_post,child_post) AND status='PUBLISHED'),
        'Source deletion left active publications';
    RAISE NOTICE 'Publication, complement synchronization, reader isolation, revocation and archival assertions passed';
END;
$$;
ROLLBACK;
