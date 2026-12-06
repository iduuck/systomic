---
"systomic": patch
---

`dropdown-scroll-padding`: a popover only counts as a dropdown when it lists items (`role="option"` / `"menuitem"`, focusable elements such as `<button>` or `<a href>`, item components such as `Select.Item`, also through components in the same file), or carries `role="listbox"` / `"menu"`, so popovers with only text are no longer reported. In CSS a selector that only names a popover no longer counts. Padding on the content of the scrolling element is now found too: a single wrapping child (`<div className="p-1">`), classes for children (`*:p-1`, `**:data-[slot=scroll-area-content]:p-1`), and scroll areas (`ScrollArea`, `ScrollArea.Viewport`), where the fix goes to the viewport's class attribute (`viewportClassName`). On a scroll area only scroll padding on the viewport counts.
