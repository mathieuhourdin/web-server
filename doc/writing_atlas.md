# Writing Atlas

`GET /me/writing_atlas` reads the caller's saved atlas. It is available to
human platform users when both their AI preference and the admin AI setting
allow it. There is no separate Atlas enrollment. First access initializes
state for the background worker without running a model in the request:

```json
{"enabled":true,"generated_at":null,"atlas":null}
```

If AI is disabled, the response has `enabled: false` and no atlas. Revoking
AI permission removes Atlas state and derived data. A trace deletion or
loss of eligibility hides its old snapshot immediately; the next run rebuilds it.

When ready, `atlas` contains `model_revision`, `total_trace_count`,
`included_trace_count`, `ungrouped_trace_count`, and `groups`. Each group
contains optional keyword clues in `terms` (derived from trace titles),
`trace_ids` (complete group in date order), `ranked_traces`, and
`representative_trace_ids` (the first four ranked traces). `ranked_traces`
contains all group members as `{trace_id, centrality}`, most central first.
Centrality is mean cosine similarity to the other members on the original
embeddings (range −1 to 1), not a confidence or importance score. Equal
scores retain chronological order. Older snapshots return
`ranked_traces: null` until the grouping worker refreshes them using saved
embeddings. Reading an Atlas never computes scores. Groups also have nullable
`title` and `summary` fields. The production description worker sends short
excerpts of up to four representative traces per group to GPT-6 Luna via the
existing OpenAI integration. Embeddings and clustering stay local; request excerpts
and generated descriptions are not kept in LLM call logs. Titles may arrive after the
atlas itself. Display `title`, then `fallback_title`, then `terms`. The nullable
`fallback_title` is generated locally from repeated words or short phrases in
bounded excerpts of the group's trace bodies. A trace contributes one vote per
term; common words are filtered, and trace titles only offer a small boost.
No excerpt is stored or returned for this step, and it does not call an LLM.
Older snapshots gain these labels on refresh. The group fields can change
without changing `generated_at`, which dates the grouping. An ordinary
regrouping keeps descriptions when the representative trace IDs are unchanged,
even if the group gained other members. Vectors and source text are not
returned.

Fine grouping first builds the original density-based groups, then looks for
closely related communities among their ungrouped traces. It appends only
communities of at least five traces that are cohesive and distinct from the
existing groups. Traces can still remain ungrouped. This pass reuses the same
embeddings and does not change the original groups on the same inputs.

For a list that places similar fine groups near one another, use
`atlas.group_display_order` (for example, `["g_01", "g_03", "g_02"]`).
It lists every fine group's `id` once, in display order. The worker uses
cosine distance between the groups' embedding centers and orders the leaves
of their similarity hierarchy to reduce jumps between neighbors. This does
not change membership, group IDs, or the order of `atlas.groups`. Projection
anchors still use indices into `atlas.groups`, not positions in the display
order. If the list is empty, fall back to the original array order. Older
snapshots gain the new field on their next refresh using saved embeddings.

### Broad domains

The same `atlas` also contains `domains` (an empty array on older snapshots or
when no meaningful domains emerge). Domains are discovered from all traces
included in the snapshot, not just traces in fine groups. A trace may belong to
zero, one, or two domains; the existing `ungrouped_trace_count` still refers to
fine groups only. Each domain has `id`, `terms`, `trace_ids`,
`representative_trace_ids`, nullable `title` and `summary`, and `related_groups`:

```json
{"id":"d_02","related_groups":[{"group_id":"g_07","shared_trace_count":12}]}
```

Links use each fine group's new `id` field and are kept when at least two of
its traces, and at least a third of the group, belong to the domain. Groups
can be linked to multiple domains. IDs are only valid within the snapshot
identified by `generated_at`. Hosted naming uses a single call for an
account's pending domains, using diverse representative excerpts and related
group titles when available. Membership and links are usable while titles are
pending; use `terms` for a fallback. No client action or new endpoint is needed.

## Projection

`GET /me/writing_atlas/projection` requires `snapshot=<generated_at>` (RFC 3339,
from the main Atlas response). It uses the same private, AI-enabled access as
the Atlas itself.

- `layout=plane` (default) requires three distinct zero-based group indices
  `a`, `b`, and `c`. `scope=selected_groups` (default) shows their traces,
  `all` shows every included trace, and `group_centers` shows the other
  centers in addition to the three anchors. Coordinates are an orthogonal
  projection of the original embedding space.
- `layout=umap` accepts no anchors and uses `scope=all`. The existing worker
  publishes the ordinary Atlas before fitting UMAP on the same saved embeddings.
  A failed UMAP fit does not discard the Atlas or disable plane projections.

The response contains `generated_at`, `layout`, `scope`, `bounds`
(`min_x`, `max_x`, `min_y`, `max_y`), `anchors`, and `points`. Trace points
include `trace_id`, `finalized_at`, `group_index` (null for ungrouped), and
`x`/`y` coordinates. Group centers have a `name` and no trace ID or date.
Only plane points have `distance_from_plane`; only the plane has anchors.
Filter dates and distances client-side without rescaling the map.

An invalid or near-collinear anchor selection returns 400. A projection may
return 409 with a `details.code` of `snapshot_changed` (reload the main Atlas),
`atlas_pending`, `snapshot_refresh_pending`, `umap_pending`, or
`umap_unavailable`. No embeddings, trace text, or cached UMAP data are added
to the main Atlas response.

## Activity heatmaps and trends

```http
GET /me/writing_atlas/activity?snapshot=2026-11-29T18:52:22Z&from=2026-11-02&to=2026-11-15&bucket=week&series=g_01,d_02
```

`snapshot` is required and must be the exact `generated_at` from the main
Atlas response. `series` is optional: pass up to 12 distinct comma-separated
group or domain IDs from that snapshot. Without it, only the overall Atlas
counts are returned. `bucket` is `day` (default), `week` (starts Monday), or
`month`. `from` and `to` are inclusive local dates; `to` defaults to today and
`from` defaults to 89 days before `to`. Pass an optional IANA `timezone` to
override the account timezone, which falls back to UTC if unset or invalid.
The range may produce at most 366 buckets. A partial first or last week or
month only counts traces within `from` and `to`.

```json
{
  "generated_at": "2026-11-29T18:52:22Z",
  "from": "2026-11-02",
  "to": "2026-11-15",
  "timezone": "Europe/Paris",
  "bucket": "week",
  "buckets": ["2026-11-02", "2026-11-09"],
  "total_counts": [4, 0],
  "series": [
    {"id": "g_01", "kind": "group", "counts": [1, 0]},
    {"id": "d_02", "kind": "domain", "counts": [3, 0]}
  ]
}
```

Every `counts` array is aligned to `buckets`, including zeroes, and series
follow request order. Counts use `finalized_at` and classify historical
traces using **current snapshot membership**. `total_counts` includes
ungrouped traces and counts each trace once. It covers the saved Atlas sample
(at most 2,000 traces), not the account's full writing history. A trace may count in several
individual series, so do not stack them as mutually exclusive categories.
Use `day` for a calendar heatmap, `week` or `month` for comparing trends.
Clients can divide a series by `total_counts` on nonempty buckets to compare
its share of Atlas writing rather than its volume.

The route is private and uses Atlas's existing AI settings. It reads only
saved memberships and eligible trace dates; no model calls or stored
aggregates. Invalid dates, timezone, or series IDs return 400. A missing or
disabled Atlas returns 404. A stale or incomplete snapshot returns 409 with
`snapshot_changed`, `atlas_pending`, or `snapshot_refresh_pending`.
