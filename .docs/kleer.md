# Kleer Integration Notes

Permanent notes for Toki's Kleer time-tracking integration. Read this before changing Kleer-specific code, API mapping, credentials, user mapping, or time-tracking behavior.

## Overview

- Kleer is the current time-tracking provider behind Toki's provider-agnostic time-tracking ports.
- Domain logic must stay provider-agnostic. Keep Kleer request/response details in the `kleer/` crate and `toki-api/src/adapters/outbound/kleer/`.
- Normal work time remains project-based. Absences are represented as projectless normal Kleer events whose activity identifies the absence type.
- Timer history is still stored locally in Toki and merged with provider data for accurate start/end times.

## Important URLs

- Production API: `https://api.kleer.se/v1`
- Test API: `https://test-api.kleer.se/v1` (isolated API storage; entries written here do not appear in the normal `my.kleer.se` admin UI)
- Admin UI: `https://my.kleer.se`
- API docs: `https://api-doc.kleer.se/`
- Postman metadata: `https://api-doc.kleer.se/view/metadata/2s9YywgL6m`
- Postman collection: `https://api-doc.kleer.se/api/collections/11922723/2s9YywgL6m?environment=11922723-d718b016-0e8b-4900-85df-bbba28471ce1&segregateAuth=true&versionTag=latest`

## Authentication And Config

- Toki uses one server-side Kleer integration token. Regular users must never enter or store Kleer API tokens in Toki.
- Required backend settings:
  - `kleer.token` / `TOKI_KLEER__TOKEN`
  - `kleer.company_id` / `TOKI_KLEER__COMPANY_ID`
  - `kleer.base_url` / `TOKI_KLEER__BASE_URL` optional, defaults to production
- Use `TOKI_KLEER__BASE_URL=https://api.kleer.se/v1` when validating against the Kleer admin UI at `my.kleer.se`, including sandbox/test companies visible there.
- Do not use `https://test-api.kleer.se/v1` when expecting entries to show up in `my.kleer.se`; live validation on 2026-04-26 showed events written to `test-api` were readable from `test-api` but absent from the real API and admin UI for the same company/user ids.
- Kleer auth is per request through the `X-token` header.
- Send both `Accept: application/json` and `Content-Type: application/json`, including on GET requests. Kleer has returned XML from JSON endpoints when only `Accept` was sent.
- Live validation on 2026-04-17 showed the current Spinit test integration user belongs to company number `4875`, not `1`. Treat this as environment-specific configuration, not a hardcoded default.

## User Mapping

- Every Toki user must be mapped locally to a Kleer user before using time tracking.
- Normal time-tracking requests resolve the Kleer user id from:
  - authenticated Toki user
  - active local mapping
  - configured Kleer company id
  - server-side Kleer service account credentials
- Normal endpoints must never accept Kleer user ids from frontend request bodies or query strings.
- Missing mappings should return a clear not-connected response telling the user to contact an admin.
- Local storage:
  - `time_tracking_provider_users`: imported Kleer directory users
  - `time_tracking_user_links`: active Toki-user to Kleer-user mappings
- Partial unique indexes enforce one active mapping per `(user_id, provider)` and one active mapped local user per `(provider, provider_company_id, provider_user_id)`.
- Admin-only endpoints live under `/time-tracking/admin`:
  - `POST /kleer-users/import`
  - `POST /kleer-users/link-by-email`
  - `GET /kleer-users`
  - `PUT /user-links`
  - `DELETE /user-links/{userId}`
- Email matching only links active, imported Kleer users when the normalized email has exactly one unmapped Toki user and exactly one unmapped Kleer user. It does not overwrite existing manual mappings.

## Kleer Endpoints Used

- `GET /company/{companyId}/user/me`
- `GET /company/{companyId}/user`
- `GET /company/{companyId}/user/{userId}`
- `GET /company/{companyId}/user/foreign-id/{foreignId}`
- `GET /company/{companyId}/client-project`
- `GET /company/{companyId}/client-project?filter=active`
- `GET /company/{companyId}/activity`
- `GET /company/{companyId}/event`
- `GET /company/{companyId}/event/{eventId}`
- `PUT /company/{companyId}/event`
- `POST /company/{companyId}/event/{eventId}`
- `DELETE /company/{companyId}/event/{eventId}`
- `GET /company/{companyId}/event/statuses`
- `POST /company/{companyId}/event/approve`
- `POST /company/{companyId}/event/unlock`
- `GET /company/{companyId}/payroll/user/{userId}`
- `GET /company/{companyId}/payroll/user/{userId}/schedule/{startDate}/to/{endDate}`
- `GET /company/{companyId}/payroll/monthreport/user/{userId}/year/{year}/month/{month}`

