# Albums associated with a trace

`GET /traces/:id/albums?limit=20&offset=0`

Requires authentication and read access to the trace. Returns the standard
paginated response (`items`, `limit`, `offset`, `total`), with regular Album
objects rather than albums hydrated with their items.

The owner sees all associated albums, including private albums. Other viewers
see only published albums they can already read under the existing album access
rules. Reading a trace does not expose private album memberships. Results are
ordered by `updated_at` descending, with album ID as a stable tie-breaker.

`limit` defaults to 20 (maximum 100); `offset` defaults to 0. An accessible trace
without visible album associations returns 200 with `items: []` and `total: 0`.
An unknown trace returns 404; unauthenticated callers or callers without trace
read access receive 401, matching the existing album-route conventions.

No schema migration or client payload change is needed.
