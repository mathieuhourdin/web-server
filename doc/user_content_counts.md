# Viewer-scoped user content counts

`GET /users/:id/content_counts` requires an authenticated session; no admin
permission is needed. Unknown users return 404. No query parameters are required.

```json
{
  "traces_count": 42,
  "albums_count": 3,
  "documents_count": 8,
  "oldest_trace_finalized_at": "2026-01-15T10:30:00Z"
}
```

All counts concern content owned/authored by `:id` that the caller can read:

- Traces: finalized ordinary `USER_TRACE` records only. Excludes drafts,
  archives, complements, biography and other technical traces. Both readable
  publications and active mentions count. Multiple publications count once.
- Albums: the same visibility rule as `/users/:id/albums`. Owners include their
  private albums; other callers need a published album containing a readable post.
- Documents: active documents only, matching the default `/users/:id/documents`
  collection. Uses owner, readable document post, or readable trace attachment
  access. Multiple sharing paths count once.

`oldest_trace_finalized_at` is the minimum finalization timestamp among the
counted traces, explicitly in UTC. It is null if there is no accessible trace
with a recorded finalization timestamp. It is not the draft creation date or
the trace's editable interaction date.

Blocks, revoked grants, removed mentions and unreadable sources are respected.
Admin status does not bypass privacy. With no readable content the endpoint
returns zero counts and a null oldest date. The owner uses the same finalized
ordinary-trace definition, but can read their private/encrypted content.

Aggregates are computed together in one read-only SQL snapshot. Nothing is
persisted and no migration is required.
