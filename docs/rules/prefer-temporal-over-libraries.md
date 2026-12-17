# `prefer-temporal-over-libraries`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `warn` | no |

Reports imports of date libraries, since Temporal covers parsing, time zones, math and formatting. Companion of [`prefer-temporal`](prefer-temporal.md), split out so it can be switched off or narrowed down on its own during a migration.

```ts
import { addDays, format } from "date-fns";   // reported
import dayjs from "dayjs";                     // reported
```

Reported: `import` (also subpaths like `date-fns/locale`, `dayjs/plugin/utc`), `export … from`, `import()` and `require()`. Type-only imports are fine.

Default libraries: `moment`, `moment-timezone`, `dayjs`, `date-fns`, `date-fns-tz`, `@date-fns/*`, `luxon`, `spacetime`, `timeago.js`. The message names what Temporal offers instead of the library.

| Option | Default |
| --- | --- |
| `libraries` | the list above (replaces it; `*` globs) |
| `allow` | `[]`: libraries to keep for now |
| `ignore` | `[]`: file globs relative to `systomic.json`; see [ignoring files](/configuration#ignoring-files-and-overrides) |
