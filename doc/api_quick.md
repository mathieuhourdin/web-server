# Quick API Documentation

Source of truth:
- `src/router.rs`
- current DTOs and route handlers under `src/entities_v2/**`

This file is a practical quick reference for the current server contract.

Audience sharing: see `doc/audiences.md`. The legacy journal sharing-policy routes have been
removed; their table is retained as read-only migration evidence. Clients must use audience
membership/history routes and journal default audiences.

Grants-first publication: `PUT /traces/:id/post {}` prepares a missing draft post. Configure
audiences/individual grants before setting `status: published`; publication does not expand
recipients. `audience_role` is removed. Detaching an audience from a post always revokes its
originating grants. Public-link eligibility uses trace sensitivity only; normal ordinary traces remain
eligible independently of their individual grants. There is no `public_link_eligible` field. See `doc/audiences.md`.

**Conventions**
- Base URL: server root, examples assume `/`
- Auth token: `Authorization: Bearer <session_id>.<secret>`
- UUID path params are written as `:id`, `:user_id`, etc.
- Repeated query params on the same field use OR semantics
  - example: `?interaction_type=inpt&interaction_type=outp`
- Different query fields combine with AND semantics
- API responses include an `X-Request-ID` header. A valid UUID supplied in the request header is
  preserved; otherwise the server generates one.

**Errors**

```json
{
  "error": {
    "status_code": 500,
    "message": "error description",
    "error_id": "uuid"
  }
}
```

- `error_id` is returned for 5xx responses and can be used to locate the structured server log.
- Internal diagnostic fields such as source location and resource context are logged but never
  returned to the client.

**Pagination**
- Standard query params:
  - `limit`
  - `offset`
- Defaults:
  - `limit = 20`
  - `offset = 0`
- Max `limit = 100`
- Standard paginated response:

```json
{
  "items": [],
  "limit": 20,
  "offset": 0,
  "total": 0
}
```

## Main Payloads

### Session Login
```json
{
  "username": "string",
  "password": "string"
}
```

### New User
```json
{
  "email": "string",
  "principal_type": "human|service|null",
  "mentor_id": "uuid|null",
  "first_name": "string",
  "last_name": "string",
  "handle": "string",
  "password": "string|null",
  "profile_picture_url": "string|null",
  "profile_picture_asset_id": "uuid|null",
  "is_platform_user": "bool|null",
  "biography": "string|null",
  "pseudonym": "string|null",
  "pseudonymized": "bool|null",
  "high_level_projects_definition": "string|null",
  "journal_theme": "classic|white|flowers|dark|null",
  "current_lens_id": "uuid|null",
  "week_analysis_weekday": "monday|...|sunday|null",
  "timezone": "string|null",
  "context_anchor_at": "datetime|null",
  "welcome_message": "string|null",
  "home_focus_view": "projects|follows|drafts|null"
}
```

### Account deletion

- `DELETE /users/:id`: permanently removes the authenticated account when `:id` is the current
  user's ID. It cannot delete another user.
- `DELETE /me/account`: alias for self-deletion.
- `DELETE /admin/users/:id`: permanently removes the target account; requires an administrator
  session and cannot be used to delete the current administrator.

Both routes return `204 No Content`. They do not retain a user identifier. The server keeps only
anonymous `account_created`, `account_self_deleted`, and `account_admin_deleted` platform metrics.

### New Trace
```json
{
  "journal_id": "uuid",
  "content": "string",
  "interaction_date": "datetime|null",
  "is_encrypted": "bool|null",
  "encryption_metadata": "json|null",
  "image_asset_id": "uuid|null",
  "timeout_at": "datetime|null",
  "mentions": [
    { "user_id": "uuid", "allows_reshare": false }
  ]
}
```

### Update Trace
```json
{
  "content": "string|null",
  "interaction_date": "datetime|null",
  "status": "draft|finalized|archived|null",
  "image_asset_id": "uuid|null",
  "timeout_at": "datetime|null",
  "publish_default_post": "bool|null",
  "mentions": [
    { "user_id": "uuid", "allows_reshare": false }
  ],
  "expected_version": 3
}
```

### Patch Trace
```json
{
  "content": "string|null",
  "interaction_date": "datetime|null",
  "image_asset_id": "uuid|null",
  "timeout_at": "datetime|null",
  "mentions": [
    { "user_id": "uuid", "allows_reshare": false }
  ],
  "expected_version": 3
}
```

`mentions` replaces the complete active mention set when present. Omitting it preserves the
existing mentions; sending an empty array removes them. `mentioned_user_ids` remains accepted as a
legacy alternative. It preserves `allows_reshare` for mentions that are already active and creates
restored/new mentions with `allows_reshare=false`. Do not send both fields in one request.

A mentioned user must be a human user with an accepted follow relationship in either direction,
and blocked users cannot be mentioned. Mentions are mutable on draft and finalized traces, but not
archived traces. Trace responses expose the hydrated association without text offsets:

```json
{
  "mentions": [
    {
      "user_id": "uuid",
      "handle": "@camille",
      "display_name": "Camille",
      "profile_picture_display_url": "https://...|null",
      "allows_reshare": false
    }
  ]
}
```

Every active mention grants that user direct read access to the finalized, unencrypted trace. It
does not grant access to the source journal or its history. A block in either direction overrides
that access. Removing the mention removes direct access immediately. `allows_reshare` separately
controls whether the mentioned user may publish a linked trace to their own audience.

On publication, mentioned recipients who can read the trace receive the `trace_mention`
notification/email instead of the generic `post_published` notification/email. A mention added to
an already-published trace follows the same access check and is notified at most once.

### Save a mentioned trace in one of my journals

`PUT /journals/:journal_id/linked_traces/:source_trace_id`

