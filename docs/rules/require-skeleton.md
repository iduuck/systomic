# `require-skeleton`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `warn` | no |

Content that is still loading renders a skeleton with its final size, not nothing. When a component renders nothing while loading, the content pops in afterwards and pushes everything around it: a layout shift.

```tsx
const { data } = useQuery(userQuery);

{data && <span>{data.name}</span>}                                    // reported
{data ? <span>{data.name}</span> : <Skeleton className="h-4 w-24" />} // fine
```

> `data` renders nothing while loading, then the content pops in and shifts the layout. Render a skeleton with the final size while loading.

## How it decides

The rule evaluates each condition as it would be **while loading**:

- loading flags are `true`: `isLoading`, `isPending`, `isFetching`, `loading`, `isUserLoading`, `query.isPending`, … (`loadingPattern`),
- data from a query hook is `undefined`: `data` (also renamed, `{ data: user }`) from `useQuery`, `useInfiniteQuery`, `useSWR`, tRPC `api.x.useQuery()`, `useFetch…`, `useLiveQuery`, `query.data`, and Convex-style `const tasks = useQuery(…)`, plus hooks in `hooks`,
- `status` is `"pending"`, and `query.isSuccess` is `false`; error state (`query.isError`, `error`, `failureReason`, `status === "error"`, …) is unknown, as it is also falsy once the data is loaded.

Anything else is unknown. Only when the result is certain, and the branch shown while loading renders nothing, is it reported:

- `{data && <Content />}`, `{!isLoading && <Content />}`, `{data?.user && <Avatar />}`, `{data && isAdmin && <Badge />}`,
- `{isLoading ? null : <Content />}`, `{data ? <Content /> : undefined}`, `{status === "pending" ? null : …}`, `{tasks !== undefined && …}`,
- early returns in components: `if (!data) return null`, `if (isPending) return;`,
- `<Suspense>` without a `fallback`, or with `fallback={null}`.

## Not reported

- Loading indicators and skeletons: `{isLoading && <Spinner />}`, `isLoading ? <Skeleton /> : …`.
- Conditions that don't depend on loading: optional content (`user.bio ? … : null`), errors (`{query.isError && <ErrorMessage />}`), local state, props (`if (!user) return null`).
- Empty states: `{data?.length === 0 && <EmptyState />}` only shows after loading, by design.
- Suspense hooks (`useSuspenseQuery`), which always have data.
- Overlays (`{data && <Dialog />}`): they don't shift the layout. See [`no-conditional-overlay`](no-conditional-overlay.md).

| Option | Default |
| --- | --- |
| `hooks` | `[]`: extra hooks whose result (or its `data`) is `undefined` while loading, for example `["useProject"]` |
| `loadingPattern` | regex for loading flags, replaces the default |
| `ignore` | `[]`: file globs relative to `systomic.json`; see [ignoring files](/configuration#ignoring-files-and-overrides) |
