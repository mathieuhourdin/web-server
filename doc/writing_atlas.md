# Writing Atlas

`GET /me/writing_atlas` reads the caller's saved atlas. It is available to
human platform users unless disabled by the admin setting, even when they
have not agreed to generative AI. There is no separate Atlas enrollment.
Embeddings of finalized traces, clustering, maps, local labels and writing
dimensions are computed on Hupo's servers. Reads don't run a model, and
an initialized Atlas can be pending while the background worker runs:

```json
{"enabled":true,"generated_at":null,"atlas":null}
```

If the account is ineligible for Atlas, the response has `enabled: false`
and no atlas. Revoking user AI agreement clears generated titles and summaries
and draft and writing-thread vectors, but keeps finalized vectors and the
local Atlas. An admin disable removes Atlas state and derived data. A trace
deletion or loss of eligibility hides its old snapshot immediately; the
next run rebuilds it. Encrypted writing is excluded in either mode.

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
`title` and `summary` fields. Only for accounts with AI agreement, the
production description worker sends short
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

## Episodes

```http
GET /me/writing_atlas/episodes
GET /me/writing_atlas/episodes/<episode-id>
```

An **episode** is a stretch of days or weeks during which the author kept
coming back to one subject: passages close in meaning *and* in time. Episodes
can overlap, and most everyday writing belongs to none. Private to the author,
same eligibility as the Atlas (no generative AI needed, except for `title` and
`summary`).

```json
{
  "status": "ready",
  "computed_at": "2026-12-06T03:10:00Z",
  "time_scale_days": 28,
  "episodes": [{
    "id": "<uuid>", "started_on": "2026-03-02", "ended_on": "2026-03-29",
    "sealed": true, "title": "Looking for a new flat", "summary": "…",
    "fallback_title": "appartement", "terms": ["appartement", "visites"],
    "trace_count": 11, "passage_count": 14,
    "preview": {"trace_id": "<uuid>", "ordinal": 0, "excerpt": "…"}
  }],
  "entries": []
}
```

- `episodes` come in **display order**: similar episodes next to each other
  (same ordering method as `group_display_order`), not by date. Draw them on a
  time axis with `started_on`/`ended_on`, one lane per row, or sort them by date
  client-side. Display `title`, then `fallback_title`, then `terms`.
- `sealed` episodes are settled and keep their `id` and description; the most
  recent ones may still grow, merge or split on the next run. An episode that
  continues with mostly the same traces keeps its `id`.
- `status` is `pending` (passages or episodes not computed yet), `ready`, or
  `too_few_traces`: with fewer than 24 traces there are no episodes, and
  `entries` lists the traces in date order with a 280-character `preview`
  (`trace_id`, `title`, `finalized_at`, `preview`).
- `time_scale_days` is the time window used: 28 days, or 42 when the author
  writes fewer than 5 traces a week (sparser writing needs a longer reach).

The detail route returns the same fields plus `traces` in date order, each
with `trace_id`, `title`, `finalized_at` and `passages`:
`[{ordinal, centrality, representative, excerpt}]`, the parts of the trace that
belong to the episode (excerpts of up to 700 characters; `centrality` is the
cosine with the episode's center, `representative` marks the passages its
description was written from). A missing or other user's episode returns 404;
no Atlas: 404.

How it is computed: finalized traces are cut into **passages** (the chunks of
about 480 tokens the embedding model already reads; see below). A passage links
to its 10 best passages of *other* traces by cosine similarity times a Gaussian
time kernel exp(−Δt²/2T²), never more than 3T days apart; only mutual links are
kept, and Leiden (CPM, resolution 0.05, fixed seed) finds the communities.
Communities spanning fewer than 8 traces (down to 3 for sparse writing) are
dropped. The writing-form dimensions (planning, future, past, narrative, lists,
audience, dialogue, decision) are projected out first, so that episodes follow
subjects rather than ways of writing; copies of a trace saved twice count as
one. A trace's day is `finalized_at`, or an earlier explicit date (at most 150
days before) in its title or first lines (`3 mars 2026`, `March 3, 2026`,
`2026-03-03`), since backfilled entries are finalized long after they were
written. Calibrated against a blind hand-made reference of one journal
(`playground/pipeline/atlas/episodes.py`, `passage_sizes.py`, `sparse.py`).

**Sealing.** Two passages more than 3T days apart never link, so once the
newest passage is 3T days past an episode's end, nothing can join it: the
episode is sealed and its passages are not clustered again. Each grouping run
recomputes only the open window. Removing a trace (deletion, encryption, lost
eligibility) deletes the episodes built on it at once and recomputes from
scratch on the next run, as does a change in the settled past (a backdated
trace) or in the method's settings; episodes that come back the same keep their
id and description.

