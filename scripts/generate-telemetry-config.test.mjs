import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test from 'node:test';

function fixture(t) {
  const cwd = mkdtempSync(join(tmpdir(), 'telemetry-config-'));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  mkdirSync(join(cwd, 'config'));
  copyFileSync('config/telemetry_fields.json', join(cwd, 'config/telemetry_fields.json'));
  const root = readFileSync('config/cloudflare-origin-ecc.crt', 'utf8');
  writeFileSync(join(cwd, 'root.pem'), root);
  const output = join(cwd, 'config/telemetry_config.local.json');
  const run = (env = {}) =>
    spawnSync(process.execPath, [resolve('scripts/generate-telemetry-config.mjs')], {
      cwd,
      env,
      encoding: 'utf8',
    });
  return { cwd, root, output, run };
}

test('builds the selected receiver and all tracked signals without copying unrelated settings', (t) => {
  const { cwd, root, output, run } = fixture(t);
  writeFileSync(
    join(cwd, '.env'),
    'TELEMETRY_HOSTNAME=receiver.example.com\nTELEMETRY_PORT=4444\nTELEMETRY_CA_FILE=root.pem\nUNRELATED=local-marker\n',
  );
  const result = run({ TELEMETRY_PORT: '12345' });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(JSON.parse(readFileSync(output, 'utf8')), {
    hostname: 'receiver.example.com',
    port: 12345,
    ca: root,
    fields: JSON.parse(readFileSync('config/telemetry_fields.json', 'utf8')),
  });
  assert.equal(statSync(output).mode & 0o777, 0o600);
  assert.doesNotMatch(result.stdout + result.stderr, /local-marker/u);
});

test('rejects a missing or invalid receiver and a mixed private/public bundle', (t) => {
  const { cwd, root, output, run } = fixture(t);
  assert.notEqual(run().status, 0);
  const env = { TELEMETRY_HOSTNAME: 'car.example.org', TELEMETRY_PORT: '12345', TELEMETRY_CA_FILE: 'root.pem' };
  for (const bad of [
    { TELEMETRY_HOSTNAME: 'https://car.example.org' },
    { TELEMETRY_PORT: '65536' },
    { TELEMETRY_PORT: '0' },
  ]) {
    assert.notEqual(run({ ...env, ...bad }).status, 0);
  }
  writeFileSync(join(cwd, 'root.pem'), root + 'private-marker\n');
  const result = run(env);
  assert.notEqual(result.status, 0);
  assert.doesNotMatch(result.stdout + result.stderr, /private-marker/u);
  assert.equal(existsSync(output), false);
});
