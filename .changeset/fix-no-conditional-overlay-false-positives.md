---
"systomic": patch
---

Fix `no-conditional-overlay` false positives when components contain `<Tooltip>` in callbacks or wrap trigger-based `<Tooltip>` components, and when an overlay already receives a dynamic `open={...}` prop independent of the outer guard condition.
