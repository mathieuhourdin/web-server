# Period recap emojis

Daily and weekly summary generation selects activity and mood cues in the existing recap LLM call. No extra request, model change, or automatic historical regeneration is introduced.

Existing summary routes return four additive nullable fields:

```json
{
  "activity_emoji": "🚆",
  "mood_emoji": "😌",
  "dominant_emoji_kind": "mood",
  "emoji": "😌"
}
```

- `activity_emoji`: a memorable, grounded activity/event/theme.
- `mood_emoji`: a grounded emotional tone, not a diagnosis or an inference from fictional content.
- `dominant_emoji_kind`: `activity`, `mood`, or `null`.
- `emoji`: the chosen cue for default display, derived on read; not another stored value.

Available through `GET /analysis/:id/summaries`, `GET /analysis_summaries/:id`, and wherever these summary objects are embedded. The recap's day/week and dates still belong to its associated analysis. Existing summaries return nulls until regenerated or explicitly updated.

Creation and update DTOs accept the first three fields; `emoji` is read-only. On PUT, omitted emoji fields preserve existing values, while explicit null clears that cue. A missing/invalid dominant selection falls back to activity when available, otherwise mood; it is null only if neither cue is usable. Malformed or multiple-emoji strings are normalized to null without failing the recap. Composed emojis, skin tones, flags and keycaps are supported.

Apply migration `2026-10-10-120000_period_summary_emojis` before running this backend. The migration adds three nullable columns without changing existing summaries. No new environment variables or workers are needed.

## Daily emoji calendar

`GET /users/:id/emoji_heatmaps` is authenticated and owner-only, like the trace heatmap. No new migration is needed beyond the emoji columns above.

Query parameters:

- `from`, `to`: inclusive `YYYY-MM-DD` boundaries. `to` defaults to today in the user's configured timezone (UTC if invalid).
- `days`: last N days ending at `to`, including that day; default 271, maximum 3661. Cannot be combined with `from`.
- `mode`: `main` (default), `activity`, or `mood`, selecting the response's `emoji` field.
- `lens_id`: optional owned timeline; defaults to the user's current lens. No lens means an empty calendar, not a mix of other timelines.

An explicit range must be ordered and span no more than 3661 calendar days. Invalid query/range returns 400; another user's calendar or lens is unauthorized.

```http
GET /users/:id/emoji_heatmaps?from=2026-10-01&to=2026-10-31&mode=mood
```

```json
[
  {
    "day": "2026-10-10",
    "emoji": "😌",
    "activity_emoji": "🚆",
    "mood_emoji": "😌",
    "main_emoji": "😌",
    "summary_id": "daily-summary-id"
  }
]
```

Every day in the requested range is returned in ascending order. Missing summaries yield null for all cues and `summary_id`; legacy summaries may have an ID with null cues. Missing mood/activity never falls back to a different cue. Main follows the existing dominant-choice normalization.

Only completed DAILY_RECAP/PERIOD_RECAP summaries in the selected lens scope are used. The newest completed analysis per day wins, with its latest summary. Days are derived from the exclusive analysis period end in the user's timezone, not summary creation time. Weekly summaries, failed/pending analyses and other branches are excluded.

The API always returns all three cues so clients can switch modes without another request. Existing `/users/:id/heatmaps` semantics and shape are unchanged. Web and mobile expose traces/main/activity/mood plus approximately 3/6/12-month periods. Emoji cells stay readable via horizontal scrolling. Mobile opens the associated daily summary on tap, avoiding the UTC trace-list date semantics. No LLM calls or automatic historical backfill occur when opening the calendar.
