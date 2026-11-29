# Chronological album dates

Chronological albums now sort items by trace `finalized_at`, oldest first.
Items without a finalization timestamp sort last; interaction dates are not a
fallback. Album item trace objects also expose `finalized_at` in UTC.

Album detail, user/trace album collections, and album feed cards expose:

```json
{"visible_trace_date_range":{"from":"2026-01-15T10:30:00Z","to":"2026-03-22T14:00:00Z"}}
```

The range considers only items readable by the current viewer, under the same
album item access rules. Undated items do not contribute. For empty/undated or
non-chronological albums it is null. With one dated item both bounds are equal.
It is calculated in batches from metadata, not persisted, and never includes
hidden trace dates. Album card position in the feed still uses album creation.

# Mobile version policy

Persistence uses the generic `platform_settings(key, value JSONB, updated_at,
updated_by)` table, with a single `mobile_update_policy` key. Only a typed
mobile-policy API is exposed; arbitrary settings cannot be read/written publicly.

## Public read (no login required)

`GET /mobile/version_policy?platform=ios` (`ios` or `android`, required)

```json
{
  "platform":"ios",
  "minimum_required":{"version":"1.0.2","build":40},
  "recommended":{"version":"1.0.3","build":46},
  "store_url":"https://apps.apple.com/fr/app/hupo/idYOUR_APP_ID",
  "updated_at":"2026-10-13T08:00:00Z"
}
```

## Admin read/update

- `GET /admin/mobile/update_policy`
- `PUT /admin/mobile/update_policy`

PUT replaces both platforms atomically:

```json
{
  "ios":{
    "minimum_required":{"version":"1.0.2","build":40},
    "recommended":{"version":"1.0.3","build":46},
    "store_url":"https://apps.apple.com/fr/app/hupo/idYOUR_APP_ID"
  },
  "android":{
    "minimum_required":{"version":"0.0.0","build":0},
    "recommended":{"version":"0.0.0","build":0},
    "store_url":null
  }
}
```

Admin responses additionally return `updated_at` and `updated_by`; the actor and
timestamp are server-controlled. Builds must be non-negative integers and
required <= recommended. Display labels must be nonempty and <=64 bytes. A
nonzero recommended build requires a valid HTTPS store URL (`apps.apple.com`
for iOS, `play.google.com` for Android). Actual release availability remains
an admin responsibility. The example versions and store IDs are illustrative.

When no policy exists, both thresholds return build 0 with label `0.0.0`, null
store URL and null timestamp: no update is required or suggested. No blocking
policy is seeded by the migration. A stored invalid policy is an error, not a
silently fabricated threshold. Admin updates can lower thresholds for rollback.

Mobile compares its **build number**, not version strings: below required means
a blocking update screen; otherwise below recommended means a dismissible hint.
Check on launch and periodically on resume. Network errors must not manufacture
a requirement. The backend does not automatically reject old client requests.
Current device registration stores the version label only; use
`PackageInfo.buildNumber` for this check. The mobile UI/enforcement is a client
implementation step, not part of these backend endpoints.

Apply migration `2026-10-13-120000_platform_settings` before deploying the server.
