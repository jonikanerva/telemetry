# Connect a vehicle or change its receiver

Use this procedure for the first connection, a change to the selected
fields, a receiver move, or a CA change. An ordinary web deployment
requires none of these steps. Only the owner sends the configuration.

## Before you begin

1. Confirm your app registration, region, account authorization, and the
   virtual key on your car using [Tesla Fleet Telemetry](https://developer.tesla.com/docs/fleet-api/fleet-telemetry).
   The selected location fields need location access. Check the
   [supported fields](https://developer.tesla.com/docs/fleet-api/fleet-telemetry/available-data)
   for the actual vehicle and firmware.
2. Check your [Tesla billing and limits](https://developer.tesla.com/docs/fleet-api/billing-and-limits).
   Include other consumers of your developer application in your budget.
   Compare expected usage against [the reference model](../telemetry-usage-estimate.md).
   A suspension can stop collection. Lost history cannot be fetched later.
3. Confirm that the [ingest service](ingest-release.md#31-at-once) is
   healthy and that the certificate matches the receiver hostname. The
   TCP proxy must forward the public port to the receiver's gate. An
   HTTP reverse proxy would terminate the vehicle TLS connection.
4. Save the last accepted configuration locally before a change. Save
   the working receiver and certificate details with the operational
   configuration you already manage. Preserve the previous file until
   the vehicle has acknowledged the new destination.

## Generate the local payload

Use [config/example.env](../../config/example.env) to configure the
three receiver settings in `.env`. Only public CA certificates belong in
`TELEMETRY_CA_FILE`. Never supply the receiver's private key or the
application signing key there. The bundled public ECC root applies only
when it matches the receiver certificate.

```sh
mise run generate-telemetry-config
jq '{hostname, port, field_count: (.fields | length)}' config/telemetry_config.local.json
```

Expect your DNS hostname, your assigned **external** TCP port, and 202
fields for the current [signal selection](../../config/telemetry_fields.json).
The generator uses explicitly exported values ahead of `.env`. It creates
a private local file. It does not sign, send, or contact the car.
Stop if generation fails. An earlier file may still exist.

To check the receiver with the public trust chain, export the same three
settings in your shell and run the following command.

```sh
openssl s_client -connect "${TELEMETRY_HOSTNAME:?}:${TELEMETRY_PORT:?}" \
  -servername "$TELEMETRY_HOSTNAME" -verify_hostname "$TELEMETRY_HOSTNAME" \
  -CAfile "${TELEMETRY_CA_FILE:?}" \
  -verify_return_error < /dev/null
```

Check the certificate chain and hostname. The server may then request
the vehicle's client certificate and close this diagnostic connection.

## Sign and send

The application key stays on your computer. Use the official
[Tesla Vehicle Command Proxy](https://github.com/teslamotors/vehicle-command)
with a local HTTPS listener and its own TLS certificate. The local
proxy's certificate and key are distinct from the public receiver's
certificate and key. Follow Tesla's setup instructions to install the
proxy and prepare its local TLS pair. Start the proxy in a separate terminal, for example as follows.

```sh
tesla-http-proxy -host 127.0.0.1 -port 4443 \
  -tls-key secrets/proxy.key -cert secrets/proxy.crt \
  -key-file secrets/tesla_fleet.key
```

Use your own file paths. The example below assumes a proxy certificate
valid for `localhost`. Obtain a current vehicle owner's OAuth token for
your registered application. In a separate private Bash or zsh shell, supply
`TESLA_ACCESS_TOKEN` and `TESLA_VIN` through your secret manager. Keep
tracing off. The VIN and token must stay out of terminal history, Git,
PRs, and logs.

**The next block changes the vehicle's telemetry configuration.** Review
the destination and fields first. The proxy signs the
[configuration request](https://developer.tesla.com/docs/fleet-api/endpoints/vehicle-endpoints#fleet-telemetry-config-create)
using the application's key. The temporary request file stays under
the ignored `secrets/` directory.

```sh
(
  set -eu
  set -o pipefail
  umask 077
  : "${TESLA_ACCESS_TOKEN:?supply your owner token}"
  : "${TESLA_VIN:?select your own vehicle}"
  export TESLA_VIN
  request_file="$(mktemp secrets/vehicle-request.XXXXXX)"
  trap 'rm -f "$request_file"' EXIT
  jq -e '{vins: [env.TESLA_VIN], config: .}' \
    config/telemetry_config.local.json > "$request_file"
  printf 'Authorization: Bearer %s\n' "$TESLA_ACCESS_TOKEN" |
    curl -q --proto '=https' --noproxy localhost --cacert secrets/proxy.crt \
      -fsS -H @- -H 'Content-Type: application/json' \
      --data-binary "@$request_file" \
      https://localhost:4443/api/1/vehicles/fleet_telemetry_config |
    jq -e '.response | {updated_vehicles, skipped: [(.skipped_vehicles // {})[] | length] | add // 0}'
)
```

Inspect the result for a successful update and skipped vehicles. The
[proxy request format](https://github.com/teslamotors/vehicle-command/blob/main/pkg/proxy/proxy.go)
wraps the generated object in `config` beside a one-item `vins` array.
Close the proxy after use and clear the token and VIN from the shell.

## Verify the stream

- The car adopts the configuration on its next connection. Let it wake
  normally or open the Tesla app when convenient.
- Use the Fleet API for your region to check
  `GET /api/1/vehicles/{vin}/fleet_telemetry_config`. Look for `synced`
  set to true and the expected receiver. Check
  `GET /api/1/vehicles/{vin}/fleet_telemetry_errors` for reported errors.
  Keep the response private.
- After an awake period, allow up to 15 minutes for a flush. Check the
  last update in **Auto** and the [ingest checks](ingest-release.md#32-while-the-vehicle-is-awake).
  A sleeping vehicle need not send a new record.
- If fields changed, verify that the expected readings arrive when
  their trigger fires. Check invalid markers separately from missing
  data. Compare drive and charge boundaries with the linked odometer,
  charge level, and remaining energy readings.
- Review your usage after two days, compare sleep and connection time
  after a week, and check the first complete billing month against the
  [measurement queries](../telemetry-usage-estimate.md#measure-the-usage).

## Restore the previous configuration

Confirm that the previous receiver and certificate still work. Sign
and send the saved previous configuration in place of the newly generated
file, then check synchronization again. Deleting the Tesla telemetry
configuration stops collection. A Git rollback alone cannot restore the
receiver, public port, or CA that the vehicle uses.
