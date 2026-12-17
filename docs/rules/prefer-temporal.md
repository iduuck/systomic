# `prefer-temporal`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `warn` | no |

Use [Temporal](https://tc39.es/proposal-temporal/docs/) instead of `Date`. Temporal is immutable, counts months from 1, keeps a moment in time (`Instant`), a moment in a zone (`ZonedDateTime`) and a calendar date (`PlainDate`) apart, and parses strings the same way everywhere.

There is no autofix: which Temporal type replaces a `Date` depends on what it means. Each message names the replacement for the pattern and the trap it avoids.

| Code | Message points to |
| --- | --- |
| `new Date()` | `Temporal.Now.instant()`, `Temporal.Now.zonedDateTimeISO()`, `Temporal.Now.plainDateISO()` |
| `new Date("2026-12-02")` | Parsed as UTC midnight, can show the previous day locally. Use `Temporal.PlainDate.from(...)` |
| `new Date("2026-12-02T10:00")` | Parsed in the local zone. Use `Temporal.PlainDateTime.from(...)` or `ZonedDateTime.from(...)` |
| `new Date(2026, 0, 15)` | Months count from 0. Use `Temporal.PlainDate.from({ year: 2026, month: 1, day: 15 })` (with your literals) |
| `new Date(ms)` | `Temporal.Instant.fromEpochMilliseconds(ms)` |
| `Date()`, `Date.parse()`, `Date.UTC()` | `Temporal.Now…toString()`, `Temporal.Instant.from()`, `ZonedDateTime` with `timeZone: "UTC"` |
| `: Date` (props, interfaces, tuples, …) | Pick `Instant`, `ZonedDateTime`, `PlainDate` or `PlainDateTime` |
| `x instanceof Date` | `instanceof Temporal.Instant` / … |

Not reported:

- `Date.now()`: just a number, fine for timings and cache keys. Report it with `allowDateNow: false`.
- Converting back at a boundary: `new Date(instant.epochMilliseconds)`.
- A local `Date` (imported, class, type alias).
- Files in `ignore`, for example database code where the ORM hands out `Date`s.

## Safari and polyfills

Chrome / Edge 144+, Firefox 139+ and Node 26+ ship Temporal. Stable Safari, and with it every browser on iOS, doesn't yet, so browser code needs a polyfill (`temporal-polyfill` is small; `@js-temporal/polyfill` is the reference implementation, about 100KB gzipped).

With `source`, the global `Temporal` is reported and `systomic check --fix` adds the import:

```jsonc
// systomic.json
"prefer-temporal": ["warn", { "source": "temporal-polyfill" }]
```

## Comparing Temporal values

`a < b` throws a `TypeError` for Temporal objects (their `valueOf` throws on purpose), and `a === b` only compares identity. Use `Temporal.PlainDate.compare(a, b)` and `a.equals(b)`. This rule doesn't check comparisons yet.

| Option | Default |
| --- | --- |
| `source` | unset: the global `Temporal` is fine |
| `allowDateNow` | `true` |
| `ignore` | `[]`: file globs relative to `systomic.json`; see [ignoring files](/configuration#ignoring-files-and-overrides) |

See also [`prefer-temporal-over-libraries`](prefer-temporal-over-libraries.md).
