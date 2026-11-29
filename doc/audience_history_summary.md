# Audience history review

Owner-only, authenticated:

`GET /audiences/:audience_id/members/:user_id/history_summary`

Requires an existing membership; unknown membership or an audience not owned by
the caller returns 404. The GET is read-only.

```json
{
  "eligible_trace_count": 24,
  "already_accessible_trace_count": 20,
  "newly_shareable_trace_count": 4,
  "newly_shareable_normal_trace_count": 3,
  "newly_shareable_sensitive_trace_count": 1,
  "review_required": true
}
```

Counts are computed live, for distinct eligible traces associated with the audience
before the membership's history cutoff. Access includes mentions, individual grants,
other audiences and other readable publications. `review_required` additionally
requires an active/suggested membership with an undecided history review. Counts may
remain nonzero after the owner declines history; this does not reopen the review.

When a membership is created/reactivated or its history review restarted, the backend
automatically adds this audience as a grant source for already-readable history,
including sensitive traces that were already readable. This does not notify the reader.
Removing the previous source will therefore not revoke access while this source remains.
Only newly readable history needs a decision; declining it leaves these automatic
sources intact. Repeated PUT of an unchanged active membership does not restore sources.

When no newly readable history exists, the review is completed without a pending-review
notification: `all_including_sensitive` when eligible history exists, `none` when empty.
Automatic follower membership creation follows the same rule. Suggested memberships
may still need a separate future-default decision.

Existing membership response shapes remain unchanged. The history-post list's
`has_access` now reflects trace-level access, consistently with this summary. No migration
is required, and existing pending memberships are not rewritten by GET requests.
