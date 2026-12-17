// Generate locally. Signing and sending to the vehicle are separate steps.
import { X509Certificate } from 'node:crypto';
import { readFileSync, renameSync, writeFileSync } from 'node:fs';
import { parseEnv } from 'node:util';

function settings() {
  const { TELEMETRY_HOSTNAME, TELEMETRY_PORT, TELEMETRY_CA_FILE } = process.env;
  if (TELEMETRY_HOSTNAME && TELEMETRY_PORT && TELEMETRY_CA_FILE) return process.env;
  try {
    return { ...parseEnv(readFileSync('.env', 'utf8')), ...process.env };
  } catch (error) {
    if (error.code === 'ENOENT') return process.env;
    throw new Error('Cannot read the local .env file.');
  }
}

function publicChain(path) {
  try {
    const pem = readFileSync(path, 'utf8').trim();
    // A server bundle may contain a private key alongside the certificate.
    // Re-encode only parsed public CA certificates and reject all extra text.
    const blocks = pem.match(/-----BEGIN CERTIFICATE-----[A-Za-z0-9+/=\s]+-----END CERTIFICATE-----/gu);
    if (!blocks || blocks.join('').replace(/\s/gu, '') !== pem.replace(/\s/gu, '')) throw new Error();
    return blocks
      .map((block) => {
        const cert = new X509Certificate(block);
        if (!cert.ca) throw new Error();
        return cert.toString().trim() + '\n';
      })
      .join('');
  } catch {
    throw new Error('TELEMETRY_CA_FILE must point to a readable public PEM CA chain.');
  }
}

function generate() {
  const { TELEMETRY_HOSTNAME: hostname, TELEMETRY_PORT: port, TELEMETRY_CA_FILE: file } = settings();
  const label = /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?$/u;
  if (
    !hostname ||
    hostname.length > 253 ||
    !hostname.includes('.') ||
    !hostname.split('.').every((s) => label.test(s))
  ) {
    throw new Error('Set TELEMETRY_HOSTNAME to the DNS name of your TCP receiver.');
  }
  if (!/^[1-9][0-9]{0,4}$/u.test(port) || Number(port) > 65535) {
    throw new Error('Set TELEMETRY_PORT to the public TCP port (1 to 65535).');
  }
  const ca = publicChain(file);
  const fields = JSON.parse(readFileSync('config/telemetry_fields.json', 'utf8'));
  const output = 'config/telemetry_config.local.json';
  const temp = output + '.' + process.pid + '.json';
  const payload = JSON.stringify({ hostname, port: Number(port), ca, fields }, null, 2);
  writeFileSync(temp, payload + '\n', { mode: 0o600, flag: 'wx' });
  renameSync(temp, output);
  console.log(`Wrote ${output} for ${hostname}:${port} with ${Object.keys(fields).length} fields. Nothing sent.`);
}

try {
  generate();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
