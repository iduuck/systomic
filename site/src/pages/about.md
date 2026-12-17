---
layout: ../layouts/GuideLayout.astro
title: About systomic
lede: systomic is an open-source standalone Rust linter for checking design-system contracts in UI code.
---

systomic turns a design system into fast, repeatable checks. Powered by Oxc for JavaScript, TypeScript, and JSX and Raffia for CSS and SCSS, it checks component contracts, animation budgets, focus behavior, sizing, and scale tokens in one pass. The goal is to catch recurring interface mistakes while the code is being written, both for humans and for coding agents.

## Project and maintainers

The project is developed publicly in [iduuck/systomic on GitHub](https://github.com/iduuck/systomic). The repository contains the Rust workspace, tests, examples, license, and release history. The software is distributed under the [MIT license](https://github.com/iduuck/systomic/blob/main/LICENSE). Many rules grew out of the design engineering notes shared by [@n___vc](https://x.com/n___vc); rules that build on other people's work credit them in their own documentation.

## What the project provides

A single native CLI checks `.js`, `.jsx`, `.ts`, `.tsx`, `.css`, `.scss`, `.astro`, `.vue`, and `.svelte` files. Built-in `recommended` and `suggestions` presets separate strict design-system contracts from optional warnings, and `systomic hook` wires the checks straight into coding agents. Read the [installation guide](/installation), [configuration reference](/configuration), and [rule documentation](/rules) to evaluate the fit for your codebase.

For questions and bug reports, use the public channels listed on the [Contact page](/contact). The [Privacy page](/privacy) describes what this documentation site's code stores and which external services are involved.
