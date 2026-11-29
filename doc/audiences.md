# Audiences API

Audiences are private, publisher-owned sets of followers. They materialize individual post grants; they are not a new read-access mechanism. All routes require authentication and ownership. An accepted follower relationship is required to add a member or grant history. Archived audiences are read-only.

## Audiences and members

| Method | Route | Body / query |
| --- | --- | --- |
| GET | `/audiences` | `limit`, `offset`, `include_archived=false` |
| POST | `/audiences` | `{ "name": "Friends" }` |
| GET | `/audiences/:id` | — |
| PATCH | `/audiences/:id` | `{ "name": "Close friends" }` |
| DELETE | `/audiences/:id` | `revoke_history=false` |
| GET | `/audiences/:id/members` | `limit`, `offset` |
| GET | `/audiences/:id/members/:user_id` | — |
| PUT | `/audiences/:id/members/:user_id` | `{ "future_access_enabled": true }` (defaults to true) |
| PATCH | `/audiences/:id/members/:user_id` | `{ "future_access_enabled": false }` |
| DELETE | `/audiences/:id/members/:user_id` | `stop_future=true`, `revoke_history=false` |

Audience responses contain `id`, `owner_user_id`, `name`, nullable `source_journal_id`, nullable `archived_at`, `created_at`, `updated_at`. `source_journal_id` identifies the legacy journal migration, not a restriction on audience use.

`GET /audiences` items and `GET /audiences/:id` additionally return `trace_count` (integer, including zero). This is the same total as `GET /audiences/:id/posts`: eligible, published ordinary traces associated with this audience. Draft/archived publications, archived/encrypted traces and inherited complements are excluded. It counts associated publications, not how many members currently have a grant. Revoking a member's access does not remove the publication's association. Count hydration uses one grouped query for the returned page, with no persisted counter or schema migration. Other audience-shaped mutation/default/association responses are unchanged.

Member responses contain `id`, `audience_id`, `user_id`, `status`, `future_access_enabled`, `history_cutoff_at`, `history_review_state`, nullable `history_decision`, nullable `history_reviewed_at`, `created_at`, `updated_at`. Member GET responses additionally contain `user`, the usual public-user object. Status and history enums are lowercase. History state can be `not_started` for migrated legacy policies, `unreviewed`, or `reviewed`.

Adding a member never shares existing history automatically. DELETE retains the member record. Future-only removal preserves existing access; history-only removal preserves future sharing. Both flags may be true, but not both false. Its response is `{ "member": {...}, "revoked_post_count": 2 }`. Counts exclude inherited complement copies, which follow their source grants automatically.

Deleting an audience archives it, disables future sharing and removes journal defaults. The response is `{ "audience": {...}, "newly_shared_grant_count": 0, "revoked_grant_count": 0 }`; history remains unless explicitly requested otherwise.

## History review

| Method | Route | Body / query |
| --- | --- | --- |
| GET | `/audiences/history_reviews` | `limit`, `offset` |
| GET | `/audiences/:id/members/:user_id/history_posts` | `limit`, `offset` |
| POST | `/audiences/:id/members/:user_id/history_decision` | `decision`, optional `post_ids` |
| POST | `/audiences/:id/members/:user_id/history_review` | No body; start a new review |

Pending review items contain `audience`, `member`, `user`, `review_reasons` (`history` and/or `future_default`). History candidates are eligible published posts associated with the audience before the member's frozen cutoff, and published before that cutoff.

```json
{ "decision": "user_selected", "post_ids": ["post-uuid"] }
```

Decisions: `none`, `all_normal`, `all_including_sensitive`, `user_selected`. Only `user_selected` accepts `post_ids`; provide 1–1000 eligible IDs. Response: `{ "member": {...}, "newly_shared_post_count": 3 }`.

Repeating the completed decision is a no-op. A different decision returns 409 until a new review is started. Restarting refreshes the cutoff without changing grants or future sharing. History sharing explicitly permits reactivation of revoked grants.

## Posts and journal defaults

| Method | Route | Body / query |
| --- | --- | --- |
| GET | `/audiences/:id/posts` | `limit`, `offset` |
| GET | `/posts/:post_id/audiences` | — |
| PUT | `/posts/:post_id/audiences/:audience_id` | No body |
| DELETE | `/posts/:post_id/audiences/:audience_id` | No body; revokes only this audience's grant sources |
| GET | `/journals/:journal_id/default_audiences` | — |
| PUT | `/journals/:journal_id/default_audiences` | `{ "audience_ids": ["audience-uuid"] }` |

