---
layout: ../layouts/GuideLayout.astro
title: About systomic
lede: systomic is an open-source Oxlint plugin with a Stylelint companion for checking design system contracts in UI code.
---

systomic turns a design system into checks that run alongside your existing linter. It checks component contracts, animation duration, focus behavior, sizing, and styles from your scale. The goal is to catch recurring interface mistakes while the code is being written, with findings that point to the relevant rule and examples.

## Project and maintainers

The project is developed publicly in [iduuck/systomic on GitHub](https://github.com/iduuck/systomic). The repository contains the implementation, tests, examples, license, and release history. The software is distributed under the [MIT license](https://github.com/iduuck/systomic/blob/main/LICENSE). Many rules grew out of the design engineering notes shared by [@n___vc](https://x.com/n___vc); rules that build on other people's work credit them in their own documentation.

## What the project provides

The Oxlint plugin checks JavaScript and TypeScript UI code. The optional Stylelint companion covers supported checks in CSS and SCSS. Presets separate design system contract checks from optional suggestions, so teams can choose how to roll them out. Read the [API reference](/api), [installation guide](/installation), and [rule documentation](/rules) to evaluate the fit for your codebase.

For questions and bug reports, use the public channels listed on the [Contact page](/contact). The [Privacy page](/privacy) describes what this documentation site's code stores and which external services are involved.
