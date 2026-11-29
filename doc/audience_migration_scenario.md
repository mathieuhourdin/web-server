# Local audience migration scenario

This scenario was built with journal sharing policies in the old model, on a clone of the pre-audience local backup. The real audience migration was then applied. Only the migrated fixture rows were imported into the app database, in one transaction, without replacing existing data.

Open **Social → Audiences** using the local Mathieu account. Journals and audiences are prefixed `[Migration]`; followers have handles `@migration_alice`, `@migration_bob`, etc. Their passwords are intentionally invalid: test through the owner's UI, not by logging in as these fixture followers.

| Journal | Scenario |
| --- | --- |
| Amis | Seven legacy member records: active, suggested, disabled, dismissed and revoked; future sharing enabled/disabled; normal-only history, selected history, and pending reviews. Includes an inherited complement. |
| Famille | Sensitive history already shared with Alice, an active future-only policy for Bob, pending history for Clara. |
| Projet | Policies created through new-follower and journal-sharing-mode origins. Includes a staged publication that must not grant readable access. |
| Privé | Restricted publications, individual past selections, and an active legacy `NOT_STARTED` review for Felix. |
| Inactifs | Disabled/revoked policy members and an archived trace. Migration must not restore revoked grants. |
| Sans politique | Individual active/revoked grants only. No audience should be created. |

Counts: 6 journals with current blank drafts, 8 followers, 18 ordinary historical traces, 1 complement, 16 legacy policies, 5 migrated audiences, 25 preserved grants (8 revoked). There are 6 pending reviews/suggestions: Bob and Eve in Amis, Clara in Famille, Alice and Eve in Projet, Felix in Privé.

Iris has no journal policy. Her individual grants must remain without audience provenance and must survive audience-origin revocation. Conversely, existing grants to a policy member adopt the corresponding migrated audience, including revoked grants. Complement copies retain their parent grant's state and audience origin.

Suggested manual checks:

1. Inspect Amis members and compare future/history settings with their legacy policy states.
2. Review Bob's history: choose normal-only or individual publications, not sensitive content unless explicitly selected.
3. For Eve, accept or decline the future-sharing suggestion independently from history.
4. Stop Alice's future sharing without revoking past access, then test the separate historical revocation option.
5. Check Iris's individual access remains unchanged, and that the complement follows parent grant revocation.
6. Inspect Sans politique: its journal has no default audience.

Automated migration assertions compare every pre-existing grant field except the added audience origin and all 152 fixture reader/publication visibility pairs. They also check member settings, complement inheritance, manual-grant provenance, defaults and email-outbox count. Import repeats access checks and verifies that all previously existing local grants are unchanged.

## Reproducibility

- `tests/sql/audiences_large_before.sql`: legacy fixture creation; requires disposable DB `hupo_audience_scenario_20261010` with migrations through `20261002140000`, but no audiences.
- Apply `2026-10-09-120000_audiences/up.sql` transactionally.
- `tests/sql/audiences_large_after.sql`: migration assertions.
- `tests/sql/audiences_large_export.sql`: generates the guarded, transactional local fixture import. It refuses an already-present scenario.

The expanded test exposed a missing legacy state: `NOT_STARTED`. The audience constraint and pending-review query now preserve/support it. The local DB constraint was updated during import to match the corrected migration.

The disposable migrated clone is retained as `hupo_audience_scenario_20261010`. Generated fixture import and checkpoint files are under `/private/tmp`; they are not tracked in Git. The pre-import app backup is `/private/tmp/hupo-before-large-audience-scenario-20261010.dump`.
