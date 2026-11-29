# Trace edit origin

`GET /traces/:id/edit_origin` requires an authenticated session belonging to the
trace owner. Missing traces and traces owned by someone else return 404.

```json
{
  "trace_version": 42,
  "updated_at": "2026-10-11T12:30:00Z",
  "device": {
    "platform": "ios",
    "name": "iPhone"
  }
}
```

`updated_at` is the associated trace update timestamp, explicitly in UTC.
`platform` is `ios`, `android`, `web`, `desktop`, or `unknown`. `name` can be
null. `device` is null for legacy edits, edits from sessions without a known
device, server updates, or deleted devices. No device ID, push token, or
technical identifier is exposed.

After a `trace_version_conflict`, fetch this endpoint lazily. Compare
`trace_version` to the error's `current_version_integer`; if they differ, the
trace changed again before the fetch, and this origin describes the newer version.

Edits use the device already associated with the authenticated session; no new
edit-payload field is required. Device ownership and non-revocation are checked
in the write transaction. Attribution changes atomically with a successful
version update; unsuccessful edits leave it unchanged.

Apply migration `2026-10-11-120000_trace_edit_origin` before running this code.
Clients still need to fetch/display this information on conflicts.