## Events, Statuses, And Stats

- Toki-created Kleer events should always send a generated `foreign-id`. Live validation on 2026-04-21 showed `PUT /event` can return a generic `Tekniskt fel` 500 when `foreign-id` is omitted, even though the XSD marks it optional.
- Kleer statuses map directly to Toki `TimeEntryStatus`:
  - `Open` -> `open`
  - `Approved` -> `approved`
  - `Certified` -> `certified`
- Only `open` entries are editable. `approved` and `certified` entries are locked.
- `GET /event/statuses` exposes date-level statuses even when no event from the current Toki view is present. Use it to gate create/edit attempts before calling `PUT /event`.
  - Live validation on 2026-05-09: Pontus Backman (`131486`) on `2026-05-01` returned `APPROVED`; Martin Liljeberg (`129583`) returned `OPEN` after manually reopening `2026-05-09`.
- Weekly stats expose:
  - `workedHours`
  - `scheduledHours`
  - `remainingHours` (`scheduledHours - coveredHours`, negative once the period is over-covered)
- Weekly stats also expose estimated Kleer period flex fields:
  - `absenceHours`
  - `coveredHours`
  - `periodFlexHours`
- Toki estimates period flex as `coveredHours - scheduledHours`, where `coveredHours = workedHours + absenceHours`. `periodFlexHours` is a selected-period estimate, not Kleer's stored flex balance. Overtime activities adjust it; see Overtime Flex Factors.

## Locking

Toki's lock and unlock are Kleer's `POST /event/approve` and `POST /event/unlock`, with `{ "user-id": { "id": 1 }, "start-date": "...", "end-date": "..." }`. `POST /event/certify` takes the same body; Toki does not call it. Validated against `test-api` on 2026-10-30; production has not been exercised:

- A range must stay inside one calendar month, otherwise Kleer answers `500` with `Start month and end month must be the same`. This is why Kleer's own menu splits a week crossing a month end. The adapter splits ranges and sends one request per month, so a failure can leave earlier months locked. Locking is idempotent, so a retry finishes the job.
- A reversed range is accepted with `200` and acts on its mirror image. The domain service rejects it.
- Every calendar day counts. On 2026-10-30 production had a status for every day of the previous three months, empty weekends included, and Kleer's week page reported a week ending in an open empty Saturday as not locked, while its month page still said `Godkänd`. Toki treats a period as done only when all its days are locked.
- Locking covers empty and future days. `GET /event/statuses` omits days that were never locked; once locked or unlocked they are listed, as `OPEN` after an unlock.
- A locked day refuses new and edited events with a `500`.
- Locking over a day certified by someone else leaves it certified.
- Unlocking a day certified by someone else answers `200` with a `message` listing the refused days and leaves them certified, so read the statuses back. Two weekend days in a mixed range opened anyway; unexplained, so Toki sends only approved days. A day the integration account certified itself could be unlocked.
- Kleer records the integration account, not the person, as `registration-user` on the events it locks.

## Flex Balance

