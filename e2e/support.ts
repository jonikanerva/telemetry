// Shared helpers of the browser journeys.
import { createHash, X509Certificate } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { test as base, type Page } from '@playwright/test';

export { expect } from '@playwright/test';

// The web server generates a fresh localhost certificate before workers start.
// Trust its public key at browser launch. Handling the self-signed certificate
// per request can exhaust Chromium's retries during parallel CSS preloads.
export const test = base.extend({
  launchOptions: async ({ launchOptions }, provide) => {
    const cert = new X509Certificate(readFileSync(new URL('./.tls/cert.pem', import.meta.url)));
    const key = cert.publicKey.export({ type: 'spki', format: 'der' });
    const pin = createHash('sha256').update(key).digest('base64');
    await provide({
      ...launchOptions,
      args: [...(launchOptions.args ?? []), '--ignore-certificate-errors-spki-list=' + pin],
    });
  },
});

/** The version that the test server reports, in /health and in index.html. */
export const SERVER_VERSION = '0123abc';

/** The axe rule tags of WCAG 2.2 level AA and the levels below it. */
export const WCAG_AA_TAGS = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'];

declare global {
  interface Window {
    cspViolations?: string[];
  }
}

/**
 * Records every content security policy violation of the page. The script
 * runs before any page script, so it also sees violations during the load.
 */
export async function recordCspViolations(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const violations: string[] = [];
    window.cspViolations = violations;
    document.addEventListener('securitypolicyviolation', (event) => {
      violations.push(`${event.violatedDirective} ${event.blockedURI}`);
    });
  });
}

export async function cspViolations(page: Page): Promise<string[]> {
  return page.evaluate(() => window.cspViolations ?? ['the recorder did not run']);
}

/** Records the URL of every request that does not go to the test server. */
export function recordForeignRequests(page: Page, baseURL: string): string[] {
  const origin = new URL(baseURL).origin;
  const foreign: string[] = [];
  page.on('request', (request) => {
    const url = new URL(request.url());
    if (url.protocol !== 'data:' && url.origin !== origin) {
      foreign.push(url.origin);
    }
  });
  return foreign;
}
