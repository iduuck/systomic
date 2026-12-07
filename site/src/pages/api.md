---
layout: ../layouts/GuideLayout.astro
title: systomic API reference
lede: The systomic plugin API consists of Oxlint rules, Stylelint rules, configuration presets, and component annotations.
---

systomic provides design system lint rules that run in your own project. Its API is the configuration and plugin interface consumed by Oxlint and Stylelint. There is no hosted HTTP API, API key, or systomic MCP server to connect to.

## Package entry points

- `systomic`: the Oxlint JavaScript plugin, registered by the bundled presets.
- `systomic/stylelint`: the companion Stylelint plugin for CSS and SCSS.
- `systomic/configs/recommended.json`: design system checks with error or warning severity.
- `systomic/configs/suggestions.json`: optional good-practice checks that only warn.
- `systomic/configs/stylelint.mjs`: the Stylelint preset.

Start with [Installation](/installation) for the complete setup and [systomic CLI usage](/cli) for commands to run the checks.

## Configuration API

Set shared project options in `settings.systomic` in `.oxlintrc.json`. The [Configuration reference](/configuration) describes alias resolution, component mapping, and available settings. Configure individual checks under `rules` with the `systomic/` prefix, for example `"systomic/focus-visible": "error"`.

Every [rule reference](/rules) documents its default severity, supported styling forms, examples, and options. Read the relevant rule before changing settings or applying a fix; different checks support different automatic fixes.

## Component contracts

The [annotation API](/annotations) describes allowed props, styles, required parts, and overlays directly on components. The linter reads these declarations and checks call sites. [Styling support](/styling) explains how classes and styles are traced through variables, imports, and stylesheets.

## Source and support

The official source is [iduuck/systomic on GitHub](https://github.com/iduuck/systomic). Report incorrect diagnostics with a minimal example in [GitHub Issues](https://github.com/iduuck/systomic/issues). Agents can start with [llms.txt](/llms.txt) and request this page with `Accept: text/markdown`.