- Kleer support said on 2026-04-27 that the flex balance was not available through the API. It is now: `GET /payroll/user/{userId}` returns `comp-time-balance`, the comp time (flex) balance in hours, negative when the employee owes hours. It reads the same from the production and test APIs.
- The balance is not live. It is the closing balance (`Utgående kompsaldo`) of the latest monthly payroll report, so it accounts for every day through the end of that report's month. Live validation on 2026-10-19: the balance was `101.0930` while October time was approved but not yet in a report, and stayed unchanged as time was booked that day.
- `GET /payroll/monthreport/user/{userId}/year/{year}/month/{month}` exists for each month with a report. `year` and `month` are the report's payout month, and `month` is 0-based: Kleer's XSD comments the field `January = 0, December = 11`. The Kleer UI names the report by the same payout month, and it covers the time of the month before, so its "Oktober 2026" report is API `2026/9` and covers September. For January through November the API month therefore equals the covered month's usual number (November 2026's time is at `2026/11`). December's time is at month 0 of the next year, so December 2026's is at `2027/0`. That is inferred: no December report existed when `2027/0` answered `404` on 2026-11-30. `KleerClient` takes the payout month as a `time::Month` and sends the 0-based number; the adapter maps each covered month to its payout month.
- On 2026-11-30 the month report answered months outside 0–11 with status `500` and `{"message":"InvalidMonthException: Värde 12 är en ogiltig månad"}`, on both the production and test APIs. That is a wrong request, not a missing report, and the adapter must not treat it as missing: asking for December as month 12 would step back to November even when December's report exists and `comp-time-balance` includes it, so December's flex would count twice. A month without a report answers `{"message":"The requested resource was not found"}`, with status `500` when first observed and `404` on 2026-11-02. The adapter treats both as missing.
- Kleer's monthly change in the balance equals Toki's period estimate for that month: August 2026 `107.73 -> 113.80` (`+6.07`, with 80 h absence) and September 2026 `113.80 -> 101.09` (`-12.71`, with 24 h absence) both matched `periodFlexHours` exactly.
- `GET /time-tracking/flex-balance?through=` therefore reports a preliminary balance: `comp-time-balance`, settled through the end of the latest month with a report (looked up backwards from the current month, at most 6 months), plus `periodFlexHours` from the next day through `through`. Kleer only exposes the current balance, so a `through` before the settled day answers `400`. Without a balance or a report in that window it answers `404`.
- A report settles the balance as soon as it exists, before it is approved. Live validation on 2026-11-02: the October report was listed by `GET /payroll/monthreport/open` with no `approved` or `certified` field, and `comp-time-balance` had already moved `101.093 -> 109.153` (`+8.06`), matching October's `periodFlexHours` exactly. The UI's "November 2026" report showed `Ingående kompsaldo` `101,09` and `Utgående kompsaldo` `109,15`, and said the salary was still `under justering`. Whether a later adjustment changes the balance has not been observed. So Toki counts any existing report as settled, and production answered `settledThrough` `2026-10-31` with an estimate only from November 1. Approved reports are not listed as open and carry `approved` and `certified` fields.
- Absence hours come from projectless normal Kleer events whose activity id resolves to a known absence activity. Project-backed events count as worked hours; unknown projectless events count as neither worked nor absence hours.
- Weekly scheduled hours come from the payroll schedule endpoint. Use `actual-hours` from `payroll-user-schedule-metadatas`; it accounts for employment rate and bank holidays.

## Overtime Flex Factors

- Some activities give more or less flex than an hour per booked hour. The activity, not the project, decides. Kleer's API exposes no factor, only the name and a free-text description, so `KLEER_FLEX_FACTORS` in the adapter lists them by exact trimmed name; every other activity counts 1. A renamed or new overtime activity counts 1 until it is added there.
- Factors:
  - `Övertid - Enkel, vardag 06-20` and `Övertid - Kvalificerad, övrig tid` are paid out: 0
  - `Övertid, komptid 1:1.5`: 1.5
  - `Övertid, komptid 1:2`: 2
- Live validation on 2026-12-01: with these factors the November 2026 estimates matched the change in settled balances exactly, for both kinds of paid overtime and for 1:2. 1:1.5 had not been booked; its factor is taken from its name.
- The factor changes only flex. Worked, covered and remaining hours stay the booked hours, so a week can have nothing remaining and still be short on flex when part of it is paid overtime.
- Activities, time entries and the active timer carry `flexFactor`. A timer's comes from its stored activity name, so reading the timer needs no Kleer request.
- Not covered, and counted as 1: travel compensation (`Restidsersättning …`) and on-call (`Beredskap …`) activities. Nobody had booked them between May and November 2026, so what Kleer does with them is unknown.

## Absence Reporting

