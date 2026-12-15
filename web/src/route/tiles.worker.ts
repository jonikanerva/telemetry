// The only script with an external connect-src. It receives resource
// URLs and a reply port only. Never copy page headers or follow redirects.
import { mapResource } from 'telemetry-web-api-client';
async function load(data: unknown, port: MessagePort) {
  const controller = new AbortController();
  port.onmessage = () => {
    controller.abort();
  };
  const timer = setTimeout(() => {
    controller.abort();
  }, 12000);
  try {
    const bytes = await mapResource(data, controller.signal);
    port.postMessage(bytes, [bytes]);
  } catch {
    port.postMessage(null);
  } finally {
    clearTimeout(timer);
    port.close();
  }
}
self.onmessage = (event: MessageEvent<unknown>) => {
  const port = event.ports[0];
  if (port) void load(event.data, port);
};
