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
atlas itself; display `terms` as a fallback. The group fields can change
without changing `generated_at`, which dates the grouping. An ordinary
regrouping keeps descriptions when the representative trace IDs are unchanged,
even if the group gained other members. Vectors and source text are not
returned.

Fine grouping first builds the original density-based groups, then looks for
closely related communities among their ungrouped traces. It appends only
communities of at least five traces that are cohesive and distinct from the
existing groups. Traces can still remain ungrouped. This pass reuses the same
embeddings and does not change the original groups on the same inputs.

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