- Toki reports absences through Kleer normal `event` API entries with no `client-project`, matching the weekly time-report UI flow.
- Absences are Kleer-only in the first release. There is no local persistence, audit table, or multi-day grouping table.
- Multi-day reporting creates one independent projectless Kleer event per day.
- Absence activity ids are resolved from `GET /activity` by exact trimmed Swedish activity name. Production code must not hardcode ids. `Sjuk` was observed as activity id `96858`, but this is only a fixture/example.
- Activity-name mapping:
  - `paternityLeave` -> `10 dagar vid barns födelse`
  - `parentalLeave` -> `Föräldraledighet`
  - `furlough` -> `Permission`
  - `vacation` -> `Semester`
  - `sick` -> `Sjuk`
  - `leaveOfAbsence` -> `Tjänstledig`
  - `leaveOfAbsenceVacationEarned` -> `Tjänstledig (Semestergrundande)`
  - `childcare` -> `VAB`
  - `closeRelativeCare` -> `Vård av nära anhörig`
  - `otherLeave` -> `Övrig frånvaro`
  - `otherLeaveVacationNotEarned` -> `Övrig frånvaro (Semestergrundande)`
- Listing returns projectless events whose activity id maps to one of the resolved absence activities. Project-backed events and unknown projectless events are ignored.
- Deletion is allowed only for the mapped user’s projectless events with a resolved absence activity id. The adapter fetches the event by id and validates ownership, projectlessness, and activity before calling Kleer delete.
- `PARENTAL_LEAVE` and `CHILDCARE` require a non-empty child name.
- Child options come from the mapped Kleer user's payroll employment contract:
  `GET /payroll/user/{userId}` returns a `children` collection whose child entries
  have `name` and may omit `birth-date`. The normal event API still writes the
  child as a string field, so Toki sends the selected registered child name.
- Kleer's docs also expose `PUT /payroll/user/{userId}/child` to register a child
  with `name` and `birth-date`, but Toki currently only reads registered children.
- Normal Kleer event writes send `comment`; send an empty string when the user did not enter one.
- Use payroll schedule `actual-hours` only as the default per-day absence hours. Missing schedule days default to `0`, and users may manually override hours.
- Existing same-day absence events are allowed and additive. Kleer remains the source of truth.

## Project And Activity Rules

- Kleer projects can restrict activities globally at the project level and per user.
- Activity pickers should respect project restrictions for the mapped Kleer user.
- Live validation on 2026-05-12 showed project-level `activities` can be empty while
  user-level `users[].activities` contains the allowed activities for that user. Example:
  `XYZ` had `all-activities: false`, `activities: []`,
  and Johnny Clayton (`123456`) had user activity `12345`
  (`Maintenance/Operations/Support – time bank`). Treat a non-empty user activity list as
  allowed when the project activity list is empty; intersect only when both lists are non-empty.
- Kleer JSON payloads use kebab-case field names and plain `YYYY-MM-DD` dates. Prefer explicit serde helpers over implicit date serialization.
- AI usage project mappings (`/ai-usage/project-mappings`) offer and validate against every active company project through `KleerProjectCatalog` (`TimeTrackingProjectCatalog` port), not the per-user bookable list. It shares the adapters' 5-minute active-project cache and needs no user mapping. Each mapping stores the provider (`kleer`), the company id and the project name at save time; only mappings for the configured company resolve, others are listed as stale. Missing Kleer credentials are logged once at startup, and mapping requests then answer `503 time tracking is not configured`.

## Main Repo Touchpoints

- Raw client: `kleer/src/client.rs`
- Kleer types: `kleer/src/types.rs`
- Backend adapter: `toki-api/src/adapters/outbound/kleer/`
- Service factory: `toki-api/src/factory.rs`
- Config: `toki-api/src/config.rs`, `toki-api/config/base.yaml`
- Mapping repository: `toki-api/src/repositories/time_tracking_user_link_repo.rs`
- Mapping migration: `toki-api/migrations/20260421120000_add_time_tracking_user_links.sql`
- Admin and connection routes: `toki-api/src/routes/time_tracking/admin.rs`, `toki-api/src/routes/time_tracking/connection.rs`
- Frontend API types: `app/src/lib/api/queries/time-tracking.ts`, `app/src/lib/api/mutations/time-tracking.ts`
- Mapping UI: `app/src/routes/_layout/time-tracking/-components/time-tracking-settings.tsx`
