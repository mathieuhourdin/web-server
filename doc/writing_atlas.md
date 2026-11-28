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
`trace_ids` (complete group in date order) and `representative_trace_ids`
(up to four central traces, also in `trace_ids`). It also has `title` and
`summary` (both nullable). The production description worker sends short
excerpts of up to four representative traces per group to the existing
OpenAI integration. Embeddings and clustering stay local; request excerpts
and generated descriptions are not kept in LLM call logs. Titles may arrive after the
atlas itself; display `terms` as a fallback. The group fields can change
without changing `generated_at`, which dates the grouping. An ordinary
regrouping keeps descriptions when the representative trace IDs are unchanged,
even if the group gained other members. Vectors and source text are not
returned.