No request body. The authenticated user must own the destination journal, be actively mentioned on
the source trace, and currently be able to read it. The destination must be an active, unencrypted
user journal. The source must belong to another user and be finalized and unencrypted.

The operation is idempotent. A user has at most one linked trace per source trace; calling `PUT`
with another journal moves the existing linked trace.

```json
{
  "id": "linked-trace-uuid",
  "journal_id": "destination-journal-uuid",
  "source_trace_id": "source-trace-uuid",
  "created_at": "datetime",
  "updated_at": "datetime"
}
```

`DELETE /journals/:journal_id/linked_traces/:source_trace_id` removes the linked trace from that
journal and returns `204 No Content`. It is idempotent.

For an owned journal, `GET /journals/:id/traces` returns authored traces and currently readable
linked traces in the same paginated timeline. A linked item has:

```json
{
  "id": "linked-trace-uuid",
  "source_trace_id": "source-trace-uuid",
  "journal_id": "destination-journal-uuid",
  "user_id": "source-author-uuid",
  "trace_type": "linked_trace"
}
```

Its content, author, dates, attachments, mentions, post and seen state come from the source trace;
its `id`, `journal_id`, type and persistence timestamps identify the recipient-owned linked trace.
`GET /traces/:linked_trace_id`, attachment reads, seen marking, conversations and trace messages
resolve to the source while rechecking current access. If the mention is removed, an ordinary
post grant can keep the item readable; otherwise it disappears from journal reads and direct reads
are rejected. Source deletion cascades to linked traces. Linked traces are excluded from authored
trace search, exports and AI analysis.

If the source author sets `allows_reshare=true` on that user's mention, the mentioned user may use
the existing trace-post routes with the linked trace ID:

- `GET /traces/:linked_trace_id/post`
- `PUT /traces/:linked_trace_id/post`
- `DELETE /traces/:linked_trace_id/post` while the post is still a draft

Publishing materializes the linked journal's normal sharing policy, so the mentioned user's own
audience receives the post. The post and journal belong to the resharing user, but content remains
a live projection of the original trace; it is never copied into the linked trace. Feed responses
keep `source_id` set to the linked trace ID and additionally expose
`original_source_id`, `original_author_user_id`, `original_author_display_name`, and
`original_author_profile_picture_display_url`. Removing the mention, disabling `allows_reshare`,
archiving the original, or blocking either participant makes the reshared post unreadable
immediately. The owner can still archive a stale post after permission has been revoked.

### Extend Trace Timeout
```json
{
  "minutes": 5
}
```

### New Post
```json
{
  "source_trace_id": "uuid|null",
  "title": "string",
  "subtitle": "string|null",
  "content": "string",
  "image_url": "string|null",
  "image_asset_id": "uuid|null",
  "post_type": "idea|ratc|book|curs|quest|oatc|pblm|pcst|natc|rdnt|list|null",
  "interaction_type": "outp|inpt|pblm|wish|null",
  "publishing_date": "datetime|null",
  "status": "draft|published|archived|null",
  "audience_role": "default|restricted|null"
}
```

### New Trace Post
`POST /traces/:id/posts` accepts the same post fields except `source_trace_id` is forced from the path, and these fields are optional:
- `title`
- `subtitle`
- `content`

### New User Post State
```json
{
  "post_id": "uuid"
}
```

### Asset Upload
Multipart form-data:
- first file part is used
- allowed mime types:
  - `image/jpeg`
  - `image/png`
  - `image/webp`
  - `image/gif`
  - `application/pdf`
  - `application/vnd.openxmlformats-officedocument.wordprocessingml.document`
  - `text/plain`

### Trace Attachment Upload
Multipart form-data:
- one file part
- optional text field:
  - `attachment_name`

Trace attachment response:
```json
{
  "attachment": {
    "id": "uuid",
    "trace_id": "uuid",
    "asset_id": "uuid",
    "attachment_name": "string",
    "created_at": "datetime",
    "asset": {
      "id": "uuid",
      "owner_user_id": "uuid",
      "bucket": "string",
      "object_key": "string",
      "mime_type": "string",
      "original_filename": "string",
      "size_bytes": 123,
      "status": "uploading|ready|failed",
      "created_at": "datetime",
      "updated_at": "datetime"
    }
  },
  "signed_url": "string",
  "expires_at": "datetime"
}
```

Asset responses:
```json
{
  "asset": {
    "id": "uuid",
    "owner_user_id": "uuid",
    "bucket": "string",
    "object_key": "string",
    "mime_type": "string",
    "original_filename": "string",
    "size_bytes": 123,
    "status": "uploading|ready|failed",
    "created_at": "datetime",
    "updated_at": "datetime"
  },
  "signed_url": "string",
  "expires_at": "datetime"
}
```

When omitted, they default from the source trace.

### New Journal
```json
{
  "title": "string",
  "subtitle": "string|null",
  "content": "string|null",
  "is_encrypted": "bool|null",
  "journal_type": "meta_journal|work_log_journal|reading_note_journal|null"
}
```

### Update Journal
```json
{
  "title": "string|null",
  "subtitle": "string|null",
  "content": "string|null",
  "is_encrypted": "bool|null",
  "journal_type": "meta_journal|work_log_journal|reading_note_journal|null",
  "status": "draft|published|archived|null"
}
```

### Journal Export
```json
{
  "format": "md|txt|json",
  "include_messages": true
}
```

### All My Traces Export

`GET /me/traces/export?format=md&from=2026-01-01&to=2026-12-31` downloads all traces owned by the
authenticated user, ordered by `interaction_date`; blank draft placeholders are omitted. `format`
is `md` or `txt`; `from` and `to` are optional inclusive `YYYY-MM-DD` filters. The response is a
file attachment rather than JSON. Traces shared with the user are not included.

