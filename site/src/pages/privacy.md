---
layout: ../layouts/GuideLayout.astro
title: systomic privacy
lede: How this documentation site's code handles browser preferences, search, and links to external services.
---

## Documentation site

The systomic documentation is served through Cloudflare. Requests to load pages and assets reach that provider, which necessarily receives connection information such as an IP address and request headers. Hosting, security, and logging behavior can depend on Cloudflare account settings. See [Cloudflare's privacy policy](https://www.cloudflare.com/privacypolicy/) for the provider's practices. This page does not specify a retention period for hosting logs because that setting is not defined in this site's source code.

## Browser storage and search

The site's theme control stores your light, dark, or system preference in your browser's local storage under the key `theme`. The page reads that preference on later visits. You can remove it through your browser's site-data controls. The documentation search filters an index included in the page locally in your browser; the site's search code does not send your query to a search service. The current site code does not include an analytics script, advertising tracker, account registration form, or payment form.

## External services

Links to GitHub, X, package registries, and AI assistants take you to services governed by their own policies. Choosing an agent action may pass a documentation link or setup prompt to the selected service. Review that service's policy before sharing project information. Reports posted to GitHub Issues are public; avoid including personal data, private code, or credentials.

## Questions

Use the project links on the [Contact page](/contact) for questions or corrections about this notice. This notice describes the behavior visible in the documentation source; it does not claim that third-party providers collect no data or that their account settings have been audited.
