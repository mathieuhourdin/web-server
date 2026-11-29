# Document read access

`GET /users/:id/documents?limit=20&offset=0` lists documents owned by `:id` that
the authenticated caller can read. The owner sees all matching documents;
other callers see only documents shared through a readable published document
post or attached to at least one readable trace (including mention-only access).

Filters remain `document_role`, `document_type`, `content_source`, and `status`.
Status defaults to `active`, including for the owner. Limit defaults to 20
(maximum 100). Offset defaults to 0. The response is `{items, total, limit,
offset}` with regular Document objects. Permission filtering precedes pagination
and counting; multiple attachments never duplicate a document. Ordering is
`updated_at DESC`, `created_at DESC`, then document ID descending.

`GET /documents/:id` and document asset reads use the same authorization.
Read access is owner OR readable document publication OR readable attached
trace. Blocks, revoked grants, removed mentions, and unreadable trace states
are respected. Missing read access returns 401 on the single-document route;
the collection simply omits inaccessible documents and returns an empty page
when none are readable.

The response does not disclose attached trace IDs or private reference locations.
Attaching a document to a readable trace makes the document discoverable through
the owner's document collection as well as through that trace's attachments.
Editing documents, uploading covers, and publishing their posts remain owner-only.

No new route name, ACL table, or schema migration is required.
