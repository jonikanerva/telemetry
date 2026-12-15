// Called only by the optional map's isolated worker. The application
// client defaults include the session cookie and are inappropriate here.
export async function mapResource(data: unknown, signal: AbortSignal): Promise<ArrayBuffer> {
  if (typeof data !== 'string') throw new Error('Invalid map request');
  const url = new URL(data);
  if (url.origin !== 'https://tiles.openfreemap.org' || url.username || url.password || url.search || url.hash) {
    throw new Error('Invalid map origin');
  }
  const response = await fetch(url, {
    signal,
    credentials: 'omit',
    referrerPolicy: 'no-referrer',
    redirect: 'error',
    cache: 'no-store',
  });
  if (!response.ok || !response.body) throw new Error('Map resource unavailable');
  const reader = response.body.getReader();
  const parts: Uint8Array<ArrayBuffer>[] = [];
  let size = 0;
  for (;;) {
    const chunk = await reader.read();
    if (chunk.done) break;
    size += chunk.value.byteLength;
    if (size > 8 * 1024 * 1024) {
      await reader.cancel();
      throw new Error('Map resource too large');
    }
    parts.push(chunk.value);
  }
  return new Blob(parts).arrayBuffer();
}
