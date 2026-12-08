import type { CaptureOptions, PostHog } from "posthog-js";

const POSTHOG_KEY = import.meta.env.PUBLIC_POSTHOG_KEY?.trim();
const POSTHOG_HOST = (import.meta.env.PUBLIC_POSTHOG_HOST?.trim() || "https://eu.i.posthog.com").replace(/\/$/, "");
const POSTHOG_UI_HOST = import.meta.env.PUBLIC_POSTHOG_UI_HOST?.trim()?.replace(/\/$/, "");

type Properties = Record<string, string | number | boolean | undefined>;

let client: PostHog | undefined;
let loading: Promise<PostHog | undefined> | undefined;
const queue: Array<{ event: string; properties?: Properties; options?: CaptureOptions }> = [];

export function initAnalytics(): void {
  if (!POSTHOG_KEY || loading) return;
  loading = import("posthog-js")
    .then(({ default: posthog }) => {
      posthog.init(POSTHOG_KEY, {
        api_host: POSTHOG_HOST,
        ...(POSTHOG_UI_HOST ? { ui_host: POSTHOG_UI_HOST } : {}),
        person_profiles: "identified_only",
        capture_pageview: true,
        capture_pageleave: true,
      });
      client = posthog;
      for (const item of queue.splice(0)) {
        posthog.capture(item.event, item.properties, item.options);
      }
      return posthog;
    })
    .catch(() => undefined);
}

export function capture(
  event: string,
  properties?: Properties,
  { sendBeacon = false }: { sendBeacon?: boolean } = {},
): void {
  if (!POSTHOG_KEY) return;
  const options: CaptureOptions | undefined = sendBeacon ? { transport: "sendBeacon" } : undefined;
  if (client) {
    client.capture(event, properties, options);
    return;
  }
  queue.push({ event, properties, options });
  initAnalytics();
}
