# Automatic album cards in the feed

`GET /posts/feed?limit=20&offset=0` merges readable trace/document publications
with automatic album cards before sorting and pagination. Albums must be
published, non-archived, not owned by the viewer, and readable under the existing
album rule (at least one readable child publication). No backing album post or
album-post grant is required. This does not grant access to additional traces.

Every item now has `feed_date`. For posts it is `publishing_date`, falling back
to post creation date. For album cards it is the album creation date. Updates
do not bump an album. Stable tie-breakers make pagination deterministic.

Album cards reuse the common feed response:

```json
{
  "post_id": null,
  "source_kind": "album",
  "source_id": "album-uuid",
  "owner_user_id": "owner-uuid",
  "owner_display_name": "Mathieu",
  "status": "published",
  "publishing_date": null,
  "feed_date": "2026-10-11T08:00:00",
  "title": "Summer memories",
  "subtitle": "A few moments worth keeping",
  "content": "",
  "cover_image_asset_id": null,
  "journal_id": null,
  "journal_title": null,
  "created_at": "2026-10-11T08:00:00",
  "updated_at": "2026-10-12T14:00:00"
}
```

The wrapper remains `{items, total, limit, offset}`. `total` counts the merged
collection. Album posts are excluded so each album appears only once.
`seen=true` and `seen=false` requests omit albums entirely, and unread counts
exclude both automatic cards and backing album posts. No seen state is created
for album cards, and this change sends no notifications.

Clients must accept nullable `post_id`, use a stable identity such as
`source_kind + ':' + source_id`, display `feed_date`, and open albums by
`source_id`. Never call post seen/report/chat actions for a card with no post.
Fetch album contents separately; only readable items are returned. Cover asset
access now also accepts existing album-read permission while preserving the
previous independent published-album-post access path.

No database migration is needed. Update mobile parsing before releasing the
backend response: older mobile builds assume `post_id` is a non-null string.