### New Lens
```json
{
  "processing_state": "out_of_sync|in_sync|null",
  "fork_landscape_id": "uuid|null",
  "target_trace_id": "uuid|null",
  "autoplay": "bool|null"
}
```

### New Analysis
```json
{
  "date": "YYYY-MM-DD|null",
  "user_id": "uuid"
}
```

### New Message
```json
{
  "recipient_user_id": "uuid",
  "landscape_analysis_id": "uuid|null",
  "journal_id": "uuid|null (response only; set by journal message routes)",
  "trace_id": "uuid|null",
  "post_id": "uuid|null",
  "message_type": "general|question|mentor_reply|mentor_feedback|tarot_reading_request|shared_trace_explanation_request|shared_trace_translation_request|journal_feedback_request|null",
  "title": "string|null",
  "content": "string",
  "attachment_type": "string|null",
  "attachment": "json|null",
  "suggested_actions": "array (response only; empty for user-created messages)"
}
```

Processed mentor replies may contain up to two client-side actions:

```json
{
  "suggested_actions": [
    {
      "kind": "mentor_question|tarot_reading",
      "label": "string",
      "content": "string|null"
    }
  ]
}
```

For `mentor_question`, `content` is the proposed follow-up message. For `tarot_reading`, `content`
is null and the client opens the existing tarot flow. Clients should ignore unknown future kinds.

For a reader asking their own service mentor about a trace shared by someone else:

- `shared_trace_explanation_request` requires `trace_id`, accepts an optional `content` request,
  and does not accept an attachment.
- `shared_trace_translation_request` requires `trace_id` and:

```json
{
  "attachment_type": "shared_trace_translation",
  "attachment": { "target_locale": "en" }
}
```

The reader must currently be able to read the trace, through either its published post grants or an
active mention. These requests cannot be used for the reader's own trace; use `question` for that
case. The server checks access again before producing the mentor reply.

### New Post Message
```json
{
  "recipient_user_id": "uuid|null",
  "title": "string|null",
  "content": "string",
  "attachment_type": "string|null",
  "attachment": "json|null"
}
```

### New Journal Grant
```json
{
  "grantee_user_id": "uuid|null",
  "grantee_scope": "all_accepted_followers|all_platform_users|null",
  "access_level": "READ|null"
}
```

### New Post Grant
```json
{
  "grantee_user_id": "uuid|null",
  "grantee_scope": "all_accepted_followers|all_platform_users|null",
  "access_level": "READ|null"
}
```

### User Secure Action Create
```json
{
  "action_type": "password_reset",
  "email": "string|null"
}
```

### User Secure Action Consume
```json
{
  "action_type": "password_reset",
  "token": "string",
  "new_password": "string|null"
}
```

## Public Routes

| Method | Path | Request | Response |
|---|---|---|---|
| GET | `/` | none | `"Ok"` |
| POST | `/users` | `NewUser` | `User` |
| GET | `/sessions` | none | `Session` |
| POST | `/sessions` | login payload | `Session` |
| DELETE | `/sessions` | none | revoked `Session` |
| POST | `/user_secure_actions` | create secure action | `{ "message": "..." }` |
| POST | `/user_secure_actions/consume` | consume secure action | `{ "session": Session }` |

## Authenticated Routes

### Users

| Method | Path | Notes |
|---|---|---|
| GET | `/users` | Paginated user list |
| GET | `/users/suggested?limit=...` | Suggested users, ranked by mutual follows, then recent publishing activity |
| GET | `/users/search?q=...&following_only=true&messageable_only=true&mentionable_only=true` | Accent-insensitive user search with typo-tolerant name/handle matching. By default it includes platform human users (`principal_type = 'HUMAN' AND is_platform_user`) and mentors (`principal_type = 'SERVICE'`, or the `MENTOR` role), hiding human records that are not platform users. `messageable_only` restricts results to mentors or users in an accepted relationship. `mentionable_only` restricts results to human users with an accepted relationship in either direction; it also allows an empty `q` to list candidates. |
| GET | `/users/:id` | Self response includes `roles` |
| PUT | `/users/:id` | Update current user |
| GET | `/users/:id/posts` | Published posts visible to viewer |
| POST | `/users/:id/analysis` | Create analysis |
| GET | `/users/:id/analysis` | Last analysis |
| GET | `/users/:id/lens` | User lenses |
| GET | `/users/:id/traces` | User traces |
| GET | `/users/:id/journals` | User journals |
| GET | `/users/:id/heatmaps` | User heatmap |

### Blocks

| Method | Path | Notes |
|---|---|---|
| GET | `/me/blocks` | Paginated list of users blocked by the current user |
| PUT | `/me/blocks/:user_id` | Idempotently block a user and remove follow relationships in both directions |
| DELETE | `/me/blocks/:user_id` | Idempotently unblock a user; it does not restore follows |

A block in either direction hides users from user lists, search, and suggestions; prevents follow
requests, direct sharing, and messages; and overrides authenticated post, journal, and album access.
Blocked resources respond as unavailable. Anonymous public share links are unchanged.

### Published-trace notification emails

After publication, the server attempts push notifications first. At least one successful FCM send
for a recipient suppresses that publication's instant email and next-day digest entry. Merely
having a token does not suppress email: absent targets and failed sends (including APNs credential
errors) fall back to the recipient's existing `shared_journal_activity_email_mode`:
`instant`, `daily_digest`, or `off`. FCM success means provider acceptance, not confirmed display.
Successful sends are persisted per publication and recipient. Mention emails keep their separate
notification behavior.

Self user reads expose `shared_journal_weekly_digest_enabled`; update it through `PATCH /users/:id`:

```json
{ "shared_journal_weekly_digest_enabled": false }
```

