// Loaded only for an opened drive. No map request goes through
// the application server, and the renderer itself has no external access.
import 'maplibre-gl/dist/maplibre-gl.css';
import { Map as BaseMap, LngLatBounds, addProtocol, removeProtocol, setWorkerUrl } from 'maplibre-gl';
import workerUrl from 'maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url';
import TileWorker from './tiles.worker.ts?worker';
import { closest } from './geometry.js';
import type { Fix, XY } from './geometry.js';

setWorkerUrl(workerUrl);
let sequence = 0;
const provider = 'https://tiles.openfreemap.org/';

function request(worker: Worker, url: string, signal: AbortSignal) {
  return new Promise<ArrayBuffer>((resolve, reject) => {
    const { port1, port2 } = new MessageChannel();
    const finish = () => {
      signal.removeEventListener('abort', cancel);
      port1.close();
    };
    function cancel() {
      port1.postMessage(null);
      finish();
      reject(new DOMException('Aborted', 'AbortError'));
    }
    if (signal.aborted) {
      cancel();
      port2.close();
      return;
    }
    signal.addEventListener('abort', cancel, { once: true });
    port1.onmessage = (event: MessageEvent<unknown>) => {
      finish();
      if (event.data instanceof ArrayBuffer) resolve(event.data);
      else reject(new Error('Map resource unavailable'));
    };
    worker.postMessage(url, [port2]);
  });
}

export type MapControls = { dispose: () => void; zoom: (step: number) => void };
type Handlers = {
  projected: (points: XY[]) => void;
  selected: (time: number) => void;
  failed: () => void;
  loaded: () => void;
};

export function attach(container: HTMLDivElement, fixes: readonly Fix[], handlers: Handlers): MapControls {
  const worker = new TileWorker();
  const protocol = 'tiles' + String(++sequence);
  const prefix = protocol + '://';
  const bounds = new LngLatBounds();
  for (const p of fixes) bounds.extend([p.lng, p.lat]);
  let map: BaseMap | undefined;
  // Keep the zoom column clear without consuming half of a narrow map.
  const fitOptions = () => ({
    padding: { top: 50, right: Math.min(99, Math.max(60, container.clientWidth * 0.21)), bottom: 61, left: 45 },
    maxZoom: 16,
    duration: 0,
  });
  const dispose = () => {
    map?.remove();
    map = undefined;
    removeProtocol(protocol);
    worker.terminate();
  };
  worker.onerror = handlers.failed;
  addProtocol(protocol, async (params, abort) => {
    const bytes = await request(worker, params.url.slice(prefix.length), abort.signal);
    if (params.type === 'json') {
      const data: unknown = JSON.parse(new TextDecoder().decode(bytes));
      if (typeof data !== 'object' || data === null) throw new Error('Invalid map response');
      return { data };
    }
    return { data: bytes };
  });
  try {
    const instance = new BaseMap({
      container,
      style: provider + 'styles/dark',
      bounds,
      fitBoundsOptions: fitOptions(),
      attributionControl: false,
      dragRotate: false,
      touchPitch: false,
      pitchWithRotate: false,
      maxPitch: 0,
      scrollZoom: false,
      renderWorldCopies: false,
      fadeDuration: 0,
      maxZoom: 18,
      transformRequest: (url) => ({ url: prefix + url }),
    });
    map = instance;
    instance.keyboard.disableRotation();
    instance.touchZoomRotate.disableRotation();
    let points: XY[] = [];
    const project = () => {
      points = fixes.map((p) => instance.project([p.lng, p.lat]));
      handlers.projected(points);
    };
    instance.on('move', project);
    instance.on('resize', project);
    instance.on('load', () => {
      project();
      handlers.loaded();
    });
    instance.on('error', handlers.failed);
    instance.on('click', (event) => {
      const pick = fixes[closest(points, event.point)];
      if (pick) handlers.selected(pick.ms);
    });
    project();
    return {
      dispose,
      zoom: (step) => {
        if (step === 0) instance.fitBounds(bounds, fitOptions());
        else instance.zoomTo(instance.getZoom() + step, { duration: 0 });
      },
    };
  } catch (error) {
    dispose();
    throw error;
  }
}