Post audience and journal default GETs return arrays of audience objects. Attach/detach return `{ "audience": {...}, "newly_shared_grant_count": 2, "revoked_grant_count": 0 }`. Attachment prepares audience sources for current active, future-enabled accepted followers, including on draft posts whose source trace is draft or finalized. Those grants do not make drafts readable. Overlapping audiences each create their own source on the same grant. Repeating an attachment can prepare missing sources, but does not restore individually revoked sources while the association already exists. Detachment revokes only this audience's sources; independent audience/manual sources keep access active. Counts measure effective access newly gained/lost, not source rows changed.

An individual `DELETE /posts/:post_id/grants/:grant_id` revokes **all** active sources for that reader. For each affected audience, it also detaches the audience if no active sources from it remain on this post. This is atomic and removes the trace from that audience's history-sharing scope. The response is the revoked grant with its revoked sources; refresh `GET /posts/:post_id/audiences` to reflect selection changes. Associations that never created sources remain. Repeating a deletion, bulk member/block revocations, and empty audience membership do not trigger this cleanup. Explicitly selecting a detached audience again can restore its sources. Individual grant creation/reactivation adds a manual source only; it does not reactivate old audience sources. Web and mobile controls explain the consequences before changes are saved.

Post/history collections return items containing `post_id`, `trace_id`, nullable `journal_id`, `author_user_id`, `title`, `content`, `sharing_sensitivity`, nullable `publishing_date`, `has_access`. `has_access` checks this publication, not alternative access through mentions or another publication. Collections use `{ "items": [...], "total": 10, "limit": 20, "offset": 0 }`, ordered by publication date descending.

Journal defaults are an initial client selection, applied explicitly when preparing a missing post. The server never reapplies them when publishing. Existing preparations, including empty selections, are preserved. Sensitivity does not rewrite prepared grants; encrypted traces do not preselect defaults. Encrypted journals cannot have defaults. Inherited complements continue to use parent grants, not separate audience expansion. The journal audience endpoint exposes `default_audience_ids` and `has_future_default_access` per reader.

### Grants-first publication

Migration `2026-10-10-150000_grants_first_sharing` removes the publication-time audience trigger and `audience_role`. Existing grants and associations are preserved without expanding recipients. Use `PUT /traces/:id/post {}` to ensure a draft post exists, configure its audiences and individual grants, finalize the source if necessary, then `PUT /traces/:id/post { "status": "published" }`. Publication and republication change status only; neither adds grants nor restores revoked ones. Draft grants remain unreadable until publication eligibility holds. Draft autosaves preserve their prepared draft posts.

Payloads containing `audience_role` (including explicit null) are rejected rather than silently ignored: older clients must not assume a restricted role still excludes newly created posts from public links. Deploy the updated clients together with the backend.

An existing draft from before this migration may have associations but no prepared audience grants. Publication alone intentionally does not expand them: saving those audience selections prepares the actual grants first.

For "only me", delete a never-published draft post via `DELETE /traces/:id/post`, even when its source is already finalized. Previously published posts must be archived, not deleted. Posts referenced by messages cannot be deleted (409); archive instead. Mentions remain a separate trace-access path and are not removed by deleting/archiving a post.

Public journal links require a published author post, a finalized ordinary trace, normal sensitivity, and an unencrypted journal/trace. There is no separate external-sharing eligibility flag. Normal traces can therefore appear through an existing whole-journal public link even when their individual grant set is small or empty, including posts formerly excluded by the legacy flag. Sensitive traces and complements remain excluded. Grant selection does not control this external-link access path.

## Grant provenance and notifications

There is still one direct grant per post and reader. `post_grant_sources` records independent manual/audience decisions; the effective grant is active while at least one source is active. All changes are transactional. Read authorization remains on the effective grant, not audience membership. Blocking/unfollowing revoke all sources; inherited complements still follow their parent grant and do not acquire independent sources.

Owner-only grant GET/POST/DELETE responses include `sources`, hydrated in one batch for a collection page:

```json
{
  "id": "grant-id",
  "grantee_user_id": "reader-id",
  "status": "active",
  "sources": [
    {"id": "source-id", "source_type": "audience", "audience_id": "audience-id", "audience_name": "Friends", "status": "active"},
    {"id": "manual-source-id", "source_type": "manual", "audience_id": null, "audience_name": null, "status": "active"}
  ]
}
```

