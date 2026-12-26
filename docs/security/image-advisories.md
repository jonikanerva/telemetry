# Image advisories: triage of the ingest image and the web image

Updated on 26 December 2026 for Tesla v0.10.2 and Debian 13.8.
The image filters record individual decisions for the Go binary and
both uses of Debian 13. See [the expiry rules](#ignore-files-and-deployment-facts)
and [the resolver checks](#resolver-settings). The separate Debian 12
override covers files left behind in the upstream stage.

## Owner summary

**What is exposed.** The service has one public port: container port 4443
behind the Railway TCP proxy. Other services in the Railway project can
also reach this port over the private network. `fleet-telemetry` asks for
a client certificate from Tesla's vehicle CA in the TLS handshake and
closes the connection before it reads one HTTP byte when the certificate
does not verify. The metrics port 9090 listens on `127.0.0.1` only, so it
is not reachable from outside the container. The profiler and the status
port are off.

**Go exposure.** The current configuration excludes the conditions
for ten advisory groups in `/fleet-telemetry`. The remaining group
is a version detection error.

| Class | Groups | Meaning |
| ----- | ------ | ------- |
| M | 2 | Module only: the binary does not import the vulnerable package. |
| P | 1 | The package is imported, but the vulnerable symbol is not called. |
| C | 7 | A symbol is present, but the configured paths lack the required condition. |
| F | 1 | False positive (GO-2026-5553). |

The 60 gating Debian 12 groups of the upstream image are not in the
production image, because the Dockerfile copies only the binary.

**Debian runtime.** The 18 December base already contains fixes for
29 groups. Both filters drop those entries. Of the 93 remaining groups,
11 concern libraries loaded by the ingest processes. The 14 groups of
23 December concern unused SQLite and Debian OpenSSL libraries. The 19
groups of 26 December concern the same unused SQLite library. See the [package
decisions](#debian-13-base) and [web checks](#web-image).

**Known exploited.** On 23 December the [CISA catalog](https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json)
(version 2026.12.22, 1,863 entries) matched none of 207 distinct CVEs.
The counts before deduplication across sets are 72 for the upstream
archive, 100 for the base and 65 for static C. These include the OSV
aliases and upstream CVE references, including lower-priority image
findings. Absence from the catalog does not establish safety.

**Remaining risk.** The upstream binary still contains Go 1.27.4 and
x/net v0.63.0. Recheck when Tesla ships a new release. The glibc
resolver decision depends on the runtime settings of both services.
Rebuild both when a Debian fix becomes available. The project keeps
the existing expiry dates, scan scope and independent review rule.

## Scope, sources, and method

| Item | Value |
| ---- | ----- |
| Upstream image | `tesla/fleet-telemetry:v0.10.2`, linux/amd64 digest `sha256:2e0204e2b56c1c739185d0638db824bc9f8661f367c05701a15e418afd9eb93b`, created 2026-12-01 |
| Upstream source | tag `v0.10.2` = commit [`012d543`](https://github.com/teslamotors/fleet-telemetry/tree/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d). On 15 December 2026, upstream `main` is at the same commit. |
| Binary | `/fleet-telemetry`, SHA-256 `8e9460e8cf49a6e5faf0f219dc1ff7318ae7449dcbd20d49974c42b64903c066`, Go 1.27.4, `CGO_ENABLED=1`, linux/amd64 |
| Base image | `debian:trixie-slim`, linux/amd64 digest `sha256:110eb7328fd5fe79e6ffe98b9049db1d444f645f6978f5b3575aefdf998d4dea`, created 18 December 2026. Debian 13.8. |
| Scanner | osv-scanner 2.7.1 (commit `02f96a4`), through `mise run vuln` |
| Call-graph check | govulncheck v1.11.0, vulnerability database of 2026-12-11 |
| Known exploited list | CISA KEV JSON feed, catalog version 2026.12.22 |

Counts of the scan without ignore files:

- `tesla/fleet-telemetry:v0.10.2` has 91 rows. The binary accounts
  for 13 Go package/group rows across 11 groups. Two affect both the
  standard library and x/net. The remaining 78 Debian 12 rows cover
  60 gating groups. The scanner counts gcc-12 against four files and
  hides 12 additional low-priority rows.
- `debian:trixie-slim` has 103 rows across 93 gating groups. Five
  util-linux groups each occur at three versions. The scanner hides
  another 28 low-priority rows.

### Call-graph analysis (govulncheck)

govulncheck reports three levels: a called symbol, an imported package
without a called symbol, and a required module without an imported
package. The source mode builds a call graph from `main`. The binary mode
reads the symbols that the linker kept.

The source and binary scans used Go 1.27.4, matching the binary.
The linux/amd64 source scan used Apple clang 21 targeting x86_64-linux-gnu
with Debian bookworm headers and a pkg-config shim for libzmq 4.3.5.
The shim supplies the directory of `zmq.h` and `-lzmq` for cgo type
checking. This analysis does not execute the server.

```sh
# Install in scratch space, then run in the checkout of v0.10.2.
export GOBIN="$(mktemp -d)"
export PATH="$GOBIN:$PATH"
export GOTOOLCHAIN=go1.27.4
nice -n 19 go install golang.org/x/vuln/cmd/govulncheck@v1.11.0
# Set CC and PKG_CONFIG as described above.
export GOOS=linux GOARCH=amd64 GOAMD64=v1 CGO_ENABLED=1 CGO_LDFLAGS=-lstdc++
nice -n 19 go list -deps -compiled ./cmd/...
nice -n 19 govulncheck -format json ./cmd/...
nice -n 19 govulncheck -mode=binary -format json ../fleet-telemetry
```

All 61 third-party module versions agree with the tagged build inputs.
Both JSON software inventories report Go 1.27.4. At the strongest
level per group, Linux source, Linux binary and the darwin/arm64
source cross-check each gave seven symbol, one package-only and two
module-only groups. The main module needs separate verification.

Limitations:

- The binary mode reports symbols that the linker kept, for example
  methods reachable through an interface. It does not prove a call.
- Some source traces go from `main` directly into a module through an
  interface call, for example `fmt.Fprintf` into `io.Writer`, or
  `err.Error()`. The call graph over-approximates interface calls: it
  includes every type that implements the interface. Such a trace needs a
  value of the vulnerable type. The decisions below name where these
  values are created.
- govulncheck does not see the version of the main module, because
  upstream builds with `go build cmd/main.go`. GO-2026-5553 therefore
  needs separate evidence (see below).

## Deployment facts

Each decision relies on these facts. Each fact marked "checked" has a
check ("Ignore files and deployment facts").

1. **Image composition (checked).** The production Dockerfile
   (`ingest/Dockerfile`) copies only one file from the upstream image:
   `COPY --from=upstream /fleet-telemetry /fleet-telemetry`. The
   server reads the config that the Dockerfile copies: `ingest` starts
   the server with `-config` and `INGEST_CHILD_CONFIG`
   (`crates/ingest/src/child.rs`). Limit: a Railway service variable
   `INGEST_CHILD_CONFIG` would replace the image value; the release steps
   forbid any `INGEST_` service variable (`docs/operations/ingest-release.md`).
   The upstream layer of the binary contains only `fleet-telemetry`. The Debian 12
   files of the upstream image (`gcr.io/distroless/cc-debian12` base,
   upstream [`Dockerfile#L31-L33`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/Dockerfile#L31-L33))
   are not in the production image.
2. **mTLS before HTTP.** `ExtractServiceTLSConfig` sets
   `ClientAuth: tls.RequireAndVerifyClientCert` with the embedded Tesla
   production CA
   ([`config/config.go#L308-L345`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/config/config.go#L308-L345)).
   `main` puts this config on the server before `ListenAndServeTLS`
   ([`cmd/main.go#L75-L79`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/cmd/main.go#L75-L79)).
   Go 1.27.4 `net/http` completes the TLS handshake before it reads a
   request, and returns on a handshake error
   ([`net/http/server.go#L1986-L2010`](https://github.com/golang/go/blob/go1.27.4/src/net/http/server.go#L1986-L2010);
   `readRequest` is at line 2079). The handshake fails when the client
   sends no certificate or a certificate that does not verify against the
   CA pool
   ([`crypto/tls/handshake_server.go#L961-L998`](https://github.com/golang/go/blob/go1.27.4/src/crypto/tls/handshake_server.go#L961-L998)).
   In TLS 1.3, the server reads the client certificate inside the
   handshake
   ([`handshake_server_tls13.go#L95-L98`](https://github.com/golang/go/blob/go1.27.4/src/crypto/tls/handshake_server_tls13.go#L95-L98)).
   No handler, including `/status`, is reachable without a verified
   certificate. Before the handshake completes, only Go 1.27.4 `crypto/tls`
   and `crypto/x509` process peer bytes. The six newly flagged standard-library
   groups concern later HTTP and JSON paths, outside the TLS handshake.
   **Limit:** mTLS is a compensating control, not a reason for "not
   affected". Any holder of a valid certificate from Tesla's vehicle CA
   passes it, for example a vehicle with a compromised infotainment
   system (compare GO-2026-5553).
3. **Client CAs (checked).** `ingest/server_config.json` does not set
   `use_default_eng_ca` or `tls.ca_file`, so only the Tesla production CA
   is in the pool.
4. **HTTP/2 on the TLS port.** The Rust gate of `ingest` owns port 4443 and copies the bytes of each connection without parsing
   them to `fleet-telemetry` on `127.0.0.1:4444` (ADR 0001, "Layout"), so
   the same peer bytes reach the same Go code. The server is the standard `net/http` server
   ([`server/streaming/server.go#L80-L84`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/server/streaming/server.go#L80-L84)).
   Its HTTP/2 code is the copy inside the standard library
   (`net/http/internal/http2`), which Go 1.27.4 contains with the fixes of
   Go 1.27.2. No upstream source file imports `golang.org/x/net`,
   `google.golang.org/grpc`, `golang.org/x/text`, `golang.org/x/sys`, or
   an OpenTelemetry package directly (`go list -deps` of `./cmd` at the
   tag).
5. **Dispatchers (checked).** `ingest/server_config.json` routes all
   record types to `zmq`. The deployment
   test allows only `zmq` and requires `zmq.addr`
   `tcp://127.0.0.1:5284`, so that libzmq listens on the loopback
   interface only. `ConfigureProducers` creates a producer
   only for a dispatcher that a record type names: Kafka
   [`#L386-L396`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/config/config.go#L386-L396),
   Pub/Sub [`#L398-L407`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/config/config.go#L398-L407),
   Kinesis [`#L409-L423`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/config/config.go#L409-L423),
   ZMQ [`#L425-L434`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/config/config.go#L425-L434),
   MQTT [`#L436-L445`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/config/config.go#L436-L445),
   Redis [`#L447-L460`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/config/config.go#L447-L460).
   The Pub/Sub topic setup and the MQTT connect run only when these
   producers exist
   ([`#L479-L487`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/config/config.go#L479-L487)).
6. **Listeners (checked).** `monitoring.prometheus_metrics_port` is 9090
   and `prometheus_metrics_host` is not set, so the metrics server binds
   `127.0.0.1:9090`
   ([`server/monitoring/metrics_server.go#L35-L47`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/server/monitoring/metrics_server.go#L35-L47)).
   The loopback default comes from upstream commit
   [`d5ca0da`](https://github.com/teslamotors/fleet-telemetry/commit/d5ca0dab55812029fd38eb77f079f74ce4f47286)
   (v0.9.0). `profiler_port` is not set, so the profiler is off
   ([`#L49-L68`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/server/monitoring/metrics_server.go#L49-L68)).
   `status_port` is not set, so the status server is off
   ([`cmd/main.go#L59-L61`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/cmd/main.go#L59-L61)).
   If it were set, it would bind all interfaces without TLS
   ([`status_server.go#L28`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/server/monitoring/status_server.go#L28)).
   Railway exposes only the TCP proxy to port 4443. A loopback listener is
   not reachable over the Railway private network.
7. **Dynamic linking.** The binary is dynamically linked (ELF
   interpreter `/lib64/ld-linux-x86-64.so.2`). A probable cause: the
   upstream Makefile passes `--ldflags 'extldflags="-static"'`, without
   the `-` before `extldflags`
   ([`Makefile#L10`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/Makefile#L10));
   this cause is not tested. Its ELF `NEEDED` entries are `libm.so.6`, `libstdc++.so.6`, `libgcc_s.so.1`, `libc.so.6`, and
   `ld-linux-x86-64.so.2`. At run time, the server loads these Debian 13
   libraries of the production image. libzmq 4.3.5 with its own copy of
   SHA-1, and librdkafka 2.16.0 with its bundled libraries (OpenSSL 3.5.8, libcurl
   8.22.0, zlib 1.3.2, zstd 1.5.7, lz4 1.9.4) are linked statically (see
   "Static C libraries").
8. **Config key form (checked).** Upstream decodes the config with Go
   `encoding/json`
   ([`config/config_initializer.go#L52`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/config/config_initializer.go#L52)).
   `encoding/json` matches keys to fields without letter case. A repeated
   key decodes again into the same field, so a repeated object merges
   into the first one. The decoder reads only the first JSON value of the
   file. jq is case sensitive, keeps only the last of two equal keys, and
   reads every value. The deployment test reads the file with
   `serde_json`, which keeps the last repeated key. The `vuln` task
   therefore requires one JSON value, no repeated key (the leaf paths of
   the `jq --stream` token stream equal those of the parsed value), and
   lowercase keys (`^[a-z0-9_]+$`) outside the record type names in
   `records`. The same check now rejects Airbrake configuration and
   the two optional ZMQ JSON key file settings.

## Decision classes

- **M (not affected):** module only. The binary does not import the
  package that contains the vulnerable code.
- **P (not affected):** the package is imported, but govulncheck finds no
  call of a vulnerable symbol.
- **D (not affected while the premise holds):** vulnerable symbols are
  reachable only through a dispatcher that this deployment does not
  configure (fact 5). A check fails when the premise breaks.
- **C (not affected):** the graph reaches a symbol, but the configured
  handlers, data sources or arguments exclude the vulnerable condition.
- **F (false positive):** the advisory does not apply to the deployed
  version.
- **Fixed in build:** the build installs the fixed version.
- **Accepted:** no fix exists. A compensating control and a reassessment
  rule apply.
- **Needs action:** a fix is due. No ignore entry is allowed.

The KEV column shows "no" when the catalog version 2026.12.22 does not
list the CVE. The catalog lists only CVE IDs, so an advisory without a CVE
ID cannot be in it. Severity is the GitHub advisory rating with the score
that osv-scanner shows. "not rated" means that OSV has no severity for the
group.

## Go modules in `/fleet-telemetry`

Fix versions are from the OSV records. No `fleet-telemetry` release
contains them; v0.10.2 is the newest release, and upstream `main` is at
the same commit.

### github.com/aws/aws-sdk-go

v1.44.278. Imported only by `datastore/kinesis` (`aws`, `aws/session`,
`service/kinesis`).

| ID (aliases) | Severity | KEV | Reachability and evidence | Decision |
| ------------ | -------- | --- | ------------------------- | -------- |
| GO-2022-0635 (CVE-2020-8912, GHSA-7f33-f4f5-xwgw) | not rated | no | `service/s3/s3crypto` is not imported. govulncheck: module only. No fix exists in SDK v1. | M |
| GO-2022-0646 (CVE-2020-8911, GHSA-f5pg-7wfw-84q9) | not rated | no | Same as above. | M |

### Go HTTP and JSON

The [December security release](https://groups.google.com/g/golang-announce/c/m-SiZ8ZdQyI)
fixes all six groups in Go 1.27.5. GO-2026-7051 and GO-2026-7052 also
require x/net v0.64.0 for the separate module. The upstream binary has
v0.63.0. OSV supplied no severity for these six groups. Both scans found
symbols for all six groups. All six have class C and no KEV match.

The Tesla [streaming server](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/server/streaming/server.go#L80-L145)
handles the WebSocket upgrade and serves a fixed status response.
The [metrics server](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/server/monitoring/metrics_server.go#L35-L68)
uses its own handler. Neither uses the default mux that registers
[pprof](https://github.com/golang/go/blob/go1.27.4/src/net/http/pprof/pprof.go#L95-L105).
The profiler is off (fact 6). No HTTP dispatcher is enabled (fact 5).
[Airbrake](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/config/config.go#L563-L579)
has a separate switch. The deployment configuration omits it, so the notifier
is nil. The `vuln` check enforces this premise.

| Group | Reason for the decision |
| ----- | ----------------------- |
| [GO-2026-7037](https://pkg.go.dev/vuln/GO-2026-7037) (CVE-2026-97048) | The form-reading trace runs through [pprof.Profile](https://github.com/golang/go/blob/go1.27.4/src/net/http/pprof/pprof.go#L144-L146). The active handlers neither parse forms nor proxy responses. |
| [GO-2026-7038](https://pkg.go.dev/vuln/GO-2026-7038) (CVE-2026-97050) | The legacy JSON decoder reads [local configuration](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/config/config_initializer.go#L43-L53). gRPC reads a literal empty object. [ZMQ key files](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/datastore/zmq/zmq.go#L130-L158) are disabled. The vehicle sends a [binary envelope](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/telemetry/serializer.go#L37-L59) with protobuf records. No vehicle-controlled JSON decode was identified. |
| [GO-2026-7039](https://pkg.go.dev/vuln/GO-2026-7039) (CVE-2026-97049) | The disabled profiler would reach [multipart parsing](https://github.com/golang/go/blob/go1.27.4/src/net/http/request.go#L1393-L1445). Active handlers do not read multipart forms. |
| [GO-2026-7049](https://pkg.go.dev/vuln/GO-2026-7049) (CVE-2026-97053) | The outbound client traces involve Airbrake or Kinesis. Neither runs. The deployment does not send the affected sequence of requests through an HTTPS proxy. |
| [GO-2026-7051](https://pkg.go.dev/vuln/GO-2026-7051) (CVE-2026-97044) | Airbrake, MQTT and Kinesis are off. No handler supplies a peer-controlled host to the [outgoing request conversion](https://github.com/golang/go/blob/go1.27.4/src/net/http/request.go#L603-L632). The separate x/net IDNA trace starts at Airbrake. |
| [GO-2026-7052](https://pkg.go.dev/vuln/GO-2026-7052) (CVE-2026-97047) | HTTP/2 serving is reachable, but no active handler forwards a backend response or sets [response trailers](https://github.com/golang/go/blob/go1.27.4/src/net/http/internal/http2/server.go#L2601-L2603). Neither scan showed ReverseProxy.ServeHTTP. Separate x/net/http2 is package only. |

[GO-2026-6278](https://pkg.go.dev/vuln/GO-2026-6278) was withdrawn on
9 December. Its old filter has been removed.

### github.com/teslamotors/fleet-telemetry

The binary reports the main module as `(devel)`, because upstream builds
with `go build cmd/main.go`
([`Makefile#L27`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/Makefile#L27)).
osv-scanner cannot compare `(devel)` with a version range and reports it.

| ID (aliases) | Severity | KEV | Reachability and evidence | Decision |
| ------------ | -------- | --- | ------------------------- | -------- |
| GO-2026-5553 (GHSA-prxj-3gcv-cqrh) | MODERATE 5.9 | no CVE | Affected range: before 0.9.0. The fix is commit [`d5ca0da`](https://github.com/teslamotors/fleet-telemetry/commit/d5ca0dab55812029fd38eb77f079f74ce4f47286) (the advisory names it). `git merge-base --is-ancestor d5ca0da v0.10.2` succeeds. The binary contains the string `missing_verified_client_certificate`, which the fix adds, and not `missing_certificate_error`, which the fix removes. The image tag is `v0.10.2`. | F |

### OpenTelemetry modules

`go.opentelemetry.io/otel` and `go.opentelemetry.io/otel/trace` v1.45.0,
fixed in 1.47.0. No upstream source file imports an OpenTelemetry
package. Import graph (`GOOS=linux GOARCH=amd64 go list -deps ./cmd` at
the tag): the modules enter the build through the Google Cloud client
stack. `cloud.google.com/go/pubsub` imports `otel`, `otel/propagation`,
and `otel/trace`. `otelgrpc` (imported by
`google.golang.org/api/transport/grpc` and
`cloud.google.com/go/auth/grpctransport`) and `otelhttp` (imported by
`google.golang.org/api/transport/http` and
`cloud.google.com/go/auth/httptransport`) import the same packages. Two
upstream packages import `cloud.google.com/go/pubsub`:
`datastore/googlepubsub` (the Pub/Sub dispatcher) and `config`, which
uses it only as a field type (`Publisher *pubsub.Client`,
[`config/config.go#L148`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/config/config.go#L148)).
The only call that creates a Pub/Sub client is in
`datastore/googlepubsub/publisher.go#L56`, which runs only for the
Pub/Sub producer (fact 5).

#### go.opentelemetry.io/otel

| ID (aliases) | Severity | KEV | Reachability and evidence | Decision |
| ------------ | -------- | --- | ------------------------- | -------- |
| GO-2026-6975 (CVE-2026-128086, GHSA-rrfc-gjm9-cgrj) | not rated | no | Memory allocation amplification in the W3C baggage parser (`baggage.Parse`, `propagation.Baggage.Extract`). govulncheck source and binary mode: package only, no call. | P |

#### go.opentelemetry.io/otel/trace

| ID (aliases) | Severity | KEV | Reachability and evidence | Decision |
| ------------ | -------- | --- | ------------------------- | -------- |
| GO-2026-6974 (CVE-2026-128085, GHSA-q7gw-24fr-5p69) | MODERATE 5.3 | no | The attribute value length limit does not count U+FFFD runes correctly. The vulnerable symbols of this module are the methods of `autoSpan` and `autoTracer.Start`. govulncheck reports them as called in both modes. The source traces start at `main` with interface calls (`json.SemanticError.Error`, `gobrake.Notifier.NotifyOnPanic`), or pass `googlepubsub.Producer.Produce` (fact 5). The types exist only in the auto-instrumentation path. `autoTracer` comes only from `autoTracerProvider.Tracer`, and `autoSpan` only from `autoTracer.Start` ([otel/trace v1.45.0 `auto.go#L28-L57`](https://github.com/open-telemetry/opentelemetry-go/blob/trace/v1.45.0/trace/auto.go#L28-L57)). `newAutoTracerProvider` returns the provider. `noopSpan.tracerProvider` calls it only when `*autoInstEnabled` is true ([`noop.go#L84-L105`](https://github.com/open-telemetry/opentelemetry-go/blob/trace/v1.45.0/trace/noop.go#L84-L105)); `(*autoSpan).TracerProvider` needs an `autoSpan` that already exists. `autoInstEnabled` is an unexported package variable that points to `false`. No Go code of the package writes it. The eBPF agent of `go.opentelemetry.io/auto` writes it from outside the process when it attaches (the comment at `noop.go#L89-L93`). No such agent runs: the container runs only `ingest` and `fleet-telemetry`, as user 10001 without capabilities. The global tracer of `otel/internal/global` has its own switch of the same kind and then uses `go.opentelemetry.io/auto/sdk`, not `autoSpan` ([otel v1.45.0 `internal/global/trace.go#L144-L188`](https://github.com/open-telemetry/opentelemetry-go/blob/v1.45.0/internal/global/trace.go#L144-L188)). | C |

## Static C libraries in `/fleet-telemetry`

osv-scanner and govulncheck do not see C libraries that are linked into
the binary. Two sources put static C code into `/fleet-telemetry`:

- The upstream Dockerfile builds libzmq 4.3.5 as a static library
  ([`Dockerfile#L14-L20`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/Dockerfile#L14-L20)).
  It also builds libsodium 1.0.22
  ([`Dockerfile#L5-L11`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/Dockerfile#L5-L11)),
  but the libzmq build does not use it: libzmq's `./configure` runs
  without `--with-libsodium`. libzmq 4.3.5 has no tweetnacl copy; it
  enables CURVE only with libsodium
  ([`configure.ac#L561-L623`](https://github.com/zeromq/libzmq/blob/v4.3.5/configure.ac#L561-L623):
  `--with-libsodium` "default=no", and without it no CURVE library is
  selected). The binary confirms this: it has no file symbol `tweetnacl.c`
  and no `curve_*` file; no C symbol starts with `sodium_`,
  `crypto_box`, `crypto_core_ed25519`, or `crypto_generichash`;
  `zmq::random_open()` and `zmq::random_close()` are a single `retq`
  each; and the binary contains no `libsodium` string. libsodium is not
  linked, and CURVE is not in the build.
- `confluent-kafka-go/v2` v2.16.1 links its prebuilt bundle
  `kafka/librdkafka_vendor/librdkafka_glibc_linux_amd64.a` (SHA-256
  `186e2f2bfe9f2a311dd3ddd842ec29085c1c4889932e71c9ca82647c474b4703`;
  the module hash in the binary is `h1:/ijZ+cEblgBZFkqNbcZL28MPb7QftY/c6EpRjda9vOQ=`).
  The bundle contains librdkafka and the libraries that librdkafka v2.16.0
  builds from source
  ([`mklove/modules`](https://github.com/confluentinc/librdkafka/tree/v2.16.0/mklove/modules)).

| Component | Version | Evidence of the version | Use in this deployment |
| --------- | ------- | ----------------------- | ---------------------- |
| libzmq | 4.3.5 | Upstream `Dockerfile#L15`; `zmq_version` in the binary returns 4, 3, 5. | At each start, the Go package `zmq4` creates a libzmq context, without a socket (see "Code that runs at each start"). The `zmq` dispatcher binds a PUB socket on `tcp://127.0.0.1:5284` (see "Code that runs with the `zmq` dispatcher"). |
| SHA-1 (copy in libzmq 4.3.5, `external/sha1`) | the libzmq 4.3.5 copy | Binary: file symbol `sha1.c`, next to the libzmq WebSocket files (`ws_engine.cpp`, `ws_listener.cpp`). | Used by the libzmq WebSocket transport only. Not configured. |
| libsodium | not linked | See above: built by the upstream Dockerfile, but not used by the libzmq build; no libsodium symbol or string in the binary. | Not applicable. |
| librdkafka | 2.16.0 | `rd_kafka_version` in the binary returns `0x021000ff`; `RD_KAFKA_VERSION` of the bundled `rdkafka.h`. | Only behind the `kafka` dispatcher. |
| OpenSSL (libssl, libcrypto) | 3.5.8 | String `OpenSSL 3.5.8 25 Aug 2026` in the binary; `configure.libssl` sets 3.5.8. | The CPU feature detection runs at each start (see "Code that runs at each start"). All other code only behind the `kafka` dispatcher. |
| libcurl | 8.22.0 | String `libcurl/8.22.0` in the bundle archive; `configure.libcurl` sets 8.22.0. The binary contains the names of 77 curl objects, but not `version.o`. | Used by librdkafka for HTTP requests, for example the OAUTHBEARER OIDC token request. Only behind the `kafka` dispatcher. |
| zlib | 1.3.2 | Strings `deflate 1.3.2` and `inflate 1.3.2` in the binary; `configure.zlib` sets 1.3.2. | Only behind the `kafka` dispatcher. The gzip file functions (`gzwrite.o`, `gzlib.o`, `gzread.o`) are not linked. |
| zstd | 1.5.7 | `ZSTD_versionNumber` returns 10507; `configure.libzstd` sets 1.5.7. | Only behind the `kafka` dispatcher. |
| lz4 | 1.9.4 (librdkafka copy) | `LZ4_versionNumber` returns 10904; `src/lz4.h` of librdkafka v2.16.0; `LICENSES.txt` of the bundle names lz4 commit `5ff8396` (tag `v1.9.4`). | Only behind the `kafka` dispatcher. |
| Cyrus SASL | not linked | The binary has no `sasl_*` and no `gss_*` symbol; `rdkafka_sasl*.o` is librdkafka code (PLAIN, SCRAM, OAUTHBEARER). | Not applicable. |

Evidence against the binary itself, for each row:

- **From the binary alone:** libzmq (`zmq_version`), SHA-1 (file
  symbol), librdkafka (`rd_kafka_version`), OpenSSL (version string; 549
  `libcrypto-lib-*`, 72 `libssl-lib-*`, 139 `libdefault-lib-*`, and 8
  `libcommon-lib-*` object names), zlib (version strings; `adler32.o`,
  `deflate.o`, `inflate.o`), zstd (`ZSTD_versionNumber`; `zstd_*.o`
  object names), lz4 (`LZ4_versionNumber`), and the absence of libsodium,
  CURVE, and Cyrus SASL (no symbol, no string).
- **Partly from the bundle archive:** libcurl. The binary proves that
  libcurl is linked (77 `libcurl_la-*.o` object names, 94 `curl_*`
  symbols), but it has no version string, because `version.o` is not
  linked. The version 8.22.0 comes from the string `libcurl/8.22.0` in
  the bundle archive of the module that the binary records (same `h1:`
  hash) and from `configure.libcurl` of librdkafka v2.16.0.
- **Completeness:** the ELF symbol table has 1118 file symbols. After
  removal of the files of libzmq 4.3.5 (`src/`, `external/sha1`),
  librdkafka v2.16.0 (`src/` with its copies of lz4, xxhash, snappy,
  cJSON, crc32c, nanopb, and the HDR histogram), OpenSSL, libcurl, zlib,
  zstd, the cgo files of the Go packages (also `dummy.c` of `zmq4`), the
  Go linker entry `go.go`, and the C run time (`crt1.o`, `crtstuff.c`, its
  unnamed end marker, and the Go `runtime/cgo` files), no file symbol is
  left. The list above is complete for the code that has file symbols.

**Code that runs at each start.** Some code of the static components runs
at each start, in every configuration. Method: the ELF dynamic section
(`objdump -p`: `INIT`, `INIT_ARRAY` of 2 entries, `FINI`, `FINI_ARRAY`,
no `PREINIT_ARRAY`), the disassembly of `_init` and of each
`.init_array` entry, and the direct calls of the 497 Go package `init`
functions (`go tool objdump`). The glibc start code calls `_init`
(`DT_INIT`) and then the `.init_array` entries before `main`.

| Start path | What it runs | Input | Evidence |
| ---------- | ------------ | ----- | -------- |
| ELF `_init` | `OPENSSL_cpuid_setup` of OpenSSL 3.5.8: CPU feature detection. It reads the environment variable `OPENSSL_ia32cap` (`getenv`), parses it with `ossl_strtouint64`, and runs `OPENSSL_ia32_cpuid` (the `CPUID` instruction). | The process environment and the CPU. No network input. The environment comes from the Railway service variables; no file of this repository sets `OPENSSL_ia32cap`. | `_init` at `0x408000` calls `OPENSSL_cpuid_setup`; its only calls are `getenv@plt`, `ossl_strtouint64`, and `OPENSSL_ia32_cpuid`. OpenSSL 3.5.8 [`crypto/cpuid.c#L94-L171`](https://github.com/openssl/openssl/blob/openssl-3.5.8/crypto/cpuid.c#L94-L171). None of the 26 OSV records for OpenSSL 3.5.8 contains `cpuid` or `ia32cap` in its summary or details. |
| ELF `.init_array` | `frame_dummy` (C run time) and the libzmq constructor of `ctx.cpp`, which only sets `zmq::ctx_t::max_socket_id` to 0. | None. | Disassembly of both entries. |
| Go `zmq4.init.0` | `zmq_version`, then `zmq4_ctx_new` (libzmq `zmq_ctx_new`): it allocates a `ctx_t`, reads `getpid`, and creates the local signalling descriptor of the terminate mailbox (`eventfd`). `zmq::random_open()` is a single `retq` in this build, so no random source is read. It opens no network socket and starts no I/O thread: libzmq starts the reaper and the I/O threads only with the first socket. | None (the process ID only). No network input. | `go tool objdump`: the only Go `init` with a direct call into C is `zmq4.init.0` (calls `Version` and `_C2func_zmq4_ctx_new`); [`zmq4.go#L129-L158`](https://github.com/pebbe/zmq4/blob/v1.2.10/zmq4.go#L129-L158). libzmq 4.3.5 [`zmq.cpp#L109-L126`](https://github.com/zeromq/libzmq/blob/v4.3.5/src/zmq.cpp#L109-L126), [`ctx.cpp#L49-L79`](https://github.com/zeromq/libzmq/blob/v4.3.5/src/ctx.cpp#L49-L79), [`ctx.cpp#L458-L497`](https://github.com/zeromq/libzmq/blob/v4.3.5/src/ctx.cpp#L458-L497) (`start` only in `create_socket`). |

**Code that runs with the `zmq` dispatcher.** The deployed
configuration sends every record type to `zmq`. At start,
`zmq.NewProducer` creates a PUB socket (libzmq starts its reaper and one
I/O thread) and binds `tcp://127.0.0.1:5284`
([`datastore/zmq/zmq.go#L115-L187`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/datastore/zmq/zmq.go#L115-L187)).
Then libzmq runs its TCP listener, the ZMTP handshake with the NULL
mechanism, the subscription handling, and the message framing for each
peer that connects. Input: only peers on the loopback interface of the
container. Two processes run there: `ingest`, whose SUB socket (the
`zeromq` crate) is the only peer, and `fleet-telemetry` itself. The
deployment test requires the literal address `127.0.0.1`, so no other host
can connect. CURVE is not in the build. The transport is `tcp://`, not
`ws://`, so the SHA-1 copy of the WebSocket transport does not run. The
OSV query for the release commit of libzmq 4.3.5 has no record (table
below).

Which libzmq code takes input from a peer: the TCP listener and accept;
the greeting, which also selects the older protocols, because libzmq
4.3.5 accepts ZMTP 1.0 and 2.0 peers (`src/zmtp_engine.cpp`, the
`v1_decoder` and `v2_decoder` paths) besides ZMTP 3.x; the NULL mechanism
handshake (the peer sends its greeting, mechanism name, and READY command
with its socket type); the ZMTP 3.1 `PING` command, which libzmq answers
with `PONG`; the SUB/XSUB subscription messages (the topic prefixes that
PUB matches); and the decoders of the frame headers. The PUB socket sends
records, and it reads and discards every other message of a peer. The CI job `image-check` shows that the SUB
socket of `ingest` connects, subscribes, and settles on this socket of
the real binary, and that it reconnects after each child exit.

Who can be a peer: only a process inside the container, through the
loopback interface. Railway exposes only the TCP proxy to port 4443, and
the deployment test requires `zmq.addr` on the literal address
`127.0.0.1`. The container runs two processes, `ingest` and
`fleet-telemetry`, both as user 10001 without capabilities, and no shell
or other program stays running. The container starts as root: on
Railway the init of Railway (PID 1) runs as root, and the entrypoint runs
as root until it replaces itself with `ingest` through `setpriv`. A process of that user that ran in the container (for
example after a code-execution fault in `fleet-telemetry`; a
`railway ssh` session has at least the same access) could connect to
port 5284 and subscribe: it
would get a copy of every record, with the VIN and the location, and it
could send malformed ZMTP to libzmq. Such a process could already read
the records and the TLS key directly (same user, same files and
memory), so the listener adds no access that the user does not have.

Decision: the listener changes no decision. The code is reachable only
from inside the container, and only by the user that already holds the
data.

The direct-call scan does not follow indirect calls from a Go `init`
function. The Go packages with C calls in the binary are `kafka` of
`confluent-kafka-go` (no `init` function), `zmq4`, and the standard
packages `net` and `os/user`, which call libc only for name and user
lookups.

**Bundled OpenSSL in the deployed configuration.** Apart from
`OPENSSL_cpuid_setup` at start, no OpenSSL, libcurl, or librdkafka code
runs without the `kafka` dispatcher:

- The vehicle TLS server and every Go TLS client use Go `crypto/tls`,
  which is pure Go. The binary does not call the Debian `libssl` either:
  `libssl.so` is not in its `NEEDED` list.
- OpenSSL and libcurl are in the bundle only for librdkafka. Go code
  reaches librdkafka only through the `confluent-kafka-go/v2/kafka`
  package, which has no `init` function. Upstream imports that package
  in `datastore/kafka` and in `config`. `config` uses only the Go type
  `ConfigMap` and calls `convertKafkaConfig` only for the Kafka producer
  ([`config/config.go#L386-L396`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/config/config.go#L386-L396)).
- libzmq does not use OpenSSL: the binary has no GnuTLS symbol and no
  libzmq TLS transport, and CURVE is not in the build.
- The deployment test fails when a record type names a dispatcher other
  than `zmq`. `vuln` fails on a repeated `records` object (fact 8).

The start code takes no network input, so the decision for OpenSSL and
libcurl stays class D: the network-facing code of these components is
reachable only through the `kafka` dispatcher.

**Manual advisory comparison** (OSV queries by release commit, not a
scanner result):

| Component | Release commit | OSV records | Decision |
| --------- | -------------- | ----------- | -------- |
| OpenSSL 3.5.8 | `f4dc4d5` (tag `openssl-3.5.8`) | 26 (26 CVE IDs) | Not affected while the `kafka` dispatcher is not configured (class D). The records were not compared one by one. |
| libcurl 8.22.0 | `0134682` (tag `curl-8_22_0`) | 38 (38 CVE IDs) | Class D, as above. Not compared one by one. |
| zlib 1.3.2 | `da607da` (tag `v1.3.2`) | 1 (CVE-2026-85091) | Not affected: the fault is in `gzwrite`, and the gzip file functions are not linked (no `gzwrite.o`, no `gzwrite` symbol). |
| zstd 1.5.7 | `f8745da` (tag `v1.5.7`) | 0 | No record. |
| lz4 1.9.4 | `5ff8396` (tag `v1.9.4`) | 0 | No record. |
| librdkafka 2.16.0 | `c6c9973` (tag `v2.16.0`) | 0 | No record. Class D. |
| libzmq 4.3.5 | `622fc6d` (tag `v4.3.5`) | 0 | No record. |
| SHA-1 (libzmq copy) | none of its own | not applicable | A file of the libzmq repository, covered by the libzmq 4.3.5 query. Reachable only through the WebSocket transport, which is not configured. |
| libsodium 1.0.22 | `77e1ce5` (tag `1.0.22-RELEASE`) | 0 | Not linked (see above). |

An empty OSV answer does not prove that no vulnerability exists. The 65
CVE IDs of these records are not in the CISA KEV catalog 2026.12.22. The
OpenSSL and curl records are not compared one by one, because the code is
not reachable in this deployment; the dispatcher check of the deployment
test guards this decision. Compare them before any change enables the `kafka`
dispatcher.

STACK.md §13 records this surface as a gap without a scanner.

## Debian 12 packages of the upstream image

The upstream image is based on `gcr.io/distroless/cc-debian12`. The scan
finds 60 gating Debian 12 groups across `ca-certificates` (1),
`gcc-12` (6), `glibc` (29), `openssl` (21), and `tzdata` (3).

Decision: **not in the production image.** Evidence: the production
`Dockerfile` copies only `/fleet-telemetry` from the stage `upstream`
(fact 1). The production base is Debian 13, and its packages are triaged
below. One `PackageOverrides` entry with `ecosystem = "Debian:12"`
ignores these advisories in the upstream image scan only. The `vuln` task
fails when the Dockerfile copies another file between stages.

## Debian 13 base

The production image is `debian:trixie-slim` with `ca-certificates` and
`libstdc++6`. `libstdc++6` is already in the base image.

### Fixes now in the base image

| Source package | Groups | Fixed version | Evidence |
| -------------- | ------ | ------------- | -------- |
| libzstd | DEBIAN-CVE-2026-124851, DSA-6657-1 (24 November 2026) | 1.5.7+dfsg-1+deb13u1 | `trixie-security` Packages index of 26 November 2026 lists `libzstd1` 1.5.7+dfsg-1+deb13u1. |
| shadow | DEBIAN-CVE-2026-135901, DSA-6661-1 (25 November 2026) | 1:4.17.4-2+deb13u1 | The same index lists `passwd` and `login.defs` 1:4.17.4-2+deb13u1. |
| shadow | [DEBIAN-CVE-2026-150246](https://security-tracker.debian.org/tracker/CVE-2026-150246), DSA-6714-1 | 1:4.17.5-0+deb13u1 | The 16 December `trixie-security` amd64 index lists this version for both `passwd` and `login.defs`. The two OSV records agree on the fixed version. |
| openssl | DEBIAN-CVE-2026-35190, -84785, -84786, -88822, -88823, -95691, -95692, -107493, -107494, -107496, -120666, -121482, -124709, DSA-6682-1 (4 December 2026) | 3.5.10-1~deb13u1 | `trixie-security` Packages index of 6 December 2026 lists `libssl3t64`, `openssl`, and `openssl-provider-legacy` 3.5.10-1~deb13u1. The OSV `Debian:13` ranges of the 13 DEBIAN-CVE groups have the `fixed` event 3.5.10-1~deb13u1. The running services do not load the Debian OpenSSL (see below). |
| glibc | DEBIAN-CVE-2026-84243, -100290, -115819, -121757, -121758, -124024, -126765, -136270, DSA-6693-1 (8 December 2026) | 2.41-12+deb13u6 | `trixie-security` Packages index of 9 December 2026 (Release file 03:17 UTC; SHA-256 of `Packages.xz` checked against it) lists `libc6` and `libc-bin` 2.41-12+deb13u6. The OSV `Debian:13` ranges of the 8 DEBIAN-CVE groups and of DSA-6693-1 have the `fixed` event 2.41-12+deb13u6. The 9 December base had 2.41-12+deb13u5. A local build of both Dockerfiles for linux/amd64 on 9 December 2026 installed 2.41-12+deb13u6 (`/var/lib/dpkg/status` of the built images). |

On 23 December the linux/amd64 base archive already lists the
versions above or newer in `/var/lib/dpkg/status`. In particular,
`passwd` is 1:4.17.5-0+deb13u1 and `libc6` is 2.41-12+deb13u6.
OSV no longer reports these 29 groups. Remove their filters so that a
regression fails the scan. Both Dockerfiles still upgrade packages.

Trade-off: the build installs the security fixes of the build date, so
two builds of the same commit can differ. The base tag stays
`debian:trixie-slim`; a digest pin or an apt snapshot gives a repeatable
build, but holds back every security fix until the next pin update. The
built image is not scanned (STACK.md §13). The post-release check reads
the build log (STACK.md §15).

### No Debian fix: accepted as a group

On 26 December 2026, 93 groups had no Debian 13 fix. The acceptance
depends on the individual conditions below.

Loaded by the ingest processes (11 groups). The Rust binary loads glibc
and libgcc_s. The Tesla binary also loads libstdc++. CI checks the Rust
binary with `ldd`. The `aws-lc-sys` C code is linked statically.

| Source package | Groups (max score) |
| -------------- | ------------------ |
| glibc (`libc6`) | DEBIAN-CVE-2026-145112 (3.7), -146837 (7.0), -146838 (7.4), -148716 (unrated in OSV) |
| gcc-14 (`libstdc++6`, `libgcc-s1`) | DEBIAN-CVE-2026-95619 (7.7), -102010 (7.0), -114690 (6.2), -114691 (5.9), -115455 (6.5), -115456 (3.7), -125709 (4.2) |

For the DNS case see [resolver settings](#resolver-settings) below.
The three earlier glibc groups, with the dynamic imports of each object that a
process of the ingest image loads or runs. Checked with `objdump -T` on
9 December 2026, linux/amd64: `/fleet-telemetry`, `libstdc++.so.6`,
`libgcc_s.so.1`, and `libm.so.6`, and `dash`, `rm`, `chown`, `setpriv`,
and `libcap-ng.so.0` of the base image; `ingest` of a local build of
`ingest/Dockerfile`. No check holds these imports.

| Advisory | Faulty function | Importer in the ingest image | Reason for "accepted" |
| -------- | --------------- | ---------------------------- | --------------------- |
| [DEBIAN-CVE-2026-145112](https://osv.dev/vulnerability/DEBIAN-CVE-2026-145112) | `regcomp`, `regexec` on a failed allocation | `/fleet-telemetry` | The same faulty functions as DEBIAN-CVE-2026-100290 in another internal function. The fault needs a failed allocation (CVSS `A:L`). |
| [DEBIAN-CVE-2026-146837](https://osv.dev/vulnerability/DEBIAN-CVE-2026-146837) | `catopen` with a `LANG` value that contains `/` or `..` | none | The fault needs an attacker who sets `LANG`. The image sets no `LANG`, and the service variables of STACK.md §15 do not include it. The Railway variable names were not read on 9 December 2026. |
| [DEBIAN-CVE-2026-146838](https://osv.dev/vulnerability/DEBIAN-CVE-2026-146838) | `wcrtomb`, `wcsrtombs` with the CP1255 character set | `libstdc++.so.6` (`wcrtomb`, `wcsnrtombs`) | CP1255 is the character set of the locale `yi_US` only. `/usr/lib/locale` of the base image holds only `C.utf8`, so no process can select `yi_US`. |

Run by the entrypoint, not affected (5 groups). `ingest/entrypoint.sh`
runs as root at each start, before the drop
to user 10001. Besides the builtins of `/bin/sh` (dash), it runs three
programs once, with fixed arguments and no input from the network: `rm`
and `chown` (coreutils 9.7-3) and `setpriv` (util-linux
2.41.5-0+deb13u1). Checked in `debian:trixie-slim` for linux/amd64
(`crane export` and `objdump -p`): `rm` and `chown` load
only `libc.so.6`; `setpriv` loads `libcap-ng.so.0` (libcap-ng
0.8.5-4+b1) and `libc.so.6`. The scan has no gating advisory for
coreutils, libcap-ng, or dash. The five util-linux groups are in other
programs of the package (OSV details):
DEBIAN-CVE-2026-3184 is in `login -h`; -76642, -78409, and -78410 are
in `mount` and its `X-mount.*` options (libmount); -78408 is in
`nsenter --join-cgroup`. `setpriv` does not load libmount and does not
run these programs. Decision: **accepted**, with the reason "not
affected". `vuln` pins the git blob ID of the entrypoint: a change of
the file fails `vuln` and repeats this split.

| Source package | Groups (max score) |
| -------------- | ------------------ |
| util-linux | DEBIAN-CVE-2026-3184 (5.3), -76642 (8.5), -78408 (7.9), -78409 (7.0), -78410 (7.8) |

On disk only; the running service does not execute or load these
packages (77 groups). Besides its shell builtins, the entrypoint runs
only `rm`, `chown`, and `setpriv` (above); dash and these programs load only the libraries
named above. The `chmod` and `install` steps run at build time.

| Source package | Groups (max score) |
| -------------- | ------------------ |
| acl | DEBIAN-CVE-2026-54369 (8.4), -54370 (7.2) |
| attr | DEBIAN-CVE-2026-54371 (8.4) |
| bzip2 | DEBIAN-CVE-2026-42250 (4.8) |
| dpkg | DEBIAN-CVE-2026-91094 (5.5) |
| ncurses | DEBIAN-CVE-2025-6141 (4.8), DEBIAN-CVE-2025-69720 (7.8) |
| openssl | DEBIAN-CVE-2026-95690 (5.3), -121481 (5.9) |
| pam | DEBIAN-CVE-2025-8941 (7.8), DEBIAN-CVE-2026-54411 (6.9) |
| perl | DEBIAN-CVE-2026-9538 (7.5), -15534 (5.7), -40558 (5.3), -82560 (7.5), -139841, -139842, -139843, -139845, -148636 (7.5), -151128, -151129 (omitted scores are unrated) |
| shadow | DEBIAN-CVE-2024-56433 (3.6) |
| sqlite3 | DEBIAN-CVE-2026-50812 (5.5), -50813 (6.1), -119371 (6.8), -119372 (6.8), -119373 (8.5), -119374 (8.5), -119375 (6.8), -119376 (6.8), -119377 (3.3), -119378 (6.8), -119379 (8.5), -119586 (8.5), -119591 (6.8), -145576 (4.8), -145577 (2.0), -152923 (unrated) |
| systemd | DEBIAN-CVE-2026-15059 (5.5), -16742 (6.7) |
| tar | DEBIAN-CVE-2026-5704 (5.5), -18477 (4.4), -18508 (4.4) |

On 23 December the Debian tracker lists the following 14 additional
groups as open in trixie. OSV reports no fix for the installed versions.

| Library | Additional groups (DEBIAN-CVE-2026- prefix) | Decision |
| --- | --- | --- |
| [OpenSSL](https://security-tracker.debian.org/tracker/CVE-2026-120664) 3.5.10-1~deb13u1 | 120664 | The RFC 3779 chain verification issue requires accepting verification errors. Neither server uses Debian OpenSSL for TLS. |
| [SQLite](https://security-tracker.debian.org/tracker/source-package/sqlite3) 3.46.1-7+deb13u2 | 154739, 154740, 154741, 154742, 156327, 156328, 156329, 156330, 156331, 156332, 156333, 156334, 156335 | Neither server nor the entrypoint runs SQLite. |

On 26 December the scan reports 19 more SQLite groups for the same
version, published on 24 December (DEBIAN-CVE-2026- prefix): 159445, 159446, 159447, 159448, 159449, 159450, 159451, 159452, 159453, 159454, 159455, 159456, 159457, 159458, 159459, 159460, 159502, 159503, 159504.
The Debian tracker lists each as open in trixie with no fixed version.
The faults are in the SQLite library and its extensions, for SQL or a
database file that an attacker supplies. The base image digest is
unchanged. None is in CISA KEV 2026.12.23. The decision of the 13
groups above applies: neither server nor the entrypoint runs SQLite.

Classify these groups as on disk only for both services. Before release,
`ldd` on the deployed ingest binary, Tesla binary, shell, rm, chown,
setpriv and web server showed no libssl, libcrypto or libsqlite3.
The separate static OpenSSL copy has no certificate verification path
with Kafka disabled (see Static C libraries). Web checks W2 and W3
apply. Reassess on a linkage, command or dispatcher change, a Debian
fix, a KEV listing or the existing 25 January 2027 expiry.

[CVE-2026-152923](https://security-tracker.debian.org/tracker/CVE-2026-152923)
affects SQLite FTS5. On 16 December the Debian tracker lists it as open
in trixie and OSV lists no fixed version for `3.46.1-7+deb13u2`. Only
`libsqlite3-0` is present in the base. The entrypoint and the services
do not load or execute it. Both applications use PostgreSQL. Reassess
on a change to the runtime linkage or commands, a Debian fix, a KEV
listing, or expiry. The web decision uses W2 and W3 below.

The Go server does not use the Debian OpenSSL: it uses Go `crypto/tls`,
and `libssl` is not in its `NEEDED` list. The binary carries its own
static OpenSSL 3.5.8 for librdkafka. Of that code, only the CPU feature
detection `OPENSSL_cpuid_setup` runs in the deployed configuration, at
each start (see "Static C libraries").

Reassessment rule:

- The ignore entries expire on 2027-01-25. The entry for
  DEBIAN-CVE-2026-148716 expires on 2027-04-25 ([resolver
  settings](#resolver-settings)). Then `vuln` fails. Repeat the
  scan without the Debian ignore file, and record the new state.
- When Debian publishes a fix for a group of glibc or gcc-14 (loaded by the
  server), start a rebuild of the ingest image. `apt-get upgrade` installs
  the fix. A build can reuse a cached layer of the `apt-get` step, so the
  build log must show that the step ran. The ignore entry does not show
  that a fix appeared; this gap lasts until the expiry date.
- When `ingest` loads another library (the `ldd` check of the CI job
  `image-check` fails), repeat the split above for that library.

### Perl modules

[Debian](https://security-tracker.debian.org/tracker/source-package/perl)
reports seven more CVEs against perl 5.40.1-6+deb13u1. Both images contain
only perl-base. Neither service invokes Perl as part of normal operation.
This decision excludes package installation and manual diagnostics.
The base file list and the Debian upgrade payloads confirmed these cases.

- CVE-2026-139841, -139842, -139843 and -139845 affect File::Path.
  Version 2.18 is present but unused. The [module fix](https://fastapi.metacpan.org/source/JKEENAN/File-Path-2.21/Changes) is 2.21.
- CVE-2026-148636 affects [CPAN::Meta::YAML](https://fastapi.metacpan.org/source/ETHER/CPAN-Meta-YAML-0.021/Changes).
  The module is absent. This is the single high-rated new finding.
- CVE-2026-151128 and -151129 affect [Module::Load](https://fastapi.metacpan.org/source/BINGOS/Module-Load-0.40/CHANGES).
  The module is absent.

Reassess if the package set, entrypoint, or runtime use changes.

### Resolver settings

[DEBIAN-CVE-2026-148716](https://security-tracker.debian.org/tracker/CVE-2026-148716)
affects glibc 2.41-12+deb13u6 in the December base.
A malformed DNS reply can crash a process when `RES_NOAAAA` is set.
[Upstream](https://sourceware.org/git/?p=glibc.git;a=blob_plain;f=advisories/GLIBC-SA-2026-0037)
rates this 3.1. Debian lists no trixie fix. Both Rust services resolve
hostnames. The Tesla binary also imports `getaddrinfo` and `res_search`.
The decision is conditional on keeping this option off, including for
the short-lived migration process. TLS does not protect the resolver.

The [default flags](https://github.com/bminor/glibc/blob/glibc-2.41/resolv/resolv.h#L135-L164)
omit this option. [Resolver configuration](https://manpages.debian.org/trixie/manpages/resolv.conf.5.en.html)
can enable it through the resolver file or the environment. The project
does not enable it programmatically. W5 rejects direct resolver state
and context imports on web. The Tesla binary imports neither `_res` nor
`__res_state`. The child starts with a cleared environment.

CI runs `scripts/image-check-resolver.sh` inside each test image. A missing
file, `RES_OPTIONS` or any occurrence of `no-aaaa` fails the check. The
script reports no settings or addresses. No release step repeats the
check on Railway.

Owner decision of 26 December 2026 (issue #147): the release guides no
longer require a check of the Railway variable names and of the resolver
file over SSH. Reasons:

- Debian marks trixie "no-dsa: Minor issue". Only forky and sid have the
  fix (2.43-10). No stable Debian release has a fixed glibc.
- The worst case is a crash of the process. The out-of-bounds read
  returns no data to the attacker. Railway restarts the service.
- The fault needs a compromised DNS server. Such a server can already
  stop both services without this fault: it can withhold or forge the
  answer for the database host.
- The manual check added work to every release, also to a change that
  touches no image input.

Accepted consequence: Railway mounts its own resolver file. No check
reads it, or the variables of the running services. Both manual checks
last passed on both services on 15 December 2026.

Rebuild both services when Debian ships the fix. Then remove both ignore
entries and `scripts/image-check-resolver.sh`. Reassess on a base or
linking change, a KEV listing, or by 25 April 2027.

## Web image

The web image (`webapp/Dockerfile`) has one runtime image:
`debian:trixie-slim`, the base image of the ingest image. The `vuln` task
scans it once for each Dockerfile. The scan for `webapp/Dockerfile` reads
`docs/security/osv-scanner-web-debian.toml`, so the web decisions can
differ from the ingest decisions. The builder images
`node:<version>-trixie-slim` and `rust:<version>-slim-trixie` are not
scanned (STACK.md §13).

The entries of `osv-scanner-debian.toml` rely on the deployment facts of
the ingest image. The web image has other facts, and the entries of
`osv-scanner-web-debian.toml` rely on them:

- **W1. Image composition (checked).** The final stage takes only
  `/usr/local/bin/telemetry-web-server` from the stage `build` and the
  built SPA files (HTML, JavaScript, CSS, and their gzip copies) from the
  stage `web`. No Node runtime and no npm package is in the final image;
  the SPA code runs in the browser. The final stage installs no package and
  runs the same `apt-get upgrade` as the ingest image.
- **W2. One process (checked).** The image has a `USER 10001:10001` line
  and no entrypoint script. The server is the only process and runs as
  user 10001 with no permitted and no effective capabilities. It starts no
  program.
- **W3. Libraries (checked).** The server links only glibc (`libc.so.6`,
  `libm.so.6`, the ELF interpreter) and `libgcc_s.so.1` (gcc-14), as
  `ingest` does. It does not load `libstdc++.so.6`. It loads no Debian
  TLS library. The C code of `aws-lc-sys` (SQLx and spot-price TLS)
  is linked statically.
- **W4. Network input.** The service `telemetry-web` has a public
  address: the custom domain of the installation. The Railway edge ends
  TLS and forwards HTTP to the container. The service has no TCP proxy.
  The server parses each request with hyper (Rust); no Debian library
  parses request bytes. The session guard and the narrow agent allowlist
  govern the dashboard reads. Public and authenticated requests can
  reach the HTTP server. The server uses DNS for Neon and, when
  configured, for the fixed spot-price origin (ADR 0023). The process environment
  comes from the image `ENV` lines and the Railway service variables. An
  HTTP request cannot set a process environment variable: the server
  spawns no process (no `std::process::Command` in `crates/server/src`);
  `std::env::set_var` is `unsafe` in edition 2024 and the workspace
  forbids unsafe code (`unsafe_code = "forbid"`); and the binary imports
  no `setenv`, `putenv`, `unsetenv`, or `clearenv` (checked with W5).
- **W5. Imported glibc functions (checked).** The server does not import
  the following glibc entry points: no `regcomp`, `regexec`, or
  GNU `re_*` function; no `rpmatch`, which compiles a regular expression
  inside glibc; no `glob` or `wordexp`; no `iconv` function; no
  wide `scanf` function; no `gettext` function, `bindtextdomain`,
  `bind_textdomain_codeset`, or `textdomain`; no `catopen` or `catgets`;
  no `wcrtomb`, `wcsrtombs`, or `wcsnrtombs`, also not their `__*_chk`
  variants; and no `setlocale`, `newlocale`, or `uselocale`. It also
  imports no function that changes the environment (W4). For DNS the
  table rejects `__res_state`, `_res`, `res_n*` and `__res_n*`. These
  cover direct resolver state and explicit contexts. `getaddrinfo`
  remains permitted. The separate runtime checks are essential. The table
  `faulty_imports` of `scripts/image-check-web.sh` holds these functions,
  with the advisory ID as the key of a row. Each entry of
  `osv-scanner-web-debian.toml` that rests on W5 (an accepted glibc entry,
  or an entry with W5 in its reason) needs a row with its ID. The check
  reads each entry as a whole and fails on a line of another TOML syntax.

Decisions for the web image, by group of the "Debian 13 base" section:

| Groups | Decision for the web image | Reason |
| ------ | -------------------------- | ------ |
| util-linux, run by the entrypoint (5) | Applies, not affected | The web image runs no entrypoint and no util-linux program (W2). |
| On disk only (77) | Applies, not affected | The server does not execute these programs or load these libraries (W2, W3). |
| gcc-14 (7) | Accepted, not affected | Each fault is in libstdc++. The server loads only `libgcc_s` of gcc-14 (W3). |
| glibc (3) | Accepted, not affected | The server does not import the listed functions (W4, W5). |
| glibc resolver (1) | Conditional acceptance | [Resolver settings](#resolver-settings) and W5. |

OSV still lists no trixie fix for these eleven groups on 15 December.
The service can reach the DNS resolver even with no Debian HTTP parser.

| Advisory | Library | Faulty function | Loaded | Reachable from HTTP | Decision |
| -------- | ------- | --------------- | ------ | ------------------- | -------- |
| [DEBIAN-CVE-2026-95619](https://osv.dev/vulnerability/DEBIAN-CVE-2026-95619) | libstdc++ (gcc-14) | aligned `operator new` | no (W3) | no: not loaded | not affected |
| [DEBIAN-CVE-2026-102010](https://osv.dev/vulnerability/DEBIAN-CVE-2026-102010) | libstdc++ (gcc-14) | `erase_if` of a priority queue | no (W3) | no: not loaded | not affected |
| [DEBIAN-CVE-2026-114690](https://osv.dev/vulnerability/DEBIAN-CVE-2026-114690) | libstdc++ (gcc-14) | parallel mode search | no (W3) | no: not loaded | not affected |
| [DEBIAN-CVE-2026-114691](https://osv.dev/vulnerability/DEBIAN-CVE-2026-114691) | libstdc++ (gcc-14) | `std::vector<bool>` constructor | no (W3) | no: not loaded | not affected |
| [DEBIAN-CVE-2026-115455](https://osv.dev/vulnerability/DEBIAN-CVE-2026-115455) | libstdc++ (gcc-14) | `bitset` extraction from a wide stream | no (W3) | no: not loaded | not affected |
| [DEBIAN-CVE-2026-115456](https://osv.dev/vulnerability/DEBIAN-CVE-2026-115456) | libstdc++ (gcc-14) | `std::from_chars` | no (W3) | no: not loaded | not affected |
| [DEBIAN-CVE-2026-125709](https://osv.dev/vulnerability/DEBIAN-CVE-2026-125709) | libstdc++ (gcc-14) | file stream write | no (W3) | no: not loaded | not affected |
| [DEBIAN-CVE-2026-145112](https://osv.dev/vulnerability/DEBIAN-CVE-2026-145112) | glibc | `regcomp`, `regexec` on a failed allocation | yes | no: not imported (W5) | not affected |
| [DEBIAN-CVE-2026-146837](https://osv.dev/vulnerability/DEBIAN-CVE-2026-146837) | glibc | `catopen` with a `LANG` value that contains `/` or `..` | yes | no: not imported (W5); an HTTP request cannot set the environment (W4), and the service has no `LANG` variable (limits below) | not affected |
| [DEBIAN-CVE-2026-146838](https://osv.dev/vulnerability/DEBIAN-CVE-2026-146838) | glibc | `wcrtomb`, `wcsrtombs` with the CP1255 character set of the locale `yi_US` | yes | no: not imported, and the locale stays `C` (W5, limits below) | not affected |
| [DEBIAN-CVE-2026-148716](https://osv.dev/vulnerability/DEBIAN-CVE-2026-148716) | glibc | DNS resolution with RES_NOAAAA | yes | requests can trigger lookups, but cannot select the option | conditional on [resolver settings](#resolver-settings) |

Limits of the glibc decisions:

- W5 checks the direct imports of the binary only. glibc can call
  `wcrtomb` inside itself, for example for the `%ls` conversion of the
  `printf` family. That call uses the character set of the current
  locale, and the locale stays `C`:
  - A process starts with the global locale `C` for each category
    ([`locale/global-locale.c#L39-L64`](https://github.com/bminor/glibc/blob/glibc-2.41/locale/global-locale.c#L39-L64)).
    Only `setlocale` and `uselocale` change it, and the server imports
    neither (W5). `LANG`, `LANGUAGE`, and `LC_*` do not change the locale
    of a process that does not call `setlocale`.
  - `/usr/lib/locale` of the base image holds only `C.utf8` (9 December
    2026), so `yi_US` is not available.
- `catopen` reads `LANG` only from the environment. The service has no
  variable `LANG`, `LANGUAGE`, or `LC_*` (the names of its Railway
  variables, 28 November 2026), and the image sets none.
- The three earlier glibc advisories are not in the DNS resolver. A forged DNS answer
  to `getaddrinfo` does not reach them.

`osv-scanner-web-debian.toml` holds one entry for each of these 93
groups, with the reason of its web decision and the expiry of the
ingest entry (2027-01-25; DEBIAN-CVE-2026-148716: 2027-04-25). The web
image does not extend an expiry.

Reassessment (ADR 0010, decision 9): when Debian publishes a fix (a
rebuild installs it), when CISA KEV lists a CVE, when W3 or W5 breaks
(the CI job `image-check` fails), when the base image or the linking of
the server changes, or at the expiry date.

## Ignore files and deployment facts

- `docs/security/osv-scanner-tesla-fleet-telemetry.toml`: 11 entries
  (one for each Go group; osv-scanner also ignores the aliases) and the
  Debian 12 package override. Expiry 2027-02-24.
- `docs/security/osv-scanner-debian.toml`: 93 entries, one for each
  gating Debian 13 group, for the ingest image. Expiry 2027-01-25;
  DEBIAN-CVE-2026-148716 expires on 2027-04-25.
- `docs/security/osv-scanner-web-debian.toml`: the same 93 groups for the
  web image, with the reasons of the "Web image" decisions. The same
  expiry dates. The 11 glibc and gcc-14 decisions rest on W3, W4,
  W5 and the resolver settings.
- The `vuln` task selects the file from the Dockerfile and the image
  repository name: `osv-scanner-<repository, / replaced by ->.toml` for
  `ingest/Dockerfile`, `osv-scanner-web-<repository>.toml` for
  `webapp/Dockerfile`. An image without a file fails the task. The runtime
  images of a Dockerfile are its `FROM` stages except its builder stages
  (`build` in `ingest/Dockerfile`; `web` and `build` in
  `webapp/Dockerfile`). The task scans the runtime images of each
  Dockerfile, so `debian:trixie-slim` twice, and fails when it did not
  scan exactly two runtime images of `ingest/Dockerfile` and exactly one
  of `webapp/Dockerfile`.
- After an expiry date, an entry stops to apply, and `vuln` fails on the
  finding again. An unused entry gives a warning only. Remove unused
  entries in the next triage.

The checks of the deployment facts (`deployment.rs` is
`crates/ingest/tests/deployment.rs`, in `mise run test` and the CI job
`ci`):

| Fact | Check |
| ---- | ----- |
| 1: only `/fleet-telemetry` from the upstream image | `vuln`: the stage copies of `ingest/Dockerfile` |
| 1: the server reads the copied config | `deployment.rs`, `the_image_copies_the_files_to_the_paths_of_the_settings` |
| 3: no extra client CA | `vuln`: `jq` check of `ingest/server_config.json` |
| 5: dispatchers `zmq` only, no `kafka` | `deployment.rs`, `the_server_configuration_keeps_records_out_of_the_log` |
| 5: `zmq.addr` on `127.0.0.1` | `deployment.rs`, `the_server_configuration_uses_the_ports_of_the_image` |
| 6: metrics on loopback | `deployment.rs`, `the_server_configuration_uses_the_ports_of_the_image`; `image-check` |
| 6: no status port, profiler, Airbrake or ZMQ key files | `vuln`: `jq` check |
| 8: one JSON value, no repeated key, lowercase keys | `vuln`: `jq` check |
| Entrypoint runs only `rm`, `chown`, `setpriv` as root | `vuln`: git blob ID pin of `ingest/entrypoint.sh` |
| No `USER` line; `ingest` as user 10001 | `deployment.rs`, `the_image_copies_the_files_to_the_paths_of_the_settings`; `image-check` |
| `ingest` loads only glibc and `libgcc_s` | `image-check` (`ldd`) |
| W1: the web image takes only the server binary and the SPA files from its builder stages | `vuln`: the stage copies of `webapp/Dockerfile` |
| W1: the web runtime image is the base image of the ingest image | `crates/server/tests/deployment.rs`, `the_images_and_tools_are_the_pinned_versions` |
| W2: the server is the only process, as user 10001 | `crates/server/tests/deployment.rs`, `the_image_runs_the_release_server_as_user_10001`; `image-check` (`scripts/image-check-web.sh`) |
| W3: the server loads only glibc and `libgcc_s` | `image-check` (`ldd`, `scripts/image-check-web.sh`) |
| W4: the custom domain, no TCP proxy | `crates/server/tests/deployment.rs`, `the_settings_table_of_stack_md_holds_the_same_values` (the STACK.md table; the lead sets the values by hand). No check reads the Railway settings. The glibc and gcc-14 decisions do not rest on this fact. |
| Both images use the default resolver option for AAAA queries | `scripts/image-check-resolver.sh` in the CI job `image-check`. No check reads the Railway resolver file. |
| W5: the server imports none of the guarded glibc functions | `image-check` (`nm -D`, `scripts/image-check-web.sh`); `scripts/image-check-web-test.sh` in `checks`: the import check with symbol-name fixtures, and a row of `faulty_imports` for each entry of `osv-scanner-web-debian.toml` that rests on W5 |

## `vuln` and `verify`

The daily scan and dependency PRs keep image decisions separate
from the full project verification. A new advisory can appear on an
unchanged image. Each new decision needs independent review. The
15 December scan added eight Debian groups and six Go groups.
`verify` retains `cargo deny --locked check`.

`vuln` stays mandatory at the points of the result rules in `STACK.md` §3. The daily `vuln`
schedule of the CI workflow reports new findings outside the merge path.
Reassess when the gating advisory rate falls below one each month over 60
days (ADR 0005).

## Reassessment triggers

- An expiry date passes (`vuln` fails).
- A new `tesla/fleet-telemetry` release or another base image: repeat the
  Go triage in the dependency PR.
- A deployment fact breaks (`vuln` or the deployment test fails).
- The web server loads another library or imports a faulty glibc
  function ("Web image", W3 and W5; `image-check` fails): repeat the
  glibc and gcc-14 decision for the web image.
- An ignored CVE appears in the CISA KEV catalog: the fix becomes due
  (`DOCTRINE.md` → Dependencies: security fixes first). Compare the CVE IDs with the catalog at each
  vulnerability check; `vuln` does not read the catalog.
- A change of the builder image `rust:<version>-slim-<codename>`: the
  builder image is not scanned (`STACK.md` §13); compare its gcc-14,
  binutils, and glibc advisories with the CISA KEV catalog.

## Reproduction

1. `mise run vuln` (needs the network). Expected on 26 December 2026:
   exit 0; "Filtered 15 vulnerabilities" for the upstream image and
   "Filtered 167 vulnerabilities" for each of the two Debian scans
   (ingest and web).
2. Raw counts: run `osv-scanner scan image --archive <tar>` without
   `--config` on the archive that `crane pull --platform linux/amd64`
   writes. Expected on 26 December 2026: 91 and 103 in the summary lines.
3. Call graph: the govulncheck commands above, on a checkout of tag
   `v0.10.2` in a scratch directory.
4. KEV: download
   `https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json`,
   rerun the archive scans with `--all-vulns --format json`,
   collect the CVE IDs, aliases, and `upstream` CVE IDs of the osv-scanner JSON
   output and of the OSV records of the ignore entries, add the CVE IDs
   of the OSV commit queries for the static C libraries (65 IDs), and
   intersect with `.vulnerabilities[].cveID` of the catalog (207 distinct
   IDs on 23 December 2026).
5. Static C libraries: `POST https://api.osv.dev/v1/query` with
   `{"commit": "<release commit>"}` for each release commit of the table
   in "Static C libraries". Versions in the binary: search the binary for
   the version strings, and read `ZSTD_versionNumber`,
   `LZ4_versionNumber`, and `zmq_version` with `go tool objdump`.