Titles and summaries are generated like group descriptions (hosted, accounts
with AI agreement only): one request names up to six episodes from up to four
central passages each. A description is kept while the episode's
representative passages are unchanged; revoking AI agreement clears them.

### Passages

Every finalized trace's text is stored as passages (`trace_passages`: character
range in `traces.content`, token count, vector): the whole text, or its first
20,000 characters for the rare longer traces (bounded so that embedding one
trace fits the worker's call timeout). The trace vector keeps its recipe (token-weighted mean of at most 8
of these chunks, over `atlas_embedding_body`), so passages do not change any
existing Atlas result. A passage lives exactly as long as its trace vector.
Traces embedded before passages existed are backfilled by the embedding worker
at the lowest priority, keeping their stored vector. Passages are meant to be
shared by other features (search, highlights): they belong to the text index,
not to one Atlas view.

## Projection

`GET /me/writing_atlas/projection` requires `snapshot=<generated_at>` (RFC 3339,
from the main Atlas response). It uses the same private Atlas access as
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

The route is private and uses the same Atlas eligibility rules. It reads only
saved memberships and eligible trace dates; no model calls or stored
aggregates. Invalid dates, timezone, or series IDs return 400. A missing or
disabled Atlas returns 404. A stale or incomplete snapshot returns 409 with
`snapshot_changed`, `atlas_pending`, or `snapshot_refresh_pending`.

## Related traces

```http
GET /traces/<trace-id>/related?limit=5
```

Private to the trace author. `limit` defaults to 5 and accepts 1–10. A 200
response is an object with an `items` array, sorted most similar first:

```json
{
  "items": [
    {
      "trace_id": "<uuid>",
      "title": "Notes on the same subject",
      "finalized_at": "2026-11-29T10:30:00Z",
      "similarity": 0.82
    }
  ]
}
```

`title` is nullable. `similarity` is cosine similarity, not a confidence
percentage. Only matches above the server cutoff are included. Candidates
are the trace author's own eligible traces from their current Atlas, including
ungrouped traces, excluding the source trace. There are no persisted neighbor
lists and no embedding vectors or trace bodies in the response.

- No match, no eligible source embedding, or no complete Atlas yet: 200
  `{"items":[]}`.

With AI agreement, the source may also be a **draft** of 500 or more characters. It then queries
with its latest private projection (refreshed at most every ten minutes while
the author writes) and the response adds:

```json
{
  "items": [],
  "draft_embedding": { "status": "ready", "embedded_at": "2026-11-29T10:30:00Z", "stale": true }
}
```

`status` is `ready` (results come from the vector), `pending` (queued, no
vector yet: `items` is empty) or `ineligible` (too short, encrypted, or AI
disabled for embeddings: `items` is empty). `stale` means the draft changed
since `embedded_at` and a refresh is queued; results still use the older
vector. `embedded_at` is omitted until a vector exists. Candidates are still
only finalized traces from the current Atlas; a draft is never a candidate.
Finalized sources never include `draft_embedding`.
- Unauthenticated: 401. Missing or not the author: 404. Atlas unavailable for the account: 403.

## Vector search pilot

`POST /traces/vector_search` is read-only and available to a single configured
Hupo account. It searches that account's own finalized, non-blank, unencrypted
traces in its own unencrypted journals. Drafts and other authors' traces never
enter either search path.

```json
{
  "query": "transmission des savoirs",
  "journal_ids": ["<journal-uuid>"],
  "from": "2026-01-01T00:00:00Z",
  "to": "2027-01-01T00:00:00Z",
  "limit": 10
}
```

Only `query` is required (1–400 characters after trimming). Up to 32 journal
IDs are accepted; omit the filter for all eligible journals, or send an empty
array to match none. The optional time range is on `finalized_at` (`from`
inclusive, `to` exclusive, RFC 3339). The top-K limit defaults to 10 and
accepts 1–20.

```json
{
  "mode": "vector",
  "items": [{
    "trace_id": "<trace-uuid>",
    "journal_id": "<journal-uuid>",
    "title": "Notes de lecture",
    "finalized_at": "2026-11-29T18:52:22Z",
    "excerpt": "Le texte commence ici…",
    "url": "https://app.hupo.fr/traces/<trace-uuid>",
    "similarity": 0.81
  }]
}
```

