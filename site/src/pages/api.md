---
layout: ../layouts/GuideLayout.astro
title: systomic API reference
lede: The systomic surface consists of the standalone CLI binary, the `systomic.json` configuration contract, shared design-system config packages, JSON output, and component annotations.
---

systomic runs locally in your project as a standalone Rust CLI. There is no hosted HTTP API, API key, or remote server required.

## Package and binaries

- `systomic` (npm dist-tag `next` for v1 alpha): ships the `systomic` CLI wrapper, JSON Schema (`systomic/schema.json`), and optional platform binary dependencies.
- `@systomic/darwin-arm64`, `@systomic/darwin-x64`, `@systomic/linux-x64-gnu`, `@systomic/linux-x64-musl`, `@systomic/linux-arm64-gnu`, `@systomic/linux-arm64-musl`, `@systomic/win32-x64-msvc`, `@systomic/win32-arm64-msvc`: prebuilt native Rust binaries installed automatically for your OS and CPU.

Start with [Installation](/installation) for setup and [CLI reference](/cli) for commands and exit codes.

## Configuration contract

Configure systomic in `systomic.json` or `systomic.jsonc`. The [Configuration reference](/configuration) documents `extends`, `styling`, `resolve`, `overlays`, `rules`, `overrides`, and `ignore`.

Design-system packages can publish a reusable config so consumer apps only write `"extends": ["@acme/design-system"]`:

```json
{
  "name": "@acme/design-system",
  "systomic": "./systomic.json",
  "exports": {
    "./systomic.json": "./systomic.json"
  }
}
```

The machine-readable JSON Schema is served at [schema.json](/schema.json) and can also be printed with `systomic schema`.

## JSON output and rule metadata

For tooling and CI scripts, pass `--reporter json` to `systomic check` or `--json` to `systomic rules`:

```sh
systomic check --reporter json
systomic rules --json
```

## Component contracts

The [Annotations reference](/annotations) describes `@systomic-allow`, `@systomic-disallow`, `@systomic-child-allow`, `@systomic-child-disallow`, `@systomic-icons`, `@systomic-parts`, `@systomic-inside`, `@systomic-replaces`, and `@systomic-overlay` directly on component declarations. [Styling](/styling) explains how classes, StyleX, CSS modules, and stylesheets are traced.

## Source and support

The official source is [iduuck/systomic on GitHub](https://github.com/iduuck/systomic). Report incorrect diagnostics with a minimal example in [GitHub Issues](https://github.com/iduuck/systomic/issues). Agents can start with [llms.txt](/llms.txt) and request any page with `Accept: text/markdown`.
