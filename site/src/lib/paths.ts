// With Astro's file-format output, Astro.url can include the generated .html
// extension while rendering. Public URLs follow Cloudflare's extensionless routes.
export function canonicalPath(pathname: string) {
  return pathname.replace(/\/index\.html$/, "/").replace(/\.html$/, "").replace(/\/$/, "") || "/";
}