Vector mode ranks each trace by its closest stored passage (exact cosine
similarity with the query), so a long trace is found by one paragraph on the
subject. The excerpt then starts at that passage. A trace whose passages are not
stored yet is ranked by its whole-trace embedding instead, with its opening as
the excerpt. It does not depend on a published Atlas or re-embed documents.
If the embedding endpoint is unset, fails, or exceeds its 800 ms request
budget, or usable vectors or pgvector are absent, Hupo searches locally by
keyword instead. `mode` is then `keyword`, and `similarity` is omitted.
Both modes return at most 280 characters of each trace, not its full body:
from the matching passage in vector mode, from the start in keyword mode. Auth is the usual user session. Non-pilot accounts get 404,
accounts disabled for Atlas get 403, and saturated lookups get 503.

Set `TRACE_VECTOR_SEARCH_PILOT_USER_ID` to enable the pilot for that user.
To turn on vector mode, start the private query worker from
`ops/writing-atlas/query-worker.compose.yml` with the same pinned
`BAAI/bge-m3` weights used by Atlas. The override points
`TRACE_VECTOR_EMBEDDING_URL` at the private Docker endpoint. For local
development the API also accepts a loopback `/embed` endpoint; arbitrary
external hostnames are rejected. Only the query goes to the local encoder;
trace content and stored vectors are not sent. Hupo logs timings and counts,
not the query or encoder response. The separate [MCP pilot](hupo_mcp.md)
can use the same search implementation with its own OAuth access check.

## Closest groups or domains to a trace

`GET /traces/:id/atlas_affinities?kind=group&limit=5`

`kind` is required: `group` or `domain`. `limit` defaults to 5 and accepts
1–10. This owner-only read ranks the selected kind in the current Atlas.

```json
{
  "kind": "group",
  "generated_at": "2026-11-29T18:52:22Z",
  "items": [{"id": "g_01", "similarity": 0.81, "is_member": false}]
}
```

`similarity` is cosine similarity to the mean of the members' embeddings in the
original embedding space, not a probability or a distance on the 2D map. IDs
are scoped to `generated_at`. `is_member` is actual snapshot membership, not
inferred from the score. Drafts are never members and carry the same
`draft_embedding` metadata as `GET /traces/:id/related`.

No source vector, no published Atlas, or no groups/domains of the requested
kind returns an empty `items` array. Without a published Atlas, `generated_at`
is null. New snapshots keep centroids private; for older snapshots the server
computes missing centroids in one batch from stored vectors, without writing
to the database. A snapshot with missing member vectors or an outdated model
can return 409 (`snapshot_refresh_pending`). No model is called and no vectors
are returned. Authorization and draft eligibility match the related traces route.
- Invalid limit: 400. If otherwise ready but the database lacks pgvector:
  503 with `details.code=related_traces_unavailable`.

## Writing dimensions

```http
GET /traces/<trace-id>/dimensions[?display=preview|detail]
GET /me/writing_atlas/dimensions[?display=preview|detail]
GET /me/writing_atlas/dimensions/<dimension-id>
GET /me/writing_atlas/dimensions/<dimension-id>/traces[?order=high|low&limit=5&from=&to=&timezone=]
GET /me/writing_atlas/dimensions/timeline[?bucket=week&from=&to=&timezone=&display=&ids=a,b]
GET /me/writing_atlas/dimensions/<dimension-id>/summary[?bucket=month&from=&to=&timezone=&recent_days=30]
```

Private to the author; only draft embeddings require AI agreement. The first route scores a finalized
trace, or a draft through its latest private projection, on each **served**
writing dimension.
A dimension is a direction in the embedding space defined by minimal sentence
pairs (a sentence that clearly shows the quality, and a twin about the same
situation that does not). No model call: each score is a dot product with
the stored vector.

```json
{
  "method": "contrastive-direction/v1",
  "dimensions": [
    { "id": "insight", "label": "Insight", "family": "cognition", "tags": ["reflection"],
      "kind": "unipolar", "low_label": null, "high_label": null,
      "tier": "validated", "display": "detail",
      "axis_version": "1d3678670f13", "raw": 0.112, "reference_scaled": 0.72, "percentile": 85 }
  ],
  "draft_embedding": { "status": "ready", "embedded_at": "…", "stale": false }
}
```

- `raw` is the cosine with the axis. Compare it **across traces on the same
  dimension** (or over time); offsets differ between dimensions.
- `reference_scaled`: 0 ≈ reads like the neutral reference sentences, 1 ≈
  like the clear ones; values outside 0–1 are possible. For a `bipolar`
  dimension, 0 is pole B and 1 pole A (e.g. self-criticism ↔ self-compassion).
