---
layout: ../layouts/GuideLayout.astro
title: systomic CLI usage
lede: Run systomic design system checks through the Oxlint and Stylelint CLIs in your project.
---

systomic is a plugin for existing linters. It does not ship a separate `systomic` executable. Install and configure it using the [installation guide](/installation), then invoke your project's Oxlint or Stylelint command.

## Install and configure

```sh
pnpm add -D systomic oxlint
```

Extend `./node_modules/systomic/configs/recommended.json` in `.oxlintrc.json`. Add the suggestions preset if you want the optional warning-only checks. See the [API reference](/api) for all preset entry points and [Configuration](/configuration) for project settings.

## Check project code

```sh
pnpm oxlint
```

For CSS and SCSS, install Stylelint, extend `systomic/configs/stylelint.mjs` in `stylelint.config.mjs`, then run:

```sh
pnpm stylelint "src/**/*.{css,scss}"
```

## Apply supported fixes

```sh
pnpm oxlint --fix
```

Review the resulting diff and rerun the checks. Some rules provide automatic fixes; others require a component or interaction change. Check each [rule page](/rules) before assuming a finding can be fixed automatically. Agents should preserve project configuration and use the project's package manager and existing scripts when available.
