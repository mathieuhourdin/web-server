# Personal mixed feed

`GET /me/feed?limit=20&offset=0` requires authentication. There is no user-ID
parameter: it always returns the authenticated user's own content.

It combines finalized ordinary `USER_TRACE` records (including private traces
with no post) and all non-archived albums, including private and empty albums.
Draft/archived traces, complements, technical traces and other users' records
are excluded. Documents are not included in this first personal-feed version.

Uses the shared feed-item shape and standard `{items, total, limit, offset}`
wrapper. Every item has `source_kind`, `source_id`, and `feed_date`:

- Owned traces use finalization time; historical null finalization timestamps
  fall back to interaction time, then creation time. A later publication does
  not move a trace's position.
- Albums use their creation time; edits do not move their position.

The collection is merged before sorting/pagination, with deterministic
tie-breakers. Limit defaults to 20 (maximum 100); offset defaults to 0.

`post_id` is nullable. Trace cards carry the author's own post ID when one
exists, never a different user's publication. Album cards always have null
`post_id` and null `publishing_date`. `status` remains a publication/display
state, not trace finalization status: traces without a post use `draft`; private
albums use `draft`, published albums use `published`. All included traces are
nevertheless finalized. Read full source metadata through `/traces/:id` or
`/albums/:id` when needed.

There is no seen/unseen filter or tracking on this endpoint. It does not change
unread counts. The existing expired-draft finalization-on-read behavior is
preserved, as on `/me/traces`.

`GET /me/traces` is unchanged and still returns trace objects only. Clients must
explicitly switch their personal-feed loader to `/me/feed` and render mixed
cards with nullable post IDs. No database migration is needed.