- `low_label` / `high_label` (bipolar only, null otherwise) name pole B (the
  side scoring 0) and pole A (scoring 1), e.g. "Low mood" / "Upbeat mood":
  draw the scale with `low_label` on the left. A middle score can mean a mix
  of both poles or neither; the percentile is easier to read than the value.
- `percentile` (0–100): share of the author's other finalized traces scoring
  lower on that dimension. Null with fewer than 10 of them, or without
  pgvector. Easiest to read when many dimensions are shown.
- `tier`: `validated` dimensions passed a blind check against independent
  ratings; `exploratory` ones are served to be judged in use.
- `family` is the primary tag, `tags` the secondary ones; `display` says
  where to show a dimension: `preview` (compact views) or `detail`.
  `?display=` filters on it.
- Scores describe how the text reads, not how its author feels.
- `axis_version` changes when the dimension's sentences or the model change.
- No vector yet (finalized trace awaiting the worker, short or pending
  draft): `dimensions` is empty; for a draft, see `draft_embedding` as in
  Related traces. Missing or not the author: 404. Atlas unavailable for the account: 403.

`GET /me/writing_atlas/dimensions` lists the served dimensions (same fields
plus `description`) in display order. `…/dimensions/<id>` returns one dimension with
`examples: [{purpose, clear_text, neutral_text}]`, the sentence pairs that
define it, to show users what it measures: for a unipolar dimension the clear
sentence shows the quality and the neutral one is the same situation without
it; for a bipolar one they are pole A (1) and pole B (0). `…/dimensions/<id>/traces` ranks the
caller's finalized traces on one dimension, highest first (or `order=low`), as
`{dimension, order, traces_scored, traces_in_range, items:[{trace_id, title,
finalized_at, raw, reference_scaled, percentile}]}`: the quickest way to see
what a dimension means. `from`/`to` (inclusive local days in `timezone`, the
user's by default; `limit` up to 50) restrict it to a period, e.g. the top
traces of one heatmap cell; `percentile` stays relative to all the author's
traces. One query (~20 ms) instead of one `/traces/:id/dimensions` call per
trace, which scores all dimensions each time. 404 for an unknown or unserved
dimension, 503 without pgvector.

### Dimensions over time

`…/dimensions/timeline` is a heatmap: rows are dimensions (all served ones,
or `ids` in that order, or a `display` placement), columns are calendar
buckets (`day`, `week` by default, `month`; at most 366; the last 365 days by
default). Each trace is scored on read and placed by `finalized_at` in the
author's timezone, like the activity heatmap.

```json
{ "bucket": "week", "buckets": ["2026-11-02", "2026-11-09"], "counts": [5, 0],
  "traces_scored": 701,
  "dimensions": [ { "id": "work", "label": "Work", "…": "…",
    "cells": [ { "percentile": 71.4, "peak_trace_id": "…" }, null ] } ] }
```

A cell is the **mean percentile** of the traces written in that bucket, each
ranked among all the author's traces on that dimension (as in the trace
route). Every row is therefore on the same scale: 50 is usual for the
author, 80 means that week's writing scored high for them. `null` means
nothing was written; `counts` gives how many traces each column holds (a
cell from one trace is noisier than one from ten). `peak_trace_id` is the
bucket's highest-scoring trace, to open on click. Percentiles are null below
11 traces. Whole-entry scores barely depend on length (median Spearman 0.07
over 53 dimensions), so long and short entries weigh the same.

`…/dimensions/<id>/summary` describes one dimension over all of the author's
traces: `series` per bucket (`{n, percentile, reference_scaled}` or null,
monthly from the first trace by default), `distribution` of
`reference_scaled` (quantiles and a 10-bin histogram), and `recent`: the last
`recent_days` (default 30) against everything before, each as
`{n, percentile, reference_scaled}`. A recent mean percentile well above 50
means the author has written more along that dimension lately. Top and
bottom traces come from `…/<id>/traces`. Both routes: 503 without pgvector,
400 for an unknown id in `ids` or too many buckets, 404 for an unknown
dimension in the summary.

