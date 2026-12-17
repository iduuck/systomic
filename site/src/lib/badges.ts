export type BadgeKind = "rule" | "suggestion" | "error" | "warn" | "css" | "autofix";

export const badgeLabels: Record<BadgeKind, string> = {
  rule: "Rule",
  suggestion: "Suggestion",
  error: "Error",
  warn: "Warning",
  css: "CSS / SCSS",
  autofix: "Autofix",
};

export const badgeIcons: Record<BadgeKind, string> = {
  // Ruler
  rule: '<rect x="1.75" y="5" width="12.5" height="6" rx="1.25"/><path d="M4.75 5v2.25M7.75 5v3M10.75 5v2.25"/>',
  // Light bulb
  suggestion:
    '<path d="M5.75 11.25h4.5M6.5 13.75h3"/><path d="M5.6 9.4A4 4 0 1 1 10.4 9.4c-.4.35-.65.85-.65 1.35v.5h-3.5v-.5c0-.5-.25-1-.65-1.35Z"/>',
  // Circle with a cross
  error: '<circle cx="8" cy="8" r="6.25"/><path d="m5.75 5.75 4.5 4.5m0-4.5-4.5 4.5"/>',
  // Triangle with a mark
  warn: '<path d="M7.13 2.5a1 1 0 0 1 1.74 0l5.2 9.25A1 1 0 0 1 13.2 13.25H2.8a1 1 0 0 1-.87-1.5Z"/><path d="M8 6.25v3M8 11.1v.01"/>',
  // Braces
  css: '<path d="M5.5 2.5c-1.25 0-1.75.6-1.75 1.75v1.5c0 1-.5 1.75-1.5 2.25 1 .5 1.5 1.25 1.5 2.25v1.5c0 1.15.5 1.75 1.75 1.75M10.5 2.5c1.25 0 1.75.6 1.75 1.75v1.5c0 1 .5 1.75 1.5 2.25-1 .5-1.5 1.25-1.5 2.25v1.5c0 1.15-.5 1.75-1.75 1.75"/>',
  // Sparkle
  autofix: '<path d="M8 2.25c.4 2.9 1.85 4.35 4.75 4.75-2.9.4-4.35 1.85-4.75 4.75C7.6 8.85 6.15 7.4 3.25 7 6.15 6.6 7.6 5.15 8 2.25Z"/><path d="M12.75 11.5v2.5M11.5 12.75H14"/>',
};