The migration enables weekly recaps for existing users accepting shared-journal emails, and
disables them for users whose mode is `off`. New accounts use the same default rule. Setting
`shared_journal_activity_email_mode` to `off` also suppresses weekly recaps, regardless of the
weekly setting.

The existing internal `POST /generate_shared_journal_daily_digests` cron generates both daily
and weekly emails; authentication and response shape remain unchanged. Weekly recaps are due
Monday at 10:00 in the user's timezone, covering the previous Monday through Sunday. A missed
Monday run can catch up later in that week. Only currently accessible, unread shared publications
are included (up to eight previews), even if they already received a push. Empty recaps send no
email. Daily and weekly generation have distinct persisted uniqueness keys, so repeated cron calls
do not enqueue duplicates. Queued recaps use the existing pending-email processor.

### Mentors

| Method | Path | Notes |
|---|---|---|
| GET | `/mentors` | Mentor users |

### Admin

| Method | Path | Notes |
|---|---|---|
| GET | `/admin/analytics/summary` | Fast current platform volumes and health; admin only |
| GET | `/admin/analytics/platform_series` | Requested platform time series; admin only |
| GET | `/admin/analytics/users` | Lightweight paginated analytics user summaries; admin only |
| GET | `/admin/analytics/users/:id/series` | Requested time series for one platform user; admin only |
| GET | `/admin/analytics/platform_overview` | Legacy eager platform overview; admin only |
| GET | `/admin/analytics/recent_activity` | Admin only |
| GET | `/admin/users/:id/llm_costs` | Estimated LLM costs for one user, aggregated by model |
| GET | `/admin/service_users` | Admin only |
| POST | `/admin/service_users` | Admin only |
| GET | `/admin/service_users/:id` | Admin only |
| PUT | `/admin/service_users/:id` | Admin only |

The lazy analytics routes compute directly from current source tables; they do not read persisted
aggregate records. Date ranges are inclusive, default to the latest 30 days, and cannot exceed 366
days.

`GET /admin/analytics/summary` returns independently loadable current figures:

```json
{
  "as_of": "2026-09-21T18:30:00Z",
  "current_volumes": {
    "users": 142,
    "active_writers_30d": 38,
    "active_readers_30d": 61
  },
  "current_health": {
    "failed_lenses_count": 2,
    "failed_analyses_count": 1,
    "onboarded_users_without_mentor_count": 4
  }
}
```

`GET /admin/analytics/platform_series` accepts optional `from` and `to` dates plus repeated
`metric` parameters. If no metric is provided it defaults to `users`, `active_writers_30d`, and
`active_readers_30d`. Supported metrics are `users`, `written_traces`, `published_posts`,
`followed_journal_opened`, `feed_visited`, `feed_engaged_30s`, `post_opened`,
`active_writers_30d`, `active_writers_14d`, `active_readers_30d`, and `active_readers_7d`.

```json
{
  "from": "2026-08-23",
  "to": "2026-09-21",
  "series": [
    {
      "metric": "users",
      "points": [{ "date": "2026-08-23", "count": 120 }]
    }
  ]
}
```

`GET /admin/analytics/users` accepts pagination, optional inclusive `from` and `to`, and
`sort=last_activity_desc|written_traces_desc` (default `last_activity_desc`). Its items contain
user metadata and `written_traces_count` for the requested range, but no daily heatmap.

`GET /admin/analytics/users/:id/series` accepts the same date range and repeated `metric`
parameters. It defaults to `written_traces`. Supported metrics are `written_traces`,
`created_elements`, `created_landmarks`, `generated_mentor_feedback`, `home_visited`,
`history_visited`, `journal_opened`, `followed_journal_opened`, `post_opened`, `feedback_opened`,
and `summary_opened`. It returns the same `series[].points[]` representation as the platform route,
plus `user_id`.

`GET /admin/users/:id/llm_costs` accepts optional inclusive `created_at_from` and `created_at_to`
datetime filters. Analysis calls are attributed to the analysis owner; message calls are attributed
to the recipient of the generated AI message.

```json
{
  "user_id": "uuid",
  "created_at_from": "datetime|null",
  "created_at_to": "datetime|null",
  "currency": "USD",
  "total": {
    "call_count": 12,
    "input_tokens_used": 120000,
    "cached_input_tokens_used": 20000,
    "reasoning_tokens_used": 3000,
    "output_tokens_used": 10000,
    "estimated_cost": 0.34
  },
  "by_model": [
    {
      "model": "gpt-5.6-terra",
      "call_count": 12,
      "input_tokens_used": 120000,
      "cached_input_tokens_used": 20000,
      "reasoning_tokens_used": 3000,
      "output_tokens_used": 10000,
      "estimated_cost": 0.34
    }
  ]
}
```

### Traces

| Method | Path | Notes |
|---|---|---|
| GET | `/traces/drafts` | Current user non-empty draft `USER_TRACE`s, ordered by `updated_at desc` |
| GET | `/traces/:id` | Owner-only |
| PUT | `/traces/:id` | Full update |
| PATCH | `/traces/:id` | Partial update |
| POST | `/traces/:id/extend_timeout` | Owner-only, draft `USER_TRACE` only, `minutes` must be `> 0` |
| GET | `/traces/:id/attachments` | Owner-only trace attachments |
| POST | `/traces/:id/attachments` | Owner-only upload attachment to draft trace |
| DELETE | `/traces/:trace_id/attachments/:attachment_id` | Owner-only remove attachment from draft trace |
| GET | `/traces/:id/posts` | Owner-only, paginated related posts |
| POST | `/traces/:id/posts` | Owner-only create related post |
| GET | `/traces/:id/analysis` | Returns analysis or `null` with `200` |
| GET | `/traces/search?q=...` | Accent-insensitive full-text search; also tolerates small typos in trace titles |
| GET | `/traces/:id/messages` | Owner-only trace conversation |
| POST | `/traces/:id/messages` | Owner-only trace conversation |