Validated dimensions (`status = 'active'`): at launch, chosen by a blind check against independent
ratings of 50 entries (partial correlation with ratings, controlling for
length, 0.35–0.54): `emotional_load`, `contentment`, `insight`, `doubt`,
`accomplishment` (with the emotional load removed). A second round, rated
blind the same way, added `future` (0.51), `narrative` (bipolar: recounting
events = 1, reflecting on them = 0; 0.51) and `past` (0.42). Preview by
default: `emotional_load`, `contentment`, `accomplishment`, `narrative`.
Round 4 added pairs to seven of them (16 build and 6 validation pairs each for
`emotional_load`, `contentment`, `insight`, `doubt`, `past` and `narrative`,
whose neutral side keeps the subject but varies the way of writing about it;
8 build pairs for `accomplishment` in its existing design; `future`
unchanged). Against 40 further entries rated blind, the mean rank correlation
went from 0.36 to 0.48, and split-half stability from 0.66 to 0.86
(`playground/pipeline/atlas/dimension_pairs_eval.py`). `examples` now lists
up to 40 pairs per dimension, build pairs first. Round 5 did the same for ten
exploratory dimensions: pairs added to `planning`, `tension`,
`abstract_ideas` and `tech`; pairs replaced for `list_notes`, `enthusiasm`,
`work`, `friends_social`, `valence` and `curiosity` (holdout mean 0.41 to
0.46, stability 0.77 to 0.91). `humor` (no signal with any pair set) and
`relational` keep their pairs. Round 6 covered the 32 remaining exploratory
dimensions, rated on 154 entries (including 64 drawn by theme words, since
most have few strong cases among random entries): pairs added to 20, replaced
for `shame`, `relief`, `dialogue`, `food` and `travel_nature`; `self_view`,
`bodily`, `anxiety`, `affection`, `boredom`, `decision` and `health` keep
theirs (pooled correlation 0.27 to 0.35 and stability 0.58 to 0.85 on the 25
changed). Weakest after round 6, to read with care: `self_view`, `bodily`,
`boredom`, `dialogue`, `travel_nature`, `decision` (below 0.20). How to run a
round: `ops/writing-atlas/README.md`.

Exploratory (`status = 'exploratory'`), not blind-checked: the earlier
candidates `introspection`, `self_view`, `bodily`, `abstraction`, `planning`,
`calm`, `tension` (mostly the emotional load), `relational` (0.28) and
`curiosity` (works on passages, 0.40, not whole entries), plus 35 round-3
dimensions across emotion (valence, sadness, anxiety, anger, pride, shame,
guilt, loneliness, hope, nostalgia, relief, enthusiasm, affection, boredom),
self and cognition (meaning, need for validation, self-care, deliberation,
theory), writing mode (humour, lists ↔ prose, addressing readers, reported
speech) and topics (romance, family, friends, work, sport, food, travel,
health, money, politics, tech, sleep). Rejected after testing: rumination and
fatigue (both reduce to the emotional load) and gratitude (no signal).
Dimensions are data (`atlas_dimensions`, `atlas_dimension_pairs`); see
`ops/writing-atlas/README.md` to add or edit one.

### Related traces from several sources

`POST /traces/related` accepts a JSON body with 1–24 distinct, owned trace IDs.
`limit` is optional, defaults to 10 and accepts 1–20.

```json
{"trace_ids":["<trace-uuid>","<another-trace-uuid>"],"limit":10}
```

`GET /writing_threads/:id/related_traces?limit=10` uses the same result format.
It samples up to 24 eligible, finalized thread members across the chain when
needed, but excludes **every** thread member from suggestions. The explicit
selection route excludes every supplied ID, even if it lacks an embedding.

```json
{
  "source_trace_count": 2,
  "compared_source_count": 2,
  "items": [{
    "trace_id": "<candidate-uuid>",
    "title": "An earlier note",
    "finalized_at": "2026-11-14T10:00:00Z",
    "similarity": 0.88,
    "match_count": 2,
    "supporting_traces": [
      {"trace_id": "<trace-uuid>", "similarity": 0.88},
      {"trace_id": "<another-trace-uuid>", "similarity": 0.79}
    ]
  }]
}
```

The candidate pool is the caller's current Atlas sample, including ungrouped
traces. Only eligible saved embeddings are used. `source_trace_count` counts
the requested IDs or finalized, counted thread members; `compared_source_count`
counts the eligible anchors actually scored. `similarity` is the strongest
pair's cosine similarity, not a probability. Candidates rank by that match
plus a small bonus for other strong matches. `match_count` counts distinct
anchors above the cutoff; at most three are shown in `supporting_traces`.
No new model calls, pgvector extension, or vector index are needed for these
two routes.

Returns `200` with an empty `items` list when there is no usable Atlas or no
eligible anchor or match. Unknown or unowned inputs return `404`; accounts
ineligible for Atlas receive `403`. Duplicate or too many sources, an empty selection, or an
invalid limit return `400`. An incomplete snapshot can return `409`
(`snapshot_refresh_pending`); concurrent lookup saturation returns `503`
(`related_traces_busy`).
