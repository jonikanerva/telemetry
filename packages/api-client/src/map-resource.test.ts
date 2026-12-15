import { afterEach, expect, it, vi } from 'vitest';
import { mapResource } from './map-resource.js';

afterEach(() => {
  vi.unstubAllGlobals();
});
it('requests only the tile host without credentials, redirects, storage or referrer', async () => {
  const send = vi.fn(() => Promise.resolve(new Response(new Uint8Array([1, 2]))));
  vi.stubGlobal('fetch', send);
  const controller = new AbortController();
  for (const url of [
    'https://other.invalid/styles/dark',
    'http://tiles.openfreemap.org/planet',
    'https://tiles.openfreemap.org.other.invalid/planet',
    'https://tiles.openfreemap.org/planet?key=value',
    'https://tiles.openfreemap.org/planet#fragment',
    'https://user@tiles.openfreemap.org/planet',
  ]) {
    await expect(mapResource(url, controller.signal)).rejects.toThrow();
  }
  expect(send).not.toHaveBeenCalled();
  const url = 'https://tiles.openfreemap.org/planet';
  expect(new Uint8Array(await mapResource(url, controller.signal))).toEqual(new Uint8Array([1, 2]));
  expect(send).toHaveBeenCalledWith(new URL(url), {
    credentials: 'omit',
    referrerPolicy: 'no-referrer',
    redirect: 'error',
    cache: 'no-store',
    signal: controller.signal,
  });
});