### Trace complements

Complements are finalized `trace_complement` traces used as private post-scriptums. They have no
`journal_id`, point to their parent through `parent_trace_id`, and are excluded from feeds, search,
journal timelines, exports, and analysis. Every complement has a restricted published post and an
explicit `audience_mode`: `independent` uses that post's grants, while `parent` dynamically follows
the parent trace's current readable audience.

| Method | Path | Notes |
|---|---|---|
| POST | `/traces/:parent_id/complements` | Parent owner, or an actively mentioned user; creates the trace, restricted published post, and initial grants atomically |
| GET | `/traces/:parent_id/complements?limit=20&offset=0` | Requires parent read access; returns only complements whose effective audience the caller belongs to, oldest first |

`POST /traces/:parent_id/complements` accepts:

```json
{
  "title": "Optional title",
  "subtitle": "Optional subtitle",
  "content": "A later thought.",
  "audience_mode": "independent",
  "grantee_user_ids": ["uuid"]
}
```

`audience_mode` defaults to `independent`. In that mode, `grantee_user_ids` may be empty for an
owner-only complement, and further audience changes use the existing `/posts/:id/grants` routes.
Each direct grantee must meet the same accepted-follower and block checks as a normal post grant.
In `parent` mode, `grantee_user_ids` must be empty and direct grants are rejected: readability is
re-evaluated from the parent trace on every access, so new grants, revocations and blocks affecting
the parent apply immediately. The parent must be a finalized user trace.

The parent owner may use either audience mode. An actively mentioned user may also create a
complement on that trace: it is authored and owned by that user, but the server requires
`"audience_mode": "parent"` and rejects any `grantee_user_ids`. They must still be actively
mentioned and able to read the parent when creating it; removing the mention prevents new
complements but does not remove existing ones. The parent owner receives a
`trace_complement_created` push notification with the parent, complement and author IDs. The
response contains `trace`, `post`, and `grants`.

**Trace timeout rules**
- `timeout_at` is optional and only meaningful on draft `USER_TRACE`s
- returned traces also include `timeout_start_at: datetime|null`
- `timeout_start_at` is backend-managed and is set automatically the first time a timeout is activated
- if set, it must be in the future and no more than 8 hours ahead
- expired draft traces are lazily auto-finalized on trace reads/writes and draft-list reads

### Posts

| Method | Path | Notes |
|---|---|---|
| GET | `/posts/drafts` | Current user draft posts, ordered by `updated_at desc` |
| GET | `/posts` | Paginated shared feed |
| POST | `/posts` | Create post |
| GET | `/posts/:id` | Owner can see any status, others only published + granted |
| GET | `/posts/:id/attachments` | List attachments inherited from the source trace |
| PUT | `/posts/:id` | Update post |
| GET | `/posts/:id/messages` | Post conversation |
| POST | `/posts/:id/messages` | Post conversation |
| GET | `/posts/:id/grants` | Owner-only |
| POST | `/posts/:id/grants` | Owner-only |
| DELETE | `/posts/:post_id/grants/:grant_id` | Owner-only revoke |
| GET | `/posts/users/:id` | Same as `/users/:id/posts` |

### Assets

| Method | Path | Notes |
|---|---|---|
| POST | `/assets` | Upload image, PDF, docx or txt asset via multipart |
| GET | `/assets/:id/url` | Signed read URL for an asset the current user can read |

### User Post States

| Method | Path | Notes |
|---|---|---|
| POST | `/user_post_states` | Auth required, create or update seen state for a post |

**Posts filters**
- `interaction_type` repeated
- `post_type` repeated
- `resource_type`
- `is_external`
- `user_id`
- `journal_id`
- `status`
- `seen`
- `limit`

Examples:
```http
GET /posts?interaction_type=inpt&interaction_type=outp
GET /posts?post_type=idea&post_type=book
GET /posts?status=published
```

Notes:
- `GET /posts` defaults to `status=published`
- post visibility uses post grants
- if a viewer can see both a broad and a specific post for the same `source_trace_id`, the more specific one wins

### Journals

| Method | Path | Notes |
|---|---|---|
| POST | `/journals` | Create journal |
| GET | `/journals/shared` | Journals readable through grants |
| GET | `/journals/shared/recent` | Ordered by latest visible shared post for current user |
| GET | `/journals/:id/draft` | Current draft trace for journal |
| POST | `/journals/:id/draft` | Create or get draft trace |
| GET | `/journals/:id` | Read journal |
| PUT | `/journals/:id` | Update journal |
| POST | `/journals/:id/exports` | Export journal |
| GET | `/journals/:id/messages` | Paginated owner-only journal mentor conversation |
| POST | `/journals/:id/messages` | Ask a service mentor for feedback about the full journal |
| GET | `/journals/:id/grants` | List grants |
| POST | `/journals/:id/grants` | Create/reactivate grant |
| DELETE | `/journals/:journal_id/grants/:grant_id` | Revoke grant |
| GET | `/journals/:id/posts` | Posts related to the journal and visible to viewer |
| GET | `/journals/:id/traces` | Journal traces |
| POST | `/journals/:id/imports` | Import content into journal |

`POST /journals/:id/messages` accepts:

```json
{
  "recipient_user_id": "mentor-uuid",
  "reply_to_message_id": "message-uuid|null",
  "title": "string|null",
  "content": "What patterns do you notice in this journal?"
}
```

The endpoint is owner-only and returns `question_message` plus a pending `mentor_reply`. The journal
must be active and unencrypted. The mentor receives every non-empty draft or finalized trace in the
journal, excluding archived traces, ordered by `interaction_date` and then `created_at`. Ownership,
journal state, and encryption are checked again when the asynchronous reply runs.

