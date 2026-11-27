# Writing Atlas

`GET /me/writing_atlas` reads the caller's saved atlas; it does not start a
worker or call a model. `PUT /me/writing_atlas` with `{"enabled":true}`
opts the caller in and initially returns:

```json
{"enabled":true,"generated_at":null,"atlas":null}
```

Opting in requires both AI permissions and a human platform account. Use
`{"enabled":false}` to remove the snapshot and embeddings. Revoking AI
permission also removes enrollment and derived data. A trace deletion or loss
of eligibility hides its old snapshot immediately; the next run rebuilds it.

When ready, `atlas` contains `model_revision`, `total_trace_count`,
`included_trace_count`, `ungrouped_trace_count`, and `groups`. Each group
contains optional keyword clues in `terms` (derived from trace titles),
`trace_ids` (complete group in date order) and `representative_trace_ids`
(up to four central traces, also in `trace_ids`). It also has `title` and
`summary` (both nullable). These are generated locally from short excerpts of
the representative traces, not from the full group. They may arrive after the
atlas itself; display `terms` as a fallback. The group fields can change
without changing `generated_at`, which dates the grouping. An ordinary
regrouping keeps descriptions when the representative trace IDs are unchanged,
even if the group gained other members. Vectors and source text are not
returned.
