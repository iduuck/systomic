import rule from "../src/rules/letter-spacing.ts";
import { ruleTester } from "./rule-tester.ts";

const stylex = `import * as stylex from "@stylexjs/stylex";\n`;

ruleTester.run("letter-spacing", rule, {
  valid: [
    // Tailwind within default -2% to 0% range
    `<span className="tracking-normal" />`,
    `<span className="-tracking-normal" />`,
    `<h1 className="tracking-[-0.02em]" />`,
    `<h1 className="tracking-[-0.015em]" />`,
    `<h1 className="tracking-[0em]" />`,
    `<h1 className="tracking-[0]" />`,
    `<h1 className="tracking-[normal]" />`,
    `<h1 className="-tracking-[0.02em]" />`,
    `<h1 className="tracking-[-2%]" />`,
    `<h1 className="tracking-[-1.5%]" />`,
    `<h1 className="tracking-[0%]" />`,
    `<h1 className="tracking-[-0.32px]" />`,
    `<h1 className="tracking-[-0.02rem]" />`,
    `<h1 className="tracking-[-0.04ch]" />`,
    `<h1 className="tracking-[-0.24pt]" />`,
    // Font size on the same element widens the allowed px/rem magnitude
    `<h1 className="text-4xl tracking-[-0.72px]" />`,
    `<h1 className="text-4xl tracking-[-0.04rem]" />`,
    // Arbitrary CSS property within range
    `<h1 className="[letter-spacing:-0.01em]" />`,
    `<h1 className="[letter-spacing:normal]" />`,
    // Dynamic / token values are skipped
    `<span className="tracking-(--eyebrow-tracking)" />`,
    `<span className="tracking-[var(--tracking)]" />`,
    `<span style={{ letterSpacing: "var(--tracking)" }} />`,
    `<span style={{ letterSpacing: "calc(-0.01em + 1px)" }} />`,
    `<span style={{ letterSpacing: "inherit" }} />`,
    `<span style={{ letterSpacing: "initial" }} />`,
    // Inline styles within range
    `<span style={{ letterSpacing: 0 }} />`,
    `<span style={{ letterSpacing: -0.32 }} />`,
    `<span style={{ letterSpacing: "normal" }} />`,
    `<span style={{ letterSpacing: "-0.02em" }} />`,
    `<span style={{ letterSpacing: "-2%" }} />`,
    `<span style={{ letterSpacing: "-0.02rem" }} />`,
    `<span style={{ fontSize: 36, letterSpacing: -0.72 }} />`,
    `<span style={{ fontSize: "24px", letterSpacing: "-0.48px" }} />`,
    // Negative viewport unit cannot be proven below -2%
    `<span style={{ letterSpacing: "-0.1vw" }} />`,
    // Motion keyframes within range
    `<motion.h1 animate={{ letterSpacing: ["-0.02em", "0em"] }} />`,
    // Custom config range
    { code: `<span className="tracking-wider" />`, options: [{ max: "5%" }] },
    { code: `<h1 className="tracking-tight" />`, options: [{ min: "-0.03em" }] },
    { code: `<span style={{ letterSpacing: "1px" }} />`, options: [{ max: "1px" }] },
    { code: `<span style={{ letterSpacing: "-0.4px" }} />`, options: [{ baseFontSize: 20 }] },
    { code: `<span className="tracking-heading" />`, options: [{ trackings: { heading: "-0.015em" } }] },
    { code: `<h1 className="text-display tracking-[-0.96px]" />`, options: [{ fontSizes: { display: 48 } }] },
  ],
  invalid: [
    // Positive Tailwind eyebrow tracking
    {
      code: `<span className="text-xs uppercase tracking-wider">New</span>`,
      errors: [
        {
          messageId: "outOfRange",
          data: { found: "tracking-wider", value: "5%", direction: "above", min: "-2%", max: "0%" },
          suggestions: [
            {
              messageId: "replace",
              data: { replacement: "tracking-normal" },
              output: `<span className="text-xs uppercase tracking-normal">New</span>`,
            },
          ],
        },
      ],
    },
    // Too tight Tailwind step
    {
      code: `<h1 className="tracking-tight">Title</h1>`,
      errors: [
        {
          messageId: "outOfRange",
          data: { found: "tracking-tight", value: "-2.5%", direction: "below", min: "-2%", max: "0%" },
          suggestions: [
            {
              messageId: "replace",
              data: { replacement: "tracking-[-0.02em]" },
              output: `<h1 className="tracking-[-0.02em]">Title</h1>`,
            },
          ],
        },
      ],
    },
    // Negative Tailwind prefix flips sign
    {
      code: `<span className="-tracking-tight" />`,
      errors: [
        {
          messageId: "outOfRange",
          data: { found: "-tracking-tight", value: "2.5%", direction: "above", min: "-2%", max: "0%" },
          suggestions: [
            {
              messageId: "replace",
              data: { replacement: "tracking-normal" },
              output: `<span className="tracking-normal" />`,
            },
          ],
        },
      ],
    },
    {
      code: `<span className="-tracking-wide" />`,
      errors: [
        {
          messageId: "outOfRange",
          data: { found: "-tracking-wide", value: "-2.5%", direction: "below", min: "-2%", max: "0%" },
          suggestions: [
            {
              messageId: "replace",
              data: { replacement: "tracking-[-0.02em]" },
              output: `<span className="tracking-[-0.02em]" />`,
            },
          ],
        },
      ],
    },
    // Variants and cn()
    {
      code: `<span className={cn("tracking-[0.05em]", open && "md:hover:tracking-widest")} />`,
      errors: [
        {
          messageId: "outOfRange",
          data: { found: "tracking-[0.05em]", value: "5%", direction: "above", min: "-2%", max: "0%" },
          suggestions: [
            {
              messageId: "replace",
              data: { replacement: "tracking-normal" },
              output: `<span className={cn("tracking-normal", open && "md:hover:tracking-widest")} />`,
            },
          ],
        },
        {
          messageId: "outOfRange",
          data: { found: "md:hover:tracking-widest", value: "10%", direction: "above", min: "-2%", max: "0%" },
          suggestions: [
            {
              messageId: "replace",
              data: { replacement: "md:hover:tracking-normal" },
              output: `<span className={cn("tracking-[0.05em]", open && "md:hover:tracking-normal")} />`,
            },
          ],
        },
      ],
    },
    // Arbitrary Tailwind units: rem, px, %, pt, mm, ch, length: prefix
    {
      code: `<span className="tracking-[0.1rem]" />`,
      errors: [{ messageId: "outOfRange", data: { found: "tracking-[0.1rem]", value: "10%", direction: "above", min: "-2%", max: "0%" } }],
    },
    {
      code: `<span className="tracking-[1px]" />`,
      errors: [{ messageId: "outOfRange", data: { found: "tracking-[1px]", value: "6.25%", direction: "above", min: "-2%", max: "0%" } }],
    },
    {
      code: `<span className="tracking-[2%]" />`,
      errors: [{ messageId: "outOfRange", data: { found: "tracking-[2%]", value: "2%", direction: "above", min: "-2%", max: "0%" } }],
    },
    {
      code: `<span className="tracking-[-3%]" />`,
      errors: [{ messageId: "outOfRange", data: { found: "tracking-[-3%]", value: "-3%", direction: "below", min: "-2%", max: "0%" } }],
    },
    {
      code: `<span className="tracking-[length:0.04em]" />`,
      errors: [{ messageId: "outOfRange", data: { found: "tracking-[length:0.04em]", value: "4%", direction: "above", min: "-2%", max: "0%" } }],
    },
    // Arbitrary CSS property
    {
      code: `<span className="[letter-spacing:0.08em]" />`,
      errors: [
        {
          messageId: "outOfRange",
          data: { found: "[letter-spacing:0.08em]", value: "8%", direction: "above", min: "-2%", max: "0%" },
          suggestions: [
            {
              messageId: "replace",
              data: { replacement: "[letter-spacing:0]" },
              output: `<span className="[letter-spacing:0]" />`,
            },
          ],
        },
      ],
    },
    // Inline styles: string, positive number, negative number, various units
    {
      code: `<span style={{ letterSpacing: "0.08em" }} />`,
      errors: [
        {
          messageId: "outOfRange",
          data: { found: `letterSpacing: "0.08em"`, value: "8%", direction: "above", min: "-2%", max: "0%" },
          suggestions: [
            {
              messageId: "replace",
              data: { replacement: `letterSpacing: "0"` },
              output: `<span style={{ letterSpacing: "0" }} />`,
            },
          ],
        },
      ],
    },
    {
      code: `<span style={{ letterSpacing: 1 }} />`,
      errors: [
        {
          messageId: "outOfRange",
          data: { found: "letterSpacing: 1", value: "6.25%", direction: "above", min: "-2%", max: "0%" },
          suggestions: [
            {
              messageId: "replace",
              data: { replacement: "letterSpacing: 0" },
              output: `<span style={{ letterSpacing: 0 }} />`,
            },
          ],
        },
      ],
    },
    {
      code: `<span style={{ letterSpacing: -0.5 }} />`,
      errors: [
        {
          messageId: "outOfRange",
          data: { found: "letterSpacing: -0.5", value: "-3.13%", direction: "below", min: "-2%", max: "0%" },
          suggestions: [
            {
              messageId: "replace",
              data: { replacement: `letterSpacing: "-0.02em"` },
              output: `<span style={{ letterSpacing: "-0.02em" }} />`,
            },
          ],
        },
      ],
    },
    {
      code: `<span style={{ fontSize: 12, letterSpacing: "-0.3px" }} />`,
      errors: [{ messageId: "outOfRange", data: { found: `letterSpacing: "-0.3px"`, value: "-2.5%", direction: "below", min: "-2%", max: "0%" } }],
    },
    {
      code: `<span style={{ letterSpacing: "0.5pt" }} />`,
      errors: [{ messageId: "outOfRange", data: { found: `letterSpacing: "0.5pt"`, value: "4.17%", direction: "above", min: "-2%", max: "0%" } }],
    },
    {
      code: `<span style={{ letterSpacing: "0.5mm" }} />`,
      errors: [{ messageId: "outOfRange", data: { found: `letterSpacing: "0.5mm"`, value: "11.81%", direction: "above", min: "-2%", max: "0%" } }],
    },
    {
      code: `<span style={{ letterSpacing: "0.1ch" }} />`,
      errors: [{ messageId: "outOfRange", data: { found: `letterSpacing: "0.1ch"`, value: "5%", direction: "above", min: "-2%", max: "0%" } }],
    },
    // Positive viewport unit violates max 0%
    {
      code: `<span style={{ letterSpacing: "0.1vw" }} />`,
      errors: [
        {
          messageId: "outOfRangeSign",
          data: { found: `letterSpacing: "0.1vw"`, sign: "positive", direction: "above", min: "-2%", max: "0%" },
          suggestions: [
            {
              messageId: "replace",
              data: { replacement: `letterSpacing: "0"` },
              output: `<span style={{ letterSpacing: "0" }} />`,
            },
          ],
        },
      ],
    },
    // StyleX conditional values & Motion keyframes
    {
      code: stylex + `const styles = stylex.create({ eyebrow: { letterSpacing: { default: "-0.01em", ":hover": "0.06em" } } });`,
      errors: [{ messageId: "outOfRange", data: { found: `letterSpacing: "0.06em"`, value: "6%", direction: "above", min: "-2%", max: "0%" } }],
    },
    {
      code: `<motion.span animate={{ letterSpacing: ["0em", "0.08em"] }} />`,
      errors: [{ messageId: "outOfRange", data: { found: `letterSpacing: "0.08em"`, value: "8%", direction: "above", min: "-2%", max: "0%" } }],
    },
    // Custom scale entry exceeding range, suggesting a matching custom step
    {
      code: `<span className="tracking-eyebrow" />`,
      options: [{ trackings: { eyebrow: "0.08em", heading: "-0.02em" } }],
      errors: [
        {
          messageId: "outOfRange",
          data: { found: "tracking-eyebrow", value: "8%", direction: "above", min: "-2%", max: "0%" },
          suggestions: [
            {
              messageId: "replace",
              data: { replacement: "tracking-normal" },
              output: `<span className="tracking-normal" />`,
            },
          ],
        },
      ],
    },
    {
      code: `<h1 className="tracking-tighter" />`,
      options: [{ trackings: { heading: "-0.02em" } }],
      errors: [
        {
          messageId: "outOfRange",
          data: { found: "tracking-tighter", value: "-5%", direction: "below", min: "-2%", max: "0%" },
          suggestions: [
            {
              messageId: "replace",
              data: { replacement: "tracking-heading" },
              output: `<h1 className="tracking-heading" />`,
            },
          ],
        },
      ],
    },
  ],
});