**Journal grant rules**
- Exactly one of `grantee_user_id` or `grantee_scope` must be set
- Direct user grants are limited to accepted followers
- `all_platform_users` is admin-only
- Creating/reactivating a direct user journal grant sends one journal-level email

### Relationships

| Method | Path | Notes |
|---|---|---|
| GET | `/relationships/followers` | Paginated followers |
| GET | `/relationships/following` | Paginated following |
| GET | `/relationships/requests/incoming` | Paginated incoming requests |
| GET | `/relationships/requests/outgoing` | Paginated outgoing requests |
| GET | `/relationships` | Relationship list |
| POST | `/relationships` | Create relationship/request |
| PUT | `/relationships/:id` | Update relationship |

### Transcriptions

| Method | Path | Notes |
|---|---|---|
| POST | `/transcriptions` | Multipart audio upload |

### Analysis

| Method | Path | Notes |
|---|---|---|
| POST | `/analysis` | Create analysis |
| GET | `/analysis/:id` | Get analysis |
| DELETE | `/analysis/:id` | Delete analysis |
| GET | `/analysis/:id/summaries` | Analysis summaries |
| POST | `/analysis/:id/summaries` | Create summary |
| GET | `/analysis/:id/landmarks` | Landmarks with sort options |
| GET | `/analysis/:id/elements` | Analysis elements |
| GET | `/analysis/:id/traces` | Analysis traces |
| GET | `/analysis/:id/trace_mirrors` | Analysis trace mirrors |
| GET | `/analysis/:id/parents` | Parent analyses |
| GET | `/analysis/:id/messages` | Analysis messages |
| GET | `/analysis/:id/feedback` | Latest mentor feedback or `null` |
| GET | `/analysis/:id/llm_calls` | Paginated analysis LLM calls |

**Analysis landmarks query params**
- `kind=all|mentioned|context`
- `order_by=related_elements_count|last_related_element_at|created_at`
- `order=asc|desc`

Default sort:
- `order_by=related_elements_count`
- `order=desc`

### Analysis Summaries

| Method | Path | Notes |
|---|---|---|
| GET | `/analysis_summaries/:id` | Read summary |
| PUT | `/analysis_summaries/:id` | Update summary |

### Elements

| Method | Path | Notes |
|---|---|---|
| GET | `/elements` | Paginated filtered elements |
| GET | `/elements/:id/landmarks` | Element landmarks |
| GET | `/elements/:id/relations` | Element relations |

**Elements filters**
- `element_type` repeated
- `element_subtype` repeated
- `status` repeated
- `interaction_date_from`
- `interaction_date_to`
- `created_at_from`
- `created_at_to`

Example:
```http
GET /elements?element_type=transaction&status=intended
GET /elements?status=in_progress&status=intended
```

### Landmarks

| Method | Path | Notes |
|---|---|---|
| GET | `/landmarks/:id` | Landmark detail |

### Lens

| Method | Path | Notes |
|---|---|---|
| POST | `/lens` | Create lens |
| GET | `/lens/:id/analysis` | Lens analyses |
| GET | `/lens/:id/aggregates/week_events` | Weekly aggregates |
| POST | `/lens/:id/retry` | Retry lens processing |
| PUT | `/lens/:id` | Update lens |
| DELETE | `/lens/:id` | Delete lens |

Weekly recaps are planned only for weeks containing at least one eligible finalized user or
workspace trace. Once the user-local weekly period has ended and all covered traces have been
analyzed, the server generates both a `PERIOD_RECAP` summary and one `MENTOR_FEEDBACK` message.
Encrypted, archived, and draft traces are excluded. The feedback is delivered as an FCM message
notification when at least one active token succeeds; otherwise an email is sent when mentor
feedback email is enabled for the user.

Weekly outputs use the existing analysis contracts:

```http
GET /lens/:id/analysis?landscape_analysis_type=weekly_recap
GET /analysis/:analysis_id/summaries
GET /analysis/:analysis_id/feedback
```

**Lens analysis filters**
- `landscape_analysis_type` repeated

Example:
```http
GET /lens/:id/analysis?landscape_analysis_type=daily_recap&landscape_analysis_type=weekly_recap
```

### LLM Calls

| Method | Path | Notes |
|---|---|---|
| GET | `/llm_calls` | Paginated current-user LLM calls |
| GET | `/llm_calls/:id` | Single LLM call |

**LLM call filters**
- `created_at_from`
- `created_at_to`

LLM calls may be associated with an `analysis_id`, `message_id`, and/or an attributed `user_id`.
Message-associated calls are visible through these endpoints to either participant of the linked
message; user-attributed calls (including WAL compilations) are visible to that user. Their usage
fields are populated from the provider response:

```json
{
  "input_tokens_used": 12000,
  "cached_input_tokens_used": 2000,
  "reasoning_tokens_used": 300,
  "output_tokens_used": 800,
  "price": 0.03,
  "currency": "USD"
}
```

`reasoning_tokens_used` is a breakdown of `output_tokens_used`, not an additional token count.
`price` is an application-computed estimate based on the stored model pricing map, not an invoice
amount. Unknown models retain a zero estimate and emit a server warning.

### Messages

| Method | Path | Notes |
|---|---|---|
| GET | `/messages` | Paginated current-user messages |
| POST | `/messages` | Create message |
| GET | `/messages/:id` | Read one message |
| PUT | `/messages/:id` | Update message |
| PATCH | `/messages/:id/seen` | Mark as seen |

**Message query params**
- `landscape_analysis_id`
- `received_only`
- `unread_only`
- pagination

