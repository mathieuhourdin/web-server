# Trace publications and complements

A trace remains authored content in its original journal. A post is a publication
of that content by a permitted publisher. There is at most one post per
`(source_trace_id, user_id)`, including staged and archived posts. Re-publication
reuses the same post. Documents and albums retain their previous uniqueness.

## Publication API

- `GET /traces/:id/post`: the authenticated user's publication, or `null` when
  they may publish but have not created a post. It never returns another user's
  post. An existing staged/archived publication remains manageable after revocation.
- `PUT /traces/:id/post`: create/update the caller's publication, using the existing
  payload (`status`, `publishing_date`, `post_type`, `interaction_type`, `audience_role`).
  The trace author may publish their trace. Other publishers require an active
  mention with `allows_reshare: true`; this does not move/copy the trace into a journal.
  Grants for secondary publications are configured through the existing
  `/posts/:id/grants` endpoints. The source author's journal defaults are never
  copied into a secondary publisher's post.
- `DELETE /traces/:id/post`: delete the caller's unpublished staged publication,
  subject to the existing no-message rule. Author publications still require a
  draft trace. Published posts should be archived through PUT instead.
- `GET /traces/:id/seen_by`: readers of the caller's own published post only.
  The existing post-scoped reader endpoint likewise stays publisher-only.
- `PUT /traces/:id/seen`: record a view on the canonical readable publication.

For content reads, shared journal lists and the feed, select the author's readable
published post first. Otherwise select the most recently published readable
secondary post, with deterministic created-at/ID tie breakers. Select before
pagination, so counts and pages do not duplicate a trace. Journal owners' trace
lists associate only their own post. Trace `user_id` remains the original author;
feed projections also expose `original_author_user_id` for direct publications.
Reader lists and grants remain post-specific. Personal read-history can recognize
the same content across publications; this does not merge their reader lists.
Private trace conversations remain participant-filtered, including existing
trace-only messages; readable publication selection supplies their default context.
Public journal share links and their image checks use only the journal author's
publication, never another publisher's default-audience post.

## Contributed complements

Existing creation/list routes remain:

- `POST /traces/:parent_id/complements`
- `GET /traces/:parent_id/complements?limit=20&offset=0`

An actively mentioned contributor creates a finalized authored complement with
`audience_mode: "parent"`. The returned `post` is **draft**, without a publication
date. Only the contributor and parent author can read it before approval (blocks
still apply). The parent author approves publication through
`PUT /traces/:complement_id/post` with `{"status":"published"}`. That creates the
parent author's post targeting the contributor's trace; author identity is unchanged.
The contributor cannot self-publish it. Parent authors creating their own
complements preserve the previous immediate-publication behavior.

Inherited complements require the parent author's publication to exist. An internal
`posts.audience_source_post_id` points specifically to that post, never a secondary
publication. Its ordinary grants are copied at creation and synchronized in the
same transaction on parent grant insert/update/delete. Internal `source_grant_id`
tracks the copied grants. Both direct users and supported platform scope are copied;
legacy `ALL_ACCEPTED_FOLLOWERS` grants remain unsupported by the API. Journal policy
and follower-driven grant changes use the same synchronization path. Clients may
inspect inherited grants but cannot independently add/change/revoke them.

Read access uses the materialized grants, with the additional requirement that the
referenced parent publication is still published. Reading the source through a
secondary post never grants access to the author's inherited complements. Independent
complements retain their own grants. Complements remain outside ordinary trace
collections, feeds, journal exports and analysis.

## Revocation and deployment

Removing a mention or its publication permission archives that user's secondary
publication. Restoring permission does not auto-publish it. Source archival or
encryption disables every publication and archives complement publications too;
source deletion also invalidates the publications. Blocks involving the source
author, publisher or complement's parent author are checked on reads. Publication
validation locks the source and delegation row against concurrent revocation.

Migration `2026-10-02-140000_multiple_trace_publications` installs the uniqueness,
authority and grant-synchronization rules. It removes the legacy linked trace
column and placements; `/journals/:id/linked_traces/:source_id` is removed. Existing
contributor-owned complement publications become draft and require parent approval.
Rollback refuses to restore single-post uniqueness if several publishers remain;
it never silently deletes their publications. Database migrations must be applied
before running the new backend. No new environment variables or worker are needed.

Focused database regression assertions are in `tests/sql/trace_publications.sql`.
Run with `psql -v ON_ERROR_STOP=1 -f tests/sql/trace_publications.sql` against a
disposable migrated database; all fixtures roll back.
