---
"systomic": minor
---

Add the `no-reach-in` rule (recommended, `warn`). It reports classes on a sealed component's call site that style what is inside it, like `<Button className="[&_svg]:size-5">`, `[&>div]:p-6` or `*:p-2`, which `component-overrides` and `component-icons` don't see. Components opt in with `/** @systomic-sealed */` (with an optional `except:` allowlist) or through the rule's `components` option.
