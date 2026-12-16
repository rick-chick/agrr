/**
 * Chromium `--host-resolver-rules` for Playwright E2E.
 * Prevents browser tests from sending hits to production GA4 (e.g. G-WNLSL6W4ZT).
 * Verified: gtag.js load fails immediately with ERR_NAME_NOT_RESOLVED (~NOTFOUND).
 */
export const ANALYTICS_HOST_RESOLVER_RULES =
  'MAP *.googletagmanager.com ~NOTFOUND, MAP googletagmanager.com ~NOTFOUND, MAP *.google-analytics.com ~NOTFOUND, MAP google-analytics.com ~NOTFOUND, MAP analytics.google.com ~NOTFOUND, MAP stats.g.doubleclick.net ~NOTFOUND, MAP *.googleadservices.com ~NOTFOUND, MAP googleadservices.com ~NOTFOUND';