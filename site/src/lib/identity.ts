export const SITE_URL = "https://systomic.dev";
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
      description: "The open-source project maintaining systomic, an Oxlint plugin with a Stylelint companion for design system lint rules.",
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
      description: "Design system lint rules for Oxlint and Stylelint: component contracts, animation duration, accessibility, and styles from the scale.",
      url: SITE_URL,
      applicationCategory: "DeveloperApplication",
      operatingSystem: "Cross-platform",
      softwareRequirements: "Node.js >=22 and Oxlint; Stylelint is optional for CSS and SCSS checks.",
      keywords: [PRODUCT_TERM, "Oxlint plugin", "Stylelint plugin"],
      license: `${REPOSITORY}/blob/main/LICENSE`,
      sameAs: [REPOSITORY],
      offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
      publisher: { "@id": `${SITE_URL}/#organization` },
    },
  ],
};
