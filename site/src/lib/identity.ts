export const SITE_URL = "https://next.systomic.dev";
export const REPOSITORY = "https://github.com/iduuck/systomic";
export const PRODUCT_TERM = "design system lint rules";

// Only publish identity facts supported by the project. A postal address and
// email need maintainer input; a GitHub URL is the existing support channel.
export const structuredData = {
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "Organization",
      "@id": `${SITE_URL}/#organization`,
      name: "systomic",
      description:
        "The open-source project maintaining systomic, a standalone Rust linter for design system rules across JS, TS, JSX, CSS, and SCSS.",
      url: SITE_URL,
      sameAs: [REPOSITORY, "https://x.com/n___vc"],
      contactPoint: {
        "@type": "ContactPoint",
        contactType: "developer support",
        url: `${REPOSITORY}/issues`,
      },
    },
    {
      "@type": "SoftwareApplication",
      "@id": `${SITE_URL}/#software`,
      name: "systomic",
      description:
        "Standalone Rust design system linter for JS, TS, JSX, CSS, and SCSS: component contracts, animation duration, keyboard focus, touch targets, and styles from the scale.",
      url: SITE_URL,
      applicationCategory: "DeveloperApplication",
      operatingSystem: "Cross-platform",
      softwareRequirements: "Node.js >=20 for the npm wrapper, or the standalone Rust binary directly.",
      keywords: [PRODUCT_TERM, "Rust linter", "design system CLI"],
      license: `${REPOSITORY}/blob/next/LICENSE`,
      sameAs: [REPOSITORY],
      offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
      publisher: { "@id": `${SITE_URL}/#organization` },
    },
  ],
};