Message creation payloads accept an optional `reply_to_message_id` on `POST /messages`,
`POST /traces/:id/messages`, `POST /posts/:id/messages`, and `POST /journals/:id/messages`.
The referenced message must be processed and belong to the same two-user conversation. A reply
inherits the referenced message's analysis, trace, post, and journal context. When the referenced
message has a trace, the trace's journal is also linked automatically. Explicit context IDs must
match the referenced message; conflicting IDs return `400`.

### Trace Mirrors

| Method | Path | Notes |
|---|---|---|
| GET | `/trace_mirrors` | Current user trace mirrors |
| GET | `/trace_mirrors/:id` | Trace mirror detail |
| GET | `/trace_mirrors/:id/references` | Trace mirror references |
| GET | `/trace_mirrors/landscape/:landscape_id` | By landscape |
| GET | `/trace_mirrors/trace/:trace_id` | By trace |

## Current Sharing / Publication Semantics

## Flux / WAL

Flux is backed by one private WAL per user-local calendar day. WAL days are created lazily and are
never included in normal user responses. The raw input is append-only; AI-generated views are
disposable projections. The internal `context` field is reserved for a later refinement and is not
currently read, modified, or returned by the API.

| Method | Path | Body | Response |
|---|---|---|---|
| GET | `/me/wal` | — | Today's `{ "id", "date", "content" }` |
| POST | `/me/wal` | `{ "content": "..." }` | Today's `{ "id", "date", "content" }` |
| GET | `/me/wals?limit=20&offset=0` | — | Paginated WAL days, newest date first |
| GET | `/me/wals/:wal_day_id` | — | One owned WAL with its entries, cached compiled views, and persisted carryover |
| GET | `/me/wal/compilation` | — | Both cached compilation views |
| POST | `/me/wal/compilation` | — | Both regenerated compilation views |
| GET | `/me/wal/carryover` | — | Persisted carryover proposal from yesterday to today |
| POST | `/me/wal/carryover/:projection_id/apply` | `{ "item_ids": ["..."] }` | Today's WAL after appending the selected proposals |
| POST | `/me/wal/carryover/:projection_id/resolution` | `{ "resolution": "performed|dismissed" }` | Close today's carryover without repeatedly suggesting it |

`POST /me/wal` appends one non-empty entry to today's WAL, adding exactly one newline when the
existing input does not already end in one. `PUT /me/wal` is not supported. `GET` and `POST`
responses retain the aggregate `content` field and add stable raw entries:

```json
{
  "id": "5cbe0459-8cc5-45b1-bb50-77ecf0defb10",
  "date": "2026-09-22",
  "content": "Buy coffee\nRead about Simondon",
  "entries": [
    {
      "id": "b2a4dacd-c0aa-4d71-b790-ee4e88adad40",
      "position": 0,
      "content": "Buy coffee",
      "created_at": "2026-09-22T08:30:00"
    }
  ]
}
```

To display a previous day, use the `id` returned by `GET /me/wals`:

```http
GET /me/wals/5cbe0459-8cc5-45b1-bb50-77ecf0defb10
```

```json
{
  "wal": {
    "id": "5cbe0459-8cc5-45b1-bb50-77ecf0defb10",
    "date": "2026-09-21",
    "content": "Buy coffee",
    "entries": []
  },
  "compilation": {
    "operational": null,
    "thematic": null,
    "operational_projection": null,
    "thematic_projection": null,
    "automation": {
      "status": "ready",
      "input_revision": 1,
      "scheduled_for": null,
      "processing_revision": null,
      "started_at": null,
      "last_error": null
    }
  },
  "carryover": null
}
```

`compilation` has the same contract as `GET /me/wal/compilation`. `carryover` has the same ready,
failed, stale, or processing projection contract as `GET /me/wal/carryover`, and is `null` when no
carryover projection was persisted for that day. This historical route never creates a WAL, starts
an LLM call, retries a projection, or applies carryover items. A WAL belonging to another user is
returned as `404`.

Appending marks the current structured operational and thematic projections stale, clears the
legacy Markdown cache, and schedules an automatic compilation for one minute later. Each later
append moves that deadline forward by one minute. A compilation is a single LLM call which produces
both views together. `POST /me/wal/compilation` remains available as a force-now operation. The
response remains backward compatible and adds `operational_projection`, `thematic_projection`, and
the server-side `automation` state:

```json
{
  "operational": {
    "content": "## To do\n...",
    "compiled_at": "2026-09-19T12:00:00"
  },
  "thematic": null,
  "operational_projection": {
    "id": "93292371-d38e-4683-9e82-eab5fcc0b319",
    "status": "ready",
    "source_revision": 2,
    "schema_version": 1,
    "prompt_version": "structured-v1",
    "content": {
      "schema_version": 1,
      "sections": [
        {
          "key": "small_clear_todos",
          "label": "Small and clear todos",
          "items": [
            {
              "id": "f019c973-9568-4304-a803-413ccaf20d95",
              "title": "Buy groceries",
              "content": "Buy coffee and fruit.",
              "status": "open",
              "source_entry_ids": ["b2a4dacd-c0aa-4d71-b790-ee4e88adad40"]
            }
          ]
        }
      ]
    },
    "generated_at": "2026-09-22T08:31:00",
    "is_stale": false
  },
  "thematic_projection": null,
  "automation": {
    "status": "ready",
    "input_revision": 2,
    "scheduled_for": null,
    "processing_revision": null,
    "started_at": null,
    "last_error": null
  }
}
```

An empty WAL cannot be compiled (`400`). If the WAL changes while a compilation is running, the
result is intentionally discarded; the newer revision remains scheduled. A manual request receives
`409`, while a superseded background result is only logged. `automation.status` is one of `empty`,
`scheduled`, `processing`, `ready`, `failed`, or `idle`. Structured items can group several raw
entries through `source_entry_ids`. Only the latest operational and thematic projections are
retained.

