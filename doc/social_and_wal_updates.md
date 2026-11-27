# Reader access, plumes and WAL scheduling

## Reader access audit

`GET /me/audience/:user_id/traces?limit=20&offset=0`

Authenticated owner-facing audit: returns only the caller's finalized ordinary
traces that the specified user can currently read, across all journals. Uses
effective publication access and active mentions, respecting blocks, encryption
and demo isolation. The target need not still be a follower.

Standard paginated envelope: `items` (trace objects), `total`, `limit`, `offset`.
Sorted by `finalized_at` descending, with a stable ID tie-breaker. `total` remains
accurate on empty/out-of-range pages. Personal metadata is for the caller, never
the inspected reader. The existing journal-specific endpoint is unchanged.

## Sharing reach on trace detail

`GET /traces/:id` adds a nullable, top-level `sharing_reach` field for display
only. It is computed after normal read authorization. Feed and journal list
responses do not carry it.

- `small_circle`: 1–5 current eligible readers.
- `limited`: more than 5 eligible readers, but no more than one third of the
  author's accepted followers.
- `null`: no badge, including authors with fewer than 20 accepted followers,
  the author viewing their own trace, or traces shared more broadly.

The calculation applies to finalized, unencrypted ordinary traces with an
author-owned social publication. Active grants and mentions are deduplicated,
including non-followers with access. Blocked readers and ineffective grants do
not count. Active broad grants, applicable external links, enabled channel
publications, and secondary live social publications suppress the badge. Only
the category is returned, never audience counts or identities from this
calculation. The badge is not a promise of confidentiality or a seen count.

## Reshare permission notifications

When an active mention gains `allows_reshare` on finalized, unencrypted
ordinary writing, that reader is notified, even if the author has not
published the trace to their own audience. A grant on a draft takes effect
at finalization. Saving an already-active grant or revoking it sends no
notice; a later regrant can send a new notice. If a new mention includes
reshare permission, the grant notice replaces the ordinary mention notice.
This is a targeted permission-change notice, separate from a post's
publication notifications.

The mobile push uses `event_type: "trace_mention"`, `mention_action:
"reshare_granted"`, `trace_id`, `author_user_id`, `author_display_name`
and optional `author_avatar_url`. Tap routing is the same as for a mention.
Clients use `mention_action` to display the grant-specific copy. If no
mobile push succeeds, the server falls back to email for readers who
allow instant shared-journal emails. Neither payload includes the trace
title or an excerpt.

## Plumes

- `PUT /traces/:id/plume`: give a plume, no body. Requires current read access to
  someone else's finalized trace. Repeating the request does not add another.
- `DELETE /traces/:id/plume`: retract your own plume. Remains possible after
  losing access; in that case the response does not reveal the current count.
- `GET /traces/:id/plumes?limit=20&offset=0`: author-only paginated list of public
  user profiles, newest plume first. Counts remain correct beyond the last page.

PUT and DELETE return `{ "plume_count": 3, "plumed_by_me": true }` (DELETE returns
false). These same two fields are included on authenticated trace reads, journal
and search collections, feeds, album trace items and writing-thread traces.
Hydration is batched, not a query per trace. Non-trace feed cards use zero/false.
Plumes belong to the source trace, independently of its posts. They grant no
access; revocation does not erase a past plume.

### Push notification

A newly inserted plume sends a best-effort mobile push to the trace author.
Repeated PUTs and removals do not notify. Removing and re-adding a plume sends
a new notification. No email fallback. Blocked pairs and demo recipients are
excluded using the existing notification protections.

FCM data values are strings:

```json
{
  "event_type": "trace_plume_received",
  "event": "trace_plume_received",
  "trace_id": "trace-uuid",
  "actor_user_id": "reader-uuid",
  "actor_display_name": "Mathieu",
  "actor_avatar_url": "https://...",
  "trace_title": "Une promenade",
  "url": "https://app.hupo.fr/traces/trace-uuid"
}
```

`event_type` is the standard routing key; `event` is an equivalent alias.
`actor_avatar_url` is omitted when unavailable and supports signed avatar URLs.
The title is `Mathieu vous a laissé une plume`; the body is the trace title or
`Sur votre trace` when untitled. iOS uses the trace ID for `thread-id` and the
existing `mutable-content: 1` payload. Clients should handle this event and open
the provided trace link; Android uses the existing data-message notification path.

## Explicit audience membership only

Accepting a follow or creating/updating a shared journal no longer creates an
audience or adds members to one. Existing audiences, members, grants and pending
reviews are untouched. Journal default audiences remain supported, but their
membership is managed explicitly through the audience API. No new opt-in
auto-enrollment option is introduced.

## WAL debounce

Automatic compilation is due five minutes after the latest appended entry.
Each append, including carryover application, pushes the deadline back by five
minutes. The existing server worker executes due work with database claims,
leases, revision checks and AI-consent guards. This is an inactivity debounce,
not a periodic call every five minutes; it incurs no compilation call per save.
Manual POST /me/wal/compilation still requests immediate compilation.

GET/POST /me/wal and WAL collection objects now include `automation`, also
present in compilation responses:

```json
{"status":"scheduled","input_revision":12,"scheduled_for":"2026-10-19T10:35:00",
 "processing_revision":null,"started_at":null,"last_error":null}
```

Timestamps follow existing UTC timestamp conventions. `scheduled_for` is the
earliest eligible time, not a guaranteed start time. Append responses contain the
rescheduled deadline. Previous compilations stay visible while waiting; structured
views expose `is_stale: true` and their `source_revision`. Clients should not clear
these views or trigger automatic compilation on every edit.

## Email links

New publication, mention and daily/weekly reading-recap emails use the common
web/mobile `/traces/:id` link. Access checks still apply when opened. Existing
queued emails are not rewritten; conversation/journal-access links are unchanged.
