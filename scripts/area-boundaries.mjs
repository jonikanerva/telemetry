#!/usr/bin/env node
// Regenerates the boundary data of the drive endpoint names (ADR 0022):
//   node scripts/area-boundaries.mjs crates/domain/src/area/boundaries.txt
// It reads only public map layers. See crates/domain/src/area/README.md for
// the sources and licences. The application never runs this script.
import { writeFile } from 'node:fs/promises';

const wfs = (base, version, layer, format = '&outputFormat=application/json') =>
  `${base}?service=WFS&version=${version}&request=GetFeature&${version === '2.0.0' ? 'typeNames' : 'typeName'}=${layer}&srsName=EPSG:4326${format}`;

// Districts replace these three municipalities completely.
const byDistrict = new Set(['091', '049', '092']);
// Metres. The municipality source is generalised to 1:1 000 000.
const districtTolerance = 4;
const municipalityTolerance = 60;

async function read(url) {
  const response = await fetch(url, { signal: AbortSignal.timeout(120_000) });
  if (!response.ok) throw new Error(`${response.status} ${url}`);
  return response;
}

async function geojson(url, name) {
  const { features } = await (await read(url)).json();
  return features.flatMap(({ properties, geometry }) => {
    const label = name(properties);
    if (label === null) return [];
    const polygons = geometry.type === 'Polygon' ? [geometry.coordinates] : geometry.coordinates;
    return [{ name: label, rings: polygons.flat() }];
  });
}

// The Espoo service has no JSON output. An arc becomes its three points,
// which stays within 6 m of the curve.
async function espoo(url) {
  const xml = await (await read(url)).text();
  if (xml.includes('<gml:interior>')) throw new Error('Espoo: an interior ring needs support');
  return xml
    .split('<gml:featureMember>')
    .slice(1)
    .map((feature) => ({
      name: capitals(/<GIS:KAUPUNGINOSANNIMI_FI>([^<]+)</.exec(feature)[1]),
      rings: feature
        .split('<gml:exterior>')
        .slice(1)
        .map((ring) => [...ring.matchAll(/<gml:pos>([^<]+)</g)].map((m) => m[1].trim().split(/\s+/).map(Number))),
    }));
}

// Helsinki and Espoo publish capitals. Only the first word and the part
// after a hyphen start with a capital: Etu-Töölö, Espoon keskus.
function capitals(name) {
  const lower = name.toLocaleLowerCase('fi');
  return lower.replace(/^.|-./g, (part) => part.toLocaleUpperCase('fi'));
}

const metres = ([x, y]) => [x * 111_320 * Math.cos((60 * Math.PI) / 180), y * 111_320];
function offset(p, a, b) {
  const [px, py] = metres(p),
    [ax, ay] = metres(a),
    [bx, by] = metres(b);
  const dx = bx - ax,
    dy = by - ay;
  const length = dx * dx + dy * dy;
  const t = length === 0 ? 0 : Math.max(0, Math.min(1, ((px - ax) * dx + (py - ay) * dy) / length));
  return Math.hypot(px - ax - t * dx, py - ay - t * dy);
}
// Douglas-Peucker on a closed ring. The first point is an anchor.
function simplify(ring, tolerance) {
  const keep = new Set([0, ring.length - 1]);
  const stack = [[0, ring.length - 1]];
  while (stack.length) {
    const [from, to] = stack.pop();
    let far = 0,
      index = -1;
    for (let i = from + 1; i < to; i++) {
      const d = offset(ring[i], ring[from], ring[to]);
      if (d > far) [far, index] = [d, i];
    }
    if (far > tolerance) {
      keep.add(index);
      stack.push([from, index], [index, to]);
    }
  }
  return ring.filter((_, i) => keep.has(i));
}

function line(kind, { name, rings }, tolerance) {
  const encoded = rings.flatMap((ring) => {
    if (ring.some(([x, y]) => !(x > 19 && x < 32 && y > 59 && y < 71))) throw new Error(`${name}: outside Finland`);
    const points = simplify(ring, tolerance)
      .map((p) => p.map((v) => Math.round(v * 1e5)))
      .slice(0, -1);
    // A smaller islet than the tolerance has no area left.
    if (points.length < 3) return [];
    return points
      .map(([x, y], i) => (i === 0 ? [x, y] : [x - points[i - 1][0], y - points[i - 1][1]]).join(' '))
      .join(' ');
  });
  if (!name || name.includes('|') || encoded.length === 0) throw new Error(`Unusable area ${name}`);
  return `${kind}|${name}|${encoded.join(';')}`;
}

const [output] = process.argv.slice(2);
if (!output) throw new Error('Usage: area-boundaries.mjs <output file>');

const helsinki = await geojson(
  wfs('https://kartta.hel.fi/ws/geoserver/avoindata/wfs', '2.0.0', 'avoindata:Kaupunginosajako'),
  (p) => capitals(p.nimi_fi),
);
const espooDistricts = await espoo(
  wfs('https://kartat.espoo.fi/teklaogcweb/wfs.ashx', '1.1.0', 'GIS:Kaupunginosat', ''),
);
const vantaa = await geojson(
  wfs('https://gis.vantaa.fi/geoserver/wfs', '1.1.0', 'indeksit:kaupunginosat'),
  (p) => p.kosanimi.replace(/-./g, (part) => part.toLocaleUpperCase('fi')),
);
const municipalities = await geojson(
  wfs('https://geo.stat.fi/geoserver/tilastointialueet/wfs', '2.0.0', 'tilastointialueet:kunta1000k_2026'),
  // Åland has "Maarianhamina - Mariehamn". The first name is Finnish.
  (p) => (byDistrict.has(p.kunta) ? null : p.nimi.split(' - ')[0]),
);

const sorted = (areas) => areas.toSorted((a, b) => a.name.localeCompare(b.name, 'fi'));
const districts = [...sorted(helsinki), ...sorted(espooDistricts), ...sorted(vantaa)];
const text = [
  `# Generated by scripts/area-boundaries.mjs on ${new Date().toISOString().slice(0, 10)}. See README.md. CC BY 4.0.`,
  ...districts.map((a) => line('D', a, districtTolerance)),
  ...sorted(municipalities).map((a) => line('M', a, municipalityTolerance)),
].join('\n');
await writeFile(output, text + '\n');
process.stdout.write(
  `Helsinki ${helsinki.length}, Espoo ${espooDistricts.length}, Vantaa ${vantaa.length}, municipalities ${municipalities.length}, ${text.length} characters\n`,
);