After a current revision is saved, the server sends a non-visible FCM data event to the user's
mobile devices. The mobile app should refresh `GET /me/wal/compilation` when it receives it and must
not create a local notification:

```json
{
  "event_type": "wal_compilation_ready",
  "wal_day_id": "5cbe0459-8cc5-45b1-bb50-77ecf0defb10",
  "wal_date": "2026-09-22",
  "source_revision": "2",
  "generated_at": "1789912260000"
}
```

FCM data values are strings. Events for the same WAL use one collapse key. Silent delivery is a
refresh hint rather than a guarantee, so the app must still fetch the cached compilation when the
Flux screen opens or resumes.

The server prepares a next-day carryover asynchronously, based on each user's local calendar date.
`GET /me/wal/carryover` performs no LLM call, so it is suitable for the app-opening path. Its
`status` is one of `not_applicable`, `pending`, `processing`, `ready`, `failed`,
`skipped_ai_disabled`, or `stale`. A ready response has this shape:

```json
{
  "projection_id": "1b878820-daa6-4623-905b-ac67dd760a9d",
  "source_date": "2026-09-21",
  "target_date": "2026-09-22",
  "status": "ready",
  "resolution": "pending",
  "resolved_at": null,
  "should_suggest": true,
  "items": [
    {
      "id": "3b566133-8fd6-49a0-8d75-67ee0fda618e",
      "title": "Buy groceries",
      "content": "Buy coffee and fruit.",
      "assessment": "likely_open",
      "reason": "No later entry marks this as completed.",
      "selected_by_default": true,
      "source_entry_ids": ["b2a4dacd-c0aa-4d71-b790-ee4e88adad40"],
      "application": { "status": "pending", "target_entry_id": null }
    }
  ],
  "error_message": null
}
```

Assessments are `explicit_for_today`, `likely_open`, `uncertain`, or `probably_closed`. The client
chooses the item IDs to apply; nothing is carried automatically. Applying is transactional and
idempotent for already accepted items. Accepted items report `application.status = "accepted"`
and their new `target_entry_id` on subsequent reads. Applying at least one item also sets the
projection-level `resolution` to `performed`. The client should only present the carryover prompt
when `should_suggest` is `true`.

To close the proposal without copying an item, call
`POST /me/wal/carryover/:projection_id/resolution` with either `performed` (the user handled it
elsewhere) or `dismissed`. Resolution is idempotent but cannot be changed to a different final
value. Resolved responses preserve their items for history and return `should_suggest=false`.
AI-disabled users receive
`skipped_ai_disabled` and no background model call is made.

## Handwritten trace transcription

Source photos belong to a draft trace through `POST /traces/:trace_id/source_assets` and `GET /traces/:trace_id/source_assets`.

Individual trace reads and trace collections (`/traces`, `/traces/drafts`, `/me/traces`, and
`/journals/:id/traces`) include an ordered `source_assets` array. It is empty when no photos are
attached. Linked trace responses expose the original trace's photos; the association's `trace_id`
identifies that original trace. Collection metadata is hydrated in one joined query for the page.

```json
{
  "source_assets": [
    {
      "id": "source-association-uuid",
      "trace_id": "original-trace-uuid",
      "asset_id": "asset-uuid",
      "position": 0,
      "created_at": "datetime",
      "image_width": 1600,
      "image_height": 2400,
      "original_filename": "page.jpg",
      "mime_type": "image/jpeg"
    }
  ]
}
```

`GET /traces/:trace_id/source_assets` is also available to current trace readers and resolves linked
traces to their original source. Photos follow trace readability, including mentions, sharing,
revocations and blocks. When opening the gallery, request `GET /assets/:asset_id/url` to get
`{ "public_url": null, "url": "temporary-signed-url", "expires_at": "datetime" }`.
Trace hydration does not generate signed URLs. Previously issued URLs remain valid until expiry.
Uploading, reordering and removing photos remain owner-only; uploads require a draft trace.
Sharing a trace now also exposes its full source photos, which may include text omitted from the
transcription.

- `POST /traces/:trace_id/transcription_jobs` starts a job. Optional body: `{ "pipeline": "gpt4_google_luna" }`.
- `GET /traces/:trace_id/transcription_jobs` returns every job for the trace, newest first.
- `GET /traces/:trace_id/transcription_jobs/:job_id` returns status, the canonical text, challenges, and estimated cost.
- `POST /traces/:trace_id/transcription_jobs/:job_id/confirm` accepts `{ "expected_version_integer": 3, "content": "...", "title": "...", "interaction_date": "..." }` and updates the same draft trace using optimistic versioning.

Jobs snapshot the ordered source asset IDs. Only draft traces can receive source assets or start transcription jobs.

The `gpt4_google_luna` pipeline uses GPT-4.1 vision as the canonical transcription, Google Document AI as an independent OCR/confidence source, and GPT-5.6 Luna without images to produce review challenges. Provider failures are terminal for the job; automatic retries are not currently performed.

- Finalizing a trace in a shared journal creates one default draft post server-side when needed
- Posts are the sharing objects; shared readers should consume posts, not raw traces
- `audience_role`:
  - `default`
  - `restricted`
- Default posts inherit journal grants when created
- Manual post-grant editing is blocked on `default` posts
- Post publication notifications are sent on post publication, not trace finalization

## Enum Style Notes

- `grantee_scope` is lowercase in API payloads:
  - `all_accepted_followers`
  - `all_platform_users`
- grant `access_level` and `status` remain uppercase in API payloads:
  - `READ`
  - `ACTIVE`
  - `REVOKED`

## Removed / Legacy Notes

This quick doc no longer documents the old `/resources`, `/interactions`, `/thought_input_usages`, or `/link_preview` API shapes because they are not part of the current router contract reflected here.