Both active and revoked sources are returned; clients display active sources as the reasons for current access. `PostGrant.audience_id` remains deprecated legacy metadata for compatibility and must not be used to determine current origins. Inherited complement rows return an empty source list, without exposing the parent publisher's private audience names.

Future-only member removal affects subsequent sharing preparations, not grants already prepared on draft posts. To withdraw existing prepared grants as well, revoke audience-origin access/history. Adding a member does not silently expand already prepared posts at publication time.

New history to review can send the owner `audience_history_review_pending`, with `audience_id`, `audience_name`, `member_user_id` and actor fields. Successful history sharing with a nonzero count sends the reader `audience_history_shared`, with `shared_post_count` and actor fields. Reader notifications never disclose private audience names or IDs. These events currently use push, without email fallback.

## Deployment and migration

Apply `2026-10-09-120000_audiences` before serving the new API. No new environment variables or workers are required.

Apply `2026-10-10-170000_multiple_post_grant_sources` before deploying the source-aware backend. It seeds exactly one source per existing direct grant, preserving its status and legacy origin without changing any effective access. It never reconstructs unrecorded overlapping sources. The earlier cleanup runs against the legacy single-origin data before this migration. No automatic down migration is supported after multiple independent decisions exist; restore a pre-migration backup for a coordinated rollback. Do not run old single-origin backend instances alongside the new version.

Migration `2026-10-10-160000_cleanup_empty_post_audiences` removes existing post–audience associations that have origin grants but no active origin grants. Associations that never generated grants (including overlapping audiences) remain. This also cleans up historical bulk revocations/blocks: those traces leave the affected audience's history-sharing scope. Audiences and grants are unchanged. Run the cleanup with sharing writes paused during deployment, so its one-time snapshot is not racing grant changes. Removed association rows are retained in `removed_post_audiences_20261010` for rollback, with cascading deletion when their post or audience is deleted. The down migration restores those associations without overwriting newly recreated ones; it does not restore grants. Rolling back restores history scope and therefore requires a coordinated deployment.

The migration creates an audience per journal having sharing policies, imports member states/review decisions, installs journal defaults and associates existing owner publications. Policy-covered individual grants adopt that audience as their origin without changing grant statuses or introducing access. New follower automation for a migrated audience stops when it is archived or removed from its source journal defaults.

### Legacy policy retirement

Migration `2026-10-10-140000_retire_journal_policies` removes both synchronization triggers and freezes `journal_sharing_policies`: inserts, updates and direct deletes are rejected. Account/journal FK deletion cascades remain permitted. Existing rows and `audience_members.legacy_policy_id` links are retained for inspection; the retained table does not describe current sharing after retirement and is not a substitute for a database backup.

All `/journals/:id/sharing_policies` routes (including individual policy/history-decision routes) and `/journal_sharing_policies/pending_reviews` are removed. Use audience member/history routes and journal default audiences instead. `active_default_sharing_policy` in the journal audience projection is kept as a compatibility field but always null; use `default_audience_ids` and `has_future_default_access`.

Existing `shared` journals retain their all-followers automation through a source-journal audience, without creating policies or historical grants. Creation of a shared journal and switching one to shared can initialize that audience and accepted human platform followers. Already paused/revoked memberships are not reactivated. Archived audiences and removed source-journal defaults are not reinstated. Manually created audiences do not automatically add followers. Pending historical decisions use `audience_history_review_pending`; follow acceptance notifications remain unchanged.

This is a breaking client cutover: ship the audience-enabled web/mobile clients together with the backend. Older clients' policy controls will receive 404. Do not leave older backend instances running after the retirement migration; their policy writes will fail. The migration down script reinstalls the old bridge but does not restore historical sharing state; a true rollback requires the pre-release backup and a coordinated client/backend rollback.

Rollback removes audience configuration/provenance and restores the original complement-grant functions, but preserves materialized grant rows and statuses. It does not undo sharing decisions made after deployment.

## Focused database tests

The ignored Rust integration tests require a disposable database named `audience_test` and `AUDIENCE_TEST_DATABASE_URL`. Never point them at development or production data. The migration SQL fixtures in `tests/sql/audiences_migration_before.sql` and `audiences_migration_after.sql` also belong in a disposable database: run the first before the initial audience migration and the second afterward.
